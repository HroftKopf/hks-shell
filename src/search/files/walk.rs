//! Breadth-first traversal shared by automatic indexing and explicit scopes.
//! Keep only the root and current directory open, regardless of queue length.
use super::{FileTable, directory};
use rustix::fs::{self, Dir, FileType, Mode, OFlags, ResolveFlags};
use std::collections::{HashSet, VecDeque};
use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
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

pub(super) fn home(root: &Path, indexed: &mut HashSet<Arc<Path>>) -> FileTable {
    collect(root, HOME, |dir| {
        indexed.insert(Arc::clone(dir));
    })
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
fn open_dir(root: &OwnedFd, relative: &Path) -> rustix::io::Result<Dir> {
    if relative.as_os_str().is_empty() {
        return Dir::read_from(root);
    }
    Dir::new(fs::openat2(
        root,
        relative,
        DIRECTORY,
        Mode::empty(),
        RESOLVE,
    )?)
}

// Some filesystems return DT_UNKNOWN. Resolve these entries under the same
// restrictions instead of falling back to an unrestricted stat by path.
fn entry_type(dir: &Dir, entry: &fs::DirEntry) -> rustix::io::Result<FileType> {
    match entry.file_type() {
        FileType::Unknown => {
            let fd = fs::openat2(
                dir.fd()?,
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
    let started = Instant::now();
    let mut files = FileTable::default();
    let Ok(base) = fs::open(root, DIRECTORY, Mode::empty()) else {
        return files;
    };
    let mut queue = VecDeque::from([(directory(root), 0)]);
    let mut scheduled = 1;
    while let Some((path, depth)) = queue.pop_front() {
        if started.elapsed() >= limits.duration {
            break;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let mut dir = match open_dir(&base, relative) {
            Ok(dir) => dir,
            Err(rustix::io::Errno::NOSYS) => {
                log::warn!("event=file_index_root_only reason=openat2_unavailable");
                break;
            }
            Err(_) => continue,
        };
        // A skipped mount must remain eligible for a later explicit search.
        visited(&path);
        while let Some(Ok(entry)) = dir.read() {
            if started.elapsed() >= limits.duration {
                return files;
            }
            let bytes = entry.file_name().to_bytes();
            if matches!(bytes, b"." | b"..") || (!limits.hidden && bytes.starts_with(b".")) {
                continue;
            }
            let name = OsStr::from_bytes(bytes);
            match entry_type(&dir, &entry) {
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
                    if files.entries.len() >= limits.files {
                        return files;
                    }
                }
                _ => {}
            }
        }
    }
    files
}

#[cfg(test)]
mod tests;
