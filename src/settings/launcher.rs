//! Launcher position, transparency and scrollable control layout.

use super::controls::{
    add_group, add_slider, add_toggle_progress, group_row, label, plate, right_label, row_label,
    slider_rect, toggle_rect,
};
use super::{
    FG, Hit, MUTED, ROW_H, SECONDARY, Settings, contains, group_rect, padded_scroll_limit,
};
use crate::renderer::hierarchy::{LayerNode, Rect};

pub(super) fn position_rect(content: Rect, up: bool) -> Rect {
    let [x, y, w, _] = group_rect(content, 59.0, 2).0;
    Rect([
        x + w - 12.0 - if up { 26.0 } else { 58.0 },
        y + ROW_H + 5.0,
        26.0,
        26.0,
    ])
}

fn launcher_opacity_rect(c: Rect) -> Rect {
    slider_rect(group_row(c, 167.0, 1, 0.0))
}
pub(super) fn launcher_opacity_at(c: Rect, p: [f64; 2]) -> u32 {
    let [x, _, w, _] = launcher_opacity_rect(c).0;
    (35.0 + 65.0 * ((p[0] as f32 - x) / w).clamp(0.0, 1.0)).round() as u32
}
pub(super) fn transparency_row(content: Rect) -> Rect {
    group_row(content, 167.0, 2, 0.0)
}
pub(super) fn launcher_view(c: Rect) -> Rect {
    let [x, y, w, h] = c.0;
    Rect([x, y + 55.0, w, (h - 55.0).max(0.0)])
}
pub(super) fn launcher_limit(c: Rect) -> f32 {
    padded_scroll_limit(662.0 - 55.0, launcher_view(c).0[3])
}
pub(super) fn launcher_scrolled(c: Rect, scroll: f32) -> Rect {
    let [x, y, w, h] = c.0;
    Rect([x, y - scroll.clamp(0.0, launcher_limit(c)), w, h])
}
pub(super) fn launcher_hit(c: Rect, p: [f64; 2], scroll: f32) -> Option<Hit> {
    if !contains(launcher_view(c), p) {
        return None;
    }
    let c = launcher_scrolled(c, scroll);
    for (r, hit) in [
        (position_rect(c, false), Hit::PositionDown),
        (position_rect(c, true), Hit::PositionUp),
        (launcher_opacity_rect(c), Hit::LauncherOpacity),
        (toggle_rect(transparency_row(c)), Hit::ReduceTransparency),
    ] {
        if contains(r, p) {
            return Some(hit);
        }
    }
    None
}

impl Settings {
    pub(super) fn change_position(&mut self, up: bool) {
        // Reload first, so repeated edits use the latest on-disk value.
        let current = crate::config::Config::load().position_percent();
        let next = if up {
            current.saturating_add(5).min(60)
        } else {
            current.saturating_sub(5).max(20)
        };
        match crate::config::save_position(next) {
            Ok(()) => {
                self.config = crate::config::Config::load();
                self.status = Some("Saved. Applies the next time the launcher opens.".into());
            }
            Err(err) => self.status = Some(format!("Could not save: {err}")),
        }
    }

    pub(super) fn toggle_transparency(&mut self) {
        match crate::config::toggle_reduce_transparency() {
            Ok(()) => {
                self.config = crate::config::Config::load();
                self.status = Some("Saved. Applies to the launcher.".into());
            }
            Err(err) => self.status = Some(format!("Could not save: {err}")),
        }
    }

