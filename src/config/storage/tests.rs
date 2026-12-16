use super::edit;
use crate::config::update_position_text;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("hks-edit-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn save(path: &Path) -> Result<(), String> {
    edit(path, |text| update_position_text(text, 55))
}

#[test]
fn saves_through_relative_and_absolute_links_and_keeps_permissions() {
    let dir = Fixture::new("links");
    let link = dir.0.join("config.toml");
    let target = dir.0.join("dotfiles/settings.toml");
    fs::create_dir(target.parent().unwrap()).unwrap();
    fs::write(&target, "# keep this\n[launcher]\nposition_percent = 50\n").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    let before = target.metadata().unwrap().ino();
    symlink(&target, dir.0.join("current")).unwrap();
    symlink("current", &link).unwrap();
    save(&link).unwrap();
    assert_eq!(link.read_link().unwrap(), Path::new("current"));
    assert_eq!(dir.0.join("current").read_link().unwrap(), target);
    let meta = target.metadata().unwrap();
    assert_ne!(meta.ino(), before);
    assert_eq!(meta.mode() & 0o777, 0o640);
    let text = fs::read_to_string(&target).unwrap();
    assert!(text.contains("# keep this"));
    assert!(text.contains("position_percent = 55"));
}

#[test]
fn creates_missing_config_but_never_replaces_invalid_or_read_only_targets() {
    let dir = Fixture::new("invalid");
    let link = dir.0.join("config.toml");
    let target = dir.0.join("nested/file.toml");
    symlink(&target, &link).unwrap();
    assert!(save(&link).is_err());
    assert!(link.is_symlink() && !target.exists());
    save(&target).unwrap();
    assert_eq!(target.metadata().unwrap().mode() & 0o777, 0o600);
    fs::write(&target, "invalid = [").unwrap();
    assert!(save(&link).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "invalid = [");
    fs::write(&target, "# protected").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(save(&link).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "# protected");
    fs::remove_file(&target).unwrap();
    symlink(&link, &target).unwrap();
    assert!(save(&link).is_err());
    assert!(link.is_symlink() && target.is_symlink());
}

#[test]
fn concurrent_retarget_or_replacement_with_identical_text_cancels_edit() {
    let dir = Fixture::new("race");
    let link = dir.0.join("config.toml");
    let a = dir.0.join("a");
    let b = dir.0.join("b");
    fs::write(&a, "").unwrap();
    fs::write(&b, "").unwrap();
    symlink(&a, &link).unwrap();
    assert!(
        edit(&link, |_| {
            fs::remove_file(&link).unwrap();
            symlink(&b, &link).unwrap();
            Ok("theme = 'dark'".into())
        })
        .is_err()
    );
    assert_eq!(link.read_link().unwrap(), b);
    assert_eq!(fs::read_to_string(&a).unwrap(), "");
    assert!(
        edit(&link, |_| {
            fs::rename(&a, &b).unwrap();
            Ok("theme = 'light'".into())
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(&b).unwrap(), "");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn concurrent_content_change_survives_and_leaves_no_temporary_file() {
    let dir = Fixture::new("edited");
    let path = dir.0.join("config.toml");
    fs::write(&path, "# old").unwrap();
    let result = edit(&path, |_| {
        fs::write(&path, "# new").unwrap();
        Ok("theme = 'dark'".into())
    });
    assert!(result.is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "# new");
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn hard_link_fallback_never_overwrites_an_existing_config() {
    let dir = Fixture::new("hard-link");
    let tmp = dir.0.join("tmp");
    let target = dir.0.join("config.toml");
    fs::write(&tmp, "new").unwrap();
    fs::write(&target, "existing").unwrap();
    assert!(super::link_new(&tmp, &target).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "existing");
    assert_eq!(fs::read_to_string(&tmp).unwrap(), "new");
    fs::remove_file(&target).unwrap();
    super::link_new(&tmp, &target).unwrap();
    assert!(!tmp.exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
}
