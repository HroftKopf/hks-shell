//! Cross-page layout, hit testing and navigation.

use super::appearance::{
    glass_density_at, glass_density_rect, glass_material_rect, glass_preview_rect,
    theme_choice_rect,
};
use super::controls::{search_label, toggle_rect};
use super::general::{GENERAL_LINKS, config_rect, general_link};
use super::input::hit;
use super::launcher::{position_rect, transparency_row};
use super::scene::{content_backing, sidebar_blur_regions, window_regions};
use super::sidebar::{
    category_rows, category_top, filtered_pages, filtered_top, liquid_control_appearance,
    nav_arrow, nav_divider, nav_hover, nav_rect, nav_surface, scroll_limit, search_glass_surface,
    search_rect, sidebar_backing, sidebar_hit_view, sidebar_scroll_clip, sidebar_scrollbar,
    sidebar_search_view, sidebar_view,
};
use super::wallpaper::{wallpaper_card, wallpaper_cols, wallpaper_limit, wallpaper_view};
use super::{
    ACCENT, CATEGORY_GAP, CATEGORY_GROUP_GAP, CATEGORY_GROUP_STARTS, CATEGORY_H, CORNER_RADIUS,
    Hit, INITIAL, MAX_GROUP_WIDTH, MINIMUM, PAGES, Page, SIDEBAR, SIDEBAR_FILL, SIDEBAR_OPACITY,
    Settings, UI_SCALE, WINDOW_FILL, group_rect, layout, padded_scroll_limit, panels,
};
use crate::renderer::hierarchy::{LayerNode, Rect};

// Build test pages without loading the desktop configuration or starting audio workers.
fn fixture() -> Settings {
    Settings::new("test".into(), Default::default())
}

#[test]
fn every_category_keeps_its_heading_and_backing_in_both_themes() {
    use crate::renderer::theme::Theme;
    let mut s = fixture();
    for theme in [Theme::Light, Theme::Dark] {
        s.config.theme = theme;
        for liquid in [false, true] {
            s.config.glass.liquid_glass_enabled = liquid;
            for size in [MINIMUM, INITIAL] {
                for page in PAGES {
                    s.page = page;
                    let root = s.scene(size);
                    assert!(root.mask_to_panel);
                    assert!(root.children[0].panel.is_some());
                    assert!(root.children[2].panel.is_some());
                    let content = &root.children[1];
                    assert!(
                        content.children.iter().any(|node| {
                            node.label
                                .as_ref()
                                .is_some_and(|label| label.text == page.title())
                        }),
                        "missing heading for {page:?} at {size:?}"
                    );
                }
            }
        }
    }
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
    let s = fixture();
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
    assert!(((sidebar.rect[0] + sidebar.rect[2] - right.rect[0]) * UI_SCALE - 1.5).abs() < 0.001);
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
    let s = fixture();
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
    let light = liquid_control_appearance(search_glass_surface(rect, false, 0, true), 0.0, true);
    let dark = liquid_control_appearance(search_glass_surface(rect, false, 0, true), 1.0, true);
    assert_eq!(light[0].panel.unwrap().fill[3], 0.024);
    assert_eq!(light[0].panel.unwrap().shadow_softness, 9.0);
    assert_eq!(dark[0].panel.unwrap().fill[3], 0.012);
    assert_eq!(dark[1].panel.unwrap().outline, [1.0, 1.0, 1.0, 0.07]);
    assert_eq!(dark[1].panel.unwrap().outline_width, 1.0);
    assert_eq!(light[1].panel.unwrap().outline_width, 0.0);
    assert_eq!(dark[1].panel.unwrap().fill, light[1].panel.unwrap().fill);
    let focused = liquid_control_appearance(search_glass_surface(rect, true, 0, true), 1.0, true);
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
    let mut s = Settings {
        sidebar_scroll: 100.0,
        ..Default::default()
    };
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
    let mut s = fixture();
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
                assert!(sidebar_scrollbar(l.sidebar, 0.0, "__no_matching_page__").is_none());
            }
        }
    }
}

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
fn pending_glass_blocks_only_material_buttons_and_keeps_page_status_local() {
    let mut s = fixture();
    s.page = Page::Appearance;
    let [x, y, w, h] = glass_material_rect(layout(INITIAL).unwrap().content, true).0;
    let position = [x + w * 0.5, y + h * 0.5].map(|v| f64::from(v * UI_SCALE));
    assert_eq!(
        s.active_hit(INITIAL, position),
        Some(Hit::GlassMaterial(true))
    );
    let (release, wait) = std::sync::mpsc::channel();
    s.glass_job = Some(std::thread::spawn(move || wait.recv().unwrap()));
    assert!(s.glass_pending());
    assert_eq!(s.active_hit(INITIAL, position), None);
    assert!(!s.poll_glass());
    s.change_material(true);
    s.page = Page::General;
    s.status = Some("other settings".into());
    release.send("done".into()).unwrap();
    s.finish_glass();
    assert_eq!(s.status.as_deref(), Some("other settings"));
    assert_eq!(s.glass_status.as_deref(), Some("done"));
    assert!(!s.glass_pending());
    s.page = Page::Appearance;
    assert_eq!(
        s.active_hit(INITIAL, position),
        Some(Hit::GlassMaterial(true))
    );
}
