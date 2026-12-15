//! Theme selection, system preferences and glass previews.

use super::controls::{glass_control, label, plate, row_label};
use super::{ACCENT, FG, GROUP_FILL, SECONDARY, SIDEBAR_FILL, Settings, WINDOW_FILL, group_rect};
use crate::renderer::hierarchy::{LayerNode, Rect};

pub(super) fn glass_preview_rect(c: Rect) -> Rect {
    let [x, y, w, _] = group_rect(c, 219.0, 5).0;
    Rect([x + 12.0, y + 66.0, w - 24.0, 72.0])
}
pub(super) fn glass_material_rect(c: Rect, liquid: bool) -> Rect {
    let [x, y, w, _] = group_rect(c, 219.0, 5).0;
    let width = (w - 32.0) * 0.5;
    Rect([
        x + 12.0 + if liquid { width + 8.0 } else { 0.0 },
        y + 30.0,
        width,
        29.0,
    ])
}
pub(super) fn glass_density_rect(c: Rect) -> Rect {
    let [x, y, w, h] = glass_preview_rect(c).0;
    Rect([x + 19.0, y + h + 4.0, w - 38.0, 24.0])
}
pub(super) fn glass_density_at(c: Rect, p: [f64; 2]) -> u32 {
    let [x, _, w, _] = glass_density_rect(c).0;
    (((p[0] as f32 - x) / w).clamp(0.0, 1.0) * 100.0).round() as u32
}
// An optical test scene, not a flat wallpaper thumbnail. Wide alternating
// stripes remain visible after frosting and cross both edges of the lens.
// Use the actual Settings glass pipeline, including its backdrop sampling.
fn glass_material_preview(c: Rect, level: u32, liquid: bool) -> LayerNode {
    let r = glass_preview_rect(c);
    let [x, y, w, h] = r.0;
    let mut bg = plate(r, 8.0, [0.09, 0.20, 0.40, 1.0]);
    bg.transition = 0.0;
    let mut art = LayerNode {
        panel: Some(bg),
        mask_to_panel: true,
        ..Default::default()
    };
    let colors = [
        [0.09, 0.32, 0.64, 1.0],
        [0.20, 0.73, 0.85, 1.0],
        [0.92, 0.71, 0.26, 1.0],
        [0.71, 0.27, 0.51, 1.0],
        [0.13, 0.48, 0.52, 1.0],
    ];
    // Alternating colored bands and dark narrow registration lines.
    for i in 0..10 {
        let xx = x + w * i as f32 / 10.0;
        let ww = w / 10.0;
        art.children.push(LayerNode {
            panel: Some(plate(
                Rect([xx, y, ww + 0.5, h]),
                0.0,
                colors[i % colors.len()],
            )),
            ..Default::default()
        });
        art.children.push(LayerNode {
            panel: Some(plate(Rect([xx, y, 3.0, h]), 0.0, [0.04, 0.08, 0.16, 1.0])),
            ..Default::default()
        });
    }
    for i in 1..4 {
        art.children.push(LayerNode {
            panel: Some(plate(
                Rect([x, y + h * i as f32 / 4.0 - 1.5, w, 3.0]),
                0.0,
                [0.98, 0.94, 0.82, 1.0],
            )),
            ..Default::default()
        });
    }
    // A lens covers only the middle, so the straight reference lines
    // above/below and beside it reveal the displacement at its contour.
    let lens = Rect([x + w * 0.10, y + h * 0.23, w * 0.80, h * 0.54]);
    art.children
        .extend(glass_control(lens, false, level, liquid));
    art.children.push(row_label(
        lens.0,
        if liquid {
            "Liquid Glass"
        } else {
            "Frosted Glass"
        },
        14.0,
        [255; 4],
        2,
    ));
    art
}
pub(super) fn theme_choice_rect(c: Rect, dark: bool) -> Rect {
    let [x, y, w, _] = group_rect(c, 59.0, 4).0;
    let width = ((w - 44.0) * 0.5).clamp(1.0, 150.0);
    let left = x + (w - 2.0 * width - 14.0) * 0.5;
    Rect([
        left + if dark { width + 14.0 } else { 0.0 },
        y + 9.0,
        width,
        126.0,
    ])
}
// These previews are illustrative artwork, not a second live theme renderer.
// They are deliberately painted after the settings palette conversion.
pub(super) fn theme_preview(
    c: Rect,
    dark: bool,
    selected: bool,
    hover: bool,
    theme_phase: f32,
) -> LayerNode {
    let r = theme_choice_rect(c, dark);
    let [x, y, w, h] = r.0;
    let mut node = LayerNode::default();
    let preview = Rect([x + 4.0, y + 4.0, w - 8.0, h - 31.0]);
    let [px, py, pw, ph] = preview.0;
    let mut border = plate(Rect([x, y, w, h - 23.0]), 9.0, [0.0; 4]);
    border.transition = 0.0;
    border.outline = if selected {
        ACCENT
    } else if hover {
        crate::renderer::theme::mix_rgba([0.0, 0.0, 0.0, 0.18], [0.8, 0.8, 0.85, 0.28], theme_phase)
    } else {
        [0.0; 4]
    };
    border.outline_width = if selected { 2.0 } else { 1.0 };
    node.children.push(LayerNode {
        panel: Some(border),
        ..Default::default()
    });
    let mut wall = plate(
        preview,
        6.0,
        if dark {
            [0.12, 0.18, 0.33, 1.0]
        } else {
            [0.32, 0.60, 0.86, 1.0]
        },
    );
    wall.transition = 0.0;
    let mut art = LayerNode {
        panel: Some(wall),
        mask_to_panel: true,
        ..Default::default()
    };
    let desktop = Rect([px + pw * 0.13, py + ph * 0.17, pw * 0.87, ph * 0.83]);
    let [dx, dy, dw, dh] = desktop.0;
    let mut page = plate(
        desktop,
        4.0,
        if dark {
            [0.15, 0.15, 0.17, 1.0]
        } else {
            WINDOW_FILL
        },
    );
    page.transition = 0.0;
    let mut window = LayerNode {
        panel: Some(page),
        mask_to_panel: true,
        ..Default::default()
    };
    let mut sidebar = plate(
        Rect([dx, dy, dw * 0.29, dh]),
        0.0,
        if dark {
            [0.115, 0.115, 0.13, 1.0]
        } else {
            SIDEBAR_FILL
        },
    );
    sidebar.transition = 0.0;
    window.children.push(LayerNode {
        panel: Some(sidebar),
        ..Default::default()
    });
    let neutral = if dark {
        [0.50, 0.50, 0.54, 1.0]
    } else {
        [0.66, 0.66, 0.70, 1.0]
    };
    for i in 0..5 {
        let yy = dy + dh * (0.15 + i as f32 * 0.15);
        window.children.push(LayerNode {
            panel: Some(plate(
                Rect([dx + dw * 0.035, yy, dw * 0.21, dh * 0.065]),
                1.5,
                if i == 2 { ACCENT } else { neutral },
            )),
            ..Default::default()
        });
    }
    for i in 0..2 {
        let yy = dy + dh * (0.19 + i as f32 * 0.35);
        window.children.push(LayerNode {
            panel: Some(plate(
                Rect([dx + dw * 0.37, yy, dw * 0.55, dh * 0.24]),
                3.0,
                if dark {
                    [0.20, 0.20, 0.22, 1.0]
                } else {
                    GROUP_FILL
                },
            )),
            ..Default::default()
        });
        window.children.push(LayerNode {
            panel: Some(plate(
                Rect([dx + dw * 0.41, yy + dh * 0.08, dw * 0.24, dh * 0.035]),
                1.0,
                neutral,
            )),
            ..Default::default()
        });
    }
    art.children.push(window);
    node.children.push(art);
    let color = crate::renderer::theme::mix_label(FG, [235, 235, 239, 255], theme_phase);
    node.children.push(row_label(
        [x, y + h - 22.0, w, 22.0],
        if dark { "Dark" } else { "Light" },
        13.0,
        color,
        2,
    ));
    node
}

