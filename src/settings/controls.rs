//! Shared rows, labels, sliders, toggles and dropdowns.

use super::{ACCENT, ACCENT_TEXT, FG, GROUP_FILL, MUTED, ROW_H, SECONDARY, Settings, group_rect};
use crate::renderer::hierarchy::{Label, LayerNode, Rect, SceneIcon};
use crate::renderer::panels::Panel;

pub(super) struct Dropdown<'a> {
    pub(super) tone: &'a str,
    pub(super) items: &'a [&'a str],
    pub(super) selected: Option<usize>,
    pub(super) hovered: bool,
    pub(super) hover_item: Option<usize>,
    pub(super) gap: f32,
    pub(super) opacity: f32,
}

pub(super) fn group_row(c: Rect, top: f32, i: usize, scroll: f32) -> Rect {
    let [x, y, w, _] = group_rect(c, top - scroll, 1).0;
    Rect([x, y + i as f32 * ROW_H, w, ROW_H])
}

pub(super) fn page_view(c: Rect) -> Rect {
    let [x, y, w, h] = c.0;
    Rect([x, y + 100.0, w, (h - 100.0).max(0.0)])
}
pub(super) fn action_rect(row: Rect) -> Rect {
    let [x, y, w, h] = row.0;
    Rect([x + w - 132.0, y + 4.0, 120.0, h - 8.0])
}

pub(super) fn toggle_rect(row: Rect) -> Rect {
    let [x, y, w, h] = row.0;
    Rect([x + w - 12.0 - 38.0, y + (h - 22.0) * 0.5, 38.0, 22.0])
}

/// Keep the value column independent of label width. Separators share the group inset.
pub(super) fn add_group(
    root: &mut LayerNode,
    content: Rect,
    top: f32,
    title: &str,
    rows: &[(&str, &str)],
    action: bool,
    hover: bool,
) {
    let [_, y, _, _] = content.0;
    let rect = group_rect(content, top, rows.len());
    let [gx, gy, gw, gh] = rect.0;
    root.children
        .push(label([gx + 4.0, y + top, gw - 8.0, 22.0], title, 13.0, FG));
    let mut surface = plate(
        rect,
        9.0,
        if hover {
            [0.93, 0.93, 0.94, 1.0]
        } else {
            GROUP_FILL
        },
    );
    surface.transition = 0.0;
    let mut group = LayerNode {
        panel: Some(surface),
        ..Default::default()
    };
    let value_x = gx + gw * 0.52;
    for (i, (name, value)) in rows.iter().enumerate() {
        let yy = gy + i as f32 * ROW_H;
        if i > 0 {
            group.children.push(LayerNode {
                panel: Some(plate(
                    Rect([gx + 12.0, yy, gw - 24.0, 1.0]),
                    0.5,
                    [0.28, 0.34, 0.39, 0.085],
                )),
                ..Default::default()
            });
        }
        group.children.push(row_label(
            [gx + 12.0, yy, (value_x - gx - 22.0).max(1.0), ROW_H],
            name,
            14.0,
            FG,
            1,
        ));
        if !value.is_empty() {
            group.children.push(row_label(
                [value_x, yy, (gx + gw - 12.0 - value_x).max(1.0), ROW_H],
                value,
                14.0,
                if action { ACCENT_TEXT } else { SECONDARY },
                3,
            ));
        }
    }
    group.clip = Some(Rect([gx, gy, gw, gh]));
    root.children.push(group);
}
pub(super) fn add_toggle(root: &mut LayerNode, rect: Rect, on: bool, hover: bool) {
    add_toggle_progress(root, rect, if on { 1.0 } else { 0.0 }, hover);
}
pub(super) fn add_toggle_progress(root: &mut LayerNode, rect: Rect, t: f32, hover: bool) {
    let [x, y, w, h] = rect.0;
    let t = t.clamp(0.0, 1.0);
    // Keep the original generous hit target, but use a compact pill track
    // and elongated thumb like the new reference.
    let tw = 34.0_f32.min(w);
    let th = 16.0_f32.min(h);
    let tx = x + w - tw;
    let ty = y + (h - th) * 0.5;
    let off = if hover {
        [0.79, 0.79, 0.81, 1.0]
    } else {
        [0.85, 0.85, 0.86, 1.0]
    };
    let on = if hover {
        [0.13, 0.36, 0.78, 1.0]
    } else {
        ACCENT
    };
    let fill = std::array::from_fn(|i| off[i] + (on[i] - off[i]) * t);
    let mut track = plate(Rect([tx, ty, tw, th]), th * 0.5, fill);
    track.transition = 0.0;
    track.outline = [0.0, 0.0, 0.0, 0.04];
    track.outline_width = 0.6;
    root.children.push(LayerNode {
        panel: Some(track),
        ..Default::default()
    });
    let kh = th - 4.0;
    let kw = kh + 6.0;
    let kx = tx + 2.0 + (tw - kw - 4.0) * t;
    let ky = ty + 2.0;
    let mut shadow = plate(
        Rect([kx, ky + 0.7, kw, kh]),
        kh * 0.5,
        [0.0, 0.0, 0.0, 0.14],
    );
    shadow.transition = 0.0;
    shadow.shadow_softness = 2.0;
    root.children.push(LayerNode {
        panel: Some(shadow),
        ..Default::default()
    });
    let mut knob = plate(
        Rect([kx, ky, kw, kh]),
        kh * 0.5,
        crate::renderer::theme::CONTROL_THUMB,
    );
    knob.transition = 0.0;
    knob.outline = [0.0, 0.0, 0.0, 0.05];
    knob.outline_width = 0.5;
    root.children.push(LayerNode {
        panel: Some(knob),
        ..Default::default()
    });
}

