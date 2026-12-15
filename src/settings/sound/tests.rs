use super::*;
use crate::settings::{INITIAL, MINIMUM};
#[test]
fn sound_tab_layout_morphs_between_device_counts() {
    for (outputs, inputs) in [(0, 0), (2, 1), (1, 5), (5, 1)] {
        for p in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let v = SoundTabLayout::new(outputs, inputs, p);
            assert!((v.controls_top - (DEVICES_TOP + 23.0 + v.device_height + 15.0)).abs() < 0.001);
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
    let item = dropdown_item(r, 3);
    assert_eq!(r.0[0], header.0[0]);
    assert_eq!(r.0[2], header.0[2]);
    assert_eq!(r.0[1], header.0[1] + header.0[3]);
    assert_eq!(dropdown_surface(header, 0.0).0, header.0);
    for gap in [0.0, 20.0, ALERT_HEIGHT, ALERT_HEIGHT + 4.0] {
        let expanded = dropdown_surface(header, gap);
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
    assert!(contains(
        dropdown_surface(header, ALERT_HEIGHT),
        center(play)
    ));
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
