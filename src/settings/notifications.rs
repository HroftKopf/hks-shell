//! Notifications, app permissions, dropdowns and focus mode.

use super::controls::{
    ButtonStyle, DROPDOWN_ROW, Dropdown, action_rect, add_button, add_group, add_toggle_progress,
    dropdown_item, dropdown_surface, group_row, label, page_view, plate, row_label, search_label,
    toggle_rect,
};
use super::{
    ACCENT, FG, GROUP_FILL, Hit, Page, ROW_H, SECONDARY, Settings, WINDOW_FILL, contains,
    group_rect, layout, padded_scroll_limit,
};
use crate::renderer::hierarchy::{LayerNode, Rect, SceneIcon};

mod scene;
const NOTIFICATION_POSITIONS: [(&str, &str); 4] = [
    ("top-right", "Top right"),
    ("top-left", "Top left"),
    ("bottom-right", "Bottom right"),
    ("bottom-left", "Bottom left"),
];
const NOTIFICATION_DURATIONS: [(&str, u32); 7] = [
    ("3 seconds", 3),
    ("5 seconds", 5),
    ("8 seconds", 8),
    ("10 seconds", 10),
    ("15 seconds", 15),
    ("30 seconds", 30),
    ("60 seconds", 60),
];
const NOTIFICATION_COUNTS: [&str; 3] = ["1", "2", "3"];
#[derive(Default)]
pub(super) struct NotificationMenu {
    kind: Option<usize>,
    pub(super) animation: crate::animation::DropdownMotion,
}
impl NotificationMenu {
    pub(super) fn set_open(&mut self, open: bool) {
        if let Some(kind) = self.kind {
            self.animation.set_open(
                open,
                notification_menu_height(kind),
                std::time::Instant::now(),
            );
        }
    }
    fn tick(&mut self, now: std::time::Instant) -> bool {
        let changed = self.animation.tick(now);
        if !self.animation.open && !self.animation.active() {
            self.kind = None;
        }
        changed
    }
    fn gap(&self) -> f32 {
        self.animation.gap
    }
}
fn notification_menu_items(kind: usize) -> Vec<&'static str> {
    match kind {
        0 => NOTIFICATION_POSITIONS
            .iter()
            .map(|(_, label)| *label)
            .collect(),
        1 => NOTIFICATION_DURATIONS
            .iter()
            .map(|(label, _)| *label)
            .collect(),
        _ => NOTIFICATION_COUNTS.to_vec(),
    }
}
fn notification_menu_height(kind: usize) -> f32 {
    DROPDOWN_ROW * notification_menu_items(kind).len() as f32 + 10.0
}
fn notification_menu_hit(
    kind: usize,
    header: Rect,
    open: bool,
    phase: f32,
    gap: f32,
    p: [f64; 2],
) -> Option<Hit> {
    if !open && gap <= 0.01 {
        return None;
    }
    if contains(header, p) {
        return Some(notification_picker_hit(kind));
    }
    let [x, y, w, h] = header.0;
    let height = notification_menu_height(kind);
    let rect = Rect([x, y + h, w, height]);
    let visible = Rect([x + 2.0, y + h, w - 4.0, (gap - 2.0).max(0.0).min(height)]);
    if open && phase > 0.35 && contains(visible, p) {
        for i in 0..notification_menu_items(kind).len() {
            if contains(dropdown_item(rect, i), p) {
                return Some(Hit::NotificationMenuItem(i));
            }
        }
    }
    if open || contains(dropdown_surface(header, gap), p) {
        Some(Hit::NotificationMenuDismiss)
    } else {
        None
    }
}
fn notification_picker_hit(kind: usize) -> Hit {
    match kind {
        0 => Hit::NotificationPosition,
        1 => Hit::NotificationDuration,
        _ => Hit::NotificationCount,
    }
}

