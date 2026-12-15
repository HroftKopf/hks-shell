//! Audio devices, mixer layout, volume controls and alert selection.

use super::controls::{
    ButtonStyle, DROPDOWN_ROW, Dropdown, add_button, add_group, add_slider, add_toggle_progress,
    dropdown_item, dropdown_surface, group_row, label, plate, row_label, slider_rect, toggle_rect,
};
use super::{
    ACCENT, ACCENT_TEXT, FG, GROUP_FILL, Hit, Page, ROW_H, SECONDARY, SOUND_SCALE, Settings,
    contains, design_point, group_rect, layout, padded_scroll_limit,
};
use crate::renderer::hierarchy::{LayerNode, Rect, SceneIcon};

mod scene;

fn meter_count(level: u8) -> usize {
    (usize::from(level.min(100)) * METER_SEGMENTS).div_ceil(100)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SoundHit {
    Tab(bool),
    DeviceRow(usize),
    Volume(bool),
    Mute(bool),
    Balance,
    ResetBalance,
    TestChannel(bool),
    Meter,
    Effects,
    AlertVolume,
    AlertSound,
    Preview,
    StreamVolume(u32),
    StreamMute(u32),
    AppVolume(u64),
    AppMute(u64),
    ExpandApp(u64),
    Refresh,
    MenuItem(usize),
    DismissMenu,
}

const ALERT_ITEMS: [(&str, &str); 4] = [
    ("default", "Default"),
    ("glass", "Glass"),
    ("pop", "Pop"),
    ("none", "None"),
];

pub(super) fn sound_content(c: Rect) -> Rect {
    Rect(c.0.map(|v| v / SOUND_SCALE))
}
pub(super) fn sound_point(p: [f64; 2]) -> [f64; 2] {
    design_point(p).map(|v| v / f64::from(SOUND_SCALE))
}

// Sound uses the same group layout as other pages, with its own scrolling
// viewport below the fixed navigation header.
const EFFECTS_TOP: f32 = 59.0;
const TABS_TOP: f32 = 261.0;
const DEVICES_TOP: f32 = 301.0;
const METER_SEGMENTS: usize = 20;
pub(super) fn sound_view(content: Rect) -> Rect {
    let [x, y, w, h] = content.0;
    Rect([x, y + 52.0, w, (h - 52.0).max(0.0)])
}
fn device_rows(count: usize) -> usize {
    count.max(1)
}
fn device_list_surface(list: Rect) -> Rect {
    let [x, y, w, h] = list.0;
    Rect([x, y - 2.0, w, h + 4.0])
}
fn controls_top(count: usize) -> f32 {
    DEVICES_TOP + 23.0 + ROW_H * device_rows(count) as f32 + 15.0
}
fn advanced_top(count: usize, input: bool) -> f32 {
    controls_top(count) + ROW_H * (if input { 3.0 } else { 4.0 }) + 36.0
}
fn mixer_top(count: usize, input: bool) -> f32 {
    advanced_top(count, input) + 23.0 + ROW_H * 2.0 + 50.0
}
#[derive(Clone, Copy, Debug)]
struct SoundTabLayout {
    device_height: f32,
    controls_top: f32,
    controls_height: f32,
    advanced_top: f32,
    mixer_top: f32,
}
impl SoundTabLayout {
    fn new(outputs: usize, inputs: usize, p: f32) -> Self {
        let p = p.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * p;
        Self {
            device_height: ROW_H * lerp(device_rows(outputs) as f32, device_rows(inputs) as f32),
            controls_top: lerp(controls_top(outputs), controls_top(inputs)),
            controls_height: ROW_H * lerp(4.0, 3.0),
            advanced_top: lerp(advanced_top(outputs, false), advanced_top(inputs, true)),
            mixer_top: lerp(mixer_top(outputs, false), mixer_top(inputs, true)),
        }
    }
}
#[cfg(test)]
fn sound_limit_height(content: Rect, count: usize, input: bool, height: f32) -> f32 {
    let view = sound_view(content);
    let end = content.0[1] + mixer_top(count, input) + 23.0 + height.max(ROW_H);
    padded_scroll_limit(end - view.0[1], view.0[3])
}
#[cfg(test)]
fn sound_limit(content: Rect, count: usize, input: bool, streams: usize) -> f32 {
    sound_limit_height(content, count, input, ROW_H * streams as f32)
}
fn mixer_row(c: Rect, count: usize, input: bool, index: usize, scroll: f32) -> Rect {
    group_row(c, mixer_top(count, input), index, scroll)
}
fn mixer_volume(r: Rect) -> Rect {
    let [x, y, w, h] = r.0;
    let left = x + w * 0.52;
    Rect([
        left,
        y + (h - 18.0) * 0.5,
        (x + w - 106.0 - left).max(16.0),
        18.0,
    ])
}
fn mixer_mute(r: Rect) -> Rect {
    toggle_rect(r)
}
fn mixer_expand(r: Rect) -> Rect {
    let [x, y, _, h] = r.0;
    Rect([x + 8.0, y + (h - 24.0) * 0.5, 24.0, 24.0])
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MixerRow {
    App(u64),
    Stream(u32),
}
#[derive(Clone, Copy, Debug)]
struct MixerLayoutRow {
    entry: MixerRow,
    offset: f32,
    visible: f32,
    opacity: f32,
    interactive: bool,
}
const MIXER_EXPAND_MS: u64 = 220;
const MIXER_CLOSE_MS: u64 = 180;
fn mixer_child_rows(
    rows: &mut Vec<MixerLayoutRow>,
    offset: f32,
    members: &[u32],
    phase: f32,
    opening: bool,
) -> f32 {
    let phase = phase.clamp(0.0, 1.0);
    let height = members.len() as f32 * ROW_H * phase;
    for (i, &id) in members.iter().enumerate() {
        let dy = i as f32 * ROW_H;
        let visible = (height - dy).clamp(0.0, ROW_H);
        if visible <= 0.0 {
            continue;
        }
        let opacity = crate::animation::smoothstep(0.0, 0.65, visible / ROW_H);
        rows.push(MixerLayoutRow {
            entry: MixerRow::Stream(id),
            offset: offset + dy,
            visible,
            opacity,
            interactive: opening && visible >= ROW_H - 0.01,
        });
    }
    height
}
fn mixer_layout_rect(base: Rect, row: MixerLayoutRow) -> Rect {
    let [x, y, w, _] = base.0;
    Rect([x, y + row.offset, w, ROW_H])
}
fn mixer_visible_rect(base: Rect, row: MixerLayoutRow) -> Rect {
    let mut rect = mixer_layout_rect(base, row);
    rect.0[3] = row.visible;
    rect
}

fn tabs_rect(content: Rect, scroll: f32) -> Rect {
    let [x, _, w, _] = group_rect(content, 0.0, 1).0;
    let width = 240.0_f32.min(w);
    Rect([
        x + (w - width) * 0.5,
        content.0[1] + TABS_TOP - scroll,
        width,
        30.0,
    ])
}
fn tab_rect(content: Rect, scroll: f32, input: bool) -> Rect {
    let [x, y, w, h] = tabs_rect(content, scroll).0;
    Rect([
        x + 2.0 + if input { w * 0.5 - 2.0 } else { 0.0 },
        y + 2.0,
        w * 0.5 - 2.0,
        h - 4.0,
    ])
}
fn device_row(content: Rect, index: usize, scroll: f32) -> Rect {
    let [x, y, w, h] = group_row(content, DEVICES_TOP, index, scroll).0;
    Rect([x + 4.0, y + 2.0, w - 8.0, h - 4.0])
}

fn sound_target(content: Rect, h: SoundHit, scroll: f32, count: usize, input: bool) -> Rect {
    let (top, i) = match h {
        SoundHit::Tab(i) => return tab_rect(content, scroll, i),
        SoundHit::DeviceRow(i) => return device_row(content, i, scroll),
        SoundHit::Volume(i) if i == input => (controls_top(count), 0),
        SoundHit::Balance | SoundHit::ResetBalance if !input => (controls_top(count), 1),
        SoundHit::Mute(i) if i == input => (controls_top(count), if input { 1 } else { 2 }),
        SoundHit::TestChannel(_) if !input => (controls_top(count), 3),
        SoundHit::Meter if input => (controls_top(count), 2),
        SoundHit::Effects => (EFFECTS_TOP, 0),
        SoundHit::AlertVolume => (EFFECTS_TOP, 1),
        SoundHit::AlertSound => (EFFECTS_TOP, 2),
        SoundHit::Preview => (EFFECTS_TOP, 3),
        SoundHit::Refresh => (advanced_top(count, input), 1),
        _ => return Rect([0.0; 4]),
    };
    let r = group_row(content, top, i, scroll);
    let [x, y, w, hgt] = r.0;
    match h {
        SoundHit::AlertSound => Rect([x + w - 108.0, y + 4.0, 96.0, ROW_H - 8.0]),
        SoundHit::Volume(_) | SoundHit::Balance | SoundHit::AlertVolume => slider_rect(r),
        SoundHit::ResetBalance => Rect([x + w - 68.0, y + 4.0, 56.0, ROW_H - 8.0]),
        SoundHit::TestChannel(right) => Rect([
            x + w - if right { 72.0 } else { 136.0 },
            y + 5.0,
            60.0,
            ROW_H - 10.0,
        ]),
        SoundHit::Mute(_) | SoundHit::Effects => toggle_rect(r),
        SoundHit::Preview => Rect([x + w - 72.0, y + 5.0, 60.0, hgt - 10.0]),
        _ => Rect([x + w * 0.5, y, w * 0.5, hgt]),
    }
}

const ALERT_HEIGHT: f32 = DROPDOWN_ROW * ALERT_ITEMS.len() as f32 + 10.0;

fn alert_rect(c: Rect, scroll: f32) -> Rect {
    let [x, y, w, h] = sound_target(c, SoundHit::AlertSound, scroll, 0, false).0;
    Rect([x, y + h, w, ALERT_HEIGHT])
}

fn alert_overlay_hit(
    c: Rect,
    scroll: f32,
    open: bool,
    phase: f32,
    gap: f32,
    p: [f64; 2],
) -> Option<SoundHit> {
    if !open && gap <= 0.01 {
        return None;
    }
    let header = sound_target(c, SoundHit::AlertSound, scroll, 0, false);
    if contains(header, p) {
        return Some(SoundHit::AlertSound);
    }
    let rect = alert_rect(c, scroll);
    let visible = Rect([
        rect.0[0] + 2.0,
        rect.0[1],
        rect.0[2] - 4.0,
        (gap - 2.0).clamp(0.0, ALERT_HEIGHT),
    ]);
    if open && phase > 0.35 && contains(visible, p) {
        for i in 0..ALERT_ITEMS.len() {
            if contains(dropdown_item(rect, i), p) {
                return Some(SoundHit::MenuItem(i));
            }
        }
    }
    if open || contains(dropdown_surface(header, gap), p) {
        Some(SoundHit::DismissMenu)
    } else {
        None
    }
}

impl Settings {
    pub(super) fn set_alert_open(&mut self, open: bool) {
        if self.alert_animation.open == open {
            return;
        }
        self.alert_animation
            .set_open(open, ALERT_HEIGHT, std::time::Instant::now());
        self.hover = None;
    }
    pub(super) fn alert_menu_key(&mut self, size: [u32; 2], key: u32) -> bool {
        if !self.alert_animation.open {
            return false;
        }
        if key == 1 {
            self.close_menus();
            return true;
        }
        let selected = ALERT_ITEMS
            .iter()
            .position(|(id, _)| *id == self.config.sound.alert_sound.as_str())
            .unwrap_or(0);
        let current = match self.hover {
            Some(Hit::Audio(SoundHit::MenuItem(i))) => i,
            _ => selected,
        };
        match key {
            103 | 108 => {
                let next = if key == 103 {
                    current.saturating_sub(1)
                } else {
                    (current + 1).min(ALERT_ITEMS.len() - 1)
                };
                self.scroll_motion[2].cancel();
                self.hover = Some(Hit::Audio(SoundHit::MenuItem(next)));
                if let Some(l) = layout(size) {
                    let c = sound_content(l.content);
                    let scroll = self.sound_scroll.min(self.sound_max_scroll(c));
                    let row = dropdown_item(alert_rect(c, scroll), next);
                    let view = sound_view(c);
                    if row.0[1] < view.0[1] {
                        self.sound_scroll = (scroll + row.0[1] - view.0[1]).max(0.0);
                    } else if row.0[1] + row.0[3] > view.0[1] + view.0[3] {
                        self.sound_scroll = (scroll + row.0[1] + row.0[3] - view.0[1] - view.0[3])
                            .min(self.sound_max_scroll(c));
                    }
                }
            }
            28 | 96 => {
                self.sound_activate(size, [0.0, 0.0], SoundHit::MenuItem(current));
                self.hover = None;
            }
            _ => return false,
        }
        true
    }
    fn alert_offset(&self) -> f32 {
        self.alert_animation.gap
    }
    pub fn sound_animating(&self) -> bool {
        self.alert_animation.active() || !self.mixer_motion.is_empty() || self.tab_motion.is_some()
    }

    pub fn sound_pending(&self) -> bool {
        self.page == Page::Sound
            && (self
                .audio
                .as_ref()
                .is_some_and(|a| !a.ready || a.pending() || a.measuring)
                || self.sound_drag.is_some())
    }

    pub fn sound_active(&self) -> bool {
        self.page == Page::Sound && self.audio.is_some()
    }
    fn devices_for(&self, input: bool) -> &[crate::audio::Device] {
        self.audio
            .as_ref()
            .map_or(&[] as &[crate::audio::Device], |a| {
                if input {
                    a.state.inputs.as_slice()
                } else {
                    a.state.outputs.as_slice()
                }
            })
    }
    fn sound_devices(&self) -> &[crate::audio::Device] {
        self.devices_for(self.sound_input)
    }
    fn tab_layout(&self) -> SoundTabLayout {
        SoundTabLayout::new(
            self.devices_for(false).len(),
            self.devices_for(true).len(),
            self.tab_visual,
        )
    }
    fn sound_device_count(&self) -> usize {
        self.sound_devices().len()
    }
    fn mixer_phase(&self, key: u64) -> f32 {
        self.mixer_motion.get(&key).map_or(
            if self.expanded_apps.contains(&key) {
                1.0
            } else {
                0.0
            },
            |track| {
                track
                    .sample(self.sound_tick.unwrap_or_else(std::time::Instant::now))
                    .0
            },
        )
    }
    fn mixer_rows(&self) -> (Vec<MixerLayoutRow>, f32) {
        let mut rows = Vec::new();
        let mut offset = 0.0;
        if let Some(a) = self.audio.as_ref() {
            for group in a.app_groups() {
                rows.push(MixerLayoutRow {
                    entry: MixerRow::App(group.key),
                    offset,
                    visible: ROW_H,
                    opacity: 1.0,
                    interactive: true,
                });
                offset += ROW_H;
                if group.members.len() > 1 {
                    offset += mixer_child_rows(
                        &mut rows,
                        offset,
                        &group.members,
                        self.mixer_phase(group.key),
                        self.expanded_apps.contains(&group.key),
                    );
                }
            }
        }
        (rows, offset)
    }
    pub(super) fn sound_max_scroll(&self, c: Rect) -> f32 {
        let view = sound_view(c);
        let end = c.0[1] + self.tab_layout().mixer_top + 23.0 + self.mixer_rows().1.max(ROW_H);
        padded_scroll_limit(end - view.0[1], view.0[3])
    }
    fn stream_target(&self, c: Rect, h: SoundHit, scroll: f32) -> Option<Rect> {
        let row = match h {
            SoundHit::StreamVolume(id) | SoundHit::StreamMute(id) => MixerRow::Stream(id),
            SoundHit::AppVolume(id) | SoundHit::AppMute(id) | SoundHit::ExpandApp(id) => {
                MixerRow::App(id)
            }
            _ => return None,
        };
        let layout = self
            .mixer_rows()
            .0
            .into_iter()
            .find(|d| d.entry == row && d.interactive)?;
        let r = mixer_layout_rect(
            mixer_row(c, self.sound_device_count(), self.sound_input, 0, scroll),
            layout,
        );
        Some(match h {
            SoundHit::StreamVolume(_) | SoundHit::AppVolume(_) => mixer_volume(r),
            SoundHit::ExpandApp(_) => mixer_expand(r),
            _ => mixer_mute(r),
        })
    }
    pub fn poll_sound(&mut self) -> bool {
        let Some(a) = self.audio.as_mut() else {
            return false;
        };
        let changed = a.poll();
        if self.page != Page::Sound {
            return false;
        }
        let level = a.level();
        let now = std::time::Instant::now();
        self.sound_tick = Some(now);
        let mut animated = !self.mixer_motion.is_empty();
        self.mixer_motion.retain(|_, track| !track.sample(now).1);
        animated |= self.alert_animation.tick(now);
        if let Some(track) = self.tab_motion {
            let (value, done) = track.sample(now);
            self.tab_visual = value;
            animated = true;
            if done {
                self.tab_motion = None;
            }
        }
        let previous = (self.last_level, self.peak_level);
        self.last_level = level;
        if !a.measuring || a.muted(true) {
            self.peak_level = 0;
            self.peak_until = None;
        } else if level >= self.peak_level || self.peak_until.is_none_or(|until| now >= until) {
            self.peak_level = level;
            self.peak_until = Some(now + std::time::Duration::from_millis(400));
        }
        let diff = previous != (self.last_level, self.peak_level);
        if let Some((h, v)) = self.sound_drag {
            self.send_live_slider(h, v, false);
        }
        changed || diff || animated
    }

    pub(super) fn send_live_slider(&mut self, h: SoundHit, v: f32, final_value: bool) {
        let value = (v.clamp(0.0, 1.0) * 100.0).round() as u32;
        if h == SoundHit::AlertVolume {
            self.config.sound.alert_volume = value;
            return;
        }
        let now = std::time::Instant::now();
        if self.drag_sent.is_some_and(|(last, old)| {
            old == value || (!final_value && now.duration_since(last).as_millis() < 33)
        }) {
            return;
        }
        if let SoundHit::AppVolume(key) = h {
            if let Some(a) = self.audio.as_mut() {
                let members = a
                    .app_members(key)
                    .into_iter()
                    .filter(|d| !d.channels.is_empty())
                    .map(|d| (d.name, d.channels))
                    .collect::<Vec<_>>();
                if !members.is_empty() {
                    a.send(crate::audio::Action::AppVolume(key, members, value));
                    self.drag_sent = Some((now, value));
                }
            }
            return;
        }
        let Some(d) = self.drag_device.as_ref() else {
            return;
        };
        let action = match h {
            SoundHit::Volume(input) => {
                crate::audio::Action::Volume(input, d.name.clone(), d.channels.clone(), value)
            }
            SoundHit::Balance => {
                crate::audio::Action::Balance(d.name.clone(), d.volume(), value as f32 / 100.0)
            }
            SoundHit::StreamVolume(id) => {
                if self
                    .audio
                    .as_ref()
                    .and_then(|a| a.display_stream(id))
                    .is_none()
                {
                    return;
                }
                crate::audio::Action::StreamVolume(d.name.clone(), d.channels.clone(), value)
            }
            _ => return,
        };
        if let Some(a) = self.audio.as_mut() {
            a.send(action);
            self.drag_sent = Some((now, value));
        }
    }
    pub(super) fn sound_hit(&self, c: Rect, p: [f64; 2]) -> Option<SoundHit> {
        if !contains(sound_view(c), p) {
            return None;
        }
        let scroll = self.sound_scroll.min(self.sound_max_scroll(c));
        // The picker is painted last and owns the same region for input.
        // During closing, its still-visible portion must not click through.
        if let Some(hit) = alert_overlay_hit(
            c,
            scroll,
            self.alert_animation.open,
            self.alert_animation.phase,
            self.alert_offset(),
            p,
        ) {
            return Some(hit);
        }
        let a = self.audio.as_ref()?;
        let count = self.sound_device_count();
        let input = self.sound_input;
        let after = scroll;
        // Only fixed controls are interactive while section geometry is moving.
        if self.tab_motion.is_some() {
            for tab in [false, true] {
                if contains(tab_rect(c, after, tab), p) {
                    return Some(SoundHit::Tab(tab));
                }
            }
            return [
                SoundHit::Effects,
                SoundHit::AlertVolume,
                SoundHit::AlertSound,
                SoundHit::Preview,
            ]
            .into_iter()
            .find(|&h| contains(sound_target(c, h, scroll, count, input), p));
        }
        let base = mixer_row(c, count, input, 0, after);
        for row in self.mixer_rows().0 {
            if !row.interactive || !contains(mixer_visible_rect(base, row), p) {
                continue;
            }
            let r = mixer_layout_rect(base, row);
            match row.entry {
                MixerRow::App(key) => {
                    if !contains(r, p) {
                        continue;
                    }
                    let members = a.app_members(key);
                    if members.len() > 1 && contains(mixer_expand(r), p) {
                        return Some(SoundHit::ExpandApp(key));
                    }
                    if members.iter().any(|d| !d.channels.is_empty())
                        && contains(mixer_volume(r), p)
                    {
                        return Some(SoundHit::AppVolume(key));
                    }
                    if contains(mixer_mute(r), p) {
                        return Some(SoundHit::AppMute(key));
                    }
                }
                MixerRow::Stream(id) => {
                    if !contains(r, p) {
                        continue;
                    }
                    if a.display_stream(id).is_some_and(|d| !d.channels.is_empty())
                        && contains(mixer_volume(r), p)
                    {
                        return Some(SoundHit::StreamVolume(id));
                    }
                    if contains(mixer_mute(r), p) {
                        return Some(SoundHit::StreamMute(id));
                    }
                }
            }
        }
        for tab in [false, true] {
            if contains(tab_rect(c, after, tab), p) {
                return Some(SoundHit::Tab(tab));
            }
        }
        for i in 0..count {
            if contains(device_row(c, i, after), p) {
                return Some(SoundHit::DeviceRow(i));
            }
        }
        let controls = [
            SoundHit::Volume(input),
            SoundHit::Balance,
            SoundHit::ResetBalance,
            SoundHit::Mute(input),
            SoundHit::TestChannel(false),
            SoundHit::TestChannel(true),
            SoundHit::Meter,
            SoundHit::Effects,
            SoundHit::AlertVolume,
            SoundHit::AlertSound,
            SoundHit::Preview,
            SoundHit::Refresh,
        ];
        controls.into_iter().find(|&h| {
            contains(sound_target(c, h, scroll, count, input), p)
                && match h {
                    SoundHit::Volume(input) | SoundHit::Mute(input) => {
                        !a.device_pending(input) && a.state.device(input).is_some()
                    }
                    SoundHit::Balance | SoundHit::ResetBalance => {
                        !a.device_pending(false)
                            && a.state.device(false).is_some_and(|d| d.stereo())
                    }
                    SoundHit::TestChannel(_) => {
                        !a.device_pending(false)
                            && !a.muted(false)
                            && a.state
                                .device(false)
                                .is_some_and(|d| d.stereo() && d.volume() > 0)
                    }
                    SoundHit::Meter => {
                        a.measuring
                            || (!a.device_pending(true)
                                && a.state.device(true).is_some()
                                && !a.muted(true))
                    }
                    _ => true,
                }
        })
    }
    pub(super) fn sound_fraction(&self, c: Rect, h: SoundHit, p: [f64; 2]) -> f32 {
        let scroll = self.sound_scroll.min(self.sound_max_scroll(c));
        let r = self.stream_target(c, h, scroll).unwrap_or_else(|| {
            sound_target(c, h, scroll, self.sound_device_count(), self.sound_input)
        });
        let [x, _, w, _] = r.0;
        if w <= 0.0 {
            return self.sound_drag.map_or(0.0, |(_, v)| v);
        }
        ((p[0] as f32 - x) / w).clamp(0.0, 1.0)
    }
    fn save_sound(&mut self, prefs: crate::config::Sound) {
        match crate::config::save_sound(&prefs) {
            Ok(()) => {
                self.config.sound = prefs;
                self.status = None;
            }
            Err(e) => self.status = Some(e),
        }
    }
    pub(super) fn sound_activate(&mut self, size: [u32; 2], p: [f64; 2], h: SoundHit) {
        use crate::audio::Action;
        if matches!(
            h,
            SoundHit::Volume(_)
                | SoundHit::Balance
                | SoundHit::AlertVolume
                | SoundHit::StreamVolume(_)
                | SoundHit::AppVolume(_)
        ) {
            if let Some(l) = layout(size) {
                let v = self.sound_fraction(sound_content(l.content), h, sound_point(p));
                self.drag_device = self.audio.as_ref().and_then(|a| match h {
                    SoundHit::StreamVolume(id) => a.display_stream(id),
                    _ => a.display_device(matches!(h, SoundHit::Volume(true))),
                });
                self.drag_sent = None;
                self.sound_drag = Some((h, v));
                self.send_live_slider(h, v, false);
            }
            return;
        }
        match h {
            SoundHit::Tab(input) => {
                if self.sound_input != input {
                    self.release();
                    if !input
                        && let Some(a) = self.audio.as_mut()
                        && a.measuring
                    {
                        a.toggle_meter();
                    }
                    self.scroll_motion[2].cancel();
                    self.sound_input = input;
                    self.hover = None;
                    let to = if input { 1.0 } else { 0.0 };
                    self.tab_motion = Some(crate::animation::Track::new(
                        self.tab_visual,
                        to,
                        std::time::Instant::now(),
                        std::time::Duration::from_secs_f32(
                            0.22 * (to - self.tab_visual).abs().max(0.15),
                        ),
                    ));
                    if let Some(l) = layout(size) {
                        self.sound_scroll = self
                            .sound_scroll
                            .min(self.sound_max_scroll(sound_content(l.content)));
                    }
                }
            }
            SoundHit::ExpandApp(key) => {
                let from = self.mixer_phase(key);
                let opening = !self.expanded_apps.remove(&key);
                if opening {
                    self.expanded_apps.insert(key);
                }
                let to = if opening { 1.0 } else { 0.0 };
                let ms = if opening {
                    MIXER_EXPAND_MS
                } else {
                    MIXER_CLOSE_MS
                };
                let duration = std::time::Duration::from_secs_f32(
                    ms as f32 * 0.001 * (to - from).abs().max(0.05),
                );
                self.mixer_motion.insert(
                    key,
                    crate::animation::Track::new(from, to, std::time::Instant::now(), duration),
                );
                self.hover = None;
            }
            SoundHit::DeviceRow(index) => {
                let input = self.sound_input;
                let Some(name) = self.sound_devices().get(index).map(|d| d.name.clone()) else {
                    return;
                };
                if let Some(a) = self.audio.as_mut()
                    && a.requested_device(input) != name.as_str()
                {
                    if input && a.measuring {
                        a.toggle_meter();
                    }
                    a.send(Action::Device(input, name));
                }
            }
            SoundHit::MenuItem(index) => {
                if self.alert_animation.open
                    && let Some((key, _)) = ALERT_ITEMS.get(index)
                {
                    let mut prefs = self.config.sound.clone();
                    prefs.alert_sound = (*key).into();
                    self.save_sound(prefs);
                    self.set_alert_open(false);
                }
            }
            SoundHit::DismissMenu => {
                self.close_menus();
            }
            SoundHit::Effects => {
                let mut s = self.config.sound.clone();
                s.interface_sounds = !s.interface_sounds;
                self.save_sound(s);
            }
            SoundHit::AlertSound => {
                self.set_alert_open(!self.alert_animation.open);
            }
            SoundHit::Preview => crate::audio::play(&self.config.sound),
            _ => {
                let Some(a) = self.audio.as_mut() else {
                    return;
                };
                match h {
                    SoundHit::Mute(input) => a.toggle_mute(input),
                    SoundHit::StreamMute(id) => {
                        if let Some(d) = a.display_stream(id) {
                            a.send(Action::StreamMute(d.name, !d.muted));
                        }
                    }
                    SoundHit::AppMute(key) => {
                        let members = a.app_members(key);
                        if !members.is_empty() {
                            let on = !members.iter().all(|d| d.muted);
                            a.send(Action::AppMute(
                                key,
                                members.into_iter().map(|d| d.name).collect(),
                                on,
                            ));
                        }
                    }
                    SoundHit::ResetBalance => {
                        if let Some(d) = a.display_device(false) {
                            a.send(Action::Balance(d.name.clone(), d.volume(), 0.5));
                        }
                    }
                    SoundHit::TestChannel(right) => {
                        if let Some(d) = a.display_device(false) {
                            a.send(Action::TestChannel(d.name.clone(), right));
                        }
                    }
                    SoundHit::Meter => a.toggle_meter(),
                    SoundHit::Refresh => {
                        a.send(Action::Refresh);
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn release_sound_drag(&mut self) -> bool {
        let Some((h, v)) = self.sound_drag.take() else {
            return false;
        };
        if h == SoundHit::AlertVolume {
            let mut s = self.config.sound.clone();
            s.alert_volume = (v * 100.0).round() as u32;
            self.save_sound(s);
            self.drag_device = None;
            self.drag_sent = None;
            return true;
        }
        self.send_live_slider(h, v, true);
        self.drag_device = None;
        self.drag_sent = None;
        true
    }
}

#[cfg(test)]
mod tests;