impl Settings {
    pub(super) fn material_level(&self) -> u32 {
        self.glass_drag
            .map(|(v, _)| v)
            .unwrap_or_else(|| self.config.liquid_glass_level())
    }
    pub(super) fn save_glass_level(&mut self, value: u32) {
        match crate::config::set_liquid_glass_level(value) {
            Ok(()) => {
                self.config = crate::config::Config::load();
                self.status = None;
            }
            Err(e) => self.status = Some(format!("Could not save Liquid Glass: {e}")),
        }
    }

    pub fn system_theme_pending(&self) -> bool {
        self.system_theme_job.is_some()
    }
    pub fn theme_animating(&self) -> bool {
        self.theme_motion.is_some()
    }
    pub(super) fn theme_phase(&self, now: std::time::Instant) -> f32 {
        self.theme_motion.map_or(
            if self.config.theme.is_dark() {
                1.0
            } else {
                0.0
            },
            |track| track.sample(now).0,
        )
    }
    pub fn poll_theme_animation(&mut self) -> bool {
        if let Some(track) = self.theme_motion {
            if track.sample(std::time::Instant::now()).1 {
                self.theme_motion = None;
            }
            true
        } else {
            false
        }
    }
    pub(super) fn set_system_theme(&mut self, dark: bool) {
        if self.system_theme_pending() {
            return;
        }
        let theme = if dark {
            crate::renderer::theme::Theme::Dark
        } else {
            crate::renderer::theme::Theme::Light
        };
        let from = self.theme_phase(std::time::Instant::now());
        if let Err(e) = crate::config::set_theme(theme) {
            self.system_theme_status = Some(format!("Could not save shell theme: {e}"));
            return;
        }
        self.config = crate::config::Config::load();
        let to = if self.config.theme.is_dark() {
            1.0
        } else {
            0.0
        };
        self.theme_motion = if (from - to).abs() > 0.0001 {
            Some(crate::animation::Track::new(
                from,
                to,
                std::time::Instant::now(),
                std::time::Duration::from_millis(200),
            ))
        } else {
            None
        };
        self.system_theme_status = Some("Applying system appearance…".into());
        let (tx, rx) = std::sync::mpsc::channel();
        self.system_theme_job = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(apply_desktop_color_scheme(dark));
        });
    }
    pub fn poll_system_theme(&mut self) -> bool {
        let Some(rx) = self.system_theme_job.as_ref() else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("Theme helper stopped".into()),
        };
        self.system_theme_job = None;
        self.system_theme_status = Some(match result {
            Ok(()) => "System color scheme updated. Compatible apps follow it.".into(),
            Err(e) => format!("Shell theme saved; system change failed: {e}"),
        });
        true
    }
}
// The GTK Settings portal publishes this GNOME interface preference to
// sandboxed and native applications. Do not overwrite custom GTK/Qt themes
// or modify compositor configuration as a side effect of a color preference.
fn desktop_color_scheme(dark: bool) -> &'static str {
    if dark { "prefer-dark" } else { "prefer-light" }
}
fn apply_desktop_color_scheme(dark: bool) -> Result<(), String> {
    let schema = "org.gnome.desktop.interface";
    let key = "color-scheme";
    let expected = desktop_color_scheme(dark);
    let output = std::process::Command::new("gsettings")
        .args(["set", schema, key, expected])
        .output()
        .map_err(|e| format!("gsettings: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .trim()
            .chars()
            .take(180)
            .collect());
    }
    let output = std::process::Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .map_err(|e| format!("gsettings: {e}"))?;
    if !output.status.success()
        || String::from_utf8_lossy(&output.stdout)
            .trim()
            .trim_matches('\'')
            != expected
    {
        return Err("System preference did not persist".into());
    }
    Ok(())
}

