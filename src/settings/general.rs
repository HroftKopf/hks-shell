//! Configuration links, language, accessibility and system information.

use super::controls::{add_group, group_row, label};
use super::{Hit, Page, SECONDARY, Settings, group_rect};
use crate::renderer::hierarchy::{LayerNode, Rect};

pub(super) fn config_rect(content: Rect) -> Rect {
    group_rect(content, 59.0, 1)
}
pub(super) const GENERAL_LINKS: [Page; 3] = [Page::About, Page::Language, Page::Accessibility];
pub(super) fn general_link(c: Rect, i: usize) -> Rect {
    group_row(c, 131.0, i, 0.0)
}

impl Settings {
    pub(super) fn open_config(&mut self) {
        let Some(path) = crate::config::path() else {
            self.status = Some("Configuration path is unavailable.".into());
            return;
        };
        if !path.is_file() {
            self.status = Some("No configuration file yet; built-in defaults are active.".into());
            return;
        }
        match crate::launch::open(&path) {
            Ok(pending) => {
                self.config_opener = Some(pending);
                self.status = Some("Opening configuration…".into());
            }
            Err(err) => self.status = Some(format!("Could not open configuration: {err}")),
        }
    }

    pub(crate) fn opening_config(&self) -> bool {
        self.config_opener.is_some()
    }

    pub(crate) fn poll_config_opener(&mut self) -> bool {
        let Some(result) = self
            .config_opener
            .as_mut()
            .and_then(|pending| pending.poll())
        else {
            return false;
        };
        self.config_opener = None;
        self.status = Some(
            match result {
                Ok(()) => "Sent the configuration file to xdg-open.",
                Err(message) => message,
            }
            .into(),
        );
        true
    }

    pub(super) fn general_scene(&self, content: &mut LayerNode, area: Rect) {
        let [_, y, _, _] = area.0;
        let [group_x, _, group_w, _] = group_rect(area, 59.0, 1).0;
        add_group(
            content,
            area,
            59.0,
            "Configuration",
            &[("Configuration file", "Open ›")],
            true,
            self.hover == Some(Hit::OpenConfig),
        );
        add_group(
            content,
            area,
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

    pub(super) fn language_scene(&self, content: &mut LayerNode, area: Rect) {
        let [_, y, _, _] = area.0;
        let [group_x, _, group_w, _] = group_rect(area, 59.0, 1).0;
        add_group(
            content,
            area,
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

    pub(super) fn about_scene(&self, content: &mut LayerNode, area: Rect) {
        let [_, y, _, _] = area.0;
        let [group_x, _, group_w, _] = group_rect(area, 59.0, 1).0;
        add_group(
            content,
            area,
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

    pub(super) fn accessibility_scene(&self, content: &mut LayerNode, area: Rect) {
        let [_, y, _, _] = area.0;
        let [group_x, _, group_w, _] = group_rect(area, 59.0, 1).0;
        let reduced = self.config.glass.reduce_transparency;
        add_group(
            content,
            area,
            59.0,
            "Display",
            &[("Reduce transparency", if reduced { "On" } else { "Off" })],
            false,
            false,
        );
        content.children.push(label([group_x+4.0,y+135.0,group_w-8.0,44.0],"Launcher transparency is managed in Launcher. More accessibility controls are not implemented yet.",12.0,SECONDARY));
    }
}
