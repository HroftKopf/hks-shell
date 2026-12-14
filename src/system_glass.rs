//! Apply a global Niri blur profile without rewriting unrelated KDL settings.
//! The last positional include overrides only the blur fields.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

const NAME: &str = "hks-shell-system-glass.kdl";
const INCLUDE: &str = "include \"hks-shell-system-glass.kdl\"";
const HEADER: &str = "// Managed by hks-shell: system glass style\n";

fn profile(liquid: bool) -> String {
    let (passes, offset) = if liquid { (1, "1.5") } else { (3, "3.0") };
    format!(
        "{HEADER}blur {{\n    off false\n    passes {passes}\n    offset {offset}\n    noise 0.0\n    saturation 1.0\n}}\n"
    )
}
// Optional Niri-glass compatible background-effect extension. Scope the
// extra optics to our surfaces, not every third-party window. Do not force
// blur or xray on an application that did not request it.
fn optical_profile(liquid: bool) -> String {
    let (strength, edge, glow) = if liquid {
        ("3.0", "0.20", "0.02")
    } else {
        ("0.0", "0.0", "0.0")
    };
    let optics = format!(
        "    background-effect {{\n        xray false\n        liquid-glass {{\n            refraction-strength {strength}\n            power-factor 3.0\n            refraction-power 1.0\n            glow-weight {glow}\n            glow-bias 0.0\n            edge-lighting {edge}\n            fringing 0.0\n            refraction-dilute 0.0\n            dilute-strength 0.0\n            dilute-fringing 0.0\n            physical-refraction 0.0\n            lens-distortion 0.0\n            brightness 1.0\n            contrast 1.0\n            saturation 1.0\n            vibrancy 0.0\n            adaptive-dim 0.0\n            adaptive-boost 0.0\n            edge-padding 0.0\n        }}\n    }}\n"
    );
    format!(
        "layer-rule {{\n    match namespace=\"^hks-shell(-continuous|-notifications)?$\"\n{optics}}}\nwindow-rule {{\n    match app-id=\"^hks-shell-settings$\"\n{optics}}}\n"
    )
}
fn validator(config: &Path) -> Result<std::process::Output, String> {
    // A separate patched Niri binary may be selected explicitly. Never install
    // or launch a replacement compositor from the shell.
    let binary = std::env::var_os("HKS_NIRI_BIN")
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "niri".into());
    Command::new(binary)
        .arg("validate")
        .arg("--config")
        .arg(config)
        .output()
        .map_err(|e| e.to_string())
}
fn main_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("HKS_NIRI_CONFIG").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    if let Some(path) = std::env::var_os("NIRI_CONFIG").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or("Niri configuration directory unavailable")?;
    Ok(base.join("niri/config.kdl"))
}
fn stage(path: &Path, data: &str, permissions: Option<fs::Permissions>) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    let result = (|| {
        if let Some(p) = permissions {
            f.set_permissions(p)?;
        }
        f.write_all(data.as_bytes())?;
        f.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}
fn install_main(original: &str, include: &str, managed: &str) -> String {
    // Remove only our exact managed directive, not arbitrary includes or comments.
    let mut result = String::new();
    for line in original.split_inclusive('\n') {
        if line.trim() != managed {
            result.push_str(line);
        }
    }
    if !result.ends_with('\n') {
        result.push('\n');
    }
    result.push_str(include);
    result.push('\n');
    result
}
pub(crate) fn apply(liquid: bool) -> Result<bool, String> {
    if std::env::var_os("NIRI_SOCKET").is_none() {
        return Err("Niri session not detected".into());
    }
    let next = profile(liquid);
    let enhanced = format!("{next}{}", optical_profile(liquid));
    apply_profile(&main_path()?, NAME, HEADER, &next, &enhanced)
}

// Separate include, scoped only to the test lens. Never alter global blur.
const LAB_NAME: &str = "hks-shell-glass-lab.kdl";
const LAB_HEADER: &str = "// Managed by hks-shell: Glass Lab only\n";
fn lab_profile(optics: bool) -> String {
    let optical = if optics {
        r#"        liquid-glass {
            refraction-strength 12.0
            power-factor 3.0
            refraction-power 1.0
            physical-refraction 0.0
            lens-distortion 0.0
            fringing 0.0
            glow-weight 0.025
            glow-bias 0.0
            edge-lighting 0.14
            edge-thickness 0.15
            edge-padding 0.0
            brightness 1.0
            contrast 1.0
            saturation 1.0
            vibrancy 0.0
            adaptive-dim 0.0
            adaptive-boost 0.0
        }
"#
    } else {
        ""
    };
    format!(
        "{LAB_HEADER}window-rule {{\n    match app-id=\"^hks-shell-glass-lab-liquid$\"\n    open-floating true\n    focus-ring {{ off; }}\n    border {{ off; }}\n    shadow {{ off; }}\n    geometry-corner-radius 48\n    background-effect {{\n        blur false\n        xray false\n        noise 0.0\n{optical}    }}\n}}\n"
    )
}
pub(crate) fn apply_lab() -> Result<bool, String> {
    if std::env::var_os("NIRI_SOCKET").is_none() {
        return Err("Niri session not detected".into());
    }
    apply_profile(
        &main_path()?,
        LAB_NAME,
        LAB_HEADER,
        &lab_profile(false),
        &lab_profile(true),
    )
}
fn apply_profile(
    main: &Path,
    name: &str,
    header: &str,
    next: &str,
    enhanced: &str,
) -> Result<bool, String> {
    let err = |e: io::Error| e.to_string();
    let meta = fs::symlink_metadata(main).map_err(err)?;
    if !meta.file_type().is_file() {
        return Err(
            "Niri config is not a regular file; set HKS_NIRI_CONFIG to the real config".into(),
        );
    }
    let parent = main
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("Use an absolute Niri config path")?;
    let original = fs::read_to_string(main).map_err(err)?;
    let target = parent.join(name);
    let include = format!("include \"{name}\"");
    let old_profile = match fs::symlink_metadata(&target) {
        Ok(m) if m.file_type().is_file() => {
            let s = fs::read_to_string(&target).map_err(err)?;
            if !s.starts_with(header) {
                return Err("Existing glass profile is not managed by hks-shell".into());
            }
            Some(s)
        }
        Ok(_) => return Err("Glass profile is not a regular file".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let next_main = install_main(&original, &include, &include);
    let suffix = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let tmp_name = format!(".hks-glass-{suffix}.kdl");
    let tmp_profile = parent.join(&tmp_name);
    let tmp_main = parent.join(format!(".hks-niri-{suffix}.kdl"));
    stage(&tmp_profile, next, None).map_err(err)?;
    let result = (|| -> Result<bool, String> {
        // Validate the full candidate config, including its original relative
        // includes, before touching the live config or managed profile.
        let candidate = install_main(&original, &format!("include \"{tmp_name}\""), &include);
        stage(&tmp_main, &candidate, Some(meta.permissions())).map_err(err)?;
        let checked = validator(&tmp_main)?;
        if !checked.status.success() {
            let detail = String::from_utf8_lossy(&checked.stderr);
            return Err(format!(
                "Niri validation failed: {}",
                detail.lines().last().unwrap_or("see niri validate")
            ));
        }
        // Probe the optional compositor extension by validating a complete
        // candidate. A stock Niri rejects the unknown node; in that case
        // retain the already-validated blur-only profile.
        fs::remove_file(&tmp_profile).map_err(err)?;
        stage(&tmp_profile, enhanced, None).map_err(err)?;
        let optical = validator(&tmp_main)?.status.success();
        if !optical {
            fs::remove_file(&tmp_profile).map_err(err)?;
            stage(&tmp_profile, next, None).map_err(err)?;
        }
        if fs::read_to_string(main).map_err(err)? != original {
            return Err("Niri config changed externally; retry".into());
        }
        if fs::read_to_string(&target).ok() != old_profile {
            return Err("Glass profile changed externally; retry".into());
        }
        if original != next_main {
            let backup = parent.join("config.kdl.hks-shell-glass.bak");
            match stage(&backup, &original, Some(meta.permissions())) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.to_string()),
            }
            // Reuse the staged main file only after validation; the only
            // difference is the managed include's final filename.
            fs::remove_file(&tmp_main).map_err(err)?;
            stage(&tmp_main, &next_main, Some(meta.permissions())).map_err(err)?;
        }
        fs::rename(&tmp_profile, &target).map_err(err)?;
        if original != next_main {
            fs::rename(&tmp_main, main).map_err(err)?;
        }
        Ok(optical)
    })();
    let _ = fs::remove_file(&tmp_profile);
    let _ = fs::remove_file(&tmp_main);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_profiles_enable_blur() {
        assert!(profile(true).contains("passes 1\n    offset 1.5"));
        assert!(profile(false).contains("passes 3\n    offset 3.0"));
        assert!(profile(true).contains("off false"));
    }
    #[test]
    fn optics_are_neutral_in_frosted_and_active_only_in_liquid() {
        let frost = optical_profile(false);
        let liquid = optical_profile(true);
        assert!(frost.contains("refraction-strength 0.0"));
        assert!(frost.contains("lens-distortion 0.0"));
        assert!(liquid.contains("refraction-strength 3.0"));
        assert!(liquid.contains("hks-shell-settings"));
        assert!(!liquid.contains("blur true"));
    }
    #[test]
    fn lab_profile_is_scoped() {
        let plain = lab_profile(false);
        let optical = lab_profile(true);
        assert!(plain.contains("hks-shell-glass-lab-liquid"));
        assert!(plain.contains("blur false"));
        assert!(optical.contains("blur false"));
        assert!(!plain.contains("liquid-glass {"));
        assert!(optical.contains("refraction-strength 12.0"));
        assert!(!optical.contains("passes "));
        assert!(!optical.contains("offset "));
        let source = format!("{INCLUDE}\n");
        let lab_include = format!("include \"{LAB_NAME}\"");
        assert!(install_main(&source, &lab_include, &lab_include).starts_with(&source));
    }
    #[test]
    fn managed_include_is_last_and_idempotent() {
        let src = "// keep\nblur {\n    passes 5\n}\ninclude \"other.kdl\"\n";
        let result = install_main(src, INCLUDE, INCLUDE);
        assert!(result.starts_with(src));
        assert!(result.ends_with(&format!("{INCLUDE}\n")));
        assert_eq!(install_main(&result, INCLUDE, INCLUDE), result);
        assert_eq!(
            install_main(&format!("{INCLUDE}\n{src}"), INCLUDE, INCLUDE),
            result
        );
    }
}