impl Settings {
    pub(super) fn change_material(&mut self, liquid: bool) {
        if self.glass_pending() {
            return;
        }
        // Keep the shell preference live even on compositors without Niri.
        if let Err(e) = crate::config::set_glass_material(liquid) {
            self.status = Some(format!("Could not save Glass material: {e}"));
            return;
        }
        self.config = crate::config::Config::load();
        self.status = None;
        self.glass_status = Some("Applying glass style…".into());
        match std::thread::Builder::new()
            .name("hks-glass".into())
            .spawn(move || match crate::system_glass::apply(liquid) {
                Ok(_) if !liquid => "Frosted profile saved. Refraction off.".into(),
                Ok(crate::system_glass::Backend::NiriLg) => {
                    "niri-lg launcher refraction profile saved.".into()
                }
                Ok(crate::system_glass::Backend::NiriGlass) => {
                    "Niri-glass refraction profile saved.".into()
                }
                Ok(crate::system_glass::Backend::Stock) => {
                    "Saved with blur only. Check HKS_NIRI_BIN for refraction.".into()
                }
                Err(e) => format!("Shell saved. Niri profile unchanged ({e})"),
            }) {
            Ok(job) => self.glass_job = Some(job),
            Err(e) => {
                self.glass_status = Some(format!("Shell saved. Niri profile unchanged ({e})"))
            }
        }
    }

    pub fn glass_pending(&self) -> bool {
        self.glass_job.is_some()
    }

    pub fn poll_glass(&mut self) -> bool {
        if !self.glass_job.as_ref().is_some_and(|job| job.is_finished()) {
            return false;
        }
        self.finish_glass();
        self.page == super::Page::Appearance
    }

    // Only wait on a running job after the window has been destroyed. This
    // lets the worker finish its atomic rename or discard staged profiles.
    pub fn finish_glass(&mut self) {
        if let Some(job) = self.glass_job.take() {
            self.glass_status = Some(job.join().unwrap_or_else(|_| "Glass helper stopped".into()));
        }
    }