pub(super) fn slider_rect(row: Rect) -> Rect {
    let [x, y, w, h] = row.0;
    let left = x + w * 0.52;
    Rect([
        left,
        y + (h - 18.0) * 0.5,
        (x + w - 76.0 - left).max(16.0),
        18.0,
    ])
}

pub(super) fn add_slider(root: &mut LayerNode, r: Rect, v: f32, enabled: bool) {
    let [x, y, w, h] = r.0;
    let v = v.clamp(0.0, 1.0);
    let mid = y + h * 0.5;
    let track = [0.78, 0.79, 0.81, 1.0];
    root.children.push(LayerNode {
        panel: Some(plate(Rect([x, mid - 2.0, w, 4.0]), 2.0, track)),
        ..Default::default()
    });
    if v > 0.0 {
        root.children.push(LayerNode {
            panel: Some(plate(
                Rect([x, mid - 2.0, (w * v).max(0.1), 4.0]),
                2.0,
                if enabled { ACCENT } else { track },
            )),
            ..Default::default()
        });
    }
    root.children.push(LayerNode {
        panel: Some(plate(
            Rect([x + w * v - 7.0, mid - 7.0, 14.0, 14.0]),
            7.0,
            if enabled {
                crate::renderer::theme::CONTROL_THUMB
            } else {
                [0.87, 0.87, 0.88, 1.0]
            },
        )),
        ..Default::default()
    });
}

pub(super) const DROPDOWN_ROW: f32 = 24.0;

pub(super) fn dropdown_surface(header: Rect, gap: f32) -> Rect {
    let [x, y, w, h] = header.0;
    Rect([x, y, w, h + gap.max(0.0)])
}

pub(super) fn dropdown_item(rect: Rect, i: usize) -> Rect {
    let [x, y, w, _] = rect.0;
    Rect([
        x + 3.0,
        y + 5.0 + i as f32 * DROPDOWN_ROW,
        w - 6.0,
        DROPDOWN_ROW,
    ])
}

