//! One mixed-version fixture is loaded by the production parser in both editions.
use super::{Config, Theme};

pub(super) const LEGACY: &str = r#"
theme = "macos-style"
[launcher]
width = 800
vertical_anchor = 0.8
[glass]
liquid_glass_tinted = true
launcher_opacity = 68
corner_radius = 10.0
corner_transition = 0.5
new_knob = true # keep my comment
[sound]
alert_volume = 19
interface_sounds = true
[notifications]
position = "bottom-left"
[notifications.apps."org.example.Music"]
sounds = false
[future]
version = 7
"#;

#[test]
fn legacy_and_full_shell_tables_share_the_same_launcher_appearance() {
    let c = Config::parse(LEGACY);
    assert_eq!(c.theme, Theme::Light);
    assert_eq!(c.launcher_width(), 540);
    assert_eq!(c.vertical_anchor(), 0.45);
    assert_eq!(c.liquid_glass_level(), 100);
    let params = c.glass_params();
    assert_eq!(params.radius, 27.0);
    assert_eq!(params.corner_transition, 1.0);
    assert_eq!(params.base_alpha, 0.68);
    #[cfg(full_shell)]
    {
        assert_eq!(c.sound.alert_volume, 19);
        assert_eq!(c.notifications.position(), "bottom-left");
        assert!(!c.notifications.apps["org.example.Music"].sounds);
    }
}

#[test]
fn modern_density_overrides_tinted_and_transparency_overrides_opacity() {
    let legacy = LEGACY.replace("launcher_opacity = 68", "liquid_glass_level = 25");
    let cfg = Config::parse(&legacy);
    assert_eq!(cfg.liquid_glass_level(), 25);
    assert!((cfg.glass_params().base_alpha - 0.58).abs() < 1e-6);
    let opaque = LEGACY.replace(
        "launcher_opacity = 68",
        "launcher_opacity = 68\nreduce_transparency = true",
    );
    assert_eq!(Config::parse(&opaque).glass_params().base_alpha, 1.0);
}

#[test]
fn newer_shell_value_types_cannot_reset_launcher_fields() {
    let newer = LEGACY
        .replace("alert_volume = 19", "alert_volume = 'adaptive'")
        .replace("sounds = false", "sounds = 'inherit'");
    let cfg = Config::parse(&newer);
    let legacy = Config::parse(LEGACY);
    assert_eq!(cfg.glass, legacy.glass);
    assert_eq!(cfg.launcher, legacy.launcher);
    #[cfg(full_shell)]
    {
        assert_eq!(cfg.sound, super::Sound::default());
        assert_eq!(cfg.notifications, super::Notifications::default());
    }
}