    pub(super) fn launcher_scene(&self, content: &mut LayerNode, area: Rect) {
        let c = launcher_scrolled(area, self.launcher_scroll);
        let view = launcher_view(area);
        let mut body = LayerNode {
            clip: Some(view),
            ..Default::default()
        };
        let width = format!("{} px · fixed", self.config.launcher_width());
        add_group(
            &mut body,
            c,
            59.0,
            "Window",
            &[("Width", &width), ("Vertical position", "")],
            false,
            false,
        );
        let minus = position_rect(c, false);
        let plus = position_rect(c, true);
        let [gx, gy, gw, _] = group_rect(c, 59.0, 2).0;
        let position = format!("{}%", self.config.position_percent());
        let value_left = gx + gw * 0.52;
        body.children.push(right_label(
            [
                value_left,
                gy + ROW_H + 9.0,
                (minus.0[0] - value_left - 9.0).max(1.0),
                24.0,
            ],
            &position,
            13.0,
            SECONDARY,
        ));
        for (rect, target, enabled, symbol) in [
            (
                minus,
                Hit::PositionDown,
                self.config.position_percent() > 20,
                "−",
            ),
            (
                plus,
                Hit::PositionUp,
                self.config.position_percent() < 60,
                "+",
            ),
        ] {
            let [bx, by, bw, bh] = rect.0;
            let fill = if enabled && self.hover == Some(target) {
                [0.28, 0.34, 0.39, 0.20]
            } else {
                [0.28, 0.34, 0.39, 0.08]
            };
            body.children.push(LayerNode {
                panel: Some(plate(rect, 7.0, fill)),
                ..Default::default()
            });
            body.children.push(label(
                [bx + 8.0, by + 2.0, bw - 8.0, bh],
                symbol,
                15.0,
                if enabled { FG } else { MUTED },
            ));
        }
        let p = self.config.glass_params();
        let radius = format!("{:.0} px", p.radius);
        let reduced = self.config.glass.reduce_transparency;
        let opacity = self
            .launcher_opacity_drag
            .unwrap_or((p.base_alpha * 100.0).round() as u32);
        add_group(
            &mut body,
            c,
            167.0,
            "Material",
            &[
                (
                    "Launcher material",
                    if reduced { "Opaque" } else { "Glass" },
                ),
                ("Launcher opacity", ""),
                ("Reduce transparency", ""),
            ],
            false,
            false,
        );
        let slider = launcher_opacity_rect(c);
        add_slider(
            &mut body,
            slider,
            (opacity.saturating_sub(35) as f32 / 65.0).clamp(0.0, 1.0),
            !reduced,
        );
        let [x, y, w, h] = slider.0;
        body.children.push(row_label(
            [x + w + 5.0, y, 52.0, h],
            &format!("{opacity}%"),
            11.0,
            SECONDARY,
            3,
        ));
        add_toggle_progress(
            &mut body,
            toggle_rect(transparency_row(c)),
            self.toggle_progress(3, reduced),
            self.hover == Some(Hit::ReduceTransparency),
        );
        add_group(
            &mut body,
            c,
            311.0,
            "Corners",
            &[
                ("Launcher corner radius", &radius),
                ("Corners", "Continuous"),
            ],
            false,
            false,
        );
        add_group(
            &mut body,
            c,
            419.0,
            "Search & navigation",
            &[
                ("Search sources", "Apps, Files, Clipboard"),
                ("Calculator", "Built-in"),
                ("Mode selector", "Tab"),
                ("Browse results", "Down"),
                ("Close launcher", "Esc"),
            ],
            false,
            false,
        );
        if let Some(status) = &self.status {
            body.children.push(label(
                [gx + 4.0, c.0[1] + 630.0, gw - 8.0, 32.0],
                status,
                12.0,
                SECONDARY,
            ));
        }
        content.children.push(body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_controls_follow_scroll() {
        let c = Rect([0.0, 0.0, 600.0, 400.0]);
        for scroll in [0.0, 60.0, 100.0] {
            let r = launcher_opacity_rect(launcher_scrolled(c, scroll)).0;
            assert_eq!(
                launcher_hit(
                    c,
                    [(r[0] + r[2] * 0.5) as f64, (r[1] + r[3] * 0.5) as f64],
                    scroll
                ),
                Some(Hit::LauncherOpacity)
            );
        }
    }
}
