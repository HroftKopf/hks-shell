//! Settings layout and interaction, in logical coordinates.
//! Shared by the xdg-shell host and layout tests; no Wayland or GPU ownership.
use crate::renderer::{
    hierarchy::{Label, LayerNode, Rect, SceneIcon},
    layout::horizontal_split,
    panels::Panel,
};

// One circular outer contour, matching Niri's global 16px radius.
// The sidebar is now an integrated surface, not a floating card.
pub const CORNER_RADIUS: f32 = 16.0;
const MAX_GROUP_WIDTH: f32 = 720.0;
// Independent interface zoom, applied before Wayland output scaling.
const UI_SCALE: f32 = 1.15;
const SOUND_SCALE: f32 = 1.035;
const SIDEBAR: f32 = 210.0;
const PADDING: f32 = 8.0;
const GAP: f32 = 10.0;
const FG: [u8; 4] = [31, 31, 34, 255];
const SECONDARY: [u8; 4] = [100, 100, 105, 255];
const MUTED: [u8; 4] = [150, 150, 155, 255];
const ACCENT: [f32; 4] = [44.0 / 255.0, 111.0 / 255.0, 225.0 / 255.0, 1.0];
const ACCENT_TEXT: [u8; 4] = [0, 92, 190, 255];
const WINDOW_FILL: [f32; 4] = [250.0 / 255.0, 250.0 / 255.0, 250.0 / 255.0, 1.0];
const SIDEBAR_OPACITY: f32 = 0.90;
// Cover the independently antialiased shared edge at fractional scales.
// Only the backing overlaps; the sidebar hit/scroll/blur geometry stays put.
const BACKING_OVERLAP: f32 = 1.5 / UI_SCALE;
const SIDEBAR_FILL: [f32; 4] = [237.0 / 255.0, 237.0 / 255.0, 238.0 / 255.0, 1.0];
const GROUP_FILL: [f32; 4] = [246.0 / 255.0, 246.0 / 255.0, 247.0 / 255.0, 1.0];
const ROW_H: f32 = 36.0;
const HISTORY_MAX: usize = 64;
const CATEGORY_H: f32 = 30.0;
const CATEGORY_GAP: f32 = 3.0;
const CATEGORY_GROUP_GAP: f32 = 10.0;
pub const INITIAL: [u32; 2] = [943, 644];
pub const MINIMUM: [u32; 2] = [782, 500];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Wifi,
    Bluetooth,
    Network,
    Battery,
    General,
    Accessibility,
    Appearance,
    DesktopDock,
    Displays,
    MenuBar,
    Launcher,
    Wallpaper,
    Notifications,
    Sound,
    Focus,
    Language,
    About,
}
// Connectivity & power / appearance / shell / alerts / system.
// Keep the stabilized pages intact, and keep search/keyboard order aligned.
const PAGES: [Page; 17] = [
    Page::Wifi,
    Page::Bluetooth,
    Page::Network,
    Page::Battery,
    Page::Appearance,
    Page::Displays,
    Page::Wallpaper,
    Page::DesktopDock,
    Page::MenuBar,
    Page::Launcher,
    Page::Sound,
    Page::Notifications,
    Page::Focus,
    Page::General,
    Page::Accessibility,
    Page::Language,
    Page::About,
];
const CATEGORY_GROUP_STARTS: [usize; 4] = [4, 7, 10, 13];
impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
            Self::Network => "Network",
            Self::Battery => "Battery",
            Self::General => "General",
            Self::Accessibility => "Accessibility",
            Self::Appearance => "Appearance",
            Self::DesktopDock => "Desktop & Dock",
            Self::Displays => "Displays",
            Self::MenuBar => "Menu Bar",
            Self::Launcher => "Launcher",
            Self::Wallpaper => "Wallpaper",
            Self::Notifications => "Notifications",
            Self::Sound => "Sound",
            Self::Focus => "Focus",
            Self::Language => "Language",
            Self::About => "About",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            Self::Wifi => "filetype:settings-wifi",
            Self::Bluetooth => "filetype:settings-bluetooth",
            Self::Network => "filetype:settings-network",
            Self::Battery => "filetype:settings-battery",
            Self::General => "filetype:settings-general",
            Self::Accessibility => "filetype:settings-accessibility",
            Self::Appearance => "filetype:settings-appearance",
            Self::DesktopDock => "filetype:settings-desktop-dock",
            Self::Displays => "filetype:settings-displays",
            Self::MenuBar => "filetype:settings-menu-bar",
            Self::Launcher => "filetype:settings-launcher",
            Self::Wallpaper => "filetype:settings-wallpaper",
            Self::Notifications => "filetype:settings-notifications",
            Self::Sound => "filetype:settings-sound",
            Self::Focus => "filetype:settings-focus",
            Self::Language => "filetype:settings-language",
            Self::About => "filetype:settings-about",
        }
    }
    fn next(self, back: bool) -> Self {
        let i = PAGES.iter().position(|p| *p == self).unwrap_or(0);
        PAGES[(i + if back { PAGES.len() - 1 } else { 1 }) % PAGES.len()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Category(Page),
    Search,
    ClearSearch,
    SidebarScrollbar,
    Back,
    Forward,
    OpenConfig,
    PositionDown,
    PositionUp,
    ReduceTransparency,
    ThemeChoice(bool),
    GlassMaterial(bool),
    GlassDensity,
    LauncherOpacity,
    WallpaperFile(usize),
    WallpaperAdd,
    CropPan,
    CropZoom,
    CropReset,
    CropCancel,
    CropApply,
    NotificationEnabled,
    NotificationSounds,
    NotificationFlag(usize),
    NotificationPosition,
    NotificationDuration,
    NotificationCount,
    NotificationMenuItem(usize),
    NotificationMenuDismiss,
    NotificationTab(u8),
    NotificationSearch,
    NotificationSearchClear,
    NotificationApp(usize),
    NotificationAppFlag(usize, usize),
    NotificationClear,
    NotificationTest,
    DisplaySelect(usize),
    DisplayPicker(usize),
    DisplayItem(usize),
    DisplayDismiss,
    DisplayRefresh,
    DisplayKeep,
    DisplayRevert,
    DisplayCustomInput,
    DisplayCustomApply,
    DisplayCustomCancel,
    Audio(SoundHit),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SoundHit {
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
struct NotificationMenu {
    kind: Option<usize>,
    animation: crate::animation::DropdownMotion,
}
impl NotificationMenu {
    fn set_open(&mut self, open: bool) {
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
    ALERT_ROW * notification_menu_items(kind).len() as f32 + 10.0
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
            if contains(alert_item(rect, i), p) {
                return Some(Hit::NotificationMenuItem(i));
            }
        }
    }
    if open || contains(alert_surface(header, gap), p) {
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
const ALERT_ITEMS: [(&str, &str); 4] = [
    ("default", "Default"),
    ("glass", "Glass"),
    ("pop", "Pop"),
    ("none", "None"),
];
pub struct Settings {
    page: Page,
    history: Vec<Page>,
    history_index: usize,
    sidebar_scroll: f32,
    sidebar_drag: Option<f32>, // offset from thumb top in design pixels
    scroll_motion: [crate::animation::SmoothScroll; 6],
    launcher_scroll: f32,
    system_theme_job: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    system_theme_status: Option<String>,
    theme_motion: Option<crate::animation::Track>,
    displays: crate::displays::Displays,
    display_scroll: f32,
    display_menu: Option<usize>,
    display_motion: crate::animation::DropdownMotion,
    display_custom: Option<(String, String)>,
    notification_scroll: f32,
    notification_tab: u8,
    notification_app: Option<String>,
    notification_index: crate::notifications::HistoryIndex,
    notification_tab_visual: f32,
    notification_tab_motion: Option<crate::animation::Track>,
    notification_menu: NotificationMenu,
    notification_app_motion: std::collections::BTreeMap<String, AppDisclosure>,
    notification_query: String,
    notification_search_focused: bool,
    query: String,
    search_focused: bool,
    account: String,
    hover: Option<Hit>,
    status: Option<String>,
    config: crate::config::Config,
    audio: Option<crate::audio::Audio>,
    wallpaper: crate::wallpaper::Wallpaper,
    wallpaper_scroll: f32,
    wallpaper_output: Option<[u32; 2]>,
    crop_drag: Option<(Hit, [f64; 2])>,
    appearance_drag: Option<u32>,
    glass_drag: Option<(u32, std::time::Instant)>,
    sound_scroll: f32,
    sound_input: bool,
    tab_visual: f32,
    tab_motion: Option<crate::animation::Track>,
    expanded_apps: std::collections::BTreeSet<u64>,
    mixer_motion: std::collections::BTreeMap<u64, crate::animation::Track>,
    sound_drag: Option<(SoundHit, f32)>,
    alert_animation: crate::animation::DropdownMotion,
    last_level: u8,
    peak_level: u8,
    peak_until: Option<std::time::Instant>,
    drag_device: Option<crate::audio::Device>,
    drag_sent: Option<(std::time::Instant, u32)>,
    toggle_visual: Option<[crate::animation::ToggleMotion; 10]>,
    sound_tick: Option<std::time::Instant>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            page: Page::General,
            history: vec![Page::General],
            history_index: 0,
            sidebar_scroll: 0.0,
            sidebar_drag: None,
            scroll_motion: Default::default(),
            launcher_scroll: 0.0,
            system_theme_job: None,
            system_theme_status: None,
            theme_motion: None,
            displays: Default::default(),
            display_scroll: 0.0,
            display_menu: None,
            display_motion: Default::default(),
            display_custom: None,
            notification_scroll: 0.0,
            notification_tab: 0,
            notification_app: None,
            notification_index: Default::default(),
            notification_tab_visual: 0.0,
            notification_tab_motion: None,
            notification_menu: Default::default(),
            notification_app_motion: Default::default(),
            notification_query: String::new(),
            notification_search_focused: false,
            query: String::new(),
            search_focused: false,
            account: local_account(),
            hover: None,
            status: None,
            config: crate::config::Config::load(),
            audio: Some(crate::audio::Audio::new()),
            wallpaper: Default::default(),
            wallpaper_scroll: 0.0,
            wallpaper_output: None,
            crop_drag: None,
            appearance_drag: None,
            glass_drag: None,
            sound_scroll: 0.0,
            sound_input: false,
            tab_visual: 0.0,
            tab_motion: None,
            expanded_apps: Default::default(),
            mixer_motion: Default::default(),
            sound_drag: None,
            alert_animation: Default::default(),
            last_level: 0,
            peak_level: 0,
            peak_until: None,
            drag_device: None,
            drag_sent: None,
            toggle_visual: None,
            sound_tick: None,
        }
    }
}

fn layout(size: [u32; 2]) -> Option<crate::renderer::layout::SplitLayout> {
    horizontal_split(
        size.map(|x| x as f32 / UI_SCALE),
        PADDING / UI_SCALE,
        GAP / UI_SCALE,
        SIDEBAR,
        260.0,
    )
}
pub fn panels(size: [u32; 2]) -> Vec<Rect> {
    layout(size)
        .map(|l| {
            vec![l.sidebar, l.content]
                .into_iter()
                .map(|r| Rect(r.0.map(|v| v * UI_SCALE)))
                .collect()
        })
        .unwrap_or_default()
}
fn design_point(point: [f64; 2]) -> [f64; 2] {
    point.map(|v| v / f64::from(UI_SCALE))
}
fn sound_content(c: Rect) -> Rect {
    Rect(c.0.map(|v| v / SOUND_SCALE))
}
fn sound_point(p: [f64; 2]) -> [f64; 2] {
    design_point(p).map(|v| v / f64::from(SOUND_SCALE))
}
fn contains(rect: Rect, p: [f64; 2]) -> bool {
    let [x, y, w, h] = rect.0;
    let [px, py] = p.map(|v| v as f32);
    px >= x && px < x + w && py >= y && py < y + h
}
fn sidebar_view(side: Rect) -> Rect {
    let [x, y, w, h] = side.0;
    Rect([x + 10.0, y + 108.0, w - 20.0, h - 120.0])
}
// Categories and the account scroll behind a stationary search control.
// Keep their initial positions, but extend the paint viewport to the top
// of the search capsule. A covered row is never a click target.
fn sidebar_scroll_clip(side: Rect) -> Rect {
    let [x, _, w, _] = sidebar_view(side).0;
    let top = search_rect(side).0[1];
    let bottom = side.0[1] + side.0[3] - 12.0;
    Rect([x, top, w, (bottom - top).max(0.0)])
}
fn sidebar_hit_view(side: Rect) -> Rect {
    let [x, _, w, _] = sidebar_scroll_clip(side).0;
    let search = search_rect(side).0;
    let top = search[1] + search[3];
    let bottom = side.0[1] + side.0[3] - 12.0;
    Rect([x, top, w, (bottom - top).max(0.0)])
}
fn search_rect(side: Rect) -> Rect {
    let [x, y, w, _] = side.0;
    Rect([x + 10.0, y + 12.0, w - 20.0, 30.0])
}
fn clear_rect(side: Rect) -> Rect {
    let [x, y, w, _] = search_rect(side).0;
    Rect([x + w - 25.0, y + 3.0, 22.0, 24.0])
}
fn local_account() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Local user".into())
}
fn filtered_pages(query: &str) -> Vec<Page> {
    let q = query.trim().to_lowercase();
    PAGES
        .into_iter()
        .filter(|p| {
            p.title().to_lowercase().contains(&q)
                || (*p == Page::Launcher && "launcher search".contains(&q))
        })
        .collect()
}
fn filtered_top(i: usize, query: &str) -> f32 {
    if query.trim().is_empty() {
        category_top(i)
    } else {
        i as f32 * (CATEGORY_H + CATEGORY_GAP)
    }
}
fn category_top(i: usize) -> f32 {
    i as f32 * (CATEGORY_H + CATEGORY_GAP)
        + CATEGORY_GROUP_STARTS
            .into_iter()
            .filter(|n| i >= *n)
            .count() as f32
            * CATEGORY_GROUP_GAP
}
// Shared end-of-content spacing for every scrollable settings viewport.
const SCROLL_BOTTOM_FRACTION: f32 = 1.0 / 3.0;
fn padded_scroll_limit(content_height: f32, viewport_height: f32) -> f32 {
    let viewport = viewport_height.max(0.0);
    if content_height <= 0.0 || viewport <= 0.0 {
        return 0.0;
    }
    (content_height + viewport * SCROLL_BOTTOM_FRACTION - viewport).max(0.0)
}
fn scroll_limit(side: Rect, query: &str) -> f32 {
    let n = filtered_pages(query).len();
    if n == 0 {
        return 0.0;
    }
    padded_scroll_limit(
        filtered_top(n - 1, query) + CATEGORY_H,
        sidebar_view(side).0[3],
    )
}
// One geometry source for rendering, hit-testing and dragging.
#[derive(Clone, Copy, Debug)]
struct SidebarScrollbar {
    track: Rect,
    thumb: Rect,
    limit: f32,
}
impl SidebarScrollbar {
    fn grab_offset(self, y: f32) -> f32 {
        if y >= self.thumb.0[1] && y <= self.thumb.0[1] + self.thumb.0[3] {
            y - self.thumb.0[1]
        } else {
            self.thumb.0[3] * 0.5
        }
    }
    fn scroll_at(self, y: f32, grab: f32) -> f32 {
        let travel = self.track.0[3] - self.thumb.0[3];
        if travel <= 0.0 {
            return 0.0;
        }
        ((y - grab - self.track.0[1]) / travel).clamp(0.0, 1.0) * self.limit
    }
}
fn sidebar_scrollbar(side: Rect, scroll: f32, query: &str) -> Option<SidebarScrollbar> {
    let limit = scroll_limit(side, query);
    let [x, y, w, h] = sidebar_view(side).0;
    if limit <= 0.0 || h <= 20.0 {
        return None;
    }
    let thumb = (h * h / (h + limit)).max(20.0).min(h);
    let offset = (h - thumb) * scroll.clamp(0.0, limit) / limit;
    // Keep the 3px visual thumb but use a wider 9px hit area.
    let track = Rect([x + w + 0.0, y, 9.0, h]);
    Some(SidebarScrollbar {
        track,
        thumb: Rect([x + w + 2.0, y + offset, 3.0, thumb]),
        limit,
    })
}
fn category_rows(side: Rect, scroll: f32, query: &str) -> Vec<(Rect, Page)> {
    let view = sidebar_view(side);
    let [x, y, w, _] = view.0;
    let scroll = scroll.clamp(0.0, scroll_limit(side, query));
    filtered_pages(query)
        .into_iter()
        .enumerate()
        .filter_map(|(i, page)| {
            let rect = Rect([x, y + filtered_top(i, query) - scroll, w, CATEGORY_H]);
            rect.intersect(sidebar_scroll_clip(side))
                .map(|_| (rect, page))
        })
        .collect()
}
fn nav_rect(content: Rect, forward: bool) -> Rect {
    let [x, y, _, _] = group_rect(content, 59.0, 1).0;
    Rect([x + if forward { 30.0 } else { 0.0 }, y - 70.0, 30.0, 32.0])
}
fn group_rect(content: Rect, top: f32, count: usize) -> Rect {
    let [x, y, w, _] = content.0;
    let width = (w - 32.0).min(MAX_GROUP_WIDTH);
    Rect([
        x + (w - width) * 0.5,
        y + top + 23.0,
        width,
        ROW_H * count as f32,
    ])
}
fn wallpaper_aspect(output: Option<[u32; 2]>) -> f32 {
    output
        .filter(|[w, h]| *w > 0 && *h > 0)
        .map_or(16.0 / 9.0, |[w, h]| w as f32 / h as f32)
}
fn wallpaper_header(c: Rect) -> Rect {
    let [x, y, w, _] = group_rect(c, 59.0, 1).0;
    Rect([x, y - 14.0, w, 124.0])
}
fn wallpaper_preview(c: Rect, aspect: f32) -> Rect {
    let [x, y, w, h] = wallpaper_header(c).0;
    let max_w = (w * 0.46).min(210.0);
    let max_h = 112.0;
    let pw = max_w.min(max_h * aspect);
    let ph = pw / aspect;
    Rect([x + 4.0, y + (h - ph) * 0.5, pw, ph])
}
fn wallpaper_add(c: Rect, aspect: f32) -> Rect {
    let [x, y, w, h] = wallpaper_header(c).0;
    let preview = wallpaper_preview(c, aspect);
    let tx = preview.0[0] + preview.0[2] + 16.0;
    Rect([tx, y + h - 36.0, (x + w - tx).min(110.0).max(1.0), 26.0])
}
fn wallpaper_spaces(c: Rect) -> Rect {
    let [x, y, w, h] = wallpaper_header(c).0;
    Rect([x, y + h + 10.0, w, 36.0])
}
fn wallpaper_view(c: Rect) -> Rect {
    let [x, y, w, h] = wallpaper_spaces(c).0;
    let top = y + h + 79.0;
    Rect([x, top, w, (c.0[1] + c.0[3] - top - 35.0).max(0.0)])
}
fn crop_dialog(size: [u32; 2]) -> Rect {
    let [w, h] = size.map(|v| v as f32 / UI_SCALE);
    let dw = (w - 32.0).min(560.0);
    let dh = (h - 30.0).min(470.0);
    Rect([(w - dw) * 0.5, (h - dh) * 0.5, dw, dh])
}
fn crop_image_rect(size: [u32; 2], e: &crate::wallpaper::CropEditor) -> Rect {
    let [x, y, w, h] = crop_dialog(size).0;
    let [iw, ih] = e.dimensions;
    let maxw = w - 36.0;
    let maxh = h - 136.0;
    let scale = (maxw / iw as f32).min(maxh / ih as f32);
    let pw = iw as f32 * scale;
    let ph = ih as f32 * scale;
    Rect([x + (w - pw) * 0.5, y + 47.0 + (maxh - ph) * 0.5, pw, ph])
}
fn crop_controls(size: [u32; 2]) -> [(Hit, Rect); 4] {
    let [x, y, w, h] = crop_dialog(size).0;
    [
        (
            Hit::CropZoom,
            Rect([x + 75.0, y + h - 77.0, w - 150.0, 24.0]),
        ),
        (Hit::CropReset, Rect([x + 18.0, y + h - 36.0, 72.0, 26.0])),
        (
            Hit::CropCancel,
            Rect([x + w - 198.0, y + h - 36.0, 82.0, 26.0]),
        ),
        (
            Hit::CropApply,
            Rect([x + w - 108.0, y + h - 36.0, 90.0, 26.0]),
        ),
    ]
}
fn wallpaper_cols(c: Rect) -> usize {
    ((wallpaper_view(c).0[2] + 12.0) / 130.0)
        .floor()
        .clamp(2.0, 4.0) as usize
}
fn wallpaper_card(c: Rect, aspect: f32) -> [f32; 2] {
    let w =
        (wallpaper_view(c).0[2] - 12.0 * (wallpaper_cols(c) - 1) as f32) / wallpaper_cols(c) as f32;
    [w, (w / aspect).min(102.0) + 25.0]
}
fn wallpaper_limit(c: Rect, n: usize, aspect: f32) -> f32 {
    let rows = n.div_ceil(wallpaper_cols(c));
    let height = (rows as f32 * (wallpaper_card(c, aspect)[1] + 10.0) - 10.0).max(0.0);
    padded_scroll_limit(height, wallpaper_view(c).0[3])
}
fn wallpaper_rows(c: Rect, n: usize, scroll: f32, aspect: f32) -> Vec<(usize, Rect)> {
    let view = wallpaper_view(c);
    let [x, y, _, _] = view.0;
    let scroll = scroll.clamp(0.0, wallpaper_limit(c, n, aspect));
    let cols = wallpaper_cols(c);
    let [w, h] = wallpaper_card(c, aspect);
    (0..n)
        .filter_map(|i| {
            let r = Rect([
                x + (i % cols) as f32 * (w + 12.0),
                y + (i / cols) as f32 * (h + 10.0) - scroll,
                w,
                h,
            ]);
            r.intersect(view).map(|_| (i, r))
        })
        .collect()
}
fn config_rect(content: Rect) -> Rect {
    group_rect(content, 59.0, 1)
}
const GENERAL_LINKS: [Page; 3] = [Page::About, Page::Language, Page::Accessibility];
fn general_link(c: Rect, i: usize) -> Rect {
    notification_row(c, 131.0, i, 0.0)
}
fn position_rect(content: Rect, up: bool) -> Rect {
    let [x, y, w, _] = group_rect(content, 59.0, 2).0;
    Rect([
        x + w - 12.0 - if up { 26.0 } else { 58.0 },
        y + ROW_H + 5.0,
        26.0,
        26.0,
    ])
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
struct AppDisclosure {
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
fn notification_row(c: Rect, top: f32, i: usize, scroll: f32) -> Rect {
    let [x, y, w, _] = group_rect(c, top - scroll, 1).0;
    Rect([x, y + i as f32 * ROW_H, w, ROW_H])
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
fn notification_view(c: Rect) -> Rect {
    let [x, y, w, h] = c.0;
    Rect([x, y + 100.0, w, (h - 100.0).max(0.0)])
}
fn notification_picker_rect(row: Rect) -> Rect {
    let [x, y, w, h] = row.0;
    Rect([x + w - 132.0, y + 4.0, 120.0, h - 8.0])
}
fn notification_action(row: Rect) -> Rect {
    let [x, y, w, h] = row.0;
    Rect([x + w - 132.0, y + 4.0, 120.0, h - 8.0])
}
fn glass_preview_rect(c: Rect) -> Rect {
    let [x, y, w, _] = group_rect(c, 219.0, 5).0;
    Rect([x + 12.0, y + 66.0, w - 24.0, 72.0])
}
fn glass_material_rect(c: Rect, liquid: bool) -> Rect {
    let [x, y, w, _] = group_rect(c, 219.0, 5).0;
    let width = (w - 32.0) * 0.5;
    Rect([
        x + 12.0 + if liquid { width + 8.0 } else { 0.0 },
        y + 30.0,
        width,
        29.0,
    ])
}
fn glass_density_rect(c: Rect) -> Rect {
    let [x, y, w, h] = glass_preview_rect(c).0;
    Rect([x + 19.0, y + h + 4.0, w - 38.0, 24.0])
}
fn glass_density_at(c: Rect, p: [f64; 2]) -> u32 {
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
fn theme_choice_rect(c: Rect, dark: bool) -> Rect {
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
fn theme_preview(c: Rect, dark: bool, selected: bool, hover: bool, theme_phase: f32) -> LayerNode {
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
fn appearance_opacity_rect(c: Rect) -> Rect {
    slider_rect(notification_row(c, 167.0, 1, 0.0))
}
fn appearance_opacity_at(c: Rect, p: [f64; 2]) -> u32 {
    let [x, _, w, _] = appearance_opacity_rect(c).0;
    (35.0 + 65.0 * ((p[0] as f32 - x) / w).clamp(0.0, 1.0)).round() as u32
}
fn transparency_row(content: Rect) -> Rect {
    notification_row(content, 167.0, 2, 0.0)
}
fn launcher_view(c: Rect) -> Rect {
    let [x, y, w, h] = c.0;
    Rect([x, y + 55.0, w, (h - 55.0).max(0.0)])
}
fn launcher_limit(c: Rect) -> f32 {
    padded_scroll_limit(662.0 - 55.0, launcher_view(c).0[3])
}
fn launcher_scrolled(c: Rect, scroll: f32) -> Rect {
    let [x, y, w, h] = c.0;
    Rect([x, y - scroll.clamp(0.0, launcher_limit(c)), w, h])
}
fn launcher_hit(c: Rect, p: [f64; 2], scroll: f32) -> Option<Hit> {
    if !contains(launcher_view(c), p) {
        return None;
    }
    let c = launcher_scrolled(c, scroll);
    for (r, hit) in [
        (position_rect(c, false), Hit::PositionDown),
        (position_rect(c, true), Hit::PositionUp),
        (appearance_opacity_rect(c), Hit::LauncherOpacity),
        (toggle_rect(transparency_row(c)), Hit::ReduceTransparency),
    ] {
        if contains(r, p) {
            return Some(hit);
        }
    }
    None
}
fn toggle_rect(row: Rect) -> Rect {
    let [x, y, w, h] = row.0;
    Rect([x + w - 12.0 - 38.0, y + (h - 22.0) * 0.5, 38.0, 22.0])
}
fn hit(size: [u32; 2], page: Page, p: [f64; 2], scroll: f32, query: &str) -> Option<Hit> {
    let l = layout(size)?;
    if !query.is_empty() && contains(clear_rect(l.sidebar), p) {
        return Some(Hit::ClearSearch);
    }
    if contains(search_rect(l.sidebar), p) {
        return Some(Hit::Search);
    }
    if sidebar_scrollbar(l.sidebar, scroll, query).is_some_and(|bar| contains(bar.track, p)) {
        return Some(Hit::SidebarScrollbar);
    }
    if contains(nav_rect(l.content, false), p) {
        return Some(Hit::Back);
    }
    if contains(nav_rect(l.content, true), p) {
        return Some(Hit::Forward);
    }
    if page == Page::General {
        if contains(config_rect(l.content), p) {
            return Some(Hit::OpenConfig);
        }
        for (i, page) in GENERAL_LINKS.into_iter().enumerate() {
            if contains(general_link(l.content, i), p) {
                return Some(Hit::Category(page));
            }
        }
    }
    if page == Page::Appearance {
        for dark in [false, true] {
            if contains(theme_choice_rect(l.content, dark), p) {
                return Some(Hit::ThemeChoice(dark));
            }
        }
        for liquid in [false, true] {
            if contains(glass_material_rect(l.content, liquid), p) {
                return Some(Hit::GlassMaterial(liquid));
            }
        }
        if contains(glass_density_rect(l.content), p) {
            return Some(Hit::GlassDensity);
        }
    }
    if page == Page::Focus && contains(toggle_rect(notification_row(l.content, 59.0, 0, 0.0)), p) {
        return Some(Hit::NotificationFlag(0));
    }
    if page == Page::Launcher {
        if let Some(h) = launcher_hit(l.content, p, 0.0) {
            return Some(h);
        }
    }
    let view = sidebar_hit_view(l.sidebar);
    if !contains(view, p) {
        return None;
    }
    category_rows(l.sidebar, scroll, query)
        .into_iter()
        .find_map(|(r, page)| contains(r, p).then_some(Hit::Category(page)))
}
impl Settings {
    fn can_back(&self) -> bool {
        self.history_index > 0
    }
    fn can_forward(&self) -> bool {
        self.history_index + 1 < self.history.len()
    }
    fn active_hit(&self, size: [u32; 2], p: [f64; 2]) -> Option<Hit> {
        if let Some(e) = self.wallpaper.editor.as_ref() {
            let p = design_point(p);
            if let Some((hit, _)) = crop_controls(size)
                .into_iter()
                .find(|(_, r)| contains(*r, p))
            {
                return Some(hit);
            }
            return contains(crop_image_rect(size, e), p).then_some(Hit::CropPan);
        }
        if self.page == Page::Displays {
            if let Some(l) = layout(size) {
                if let Some(h) = self.display_hit(l.content, design_point(p)) {
                    return Some(h);
                }
            }
        }
        if self.page == Page::Notifications {
            if let Some(l) = layout(size) {
                if let Some(h) = self.notification_hit(l.content, design_point(p)) {
                    return Some(h);
                }
            }
        }
        if self.page == Page::Wallpaper {
            if let Some(l) = layout(size) {
                let p = design_point(p);
                if !self.wallpaper.busy()
                    && contains(
                        wallpaper_add(l.content, wallpaper_aspect(self.wallpaper_output)),
                        p,
                    )
                {
                    return Some(Hit::WallpaperAdd);
                }
                if !self.wallpaper.busy() && contains(wallpaper_view(l.content), p) {
                    if let Some((i, _)) = wallpaper_rows(
                        l.content,
                        self.wallpaper.files.len(),
                        self.wallpaper_scroll,
                        wallpaper_aspect(self.wallpaper_output),
                    )
                    .into_iter()
                    .find(|(_, r)| contains(*r, p))
                    {
                        return Some(Hit::WallpaperFile(i));
                    }
                }
            }
        }
        if self.page == Page::Sound {
            if let Some(l) = layout(size) {
                if let Some(h) = self.sound_hit(sound_content(l.content), sound_point(p)) {
                    return Some(Hit::Audio(h));
                }
            }
        }
        let p = design_point(p);
        let hit = if self.page == Page::Launcher
            && layout(size).is_some_and(|l| contains(launcher_view(l.content), p))
        {
            layout(size).and_then(|l| launcher_hit(l.content, p, self.launcher_scroll))
        } else {
            hit(size, self.page, p, self.sidebar_scroll, &self.query)
        };
        hit.filter(|h| match h {
            Hit::ThemeChoice(_) => self.system_theme_job.is_none(),
            Hit::Back => self.can_back(),
            Hit::Forward => self.can_forward(),
            Hit::PositionDown => self.config.position_percent() > 20,
            Hit::PositionUp => self.config.position_percent() < 60,
            Hit::LauncherOpacity => !self.config.glass.reduce_transparency,
            _ => true,
        })
    }
    fn show_page(&mut self, page: Page) {
        if self.page == Page::Displays && page != Page::Displays {
            self.displays.decide(false);
        }
        self.page = page;
        self.sidebar_drag = None;
        self.appearance_drag = None;
        self.glass_drag = None;
        self.launcher_scroll = 0.0;
        self.scroll_motion[5].cancel();
        self.display_menu = None;
        self.display_motion = Default::default();
        self.display_custom = None;
        self.display_scroll = 0.0;
        self.scroll_motion[4].cancel();
        if page == Page::Displays {
            self.displays.refresh();
        }
        self.scroll_motion[1].cancel();
        self.scroll_motion[2].cancel();
        self.scroll_motion[3].cancel();
        self.notification_scroll = 0.0;
        self.notification_tab = 0;
        self.notification_app = None;
        self.notification_tab_visual = 0.0;
        self.notification_tab_motion = None;
        self.notification_menu = Default::default();
        self.notification_app_motion.clear();
        self.notification_query.clear();
        self.notification_search_focused = false;
        if page == Page::Notifications {
            self.notification_index.refresh(true);
        }
        if page == Page::Wallpaper {
            self.wallpaper.refresh();
            self.wallpaper_scroll = 0.0;
        }
        if page == Page::Sound {
            if self.audio.is_none() {
                self.audio = Some(crate::audio::Audio::new());
            }
        } else if let Some(audio) = self.audio.as_mut() {
            if audio.measuring {
                audio.stop_meter();
            }
        }
        self.sound_scroll = 0.0;
        self.sound_input = false;
        self.tab_visual = 0.0;
        self.tab_motion = None;
        self.expanded_apps.clear();
        self.mixer_motion.clear();
        self.sound_drag = None;
        self.alert_animation = Default::default();
        self.last_level = 0;
        self.peak_level = 0;
        self.peak_until = None;
        self.drag_device = None;
        self.drag_sent = None;
        self.toggle_visual = None;
        self.sound_tick = None;
        self.hover = None;
        self.status = None;
        self.config = crate::config::Config::load();
    }
    fn select(&mut self, page: Page) {
        if page == self.page {
            return;
        }
        self.history.truncate(self.history_index + 1);
        self.history.push(page);
        if self.history.len() > HISTORY_MAX {
            self.history.remove(0);
        }
        self.history_index = self.history.len() - 1;
        self.show_page(page);
    }
    fn travel(&mut self, forward: bool) {
        if forward && self.can_forward() {
            self.history_index += 1;
        } else if !forward && self.can_back() {
            self.history_index -= 1;
        } else {
            return;
        }
        let page = self.history[self.history_index];
        self.show_page(page);
    }
    pub fn history_navigation(&mut self, forward: bool, size: [u32; 2]) -> bool {
        // A modal crop or active drag must not be interrupted by side buttons.
        if self.wallpaper.editor.is_some()
            || self.crop_drag.is_some()
            || self.appearance_drag.is_some()
            || self.glass_drag.is_some()
            || self.sound_drag.is_some()
            || self.sidebar_drag.is_some()
        {
            return false;
        }
        if (forward && !self.can_forward()) || (!forward && !self.can_back()) {
            return false;
        }
        for motion in &mut self.scroll_motion {
            motion.cancel();
        }
        self.unfocus_search();
        self.travel(forward);
        self.reveal_selected(size);
        true
    }
    fn material_level(&self) -> u32 {
        self.glass_drag
            .map(|(v, _)| v)
            .unwrap_or_else(|| self.config.liquid_glass_level())
    }
    fn save_glass_level(&mut self, value: u32) {
        match crate::config::set_liquid_glass_level(value) {
            Ok(()) => {
                self.config = crate::config::Config::load();
                self.status = None;
            }
            Err(e) => self.status = Some(format!("Could not save Liquid Glass: {e}")),
        }
    }
    pub fn pointer(&mut self, size: [u32; 2], p: Option<[f64; 2]>) -> bool {
        if let Some((old, last)) = self.glass_drag {
            if let (Some(p), Some(l)) = (p, layout(size)) {
                let value = glass_density_at(l.content, design_point(p));
                let now = std::time::Instant::now();
                let mut written = last;
                if self.config.glass.liquid_glass_level != Some(value)
                    && now.duration_since(last) >= std::time::Duration::from_millis(40)
                {
                    self.save_glass_level(value);
                    written = now;
                }
                self.glass_drag = Some((value, written));
                return old != value;
            } else {
                return self.release();
            }
        }
        if let Some(grab) = self.sidebar_drag {
            if let (Some(p), Some(l)) = (p, layout(size)) {
                if let Some(bar) = sidebar_scrollbar(l.sidebar, self.sidebar_scroll, &self.query) {
                    let y = design_point(p)[1] as f32;
                    let old = self.sidebar_scroll;
                    self.sidebar_scroll = bar.scroll_at(y, grab);
                    self.hover = Some(Hit::SidebarScrollbar);
                    return old != self.sidebar_scroll;
                }
            }
            self.sidebar_drag = None;
            self.hover = None;
            return true;
        }
        if let Some(old) = self.appearance_drag {
            if let (Some(p), Some(l)) = (p, layout(size)) {
                let v = appearance_opacity_at(
                    launcher_scrolled(l.content, self.launcher_scroll),
                    design_point(p),
                );
                self.appearance_drag = Some(v);
                return v != old;
            } else {
                return self.release();
            }
        }
        if let Some((hit, old)) = self.crop_drag {
            if let (Some(p), Some(e)) = (p, self.wallpaper.editor.as_mut()) {
                let p = design_point(p);
                if hit == Hit::CropPan {
                    let r = crop_image_rect(size, e);
                    e.move_by(
                        ((p[0] - old[0]) / r.0[2] as f64) as f32,
                        ((p[1] - old[1]) / r.0[3] as f64) as f32,
                    );
                } else if hit == Hit::CropZoom {
                    let r = crop_controls(size)[0].1;
                    e.set_zoom(1.0 + 3.0 * ((p[0] as f32 - r.0[0]) / r.0[2]).clamp(0.0, 1.0));
                }
                self.crop_drag = Some((hit, p));
                return true;
            }
            self.crop_drag = None;
            return true;
        }
        if let Some((h, old)) = self.sound_drag {
            if let (Some(pos), Some(l)) = (p, layout(size)) {
                let v = self.sound_fraction(sound_content(l.content), h, sound_point(pos));
                self.sound_drag = Some((h, v));
                self.send_live_slider(h, v, false);
                return (old - v).abs() > 0.0001;
            } else {
                return self.release();
            }
        }
        let previous = self.sidebar_scroll;
        if let Some(l) = layout(size) {
            self.sidebar_scroll = self
                .sidebar_scroll
                .clamp(0.0, scroll_limit(l.sidebar, &self.query));
        }
        let next = p.and_then(|p| self.active_hit(size, p));
        let changed = next != self.hover || previous != self.sidebar_scroll;
        self.hover = next;
        changed
    }
    pub fn clickable(&self) -> bool {
        self.hover.is_some()
            && !matches!(
                self.hover,
                Some(
                    Hit::Search
                        | Hit::NotificationSearch
                        | Hit::DisplayCustomInput
                        | Hit::NotificationMenuDismiss
                        | Hit::Audio(SoundHit::DismissMenu)
                )
            )
    }
    fn set_alert_open(&mut self, open: bool) {
        if self.alert_animation.open == open {
            return;
        }
        self.alert_animation
            .set_open(open, ALERT_HEIGHT, std::time::Instant::now());
        self.hover = None;
    }
    pub fn close_sound_menu(&mut self) -> bool {
        let display = self.display_motion.open;
        if display {
            self.close_display_menu();
        }
        let was = self.alert_animation.open;
        if was {
            self.set_alert_open(false);
        }
        let notification = self.notification_menu.animation.open;
        if notification {
            self.notification_menu.set_open(false);
            self.hover = None;
        }
        was || notification || display
    }
    pub fn sound_menu_key(&mut self, size: [u32; 2], key: u32) -> bool {
        if self.display_custom.is_some() && matches!(key, 1 | 103 | 108) {
            if key == 1 {
                self.display_custom = None;
            }
            return true;
        }
        if self.display_motion.open && key == 1 {
            self.close_display_menu();
            return true;
        }
        if self.notification_menu.animation.open {
            return self.notification_menu_key(key);
        }
        if !self.alert_animation.open {
            return false;
        }
        if key == 1 {
            self.close_sound_menu();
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
                    let row = alert_item(alert_rect(c, scroll), next);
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
    pub fn sound_pending(&self) -> bool {
        self.page == Page::Sound
            && (self
                .audio
                .as_ref()
                .is_some_and(|a| !a.ready || a.pending() || a.measuring)
                || self.sound_drag.is_some())
    }
    pub fn text_cursor(&self) -> bool {
        matches!(
            self.hover,
            Some(Hit::Search | Hit::NotificationSearch | Hit::DisplayCustomInput)
        )
    }
    pub fn search_focused(&self) -> bool {
        self.search_focused || self.notification_search_focused || self.display_custom.is_some()
    }
    pub fn unfocus_search(&mut self) -> bool {
        let was = self.search_focused();
        self.search_focused = false;
        self.notification_search_focused = false;
        self.display_custom = None;
        was
    }
    pub fn edit_search(&mut self, text: &str, backspace: bool, clear: bool) {
        if let Some((_, input)) = self.display_custom.as_mut() {
            if clear {
                input.clear();
            } else if backspace {
                input.pop();
            } else {
                let remain = 12usize.saturating_sub(input.chars().count());
                input.extend(
                    text.chars()
                        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '%'))
                        .take(remain),
                );
            }
            return;
        }
        if self.notification_search_focused {
            if clear {
                self.notification_query.clear();
            } else if backspace {
                self.notification_query.pop();
            } else {
                let remain = 64usize.saturating_sub(self.notification_query.chars().count());
                self.notification_query
                    .extend(text.chars().filter(|c| !c.is_control()).take(remain));
            }
            self.scroll_motion[3].cancel();
            self.notification_scroll = 0.0;
            self.hover = None;
            self.notification_app = None;
            self.notification_app_motion.clear();
            return;
        }
        if clear {
            self.query.clear();
        } else if backspace {
            self.query.pop();
        } else {
            let remain = 64usize.saturating_sub(self.query.chars().count());
            self.query
                .extend(text.chars().filter(|c| !c.is_control()).take(remain));
        }
        self.scroll_motion[0].cancel();
        self.sidebar_scroll = 0.0;
        self.sidebar_drag = None;
        self.hover = None;
    }
    pub fn submit_search(&mut self, size: [u32; 2]) {
        if self.display_custom.is_some() {
            self.apply_custom_scale();
            return;
        }
        if self.notification_search_focused {
            self.notification_search_focused = false;
            return;
        }
        if let Some(page) = filtered_pages(&self.query).first().copied() {
            self.select(page);
            self.search_focused = false;
            self.reveal_selected(size);
        }
    }
    fn reveal_selected(&mut self, size: [u32; 2]) {
        self.scroll_motion[0].cancel();
        let Some(l) = layout(size) else {
            return;
        };
        let pages = filtered_pages(&self.query);
        let Some(i) = pages.iter().position(|p| *p == self.page) else {
            return;
        };
        let y = filtered_top(i, &self.query);
        let h = sidebar_view(l.sidebar).0[3];
        if y < self.sidebar_scroll {
            self.sidebar_scroll = y;
        } else if y + CATEGORY_H > self.sidebar_scroll + h {
            self.sidebar_scroll = y + CATEGORY_H - h;
        }
        self.sidebar_scroll = self
            .sidebar_scroll
            .clamp(0.0, scroll_limit(l.sidebar, &self.query));
    }
    pub fn navigate(&mut self, back: bool, size: [u32; 2]) {
        let pages = filtered_pages(&self.query);
        if let Some(i) = pages.iter().position(|p| *p == self.page) {
            let next = if back {
                (i + pages.len() - 1) % pages.len()
            } else {
                (i + 1) % pages.len()
            };
            self.select(pages[next]);
        } else if let Some(page) = pages.first() {
            self.select(*page);
        }
        self.reveal_selected(size);
    }
    pub fn scroll_sidebar(&mut self, size: [u32; 2], p: [f64; 2], delta: f32) -> bool {
        let Some(l) = layout(size) else {
            return false;
        };
        if !delta.is_finite() {
            return false;
        }
        if let Some(e) = self.wallpaper.editor.as_mut() {
            if contains(crop_image_rect(size, e), design_point(p)) {
                e.set_zoom(e.zoom * (1.0 - delta * 0.002).clamp(0.8, 1.2));
                return true;
            }
            return false;
        }
        if self.sound_drag.is_some()
            || self.crop_drag.is_some()
            || self.appearance_drag.is_some()
            || self.glass_drag.is_some()
            || self.sidebar_drag.is_some()
        {
            return false;
        }
        let c = sound_content(l.content);
        let now = std::time::Instant::now();
        if self.page == Page::Launcher && contains(launcher_view(l.content), design_point(p)) {
            return self.scroll_motion[5].wheel(
                self.launcher_scroll,
                delta / UI_SCALE,
                launcher_limit(l.content),
                now,
            );
        }
        if self.page == Page::Displays && contains(notification_view(l.content), design_point(p)) {
            let limit = self.display_limit(l.content);
            return self.scroll_motion[4].wheel(self.display_scroll, delta / UI_SCALE, limit, now);
        }
        if self.page == Page::Notifications
            && contains(self.notification_scroll_view(l.content), design_point(p))
        {
            let limit = self.notification_limit(l.content);
            return self.scroll_motion[3].wheel(
                self.notification_scroll,
                delta / UI_SCALE,
                limit,
                now,
            );
        }
        if self.page == Page::Wallpaper && contains(wallpaper_view(l.content), design_point(p)) {
            let limit = wallpaper_limit(
                l.content,
                self.wallpaper.files.len(),
                wallpaper_aspect(self.wallpaper_output),
            );
            return self.scroll_motion[1].wheel(
                self.wallpaper_scroll,
                delta / UI_SCALE,
                limit,
                now,
            );
        }
        if self.page == Page::Sound && contains(sound_view(c), sound_point(p)) {
            let limit = self.sound_max_scroll(c);
            return self.scroll_motion[2].wheel(
                self.sound_scroll,
                delta / (UI_SCALE * SOUND_SCALE),
                limit,
                now,
            );
        }
        let point = design_point(p);
        if !contains(sidebar_scroll_clip(l.sidebar), point)
            && !sidebar_scrollbar(l.sidebar, self.sidebar_scroll, &self.query)
                .is_some_and(|bar| contains(bar.track, point))
        {
            return false;
        }
        self.scroll_motion[0].wheel(
            self.sidebar_scroll,
            delta / UI_SCALE,
            scroll_limit(l.sidebar, &self.query),
            now,
        )
    }
    pub fn scroll_animating(&self) -> bool {
        self.scroll_motion.iter().any(|m| m.active())
    }
    pub fn poll_scroll(&mut self, size: [u32; 2]) -> bool {
        let Some(l) = layout(size) else {
            return false;
        };
        let now = std::time::Instant::now();
        let limit = scroll_limit(l.sidebar, &self.query);
        let mut changed = self.scroll_motion[0].tick(&mut self.sidebar_scroll, limit, now);
        if self.page == Page::Launcher {
            changed |= self.scroll_motion[5].tick(
                &mut self.launcher_scroll,
                launcher_limit(l.content),
                now,
            );
        }
        if self.page == Page::Displays {
            let limit = self.display_limit(l.content);
            changed |= self.scroll_motion[4].tick(&mut self.display_scroll, limit, now);
        }
        if self.page == Page::Notifications {
            let limit = self.notification_limit(l.content);
            changed |= self.scroll_motion[3].tick(&mut self.notification_scroll, limit, now);
        }
        if self.page == Page::Wallpaper {
            let limit = wallpaper_limit(
                l.content,
                self.wallpaper.files.len(),
                wallpaper_aspect(self.wallpaper_output),
            );
            changed |= self.scroll_motion[1].tick(&mut self.wallpaper_scroll, limit, now);
        }
        if self.page == Page::Sound {
            let limit = self.sound_max_scroll(sound_content(l.content));
            changed |= self.scroll_motion[2].tick(&mut self.sound_scroll, limit, now);
        }
        changed
    }
    pub fn activate(&mut self, size: [u32; 2], p: [f64; 2]) {
        let target = self.active_hit(size, p);
        // Freeze the visible position during a click/slider drag.
        for motion in &mut self.scroll_motion {
            motion.cancel();
        }
        self.search_focused = matches!(target, Some(Hit::Search | Hit::ClearSearch));
        self.notification_search_focused = matches!(
            target,
            Some(Hit::NotificationSearch | Hit::NotificationSearchClear)
        );
        if self.display_custom.is_some() && matches!(target, Some(Hit::Search | Hit::ClearSearch)) {
            self.display_custom = None;
        }
        match target {
            Some(Hit::Search) => {}
            Some(Hit::SidebarScrollbar) => {
                if let Some(l) = layout(size) {
                    if let Some(bar) =
                        sidebar_scrollbar(l.sidebar, self.sidebar_scroll, &self.query)
                    {
                        let y = design_point(p)[1] as f32;
                        let grab = bar.grab_offset(y);
                        self.sidebar_scroll = bar.scroll_at(y, grab);
                        self.sidebar_drag = Some(grab);
                        self.hover = Some(Hit::SidebarScrollbar);
                    }
                }
            }
            Some(Hit::ClearSearch) => self.edit_search("", false, true),
            Some(Hit::Category(page)) => self.select(page),
            Some(Hit::Back) => {
                self.history_navigation(false, size);
            }
            Some(Hit::Forward) => {
                self.history_navigation(true, size);
            }
            Some(Hit::OpenConfig) => self.open_config(),
            Some(Hit::PositionDown) => self.change_position(false),
            Some(Hit::PositionUp) => self.change_position(true),
            Some(Hit::ReduceTransparency) => self.toggle_transparency(),
            Some(Hit::ThemeChoice(dark)) => self.set_system_theme(dark),
            Some(Hit::GlassMaterial(liquid)) => match crate::config::set_glass_material(liquid) {
                Ok(()) => {
                    self.config = crate::config::Config::load();
                    self.status = Some(match crate::system_glass::apply(liquid) {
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
                    });
                }
                Err(e) => self.status = Some(format!("Could not save Glass material: {e}")),
            },
            Some(Hit::GlassDensity) => {
                if let Some(l) = layout(size) {
                    let value = glass_density_at(l.content, design_point(p));
                    self.save_glass_level(value);
                    self.glass_drag = Some((value, std::time::Instant::now()));
                }
            }
            Some(Hit::LauncherOpacity) => {
                if let Some(l) = layout(size) {
                    self.appearance_drag = Some(appearance_opacity_at(
                        launcher_scrolled(l.content, self.launcher_scroll),
                        design_point(p),
                    ));
                }
            }
            Some(Hit::DisplaySelect(i)) => {
                self.displays.select(i);
                self.display_menu = None;
                self.display_motion = Default::default();
            }
            Some(Hit::DisplayPicker(i)) => self.open_display_menu(size, i),
            Some(Hit::DisplayItem(i)) => self.choose_display(i),
            Some(Hit::DisplayDismiss) => self.close_display_menu(),
            Some(Hit::DisplayRefresh) => self.displays.refresh(),
            Some(Hit::DisplayKeep) => self.displays.decide(true),
            Some(Hit::DisplayRevert) => self.displays.decide(false),
            Some(Hit::DisplayCustomInput) => {}
            Some(Hit::DisplayCustomApply) => self.apply_custom_scale(),
            Some(Hit::DisplayCustomCancel) => {
                self.display_custom = None;
            }
            Some(Hit::NotificationEnabled) => self.notification_save(
                "enabled",
                toml_edit::value(!self.config.notifications.enabled),
            ),
            Some(Hit::NotificationSounds) => self.notification_save(
                "sounds",
                toml_edit::value(!self.config.notifications.sounds),
            ),
            Some(Hit::NotificationFlag(i)) => {
                let n = &self.config.notifications;
                let (key, on) = match i {
                    0 => ("dnd", n.dnd),
                    1 => ("history", n.history),
                    2 => ("previews", n.previews),
                    _ => ("reduce_motion", n.reduce_motion),
                };
                self.notification_save(key, toml_edit::value(!on));
            }
            Some(
                Hit::NotificationPosition | Hit::NotificationDuration | Hit::NotificationCount,
            ) => {
                let kind = match target {
                    Some(Hit::NotificationPosition) => 0,
                    Some(Hit::NotificationDuration) => 1,
                    _ => 2,
                };
                self.toggle_notification_menu(size, kind);
            }
            Some(Hit::NotificationMenuItem(i)) => self.select_notification_item(i),
            Some(Hit::NotificationMenuDismiss) => {
                self.notification_menu.set_open(false);
                self.hover = None;
            }
            Some(Hit::NotificationTab(tab)) => {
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
            Some(Hit::NotificationSearch) => {}
            Some(Hit::NotificationSearchClear) => self.edit_search("", false, true),
            Some(Hit::NotificationApp(i)) => self.toggle_notification_app(i),
            Some(Hit::NotificationAppFlag(index, i)) => {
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
            Some(Hit::NotificationClear) => {
                self.status = Some(match self.notification_index.clear() {
                    Ok(()) => "Clear requested. The notification daemon must be running.".into(),
                    Err(e) => e,
                });
            }
            Some(Hit::NotificationTest) => {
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
                            "Test sent. Check your notification policies if no banner appears."
                                .into(),
                        );
                    }
                    Err(e) => self.status = Some(e.to_string()),
                }
            }
            Some(Hit::Audio(h)) => self.sound_activate(size, p, h),
            Some(Hit::WallpaperFile(i)) => self.wallpaper.select(i),
            Some(Hit::WallpaperAdd) => self
                .wallpaper
                .add_photo(wallpaper_aspect(self.wallpaper_output)),
            Some(Hit::CropPan | Hit::CropZoom) => {
                let hit = target.unwrap();
                let p = design_point(p);
                if let Some(e) = self.wallpaper.editor.as_mut() {
                    if hit == Hit::CropZoom {
                        let r = crop_controls(size)[0].1;
                        e.set_zoom(1.0 + 3.0 * ((p[0] as f32 - r.0[0]) / r.0[2]).clamp(0.0, 1.0));
                    }
                    self.crop_drag = Some((hit, p));
                }
            }
            Some(Hit::CropReset) => {
                if let Some(e) = self.wallpaper.editor.as_mut() {
                    e.reset();
                }
            }
            Some(Hit::CropCancel) => {
                self.wallpaper.cancel_editor();
                self.crop_drag = None;
            }
            Some(Hit::CropApply) => {
                self.wallpaper.confirm_editor();
                self.crop_drag = None;
            }
            None => {}
        }
        self.pointer(size, Some(p));
    }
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
    fn notification_save(&mut self, key: &str, value: toml_edit::Item) {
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
    fn toggle_notification_menu(&mut self, size: [u32; 2], kind: usize) {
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
            let view = notification_view(l.content);
            let scroll = self
                .notification_scroll
                .min(self.notification_limit(l.content));
            let header = notification_picker_rect(notification_row(l.content, 372.0, kind, scroll));
            let bottom = header.0[1] + header.0[3] + notification_menu_height(kind) + 8.0;
            let excess = (bottom - view.0[1] - view.0[3]).max(0.0);
            let limit = self.notification_limit(l.content);
            if excess > 0.0 {
                self.scroll_motion[3].wheel(scroll, excess / 3.0, limit, std::time::Instant::now());
            }
        }
    }
    fn select_notification_item(&mut self, i: usize) {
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
            Some(2) => {
                if i < NOTIFICATION_COUNTS.len() {
                    self.notification_save("max_visible", toml_edit::value((i + 1) as i64));
                }
            }
            _ => {}
        }
        self.notification_menu.set_open(false);
        self.hover = None;
    }
    fn notification_menu_key(&mut self, key: u32) -> bool {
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
    fn toggle_notification_app(&mut self, index: usize) {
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
        if let Some(old) = old.as_ref() {
            if let Some(m) = self.notification_app_motion.get_mut(old) {
                m.retarget(false, now);
            }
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
        let base = notification_row(c, 150.0, 0, scroll);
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
    fn notification_scroll_view(&self, c: Rect) -> Rect {
        let mut r = notification_view(c);
        if self.notification_tab == 1 {
            r.0[1] += 40.0;
            r.0[3] = (r.0[3] - 40.0).max(0.0);
        }
        r
    }
    fn notification_limit(&self, c: Rect) -> f32 {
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
    fn notification_hit(&self, c: Rect, p: [f64; 2]) -> Option<Hit> {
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
        let row = |top, i| notification_row(c, top, i, scroll);
        if self.notification_tab == 0 {
            if let Some(kind) = self.notification_menu.kind {
                if contains(view, p) {
                    let header = notification_picker_rect(row(372.0, kind));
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
                    let rect = if i < 3 {
                        notification_picker_rect(row(372.0, i))
                    } else {
                        notification_action(row(372.0, i))
                    };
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
                    && contains(notification_action(row(110.0, 0)), p)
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
            &self.notification_value(kind),
            &items,
            self.notification_selected(kind),
            self.hover == Some(notification_picker_hit(kind)),
            hovered,
            gap,
            opacity,
        );
    }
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
        let [x, y, w, h] = notification_row(c, self.display_top(), kind, scroll).0;
        let width = (w * 0.46).min(180.0).max(100.0);
        Rect([x + w - 12.0 - width, y + 4.0, width, h - 8.0])
    }
    fn display_choices(&self, kind: usize) -> Vec<crate::displays::Choice> {
        self.displays
            .output()
            .map_or_else(Vec::new, |o| crate::displays::choices(o, kind))
    }
    fn display_limit(&self, c: Rect) -> f32 {
        let top = self.display_top();
        let mut end = top + 23.0 + ROW_H * 7.0 + 45.0;
        if let Some(kind) = self.display_menu {
            end = end.max(
                top + 23.0
                    + ROW_H * (kind + 1) as f32
                    + ALERT_ROW * self.display_choices(kind).len() as f32
                    + 20.0,
            );
        }
        padded_scroll_limit(end - 100.0, notification_view(c).0[3])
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
    fn open_display_menu(&mut self, size: [u32; 2], kind: usize) {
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
        let height = ALERT_ROW * choices.len() as f32 + 10.0;
        self.display_motion
            .set_open(true, height, std::time::Instant::now());
        self.hover = None;
        if let Some(l) = layout(size) {
            let view = notification_view(l.content);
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
    fn close_display_menu(&mut self) {
        if let Some(kind) = self.display_menu {
            let h = ALERT_ROW * self.display_choices(kind).len() as f32 + 10.0;
            self.display_motion
                .set_open(false, h, std::time::Instant::now());
        }
        self.hover = None;
    }
    fn choose_display(&mut self, i: usize) {
        if !self.display_motion.open {
            return;
        }
        if let Some(kind) = self.display_menu {
            if let Some(choice) = self.display_choices(kind).get(i) {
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
        }
        self.display_menu = None;
        self.display_motion = Default::default();
        self.hover = None;
    }
    fn custom_scale_rect(c: Rect) -> Rect {
        let [x, y, w, h] = Self::display_confirm(c, false).0;
        Rect([x - 104.0, y, 96.0, h])
    }
    fn apply_custom_scale(&mut self) {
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
    fn display_hit(&self, c: Rect, p: [f64; 2]) -> Option<Hit> {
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
        let view = notification_view(c);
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
            let height = ALERT_ROW * self.display_choices(kind).len() as f32 + 10.0;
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
                    if contains(alert_item(rect, i), p) {
                        return Some(Hit::DisplayItem(i));
                    }
                }
            }
            if self.display_motion.open
                || contains(alert_surface(header, self.display_motion.gap), p)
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
            if contains(notification_row(c, self.display_list_top(), i, scroll), p) {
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
            notification_action(notification_row(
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
            current,
            &items,
            selected,
            self.hover == Some(Hit::DisplayPicker(kind)),
            hover,
            gap,
            opacity,
        );
    }
    fn display_scene(&self, root: &mut LayerNode, c: Rect) {
        let view = notification_view(c);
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
                let r = notification_row(c, self.display_list_top(), i, scroll);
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
        add_sound_button(
            &mut body,
            notification_action(notification_row(c, top + ROW_H * 4.0 + 36.0, 2, scroll)),
            "Refresh",
            !self.displays.busy(),
            self.hover == Some(Hit::DisplayRefresh),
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
            add_sound_button(
                root,
                Self::display_confirm(c, false),
                "Cancel",
                true,
                self.hover == Some(Hit::DisplayCustomCancel),
            );
            add_sound_button(
                root,
                Self::display_confirm(c, true),
                "Apply",
                valid,
                self.hover == Some(Hit::DisplayCustomApply),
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
                add_sound_button(
                    root,
                    Self::display_confirm(c, false),
                    "Revert",
                    true,
                    self.hover == Some(Hit::DisplayRevert),
                );
                add_sound_button(
                    root,
                    Self::display_confirm(c, true),
                    "Keep",
                    true,
                    self.hover == Some(Hit::DisplayKeep),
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
    fn notification_scene(&self, root: &mut LayerNode, c: Rect) {
        let tabs = notification_tabs(c);
        let mut track = plate(tabs, 7.0, [0.90, 0.90, 0.91, 1.0]);
        track.transition = 0.0;
        root.children.push(LayerNode {
            panel: Some(track),
            ..Default::default()
        });
        let [x, y, w, h] = notification_tab_rect(c, 0).0;
        let mut p = plate(
            Rect([
                x + 2.0 + w * self.notification_tab_visual,
                y + 2.0,
                w - 4.0,
                h - 4.0,
            ]),
            5.0,
            [1.0; 4],
        );
        p.transition = 0.0;
        p.outline = [0.0, 0.0, 0.0, 0.07];
        p.outline_width = 0.6;
        root.children.push(LayerNode {
            panel: Some(p),
            ..Default::default()
        });
        for (i, title) in [(0, "Settings"), (1, "Applications"), (2, "History")] {
            root.children
                .push(row_label(notification_tab_rect(c, i).0, title, 13.0, FG, 2));
        }
        if self.notification_tab == 1 {
            let search = notification_search_rect(c);
            let [x, y, _, h] = search.0;
            let mut field = plate(search, h * 0.5, [1.0; 4]);
            field.transition = 0.0;
            field.outline = if self.notification_search_focused {
                ACCENT
            } else {
                [0.0, 0.0, 0.0, 0.035]
            };
            field.outline_width = if self.notification_search_focused {
                1.0
            } else {
                0.6
            };
            root.children.push(LayerNode {
                panel: Some(field),
                ..Default::default()
            });
            root.children.push(LayerNode {
                icon: Some(SceneIcon {
                    name: "filetype:settings-search".into(),
                    rect: Rect([x + 9.0, y + 7.0, 16.0, 16.0]),
                    opacity: 1.0,
                }),
                ..Default::default()
            });
            let mut text = search_label(
                search,
                &self.notification_query,
                self.notification_search_focused,
            );
            if self.notification_query.is_empty() && !self.notification_search_focused {
                if let Some(label) = text.label.as_mut() {
                    label.text = "Search applications".into();
                }
            }
            root.children.push(text);
            if !self.notification_query.is_empty() {
                let [x, y, _, _] = notification_search_clear(c).0;
                root.children.push(LayerNode {
                    icon: Some(SceneIcon {
                        name: "filetype:settings-clear".into(),
                        rect: Rect([x + 3.0, y + 4.0, 16.0, 16.0]),
                        opacity: if self.hover == Some(Hit::NotificationSearchClear) {
                            1.0
                        } else {
                            0.65
                        },
                    }),
                    ..Default::default()
                });
            }
        }
        let view = self.notification_scroll_view(c);
        let scroll = self.notification_scroll.min(self.notification_limit(c));
        let mut body = LayerNode {
            clip: Some(view),
            ..Default::default()
        };
        let row = |top, i| notification_row(c, top, i, scroll);
        let prefs = &self.config.notifications;
        match self.notification_tab {
            0 => {
                add_group(
                    &mut body,
                    c,
                    110.0 - scroll,
                    "Notifications",
                    &[
                        ("Allow notifications", ""),
                        ("Play notification sounds", ""),
                        ("Do Not Disturb", ""),
                        ("Keep history", ""),
                        ("Show message previews", ""),
                        ("Reduce motion", ""),
                    ],
                    false,
                    false,
                );
                for (i, idx, on, hit) in [
                    (0, 4, prefs.enabled, Hit::NotificationEnabled),
                    (1, 5, prefs.sounds, Hit::NotificationSounds),
                    (2, 6, prefs.dnd, Hit::NotificationFlag(0)),
                    (3, 7, prefs.history, Hit::NotificationFlag(1)),
                    (4, 8, prefs.previews, Hit::NotificationFlag(2)),
                    (5, 9, prefs.reduce_motion, Hit::NotificationFlag(3)),
                ] {
                    add_toggle_progress(
                        &mut body,
                        toggle_rect(row(110.0, i)),
                        self.toggle_progress(idx, on),
                        self.hover == Some(hit),
                    );
                }
                add_group(
                    &mut body,
                    c,
                    372.0 - scroll,
                    "Banners",
                    &[
                        ("Position", ""),
                        ("Default duration", ""),
                        ("Visible banners", ""),
                        ("Test notification", ""),
                    ],
                    false,
                    false,
                );
                wallpaper_button(
                    &mut body,
                    notification_action(row(372.0, 3)),
                    "Send",
                    true,
                    self.hover == Some(Hit::NotificationTest),
                );
                for kind in 0..3 {
                    if self.notification_menu.kind == Some(kind) {
                        continue;
                    }
                    self.notification_picker(
                        &mut body,
                        notification_picker_rect(row(372.0, kind)),
                        kind,
                        0.0,
                        0.0,
                    );
                }
            }
            1 => {
                if self.filtered_notification_apps().next().is_none() {
                    let message = if self.notification_query.trim().is_empty() {
                        "No applications discovered yet"
                    } else {
                        "No matching applications"
                    };
                    add_group(
                        &mut body,
                        c,
                        150.0 - scroll,
                        "Applications",
                        &[(message, "")],
                        false,
                        false,
                    );
                } else {
                    let [x, y, w, _] = group_rect(c, 150.0 - scroll, 1).0;
                    body.children.push(label(
                        [x + 4.0, y - 23.0, w - 8.0, 22.0],
                        "Application Notifications",
                        13.0,
                        FG,
                    ));
                    let rows = self.notification_app_layout(c, scroll);
                    // One continuous backing spans the list, including every
                    // animated permission panel. Rows below move with its height.
                    let (_, last) = rows.last().unwrap();
                    let height = last.header.0[1] + ROW_H + last.reveal - y;
                    let mut surface = plate(Rect([x, y, w, height]), 9.0, GROUP_FILL);
                    surface.transition = 0.0;
                    let mut group = LayerNode {
                        panel: Some(surface),
                        mask_to_panel: true,
                        ..Default::default()
                    };
                    for (visible_i, (i, layout)) in rows.into_iter().enumerate() {
                        let app = &self.notification_index.apps[i];
                        let r = layout.header;
                        let [x, y, w, h] = r.0;
                        if Rect([x, y, w, h + layout.reveal]).intersect(view).is_none() {
                            continue;
                        }
                        let hover = self.hover == Some(Hit::NotificationApp(i));
                        let open = self.notification_app.as_ref() == Some(&app.key);
                        if visible_i > 0 {
                            group.children.push(app_permission_divider(x, y, w));
                        }
                        if hover {
                            let mut p = plate(r, 5.0, [0.92, 0.92, 0.93, 1.0]);
                            p.transition = 0.0;
                            group.children.push(LayerNode {
                                panel: Some(p),
                                ..Default::default()
                            });
                        }
                        let icon = if app.icon.starts_with('/') {
                            app.icon.clone()
                        } else {
                            format!("mixer-app:{}\n{}", app.icon, app.name)
                        };
                        group.children.push(LayerNode {
                            icon: Some(SceneIcon {
                                name: icon,
                                rect: Rect([x + 10.0, y + (h - 24.0) * 0.5, 24.0, 24.0]),
                                opacity: 1.0,
                            }),
                            ..Default::default()
                        });
                        group.children.push(row_label(
                            [x + 44.0, y, w - 146.0, h],
                            &app.name,
                            13.0,
                            FG,
                            1,
                        ));
                        let config = prefs.apps.get(&app.key).cloned().unwrap_or_default();
                        group.children.push(row_label(
                            [x + w - 100.0, y, 64.0, h],
                            if config.enabled { "On" } else { "Off" },
                            12.0,
                            SECONDARY,
                            3,
                        ));
                        group.children.push(LayerNode {
                            icon: Some(SceneIcon {
                                name: if open {
                                    "filetype:settings-dropdown".into()
                                } else {
                                    "filetype:settings-nav-forward".into()
                                },
                                rect: Rect([x + w - 28.0, y + (h - 13.0) * 0.5, 13.0, 13.0]),
                                opacity: 1.0,
                            }),
                            ..Default::default()
                        });
                        if layout.reveal <= 0.01 {
                            continue;
                        }
                        let mut details = LayerNode {
                            clip: Some(Rect([x, y + h, w, layout.reveal])),
                            ..Default::default()
                        };
                        let flags = app_flags(&config);
                        let motion = self.notification_app_motion.get(&app.key);
                        for (j, name) in APP_PERMISSION_LABELS.iter().enumerate() {
                            let row = layout.permission(j);
                            let [px, py, pw, ph] = row.0;
                            if py >= y + h + layout.reveal {
                                break;
                            }
                            details.children.push(app_permission_divider(px, py, pw));
                            details.children.push(row_label(
                                [px + 44.0, py, pw - 108.0, ph],
                                name,
                                13.0,
                                FG,
                                1,
                            ));
                            let progress = motion
                                .map_or(if flags[j] { 1.0 } else { 0.0 }, |m| m.toggles[j].value);
                            add_toggle_progress(
                                &mut details,
                                toggle_rect(row),
                                progress,
                                self.hover == Some(Hit::NotificationAppFlag(i, j)),
                            );
                        }
                        group.children.push(details);
                    }
                    body.children.push(group);
                }
            }
            _ => {
                let count = format!("{} notifications", self.notification_index.history.len());
                add_group(
                    &mut body,
                    c,
                    110.0 - scroll,
                    "Recent notifications",
                    &[(&count, "")],
                    false,
                    false,
                );
                wallpaper_button(
                    &mut body,
                    notification_action(row(110.0, 0)),
                    "Clear all",
                    !self.notification_index.history.is_empty(),
                    self.hover == Some(Hit::NotificationClear),
                );
                let [x, y, w, _] = group_rect(c, 190.0 - scroll, 1).0;
                for (i, item) in self.notification_index.history.iter().enumerate() {
                    let y = y + i as f32 * 82.0;
                    let r = Rect([x, y, w, 74.0]);
                    if r.intersect(view).is_none() {
                        continue;
                    }
                    body.children.push(LayerNode {
                        panel: Some(plate(r, 8.0, GROUP_FILL)),
                        ..Default::default()
                    });
                    body.children.push(row_label(
                        [x + 12.0, y + 4.0, w - 156.0, 19.0],
                        &item.app,
                        12.0,
                        FG,
                        crate::renderer::hierarchy::BOLD_LEFT,
                    ));
                    body.children.push(row_label(
                        [x + w - 140.0, y + 4.0, 128.0, 19.0],
                        &item.when,
                        10.0,
                        SECONDARY,
                        3,
                    ));
                    body.children.push(row_label(
                        [x + 12.0, y + 24.0, w - 24.0, 19.0],
                        &item.title,
                        13.0,
                        FG,
                        1,
                    ));
                    body.children.push(row_label(
                        [x + 12.0, y + 43.0, w - 24.0, 28.0],
                        &item.body,
                        12.0,
                        SECONDARY,
                        crate::renderer::hierarchy::COMPACT_WRAP,
                    ));
                }
            }
        }
        root.children.push(body);
        let limit = self.notification_limit(c);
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
        if let Some(status) = self.status.as_ref() {
            let [x, y, w, h] = view.0;
            let r = Rect([x + 12.0, y + h - 24.0, w - 24.0, 24.0]);
            root.children.push(LayerNode {
                panel: Some(plate(r, 5.0, WINDOW_FILL)),
                ..Default::default()
            });
            root.children.push(row_label(
                [x + 16.0, y + h - 22.0, w - 32.0, 20.0],
                status,
                11.0,
                SECONDARY,
                1,
            ));
        }
        // Paint the expanded picker last, above every row, without moving layout.
        if self.notification_tab == 0 {
            if let Some(kind) = self.notification_menu.kind {
                let mut overlay = LayerNode {
                    clip: Some(view),
                    ..Default::default()
                };
                self.notification_picker(
                    &mut overlay,
                    notification_picker_rect(row(372.0, kind)),
                    kind,
                    self.notification_menu.gap(),
                    self.notification_menu.animation.opacity(),
                );
                root.children.push(overlay);
            }
        }
    }
    fn change_position(&mut self, up: bool) {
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
    pub fn system_theme_pending(&self) -> bool {
        self.system_theme_job.is_some()
    }
    pub fn theme_animating(&self) -> bool {
        self.theme_motion.is_some()
    }
    fn theme_phase(&self, now: std::time::Instant) -> f32 {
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
    fn set_system_theme(&mut self, dark: bool) {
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
    fn toggle_transparency(&mut self) {
        match crate::config::toggle_reduce_transparency() {
            Ok(()) => {
                self.config = crate::config::Config::load();
                self.status = Some("Saved. Applies to the launcher.".into());
            }
            Err(err) => self.status = Some(format!("Could not save: {err}")),
        }
    }
    fn open_config(&mut self) {
        let Some(path) = crate::config::path() else {
            self.status = Some("Configuration path is unavailable.".into());
            return;
        };
        if !path.is_file() {
            self.status = Some("No configuration file yet; built-in defaults are active.".into());
            return;
        }
        match std::process::Command::new("xdg-open")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => {
                crate::reap::reap(child);
                self.status = Some("Opened the configuration file.".into());
            }
            Err(err) => self.status = Some(format!("Could not open configuration: {err}")),
        }
    }

    pub fn poll_wallpaper(&mut self) -> bool {
        let changed = self.wallpaper.poll();
        if changed && self.wallpaper.editor.is_some() {
            self.search_focused = false;
            self.hover = None;
        }
        changed
    }
    pub fn wallpaper_pending(&self) -> bool {
        self.wallpaper.busy()
    }
    pub fn wallpaper_editor_key(&mut self, key: u32) -> bool {
        if self.wallpaper.editor.is_none() {
            return false;
        }
        match key {
            1 => self.wallpaper.cancel_editor(),
            28 | 96 => self.wallpaper.confirm_editor(),
            _ => {}
        }
        self.crop_drag = None;
        true
    }
    pub fn set_wallpaper_output(&mut self, output: Option<[u32; 2]>) -> bool {
        if self.wallpaper_output == output {
            return false;
        }
        self.wallpaper_output = output;
        self.scroll_motion[1].cancel();
        self.wallpaper_scroll = 0.0;
        self.hover = None;
        true
    }
    fn wallpaper_scene(&self, root: &mut LayerNode, c: Rect) {
        let [x, y, w, _] = wallpaper_header(c).0;
        let current = self.wallpaper.current.as_ref();
        let name = current
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let aspect = wallpaper_aspect(self.wallpaper_output);
        let preview = wallpaper_preview(c, aspect);
        wallpaper_photo(
            root,
            preview,
            current.and_then(|p| self.wallpaper.preview(p)),
            false,
        );
        let tx = preview.0[0] + preview.0[2] + 16.0;
        let tw = (x + w - tx).max(1.0);
        root.children.push(row_label(
            [tx, y + 7.0, tw, 23.0],
            if name.is_empty() {
                "No wallpaper"
            } else {
                name.as_ref()
            },
            15.0,
            FG,
            1,
        ));
        let detail = self
            .wallpaper_output
            .map(|[w, h]| format!("Desktop wallpaper · {w} × {h}"))
            .unwrap_or_else(|| "Desktop wallpaper".into());
        root.children.push(row_label(
            [tx, y + 30.0, tw, 19.0],
            &detail,
            11.0,
            SECONDARY,
            1,
        ));
        let mode = match self.wallpaper.mode.as_str() {
            "fill" => "Fill",
            "fit" => "Fit",
            "stretch" => "Stretch",
            "center" => "Center",
            "tile" => "Tile",
            _ => "Unknown",
        };
        root.children.push(row_label(
            [tx, y + 50.0, tw, 22.0],
            mode,
            12.0,
            SECONDARY,
            1,
        ));
        wallpaper_button(
            root,
            wallpaper_add(c, aspect),
            "Add Photo…",
            !self.wallpaper.busy(),
            self.hover == Some(Hit::WallpaperAdd),
        );
        let spaces = wallpaper_spaces(c);
        let [sx, sy, sw, sh] = spaces.0;
        root.children.push(LayerNode {
            panel: Some(plate(spaces, 7.0, GROUP_FILL)),
            ..Default::default()
        });
        root.children.push(row_label(
            [sx + 10.0, sy + 1.0, sw - 66.0, 19.0],
            "Show on all Spaces",
            14.0,
            FG,
            1,
        ));
        root.children.push(row_label(
            [sx + 10.0, sy + 20.0, sw - 66.0, 14.0],
            "Required by the current Niri / swaybg backend",
            10.0,
            SECONDARY,
            1,
        ));
        // The global background is always enabled on this backend.
        let mut locked = LayerNode::default();
        locked.transform.opacity = 0.42;
        add_toggle(&mut locked, toggle_rect(spaces), true, false);
        root.children.push(locked);
        let bw1 = 116.0;
        let bw2 = 150.0;
        wallpaper_button(
            root,
            Rect([sx + sw - bw1 - bw2 - 8.0, sy + sh + 8.0, bw1, 27.0]),
            "Screen Saver…",
            false,
            false,
        );
        wallpaper_button(
            root,
            Rect([sx + sw - bw2, sy + sh + 8.0, bw2, 27.0]),
            "Clock Appearance…",
            false,
            false,
        );
        root.children.push(LayerNode {
            panel: Some(plate(
                Rect([sx, sy + sh + 44.0, sw, 1.0]),
                0.5,
                [0.28, 0.34, 0.39, 0.12],
            )),
            ..Default::default()
        });
        root.children.push(row_label(
            [sx + 2.0, sy + sh + 52.0, sw - 4.0, 20.0],
            "History",
            14.0,
            FG,
            1,
        ));
        let view = wallpaper_view(c);
        let mut list = LayerNode {
            clip: Some(view),
            ..Default::default()
        };
        if self.wallpaper.files.is_empty() && !self.wallpaper.busy() {
            list.children.push(row_label(
                [view.0[0], view.0[1], view.0[2], 30.0],
                "No recent wallpapers",
                13.0,
                SECONDARY,
                1,
            ));
        }
        for (i, r) in wallpaper_rows(c, self.wallpaper.files.len(), self.wallpaper_scroll, aspect) {
            let path = &self.wallpaper.files[i];
            let selected = current == Some(path);
            let [rx, ry, rw, rh] = r.0;
            let ph = rh - 25.0;
            let pw = ph * aspect;
            let photo = Rect([rx + (rw - pw) * 0.5, ry, pw, ph]);
            wallpaper_photo(&mut list, photo, self.wallpaper.preview(path), selected);
            let title = path.file_name().unwrap_or_default().to_string_lossy();
            list.children.push(row_label(
                [rx + 2.0, ry + rh - 23.0, rw - 4.0, 22.0],
                title.as_ref(),
                12.0,
                if selected { ACCENT_TEXT } else { FG },
                2,
            ));
        }
        root.children.push(list);
        let status = self
            .wallpaper
            .status
            .as_deref()
            .unwrap_or("All workspaces share one wallpaper in Niri.");
        root.children.push(row_label(
            [x + 4.0, view.0[1] + view.0[3] + 3.0, w - 8.0, 28.0],
            status,
            11.0,
            SECONDARY,
            1,
        ));
    }
    fn crop_scene(&self, size: [u32; 2], e: &crate::wallpaper::CropEditor) -> LayerNode {
        let [sw, sh] = size.map(|v| v as f32 / UI_SCALE);
        let mut dim = plate(Rect([0.0, 0.0, sw, sh]), 0.0, [0.0, 0.0, 0.0, 0.24]);
        dim.transition = 0.0;
        let mut root = LayerNode {
            panel: Some(dim),
            ..Default::default()
        };
        let dialog = crop_dialog(size);
        let [x, y, w, h] = dialog.0;
        let mut bg = plate(dialog, 13.0, [0.98, 0.98, 0.985, 1.0]);
        bg.transition = 0.0;
        let mut modal = LayerNode {
            panel: Some(bg),
            ..Default::default()
        };
        modal.children.push(row_label(
            [x + 18.0, y + 7.0, w - 36.0, 25.0],
            "Adjust Wallpaper",
            17.0,
            FG,
            2,
        ));
        modal.children.push(row_label(
            [x + 18.0, y + 31.0, w - 36.0, 16.0],
            "Drag the frame to reposition · Scroll or drag to zoom",
            11.0,
            SECONDARY,
            2,
        ));
        let image = crop_image_rect(size, e);
        let [ix, iy, iw, ih] = image.0;
        let mut image_bg = plate(image, 4.0, [0.12, 0.12, 0.13, 1.0]);
        image_bg.transition = 0.0;
        modal.children.push(LayerNode {
            panel: Some(image_bg),
            ..Default::default()
        });
        if let Some(path) = e.preview.to_str() {
            modal.children.push(LayerNode {
                icon: Some(SceneIcon {
                    name: format!("wallpaper-editor:{path}"),
                    rect: image,
                    opacity: 1.0,
                }),
                ..Default::default()
            });
        }
        let [cx, cy, cw, ch] = e.crop();
        let [fx, fy, fw, fh] = [ix + cx * iw, iy + cy * ih, cw * iw, ch * ih];
        for r in [
            [ix, iy, iw, fy - iy],
            [ix, fy + fh, iw, iy + ih - fy - fh],
            [ix, fy, fx - ix, fh],
            [fx + fw, fy, ix + iw - fx - fw, fh],
        ] {
            if r[2] > 0.1 && r[3] > 0.1 {
                let mut p = plate(Rect(r), 0.0, [0.0, 0.0, 0.0, 0.55]);
                p.transition = 0.0;
                modal.children.push(LayerNode {
                    panel: Some(p),
                    ..Default::default()
                });
            }
        }
        let mut border = plate(Rect([fx, fy, fw, fh]), 0.0, [0.0; 4]);
        border.transition = 0.0;
        border.outline = [1.0; 4];
        border.outline_width = 1.6;
        modal.children.push(LayerNode {
            panel: Some(border),
            ..Default::default()
        });
        for n in [1.0 / 3.0, 2.0 / 3.0] {
            for r in [[fx + fw * n, fy, 0.6, fh], [fx, fy + fh * n, fw, 0.6]] {
                modal.children.push(LayerNode {
                    panel: Some(plate(Rect(r), 0.0, [1.0, 1.0, 1.0, 0.35])),
                    ..Default::default()
                });
            }
        }
        let controls = crop_controls(size);
        modal.children.push(row_label(
            [x + 18.0, y + h - 77.0, 50.0, 24.0],
            "Zoom",
            12.0,
            FG,
            1,
        ));
        add_slider(&mut modal, controls[0].1, (e.zoom - 1.0) / 3.0, true);
        modal.children.push(row_label(
            [x + w - 68.0, y + h - 77.0, 50.0, 24.0],
            &format!("{:.0}%", e.zoom * 100.0),
            12.0,
            SECONDARY,
            3,
        ));
        wallpaper_button(
            &mut modal,
            controls[1].1,
            "Reset",
            true,
            self.hover == Some(Hit::CropReset),
        );
        wallpaper_button(
            &mut modal,
            controls[2].1,
            "Cancel",
            true,
            self.hover == Some(Hit::CropCancel),
        );
        let r = controls[3].1;
        let mut button = plate(r, 5.0, ACCENT);
        button.transition = 0.0;
        modal.children.push(LayerNode {
            panel: Some(button),
            ..Default::default()
        });
        modal
            .children
            .push(row_label(r.0, "Set Wallpaper", 11.0, [255; 4], 2));
        root.children.push(modal);
        root
    }
    pub fn scene(&self, size: [u32; 2]) -> LayerNode {
        let Some(l) = layout(size) else {
            return LayerNode::default();
        };
        let phase = self.theme_phase(std::time::Instant::now());
        let liquid = self.config.glass.liquid_glass_enabled;
        let mut sidebar = sidebar_surface(l.sidebar);
        let [sx, sy, sw, _] = l.sidebar.0;
        let view = sidebar_view(l.sidebar);
        let mut categories = LayerNode {
            clip: Some(sidebar_scroll_clip(l.sidebar)),
            ..Default::default()
        };
        let scroll = self
            .sidebar_scroll
            .clamp(0.0, scroll_limit(l.sidebar, &self.query));
        let avatar = Rect([sx + 12.0, sy + 54.0 - scroll, 38.0, 38.0]);
        categories.children.push(LayerNode {
            icon: Some(SceneIcon {
                name: "filetype:settings-account".into(),
                rect: avatar,
                opacity: 1.0,
            }),
            ..Default::default()
        });
        categories.children.push(label(
            [sx + 59.0, sy + 55.0 - scroll, sw - 70.0, 22.0],
            &self.account,
            15.0,
            FG,
        ));
        categories.children.push(label(
            [sx + 59.0, sy + 76.0 - scroll, sw - 70.0, 19.0],
            "Local account",
            12.0,
            SECONDARY,
        ));
        for (r, page) in category_rows(l.sidebar, self.sidebar_scroll, &self.query) {
            let selected = page == self.page;
            let [x, y, w, h] = r.0;
            let mut item = LayerNode::default();
            if selected || self.hover == Some(Hit::Category(page)) {
                item.panel = Some(plate(
                    r,
                    7.0,
                    if selected {
                        ACCENT
                    } else {
                        [0.28, 0.34, 0.39, 0.075]
                    },
                ));
            }
            item.children.push(LayerNode {
                icon: Some(SceneIcon {
                    name: page.icon().into(),
                    rect: Rect([x + 5.625, y + 2.625, 24.75, 24.75]),
                    opacity: 1.0,
                }),
                ..Default::default()
            });
            item.children.push(label(
                [x + 37.0, y + 5.0, w - 43.0, h - 2.0],
                page.title(),
                15.0,
                if selected { [255; 4] } else { FG },
            ));
            categories.children.push(item);
        }
        if filtered_pages(&self.query).is_empty() {
            let [vx, vy, vw, _] = view.0;
            categories.children.push(label(
                [vx + 7.0, vy + 6.0, vw - 14.0, 30.0],
                "No results",
                13.0,
                SECONDARY,
            ));
        }
        // One scrolling source. The rounded opening at the top connects
        // directly to the rest of the viewport, with no fade or duplicate rows.
        let search = search_rect(l.sidebar);
        sidebar.children.push(sidebar_search_view(
            search,
            sidebar_scroll_clip(l.sidebar),
            categories,
        ));
        if let Some(bar) = sidebar_scrollbar(l.sidebar, self.sidebar_scroll, &self.query) {
            let alpha = if self.sidebar_drag.is_some() {
                0.58
            } else if self.hover == Some(Hit::SidebarScrollbar) {
                0.45
            } else {
                0.30
            };
            sidebar.children.push(LayerNode {
                panel: Some(plate(bar.thumb, 1.5, [0.28, 0.34, 0.39, alpha])),
                ..Default::default()
            });
        }

        let [x, y, _, h] = search.0;
        let [shadow, glass] = liquid_control_appearance(
            search_glass_surface(search, self.search_focused, self.material_level(), liquid),
            phase,
            liquid,
        );
        sidebar.children.push(shadow);
        sidebar.children.push(glass);
        sidebar.children.push(LayerNode {
            icon: Some(SceneIcon {
                name: "filetype:settings-search".into(),
                rect: Rect([x + 9.0, y + 7.0, 16.0, 16.0]),
                opacity: 1.0,
            }),
            ..Default::default()
        });
        sidebar
            .children
            .push(search_label(search, &self.query, self.search_focused));
        if !self.query.is_empty() {
            let [cx, cy, _, _] = clear_rect(l.sidebar).0;
            sidebar.children.push(LayerNode {
                icon: Some(SceneIcon {
                    name: "filetype:settings-clear".into(),
                    rect: Rect([cx + 3.0, cy + 4.0, 16.0, 16.0]),
                    opacity: if self.hover == Some(Hit::ClearSearch) {
                        1.0
                    } else {
                        0.65
                    },
                }),
                ..Default::default()
            });
        }

        // The root backing supplies the content color. Keep controls opaque.
        let mut content = LayerNode {
            clip: Some(l.content),
            ..Default::default()
        };
        let [_, y, _, _] = l.content.0;
        let [group_x, _, group_w, _] = group_rect(l.content, 59.0, 1).0;
        let back = nav_rect(l.content, false);
        let forward = nav_rect(l.content, true);
        let nav = Rect([back.0[0], back.0[1], 60.0, 32.0]);
        content.children.extend(liquid_control_appearance(
            nav_surface(nav, self.material_level(), liquid),
            phase,
            liquid,
        ));
        for (r, target, enabled) in [
            (back, Hit::Back, self.can_back()),
            (forward, Hit::Forward, self.can_forward()),
        ] {
            if enabled && self.hover == Some(target) {
                content.children.push(nav_hover(nav, r));
            }
            content
                .children
                .push(nav_arrow(r, target == Hit::Forward, enabled));
        }
        // Keep the subtle divider above hover fills.
        content.children.push(nav_divider(nav));
        content.children.push(label(
            [group_x + 72.0, y + 14.0, group_w - 72.0, 31.0],
            self.page.title(),
            if self.page == Page::Sound {
                18.0 * SOUND_SCALE
            } else {
                18.0
            },
            FG,
        ));

        match self.page {
            Page::General => {
                add_group(
                    &mut content,
                    l.content,
                    59.0,
                    "Configuration",
                    &[("Configuration file", "Open ›")],
                    true,
                    self.hover == Some(Hit::OpenConfig),
                );
                add_group(
                    &mut content,
                    l.content,
                    131.0,
                    "System information",
                    &[("About", "›"), ("Language", "›"), ("Accessibility", "›")],
                    false,
                    false,
                );
                if let Some(status) = &self.status {
                    content.children.push(label(
                        [group_x + 4.0, y + 274.0, group_w - 8.0, 55.0],
                        status,
                        12.0,
                        SECONDARY,
                    ));
                }
            }
            Page::Launcher => {
                let c = launcher_scrolled(l.content, self.launcher_scroll);
                let view = launcher_view(l.content);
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
                    .appearance_drag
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
                let slider = appearance_opacity_rect(c);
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
            Page::Appearance => {
                let r = group_rect(l.content, 59.0, 4);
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
                let material = group_rect(l.content, 219.0, 5);
                let [mx, my, mw, mh] = material.0;
                let mut surface = plate(material, 9.0, GROUP_FILL);
                surface.transition = 0.0;
                content.children.push(LayerNode {
                    panel: Some(surface),
                    ..Default::default()
                });
                let level = self.material_level();
                let preview = glass_preview_rect(l.content);
                let liquid = self.config.glass.liquid_glass_enabled;
                let tight = l.content.0[1] + l.content.0[3] - (my + mh + 4.0) < 18.0;
                if !tight || self.status.is_none() {
                    content.children.push(label(
                        [mx + 12.0, my + 4.0, mw - 24.0, 24.0],
                        "System glass style",
                        13.0,
                        FG,
                    ));
                }
                for choice in [false, true] {
                    let rect = glass_material_rect(l.content, choice);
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
                    .push(glass_material_preview(l.content, level, liquid));
                let slider = glass_density_rect(l.content);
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
                let status=self.status.as_deref().or(if self.config.glass.reduce_transparency{
                    Some("Reduce transparency is enabled in Launcher; the launcher stays opaque.")
                }else{None}).or(self.system_theme_status.as_deref());
                if let Some(status) = status {
                    let available = (l.content.0[1] + l.content.0[3] - (my + mh + 4.0)).max(0.0);
                    if available >= 18.0 {
                        content.children.push(label(
                            [mx + 4.0, my + mh + 4.0, mw - 8.0, available.min(38.0)],
                            status,
                            12.0,
                            SECONDARY,
                        ));
                    } else if self.status.is_some() {
                        content.children.push(label(
                            [mx + 12.0, my + 4.0, mw - 24.0, 24.0],
                            if status.contains("not applied") {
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
            Page::Displays => self.display_scene(&mut content, l.content),
            Page::Notifications => self.notification_scene(&mut content, l.content),
            Page::Focus => {
                let dnd = self.config.notifications.dnd;
                add_group(
                    &mut content,
                    l.content,
                    59.0,
                    "Focus",
                    &[("Do Not Disturb", "")],
                    false,
                    false,
                );
                add_toggle_progress(
                    &mut content,
                    toggle_rect(notification_row(l.content, 59.0, 0, 0.0)),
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
            Page::Wallpaper => self.wallpaper_scene(&mut content, l.content),
            Page::Sound => {
                let mut sound = LayerNode::default();
                self.sound_scene(&mut sound, sound_content(l.content));
                sound.transform.scale = SOUND_SCALE;
                content.children.push(sound);
            }
            Page::Language => {
                add_group(
                    &mut content,
                    l.content,
                    59.0,
                    "Language",
                    &[("Interface language", "English")],
                    false,
                    false,
                );
                content.children.push(label(
                    [group_x + 4.0, y + 135.0, group_w - 8.0, 44.0],
                    "Additional translations are not available yet.",
                    12.0,
                    SECONDARY,
                ));
            }
            Page::About => {
                add_group(
                    &mut content,
                    l.content,
                    59.0,
                    "hks-shell",
                    &[
                        ("Version", env!("CARGO_PKG_VERSION")),
                        ("Platform", "Linux / Wayland"),
                        ("Renderer", "wgpu / Glyphon"),
                    ],
                    false,
                    false,
                );
                content.children.push(label(
                    [group_x + 4.0, y + 208.0, group_w - 8.0, 40.0],
                    "github.com/HroftKopf/hks-shell",
                    13.0,
                    SECONDARY,
                ));
            }
            Page::Accessibility => {
                let reduced = self.config.glass.reduce_transparency;
                add_group(
                    &mut content,
                    l.content,
                    59.0,
                    "Display",
                    &[("Reduce transparency", if reduced { "On" } else { "Off" })],
                    false,
                    false,
                );
                content.children.push(label([group_x+4.0,y+135.0,group_w-8.0,44.0],"Launcher transparency is managed in Launcher. More accessibility controls are not implemented yet.",12.0,SECONDARY));
            }
            page => {
                let message = match page {
                    Page::Wifi | Page::Bluetooth | Page::Network => {
                        "Network integration is not implemented yet."
                    }
                    Page::Battery => "Power management integration is not implemented yet.",
                    Page::DesktopDock | Page::MenuBar | Page::Wallpaper => {
                        "Desktop integration is not implemented yet."
                    }
                    _ => "This section is not implemented yet.",
                };
                content.children.push(label(
                    [group_x + 4.0, y + 66.0, group_w - 8.0, 30.0],
                    message,
                    14.0,
                    SECONDARY,
                ));
            }
        }
        // A transparent outer mask clips the two backings. The opaque
        // right backing extends slightly beneath the sidebar seam to avoid
        // a fractional-pixel transparent line. The rest of the sidebar
        // remains translucent and reveals the desktop.
        let mut background = plate(
            Rect([0.0, 0.0, size[0] as f32, size[1] as f32]),
            CORNER_RADIUS,
            [0.0; 4],
        );
        background.transition = 0.0;
        let mut root = LayerNode {
            panel: Some(background),
            mask_to_panel: true,
            ..Default::default()
        };
        let mut right = plate(content_backing(size, l.sidebar), 0.0, WINDOW_FILL);
        right.transition = 0.0;
        root.children.extend([
            LayerNode {
                panel: Some(right),
                ..Default::default()
            },
            content,
            sidebar,
        ]);
        if let Some(e) = self.wallpaper.editor.as_ref() {
            root.children.push(self.crop_scene(size, e));
        }
        // Transform every interactive subtree together; the outer window
        // contour stays in unscaled compositor logical coordinates.
        for child in &mut root.children {
            child.transform.scale = UI_SCALE;
        }
        let dark = self.config.theme.is_dark();
        crate::renderer::theme::settings_scene_palette(&mut root, phase);
        // Set only the sidebar backing alpha after palette conversion.
        // Keep sidebar labels, icons, controls and right pane fully opaque.
        if let Some(bg) = root.children[2].panel.as_mut() {
            bg.fill[3] = if self.config.glass.reduce_transparency {
                1.0
            } else if self.config.glass.liquid_glass_enabled {
                0.76
            } else {
                SIDEBAR_OPACITY
            };
        }
        if self.page == Page::Appearance && self.wallpaper.editor.is_none() {
            for preview_dark in [false, true] {
                let mut preview = theme_preview(
                    l.content,
                    preview_dark,
                    dark == preview_dark,
                    self.hover == Some(Hit::ThemeChoice(preview_dark)),
                    phase,
                );
                preview.transform.scale = UI_SCALE;
                root.children.push(preview);
            }
        }
        root
    }
}
/// One rounded group, not one card per setting. The value column stays
/// independent of label width and the separators share the group's inset.
fn wallpaper_button(root: &mut LayerNode, r: Rect, name: &str, enabled: bool, hover: bool) {
    let [x, y, w, h] = r.0;
    let mut bg = plate(
        r,
        5.0,
        if enabled && hover {
            [0.84, 0.84, 0.86, 1.0]
        } else {
            [0.91, 0.91, 0.92, 1.0]
        },
    );
    bg.transition = 0.0;
    root.children.push(LayerNode {
        panel: Some(bg),
        ..Default::default()
    });
    root.children.push(row_label(
        [x + 3.0, y, w - 6.0, h],
        name,
        12.0,
        if enabled { FG } else { SECONDARY },
        2,
    ));
}
fn wallpaper_photo(root: &mut LayerNode, r: Rect, path: Option<&std::path::Path>, selected: bool) {
    let [x, y, w, h] = r.0;
    let mut bg = plate(r, 7.0, [0.89, 0.89, 0.91, 1.0]);
    bg.transition = 0.0;
    let mut photo = LayerNode {
        panel: Some(bg),
        mask_to_panel: true,
        ..Default::default()
    };
    if let Some(path) = path.and_then(|p| p.to_str()) {
        photo.children.push(LayerNode {
            icon: Some(SceneIcon {
                name: format!("wallpaper-photo:{path}"),
                rect: r,
                opacity: 1.0,
            }),
            ..Default::default()
        });
    } else {
        photo.children.push(LayerNode {
            icon: Some(SceneIcon {
                name: "filetype:settings-wallpaper".into(),
                rect: Rect([x + (w - 28.0) * 0.5, y + (h - 28.0) * 0.5, 28.0, 28.0]),
                opacity: 0.6,
            }),
            ..Default::default()
        });
    }
    root.children.push(photo);
    if selected {
        let mut outline = plate(r, 7.0, [0.0; 4]);
        outline.transition = 0.0;
        outline.outline = ACCENT;
        outline.outline_width = 2.0;
        root.children.push(LayerNode {
            panel: Some(outline),
            ..Default::default()
        });
    }
}
fn add_group(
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
fn add_toggle(root: &mut LayerNode, rect: Rect, on: bool, hover: bool) {
    add_toggle_progress(root, rect, if on { 1.0 } else { 0.0 }, hover);
}
fn add_toggle_progress(root: &mut LayerNode, rect: Rect, t: f32, hover: bool) {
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
// Sound uses the same group layout as other pages, with its own scrolling
// viewport below the fixed navigation header.
const EFFECTS_TOP: f32 = 59.0;
const TABS_TOP: f32 = 261.0;
const DEVICES_TOP: f32 = 301.0;
const METER_SEGMENTS: usize = 20;
fn sound_view(content: Rect) -> Rect {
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
    sound_row(c, mixer_top(count, input), index, scroll)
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
fn sound_row(content: Rect, top: f32, index: usize, scroll: f32) -> Rect {
    let [x, y, w, _] = group_rect(content, top - scroll, 1).0;
    Rect([x, y + index as f32 * ROW_H, w, ROW_H])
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
    let [x, y, w, h] = sound_row(content, DEVICES_TOP, index, scroll).0;
    Rect([x + 4.0, y + 2.0, w - 8.0, h - 4.0])
}
fn slider_rect(row: Rect) -> Rect {
    let [x, y, w, h] = row.0;
    let left = x + w * 0.52;
    Rect([
        left,
        y + (h - 18.0) * 0.5,
        (x + w - 76.0 - left).max(16.0),
        18.0,
    ])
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
    let r = sound_row(content, top, i, scroll);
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
fn add_slider(root: &mut LayerNode, r: Rect, v: f32, enabled: bool) {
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
impl Settings {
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
    fn sound_max_scroll(&self, c: Rect) -> f32 {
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
    fn toggle_progress(&self, i: usize, on: bool) -> f32 {
        self.toggle_visual
            .map_or(if on { 1.0 } else { 0.0 }, |v| v[i].value)
    }
    fn send_live_slider(&mut self, h: SoundHit, v: f32, final_value: bool) {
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
    fn sound_hit(&self, c: Rect, p: [f64; 2]) -> Option<SoundHit> {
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
    fn sound_fraction(&self, c: Rect, h: SoundHit, p: [f64; 2]) -> f32 {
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
    fn sound_activate(&mut self, size: [u32; 2], p: [f64; 2], h: SoundHit) {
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
                    if !input {
                        if let Some(a) = self.audio.as_mut() {
                            if a.measuring {
                                a.toggle_meter();
                            }
                        }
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
                if let Some(a) = self.audio.as_mut() {
                    if a.requested_device(input) != name.as_str() {
                        if input && a.measuring {
                            a.toggle_meter();
                        }
                        a.send(Action::Device(input, name));
                    }
                }
            }
            SoundHit::MenuItem(index) => {
                if self.alert_animation.open {
                    if let Some((key, _)) = ALERT_ITEMS.get(index) {
                        let mut prefs = self.config.sound.clone();
                        prefs.alert_sound = (*key).into();
                        self.save_sound(prefs);
                        self.set_alert_open(false);
                    }
                }
            }
            SoundHit::DismissMenu => {
                self.close_sound_menu();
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
    pub fn release(&mut self) -> bool {
        if let Some((value, _)) = self.glass_drag.take() {
            if self.config.glass.liquid_glass_level != Some(value) {
                self.save_glass_level(value);
            }
            return true;
        }
        if self.sidebar_drag.take().is_some() {
            self.hover = None;
            return true;
        }
        if let Some(value) = self.appearance_drag.take() {
            match crate::config::set_launcher_opacity(value) {
                Ok(()) => {
                    self.config = crate::config::Config::load();
                    self.status = None;
                }
                Err(e) => self.status = Some(e),
            }
            return true;
        }
        if self.crop_drag.take().is_some() {
            return true;
        }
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
    fn alert_picker(&self, root: &mut LayerNode, header: Rect, tone: &str, gap: f32, opacity: f32) {
        let items = ALERT_ITEMS.map(|(_, name)| name);
        let selected = ALERT_ITEMS
            .iter()
            .position(|(key, _)| *key == self.config.sound.alert_sound.as_str());
        let hover = match self.hover {
            Some(Hit::Audio(SoundHit::MenuItem(i))) => Some(i),
            _ => None,
        };
        Self::dropdown_picker(
            root,
            header,
            tone,
            &items,
            selected,
            self.hover == Some(Hit::Audio(SoundHit::AlertSound)),
            hover,
            gap,
            opacity,
        );
    }
    // Shared Sound/Notifications overlay: one surface, same typography,
    // shadow, arrow, checkmark and reveal animation.
    fn dropdown_picker(
        root: &mut LayerNode,
        header: Rect,
        tone: &str,
        items: &[&str],
        selected: Option<usize>,
        hovered: bool,
        hover_item: Option<usize>,
        gap: f32,
        opacity: f32,
    ) {
        let [x, y, w, h] = header.0;
        let list_height = ALERT_ROW * items.len() as f32 + 10.0;
        let rect = alert_surface(header, gap);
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
                let r = alert_item(rect, i);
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
    fn sound_scene(&self, root: &mut LayerNode, c: Rect) {
        let Some(a) = self.audio.as_ref() else {
            return;
        };
        let count = self.sound_device_count();
        let is_input = self.sound_input;
        let scroll = self.sound_scroll.min(self.sound_max_scroll(c));
        let mut body = LayerNode {
            clip: Some(sound_view(c)),
            ..Default::default()
        };
        let after = scroll;
        let target = |h| sound_target(c, h, scroll, count, is_input);
        let output_device = if a.device_pending(false) {
            None
        } else {
            a.display_device(false)
        };
        let input_device = if a.device_pending(true) {
            None
        } else {
            a.display_device(true)
        };
        let output = output_device.as_ref();
        let input = input_device.as_ref();
        let value = |h: SoundHit, v: f32| {
            self.sound_drag
                .filter(|(target, _)| *target == h)
                .map_or(v, |(_, v)| v)
        };
        let out_v = value(
            SoundHit::Volume(false),
            output.map_or(0.0, |d| d.volume() as f32 / 100.0),
        );
        let in_v = value(
            SoundHit::Volume(true),
            input.map_or(0.0, |d| d.volume() as f32 / 100.0),
        );
        let balance = value(SoundHit::Balance, output.map_or(0.5, |d| d.balance()));
        let alert = value(
            SoundHit::AlertVolume,
            self.config.sound.alert_volume as f32 / 100.0,
        );
        let tone = match self.config.sound.alert_sound.as_str() {
            "glass" => "Glass",
            "pop" => "Pop",
            "none" => "None",
            _ => "Default",
        };
        let gap = self.alert_offset();
        let opacity = self.alert_animation.opacity();
        add_group(
            &mut body,
            c,
            EFFECTS_TOP - scroll,
            "Sound Effects",
            &[
                ("Interface sounds", ""),
                ("Alert volume", ""),
                ("Alert sound", ""),
                ("Test sound", ""),
            ],
            false,
            false,
        );
        add_sound_button(
            &mut body,
            target(SoundHit::Preview),
            "Play",
            true,
            self.hover == Some(Hit::Audio(SoundHit::Preview)),
        );
        add_toggle_progress(
            &mut body,
            target(SoundHit::Effects),
            self.toggle_progress(2, self.config.sound.interface_sounds),
            self.hover == Some(Hit::Audio(SoundHit::Effects)),
        );

        // Integrated segmented selector and directly selectable device list.
        let tabs = tabs_rect(c, after);
        let mut track = plate(tabs, 7.0, [0.90, 0.90, 0.91, 1.0]);
        track.transition = 0.0;
        body.children.push(LayerNode {
            panel: Some(track),
            ..Default::default()
        });
        let left = tab_rect(c, after, false);
        let right = tab_rect(c, after, true);
        let mut r = left;
        r.0[0] += (right.0[0] - left.0[0]) * self.tab_visual;
        let mut fill = plate(r, 5.0, [1.0; 4]);
        fill.transition = 0.0;
        fill.outline = [0.0, 0.0, 0.0, 0.07];
        fill.outline_width = 0.6;
        body.children.push(LayerNode {
            panel: Some(fill),
            ..Default::default()
        });
        for (i, name) in [(false, "Output"), (true, "Input")] {
            let r = tab_rect(c, after, i);
            body.children.push(row_label(r.0, name, 13.0, FG, 2));
        }
        // Animate geometry only; show the selected mode at full opacity immediately.
        let visual = self.tab_layout();
        let mut list = group_rect(c, DEVICES_TOP - scroll, 1);
        list.0[3] = visual.device_height;
        let device_clip = device_list_surface(list);
        let mut plate_bg = plate(device_clip, 9.0, GROUP_FILL);
        plate_bg.transition = 0.0;
        body.children.push(LayerNode {
            panel: Some(plate_bg),
            ..Default::default()
        });
        let mut ctrl_rect = group_rect(c, visual.controls_top - scroll, 1);
        ctrl_rect.0[3] = visual.controls_height;
        let mut plate_bg = plate(ctrl_rect, 9.0, GROUP_FILL);
        plate_bg.transition = 0.0;
        body.children.push(LayerNode {
            panel: Some(plate_bg),
            ..Default::default()
        });
        {
            let count = self.devices_for(is_input).len();
            let after = scroll;
            let mut variant = LayerNode::default();
            {
                let body = &mut variant;
                let list = group_rect(c, DEVICES_TOP - after, device_rows(count));
                let [lx, ly, lw, _] = list.0;
                body.children.push(label(
                    [lx + 4.0, ly - 23.0, lw - 8.0, 22.0],
                    if is_input {
                        "Input devices"
                    } else {
                        "Output devices"
                    },
                    13.0,
                    FG,
                ));
                let current = a.requested_device(is_input);
                if count == 0 {
                    body.children.push(label(
                        [lx + 12.0, ly + 8.0, lw - 24.0, 24.0],
                        if !a.ready {
                            "Loading audio devices…"
                        } else if a.state.error.is_some() {
                            "Audio backend unavailable"
                        } else {
                            "No devices available"
                        },
                        13.0,
                        SECONDARY,
                    ));
                }
                let mut rows = LayerNode {
                    clip: Some(device_clip),
                    ..Default::default()
                };
                for (i, d) in self.devices_for(is_input).iter().enumerate() {
                    let r = device_row(c, i, after);
                    if r.intersect(device_clip).is_none() {
                        continue;
                    }
                    let [x, y, w, h] = r.0;
                    let selected = d.name.as_str() == current;
                    let hovered = self.tab_motion.is_none()
                        && self.hover == Some(Hit::Audio(SoundHit::DeviceRow(i)));
                    if selected || hovered {
                        let mut fill = plate(
                            r,
                            5.0,
                            if selected {
                                [0.87, 0.88, 0.90, 1.0]
                            } else {
                                [0.92, 0.92, 0.93, 1.0]
                            },
                        );
                        fill.transition = 0.0;
                        rows.children.push(LayerNode {
                            panel: Some(fill),
                            ..Default::default()
                        });
                    }
                    rows.children.push(LayerNode {
                        icon: Some(SceneIcon {
                            name: audio_icon(is_input, Some(d)).into(),
                            rect: Rect([x + 9.0, y + (h - 18.0) * 0.5, 18.0, 18.0]),
                            opacity: 1.0,
                        }),
                        ..Default::default()
                    });
                    let name = if d.description.is_empty() {
                        &d.name
                    } else {
                        &d.description
                    };
                    rows.children.push(row_label(
                        [x + 36.0, y, (w - 66.0).max(1.0), h],
                        name,
                        13.0,
                        FG,
                        1,
                    ));
                    if selected {
                        let size = 16.0;
                        let accessory =
                            Rect([x + w - 18.0 - size * 0.5, y + (h - size) * 0.5, size, size]);
                        if a.device_pending(is_input) {
                            rows.children.push(row_label(
                                [accessory.0[0], y, size, h],
                                "…",
                                14.0,
                                ACCENT_TEXT,
                                2,
                            ));
                        } else {
                            rows.children.push(LayerNode {
                                icon: Some(SceneIcon {
                                    name: "filetype:settings-checkmark".into(),
                                    rect: accessory,
                                    opacity: 1.0,
                                }),
                                ..Default::default()
                            });
                        }
                    }
                }
                body.children.push(rows);
            }
            // Keep the selected controls at the interpolated top and clip to
            // the animated height so they cannot overlap Advanced.
            let after = scroll + controls_top(count) - visual.controls_top;
            let target = |h| sound_target(c, h, after, count, is_input);
            let mut controls_layer = LayerNode {
                clip: Some(Rect([
                    ctrl_rect.0[0],
                    ctrl_rect.0[1] - 23.0,
                    ctrl_rect.0[2],
                    ctrl_rect.0[3] + 23.0,
                ])),
                ..Default::default()
            };
            {
                let body = &mut controls_layer;
                let ctrl = visual.controls_top - scroll;
                if is_input {
                    add_group(
                        body,
                        c,
                        ctrl,
                        "Input settings",
                        &[
                            ("Input volume", ""),
                            ("Mute input", ""),
                            ("Input level", ""),
                        ],
                        false,
                        false,
                    );
                } else {
                    add_group(
                        body,
                        c,
                        ctrl,
                        "Output settings",
                        &[
                            ("Output volume", ""),
                            ("Balance", ""),
                            ("Mute output", ""),
                            ("Test output", ""),
                        ],
                        false,
                        false,
                    );
                }
                // The shared surface above supplies the background.
                if let Some(group) = body.children.last_mut() {
                    group.panel = None;
                }
                let mute = SoundHit::Mute(is_input);
                add_toggle_progress(
                    body,
                    target(mute),
                    self.toggle_progress(usize::from(is_input), a.muted(is_input)),
                    self.hover == Some(Hit::Audio(mute)),
                );
                for (h, v, enabled) in [
                    (SoundHit::Volume(false), out_v, output.is_some()),
                    (
                        SoundHit::Balance,
                        balance,
                        output.is_some_and(|d| d.stereo()),
                    ),
                    (SoundHit::Volume(true), in_v, input.is_some()),
                ] {
                    let r = target(h);
                    if r.0[2] <= 0.0 {
                        continue;
                    }
                    add_slider(body, r, v, enabled);
                    let [x, y, w, _] = r.0;
                    if h == SoundHit::Balance {
                        let target = target(SoundHit::ResetBalance);
                        let text = if !enabled {
                            "N/A"
                        } else if (v - 0.5).abs() < 0.005 {
                            "Center"
                        } else {
                            "Reset"
                        };
                        add_sound_button(
                            body,
                            target,
                            text,
                            enabled,
                            self.hover == Some(Hit::Audio(SoundHit::ResetBalance)),
                        );
                    } else {
                        let text = if !a.ready {
                            "—".into()
                        } else {
                            format!("{:.0}%", v * 100.0)
                        };
                        body.children.push(row_label(
                            [x + w + 5.0, y, 52.0, 18.0],
                            &text,
                            11.0,
                            SECONDARY,
                            3,
                        ));
                    }
                }
                if !is_input {
                    let can_test =
                        output.is_some_and(|d| d.stereo() && d.volume() > 0) && !a.muted(false);
                    for (right, name) in [(false, "Left"), (true, "Right")] {
                        let hit = SoundHit::TestChannel(right);
                        add_sound_button(
                            body,
                            target(hit),
                            name,
                            can_test,
                            self.hover == Some(Hit::Audio(hit)),
                        );
                    }
                }
                if is_input {
                    let r = target(SoundHit::Meter);
                    let [x, y, w, h] = r.0;
                    let meter_w = (w - 85.0).max(12.0);
                    let muted = a.muted(true);
                    let active = if muted {
                        0
                    } else {
                        meter_count(self.last_level)
                    };
                    let peak = if muted {
                        0
                    } else {
                        meter_count(self.peak_level)
                    };
                    for i in 0..METER_SEGMENTS {
                        let seg = meter_w / METER_SEGMENTS as f32;
                        let color = if i < active {
                            ACCENT
                        } else if peak > 0 && i + 1 == peak {
                            [0.24, 0.49, 0.89, 0.60]
                        } else {
                            [0.82, 0.82, 0.83, 1.0]
                        };
                        let mut segment = plate(
                            Rect([
                                x + i as f32 * seg,
                                y + h * 0.5 - 3.5,
                                (seg - 2.0).max(0.5),
                                7.0,
                            ]),
                            2.5,
                            color,
                        );
                        segment.transition = 0.0;
                        body.children.push(LayerNode {
                            panel: Some(segment),
                            ..Default::default()
                        });
                    }
                    let mic_label = if muted {
                        "Muted"
                    } else if input.is_none() {
                        "N/A"
                    } else if a.measuring {
                        "Stop"
                    } else {
                        "Test mic"
                    };
                    add_sound_button(
                        body,
                        Rect([x + meter_w + 4.0, y + 4.0, 70.0, h - 8.0]),
                        mic_label,
                        !muted && input.is_some(),
                        self.hover == Some(Hit::Audio(SoundHit::Meter)),
                    );
                }
            }
            variant.children.push(controls_layer);
            body.children.push(variant);
        }
        // Shared controls remain fully opaque and track the changing section height.
        let r = target(SoundHit::AlertVolume);
        add_slider(&mut body, r, alert, true);
        let [x, y, w, _] = r.0;
        body.children.push(row_label(
            [x + w + 5.0, y, 52.0, 18.0],
            &format!("{:.0}%", alert * 100.0),
            11.0,
            SECONDARY,
            3,
        ));
        let server = if !a.ready {
            "Loading…"
        } else if a.state.server.contains("PipeWire") {
            "PipeWire"
        } else if a.state.server.is_empty() {
            "Unavailable"
        } else {
            "PulseAudio"
        };
        add_group(
            &mut body,
            c,
            visual.advanced_top - scroll,
            "Advanced",
            &[("Audio backend", server), ("Devices", "Refresh ›")],
            false,
            false,
        );
        let after = scroll + mixer_top(count, is_input) - visual.mixer_top;
        if let Some(err) = self
            .status
            .as_ref()
            .or(a.command_error.as_ref())
            .or(a.state.error.as_ref())
        {
            let [x, y, w, _] = sound_row(c, visual.advanced_top, 2, scroll).0;
            body.children
                .push(label([x, y + 5.0, w, 38.0], err, 12.0, SECONDARY));
        }
        let (rows, mixer_height) = self.mixer_rows();
        let mixer = mixer_top(count, is_input);
        let empty = if !a.ready {
            "Loading audio streams…"
        } else if a.state.error.is_some() || a.state.stream_error.is_some() {
            "Audio mixer unavailable"
        } else {
            "No active playback streams"
        };
        if rows.is_empty() {
            add_group(
                &mut body,
                c,
                mixer - after,
                "Audio Mixer",
                &[(empty, "")],
                false,
                false,
            );
        } else {
            let groups = a.app_groups();
            let mut rect = group_rect(c, mixer - after, 1);
            rect.0[3] = mixer_height;
            let [gx, gy, gw, _] = rect.0;
            body.children.push(row_label(
                [gx + 4.0, gy - 23.0, gw - 8.0, 22.0],
                "Audio Mixer",
                13.0,
                FG,
                1,
            ));
            let mut plate_bg = plate(rect, 9.0, GROUP_FILL);
            plate_bg.transition = 0.0;
            body.children.push(LayerNode {
                panel: Some(plate_bg),
                ..Default::default()
            });
            let base = mixer_row(c, count, is_input, 0, after);
            for (i, layout) in rows.into_iter().enumerate() {
                let entry = layout.entry;
                let row = mixer_layout_rect(base, layout);
                let Some(clip) = mixer_visible_rect(base, layout).intersect(sound_view(c)) else {
                    continue;
                };
                let mut row_layer = LayerNode {
                    clip: Some(clip),
                    transform: crate::renderer::hierarchy::Transform {
                        opacity: layout.opacity,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let [x, y, w, h] = row.0;
                if i > 0 {
                    row_layer.children.push(LayerNode {
                        panel: Some(plate(
                            Rect([x + 12.0, y, w - 24.0, 1.0]),
                            0.5,
                            [0.28, 0.34, 0.39, 0.085],
                        )),
                        ..Default::default()
                    });
                }
                let (volume, mute, display, muted, mixed, enabled) = match entry {
                    MixerRow::App(key) => {
                        let Some(group) = groups.iter().find(|g| g.key == key) else {
                            continue;
                        };
                        let members = group
                            .members
                            .iter()
                            .filter_map(|&id| a.display_stream(id))
                            .collect::<Vec<_>>();
                        let muted = members.iter().all(|d| d.muted);
                        let mixed = !muted && members.iter().any(|d| d.muted);
                        let v = members.iter().map(|d| d.volume()).max().unwrap_or(0);
                        if group.members.len() > 1 {
                            let r = mixer_expand(row);
                            let [ex, ey, ew, eh] = r.0;
                            let name = if self.expanded_apps.contains(&key) {
                                "filetype:settings-dropdown"
                            } else {
                                "filetype:settings-nav-forward"
                            };
                            let icon_rect =
                                Rect([ex + (ew - 13.0) * 0.5, ey + (eh - 13.0) * 0.5, 13.0, 13.0]);
                            row_layer.children.push(LayerNode {
                                icon: Some(SceneIcon {
                                    name: name.into(),
                                    rect: icon_rect,
                                    opacity: 1.0,
                                }),
                                ..Default::default()
                            });
                        }
                        row_layer.children.push(LayerNode {
                            icon: Some(SceneIcon {
                                name: format!("mixer-app:{}\n{}", group.icon, group.title),
                                rect: Rect([x + 35.0, y + (h - 23.0) * 0.5, 23.0, 23.0]),
                                opacity: 1.0,
                            }),
                            ..Default::default()
                        });
                        row_layer.children.push(row_label(
                            [x + 65.0, y, (w * 0.52 - 76.0).max(1.0), h],
                            &group.title,
                            14.0,
                            FG,
                            1,
                        ));
                        (
                            SoundHit::AppVolume(key),
                            SoundHit::AppMute(key),
                            v,
                            muted,
                            mixed,
                            members.iter().any(|d| !d.channels.is_empty()),
                        )
                    }
                    MixerRow::Stream(id) => {
                        let Some(d) = a.display_stream(id) else {
                            continue;
                        };
                        let name = if d.media_name.is_empty() {
                            format!("Stream {id}")
                        } else {
                            d.media_name.clone()
                        };
                        row_layer.children.push(row_label(
                            [x + 65.0, y, (w * 0.52 - 76.0).max(1.0), h],
                            &name,
                            12.0,
                            SECONDARY,
                            1,
                        ));
                        (
                            SoundHit::StreamVolume(id),
                            SoundHit::StreamMute(id),
                            d.volume(),
                            d.muted,
                            false,
                            !d.channels.is_empty(),
                        )
                    }
                };
                let v = value(volume, display as f32 / 100.0);
                let r = mixer_volume(row);
                add_slider(&mut row_layer, r, v, enabled);
                let [x, y, w, h] = r.0;
                row_layer.children.push(row_label(
                    [x + w + 5.0, y, 42.0, h],
                    &format!("{:.0}%", v * 100.0),
                    11.0,
                    SECONDARY,
                    3,
                ));
                let r = mixer_mute(row);
                let [x, y, w, h] = r.0;
                if self.hover == Some(Hit::Audio(mute)) {
                    row_layer.children.push(LayerNode {
                        panel: Some(plate(r, 5.0, [0.0, 0.0, 0.0, 0.05])),
                        ..Default::default()
                    });
                }
                let icon = if muted {
                    "filetype:settings-audio-muted"
                } else if mixed {
                    "filetype:settings-audio-mixed"
                } else {
                    "filetype:settings-audio-speaker"
                };
                row_layer.children.push(LayerNode {
                    icon: Some(SceneIcon {
                        name: icon.into(),
                        rect: Rect([x + (w - 17.0) * 0.5, y + (h - 17.0) * 0.5, 17.0, 17.0]),
                        opacity: 1.0,
                    }),
                    ..Default::default()
                });
                body.children.push(row_layer);
            }
        }
        // Paint the growing white selector after every other Sound control.
        self.alert_picker(&mut body, target(SoundHit::AlertSound), tone, gap, opacity);
        root.children.push(body);
        let limit = self.sound_max_scroll(c);
        if limit > 0.0 {
            let [x, y, w, h] = sound_view(c).0;
            let thumb = (h * h / (h + limit)).max(20.0).min(h);
            let offset = (h - thumb) * scroll / limit;
            root.children.push(LayerNode {
                panel: Some(plate(
                    Rect([x + w - 5.0, y + offset, 3.0, thumb]),
                    1.5,
                    [0.28, 0.34, 0.39, 0.25],
                )),
                ..Default::default()
            });
        }
    }
}
const ALERT_ROW: f32 = 24.0;
const ALERT_HEIGHT: f32 = ALERT_ROW * 4.0 + 10.0;
fn alert_surface(header: Rect, gap: f32) -> Rect {
    let [x, y, w, h] = header.0;
    Rect([x, y, w, h + gap.max(0.0)])
}
fn alert_rect(c: Rect, scroll: f32) -> Rect {
    let [x, y, w, h] = sound_target(c, SoundHit::AlertSound, scroll, 0, false).0;
    Rect([x, y + h, w, ALERT_HEIGHT])
}
fn alert_item(rect: Rect, i: usize) -> Rect {
    let [x, y, w, _] = rect.0;
    Rect([x + 3.0, y + 5.0 + i as f32 * ALERT_ROW, w - 6.0, ALERT_ROW])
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
        (gap - 2.0).max(0.0).min(ALERT_HEIGHT),
    ]);
    if open && phase > 0.35 && contains(visible, p) {
        for i in 0..ALERT_ITEMS.len() {
            if contains(alert_item(rect, i), p) {
                return Some(SoundHit::MenuItem(i));
            }
        }
    }
    if open || contains(alert_surface(header, gap), p) {
        Some(SoundHit::DismissMenu)
    } else {
        None
    }
}
fn meter_count(level: u8) -> usize {
    (usize::from(level.min(100)) * METER_SEGMENTS + 99) / 100
}
fn audio_icon(input: bool, d: Option<&crate::audio::Device>) -> &'static str {
    if input {
        return "filetype:settings-audio-mic";
    }
    let description = d
        .map(|d| format!("{} {}", d.name, d.description).to_lowercase())
        .unwrap_or_default();
    if description.contains("headphone") || description.contains("headset") {
        "filetype:settings-audio-headphones"
    } else if description.contains("hdmi") || description.contains("displayport") {
        "filetype:settings-audio-display"
    } else {
        "filetype:settings-audio-speaker"
    }
}
fn add_sound_button(root: &mut LayerNode, r: Rect, name: &str, enabled: bool, hover: bool) {
    let [x, y, w, h] = r.0;
    let mut surface = plate(
        r,
        5.0,
        if hover && enabled {
            [0.88, 0.91, 0.96, 1.0]
        } else {
            [0.985, 0.985, 0.99, 1.0]
        },
    );
    surface.transition = 0.0;
    surface.outline = [0.0, 0.0, 0.0, 0.065];
    surface.outline_width = 0.6;
    root.children.push(LayerNode {
        panel: Some(surface),
        ..Default::default()
    });
    root.children.push(row_label(
        [x + 3.0, y, w - 6.0, h],
        name,
        11.0,
        if enabled { FG } else { MUTED },
        2,
    ));
}
fn search_label(rect: Rect, query: &str, focused: bool) -> LayerNode {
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
fn row_label(rect: [f32; 4], text: &str, font_size: f32, color: [u8; 4], align: u8) -> LayerNode {
    let mut n = label(rect, text, font_size, color);
    n.label.as_mut().unwrap().row_align = align;
    n
}
fn label(rect: [f32; 4], text: &str, font_size: f32, color: [u8; 4]) -> LayerNode {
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
fn right_label(rect: [f32; 4], text: &str, font_size: f32, color: [u8; 4]) -> LayerNode {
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
fn plate(rect: Rect, radius: f32, fill: [f32; 4]) -> Panel {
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
fn glass_control(rect: Rect, focused: bool, level: u32, liquid: bool) -> [LayerNode; 2] {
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
// Clip the single scrolling layer to the upper half of the search opening
// extruded downward: no lower arc and no discontinuity under the capsule.
fn sidebar_search_view(rect: Rect, clip: Rect, categories: LayerNode) -> LayerNode {
    let mut mask = plate(rect, rect.0[3] * 0.5, [0.0; 4]);
    mask.transition = 0.0;
    LayerNode {
        panel: Some(mask),
        mask_to_panel: true,
        mask_extend_below: true,
        clip: Some(clip),
        children: vec![categories],
        ..Default::default()
    }
}
fn search_glass_surface(rect: Rect, focused: bool, level: u32, liquid: bool) -> [LayerNode; 2] {
    glass_control(rect, focused, level, liquid)
}
fn nav_surface(rect: Rect, level: u32, liquid: bool) -> [LayerNode; 2] {
    glass_control(rect, false, level, liquid)
}
// Keep the glass material itself unchanged. The dark rim is painted by the
// existing outline pass; light controls get a modestly stronger soft shadow.
// Use the same animated theme phase as the rest of the settings scene.
fn liquid_control_appearance(
    mut nodes: [LayerNode; 2],
    phase: f32,
    liquid: bool,
) -> [LayerNode; 2] {
    if !liquid {
        return nodes;
    }
    let dark = phase.clamp(0.0, 1.0);
    if let Some(shadow) = nodes[0].panel.as_mut() {
        shadow.fill[3] = 0.012 + 0.012 * (1.0 - dark);
        shadow.shadow_softness = 7.0 + 2.0 * (1.0 - dark);
    }
    if let Some(glass) = nodes[1].panel.as_mut() {
        // Preserve the accent-colored keyboard focus ring.
        if glass.outline_width == 0.0 {
            glass.outline = [1.0, 1.0, 1.0, 0.07 * dark];
            glass.outline_width = dark;
        }
    }
    nodes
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
fn nav_hover(capsule: Rect, half: Rect) -> LayerNode {
    let [x, y, w, h] = capsule.0;
    let inset = 0.8;
    let mut panel = plate(
        Rect([x + inset, y + inset, w - 2.0 * inset, h - 2.0 * inset]),
        h * 0.5 - inset,
        [0.0, 0.0, 0.0, 0.055],
    );
    panel.transition = 0.0;
    LayerNode {
        panel: Some(panel),
        clip: Some(half),
        ..Default::default()
    }
}
fn nav_arrow(rect: Rect, forward: bool, enabled: bool) -> LayerNode {
    let [x, y, w, h] = rect.0;
    let size = 16.0;
    let name = if forward {
        "filetype:settings-nav-forward"
    } else {
        "filetype:settings-nav-back"
    };
    LayerNode {
        icon: Some(SceneIcon {
            name: name.into(),
            rect: Rect([x + (w - size) * 0.5, y + (h - size) * 0.5, size, size]),
            opacity: if enabled { 1.0 } else { 0.32 },
        }),
        ..Default::default()
    }
}
fn nav_divider(rect: Rect) -> LayerNode {
    let [x, y, w, h] = rect.0;
    let height = 16.0;
    LayerNode {
        panel: Some(plate(
            Rect([x + w * 0.5 - 0.5, y + (h - height) * 0.5, 1.0, height]),
            0.5,
            [0.0, 0.0, 0.0, 0.065],
        )),
        ..Default::default()
    }
}
fn sidebar_backing(rect: Rect) -> Rect {
    let [x, y, w, h] = rect.0;
    Rect([0.0, 0.0, x + w, h + 2.0 * y])
}
fn content_backing(size: [u32; 2], side: Rect) -> Rect {
    let right = (sidebar_backing(side).0[2] - BACKING_OVERLAP).max(0.0);
    let [w, h] = size.map(|v| v as f32 / UI_SCALE);
    Rect([right, 0.0, (w - right).max(0.0), h])
}
/// Match the root mask in Settings::scene, in Wayland logical coordinates.
pub fn window_regions(size: [u32; 2]) -> Vec<[i32; 4]> {
    let [w, h] = size.map(|v| v as f32);
    crate::geometry::Curve::for_rect(0.0, CORNER_RADIUS, w, h).rect_region(size)
}

/// Clip the input contour to the translucent sidebar.
pub fn sidebar_blur_regions(size: [u32; 2], window: &[[i32; 4]]) -> Vec<[i32; 4]> {
    let Some(l) = layout(size) else {
        return Vec::new();
    };
    let edge = (sidebar_backing(l.sidebar).0[2] * UI_SCALE).floor() as i32;
    window
        .iter()
        .filter_map(|&[x, y, rw, rh]| {
            let right = (x + rw).min(edge);
            (right > x).then_some([x, y, right - x, rh])
        })
        .collect()
}
fn sidebar_surface(rect: Rect) -> LayerNode {
    let mut p = plate(sidebar_backing(rect), 0.0, SIDEBAR_FILL);
    p.transition = 0.0;
    // The existing root window mask supplies the only outer radius.
    // No extra full-window isolation pass or inset white frame.
    LayerNode {
        panel: Some(p),
        ..Default::default()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sound_tab_layout_morphs_between_device_counts() {
        for (outputs, inputs) in [(0, 0), (2, 1), (1, 5), (5, 1)] {
            for p in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let v = SoundTabLayout::new(outputs, inputs, p);
                assert!(
                    (v.controls_top - (DEVICES_TOP + 23.0 + v.device_height + 15.0)).abs() < 0.001
                );
                assert!((v.advanced_top - v.controls_top - v.controls_height - 36.0).abs() < 0.001);
                assert!((v.mixer_top - v.advanced_top - 23.0 - ROW_H * 2.0 - 50.0).abs() < 0.001);
            }
            let a = SoundTabLayout::new(outputs, inputs, 0.0);
            let b = SoundTabLayout::new(outputs, inputs, 1.0);
            assert_eq!(a.mixer_top, mixer_top(outputs, false));
            assert_eq!(b.mixer_top, mixer_top(inputs, true));
        }
    }
    #[test]
    fn sound_tabs_and_variable_device_list_geometry() {
        let c = layout(INITIAL).unwrap().content;
        for count in [0, 1, 3, 20] {
            let list = group_rect(c, DEVICES_TOP, device_rows(count));
            let ctrl = group_rect(c, controls_top(count), 4);
            let surface = device_list_surface(list);
            assert_eq!(surface.0[1], list.0[1] - 2.0);
            assert_eq!(surface.0[3], list.0[3] + 4.0);
            assert!(surface.0[1] + surface.0[3] < ctrl.0[1]);
            assert!(sound_limit(c, count, false, 0) >= sound_limit(c, count, true, 0));
            assert_eq!(
                sound_target(c, SoundHit::Volume(true), 0.0, count, false).0,
                [0.0; 4]
            );
            assert_eq!(
                sound_target(c, SoundHit::Balance, 0.0, count, true).0,
                [0.0; 4]
            );
        }
        let a = tab_rect(c, 0.0, false);
        let b = tab_rect(c, 0.0, true);
        assert!(a.0[0] + a.0[2] <= b.0[0]);
    }
    #[test]
    fn compact_alert_and_tab_spacing() {
        let c = sound_content(layout(INITIAL).unwrap().content);
        let field = sound_target(c, SoundHit::AlertSound, 0.0, 1, false);
        assert_eq!(field.0[2], 96.0);
        let effects = group_rect(c, EFFECTS_TOP, 4);
        let tabs = tabs_rect(c, 0.0);
        assert!(tabs.0[1] - (effects.0[1] + effects.0[3]) >= 34.0);
        let left = tab_rect(c, 0.0, false);
        let right = tab_rect(c, 0.0, true);
        assert!(right.0[0] > left.0[0]);
        assert_eq!(left.0[2], right.0[2]);
    }
    #[test]
    fn mixer_disclosure_geometry_matches_visible_height() {
        let ids = [1, 2, 3, 4];
        let start = ROW_H;
        for phase in [0.0, 0.1, 0.25, 0.5, 0.9, 1.0] {
            let mut rows = Vec::new();
            let height = mixer_child_rows(&mut rows, start, &ids, phase, true);
            assert!((height - ROW_H * 4.0 * phase).abs() < 0.001);
            for row in &rows {
                assert!(row.offset + row.visible <= start + height + 0.001);
                assert_eq!(row.interactive, row.visible >= ROW_H - 0.01);
            }
            let mut closing = Vec::new();
            assert_eq!(
                mixer_child_rows(&mut closing, start, &ids, phase, false),
                height
            );
            assert!(closing.iter().all(|r| !r.interactive));
        }
    }
    #[test]
    fn sound_scroll_leaves_bottom_space() {
        for viewport in [400.0, 700.0, 1000.0] {
            let c = Rect([0.0, 17.0, 700.0, viewport]);
            let view = sound_view(c);
            for input in [false, true] {
                let height = ROW_H * 12.0;
                let limit = sound_limit_height(c, 2, input, height);
                let bottom = c.0[1] + mixer_top(2, input) + 23.0 + height - limit;
                assert!((view.0[1] + view.0[3] - bottom - view.0[3] / 3.0).abs() < 0.001);
            }
        }
    }
    #[test]
    fn shared_scroll_padding_scales_with_viewport() {
        for h in [300.0, 600.0, 900.0] {
            assert!((padded_scroll_limit(h, h) - h / 3.0).abs() < 0.001);
            assert!((padded_scroll_limit(h * 2.0, h) - h * 4.0 / 3.0).abs() < 0.001);
            assert_eq!(padded_scroll_limit(h * 0.5, h), 0.0);
            assert_eq!(padded_scroll_limit(0.0, h), 0.0);
        }
        let l = layout(MINIMUM).unwrap();
        let view = sidebar_view(l.sidebar);
        let n = filtered_pages("").len();
        let end = filtered_top(n - 1, "") + CATEGORY_H;
        assert!((view.0[3] - end + scroll_limit(l.sidebar, "") - view.0[3] / 3.0).abs() < 0.001);
        let c = l.content;
        let view = wallpaper_view(c);
        let n = 24usize;
        let a = 16.0 / 9.0;
        let end = n.div_ceil(wallpaper_cols(c)) as f32 * (wallpaper_card(c, a)[1] + 10.0) - 10.0;
        assert!((view.0[3] - end + wallpaper_limit(c, n, a) - view.0[3] / 3.0).abs() < 0.001);
    }
    #[test]
    fn mixer_controls_and_zoom_geometry() {
        for size in [MINIMUM, INITIAL, [1800, 1000]] {
            let original = layout(size).unwrap().content;
            let c = sound_content(original);
            assert!((c.0[2] * SOUND_SCALE - original.0[2]).abs() < 0.001);
            let r = mixer_row(c, 3, false, 0, 0.0);
            let v = mixer_volume(r);
            let m = mixer_mute(r);
            assert!(v.0[0] + v.0[2] + 47.0 <= m.0[0]);
            assert!(sound_limit(c, 3, false, 20) > sound_limit(c, 3, false, 1));
            let reset = sound_target(c, SoundHit::ResetBalance, 0.0, 1, false);
            assert!(reset.0[2] >= 56.0);
        }
    }
    #[test]
    fn sound_meter_and_balance_reset_geometry() {
        assert_eq!(meter_count(0), 0);
        assert_eq!(meter_count(50), 10);
        assert_eq!(meter_count(100), 20);
        let c = layout(INITIAL).unwrap().content;
        let slider = sound_target(c, SoundHit::Balance, 0.0, 1, false);
        let reset = sound_target(c, SoundHit::ResetBalance, 0.0, 1, false);
        assert!(slider.0[0] + slider.0[2] < reset.0[0]);
        let left = sound_target(c, SoundHit::TestChannel(false), 0.0, 1, false);
        let right = sound_target(c, SoundHit::TestChannel(true), 0.0, 1, false);
        assert!(left.0[0] + left.0[2] < right.0[0]);
    }
    #[test]
    fn compact_toggle_thumb_stays_inside_track() {
        let mut root = LayerNode::default();
        let r = Rect([0.0, 0.0, 38.0, 22.0]);
        for t in [0.0, 0.5, 1.0] {
            root.children.clear();
            add_toggle_progress(&mut root, r, t, false);
            let track = root.children[0].panel.unwrap();
            let knob = root.children[2].panel.unwrap();
            assert!(
                knob.rect[0] >= track.rect[0]
                    && knob.rect[0] + knob.rect[2] <= track.rect[0] + track.rect[2]
            );
            assert!(knob.rect[2] > knob.rect[3]);
            assert_eq!(track.rect[3], 16.0);
        }
    }
    #[test]
    fn alert_overlay_preserves_anchor_and_blocks_underlying_controls() {
        let c = sound_content(layout(INITIAL).unwrap().content);
        let header = sound_target(c, SoundHit::AlertSound, 0.0, 1, false);
        let r = alert_rect(c, 0.0);
        let item = alert_item(r, 3);
        assert_eq!(r.0[0], header.0[0]);
        assert_eq!(r.0[2], header.0[2]);
        assert_eq!(r.0[1], header.0[1] + header.0[3]);
        assert_eq!(alert_surface(header, 0.0).0, header.0);
        for gap in [0.0, 20.0, ALERT_HEIGHT, ALERT_HEIGHT + 4.0] {
            let expanded = alert_surface(header, gap);
            assert_eq!(expanded.0[0], header.0[0]);
            assert_eq!(expanded.0[1], header.0[1]);
            assert_eq!(expanded.0[2], header.0[2]);
            assert_eq!(expanded.0[3], header.0[3] + gap);
        }
        assert!(item.0[0] >= header.0[0] && item.0[0] + item.0[2] <= header.0[0] + header.0[2]);
        assert!(item.0[1] + item.0[3] <= r.0[1] + r.0[3]);
        let center = |r: Rect| {
            [
                f64::from(r.0[0] + r.0[2] * 0.5),
                f64::from(r.0[1] + r.0[3] * 0.5),
            ]
        };
        let play = sound_target(c, SoundHit::Preview, 0.0, 1, false);
        assert!(contains(alert_surface(header, ALERT_HEIGHT), center(play)));
        assert_eq!(
            alert_overlay_hit(c, 0.0, false, 0.0, 0.0, center(play)),
            None
        );
        assert!(alert_overlay_hit(c, 0.0, true, 1.0, ALERT_HEIGHT, center(play)).is_some());
        assert_eq!(
            alert_overlay_hit(c, 0.0, false, 0.8, ALERT_HEIGHT, center(play)),
            Some(SoundHit::DismissMenu)
        );
        assert_eq!(
            alert_overlay_hit(c, 0.0, true, 1.0, ALERT_HEIGHT, center(item)),
            Some(SoundHit::MenuItem(3))
        );
        assert_eq!(
            alert_overlay_hit(c, 0.0, true, 1.0, ALERT_HEIGHT, center(header)),
            Some(SoundHit::AlertSound)
        );
    }
    #[test]
    fn sidebar_fixed_and_gap_has_no_controls() {
        let a = panels(INITIAL);
        let b = panels([INITIAL[0] + 200, 700]);
        assert_eq!(a[0].0[2], SIDEBAR * UI_SCALE);
        assert_eq!(a[0].0[2], b[0].0[2]);
        assert!((b[1].0[2] - a[1].0[2] - 200.0).abs() < 0.001);
        let l = layout(INITIAL).unwrap();
        let gap_x = (l.sidebar.0[0] + l.sidebar.0[2] + l.content.0[0]) * 0.5;
        assert_eq!(
            hit(INITIAL, Page::General, [gap_x as f64, 110.0], 0.0, ""),
            None
        );
    }
    #[test]
    fn sidebar_blur_stays_inside_left_backing() {
        for size in [INITIAL, MINIMUM, [1800, 800]] {
            let side = layout(size).unwrap().sidebar;
            let edge = (sidebar_backing(side).0[2] * UI_SCALE).floor() as i32;
            let window = window_regions(size);
            let [w, h] = size.map(|v| v as i32);
            // The straight edges reach the surface. The rounded corners stay clipped.
            assert!(
                window
                    .iter()
                    .any(|&[x, y, rw, rh]| { x == 0 && rw == w && y <= h / 2 && h / 2 < y + rh })
            );
            assert!(
                window
                    .iter()
                    .any(|&[x, y, rw, _]| y == 0 && x > 0 && x + rw < w)
            );
            assert!(
                window
                    .iter()
                    .any(|&[x, y, rw, rh]| y + rh == h && x > 0 && x + rw < w)
            );
            let regions = sidebar_blur_regions(size, &window);
            assert!(!regions.is_empty());
            for [x, y, w, h] in &regions {
                assert!(*x >= 0 && *y >= 0 && *w > 0 && *h > 0);
                assert!(x + w <= edge && y + h <= size[1] as i32);
            }
            assert!(regions.iter().any(|r| r[0] == 0 && r[0] + r[2] == edge));
        }
    }
    #[test]
    fn translucent_sidebar_and_opaque_content_have_no_divider() {
        let s = Settings {
            page: Page::General,
            history: vec![Page::General],
            history_index: 0,
            sidebar_scroll: 0.0,
            sidebar_drag: None,
            scroll_motion: Default::default(),
            launcher_scroll: 0.0,
            system_theme_job: None,
            system_theme_status: None,
            theme_motion: None,
            displays: Default::default(),
            display_scroll: 0.0,
            display_menu: None,
            display_motion: Default::default(),
            display_custom: None,
            notification_scroll: 0.0,
            notification_tab: 0,
            notification_app: None,
            notification_index: Default::default(),
            notification_tab_visual: 0.0,
            notification_tab_motion: None,
            notification_menu: Default::default(),
            notification_app_motion: Default::default(),
            notification_query: String::new(),
            notification_search_focused: false,
            query: String::new(),
            search_focused: false,
            account: local_account(),
            hover: None,
            status: None,
            config: crate::config::Config::default(),
            audio: None,
            wallpaper: Default::default(),
            wallpaper_scroll: 0.0,
            wallpaper_output: None,
            crop_drag: None,
            appearance_drag: None,
            glass_drag: None,
            sound_scroll: 0.0,
            sound_input: false,
            tab_visual: 0.0,
            tab_motion: None,
            expanded_apps: Default::default(),
            mixer_motion: Default::default(),
            sound_drag: None,
            alert_animation: Default::default(),
            last_level: 0,
            peak_level: 0,
            peak_until: None,
            drag_device: None,
            drag_sent: None,
            toggle_visual: None,
            sound_tick: None,
        };
        let root = s.scene(INITIAL);
        let bg = root.panel.unwrap();
        assert_eq!(bg.fill, [0.0; 4]);
        assert!(root.mask_to_panel);
        assert_eq!(bg.transition, 0.0);
        let right = root.children[0].panel.unwrap();
        assert_eq!(right.fill, WINDOW_FILL);
        let sidebar = root.children[2].panel.unwrap();
        assert_eq!(
            sidebar.fill,
            [
                SIDEBAR_FILL[0],
                SIDEBAR_FILL[1],
                SIDEBAR_FILL[2],
                SIDEBAR_OPACITY
            ]
        );
        assert!(
            ((sidebar.rect[0] + sidebar.rect[2] - right.rect[0]) * UI_SCALE - 1.5).abs() < 0.001
        );
        assert_eq!(
            right.rect,
            content_backing(INITIAL, layout(INITIAL).unwrap().sidebar).0
        );
        assert_eq!(sidebar.outline_width, 0.0);
        assert_eq!(sidebar.radius, 0.0);
        assert_eq!(
            sidebar.rect,
            sidebar_backing(layout(INITIAL).unwrap().sidebar).0
        );
        assert_eq!(sidebar.rect[0], 0.0);
        assert_eq!(sidebar.rect[1], 0.0);
        assert_eq!(root.children[2].transform.scale, UI_SCALE);
        assert_eq!(root.children[0].transform.scale, UI_SCALE);
        assert_eq!(root.children[2].transform.opacity, 1.0);
        assert_eq!(root.children.len(), 3);
        assert!(root.children[1].panel.is_none());
        assert_eq!(root.transform.opacity, 1.0);
    }
    #[test]
    fn scaled_ui_matches_pointer_and_rendered_geometry() {
        use crate::renderer::hierarchy::CompositeCommand;
        let s = Settings {
            page: Page::General,
            history: vec![Page::General],
            history_index: 0,
            sidebar_scroll: 0.0,
            sidebar_drag: None,
            scroll_motion: Default::default(),
            launcher_scroll: 0.0,
            system_theme_job: None,
            system_theme_status: None,
            theme_motion: None,
            displays: Default::default(),
            display_scroll: 0.0,
            display_menu: None,
            display_motion: Default::default(),
            display_custom: None,
            notification_scroll: 0.0,
            notification_tab: 0,
            notification_app: None,
            notification_index: Default::default(),
            notification_tab_visual: 0.0,
            notification_tab_motion: None,
            notification_menu: Default::default(),
            notification_app_motion: Default::default(),
            notification_query: String::new(),
            notification_search_focused: false,
            query: String::new(),
            search_focused: false,
            account: local_account(),
            hover: None,
            status: None,
            config: crate::config::Config::default(),
            audio: None,
            wallpaper: Default::default(),
            wallpaper_scroll: 0.0,
            wallpaper_output: None,
            crop_drag: None,
            appearance_drag: None,
            glass_drag: None,
            sound_scroll: 0.0,
            sound_input: false,
            tab_visual: 0.0,
            tab_motion: None,
            expanded_apps: Default::default(),
            mixer_motion: Default::default(),
            sound_drag: None,
            alert_animation: Default::default(),
            last_level: 0,
            peak_level: 0,
            peak_until: None,
            drag_device: None,
            drag_sent: None,
            toggle_visual: None,
            sound_tick: None,
        };
        let l = layout(INITIAL).unwrap();
        let (r, page) = category_rows(l.sidebar, 0.0, "")[0];
        let [x, y, w, h] = r.0;
        let physical = [
            f64::from((x + w * 0.5) * UI_SCALE),
            f64::from((y + h * 0.5) * UI_SCALE),
        ];
        assert_eq!(s.active_hit(INITIAL, physical), Some(Hit::Category(page)));
        let commands =
            s.scene(INITIAL)
                .composition(Rect([0.0, 0.0, INITIAL[0] as f32, INITIAL[1] as f32]));
        assert!(commands.iter().any(|c|matches!(c,CompositeCommand::Text(label,_) if label.text=="Wi-Fi" && (label.font_size-15.0*UI_SCALE).abs()<0.001)));
        assert!(commands.iter().any(|c|matches!(c,CompositeCommand::Icon(icon,_) if icon.name==Page::Wifi.icon() && (icon.rect.0[2]-24.75*UI_SCALE).abs()<0.001)));
    }
    #[test]
    fn liquid_header_controls_have_theme_specific_edges() {
        let l = layout(INITIAL).unwrap();
        let rect = search_rect(l.sidebar);
        let light =
            liquid_control_appearance(search_glass_surface(rect, false, 0, true), 0.0, true);
        let dark = liquid_control_appearance(search_glass_surface(rect, false, 0, true), 1.0, true);
        assert_eq!(light[0].panel.unwrap().fill[3], 0.024);
        assert_eq!(light[0].panel.unwrap().shadow_softness, 9.0);
        assert_eq!(dark[0].panel.unwrap().fill[3], 0.012);
        assert_eq!(dark[1].panel.unwrap().outline, [1.0, 1.0, 1.0, 0.07]);
        assert_eq!(dark[1].panel.unwrap().outline_width, 1.0);
        assert_eq!(light[1].panel.unwrap().outline_width, 0.0);
        assert_eq!(dark[1].panel.unwrap().fill, light[1].panel.unwrap().fill);
        let focused =
            liquid_control_appearance(search_glass_surface(rect, true, 0, true), 1.0, true);
        assert_eq!(focused[1].panel.unwrap().outline, ACCENT);
        let frosted = liquid_control_appearance(nav_surface(rect, 0, false), 1.0, false);
        assert_eq!(frosted[0].panel.unwrap().fill[3], 0.022);
        assert_eq!(frosted[1].panel.unwrap().outline, [0.0, 0.0, 0.0, 0.12]);
    }
    #[test]
    fn navigation_capsule_has_independent_shadow_and_glass_material() {
        let l = layout(INITIAL).unwrap();
        let r = nav_rect(l.content, false);
        let rect = Rect([r.0[0], r.0[1], 60.0, 32.0]);
        let nodes = nav_surface(rect, 0, false);
        let shadow = nodes[0].panel.unwrap();
        let capsule = nodes[1].panel.unwrap();
        assert_eq!(shadow.shadow_softness, 12.0);
        assert_eq!(shadow.fill[3], 0.022);
        assert_eq!(capsule.rect, rect.0);
        assert_eq!(capsule.outline, [0.0, 0.0, 0.0, 0.12]);
        assert_eq!(capsule.outline_width, 0.7);
        assert_eq!(capsule.glass, 0.35);
        let liquid = nav_surface(rect, 0, true)[1].panel.unwrap();
        assert_eq!(liquid.glass, 0.88);
        assert!(liquid.fill[3] < capsule.fill[3]);
        assert_eq!(liquid.outline, [0.0; 4]);
        assert_eq!(liquid.outline_width, 0.0);
        assert!(nav_surface(rect, 100, true)[1].panel.unwrap().fill[3] <= 0.20);
        let focused_liquid = search_glass_surface(rect, true, 75, true)[1].panel.unwrap();
        assert_eq!(focused_liquid.outline, ACCENT);
        assert_eq!(focused_liquid.outline_width, 1.0);
        assert_eq!(capsule.fill[3], 0.20);
        assert!((nav_surface(rect, 100, false)[1].panel.unwrap().fill[3] - 0.72).abs() < 0.00001);
        assert_eq!(shadow.glass, 0.0);
        let search = search_rect(l.sidebar);
        for focused in [false, true] {
            let field = search_glass_surface(search, focused, 0, false)[1]
                .panel
                .unwrap();
            assert_eq!(field.rect, search.0);
            assert_eq!(field.glass, capsule.glass);
            assert_eq!(field.fill, capsule.fill);
            assert_eq!(
                field.outline,
                if focused { ACCENT } else { capsule.outline }
            );
            assert_eq!(field.radius, search.0[3] * 0.5);
        }
        let forward = nav_rect(l.content, true);
        let back_hover = nav_hover(rect, r);
        let forward_hover = nav_hover(rect, forward);
        assert_eq!(back_hover.clip, Some(r));
        assert_eq!(forward_hover.clip, Some(forward));
        assert_eq!(
            back_hover.panel.unwrap().rect,
            forward_hover.panel.unwrap().rect
        );
        assert_eq!(back_hover.panel.unwrap().transition, 0.0);
        let left = nav_arrow(r, false, true).icon.unwrap();
        let right = nav_arrow(forward, true, false).icon.unwrap();
        assert_eq!(left.rect.0[1], right.rect.0[1]);
        // Fractional layout coordinates accumulate f32 rounding when subtracted.
        let spacing = right.rect.0[0] - left.rect.0[0];
        assert!((spacing - 30.0).abs() < 0.001, "arrow spacing: {spacing}");
        assert_eq!(left.rect.0[0] + 8.0, r.0[0] + 15.0);
        assert_eq!(left.rect.0[1] + 8.0, r.0[1] + 16.0);
        let divider = nav_divider(rect).panel.unwrap();
        assert_eq!(divider.rect[0] + 0.5, rect.0[0] + 30.0);
        assert_eq!(divider.rect[1] + 8.0, rect.0[1] + 16.0);
    }
    #[test]
    fn hit_targets_follow_layout() {
        let size = MINIMUM;
        let l = layout(size).unwrap();
        let [x, y, _, _] = category_rows(l.sidebar, 0.0, "")[1].0.0;
        assert_eq!(
            hit(
                size,
                Page::General,
                [(x + 3.0) as f64, (y + 3.0) as f64],
                0.0,
                ""
            ),
            Some(Hit::Category(Page::Bluetooth))
        );
        let [x, y, _, _] = config_rect(l.content).0;
        assert_eq!(
            hit(
                size,
                Page::General,
                [(x + 2.0) as f64, (y + 2.0) as f64],
                0.0,
                ""
            ),
            Some(Hit::OpenConfig)
        );
        assert_eq!(
            hit(
                size,
                Page::Appearance,
                [(x + 2.0) as f64, (y + 2.0) as f64],
                0.0,
                ""
            ),
            None
        );
    }
    #[test]
    fn groups_have_bounded_width_and_buttons_match() {
        let l = layout([1800, 800]).unwrap();
        assert_eq!(group_rect(l.content, 59.0, 2).0[2], MAX_GROUP_WIDTH);
        for (up, expected) in [(false, Hit::PositionDown), (true, Hit::PositionUp)] {
            let [x, y, _, _] = position_rect(l.content, up).0;
            assert_eq!(
                hit(
                    [1800, 800],
                    Page::Launcher,
                    [(x + 5.0) as f64, (y + 5.0) as f64],
                    0.0,
                    ""
                ),
                Some(expected)
            );
        }
        assert_eq!(CORNER_RADIUS, 16.0);
        assert_eq!(sidebar_backing(l.sidebar).0[0], 0.0);
    }
    #[test]
    fn transparency_toggle_hit_and_removed_close() {
        let size = MINIMUM;
        let l = layout(size).unwrap();
        let [x, y, _, _] = toggle_rect(transparency_row(l.content)).0;
        assert_eq!(
            hit(
                size,
                Page::Launcher,
                [(x + 4.0) as f64, (y + 4.0) as f64],
                0.0,
                ""
            ),
            Some(Hit::ReduceTransparency)
        );
        assert_ne!(
            hit(
                size,
                Page::Appearance,
                [(x + 4.0) as f64, (y + 4.0) as f64],
                0.0,
                ""
            ),
            Some(Hit::ReduceTransparency)
        );
        assert_eq!(
            hit(
                size,
                Page::General,
                [
                    (l.sidebar.0[0] + 24.0) as f64,
                    (l.sidebar.0[1] + 24.0) as f64
                ],
                0.0,
                ""
            ),
            Some(Hit::Search)
        );
    }
    #[test]
    fn sidebar_scroll_exposes_last_category() {
        let size = MINIMUM;
        let l = layout(size).unwrap();
        let limit = scroll_limit(l.sidebar, "");
        assert!(limit > 0.0);
        assert!(
            !category_rows(l.sidebar, 0.0, "")
                .iter()
                .any(|(_, p)| *p == Page::About)
        );
        let (r, page) = category_rows(l.sidebar, limit, "").last().copied().unwrap();
        assert_eq!(page, Page::About);
        let [x, y, _, _] = r.0;
        assert_eq!(
            hit(
                size,
                Page::General,
                [(x + 3.0) as f64, (y + 3.0) as f64],
                limit,
                ""
            ),
            Some(Hit::Category(Page::About))
        );
        let [vx, vy, _, _] = sidebar_scroll_clip(l.sidebar).0;
        assert_eq!(
            hit(
                size,
                Page::General,
                [(vx + 3.0) as f64, (vy - 1.0) as f64],
                limit,
                ""
            ),
            None
        );
    }
    #[test]
    fn search_placeholder_and_input_share_geometry() {
        let l = layout(INITIAL).unwrap();
        let rect = search_rect(l.sidebar);
        let empty = search_label(rect, "", false).label.unwrap();
        let focused = search_label(rect, "", true).label.unwrap();
        let typed = search_label(rect, "Launcher", true).label.unwrap();
        assert_eq!(empty.rect, focused.rect);
        assert_eq!(empty.rect, typed.rect);
        assert_eq!(empty.font_size, typed.font_size);
        assert_eq!(empty.text, "Search");
        assert!(focused.text.is_empty());
        assert_eq!(typed.text, "Launcher");
        assert_eq!(focused.input_caret, Some(true));
        assert_eq!(Page::Launcher.title(), "Launcher");
        assert_eq!(filtered_pages("launcher"), vec![Page::Launcher]);
    }
    #[test]
    fn sidebar_search_filters_rows_and_resets_scroll() {
        let mut s = Settings::default();
        s.sidebar_scroll = 100.0;
        s.edit_search("app", false, false);
        assert_eq!(filtered_pages(&s.query), vec![Page::Appearance]);
        assert_eq!(s.sidebar_scroll, 0.0);
        s.submit_search(INITIAL);
        assert_eq!(s.page, Page::Appearance);
        s.edit_search("", false, true);
        assert_eq!(filtered_pages(&s.query).len(), PAGES.len());
    }
    #[test]
    fn navigation_history_branches_after_back() {
        let mut s = Settings {
            page: Page::General,
            history: vec![Page::General],
            history_index: 0,
            sidebar_scroll: 0.0,
            sidebar_drag: None,
            scroll_motion: Default::default(),
            launcher_scroll: 0.0,
            system_theme_job: None,
            system_theme_status: None,
            theme_motion: None,
            displays: Default::default(),
            display_scroll: 0.0,
            display_menu: None,
            display_motion: Default::default(),
            display_custom: None,
            notification_scroll: 0.0,
            notification_tab: 0,
            notification_app: None,
            notification_index: Default::default(),
            notification_tab_visual: 0.0,
            notification_tab_motion: None,
            notification_menu: Default::default(),
            notification_app_motion: Default::default(),
            notification_query: String::new(),
            notification_search_focused: false,
            query: String::new(),
            search_focused: false,
            account: local_account(),
            hover: None,
            status: None,
            config: crate::config::Config::default(),
            audio: None,
            wallpaper: Default::default(),
            wallpaper_scroll: 0.0,
            wallpaper_output: None,
            crop_drag: None,
            appearance_drag: None,
            glass_drag: None,
            sound_scroll: 0.0,
            sound_input: false,
            tab_visual: 0.0,
            tab_motion: None,
            expanded_apps: Default::default(),
            mixer_motion: Default::default(),
            sound_drag: None,
            alert_animation: Default::default(),
            last_level: 0,
            peak_level: 0,
            peak_until: None,
            drag_device: None,
            drag_sent: None,
            toggle_visual: None,
            sound_tick: None,
        };
        assert!(!s.can_back() && !s.can_forward());
        assert!(!s.history_navigation(false, INITIAL));
        assert!(!s.history_navigation(true, INITIAL));
        s.select(Page::Appearance);
        s.select(Page::Language);
        assert!(s.history_navigation(false, INITIAL));
        assert_eq!(s.page, Page::Appearance);
        assert!(s.can_forward());
        assert!(s.history_navigation(true, INITIAL));
        assert_eq!(s.page, Page::Language);
        assert!(!s.history_navigation(true, INITIAL));
        assert!(s.history_navigation(false, INITIAL));
        s.select(Page::About);
        assert!(!s.can_forward());
        assert!(!s.history_navigation(true, INITIAL));
        assert!(s.history_navigation(false, INITIAL));
        assert_eq!(s.page, Page::Appearance);
    }
}

#[cfg(test)]
mod wallpaper_monitor_tests {
    use super::*;
    #[test]
    fn preview_tracks_display_aspect() {
        for size in [MINIMUM, INITIAL, [1800, 1000]] {
            let c = layout(size).unwrap().content;
            for output in [[3440, 1440], [1920, 1080], [2560, 1600], [1080, 1920]] {
                let a = wallpaper_aspect(Some(output));
                let p = wallpaper_preview(c, a);
                assert!((p.0[2] / p.0[3] - a).abs() < 0.0001);
                assert!(p.0[2] <= 210.0 && p.0[3] <= 112.01);
                assert!(wallpaper_add(c, a).0[0] > p.0[0] + p.0[2]);
            }
        }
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
                let [x, y, w, h] = alert_item(rect, i).0;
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
#[cfg(test)]
mod desktop_theme_tests {
    use super::*;
    #[test]
    fn system_scheme_values() {
        assert_eq!(desktop_color_scheme(true), "prefer-dark");
        assert_eq!(desktop_color_scheme(false), "prefer-light");
    }
    #[test]
    fn launcher_controls_follow_scroll() {
        let c = Rect([0.0, 0.0, 600.0, 400.0]);
        for scroll in [0.0, 60.0, 100.0] {
            let r = appearance_opacity_rect(launcher_scrolled(c, scroll)).0;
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

#[cfg(test)]
mod settings_structure_tests {
    use super::*;
    #[test]
    fn groups_and_search_follow_the_same_order() {
        assert_eq!(CATEGORY_GROUP_STARTS, [4, 7, 10, 13]);
        assert_eq!(
            PAGES[4..7],
            [Page::Appearance, Page::Displays, Page::Wallpaper]
        );
        assert_eq!(
            PAGES[10..13],
            [Page::Sound, Page::Notifications, Page::Focus]
        );
        assert_eq!(filtered_pages(""), PAGES.to_vec());
        for i in CATEGORY_GROUP_STARTS {
            assert!(
                (category_top(i)
                    - category_top(i - 1)
                    - CATEGORY_H
                    - CATEGORY_GAP
                    - CATEGORY_GROUP_GAP)
                    .abs()
                    < 0.001
            );
        }
    }
    #[test]
    fn theme_previews_and_general_links_are_clickable() {
        let l = layout(INITIAL).unwrap();
        for dark in [false, true] {
            let [x, y, w, h] = theme_choice_rect(l.content, dark).0;
            assert_eq!(
                hit(
                    INITIAL,
                    Page::Appearance,
                    [(x + w * 0.5) as f64, (y + h * 0.5) as f64],
                    0.0,
                    ""
                ),
                Some(Hit::ThemeChoice(dark))
            );
        }
        for (i, page) in GENERAL_LINKS.into_iter().enumerate() {
            let [x, y, w, h] = general_link(l.content, i).0;
            assert_eq!(
                hit(
                    INITIAL,
                    Page::General,
                    [(x + w * 0.5) as f64, (y + h * 0.5) as f64],
                    0.0,
                    ""
                ),
                Some(Hit::Category(page))
            );
        }
    }
}

#[cfg(test)]
mod liquid_glass_settings_tests {
    use super::*;
    #[test]
    fn scroll_passes_under_search_without_stealing_clicks() {
        let l = layout(MINIMUM).unwrap();
        let scroll = sidebar_view(l.sidebar).0[1] - search_rect(l.sidebar).0[1];
        let r = category_rows(l.sidebar, scroll, "")[0].0;
        assert!(r.intersect(search_rect(l.sidebar)).is_some());
        let [x, y, w, h] = search_rect(l.sidebar).0;
        assert_eq!(
            hit(
                MINIMUM,
                Page::General,
                [(x + w * 0.5) as f64, (y + h * 0.5) as f64],
                scroll,
                ""
            ),
            Some(Hit::Search)
        );
        for liquid in [false, true] {
            let [x, y, w, h] = glass_material_rect(l.content, liquid).0;
            assert!(w > 100.0);
            assert!(y + h < glass_preview_rect(l.content).0[1]);
            assert_eq!(
                hit(
                    MINIMUM,
                    Page::Appearance,
                    [(x + w * 0.5) as f64, (y + h * 0.5) as f64],
                    0.0,
                    ""
                ),
                Some(Hit::GlassMaterial(liquid))
            );
        }
        let [x, y, w, h] = glass_density_rect(l.content).0;
        assert_eq!(
            hit(
                MINIMUM,
                Page::Appearance,
                [(x + w * 0.5) as f64, (y + h * 0.5) as f64],
                0.0,
                ""
            ),
            Some(Hit::GlassDensity)
        );
        assert_eq!(glass_density_at(l.content, [x as f64, y as f64]), 0);
        assert_eq!(glass_density_at(l.content, [(x + w) as f64, y as f64]), 100);
    }
}

#[cfg(test)]
mod sidebar_drag_tests {
    use super::*;
    #[test]
    fn thumb_drag_preserves_grab_and_reaches_both_ends() {
        for size in [MINIMUM, INITIAL, [1800, 800]] {
            let l = layout(size).unwrap();
            let limit = scroll_limit(l.sidebar, "");
            if let Some(bar) = sidebar_scrollbar(l.sidebar, limit * 0.4, "") {
                let y = bar.thumb.0[1] + bar.thumb.0[3] * 0.31;
                let grab = bar.grab_offset(y);
                assert!((bar.scroll_at(y, grab) - limit * 0.4).abs() < 0.001);
                assert_eq!(bar.scroll_at(bar.track.0[1] - 20.0, grab), 0.0);
                assert_eq!(
                    bar.scroll_at(bar.track.0[1] + bar.track.0[3] + 20.0, grab),
                    limit
                );
                let x = bar.thumb.0[0] + 1.0;
                assert_eq!(
                    hit(size, Page::General, [x as f64, y as f64], limit * 0.4, ""),
                    Some(Hit::SidebarScrollbar)
                );
                assert_eq!(
                    sidebar_scrollbar(l.sidebar, 0.0, "__no_matching_page__").is_none(),
                    true
                );
            }
        }
    }
}

#[cfg(test)]
mod search_mask_tests {
    use super::*;
    #[test]
    fn search_source_is_masked_and_normal_rows_are_below_search() {
        let l = layout(MINIMUM).unwrap();
        let search = search_rect(l.sidebar);
        let view = sidebar_hit_view(l.sidebar);
        assert_eq!(view.0[1], search.0[1] + search.0[3]);
        let node =
            sidebar_search_view(search, sidebar_scroll_clip(l.sidebar), LayerNode::default());
        assert!(node.mask_to_panel);
        let mask = node.panel.unwrap();
        assert_eq!(mask.rect, search.0);
        assert_eq!(mask.radius, search.0[3] * 0.5);
        assert_eq!(mask.fill, [0.0; 4]);
        assert_eq!(node.children.len(), 1);
        assert!(node.mask_extend_below);
        assert_eq!(node.fade_top, 0.0);
        let plan = node.composition(Rect([0.0, 0.0, 1000.0, 1000.0]));
        use crate::renderer::hierarchy::CompositeCommand;
        assert!(matches!(
            plan.first(),
            Some(CompositeCommand::Begin {
                mask: Some(_),
                mask_extend_below: true,
                ..
            })
        ));
        assert!(matches!(plan.last(), Some(CompositeCommand::End)));
    }
}
