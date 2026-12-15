//! Monitor arrangement, resolution, scale and confirmation controls.

use super::controls::{
    ButtonStyle, DROPDOWN_ROW, Dropdown, action_rect, add_button, add_group, dropdown_item,
    dropdown_surface, group_row, label, page_view, plate, row_label,
};
use super::{
    ACCENT, ACCENT_TEXT, FG, GROUP_FILL, Hit, Page, ROW_H, SECONDARY, Settings, contains,
    group_rect, layout, padded_scroll_limit,
};
use crate::renderer::hierarchy::{LayerNode, Rect};

// Keep actual logical monitor proportions and relative positions, including
// negative compositor coordinates, in a small read-only arrangement preview.
fn display_map_rects(frame: Rect, outputs: &[crate::displays::Output]) -> Vec<Rect> {
    if outputs.is_empty() {
        return Vec::new();
    }
    let min_x = outputs
        .iter()
        .map(|o| o.x as f32)
        .fold(f32::INFINITY, f32::min);
    let min_y = outputs
        .iter()
        .map(|o| o.y as f32)
        .fold(f32::INFINITY, f32::min);
    let max_x = outputs
        .iter()
        .map(|o| o.x as f32 + o.width as f32)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = outputs
        .iter()
        .map(|o| o.y as f32 + o.height as f32)
        .fold(f32::NEG_INFINITY, f32::max);
    let width = (max_x - min_x).max(1.0);
    let height = (max_y - min_y).max(1.0);
    let [x, y, w, h] = frame.0;
    let scale = (w / width).min(h / height).max(0.0);
    let ox = x + (w - width * scale) * 0.5;
    let oy = y + (h - height * scale) * 0.5;
    outputs
        .iter()
        .map(|o| {
            Rect([
                ox + (o.x as f32 - min_x) * scale,
                oy + (o.y as f32 - min_y) * scale,
                o.width as f32 * scale,
                o.height as f32 * scale,
            ])
        })
        .collect()
}