    pub(super) fn appearance_scene(&self, content: &mut LayerNode, area: Rect) {
        let [_, y, _, _] = area.0;
        let [group_x, _, group_w, _] = group_rect(area, 59.0, 1).0;
        let r = group_rect(area, 59.0, 4);
        let mut panel = plate(r, 9.0, GROUP_FILL);
        panel.transition = 0.0;
        content.children.push(label(
            [group_x + 4.0, y + 59.0, group_w - 8.0, 22.0],
            "Appearance",
            13.0,
            FG,
        ));
        content.children.push(LayerNode {
            panel: Some(panel),
            ..Default::default()
        });
        let material = group_rect(area, 219.0, 5);
        let [mx, my, mw, mh] = material.0;
        let mut surface = plate(material, 9.0, GROUP_FILL);
        surface.transition = 0.0;
        content.children.push(LayerNode {
            panel: Some(surface),
            ..Default::default()
        });
        let level = self.material_level();
        let preview = glass_preview_rect(area);
        let liquid = self.config.glass.liquid_glass_enabled;
        let tight = area.0[1] + area.0[3] - (my + mh + 4.0) < 18.0;
        let feedback = self.status.as_deref().or(self.glass_status.as_deref());
        if !tight || feedback.is_none() {
            content.children.push(label(
                [mx + 12.0, my + 4.0, mw - 24.0, 24.0],
                "System glass style",
                13.0,
                FG,
            ));
        }
        for choice in [false, true] {
            let rect = glass_material_rect(area, choice);
            let mut button = plate(
                rect,
                7.0,
                if choice == liquid {
                    [0.52, 0.56, 0.62, 0.24]
                } else {
                    [0.52, 0.56, 0.62, 0.08]
                },
            );
            button.outline = if choice == liquid { ACCENT } else { [0.0; 4] };
            button.outline_width = if choice == liquid { 1.0 } else { 0.0 };
            content.children.push(LayerNode {
                panel: Some(button),
                ..Default::default()
            });
            content.children.push(row_label(
                rect.0,
                if choice {
                    "Liquid Glass"
                } else {
                    "Frosted Glass"
                },
                12.0,
                FG,
                2,
            ));
        }
        content
            .children
            .push(glass_material_preview(area, level, liquid));
        let slider = glass_density_rect(area);
        let [sx, sy, sw, sh] = slider.0;
        // Neutral slider like macOS; white thumb, no blue progress fill.
        content.children.push(LayerNode {
            panel: Some(plate(
                Rect([sx, sy + sh * 0.5 - 2.0, sw, 4.0]),
                2.0,
                [0.78, 0.79, 0.81, 1.0],
            )),
            ..Default::default()
        });
        content.children.push(LayerNode {
            panel: Some(plate(
                Rect([
                    sx + sw * level as f32 / 100.0 - 7.0,
                    sy + sh * 0.5 - 7.0,
                    14.0,
                    14.0,
                ]),
                7.0,
                crate::renderer::theme::CONTROL_THUMB,
            )),
            ..Default::default()
        });
        content.children.push(row_label(
            [preview.0[0], sy + sh - 2.0, sw * 0.5 + 19.0, 19.0],
            "Clear",
            11.0,
            SECONDARY,
            1,
        ));
        content.children.push(row_label(
            [sx + sw * 0.5, sy + sh - 2.0, sw * 0.5 + 19.0, 19.0],
            "Tinted",
            11.0,
            SECONDARY,
            3,
        ));
        let status = feedback
            .or(if self.config.glass.reduce_transparency {
                Some("Reduce transparency is enabled in Launcher; the launcher stays opaque.")
            } else {
                None
            })
            .or(self.system_theme_status.as_deref());
        if let Some(status) = status {
            let available = (area.0[1] + area.0[3] - (my + mh + 4.0)).max(0.0);
            if available >= 18.0 {
                content.children.push(label(
                    [mx + 4.0, my + mh + 4.0, mw - 8.0, available.min(38.0)],
                    status,
                    12.0,
                    SECONDARY,
                ));
            } else if feedback.is_some() {
                content.children.push(label(
                    [mx + 12.0, my + 4.0, mw - 24.0, 24.0],
                    if self.glass_pending() {
                        "Applying glass style…"
                    } else if status.contains("unchanged") || status.contains("not applied") {
                        "Niri profile not applied — enlarge window"
                    } else if status.contains("saved") {
                        "System glass style — saved"
                    } else {
                        "System glass style"
                    },
                    11.0,
                    SECONDARY,
                ));
            }
        }
    }
}
#[cfg(test)]
mod desktop_theme_tests {
    use super::*;
    #[test]
    fn system_scheme_values() {
        assert_eq!(desktop_color_scheme(true), "prefer-dark");
        assert_eq!(desktop_color_scheme(false), "prefer-light");
    }
}
