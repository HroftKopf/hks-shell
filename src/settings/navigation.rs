//! Page history, search and keyboard navigation.

use super::sidebar::{filtered_pages, filtered_top, scroll_limit, sidebar_view};
use super::{CATEGORY_H, HISTORY_MAX, Hit, Page, Settings, layout};

impl Settings {
    pub(super) fn can_back(&self) -> bool {
        self.history_index > 0
    }
    pub(super) fn can_forward(&self) -> bool {
        self.history_index + 1 < self.history.len()
    }

    fn show_page(&mut self, page: Page) {
        if self.page == Page::Displays && page != Page::Displays {
            self.displays.decide(false);
        }
        self.page = page;
        self.sidebar_drag = None;
        self.launcher_opacity_drag = None;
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
        } else if let Some(audio) = self.audio.as_mut()
            && audio.measuring
        {
            audio.stop_meter();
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
    pub(super) fn select(&mut self, page: Page) {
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
            || self.launcher_opacity_drag.is_some()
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
}
