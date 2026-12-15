//! Scroll routing and per-page smooth scrolling.

use super::controls::page_view;
use super::launcher::{launcher_limit, launcher_view};
use super::sidebar::{scroll_limit, sidebar_scroll_clip, sidebar_scrollbar};
use super::sound::{sound_content, sound_point, sound_view};
use super::wallpaper::{crop_image_rect, wallpaper_aspect, wallpaper_limit, wallpaper_view};
use super::{Page, SOUND_SCALE, Settings, UI_SCALE, contains, design_point, layout};

impl Settings {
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
            || self.launcher_opacity_drag.is_some()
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
        if self.page == Page::Displays && contains(page_view(l.content), design_point(p)) {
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
}
