//! Wallpaper gallery, display preview and cropping.

use super::controls::{
    ButtonStyle, add_button, add_slider, add_toggle, plate, row_label, toggle_rect,
};
use super::{
    ACCENT, ACCENT_TEXT, FG, GROUP_FILL, Hit, SECONDARY, Settings, UI_SCALE, group_rect,
    padded_scroll_limit,
};
#[cfg(test)]
use super::{INITIAL, MINIMUM, layout};
use crate::renderer::hierarchy::{LayerNode, Rect, SceneIcon};

pub(super) fn wallpaper_aspect(output: Option<[u32; 2]>) -> f32 {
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
pub(super) fn wallpaper_add(c: Rect, aspect: f32) -> Rect {
    let [x, y, w, h] = wallpaper_header(c).0;
    let preview = wallpaper_preview(c, aspect);
    let tx = preview.0[0] + preview.0[2] + 16.0;
    Rect([tx, y + h - 36.0, (x + w - tx).clamp(1.0, 110.0), 26.0])
}
fn wallpaper_spaces(c: Rect) -> Rect {
    let [x, y, w, h] = wallpaper_header(c).0;
    Rect([x, y + h + 10.0, w, 36.0])
}
pub(super) fn wallpaper_view(c: Rect) -> Rect {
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
pub(super) fn crop_image_rect(size: [u32; 2], e: &crate::wallpaper::CropEditor) -> Rect {
    let [x, y, w, h] = crop_dialog(size).0;
    let [iw, ih] = e.dimensions;
    let maxw = w - 36.0;
    let maxh = h - 136.0;
    let scale = (maxw / iw as f32).min(maxh / ih as f32);
    let pw = iw as f32 * scale;
    let ph = ih as f32 * scale;
    Rect([x + (w - pw) * 0.5, y + 47.0 + (maxh - ph) * 0.5, pw, ph])
}
pub(super) fn crop_controls(size: [u32; 2]) -> [(Hit, Rect); 4] {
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
pub(super) fn wallpaper_cols(c: Rect) -> usize {
    ((wallpaper_view(c).0[2] + 12.0) / 130.0)
        .floor()
        .clamp(2.0, 4.0) as usize
}
pub(super) fn wallpaper_card(c: Rect, aspect: f32) -> [f32; 2] {
    let w =
        (wallpaper_view(c).0[2] - 12.0 * (wallpaper_cols(c) - 1) as f32) / wallpaper_cols(c) as f32;
    [w, (w / aspect).min(102.0) + 25.0]
}
pub(super) fn wallpaper_limit(c: Rect, n: usize, aspect: f32) -> f32 {
    let rows = n.div_ceil(wallpaper_cols(c));
    let height = (rows as f32 * (wallpaper_card(c, aspect)[1] + 10.0) - 10.0).max(0.0);
    padded_scroll_limit(height, wallpaper_view(c).0[3])
}
pub(super) fn wallpaper_rows(c: Rect, n: usize, scroll: f32, aspect: f32) -> Vec<(usize, Rect)> {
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

impl Settings {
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
    pub(super) fn wallpaper_scene(&self, root: &mut LayerNode, c: Rect) {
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
        add_button(
            root,
            wallpaper_add(c, aspect),
            "Add Photo…",
            !self.wallpaper.busy(),
            self.hover == Some(Hit::WallpaperAdd),
            ButtonStyle::Filled,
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
        add_button(
            root,
            Rect([sx + sw - bw1 - bw2 - 8.0, sy + sh + 8.0, bw1, 27.0]),
            "Screen Saver…",
            false,
            false,
            ButtonStyle::Filled,
        );
        add_button(
            root,
            Rect([sx + sw - bw2, sy + sh + 8.0, bw2, 27.0]),
            "Clock Appearance…",
            false,
            false,
            ButtonStyle::Filled,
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
    pub(super) fn crop_scene(&self, size: [u32; 2], e: &crate::wallpaper::CropEditor) -> LayerNode {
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
        add_button(
            &mut modal,
            controls[1].1,
            "Reset",
            true,
            self.hover == Some(Hit::CropReset),
            ButtonStyle::Filled,
        );
        add_button(
            &mut modal,
            controls[2].1,
            "Cancel",
            true,
            self.hover == Some(Hit::CropCancel),
            ButtonStyle::Filled,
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
