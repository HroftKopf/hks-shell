//! Window state, categories and shared geometry. Page modules own their controls and content.

mod appearance;
mod controls;
mod displays;
mod general;
mod input;
mod launcher;
mod navigation;
mod notifications;
mod scene;
mod scroll;
mod sidebar;
mod sound;
#[cfg(test)]
mod tests;
mod wallpaper;

use crate::renderer::hierarchy::Rect;
use crate::renderer::layout::horizontal_split;
use notifications::{AppDisclosure, NotificationMenu};
pub use scene::{sidebar_blur_regions, window_regions};
use sidebar::local_account;
use sound::SoundHit;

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
enum Page {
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
/// Shared settings state. Page-specific behavior lives in the corresponding modules.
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
    glass_job: Option<std::thread::JoinHandle<String>>,
    glass_status: Option<String>,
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
    config_opener: Option<crate::launch::Pending>,
    config: crate::config::Config,
    audio: Option<crate::audio::Audio>,
    wallpaper: crate::wallpaper::Wallpaper,
    wallpaper_scroll: f32,
    wallpaper_output: Option<[u32; 2]>,
    crop_drag: Option<(Hit, [f64; 2])>,
    launcher_opacity_drag: Option<u32>,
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
        Self::new(local_account(), crate::config::Config::load())
    }
}

impl Settings {
    fn new(account: String, config: crate::config::Config) -> Self {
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
            glass_job: None,
            glass_status: None,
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
            account,
            hover: None,
            status: None,
            config_opener: None,
            config,
            audio: None,
            wallpaper: Default::default(),
            wallpaper_scroll: 0.0,
            wallpaper_output: None,
            crop_drag: None,
            launcher_opacity_drag: None,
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
#[cfg(test)]
fn panels(size: [u32; 2]) -> Vec<Rect> {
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
fn contains(rect: Rect, p: [f64; 2]) -> bool {
    let [x, y, w, h] = rect.0;
    let [px, py] = p.map(|v| v as f32);
    px >= x && px < x + w && py >= y && py < y + h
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