const APP_PERMISSION_LABELS: [&str; 4] = [
    "Allow notifications",
    "Play sounds",
    "Show banners",
    "Keep history",
];
fn app_flags(app: &crate::config::NotificationApp) -> [bool; 4] {
    [app.enabled, app.sounds, app.banners, app.history]
}
pub(super) struct AppDisclosure {
    phase: f32,
    track: Option<crate::animation::Track>,
    toggles: [crate::animation::ToggleMotion; 4],
}
impl AppDisclosure {
    fn new(flags: [bool; 4]) -> Self {
        Self {
            phase: 0.0,
            track: None,
            toggles: flags.map(crate::animation::ToggleMotion::new),
        }
    }
    fn active(&self) -> bool {
        self.track.is_some() || self.toggles.iter().any(|t| t.active())
    }
    fn retarget(&mut self, open: bool, now: std::time::Instant) {
        let to = if open { 1.0 } else { 0.0 };
        let seconds = if open { 0.22 } else { 0.18 };
        self.track = Some(crate::animation::Track::new(
            self.phase,
            to,
            now,
            std::time::Duration::from_secs_f32(seconds * (to - self.phase).abs().max(0.05)),
        ));
    }
    fn tick(&mut self, now: std::time::Instant, flags: [bool; 4]) -> bool {
        let mut changed = false;
        if let Some(t) = self.track {
            let (phase, done) = t.sample(now);
            self.phase = phase;
            changed = true;
            if done {
                self.track = None;
            }
        }
        for (t, on) in self.toggles.iter_mut().zip(flags) {
            changed |= t.update(on, now);
        }
        changed
    }
}
#[derive(Clone, Copy, Debug)]
struct AppDisclosureRow {
    header: Rect,
    reveal: f32,
}
impl AppDisclosureRow {
    fn permission(&self, i: usize) -> Rect {
        let [x, y, w, h] = self.header.0;
        Rect([x, y + h + i as f32 * ROW_H, w, ROW_H])
    }
    fn permission_visible(&self, i: usize) -> bool {
        self.reveal + 0.01 >= (i + 1) as f32 * ROW_H
    }
}
fn app_disclosure_layout(base: Rect, phases: impl Iterator<Item = f32>) -> Vec<AppDisclosureRow> {
    let [x, mut y, w, h] = base.0;
    phases
        .map(|phase| {
            let reveal = ROW_H * APP_PERMISSION_LABELS.len() as f32 * phase.clamp(0.0, 1.0);
            let row = AppDisclosureRow {
                header: Rect([x, y, w, h]),
                reveal,
            };
            y += h + reveal;
            row
        })
        .collect()
}
fn app_permission_divider(x: f32, y: f32, w: f32) -> LayerNode {
    LayerNode {
        panel: Some(plate(
            Rect([x + 12.0, y, w - 24.0, 1.0]),
            0.5,
            [0.28, 0.34, 0.39, 0.085],
        )),
        ..Default::default()
    }
}

fn notification_search_rect(c: Rect) -> Rect {
    let [x, y, w, _] = group_rect(c, 100.0, 1).0;
    Rect([x, y - 23.0, w, 30.0])
}
fn notification_search_clear(c: Rect) -> Rect {
    let [x, y, w, _] = notification_search_rect(c).0;
    Rect([x + w - 25.0, y + 3.0, 22.0, 24.0])
}
fn notification_tabs(c: Rect) -> Rect {
    let [x, y, w, _] = group_rect(c, 59.0, 1).0;
    Rect([x, y - 23.0, w, 30.0])
}
fn notification_tab_rect(c: Rect, i: u8) -> Rect {
    let [x, y, w, h] = notification_tabs(c).0;
    let w = w / 3.0;
    Rect([x + i as f32 * w, y, w, h])
}

