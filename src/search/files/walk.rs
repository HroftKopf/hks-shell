//! Breadth-first traversal shared by automatic indexing and explicit scopes.
//! Keep only the root and current directory open, regardless of queue length.
use super::{FileTable, directory};
use rustix::fs::{self, FileType, Mode, OFlags, RawDir, ResolveFlags};
use std::collections::{HashSet, VecDeque};
use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SKIP_DIRS: &[&str] = &["node_modules", "target", "__pycache__", "venv", ".venv"];

#[derive(Clone, Copy)]
struct Limits {
    files: usize,
    directories: usize,
    depth: usize,
    duration: Duration,
    hidden: bool,
}

const HOME: Limits = Limits {
    files: 100_000,
    directories: 32_768,
    depth: usize::MAX,
    duration: Duration::from_secs(5),
    hidden: false,
};

const SCOPE: Limits = Limits {
    files: 20_000,
    directories: 4096,
    depth: 8,
    duration: Duration::from_secs(1),
    hidden: true,
};

#[cfg(test)]
fn home(root: &Path, indexed: &mut HashSet<Arc<Path>>) -> FileTable {
    home_roots(Some(root), &[], indexed)
}

/// Treat each explicit directory as a new root, but never cross another mount
/// beneath it. Divide the global budgets across roots, including HOME.
pub(super) fn home_roots(
    home: Option<&Path>,
    extra: &[PathBuf],
    indexed: &mut HashSet<Arc<Path>>,
) -> FileTable {
    let mut roots: Vec<&Path> = home.filter(|p| p.is_absolute()).into_iter().collect();
    for root in extra.iter().take(8) {
        if root.is_absolute()
            && root != Path::new("/")
            && !root.components().any(|c| c == Component::ParentDir)
            && !roots.contains(&root.as_path())
        {
            roots.push(root);
        }
    }

    let mut files = FileTable::default();
    let started = Instant::now();
    for (i, root) in roots.iter().enumerate() {
        let remaining_roots = roots.len() - i;
        let time = HOME.duration.saturating_sub(started.elapsed());
        let limits = Limits {
            files: (HOME.files - files.entries.len()) / remaining_roots,
            directories: HOME.directories / roots.len(),
            duration: time / remaining_roots as u32,
            ..HOME
        };
        if limits.files == 0 || limits.duration.is_zero() {
            break;
        }
        collect_into(root, limits, &mut files, |dir| {
            indexed.insert(Arc::clone(dir))
        });
    }
    files
}

pub(super) fn scope(root: &Path) -> FileTable {
    let mut files = collect(root, SCOPE, |_| {});
    files.compact();
    files
}

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);
const RESOLVE: ResolveFlags = ResolveFlags::NO_XDEV.union(ResolveFlags::NO_SYMLINKS);

// The root may itself be a mount, including one explicitly selected with in:.
// Reject crossings during path resolution. Checking st_dev *after* entering a
// remote mount could already leave the worker blocked on network I/O.
fn open_dir(root: &OwnedFd, relative: &Path) -> rustix::io::Result<OwnedFd> {
    if relative.as_os_str().is_empty() {
        return fs::openat(root, ".", DIRECTORY, Mode::empty());
    }
    fs::openat2(root, relative, DIRECTORY, Mode::empty(), RESOLVE)
}

// Some filesystems return DT_UNKNOWN. Resolve these entries under the same
// restrictions instead of falling back to an unrestricted stat by path.
fn entry_type(dir: &OwnedFd, entry: &fs::RawDirEntry<'_>) -> rustix::io::Result<FileType> {
    match entry.file_type() {
        FileType::Unknown => {
            let fd = fs::openat2(
                dir,
                entry.file_name(),
                OFlags::PATH | OFlags::CLOEXEC,
                Mode::empty(),
                RESOLVE,
            )?;
            Ok(FileType::from_raw_mode(fs::fstat(fd)?.st_mode))
        }
        kind => Ok(kind),
    }
}

fn collect(root: &Path, limits: Limits, mut visited: impl FnMut(&Arc<Path>)) -> FileTable {
    let mut files = FileTable::default();
    collect_into(root, limits, &mut files, |dir| {
        visited(dir);
        true
    });
    files
}

fn collect_into(
    root: &Path,
    limits: Limits,
    files: &mut FileTable,
    mut visited: impl FnMut(&Arc<Path>) -> bool,
) {
    let started = Instant::now();
    let initial_files = files.entries.len();
    let Ok(base) = fs::open(root, DIRECTORY, Mode::empty()) else {
        return;
    };
    let mut queue = VecDeque::from([(directory(root), 0)]);
    // Reuse a single getdents buffer. Names are borrowed until the next entry.
    let mut buffer = Vec::with_capacity(32 * 1024);
    let mut scheduled = 1;
    while let Some((path, depth)) = queue.pop_front() {
        if started.elapsed() >= limits.duration {
            break;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let fd = match open_dir(&base, relative) {
            Ok(fd) => fd,
            Err(rustix::io::Errno::NOSYS) => {
                log::warn!("event=file_index_root_only reason=openat2_unavailable");
                break;
            }
            Err(_) => continue,
        };
        // A skipped mount must remain eligible for a later explicit search.
        if !visited(&path) {
            continue;
        }
        let mut dir = RawDir::new(&fd, buffer.spare_capacity_mut());
        loop {
            // Check before every new batch, including directories with only
            // hidden entries. A clock read for every name adds up on hot scans.
            if dir.is_buffer_empty() && started.elapsed() >= limits.duration {
                return;
            }
            let Some(Ok(entry)) = dir.next() else { break };
            let bytes = entry.file_name().to_bytes();
            if matches!(bytes, b"." | b"..") || (!limits.hidden && bytes.starts_with(b".")) {
                continue;
            }
            let name = OsStr::from_bytes(bytes);
            match entry_type(&fd, &entry) {
                Ok(FileType::Directory)
                    if scheduled < limits.directories
                        && depth < limits.depth
                        && !SKIP_DIRS.contains(&name.to_string_lossy().as_ref()) =>
                {
                    // Bound the queue on insertion, even in a single wide directory.
                    scheduled += 1;
                    queue.push_back((directory(&path.join(name)), depth + 1));
                }
                Ok(FileType::RegularFile) => {
                    files.push(&path, name);
                    if files.entries.len() - initial_files >= limits.files {
                        return;
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;
