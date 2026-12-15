//! Native notification banner scene. The D-Bus bridge owns lifecycle/IDs;
//! this process only renders snapshots and sends user actions back.
use crate::renderer::{
    hierarchy::{BOLD_LEFT, COMPACT_WRAP, Label, LayerNode, Rect, SceneIcon, Transform},
    panels::Panel,
};
use std::{
    io::{BufRead, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
const CARD_W: f32 = 360.0;
const RADIUS: f32 = 18.0;
const GAP: f32 = 8.0;
const PAD: f32 = 32.0;
pub const WIDTH: u32 = 424;
const ENTER_MS: u64 = 180;
const EXIT_MS: u64 = 120;
const REFLOW_MS: u64 = 160;
const HOVER_MS: u64 = 80;
use crate::animation::Track;
const FG: [u8; 4] = [27, 27, 30, 255];
pub fn stop_bridge(bridge: &mut Option<Child>) {
    if let Some(mut child) = bridge.take() {
        drop(child.stdin.take());
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub(crate) fn bridge_path() -> Option<std::path::PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|p| p.join(".local/share"))
        })?;
    let installed = data.join("hks-shell/notification-bridge.py");
    let script = if installed.is_file() {
        installed
    } else {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/notification-bridge.py")
    };
    Some(script)
}

