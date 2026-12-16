use super::*;
use std::fs as stdfs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("hks-walk-{}-{name}", std::process::id()));
        stdfs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = stdfs::remove_dir_all(&self.0);
    }
}

#[test]
fn rejects_a_real_mount_boundary_but_accepts_the_mount_as_a_root() {
    // Use the existing Linux procfs mount. No mount privileges or network needed.
    let root = fs::open("/", DIRECTORY, Mode::empty()).unwrap();
    assert!(matches!(
        open_dir(&root, Path::new("proc")),
        Err(rustix::io::Errno::XDEV)
    ));
    let procfs = fs::open("/proc", DIRECTORY, Mode::empty()).unwrap();
    assert!(open_dir(&procfs, Path::new("")).is_ok());
}

#[test]
fn skipped_symlinks_and_hidden_dirs_do_not_enter_the_index() {
    let dir = Fixture::new("links");
    for name in ["visible", ".hidden", "target"] {
        let path = dir.0.join(name);
        stdfs::create_dir(&path).unwrap();
        stdfs::write(path.join("note.txt"), "").unwrap();
    }
    symlink(".hidden", dir.0.join("alias")).unwrap();
    symlink("..", dir.0.join("visible/loop")).unwrap();
    symlink("visible/note.txt", dir.0.join("file-alias")).unwrap();
    let mut indexed = HashSet::new();
    let files = home(&dir.0, &mut indexed);
    assert_eq!(files.entries.len(), 1);
    assert_eq!(files.parent(&files.entries[0]), dir.0.join("visible"));
    assert_eq!(indexed.len(), 2);
    assert!(!indexed.contains(dir.0.join("alias").as_path()));
    assert_eq!(scope(&dir.0).entries.len(), 2);
    // Also cover a queued directory replaced by a link after readdir.
    let base = fs::open(&dir.0, DIRECTORY, Mode::empty()).unwrap();
    assert!(matches!(
        open_dir(&base, Path::new("alias")),
        Err(rustix::io::Errno::LOOP)
    ));
}

#[test]
fn directory_budget_bounds_wide_empty_trees_without_losing_shallow_files() {
    let dir = Fixture::new("wide");
    for i in 0..100 {
        stdfs::create_dir(dir.0.join(i.to_string())).unwrap();
    }
    stdfs::write(dir.0.join("local.txt"), "").unwrap();
    let mut visits = 0;
    let files = collect(
        &dir.0,
        Limits {
            directories: 5,
            ..HOME
        },
        |_| visits += 1,
    );
    assert_eq!(visits, 5);
    assert_eq!(files.entries.len(), 1);
    assert_eq!(files.lower(&files.entries[0]), "local.txt");
}

#[test]
fn stops_at_the_file_depth_and_time_budgets() {
    let dir = Fixture::new("limits");
    let nested = dir.0.join("one/two");
    stdfs::create_dir_all(&nested).unwrap();
    stdfs::write(dir.0.join("first"), "").unwrap();
    stdfs::write(dir.0.join("one/second"), "").unwrap();
    stdfs::write(nested.join("third"), "").unwrap();
    let files = collect(&dir.0, Limits { depth: 1, ..SCOPE }, |_| {});
    assert_eq!(files.entries.len(), 2);
    let files = collect(&dir.0, Limits { files: 1, ..HOME }, |_| {});
    assert_eq!(files.entries.len(), 1);
    assert_eq!(files.lower(&files.entries[0]), "first");
    let files = collect(
        &dir.0,
        Limits {
            duration: Duration::ZERO,
            ..HOME
        },
        |_| panic!("expired walk"),
    );
    assert!(files.entries.is_empty());
}

#[test]
fn multiple_batches_keep_every_name_across_directory_changes() {
    let dir = Fixture::new("batches");
    let mut expected = HashSet::new();
    for folder in ["a", "b"] {
        let path = dir.0.join(folder);
        stdfs::create_dir(&path).unwrap();
        // Each directory exceeds the 32 KiB read buffer, even before dirent headers.
        for i in 0..400 {
            let name = format!("{folder}-{i:080}.txt");
            stdfs::write(path.join(&name), "").unwrap();
            expected.insert(name);
        }
    }
    let files = home(&dir.0, &mut HashSet::new());
    assert_eq!(files.entries.len(), expected.len());
    for entry in &files.entries {
        let name = files.lower(entry);
        assert!(expected.remove(name));
        assert!(files.parent(entry).join(name).is_file());
    }
    assert!(expected.is_empty());
}

#[test]
fn explicit_roots_are_indexed_without_duplicate_paths() {
    let home = Fixture::new("root-home");
    let extra = Fixture::new("root-extra");
    let nested = home.0.join("nested");
    stdfs::create_dir(&nested).unwrap();
    stdfs::write(nested.join("home.txt"), "").unwrap();
    stdfs::write(extra.0.join("extra.txt"), "").unwrap();
    let mut indexed = HashSet::new();
    let files = home_roots(
        Some(&home.0),
        &[
            extra.0.clone(),
            nested,
            extra.0.clone(),
            PathBuf::from("relative"),
        ],
        &mut indexed,
    );
    let names: HashSet<_> = files.entries.iter().map(|e| files.lower(e)).collect();
    assert_eq!(files.entries.len(), 2);
    assert_eq!(names, HashSet::from(["home.txt", "extra.txt"]));
}