impl Settings {
    pub fn notification_center() -> Self {
        let mut s = Self::default();
        s.select(Page::Notifications);
        s.notification_tab = 2;
        s.notification_tab_visual = 2.0;
        s
    }
    pub fn notification_active(&self) -> bool {
        self.page == Page::Notifications
    }
    pub fn notification_animating(&self) -> bool {
        self.notification_tab_motion.is_some()
            || self.notification_menu.animation.active()
            || self.notification_app_motion.values().any(|m| m.active())
    }
    pub fn poll_notifications(&mut self) -> bool {
        if !self.notification_active() {
            return false;
        }
        let now = std::time::Instant::now();
        let mut animated = self.notification_menu.tick(now);
        if let Some(track) = self.notification_tab_motion {
            let (value, done) = track.sample(now);
            self.notification_tab_visual = value;
            animated = true;
            if done {
                self.notification_tab_motion = None;
            }
        }
        let changed = self.notification_index.refresh(false);
        if changed
            && self.notification_index.history.is_empty()
            && self
                .status
                .as_deref()
                .is_some_and(|s| s.starts_with("Clear requested"))
        {
            self.status = Some("History cleared.".into());
        }
        // Keep disclosure state attached to stable app identities when the
        // live registry is refreshed or reordered.
        if self
            .notification_app
            .as_ref()
            .is_some_and(|k| !self.notification_index.apps.iter().any(|a| &a.key == k))
        {
            self.notification_app = None;
        }
        let prefs = &self.config.notifications;
        let known = &self.notification_index.apps;
        self.notification_app_motion.retain(|key, m| {
            if !known.iter().any(|a| &a.key == key) {
                return false;
            }
            let app = prefs.apps.get(key).cloned().unwrap_or_default();
            animated |= m.tick(now, app_flags(&app));
            m.phase > 0.0 || m.active() || self.notification_app.as_ref() == Some(key)
        });
        if changed {
            self.hover = None;
        }
        changed || animated
    }
    pub(super) fn notification_save(&mut self, key: &str, value: toml_edit::Item) {
        match crate::config::set_notification(key, value) {
            Ok(()) => {
                self.config = crate::config::Config::load();
                self.status = None;
            }
            Err(e) => self.status = Some(e),
        }
    }
    fn notification_selected(&self, kind: usize) -> Option<usize> {
        let prefs = &self.config.notifications;
        match kind {
            0 => NOTIFICATION_POSITIONS
                .iter()
                .position(|(key, _)| *key == prefs.position()),
            1 => NOTIFICATION_DURATIONS
                .iter()
                .position(|(_, value)| *value == prefs.duration),
            _ => Some((prefs.max_visible.clamp(1, 3) - 1) as usize),
        }
    }
    fn notification_value(&self, kind: usize) -> String {
        let items = notification_menu_items(kind);
        self.notification_selected(kind)
            .and_then(|i| items.get(i))
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                format!(
                    "{} seconds",
                    self.config.notifications.duration.clamp(1, 60)
                )
            })
    }
    pub(super) fn toggle_notification_menu(&mut self, size: [u32; 2], kind: usize) {
        if self.notification_menu.kind == Some(kind) && self.notification_menu.animation.open {
            self.notification_menu.set_open(false);
            self.hover = None;
            return;
        }
        if self.notification_menu.kind != Some(kind) {
            self.notification_menu = NotificationMenu {
                kind: Some(kind),
                ..Default::default()
            };
        }
        self.notification_menu.set_open(true);
        self.hover = None;
        // Scroll just enough to keep the whole downward-opening picker on screen.
        if let Some(l) = layout(size) {
            let view = page_view(l.content);
            let scroll = self
                .notification_scroll
                .min(self.notification_limit(l.content));
            let header = action_rect(group_row(l.content, 372.0, kind, scroll));
            let bottom = header.0[1] + header.0[3] + notification_menu_height(kind) + 8.0;
            let excess = (bottom - view.0[1] - view.0[3]).max(0.0);
            let limit = self.notification_limit(l.content);
            if excess > 0.0 {
                self.scroll_motion[3].wheel(scroll, excess / 3.0, limit, std::time::Instant::now());
            }
        }
    }
    pub(super) fn select_notification_item(&mut self, i: usize) {
        if !self.notification_menu.animation.open {
            return;
        }
        match self.notification_menu.kind {
            Some(0) => {
                if let Some((value, _)) = NOTIFICATION_POSITIONS.get(i) {
                    self.notification_save("position", toml_edit::value(*value));
                }
            }
            Some(1) => {
                if let Some((_, value)) = NOTIFICATION_DURATIONS.get(i) {
                    self.notification_save("duration", toml_edit::value(i64::from(*value)));
                }
            }
            Some(2) if i < NOTIFICATION_COUNTS.len() => {
                self.notification_save("max_visible", toml_edit::value((i + 1) as i64));
            }
            _ => {}
        }
        self.notification_menu.set_open(false);
        self.hover = None;
    }
    pub(super) fn notification_menu_key(&mut self, key: u32) -> bool {
        let Some(kind) = self.notification_menu.kind else {
            return false;
        };
        let current = match self.hover {
            Some(Hit::NotificationMenuItem(i)) => i,
            _ => self.notification_selected(kind).unwrap_or(0),
        };
        match key {
            1 => {
                self.notification_menu.set_open(false);
                self.hover = None;
            }
            103 | 108 => {
                let i = if key == 103 {
                    current.saturating_sub(1)
                } else {
                    (current + 1).min(notification_menu_items(kind).len() - 1)
                };
                self.hover = Some(Hit::NotificationMenuItem(i));
            }
            28 | 96 => self.select_notification_item(current),
            _ => return false,
        }
        true
    }
    pub(super) fn toggle_notification_app(&mut self, index: usize) {
        let Some(key) = self
            .notification_index
            .apps
            .get(index)
            .map(|app| app.key.clone())
        else {
            return;
        };
        let now = std::time::Instant::now();
        let old = self.notification_app.take();
        if let Some(old) = old.as_ref()
            && let Some(m) = self.notification_app_motion.get_mut(old)
        {
            m.retarget(false, now);
        }
        if old.as_ref() != Some(&key) {
            let app = self
                .config
                .notifications
                .apps
                .get(&key)
                .cloned()
                .unwrap_or_default();
            self.notification_app_motion
                .entry(key.clone())
                .or_insert_with(|| AppDisclosure::new(app_flags(&app)))
                .retarget(true, now);
            self.notification_app = Some(key);
        }
        self.hover = None;
    }
    fn filtered_notification_apps(
        &self,
    ) -> impl Iterator<Item = (usize, &crate::notifications::KnownApp)> {
        let q = self.notification_query.trim().to_lowercase();
        self.notification_index
            .apps
            .iter()
            .enumerate()
            .filter(move |(_, app)| {
                app.name.to_lowercase().contains(&q) || app.key.to_lowercase().contains(&q)
            })
    }
    fn notification_app_layout(&self, c: Rect, scroll: f32) -> Vec<(usize, AppDisclosureRow)> {
        let base = group_row(c, 150.0, 0, scroll);
        let apps: Vec<_> = self.filtered_notification_apps().collect();
        let rows = app_disclosure_layout(
            base,
            apps.iter().map(|(_, app)| {
                self.notification_app_motion
                    .get(&app.key)
                    .map_or(0.0, |m| m.phase)
            }),
        );
        apps.into_iter().map(|(i, _)| i).zip(rows).collect()
    }
    pub(super) fn notification_scroll_view(&self, c: Rect) -> Rect {
        let mut r = page_view(c);
        if self.notification_tab == 1 {
            r.0[1] += 40.0;
            r.0[3] = (r.0[3] - 40.0).max(0.0);
        }
        r
    }
    pub(super) fn notification_limit(&self, c: Rect) -> f32 {
        let end = match self.notification_tab {
            0 => self.notification_menu.kind.map_or(550.0, |kind| {
                (550.0f32).max(
                    372.0 + 23.0 + ROW_H * kind as f32 + 4.0 + ROW_H - 8.0
                        + notification_menu_height(kind)
                        + 8.0,
                )
            }),
            1 => self
                .notification_app_layout(c, 0.0)
                .last()
                .map_or(173.0 + ROW_H, |(_, r)| {
                    r.header.0[1] - c.0[1] + ROW_H + r.reveal
                }),
            _ => {
                if self.notification_index.history.is_empty() {
                    169.0
                } else {
                    205.0 + 82.0 * self.notification_index.history.len() as f32
                }
            }
        };
        let view = self.notification_scroll_view(c);
        padded_scroll_limit(end - (view.0[1] - c.0[1]), view.0[3])
    }
    pub(super) fn notification_hit(&self, c: Rect, p: [f64; 2]) -> Option<Hit> {
        for i in 0..3 {
            if contains(notification_tab_rect(c, i), p) {
                return Some(Hit::NotificationTab(i));
            }
        }
        if self.notification_tab == 1 {
            let search = notification_search_rect(c);
            if !self.notification_query.is_empty() && contains(notification_search_clear(c), p) {
                return Some(Hit::NotificationSearchClear);
            }
            if contains(search, p) {
                return Some(Hit::NotificationSearch);
            }
        }
        let view = self.notification_scroll_view(c);
        let scroll = self.notification_scroll.min(self.notification_limit(c));
        let row = |top, i| group_row(c, top, i, scroll);
        if self.notification_tab == 0
            && let Some(kind) = self.notification_menu.kind
        {
            if contains(view, p) {
                let header = action_rect(row(372.0, kind));
                if let Some(hit) = notification_menu_hit(
                    kind,
                    header,
                    self.notification_menu.animation.open,
                    self.notification_menu.animation.phase,
                    self.notification_menu.gap(),
                    p,
                ) {
                    return Some(hit);
                }
            } else if self.notification_menu.animation.open {
                return Some(Hit::NotificationMenuDismiss);
            }
        }
        if !contains(view, p) {
            return None;
        }
        match self.notification_tab {
            0 => {
                for (i, hit) in [
                    (0, Hit::NotificationEnabled),
                    (1, Hit::NotificationSounds),
                    (2, Hit::NotificationFlag(0)),
                    (3, Hit::NotificationFlag(1)),
                    (4, Hit::NotificationFlag(2)),
                    (5, Hit::NotificationFlag(3)),
                ] {
                    if contains(toggle_rect(row(110.0, i)), p) {
                        return Some(hit);
                    }
                }
                for (i, hit) in [
                    (0, Hit::NotificationPosition),
                    (1, Hit::NotificationDuration),
                    (2, Hit::NotificationCount),
                    (3, Hit::NotificationTest),
                ] {
                    let rect = action_rect(row(372.0, i));
                    if contains(rect, p) {
                        return Some(hit);
                    }
                }
            }
            1 => {
                for (i, r) in self.notification_app_layout(c, scroll) {
                    if contains(r.header, p) {
                        return Some(Hit::NotificationApp(i));
                    }
                    let app = &self.notification_index.apps[i];
                    if self.notification_app.as_ref() != Some(&app.key) {
                        continue;
                    }
                    for j in 0..APP_PERMISSION_LABELS.len() {
                        if r.permission_visible(j) && contains(toggle_rect(r.permission(j)), p) {
                            return Some(Hit::NotificationAppFlag(i, j));
                        }
                    }
                }
            }
            _ => {
                if !self.notification_index.history.is_empty()
                    && contains(action_rect(row(110.0, 0)), p)
                {
                    return Some(Hit::NotificationClear);
                }
            }
        }
        None
    }
    fn notification_picker(
        &self,
        root: &mut LayerNode,
        header: Rect,
        kind: usize,
        gap: f32,
        opacity: f32,
    ) {
        let hovered = match self.hover {
            Some(Hit::NotificationMenuItem(i)) if self.notification_menu.kind == Some(kind) => {
                Some(i)
            }
            _ => None,
        };
        let items = notification_menu_items(kind);
        Self::dropdown_picker(
            root,
            header,
            Dropdown {
                tone: &self.notification_value(kind),
                items: &items,
                selected: self.notification_selected(kind),
                hovered: self.hover == Some(notification_picker_hit(kind)),
                hover_item: hovered,
                gap,
                opacity,
            },
        );
    }

    pub(super) fn change_notification_tab(&mut self, tab: u8) {
        self.notification_menu = Default::default();
        if self.notification_tab != tab {
            let now = std::time::Instant::now();
            let from = self.notification_tab_visual;
            self.notification_tab_motion = Some(crate::animation::Track::new(
                from,
                tab as f32,
                now,
                std::time::Duration::from_secs_f32(
                    0.22 * ((tab as f32 - from).abs() / 1.0).clamp(0.15, 1.0),
                ),
            ));
            self.notification_tab = tab;
            self.notification_app = None;
            self.notification_app_motion.clear();
            self.notification_scroll = 0.0;
            self.scroll_motion[3].cancel();
            self.status = None;
            self.notification_index.refresh(true);
        }
    }
    pub(super) fn toggle_app_permission(&mut self, index: usize, i: usize) {
        if let Some(key) = self
            .notification_index
            .apps
            .get(index)
            .map(|app| app.key.clone())
            .filter(|key| self.notification_app.as_ref() == Some(key))
        {
            let app = self
                .config
                .notifications
                .apps
                .get(&key)
                .cloned()
                .unwrap_or_default();
            let (field, on) = match i {
                0 => ("enabled", app.enabled),
                1 => ("sounds", app.sounds),
                2 => ("banners", app.banners),
                _ => ("history", app.history),
            };
            match crate::config::set_notification_app(&key, field, !on) {
                Ok(()) => {
                    self.config = crate::config::Config::load();
                    self.status = None;
                }
                Err(e) => self.status = Some(e),
            }
        }
    }
    pub(super) fn send_test_notification(&mut self) {
        match std::process::Command::new("notify-send")
            .args([
                "-a",
                "hks-shell",
                "Notification test",
                "Your notifications are working.",
            ])
            .spawn()
        {
            Ok(child) => {
                crate::reap::reap(child);
                self.status = Some(
                    "Test sent. Check your notification policies if no banner appears.".into(),
                );
            }
            Err(e) => self.status = Some(e.to_string()),
        }
    }

    pub(super) fn focus_scene(&self, content: &mut LayerNode, area: Rect) {
        let [_, y, _, _] = area.0;
        let [group_x, _, group_w, _] = group_rect(area, 59.0, 1).0;
        let dnd = self.config.notifications.dnd;
        add_group(
            content,
            area,
            59.0,
            "Focus",
            &[("Do Not Disturb", "")],
            false,
            false,
        );
        add_toggle_progress(
            content,
            toggle_rect(group_row(area, 59.0, 0, 0.0)),
            self.toggle_progress(6, dnd),
            self.hover == Some(Hit::NotificationFlag(0)),
        );
        let status = self.status.as_deref().unwrap_or(
            "Silences banners and sounds. Allowed messages can still appear in History.",
        );
        content.children.push(label(
            [group_x + 4.0, y + 135.0, group_w - 8.0, 48.0],
            status,
            12.0,
            SECONDARY,
        ));
    }
}
#[cfg(test)]
mod notification_dropdown_tests {
    use super::*;
    #[test]
    fn notification_menu_hit_matches_reveal_and_blocks_underlying_controls() {
        let header = Rect([100.0, 150.0, 120.0, 28.0]);
        for kind in 0..3 {
            let height = notification_menu_height(kind);
            let rect = Rect([100.0, 178.0, 120.0, height]);
            for i in 0..notification_menu_items(kind).len() {
                let [x, y, w, h] = dropdown_item(rect, i).0;
                let p = [(x + w * 0.5) as f64, (y + h * 0.5) as f64];
                assert_eq!(
                    notification_menu_hit(kind, header, true, 1.0, height, p),
                    Some(Hit::NotificationMenuItem(i))
                );
                assert_eq!(
                    notification_menu_hit(kind, header, false, 1.0, height, p),
                    Some(Hit::NotificationMenuDismiss)
                );
            }
            assert_eq!(
                notification_menu_hit(kind, header, true, 0.0, 0.0, [150.0, 160.0]),
                Some(notification_picker_hit(kind))
            );
            assert_eq!(
                notification_menu_hit(kind, header, true, 0.0, 0.0, [200.0, 400.0]),
                Some(Hit::NotificationMenuDismiss)
            );
            assert_eq!(
                notification_menu_hit(kind, header, false, 0.0, 0.0, [200.0, 400.0]),
                None
            );
        }
    }
}

