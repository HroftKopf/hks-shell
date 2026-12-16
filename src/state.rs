//! Private, per-user state shared by the search providers and Full Shell.
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub(crate) fn dir() -> Option<PathBuf> {
    resolve(
        std::env::var_os("XDG_STATE_HOME").as_deref().map(Path::new),
        std::env::var_os("HOME").as_deref().map(Path::new),
    )
}

// An empty or relative setting must never redirect history into the cwd.
fn resolve(xdg: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    xdg.filter(|p| p.is_absolute())
        .map(Path::to_owned)
        .or_else(|| {
            home.filter(|p| p.is_absolute())
                .map(|p| p.join(".local/state"))
        })
        .map(|p| p.join("hks-shell"))
}

/// Create the temporary file exclusively and set its mode before writing.
pub(crate) fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent"))?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(parent)?;
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)?;
        std::fs::File::open(parent)?.sync_all()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn only_absolute_state_roots_are_used() {
        let home = Some(Path::new("/home/test"));
        for value in [None, Some(Path::new("")), Some(Path::new("relative"))] {
            assert_eq!(
                resolve(value, home).unwrap(),
                Path::new("/home/test/.local/state/hks-shell")
            );
            assert!(resolve(value, Some(Path::new("."))).is_none());
        }
        assert_eq!(
            resolve(Some(Path::new("/state")), None).unwrap(),
            Path::new("/state/hks-shell")
        );
    }

    #[test]
    fn private_replacement_preserves_old_data_on_temp_collision() {
        let root = std::env::temp_dir().join(format!("hks-state-test-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("usage");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        symlink(&path, &tmp).unwrap();
        assert_eq!(
            write_private(&path, "partial").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(tmp.is_symlink());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        std::fs::remove_file(tmp).unwrap();
        write_private(&path, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(root).unwrap();
    }
}