pub(super) fn search_label(rect: Rect, query: &str, focused: bool) -> LayerNode {
    let [x, y, w, h] = rect.0;
    let placeholder = query.is_empty() && !focused;
    let mut node = label(
        [x + 30.0, y, w - 56.0, h],
        if placeholder { "Search" } else { query },
        13.0,
        if placeholder { SECONDARY } else { FG },
    );
    node.label.as_mut().unwrap().input_caret = Some(focused);
    node
}
pub(super) fn row_label(
    rect: [f32; 4],
    text: &str,
    font_size: f32,
    color: [u8; 4],
    align: u8,
) -> LayerNode {
    let mut n = label(rect, text, font_size, color);
    n.label.as_mut().unwrap().row_align = align;
    n
}
pub(super) fn label(rect: [f32; 4], text: &str, font_size: f32, color: [u8; 4]) -> LayerNode {
    LayerNode {
        label: Some(Label {
            text: text.into(),
            rect: Rect(rect),
            font_size,
            color,
            input_caret: None,
            row_align: 0,
            align_right: false,
        }),
        ..Default::default()
    }
}
pub(super) fn right_label(rect: [f32; 4], text: &str, font_size: f32, color: [u8; 4]) -> LayerNode {
    LayerNode {
        label: Some(Label {
            text: text.into(),
            rect: Rect(rect),
            font_size,
            color,
            input_caret: None,
            row_align: 0,
            align_right: true,
        }),
        ..Default::default()
    }
}
pub(super) fn plate(rect: Rect, radius: f32, fill: [f32; 4]) -> Panel {
    Panel {
        rect: rect.0,
        radius,
        transition: 1.0,
        fill,
        outline: [0.0; 4],
        outline_width: 0.0,
        opacity: 1.0,
        shadow_softness: 0.0,
        glass: 0.0,
    }
}
// Compact glass material for the two header controls only. Use one
// continuous capsule so the arrows do not have individual reflective edges.
pub(super) fn glass_control(rect: Rect, focused: bool, level: u32, liquid: bool) -> [LayerNode; 2] {
    let radius = rect.0[3] * 0.5;
    let density = level.min(100) as f32 / 100.0;
    // Liquid stays close to the backdrop instead of looking like a painted
    // grey pill. Keep the existing Frosted tint curve unchanged.
    let tint = if liquid {
        0.04 + 0.16 * density
    } else {
        0.20 + 0.52 * density
    };
    let fill = if liquid {
        [0.85, 0.86, 0.88, tint]
    } else {
        [1.0, 1.0, 1.0, tint]
    };
    let mut glass = plate(rect, radius, fill);
    glass.transition = 0.0;
    // Nonzero opts into the two-pass backdrop renderer. Values above 0.6
    // select the Liquid optical path; Frosted performs only Gaussian blur.
    glass.glass = if liquid { 0.88 } else { 0.35 };
    // The Liquid contour is produced by the optical shader. Do not stack a
    // uniform outline on top of it (the blue keyboard-focus ring is retained).
    glass.outline = if focused {
        ACCENT
    } else if liquid {
        [0.0; 4]
    } else {
        [0.0, 0.0, 0.0, 0.12]
    };
    glass.outline_width = if focused {
        1.0
    } else if liquid {
        0.0
    } else {
        0.7
    };
    let mut shadow = control_shadow(rect, radius);
    if let Some(p) = shadow.panel.as_mut() {
        p.fill[3] = if liquid { 0.012 } else { 0.022 };
        if liquid {
            p.shadow_softness = 7.0;
        }
    }
    [
        shadow,
        LayerNode {
            panel: Some(glass),
            ..Default::default()
        },
    ]
}

fn control_shadow(rect: Rect, radius: f32) -> LayerNode {
    let [x, y, w, h] = rect.0;
    let mut shadow = plate(Rect([x, y + 1.0, w, h]), radius, [0.0, 0.0, 0.0, 0.03213]);
    shadow.transition = 0.0;
    shadow.shadow_softness = 12.0;
    LayerNode {
        panel: Some(shadow),
        ..Default::default()
    }
}
// Clip the common capsule silhouette to one half. The internal boundary
// is straight, not the rounded end of a separate button.

impl Settings {
    pub fn toggles_animating(&self) -> bool {
        self.toggle_visual
            .as_ref()
            .is_some_and(|v| v.iter().any(|x| x.active()))
    }
    pub fn poll_toggles(&mut self) -> bool {
        let prefs = &self.config.notifications;
        let targets = [
            self.audio.as_ref().is_some_and(|a| a.muted(false)),
            self.audio.as_ref().is_some_and(|a| a.muted(true)),
            self.config.sound.interface_sounds,
            self.config.glass.reduce_transparency,
            prefs.enabled,
            prefs.sounds,
            prefs.dnd,
            prefs.history,
            prefs.previews,
            prefs.reduce_motion,
        ];
        let visual = self
            .toggle_visual
            .get_or_insert_with(|| targets.map(crate::animation::ToggleMotion::new));
        let now = std::time::Instant::now();
        let mut changed = false;
        for (v, on) in visual.iter_mut().zip(targets) {
            changed |= v.update(on, now);
        }
        changed
    }

    pub(super) fn toggle_progress(&self, i: usize, on: bool) -> f32 {
        self.toggle_visual
            .map_or(if on { 1.0 } else { 0.0 }, |v| v[i].value)
    }

