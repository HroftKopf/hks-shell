//! Atomic edits follow an existing config symlink, including dotfile chains.
//! Only a missing directory entry can be initialized with an empty document.
use rustix::fs::{Access, CWD, RenameFlags, access, renameat_with};
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[derive(PartialEq)]
struct Snapshot {
    target: PathBuf,
    identity: Option<(u64, u64)>,
    permissions: fs::Permissions,
    text: String,
}

impl Snapshot {
    fn read(path: &Path) -> io::Result<Self> {
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self {
                    target: path.to_owned(),
                    identity: None,
                    permissions: fs::Permissions::from_mode(0o600),
                    text: String::new(),
                });
            }
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        let target = path.canonicalize().map_err(|e| {
            io::Error::new(e.kind(), format!("Cannot resolve {}: {e}", path.display()))
        })?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&target)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(io::Error::other("Configuration must be a regular file"));
        }
        // A writable parent alone permits rename, even for a read-only target.
        if meta.permissions().readonly() || access(&target, Access::WRITE_OK).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("Configuration is read-only: {}", target.display()),
            ));
        }
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(Self {
            target,
            identity: Some((meta.dev(), meta.ino())),
            permissions: meta.permissions(),
            text,
        })
    }

    fn replace(&self, path: &Path, output: &str) -> io::Result<()> {
        let parent = self
            .target
            .parent()
            .ok_or_else(|| io::Error::other("Missing config directory"))?;
        fs::create_dir_all(parent)?;
        let tmp = parent.join(format!(".config.toml.settings-{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| {
            file.write_all(output.as_bytes())?;
            file.set_permissions(self.permissions.clone())?;
            file.sync_all()?;
            // Check the user-facing path too. The link may now point elsewhere
            // even if the old and new documents have identical contents.
            if Self::read(path)? != *self {
                return Err(io::Error::other(
                    "Configuration changed externally. Retry the edit.",
                ));
            }
            if self.identity.is_none() {
                install_new(&tmp, &self.target)?;
            } else {
                fs::rename(&tmp, &self.target)?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

// Some filesystems reject RENAME_NOREPLACE. A hard link also installs the
// fully written inode atomically, and never replaces an existing entry.
fn install_new(tmp: &Path, target: &Path) -> io::Result<()> {
    match renameat_with(CWD, tmp, CWD, target, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(error)
            if matches!(
                error.raw_os_error(),
                libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP
            ) =>
        {
            link_new(tmp, target)
        }
        Err(error) => Err(error.into()),
    }
}

fn link_new(tmp: &Path, target: &Path) -> io::Result<()> {
    fs::hard_link(tmp, target)?;
    if let Err(error) = fs::remove_file(tmp) {
        log::warn!("event=config_temp_cleanup_failed error={error:?}");
    }
    Ok(())
}

pub(super) fn edit(
    path: &Path,
    edit: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), String> {
    let source = Snapshot::read(path).map_err(|e| e.to_string())?;
    let output = edit(&source.text)?;
    source.replace(path, &output).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
