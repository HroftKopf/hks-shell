# Appearance

Settings → Appearance selects Light or Dark for hks-shell Settings, the launcher and newly opened notification banner windows. The selection is persisted as the root `theme` key in config.toml. The existing launcher daemon reload mechanism applies changes without restarting. This does not change GTK/Qt or the compositor's own theme.

Launcher opacity is an optional `glass.launcher_opacity` percentage (35–100); the slider previews the numerical setting and saves it on release. Reduce transparency forces fully opaque material without discarding the saved opacity. Default light settings remain unchanged except for a nearly white control-thumb token. Geometry and animation timings are unchanged. Existing image artwork is not inverted. Automatic system/schedule theme selection is not implemented.