    // Shared Sound/Notifications overlay: one surface, same typography,
    // shadow, arrow, checkmark and reveal animation.
    pub(super) fn dropdown_picker(root: &mut LayerNode, header: Rect, menu: Dropdown<'_>) {
        let Dropdown {
            tone,
            items,
            selected,
            hovered,
            hover_item,
            gap,
            opacity,
        } = menu;
        let [x, y, w, h] = header.0;
        let list_height = DROPDOWN_ROW * items.len() as f32 + 10.0;
        let rect = dropdown_surface(header, gap);
        if opacity > 0.0 {
            let mut shadow = control_shadow(rect, 6.0);
            shadow.panel.as_mut().unwrap().opacity = opacity;
            root.children.push(shadow);
        }
        let mut surface = plate(
            rect,
            6.0,
            if hovered && gap <= 0.01 {
                [0.94, 0.94, 0.95, 1.0]
            } else {
                [1.0; 4]
            },
        );
        surface.transition = 0.0;
        surface.outline = [0.0, 0.0, 0.0, 0.055];
        surface.outline_width = 0.6;
        let mut control = LayerNode {
            panel: Some(surface),
            ..Default::default()
        };
        control
            .children
            .push(row_label([x + 8.0, y, w - 32.0, h], tone, 13.0, FG, 2));
        let arrow = Rect([x + w - 22.0, y + (h - 16.0) * 0.5, 16.0, 16.0]);
        let mut arrow_bg = plate(arrow, 5.0, [0.91, 0.91, 0.92, 1.0]);
        arrow_bg.transition = 0.0;
        control.children.push(LayerNode {
            panel: Some(arrow_bg),
            ..Default::default()
        });
        let [ax, ay, aw, ah] = arrow.0;
        // The existing single down chevron has a centered 16x16 viewBox.
        let icon_size = 14.0;
        let icon_rect = Rect([
            ax + (aw - icon_size) * 0.5,
            ay + (ah - icon_size) * 0.5,
            icon_size,
            icon_size,
        ]);
        control.children.push(LayerNode {
            icon: Some(SceneIcon {
                name: "filetype:settings-dropdown".into(),
                rect: icon_rect,
                opacity: 1.0,
            }),
            ..Default::default()
        });
        if gap > 0.01 && opacity > 0.0 {
            let rect = Rect([x, y + h, w, list_height]);
            // Inset the viewport from the rounded outer edge. No separate
            // panel, shadow or border between header and options.
            let clip = Rect([
                x + 2.0,
                y + h,
                w - 4.0,
                (gap - 2.0).max(0.0).min(list_height),
            ]);
            let mut list = LayerNode {
                clip: Some(clip),
                blur: 3.0 * (1.0 - opacity),
                ..Default::default()
            };
            list.transform.opacity = opacity;
            for (i, name) in items.iter().enumerate() {
                let r = dropdown_item(rect, i);
                let [_, ry, _, rh] = r.0;
                let hovered = hover_item == Some(i);
                if hovered {
                    let mut fill = plate(r, 4.0, ACCENT);
                    fill.transition = 0.0;
                    list.children.push(LayerNode {
                        panel: Some(fill),
                        ..Default::default()
                    });
                }
                let color = if hovered { [255; 4] } else { FG };
                // Share the header's text column; the checkmark occupies
                // the trailing accessory column beneath the chevron.
                list.children
                    .push(row_label([x + 8.0, ry, w - 32.0, rh], name, 13.0, color, 2));
                if selected == Some(i) {
                    list.children
                        .push(row_label([ax, ry, aw, rh], "✓", 12.0, color, 2));
                }
            }
            control.children.push(list);
        }
        root.children.push(control);
    }
}

/// Two button styles are shared across the sound, display, wallpaper and notification pages.
pub(super) enum ButtonStyle {
    Outlined,
    Filled,
}

pub(super) fn add_button(
    root: &mut LayerNode,
    r: Rect,
    name: &str,
    enabled: bool,
    hover: bool,
    style: ButtonStyle,
) {
    let [x, y, w, h] = r.0;
    let active = enabled && hover;
    let (fill, font_size, disabled) = match style {
        ButtonStyle::Outlined => (
            if active {
                [0.88, 0.91, 0.96, 1.0]
            } else {
                [0.985, 0.985, 0.99, 1.0]
            },
            11.0,
            MUTED,
        ),
        ButtonStyle::Filled => (
            if active {
                [0.84, 0.84, 0.86, 1.0]
            } else {
                [0.91, 0.91, 0.92, 1.0]
            },
            12.0,
            SECONDARY,
        ),
    };
    let mut surface = plate(r, 5.0, fill);
    surface.transition = 0.0;
    if matches!(style, ButtonStyle::Outlined) {
        surface.outline = [0.0, 0.0, 0.0, 0.065];
        surface.outline_width = 0.6;
    }
    root.children.push(LayerNode {
        panel: Some(surface),
        ..Default::default()
    });
    root.children.push(row_label(
        [x + 3.0, y, w - 6.0, h],
        name,
        font_size,
        if enabled { FG } else { disabled },
        2,
    ));
}