impl Settings {
    pub fn displays_active(&self) -> bool {
        self.page == Page::Displays || self.displays.pending()
    }
    pub fn displays_animating(&self) -> bool {
        self.display_motion.active()
    }
    pub fn poll_displays(&mut self) -> bool {
        let changed = self.displays.poll(self.page == Page::Displays);
        let animated = self.display_motion.tick(std::time::Instant::now());
        if !self.display_motion.open && !self.display_motion.active() {
            self.display_menu = None;
        }
        changed || animated
    }
    fn display_list_top(&self) -> f32 {
        if self.displays.outputs.is_empty() {
            110.0
        } else {
            250.0
        }
    }
    fn display_top(&self) -> f32 {
        self.display_list_top() + 50.0 + ROW_H * self.displays.outputs.len().max(1) as f32
    }
    fn display_map(&self, c: Rect, scroll: f32) -> Vec<Rect> {
        let [x, y, w, _] = group_rect(c, 110.0 - scroll, 1).0;
        let frame = Rect([x + 16.0, y + 4.0, w - 32.0, 98.0]);
        display_map_rects(frame, &self.displays.outputs)
    }
    fn display_header(&self, c: Rect, kind: usize, scroll: f32) -> Rect {
        let [x, y, w, h] = group_row(c, self.display_top(), kind, scroll).0;
        let width = (w * 0.46).clamp(100.0, 180.0);
        Rect([x + w - 12.0 - width, y + 4.0, width, h - 8.0])
    }
    fn display_choices(&self, kind: usize) -> Vec<crate::displays::Choice> {
        self.displays
            .output()
            .map_or_else(Vec::new, |o| crate::displays::choices(o, kind))
    }
    pub(super) fn display_limit(&self, c: Rect) -> f32 {
        let top = self.display_top();
        let mut end = top + 23.0 + ROW_H * 7.0 + 45.0;
        if let Some(kind) = self.display_menu {
            end = end.max(
                top + 23.0
                    + ROW_H * (kind + 1) as f32
                    + DROPDOWN_ROW * self.display_choices(kind).len() as f32
                    + 20.0,
            );
        }
        padded_scroll_limit(end - 100.0, page_view(c).0[3])
    }
    fn display_confirm(c: Rect, keep: bool) -> Rect {
        let [x, y, w, _] = group_rect(c, 59.0, 1).0;
        Rect([
            x + w - if keep { 100.0 } else { 204.0 },
            y - 18.0,
            96.0,
            28.0,
        ])
    }
    pub(super) fn open_display_menu(&mut self, size: [u32; 2], kind: usize) {
        if self.displays.busy() {
            return;
        }
        if self.display_menu == Some(kind) && self.display_motion.open {
            self.close_display_menu();
            return;
        }
        let choices = self.display_choices(kind);
        if choices.is_empty() {
            return;
        }
        self.display_menu = Some(kind);
        self.display_motion = Default::default();
        let height = DROPDOWN_ROW * choices.len() as f32 + 10.0;
        self.display_motion
            .set_open(true, height, std::time::Instant::now());
        self.hover = None;
        if let Some(l) = layout(size) {
            let view = page_view(l.content);
            let header = self.display_header(l.content, kind, self.display_scroll);
            let excess =
                (header.0[1] + header.0[3] + height + 8.0 - view.0[1] - view.0[3]).max(0.0);
            let max_shift = (header.0[1] - view.0[1] - 4.0).max(0.0);
            let limit = self.display_limit(l.content);
            self.scroll_motion[4].wheel(
                self.display_scroll,
                excess.min(max_shift) / 3.0,
                limit,
                std::time::Instant::now(),
            );
        }
    }
    pub(super) fn close_display_menu(&mut self) {
        if let Some(kind) = self.display_menu {
            let h = DROPDOWN_ROW * self.display_choices(kind).len() as f32 + 10.0;
            self.display_motion
                .set_open(false, h, std::time::Instant::now());
        }
        self.hover = None;
    }
    pub(super) fn choose_display(&mut self, i: usize) {
        if !self.display_motion.open {
            return;
        }
        if let Some(kind) = self.display_menu
            && let Some(choice) = self.display_choices(kind).get(i)
        {
            if kind == 2 && choice.value == "custom" {
                if let Some(o) = self.displays.output() {
                    self.display_custom =
                        Some((o.name.clone(), crate::displays::scale_text(o.scale)));
                }
                self.search_focused = false;
                self.notification_search_focused = false;
                self.display_menu = None;
                self.display_motion = Default::default();
                self.hover = None;
                return;
            }
            let field = match kind {
                0 | 1 => "mode",
                2 => "scale",
                _ => "transform",
            };
            if self
                .displays
                .output()
                .is_some_and(|o| !crate::displays::selected(o, kind, choice))
            {
                self.displays.start(field, &choice.value);
            }
        }
        self.display_menu = None;
        self.display_motion = Default::default();
        self.hover = None;
    }
    fn custom_scale_rect(c: Rect) -> Rect {
        let [x, y, _w, h] = Self::display_confirm(c, false).0;
        Rect([x - 104.0, y, 96.0, h])
    }
    pub(super) fn apply_custom_scale(&mut self) {
        let Some((name, text)) = self.display_custom.as_ref() else {
            return;
        };
        let Some(scale) = crate::displays::custom_scale(text) else {
            return;
        };
        let Some(o) = self.displays.output().filter(|o| &o.name == name) else {
            self.display_custom = None;
            self.displays.status = Some("Display changed or disconnected".into());
            return;
        };
        let changed = (o.scale - scale).abs() >= 0.001;
        self.display_custom = None;
        self.hover = None;
        if changed {
            self.displays.start("scale", &scale.to_string());
        }
    }
    pub(super) fn display_hit(&self, c: Rect, p: [f64; 2]) -> Option<Hit> {
        if self.display_custom.is_some() {
            if contains(Self::custom_scale_rect(c), p) {
                return Some(Hit::DisplayCustomInput);
            }
            if contains(Self::display_confirm(c, false), p) {
                return Some(Hit::DisplayCustomCancel);
            }
            if contains(Self::display_confirm(c, true), p) {
                return Some(Hit::DisplayCustomApply);
            }
            return None;
        }
        if self.displays.busy() {
            if self.displays.deadline.is_some() {
                if contains(Self::display_confirm(c, true), p) {
                    return Some(Hit::DisplayKeep);
                }
                if contains(Self::display_confirm(c, false), p) {
                    return Some(Hit::DisplayRevert);
                }
            }
            return None;
        }
        let view = page_view(c);
        if !contains(view, p) {
            return None;
        }
        let scroll = self.display_scroll.min(self.display_limit(c));
        if let Some(kind) = self.display_menu {
            let header = self.display_header(c, kind, scroll);
            if contains(header, p) {
                return Some(Hit::DisplayPicker(kind));
            }
            let [x, y, w, h] = header.0;
            let height = DROPDOWN_ROW * self.display_choices(kind).len() as f32 + 10.0;
            let rect = Rect([x, y + h, w, height]);
            if self.display_motion.open
                && contains(
                    Rect([
                        x + 2.0,
                        y + h,
                        w - 4.0,
                        (self.display_motion.gap - 2.0).max(0.0),
                    ]),
                    p,
                )
            {
                for i in 0..self.display_choices(kind).len() {
                    if contains(dropdown_item(rect, i), p) {
                        return Some(Hit::DisplayItem(i));
                    }
                }
            }
            if self.display_motion.open
                || contains(dropdown_surface(header, self.display_motion.gap), p)
            {
                return Some(Hit::DisplayDismiss);
            }
        }
        for (i, r) in self.display_map(c, scroll).into_iter().enumerate() {
            if contains(r, p) {
                return Some(Hit::DisplaySelect(i));
            }
        }
        for i in 0..self.displays.outputs.len() {
            if contains(group_row(c, self.display_list_top(), i, scroll), p) {
                return Some(Hit::DisplaySelect(i));
            }
        }
        if self.displays.output().is_some() {
            for i in 0..4 {
                if contains(self.display_header(c, i, scroll), p) {
                    return Some(Hit::DisplayPicker(i));
                }
            }
        }
        if contains(
            action_rect(group_row(
                c,
                self.display_top() + ROW_H * 4.0 + 36.0,
                2,
                scroll,
            )),
            p,
        ) {
            return Some(Hit::DisplayRefresh);
        }
        None
    }
    fn display_picker(
        &self,
        root: &mut LayerNode,
        c: Rect,
        kind: usize,
        scroll: f32,
        gap: f32,
        opacity: f32,
    ) {
        let Some(o) = self.displays.output() else {
            return;
        };
        let choices = self.display_choices(kind);
        let items: Vec<_> = choices.iter().map(|v| v.label.as_str()).collect();
        let selected = choices
            .iter()
            .position(|v| crate::displays::selected(o, kind, v));
        let scale_label = format!("{}%", crate::displays::scale_text(o.scale));
        let current = if kind == 2 {
            scale_label.as_str()
        } else {
            selected
                .and_then(|i| items.get(i))
                .copied()
                .unwrap_or("Unknown")
        };
        let hover = match self.hover {
            Some(Hit::DisplayItem(i)) if self.display_menu == Some(kind) => Some(i),
            _ => None,
        };
        Self::dropdown_picker(
            root,
            self.display_header(c, kind, scroll),
            Dropdown {
                tone: current,
                items: &items,
                selected,
                hovered: self.hover == Some(Hit::DisplayPicker(kind)),
                hover_item: hover,
                gap,
                opacity,
            },
        );
    }
    pub(super) fn display_scene(&self, root: &mut LayerNode, c: Rect) {
        let view = page_view(c);
        let scroll = self.display_scroll.min(self.display_limit(c));
        let mut body = LayerNode {
            clip: Some(view),
            ..Default::default()
        };
        let top = self.display_top();
        if self.displays.outputs.is_empty() {
            let message = if !self.displays.ready {
                "Loading displays…"
            } else {
                "No active displays"
            };
            add_group(
                &mut body,
                c,
                110.0 - scroll,
                "Displays",
                &[(message, "")],
                false,
                false,
            );
        } else {
            let [mx, my, mw, _] = group_rect(c, 110.0 - scroll, 1).0;
            body.children.push(label(
                [mx + 4.0, my - 23.0, mw - 8.0, 22.0],
                "Display arrangement",
                13.0,
                FG,
            ));
            let mut background = plate(Rect([mx, my, mw, 110.0]), 9.0, GROUP_FILL);
            background.transition = 0.0;
            body.children.push(LayerNode {
                panel: Some(background),
                ..Default::default()
            });
            for (i, r) in self.display_map(c, scroll).into_iter().enumerate() {
                let o = &self.displays.outputs[i];
                let selected = self.displays.output().is_some_and(|d| d.name == o.name);
                let [x, y, w, h] = r.0;
                let mut screen = plate(
                    r,
                    5.0,
                    if selected {
                        [0.75, 0.84, 0.96, 1.0]
                    } else {
                        [0.87, 0.88, 0.90, 1.0]
                    },
                );
                screen.transition = 0.0;
                screen.outline = if selected {
                    ACCENT
                } else {
                    [0.0, 0.0, 0.0, 0.12]
                };
                screen.outline_width = if selected { 1.5 } else { 0.8 };
                body.children.push(LayerNode {
                    panel: Some(screen),
                    ..Default::default()
                });
                if w > 40.0 && h > 18.0 {
                    body.children
                        .push(row_label([x + 2.0, y, w - 4.0, h], &o.name, 11.0, FG, 2));
                }
            }
            let [x, y, w, h] = group_rect(
                c,
                self.display_list_top() - scroll,
                self.displays.outputs.len(),
            )
            .0;
            body.children.push(label(
                [x + 4.0, y - 23.0, w - 8.0, 22.0],
                "Connected displays",
                13.0,
                FG,
            ));
            let mut surface = plate(Rect([x, y, w, h]), 9.0, GROUP_FILL);
            surface.transition = 0.0;
            body.children.push(LayerNode {
                panel: Some(surface),
                ..Default::default()
            });
            for (i, o) in self.displays.outputs.iter().enumerate() {
                let r = group_row(c, self.display_list_top(), i, scroll);
                let [x, y, w, h] = r.0;
                let active = self.displays.output().is_some_and(|d| d.name == o.name);
                if active || self.hover == Some(Hit::DisplaySelect(i)) {
                    let mut p = plate(
                        Rect([x + 2.0, y + 2.0, w - 4.0, h - 4.0]),
                        5.0,
                        [0.87, 0.87, 0.89, 1.0],
                    );
                    p.transition = 0.0;
                    body.children.push(LayerNode {
                        panel: Some(p),
                        ..Default::default()
                    });
                }
                body.children.push(row_label(
                    [x + 12.0, y, w - 52.0, h],
                    &o.title(),
                    13.0,
                    FG,
                    1,
                ));
                if active {
                    body.children.push(row_label(
                        [x + w - 34.0, y, 22.0, h],
                        "✓",
                        14.0,
                        ACCENT_TEXT,
                        2,
                    ));
                }
            }
            add_group(
                &mut body,
                c,
                top - scroll,
                "Display settings",
                &[
                    ("Resolution", ""),
                    ("Refresh rate", ""),
                    ("Scale", ""),
                    ("Rotation", ""),
                ],
                false,
                false,
            );
            for kind in 0..4 {
                if self.display_menu != Some(kind) {
                    self.display_picker(&mut body, c, kind, scroll, 0.0, 0.0);
                }
            }
        }
        let o = self.displays.output();
        let logical = o.map_or("—".into(), |o| format!("{} × {}", o.width, o.height));
        let vrr = o.map_or("—", |o| {
            if !o.vrr_supported {
                "Unsupported"
            } else if o.vrr_enabled {
                "On"
            } else {
                "Off"
            }
        });
        add_group(
            &mut body,
            c,
            top + ROW_H * 4.0 + 36.0 - scroll,
            "Advanced",
            &[
                ("Logical resolution", &logical),
                ("Variable refresh rate", vrr),
                ("Detect displays", ""),
            ],
            false,
            false,
        );
        add_button(
            &mut body,
            action_rect(group_row(c, top + ROW_H * 4.0 + 36.0, 2, scroll)),
            "Refresh",
            !self.displays.busy(),
            self.hover == Some(Hit::DisplayRefresh),
            ButtonStyle::Outlined,
        );
        root.children.push(body);
        let limit = self.display_limit(c);
        if limit > 0.0 {
            let [x, y, w, h] = view.0;
            let thumb = (h * h / (h + limit)).max(20.0).min(h);
            root.children.push(LayerNode {
                panel: Some(plate(
                    Rect([x + w - 5.0, y + (h - thumb) * scroll / limit, 3.0, thumb]),
                    1.5,
                    [0.28, 0.34, 0.39, 0.25],
                )),
                ..Default::default()
            });
        }
        if let Some(kind) = self.display_menu {
            let mut overlay = LayerNode {
                clip: Some(view),
                ..Default::default()
            };
            self.display_picker(
                &mut overlay,
                c,
                kind,
                scroll,
                self.display_motion.gap,
                self.display_motion.opacity(),
            );
            root.children.push(overlay);
        }
        let [x, y, w, _] = group_rect(c, 59.0, 1).0;
        if let Some((_, input)) = self.display_custom.as_ref() {
            let valid = crate::displays::custom_scale(input).is_some();
            let rect = Self::custom_scale_rect(c);
            let [fx, fy, fw, fh] = rect.0;
            let mut field = plate(rect, 5.0, [1.0; 4]);
            field.transition = 0.0;
            field.outline = if valid { ACCENT } else { [0.8, 0.2, 0.2, 1.0] };
            field.outline_width = 1.0;
            root.children.push(LayerNode {
                panel: Some(field),
                ..Default::default()
            });
            let mut text = label([fx + 8.0, fy, fw - 28.0, fh], input, 13.0, FG);
            text.label.as_mut().unwrap().input_caret = Some(true);
            root.children.push(text);
            root.children.push(row_label(
                [fx + fw - 22.0, fy, 18.0, fh],
                "%",
                12.0,
                SECONDARY,
                2,
            ));
            root.children.push(row_label(
                [x + 4.0, y - 18.0, (fx - x - 12.0).max(1.0), 28.0],
                "Custom scale (75–300%)",
                12.0,
                if valid { FG } else { SECONDARY },
                1,
            ));
            add_button(
                root,
                Self::display_confirm(c, false),
                "Cancel",
                true,
                self.hover == Some(Hit::DisplayCustomCancel),
                ButtonStyle::Outlined,
            );
            add_button(
                root,
                Self::display_confirm(c, true),
                "Apply",
                valid,
                self.hover == Some(Hit::DisplayCustomApply),
                ButtonStyle::Outlined,
            );
        } else if self.displays.busy() {
            let status = if let Some(deadline) = self.displays.deadline {
                format!(
                    "Keep changes? {} s",
                    deadline
                        .saturating_duration_since(std::time::Instant::now())
                        .as_secs()
                        + 1
                )
            } else {
                "Applying display change…".into()
            };
            root.children.push(row_label(
                [x + 4.0, y - 18.0, (w - 214.0).max(1.0), 28.0],
                &status,
                12.0,
                FG,
                1,
            ));
            if self.displays.deadline.is_some() {
                add_button(
                    root,
                    Self::display_confirm(c, false),
                    "Revert",
                    true,
                    self.hover == Some(Hit::DisplayRevert),
                    ButtonStyle::Outlined,
                );
                add_button(
                    root,
                    Self::display_confirm(c, true),
                    "Keep",
                    true,
                    self.hover == Some(Hit::DisplayKeep),
                    ButtonStyle::Outlined,
                );
            }
        } else {
            let status = self
                .displays
                .error
                .as_deref()
                .or(self.displays.status.as_deref())
                .unwrap_or("Changes apply to this session");
            root.children.push(row_label(
                [x + 4.0, y - 18.0, w - 8.0, 28.0],
                status,
                12.0,
                SECONDARY,
                1,
            ));
        }
    }
}