pub fn start_bridge() -> Option<Child> {
    let script = bridge_path()?;
    // Bind the renderer to this daemon until its bridge exits on handoff.
    let exe = format!("/proc/{}/exe", std::process::id());
    match Command::new("python3")
        .arg(script)
        .arg(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
    {
        Ok(child) => Some(child),
        Err(e) => {
            log::warn!("event=notification_bridge_failed error={e:?}");
            None
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Card {
    id: u32,
    app: String,
    icon: String,
    title: String,
    body: String,
    default: bool,
    actions: Vec<String>,
}
#[derive(Debug)]
struct Snapshot {
    sound: bool,
    position: String,
    reduced: Option<bool>,
    cards: Vec<Card>,
}
fn play_sound() {
    let cfg = crate::config::Config::load();
    if cfg.notifications.enabled && cfg.notifications.sounds && !cfg.notifications.dnd {
        crate::audio::play(&cfg.sound);
    }
}
pub(crate) fn unhex(s: &str) -> Option<String> {
    if !s.len().is_multiple_of(2) || s.len() > 10000 {
        return None;
    }
    let bytes = s
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| {
            std::str::from_utf8(b)
                .ok()
                .and_then(|b| u8::from_str_radix(b, 16).ok())
        })
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}
fn parse(line: &str) -> Option<Snapshot> {
    let mut parts = line.trim_end_matches(['\r', '\n']).split('|');
    let mut header = parts.next()?.split(':');
    let sound = match header.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    let position = match header.next().unwrap_or("top-right") {
        "top-left" => "top-left",
        "bottom-left" => "bottom-left",
        "bottom-right" => "bottom-right",
        _ => "top-right",
    }
    .to_owned();
    let reduced = match header.next() {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    };
    let mut cards = Vec::new();
    for row in parts.filter(|s| !s.is_empty()).take(3) {
        let f = row.split('\t').collect::<Vec<_>>();
        if f.len() < 6 || f.len() > 9 {
            return None;
        }
        cards.push(Card {
            id: f[0].parse().ok()?,
            app: unhex(f[1])?,
            icon: unhex(f[2])?,
            title: unhex(f[3])?,
            body: unhex(f[4])?,
            default: f[5] == "1",
            actions: f[6..].iter().map(|s| unhex(s)).collect::<Option<_>>()?,
        });
    }
    Some(Snapshot {
        sound,
        position,
        reduced,
        cards,
    })
}
// Tracks are retargeted from their sampled pose, so replacements and removals
// in the middle of an animation never snap the remaining cards into place.
#[derive(Clone, Debug)]
struct AnimatedCard {
    card: Card,
    y: Track,
    target_y: f32,
    alpha: Track,
    slide: Track,
    hover: Track,
    leaving: bool,
    hovered: bool,
}
fn duration(ms: u64) -> Duration {
    Duration::from_millis(ms)
}
fn bottom_anchored(position: &str) -> bool {
    matches!(position, "bottom-left" | "bottom-right")
}
// Animation coordinates measure distance from the anchored screen edge.
// Reflect the complete card rectangle for bottom anchors, including its
// height and animated slide. Growing or shrinking the surface then preserves
// the screen-space position of existing cards.
fn anchored_rect(mut r: Rect, surface_height: u32, position: &str) -> Rect {
    if bottom_anchored(position) {
        r.0[1] = surface_height as f32 - r.0[1] - r.0[3];
    }
    r
}
fn height(c: &Card) -> f32 {
    let body_rows: f32 = if c.body.is_empty() {
        0.0
    } else if c.body.contains('\n') || c.body.chars().count() > 40 {
        2.0
    } else {
        1.0
    };
    (49.0 + body_rows * 15.0).max(64.0) + if c.actions.is_empty() { 0.0 } else { 29.0 }
}
impl AnimatedCard {
    fn new(card: Card, y: f32, now: Instant, reduced: bool) -> Self {
        Self {
            card,
            y: Track::new(y, y, now, Duration::ZERO),
            target_y: y,
            alpha: Track::new(
                0.0,
                1.0,
                now,
                duration(if reduced { 100 } else { ENTER_MS }),
            ),
            slide: Track::new(
                if reduced { 0.0 } else { -10.0 },
                0.0,
                now,
                duration(ENTER_MS),
            ),
            hover: Track::new(0.0, 0.0, now, Duration::ZERO),
            leaving: false,
            hovered: false,
        }
    }
    fn rect(&self, now: Instant) -> Rect {
        Rect([
            PAD,
            self.y.sample(now).0 + self.slide.sample(now).0,
            CARD_W,
            height(&self.card),
        ])
    }
    fn exit(&mut self, now: Instant, reduced: bool) {
        if self.leaving {
            return;
        }
        self.leaving = true;
        self.alpha.retarget(0.0, now, duration(EXIT_MS));
        self.slide
            .retarget(if reduced { 0.0 } else { -6.0 }, now, duration(EXIT_MS));
    }
    fn place(&mut self, y: f32, now: Instant, reduced: bool) {
        if (self.target_y - y).abs() > 0.01 {
            self.target_y = y;
            self.y.retarget(
                y,
                now,
                if reduced {
                    Duration::ZERO
                } else {
                    duration(REFLOW_MS)
                },
            );
        }
        if self.leaving {
            self.leaving = false;
            self.alpha.retarget(1.0, now, duration(ENTER_MS));
            self.slide.retarget(0.0, now, duration(ENTER_MS));
        }
    }
    fn done(&self, now: Instant) -> bool {
        self.leaving && self.alpha.sample(now).1
    }
    fn animating(&self, now: Instant) -> bool {
        !self.y.sample(now).1
            || !self.alpha.sample(now).1
            || !self.slide.sample(now).1
            || !self.hover.sample(now).1
    }
}
pub struct View {
    rx: Receiver<Snapshot>,
    cards: Vec<AnimatedCard>,
    initial: Option<Vec<Card>>,
    disconnected: bool,
    now: Instant,
    was_animating: bool,
    surface_height: u32,
    reduced: bool,
    opaque: bool,
    liquid: bool,
    outline: [f32; 4],
    outline_width: f32,
    position: String,
    dark: bool,
    pub hover: Option<(u32, i32)>,
}
impl View {
    pub fn new() -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else {
                    break;
                };
                if let Some(s) = parse(&line)
                    && tx.send(s).is_err()
                {
                    break;
                }
            }
        });
        let first = rx.recv().ok()?;
        if first.cards.is_empty() {
            return None;
        }
        if first.sound {
            play_sound();
        }
        let prefs = crate::config::Config::load();
        let surface_height = stack_height(first.cards.iter());
        let material = prefs.glass_params();
        // Keep the launcher rim width, but use half its equivalent black contrast.
        let dark = prefs.theme.is_dark();
        let outline = if dark {
            [0.76, 0.76, 0.81, 0.12]
        } else {
            [
                0.0,
                0.0,
                0.0,
                0.5 * material.outline_opacity * (1.0 - material.outline_rgb[0]),
            ]
        };
        // Start animation only after the GPU/window is ready, not during cold startup.
        Some(Self {
            rx,
            cards: Vec::new(),
            initial: Some(first.cards),
            disconnected: false,
            now: Instant::now(),
            was_animating: false,
            surface_height,
            reduced: first.reduced.unwrap_or(prefs.notifications.reduce_motion),
            opaque: prefs.glass.reduce_transparency,
            liquid: prefs.glass.liquid_glass_enabled,
            outline,
            outline_width: material.outline_width,
            position: first.position,
            dark,
            hover: None,
        })
    }
    pub fn position(&self) -> &str {
        &self.position
    }
    pub fn size(&self) -> [u32; 2] {
        [WIDTH, self.surface_height]
    }
    fn card_rect(&self, a: &AnimatedCard) -> Rect {
        anchored_rect(a.rect(self.now), self.surface_height, &self.position)
    }
    fn reconcile(&mut self, cards: Vec<Card>, now: Instant) {
        let required = stack_height(cards.iter());
        self.surface_height = self.surface_height.max(required);
        let mut old = std::mem::take(&mut self.cards);
        let mut next = Vec::new();
        let mut y = PAD;
        for card in cards {
            let h = height(&card);
            if let Some(i) = old.iter().position(|a| a.card.id == card.id) {
                let mut a = old.remove(i);
                a.card = card;
                a.place(y, now, self.reduced);
                next.push(a);
            } else {
                next.push(AnimatedCard::new(card, y, now, self.reduced));
            }
            y += h + GAP;
        }
        for a in &mut old {
            a.exit(now, self.reduced);
        }
        // Departing cards render beneath the live stack, and are not clickable.
        old.extend(next);
        self.cards = old;
        if self
            .hover
            .is_some_and(|(id, _)| !self.cards.iter().any(|a| a.card.id == id && !a.leaving))
        {
            self.hover = None;
        }
    }
    pub fn poll(&mut self) -> bool {
        self.now = Instant::now();
        let now = self.now;
        let mut dirty = false;
        if let Some(cards) = self.initial.take() {
            self.reconcile(cards, now);
            dirty = true;
        }
        loop {
            match self.rx.try_recv() {
                Ok(s) => {
                    if s.sound && !s.cards.is_empty() {
                        play_sound();
                    }
                    if self.position != s.position {
                        self.position = s.position.clone();
                        dirty = true;
                    }
                    if let Some(reduced) = s.reduced {
                        self.reduced = reduced;
                    }
                    let prefs = crate::config::Config::load();
                    let liquid = prefs.glass.liquid_glass_enabled;
                    if self.liquid != liquid {
                        self.liquid = liquid;
                        dirty = true;
                    }
                    let unchanged = self
                        .cards
                        .iter()
                        .filter(|a| !a.leaving)
                        .map(|a| &a.card)
                        .eq(s.cards.iter());
                    if !unchanged {
                        self.reconcile(s.cards, now);
                        dirty = true;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.disconnected = true;
                    break;
                }
            }
        }
        let len = self.cards.len();
        self.cards.retain(|a| !a.done(now));
        dirty |= len != self.cards.len();
        let animating = self.cards.iter().any(|a| a.animating(now));
        if !animating {
            let target = stack_height(self.cards.iter().filter(|a| !a.leaving).map(|a| &a.card));
            if target != self.surface_height {
                self.surface_height = target;
                dirty = true;
            }
        }
        dirty |= animating || self.was_animating;
        self.was_animating = animating;
        dirty
    }
    pub fn finished(&self) -> bool {
        self.disconnected || (self.initial.is_none() && self.cards.is_empty())
    }
    pub fn opacity(&self) -> (f32, bool) {
        (1.0, !self.was_animating)
    }
    pub fn wants_blur(&self) -> bool {
        !self.opaque
    }
    // Identical continuous contour for input and compositor blur. Never mark
    // the rectangular transparent margin or gap as opaque / blurred.
    pub fn regions(&self, for_blur: bool) -> Vec<[i32; 4]> {
        let [sw, sh] = self.size();
        let mut result = Vec::new();
        if for_blur && self.opaque {
            return result;
        }
        for a in &self.cards {
            let opacity = a.alpha.sample(self.now).0;
            if opacity <= 0.04 || (!for_blur && a.leaving) {
                continue;
            }
            let [x, y, w, h] = self.card_rect(a).0;
            let curve = crate::geometry::Curve::for_rect(1.0, RADIUS, w, h);
            result.extend(curve.region_at(
                (w, h),
                (sw as i32, sh as i32),
                (1.0, 1.0),
                RADIUS,
                [x + w * 0.5, y + h * 0.5],
            ));
        }
        result
    }
    fn hit(&self, p: [f64; 2]) -> Option<(u32, i32)> {
        for a in self.cards.iter().rev() {
            if a.leaving || a.alpha.sample(self.now).0 <= 0.04 {
                continue;
            }
            let c = &a.card;
            let r = self.card_rect(a);
            if !inside(r, p) {
                continue;
            }
            if inside(close_rect(r), p) {
                return Some((c.id, -2));
            }
            for (j, ar) in action_rects(r, c.actions.len()).into_iter().enumerate() {
                if inside(ar, p) {
                    return Some((c.id, j as i32));
                }
            }
            return Some((c.id, if c.default { -1 } else { -3 }));
        }
        None
    }
    pub fn clickable(&self) -> bool {
        self.hover.is_some_and(|(_, action)| action != -3)
    }
    pub fn pointer(&mut self, p: Option<[f64; 2]>) -> bool {
        let next = p.and_then(|p| self.hit(p));
        let changed = next != self.hover;
        if changed {
            let now = Instant::now();
            for a in &mut self.cards {
                let hovered = next.is_some_and(|(id, _)| id == a.card.id) && !a.leaving;
                if hovered != a.hovered {
                    a.hovered = hovered;
                    a.hover
                        .retarget(if hovered { 1.0 } else { 0.0 }, now, duration(HOVER_MS));
                }
            }
        }
        self.hover = next;
        changed
    }
    pub fn click(&self, p: [f64; 2]) {
        if let Some((id, action)) = self.hit(p) {
            if action == -3 {
                return;
            }
            let mut out = std::io::stdout().lock();
            if action == -2 {
                let _ = writeln!(out, "close\t{id}");
            } else {
                let _ = writeln!(out, "action\t{id}\t{action}");
            }
            let _ = out.flush();
        }
    }
    pub fn scene(&self, backdrop: bool) -> LayerNode {
        let mut root = LayerNode::default();
        let fg = if self.dark { [235, 235, 240, 255] } else { FG };
        for a in &self.cards {
            let c = &a.card;
            let r = self.card_rect(a);
            let [x, y, w, h] = r.0;
            let opacity = a.alpha.sample(self.now).0;
            if opacity <= 0.0 {
                continue;
            }
            let mut group = LayerNode {
                transform: Transform {
                    opacity,
                    ..Default::default()
                },
                ..Default::default()
            };
            // Nearly invisible single soft shadow; the rim defines the edge.
            let mut shadow = panel(Rect([x, y + 1.0, w, h]), RADIUS, [0.0, 0.0, 0.0, 0.018]);
            shadow.shadow_softness = 28.0;
            group.children.push(LayerNode {
                panel: Some(shadow),
                ..Default::default()
            });
            let alpha = if backdrop && !self.opaque {
                if self.liquid { 0.65 } else { 0.81 }
            } else {
                0.98
            };
            let mut bg = panel(
                r,
                RADIUS,
                if self.dark {
                    [0.13, 0.13, 0.15, alpha]
                } else {
                    [0.98, 0.98, 0.985, alpha]
                },
            );
            bg.outline = self.outline;
            bg.outline_width = self.outline_width;
            let mut card = LayerNode {
                panel: Some(bg),
                mask_to_panel: true,
                ..Default::default()
            };
            let mut icon = if c.icon.starts_with('/') {
                c.icon.clone()
            } else {
                format!("mixer-app:{}\n{}", c.icon, c.app)
            };
            if self.dark {
                crate::renderer::theme::dark_scene_icon(&mut icon);
            }
            card.children.push(LayerNode {
                icon: Some(SceneIcon {
                    name: icon,
                    rect: icon_rect(r),
                    opacity: 1.0,
                }),
                ..Default::default()
            });
            let tx = x + 66.0;
            let tw = w - 82.0;
            card.children.push(text(
                Rect([tx, y + 7.0, tw - 45.0, 17.0]),
                &c.app,
                13.0,
                fg,
                BOLD_LEFT,
            ));
            card.children.push(text(
                Rect([tx, y + 22.0, tw - 12.0, 17.0]),
                &c.title,
                13.0,
                fg,
                1,
            ));
            let bh = h - 39.0 - if c.actions.is_empty() { 8.0 } else { 37.0 };
            if !c.body.is_empty() {
                card.children.push(text(
                    Rect([tx, y + 39.0, tw, bh.max(15.0)]),
                    &c.body,
                    12.5,
                    fg,
                    COMPACT_WRAP,
                ));
            }
            let close = close_rect(r);
            let hover = a.hover.sample(self.now).0;
            card.children.push(LayerNode {
                panel: Some(panel(
                    close,
                    10.0,
                    if self.dark {
                        [1.0, 1.0, 1.0, 0.06 + 0.08 * hover]
                    } else {
                        [0.0, 0.0, 0.0, 0.04 + 0.07 * hover]
                    },
                )),
                ..Default::default()
            });
            card.children.push(text(
                close,
                "×",
                15.0,
                if self.dark {
                    [190, 190, 200, (145.0 + 110.0 * hover) as u8]
                } else {
                    [80, 80, 86, (145.0 + 110.0 * hover) as u8]
                },
                2,
            ));
            for (j, (ar, name)) in action_rects(r, c.actions.len())
                .into_iter()
                .zip(&c.actions)
                .enumerate()
            {
                let active = self.hover == Some((c.id, j as i32));
                card.children.push(LayerNode {
                    panel: Some(panel(
                        ar,
                        6.0,
                        if self.dark {
                            if active {
                                [0.35, 0.35, 0.39, 0.9]
                            } else {
                                [0.24, 0.24, 0.28, 0.85]
                            }
                        } else if active {
                            [0.75, 0.76, 0.79, 0.9]
                        } else {
                            [0.87, 0.88, 0.9, 0.85]
                        },
                    )),
                    ..Default::default()
                });
                card.children.push(text(ar, name, 11.0, fg, 2));
            }
            group.children.push(card);
            root.children.push(group);
        }
        root
    }
}
fn stack_height<'a>(cards: impl Iterator<Item = &'a Card>) -> u32 {
    let mut total = 2.0 * PAD;
    let mut count = 0;
    for card in cards {
        total += height(card);
        count += 1;
    }
    (total + GAP * (count as f32 - 1.0).max(0.0)).ceil() as u32
}
fn icon_rect(r: Rect) -> Rect {
    let [x, y, _, h] = r.0;
    Rect([x + 12.0, y + (h - 42.0) * 0.5, 42.0, 42.0])
}
fn close_rect(r: Rect) -> Rect {
    let [x, y, w, _] = r.0;
    Rect([x + w - 32.0, y + 8.0, 20.0, 20.0])
}
fn action_rects(r: Rect, n: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let [x, y, w, h] = r.0;
    let aw = (w - 78.0 - (n - 1) as f32 * 6.0) / n as f32;
    (0..n)
        .map(|i| Rect([x + 66.0 + i as f32 * (aw + 6.0), y + h - 30.0, aw, 22.0]))
        .collect()
}
fn inside(r: Rect, p: [f64; 2]) -> bool {
    let [x, y, w, h] = r.0.map(f64::from);
    p[0] >= x && p[0] < x + w && p[1] >= y && p[1] < y + h
}
fn panel(r: Rect, radius: f32, fill: [f32; 4]) -> Panel {
    Panel {
        rect: r.0,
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
fn text(r: Rect, s: &str, size: f32, color: [u8; 4], align: u8) -> LayerNode {
    LayerNode {
        label: Some(Label {
            text: s.into(),
            rect: r,
            font_size: size,
            color,
            input_caret: None,
            row_align: align,
            align_right: false,
        }),
        ..Default::default()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_roundtrip() {
        let s = parse("1|7\t446973636f7264\t\t4869\t68656c6c6f\t1\t4f70656e\n").unwrap();
        assert!(s.sound);
        assert_eq!(s.cards[0].app, "Discord");
        assert_eq!(s.cards[0].actions, vec!["Open"]);
        assert!(parse("0|1\tZZ\t\t\t\t0").is_none());
    }
    fn example(id: u32) -> Card {
        Card {
            id,
            app: "App".into(),
            icon: String::new(),
            title: "Title".into(),
            body: "Body".into(),
            default: true,
            actions: Vec::new(),
        }
    }
    #[test]
    fn icon_center_matches_card_with_or_without_actions() {
        let mut c = example(1);
        for body in [
            "",
            "Short message",
            "A longer message that should wrap over two lines in the notification",
        ] {
            c.body = body.into();
            for actions in [false, true] {
                c.actions = if actions {
                    vec!["Open".into()]
                } else {
                    Vec::new()
                };
                let r = Rect([PAD, 32.0, CARD_W, height(&c)]);
                let i = icon_rect(r).0;
                assert_eq!(i[1] + i[3] * 0.5, r.0[1] + r.0[3] * 0.5);
            }
        }
    }
    #[test]
    fn bottom_stack_and_motion_are_mirrored() {
        let now = Instant::now();
        let a = AnimatedCard::new(example(1), PAD, now, false);
        let mut card = example(2);
        card.actions = vec!["Open".into()];
        let mut b = AnimatedCard::new(card, PAD + height(&a.card) + GAP, now, false);
        let sh = stack_height([&a.card, &b.card].into_iter());
        let end = now + duration(ENTER_MS);
        for position in ["top-left", "top-right", "bottom-left", "bottom-right"] {
            let first = anchored_rect(a.rect(end), sh, position).0;
            let second = anchored_rect(b.rect(end), sh, position).0;
            let start = anchored_rect(b.rect(now), sh, position).0;
            if bottom_anchored(position) {
                assert_eq!(first[1] + first[3], sh as f32 - PAD);
                assert_eq!(first[1] - second[1] - second[3], GAP);
                assert_eq!(start[1] - second[1], 10.0);
                let grown = anchored_rect(a.rect(end), sh + 100, position).0;
                assert_eq!(grown[1] - first[1], 100.0);
            } else {
                assert_eq!(first[1], PAD);
                assert_eq!(second[1] - first[1] - first[3], GAP);
                assert_eq!(second[1] - start[1], 10.0);
            }
        }
        let settled = anchored_rect(b.rect(end), sh, "bottom-right").0;
        b.exit(end, false);
        let exiting = anchored_rect(b.rect(end + duration(EXIT_MS)), sh, "bottom-right").0;
        assert_eq!(exiting[1] - settled[1], 6.0);
    }
    #[test]
    fn stack_regions_do_not_overlap() {
        let now = Instant::now();
        let a = AnimatedCard::new(example(1), PAD, now, false);
        let b = AnimatedCard::new(example(2), PAD + height(&a.card) + GAP, now, false);
        let end = now + duration(ENTER_MS);
        let ar = a.rect(end).0;
        let br = b.rect(end).0;
        assert!(ar[1] + ar[3] < br[1]);
        assert_eq!(action_rects(a.rect(end), 3).len(), 3);
    }
    #[test]
    fn reflow_and_exit_retarget_without_a_jump() {
        let now = Instant::now();
        let mut a = AnimatedCard::new(example(1), PAD + 90.0, now, false);
        let mid = now + duration(90);
        let before = a.rect(mid);
        let alpha = a.alpha.sample(mid).0;
        a.place(PAD, mid, false);
        assert_eq!(before, a.rect(mid));
        a.exit(mid, false);
        assert_eq!(alpha, a.alpha.sample(mid).0);
        assert!(a.done(mid + duration(EXIT_MS)));
    }
    #[test]
    fn reduced_motion_does_not_slide() {
        let now = Instant::now();
        let a = AnimatedCard::new(example(1), PAD, now, true);
        assert_eq!(a.rect(now).0[1], PAD);
    }
}

#[derive(Clone, Debug)]
pub struct KnownApp {
    pub key: String,
    pub name: String,
    pub icon: String,
}
#[derive(Clone, Debug)]
pub struct HistoryItem {
    pub app: String,
    pub title: String,
    pub body: String,
    pub when: String,
}
#[derive(Default)]
pub struct HistoryIndex {
    pub apps: Vec<KnownApp>,
    pub history: Vec<HistoryItem>,
    stamp: Option<std::time::SystemTime>,
    last: Option<Instant>,
}
fn state_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|p| p.join(".local/state"))
        })
        .map(|p| p.join("hks-shell"))
}
impl HistoryIndex {
    pub fn refresh(&mut self, force: bool) -> bool {
        let now = Instant::now();
        if !force
            && self
                .last
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
        {
            return false;
        }
        self.last = Some(now);
        let Some(path) = state_dir().map(|p| p.join("notification-index")) else {
            return false;
        };
        let stamp = std::fs::metadata(&path)
            .ok()
            .and_then(|m| m.modified().ok());
        if !force && stamp == self.stamp {
            return false;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            return false;
        };
        if text.len() > 8_000_000 {
            return false;
        }
        let (apps, history) = parse_index(&text);
        self.apps = apps;
        self.history = history;
        self.stamp = stamp;
        true
    }
    pub fn clear(&self) -> Result<(), String> {
        use std::os::unix::fs::OpenOptionsExt;
        let dir = state_dir().ok_or("State directory unavailable")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(dir.join("clear-notification-history"))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
fn parse_index(text: &str) -> (Vec<KnownApp>, Vec<HistoryItem>) {
    let mut apps = Vec::new();
    let mut history = Vec::new();
    for row in text.lines() {
        let mut f = row.split('\t');
        match f.next() {
            Some("A") if apps.len() < 4096 => {
                if let (Some(key), Some(name), Some(icon)) = (
                    f.next().and_then(unhex),
                    f.next().and_then(unhex),
                    f.next().and_then(unhex),
                ) {
                    apps.push(KnownApp { key, name, icon });
                }
            }
            Some("H") if history.len() < 100 => {
                if let (Some(app), Some(title), Some(body), Some(when)) = (
                    f.next().and_then(unhex),
                    f.next().and_then(unhex),
                    f.next().and_then(unhex),
                    f.next().and_then(unhex),
                ) {
                    history.push(HistoryItem {
                        app,
                        title,
                        body,
                        when,
                    });
                }
            }
            _ => {}
        }
    }
    (apps, history)
}
#[cfg(test)]
mod history_index_tests {
    use super::*;
    #[test]
    fn index_decodes_and_skips_malformed_rows() {
        let (a, h) = parse_index("A\t617070\t417070\t\nH\t417070\t4869\t\t3132\nA\tZZ\t00\t00\n");
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].key, "app");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].title, "Hi");
    }
}