#[cfg(test)]
mod notification_app_disclosure_tests {
    use super::*;
    #[test]
    fn inline_permissions_share_width_and_push_following_apps() {
        let base = Rect([10.0, 20.0, 400.0, ROW_H]);
        for phase in [0.0, 0.25, 0.5, 1.0] {
            let rows = app_disclosure_layout(base, [phase, 0.0].into_iter());
            assert_eq!(rows[1].header.0[1], 20.0 + ROW_H + rows[0].reveal);
            for i in 0..4 {
                assert_eq!(rows[0].permission(i).0[2], 400.0);
                assert_eq!(rows[0].permission_visible(i), phase * 4.0 >= (i + 1) as f32);
            }
        }
    }
    #[test]
    fn disclosure_reverses_from_visible_position() {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let mut d = AppDisclosure::new([true; 4]);
        d.retarget(true, now);
        let mid = now + Duration::from_millis(100);
        d.tick(mid, [true; 4]);
        let before = d.phase;
        assert!(before > 0.0 && before < 1.0);
        d.retarget(false, mid);
        d.tick(mid, [true; 4]);
        assert_eq!(d.phase, before);
        d.tick(mid + Duration::from_millis(180), [true; 4]);
        assert_eq!(d.phase, 0.0);
        assert!(!d.active());
    }
}
