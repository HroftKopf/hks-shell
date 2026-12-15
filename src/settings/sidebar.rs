//! Sidebar layout, search glass and header navigation controls.

use super::controls::{glass_control, label, plate, search_label};
use super::{
    ACCENT, CATEGORY_GAP, CATEGORY_GROUP_GAP, CATEGORY_GROUP_STARTS, CATEGORY_H, FG, Hit, PAGES,
    Page, SECONDARY, SIDEBAR_FILL, Settings, group_rect, padded_scroll_limit,
};
use crate::renderer::hierarchy::{LayerNode, Rect, SceneIcon};

pub(super) fn sidebar_view(side: Rect) -> Rect {
    let [x, y, w, h] = side.0;
    Rect([x + 10.0, y + 108.0, w - 20.0, h - 120.0])
}
// Categories and the account scroll behind a stationary search control.
// Keep their initial positions, but extend the paint viewport to the top
// of the search capsule. A covered row is never a click target.
pub(super) fn sidebar_scroll_clip(side: Rect) -> Rect {
    let [x, _, w, _] = sidebar_view(side).0;
    let top = search_rect(side).0[1];
    let bottom = side.0[1] + side.0[3] - 12.0;
    Rect([x, top, w, (bottom - top).max(0.0)])
}
pub(super) fn sidebar_hit_view(side: Rect) -> Rect {
    let [x, _, w, _] = sidebar_scroll_clip(side).0;
    let search = search_rect(side).0;
    let top = search[1] + search[3];
    let bottom = side.0[1] + side.0[3] - 12.0;
    Rect([x, top, w, (bottom - top).max(0.0)])
}
pub(super) fn search_rect(side: Rect) -> Rect {
    let [x, y, w, _] = side.0;
    Rect([x + 10.0, y + 12.0, w - 20.0, 30.0])
}
pub(super) fn clear_rect(side: Rect) -> Rect {
    let [x, y, w, _] = search_rect(side).0;
    Rect([x + w - 25.0, y + 3.0, 22.0, 24.0])
}
pub(super) fn local_account() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Local user".into())
}
pub(super) fn filtered_pages(query: &str) -> Vec<Page> {
    let q = query.trim().to_lowercase();
    PAGES
        .into_iter()
        .filter(|p| {
            p.title().to_lowercase().contains(&q)
                || (*p == Page::Launcher && "launcher search".contains(&q))
        })
        .collect()
}
pub(super) fn filtered_top(i: usize, query: &str) -> f32 {
    if query.trim().is_empty() {
        category_top(i)
    } else {
        i as f32 * (CATEGORY_H + CATEGORY_GAP)
    }
}
pub(super) fn category_top(i: usize) -> f32 {
    i as f32 * (CATEGORY_H + CATEGORY_GAP)
        + CATEGORY_GROUP_STARTS
            .into_iter()
            .filter(|n| i >= *n)
            .count() as f32
            * CATEGORY_GROUP_GAP
}

pub(super) fn scroll_limit(side: Rect, query: &str) -> f32 {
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
pub(super) struct SidebarScrollbar {
    pub(super) track: Rect,
    pub(super) thumb: Rect,
    pub(super) limit: f32,
}
impl SidebarScrollbar {
    pub(super) fn grab_offset(self, y: f32) -> f32 {
        if y >= self.thumb.0[1] && y <= self.thumb.0[1] + self.thumb.0[3] {
            y - self.thumb.0[1]
        } else {
            self.thumb.0[3] * 0.5
        }
    }
    pub(super) fn scroll_at(self, y: f32, grab: f32) -> f32 {
        let travel = self.track.0[3] - self.thumb.0[3];
        if travel <= 0.0 {
            return 0.0;
        }
        ((y - grab - self.track.0[1]) / travel).clamp(0.0, 1.0) * self.limit
    }
}
pub(super) fn sidebar_scrollbar(side: Rect, scroll: f32, query: &str) -> Option<SidebarScrollbar> {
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
pub(super) fn category_rows(side: Rect, scroll: f32, query: &str) -> Vec<(Rect, Page)> {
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
pub(super) fn nav_rect(content: Rect, forward: bool) -> Rect {
    let [x, y, _, _] = group_rect(content, 59.0, 1).0;
    Rect([x + if forward { 30.0 } else { 0.0 }, y - 70.0, 30.0, 32.0])
}

// Clip the single scrolling layer to the upper half of the search opening
// extruded downward: no lower arc and no discontinuity under the capsule.
pub(super) fn sidebar_search_view(rect: Rect, clip: Rect, categories: LayerNode) -> LayerNode {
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
pub(super) fn search_glass_surface(
    rect: Rect,
    focused: bool,
    level: u32,
    liquid: bool,
) -> [LayerNode; 2] {
    glass_control(rect, focused, level, liquid)
}
pub(super) fn nav_surface(rect: Rect, level: u32, liquid: bool) -> [LayerNode; 2] {
    glass_control(rect, false, level, liquid)
}
// Keep the glass material itself unchanged. The dark rim is painted by the
// existing outline pass; light controls get a modestly stronger soft shadow.
// Use the same animated theme phase as the rest of the settings scene.
pub(super) fn liquid_control_appearance(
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

pub(super) fn nav_hover(capsule: Rect, half: Rect) -> LayerNode {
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
pub(super) fn nav_arrow(rect: Rect, forward: bool, enabled: bool) -> LayerNode {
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
pub(super) fn nav_divider(rect: Rect) -> LayerNode {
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
pub(super) fn sidebar_backing(rect: Rect) -> Rect {
    let [x, y, w, h] = rect.0;
    Rect([0.0, 0.0, x + w, h + 2.0 * y])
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

impl Settings {
    pub(super) fn sidebar_scene(&self, side: Rect, phase: f32, liquid: bool) -> LayerNode {
        let mut sidebar = sidebar_surface(side);
        let [sx, sy, sw, _] = side.0;
        let view = sidebar_view(side);
        let mut categories = LayerNode {
            clip: Some(sidebar_scroll_clip(side)),
            ..Default::default()
        };
        let scroll = self
            .sidebar_scroll
            .clamp(0.0, scroll_limit(side, &self.query));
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
        for (r, page) in category_rows(side, self.sidebar_scroll, &self.query) {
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
        let search = search_rect(side);
        sidebar.children.push(sidebar_search_view(
            search,
            sidebar_scroll_clip(side),
            categories,
        ));
        if let Some(bar) = sidebar_scrollbar(side, self.sidebar_scroll, &self.query) {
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

        let [x, y, _, _h] = search.0;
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
            let [cx, cy, _, _] = clear_rect(side).0;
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

        sidebar
    }
}
