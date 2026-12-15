//! Assemble the page, sidebar and background in their original paint order.

use super::appearance::theme_preview;
use super::controls::{label, plate};
use super::sidebar::{
    liquid_control_appearance, nav_arrow, nav_divider, nav_hover, nav_rect, nav_surface,
    sidebar_backing,
};
use super::sound::sound_content;
use super::{
    BACKING_OVERLAP, CORNER_RADIUS, FG, Hit, Page, SECONDARY, SIDEBAR_OPACITY, SOUND_SCALE,
    Settings, UI_SCALE, WINDOW_FILL, group_rect, layout,
};
use crate::renderer::hierarchy::{LayerNode, Rect};

pub(super) fn content_backing(size: [u32; 2], side: Rect) -> Rect {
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

impl Settings {
    pub fn scene(&self, size: [u32; 2]) -> LayerNode {
        let Some(l) = layout(size) else {
            return LayerNode::default();
        };
        let phase = self.theme_phase(std::time::Instant::now());
        let liquid = self.config.glass.liquid_glass_enabled;
        let sidebar = self.sidebar_scene(l.sidebar, phase, liquid);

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
            Page::General => self.general_scene(&mut content, l.content),
            Page::Launcher => self.launcher_scene(&mut content, l.content),
            Page::Appearance => self.appearance_scene(&mut content, l.content),
            Page::Displays => self.display_scene(&mut content, l.content),
            Page::Notifications => self.notification_scene(&mut content, l.content),
            Page::Focus => self.focus_scene(&mut content, l.content),
            Page::Wallpaper => self.wallpaper_scene(&mut content, l.content),
            Page::Sound => {
                let mut sound = LayerNode::default();
                self.sound_scene(&mut sound, sound_content(l.content));
                sound.transform.scale = SOUND_SCALE;
                content.children.push(sound);
            }
            Page::Language => self.language_scene(&mut content, l.content),
            Page::About => self.about_scene(&mut content, l.content),
            Page::Accessibility => self.accessibility_scene(&mut content, l.content),
            page => {
                let message = match page {
                    Page::Wifi | Page::Bluetooth | Page::Network => {
                        "Network integration is not implemented yet."
                    }
                    Page::Battery => "Power management integration is not implemented yet.",
                    Page::DesktopDock | Page::MenuBar => {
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
