//! Route menu keys, pointer events and actions to the active settings page.

use super::appearance::{
    glass_density_at, glass_density_rect, glass_material_rect, theme_choice_rect,
};
use super::controls::{group_row, toggle_rect};
use super::general::{GENERAL_LINKS, config_rect, general_link};
use super::launcher::{launcher_hit, launcher_opacity_at, launcher_scrolled, launcher_view};
use super::sidebar::{
    category_rows, clear_rect, nav_rect, scroll_limit, search_rect, sidebar_hit_view,
    sidebar_scrollbar,
};
use super::sound::{SoundHit, sound_content, sound_point};
use super::wallpaper::{
    crop_controls, crop_image_rect, wallpaper_add, wallpaper_aspect, wallpaper_rows, wallpaper_view,
};
use super::{Hit, Page, Settings, contains, design_point, layout};

pub(super) fn hit(
    size: [u32; 2],
    page: Page,
    p: [f64; 2],
    scroll: f32,
    query: &str,
) -> Option<Hit> {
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
    if page == Page::Focus && contains(toggle_rect(group_row(l.content, 59.0, 0, 0.0)), p) {
        return Some(Hit::NotificationFlag(0));
    }
    if page == Page::Launcher
        && let Some(h) = launcher_hit(l.content, p, 0.0)
    {
        return Some(h);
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
    pub fn close_menus(&mut self) -> bool {
        let display = self.display_motion.open;
        if display {
            self.close_display_menu();
        }
        let alert = self.alert_animation.open;
        if alert {
            self.set_alert_open(false);
        }
        let notification = self.notification_menu.animation.open;
        if notification {
            self.notification_menu.set_open(false);
            self.hover = None;
        }
        alert || notification || display
    }
    pub fn menu_key(&mut self, size: [u32; 2], key: u32) -> bool {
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
        self.alert_menu_key(size, key)
    }

    pub(super) fn active_hit(&self, size: [u32; 2], p: [f64; 2]) -> Option<Hit> {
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
        if self.page == Page::Displays
            && let Some(l) = layout(size)
            && let Some(h) = self.display_hit(l.content, design_point(p))
        {
            return Some(h);
        }
        if self.page == Page::Notifications
            && let Some(l) = layout(size)
            && let Some(h) = self.notification_hit(l.content, design_point(p))
        {
            return Some(h);
        }
        if self.page == Page::Wallpaper
            && let Some(l) = layout(size)
        {
            let p = design_point(p);
            if !self.wallpaper.busy()
                && contains(
                    wallpaper_add(l.content, wallpaper_aspect(self.wallpaper_output)),
                    p,
                )
            {
                return Some(Hit::WallpaperAdd);
            }
            if !self.wallpaper.busy()
                && contains(wallpaper_view(l.content), p)
                && let Some((i, _)) = wallpaper_rows(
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
        if self.page == Page::Sound
            && let Some(l) = layout(size)
            && let Some(h) = self.sound_hit(sound_content(l.content), sound_point(p))
        {
            return Some(Hit::Audio(h));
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
            Hit::GlassMaterial(_) => !self.glass_pending(),
            Hit::Back => self.can_back(),
            Hit::Forward => self.can_forward(),
            Hit::PositionDown => self.config.position_percent() > 20,
            Hit::PositionUp => self.config.position_percent() < 60,
            Hit::LauncherOpacity => !self.config.glass.reduce_transparency,
            _ => true,
        })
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
            if let (Some(p), Some(l)) = (p, layout(size))
                && let Some(bar) = sidebar_scrollbar(l.sidebar, self.sidebar_scroll, &self.query)
            {
                let y = design_point(p)[1] as f32;
                let old = self.sidebar_scroll;
                self.sidebar_scroll = bar.scroll_at(y, grab);
                self.hover = Some(Hit::SidebarScrollbar);
                return old != self.sidebar_scroll;
            }
            self.sidebar_drag = None;
            self.hover = None;
            return true;
        }
        if let Some(old) = self.launcher_opacity_drag {
            if let (Some(p), Some(l)) = (p, layout(size)) {
                let v = launcher_opacity_at(
                    launcher_scrolled(l.content, self.launcher_scroll),
                    design_point(p),
                );
                self.launcher_opacity_drag = Some(v);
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
}

impl Settings {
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
                if let Some(l) = layout(size)
                    && let Some(bar) =
                        sidebar_scrollbar(l.sidebar, self.sidebar_scroll, &self.query)
                {
                    let y = design_point(p)[1] as f32;
                    let grab = bar.grab_offset(y);
                    self.sidebar_scroll = bar.scroll_at(y, grab);
                    self.sidebar_drag = Some(grab);
                    self.hover = Some(Hit::SidebarScrollbar);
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
            Some(Hit::GlassMaterial(liquid)) => self.change_material(liquid),
            Some(Hit::GlassDensity) => {
                if let Some(l) = layout(size) {
                    let value = glass_density_at(l.content, design_point(p));
                    self.save_glass_level(value);
                    self.glass_drag = Some((value, std::time::Instant::now()));
                }
            }
            Some(Hit::LauncherOpacity) => {
                if let Some(l) = layout(size) {
                    self.launcher_opacity_drag = Some(launcher_opacity_at(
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
            Some(Hit::NotificationPosition) => self.toggle_notification_menu(size, 0),
            Some(Hit::NotificationDuration) => self.toggle_notification_menu(size, 1),
            Some(Hit::NotificationCount) => self.toggle_notification_menu(size, 2),
            Some(Hit::NotificationMenuItem(i)) => self.select_notification_item(i),
            Some(Hit::NotificationMenuDismiss) => {
                self.notification_menu.set_open(false);
                self.hover = None;
            }
            Some(Hit::NotificationTab(tab)) => self.change_notification_tab(tab),
            Some(Hit::NotificationSearch) => {}
            Some(Hit::NotificationSearchClear) => self.edit_search("", false, true),
            Some(Hit::NotificationApp(i)) => self.toggle_notification_app(i),
            Some(Hit::NotificationAppFlag(index, i)) => self.toggle_app_permission(index, i),
            Some(Hit::NotificationClear) => {
                self.status = Some(match self.notification_index.clear() {
                    Ok(()) => "Clear requested. The notification daemon must be running.".into(),
                    Err(e) => e,
                });
            }
            Some(Hit::NotificationTest) => self.send_test_notification(),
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
        if let Some(value) = self.launcher_opacity_drag.take() {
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
        self.release_sound_drag()
    }
}
