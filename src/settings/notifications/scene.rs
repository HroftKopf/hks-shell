//! Render notification preferences, app list and history.

use super::*;

impl Settings {
    pub(in crate::settings) fn notification_scene(&self, root: &mut LayerNode, c: Rect) {
        let tabs = notification_tabs(c);
        let mut track = plate(tabs, 7.0, [0.90, 0.90, 0.91, 1.0]);
        track.transition = 0.0;
        root.children.push(LayerNode {
            panel: Some(track),
            ..Default::default()
        });
        let [x, y, w, h] = notification_tab_rect(c, 0).0;
        let mut p = plate(
            Rect([
                x + 2.0 + w * self.notification_tab_visual,
                y + 2.0,
                w - 4.0,
                h - 4.0,
            ]),
            5.0,
            [1.0; 4],
        );
        p.transition = 0.0;
        p.outline = [0.0, 0.0, 0.0, 0.07];
        p.outline_width = 0.6;
        root.children.push(LayerNode {
            panel: Some(p),
            ..Default::default()
        });
        for (i, title) in [(0, "Settings"), (1, "Applications"), (2, "History")] {
            root.children
                .push(row_label(notification_tab_rect(c, i).0, title, 13.0, FG, 2));
        }
        if self.notification_tab == 1 {
            let search = notification_search_rect(c);
            let [x, y, _, h] = search.0;
            let mut field = plate(search, h * 0.5, [1.0; 4]);
            field.transition = 0.0;
            field.outline = if self.notification_search_focused {
                ACCENT
            } else {
                [0.0, 0.0, 0.0, 0.035]
            };
            field.outline_width = if self.notification_search_focused {
                1.0
            } else {
                0.6
            };
            root.children.push(LayerNode {
                panel: Some(field),
                ..Default::default()
            });
            root.children.push(LayerNode {
                icon: Some(SceneIcon {
                    name: "filetype:settings-search".into(),
                    rect: Rect([x + 9.0, y + 7.0, 16.0, 16.0]),
                    opacity: 1.0,
                }),
                ..Default::default()
            });
            let mut text = search_label(
                search,
                &self.notification_query,
                self.notification_search_focused,
            );
            if self.notification_query.is_empty()
                && !self.notification_search_focused
                && let Some(label) = text.label.as_mut()
            {
                label.text = "Search applications".into();
            }
            root.children.push(text);
            if !self.notification_query.is_empty() {
                let [x, y, _, _] = notification_search_clear(c).0;
                root.children.push(LayerNode {
                    icon: Some(SceneIcon {
                        name: "filetype:settings-clear".into(),
                        rect: Rect([x + 3.0, y + 4.0, 16.0, 16.0]),
                        opacity: if self.hover == Some(Hit::NotificationSearchClear) {
                            1.0
                        } else {
                            0.65
                        },
                    }),
                    ..Default::default()
                });
            }
        }
        let view = self.notification_scroll_view(c);
        let scroll = self.notification_scroll.min(self.notification_limit(c));
        let mut body = LayerNode {
            clip: Some(view),
            ..Default::default()
        };
        let row = |top, i| group_row(c, top, i, scroll);
        let prefs = &self.config.notifications;
        match self.notification_tab {
            0 => {
                add_group(
                    &mut body,
                    c,
                    110.0 - scroll,
                    "Notifications",
                    &[
                        ("Allow notifications", ""),
                        ("Play notification sounds", ""),
                        ("Do Not Disturb", ""),
                        ("Keep history", ""),
                        ("Show message previews", ""),
                        ("Reduce motion", ""),
                    ],
                    false,
                    false,
                );
                for (i, idx, on, hit) in [
                    (0, 4, prefs.enabled, Hit::NotificationEnabled),
                    (1, 5, prefs.sounds, Hit::NotificationSounds),
                    (2, 6, prefs.dnd, Hit::NotificationFlag(0)),
                    (3, 7, prefs.history, Hit::NotificationFlag(1)),
                    (4, 8, prefs.previews, Hit::NotificationFlag(2)),
                    (5, 9, prefs.reduce_motion, Hit::NotificationFlag(3)),
                ] {
                    add_toggle_progress(
                        &mut body,
                        toggle_rect(row(110.0, i)),
                        self.toggle_progress(idx, on),
                        self.hover == Some(hit),
                    );
                }
                add_group(
                    &mut body,
                    c,
                    372.0 - scroll,
                    "Banners",
                    &[
                        ("Position", ""),
                        ("Default duration", ""),
                        ("Visible banners", ""),
                        ("Test notification", ""),
                    ],
                    false,
                    false,
                );
                add_button(
                    &mut body,
                    action_rect(row(372.0, 3)),
                    "Send",
                    true,
                    self.hover == Some(Hit::NotificationTest),
                    ButtonStyle::Filled,
                );
                for kind in 0..3 {
                    if self.notification_menu.kind == Some(kind) {
                        continue;
                    }
                    self.notification_picker(
                        &mut body,
                        action_rect(row(372.0, kind)),
                        kind,
                        0.0,
                        0.0,
                    );
                }
            }
            1 => {
                if self.filtered_notification_apps().next().is_none() {
                    let message = if self.notification_query.trim().is_empty() {
                        "No applications discovered yet"
                    } else {
                        "No matching applications"
                    };
                    add_group(
                        &mut body,
                        c,
                        150.0 - scroll,
                        "Applications",
                        &[(message, "")],
                        false,
                        false,
                    );
                } else {
                    let [x, y, w, _] = group_rect(c, 150.0 - scroll, 1).0;
                    body.children.push(label(
                        [x + 4.0, y - 23.0, w - 8.0, 22.0],
                        "Application Notifications",
                        13.0,
                        FG,
                    ));
                    let rows = self.notification_app_layout(c, scroll);
                    // One continuous backing spans the list, including every
                    // animated permission panel. Rows below move with its height.
                    let (_, last) = rows.last().unwrap();
                    let height = last.header.0[1] + ROW_H + last.reveal - y;
                    let mut surface = plate(Rect([x, y, w, height]), 9.0, GROUP_FILL);
                    surface.transition = 0.0;
                    let mut group = LayerNode {
                        panel: Some(surface),
                        mask_to_panel: true,
                        ..Default::default()
                    };
                    for (visible_i, (i, layout)) in rows.into_iter().enumerate() {
                        let app = &self.notification_index.apps[i];
                        let r = layout.header;
                        let [x, y, w, h] = r.0;
                        if Rect([x, y, w, h + layout.reveal]).intersect(view).is_none() {
                            continue;
                        }
                        let hover = self.hover == Some(Hit::NotificationApp(i));
                        let open = self.notification_app.as_ref() == Some(&app.key);
                        if visible_i > 0 {
                            group.children.push(app_permission_divider(x, y, w));
                        }
                        if hover {
                            let mut p = plate(r, 5.0, [0.92, 0.92, 0.93, 1.0]);
                            p.transition = 0.0;
                            group.children.push(LayerNode {
                                panel: Some(p),
                                ..Default::default()
                            });
                        }
                        let icon = if app.icon.starts_with('/') {
                            app.icon.clone()
                        } else {
                            format!("mixer-app:{}\n{}", app.icon, app.name)
                        };
                        group.children.push(LayerNode {
                            icon: Some(SceneIcon {
                                name: icon,
                                rect: Rect([x + 10.0, y + (h - 24.0) * 0.5, 24.0, 24.0]),
                                opacity: 1.0,
                            }),
                            ..Default::default()
                        });
                        group.children.push(row_label(
                            [x + 44.0, y, w - 146.0, h],
                            &app.name,
                            13.0,
                            FG,
                            1,
                        ));
                        let config = prefs.apps.get(&app.key).cloned().unwrap_or_default();
                        group.children.push(row_label(
                            [x + w - 100.0, y, 64.0, h],
                            if config.enabled { "On" } else { "Off" },
                            12.0,
                            SECONDARY,
                            3,
                        ));
                        group.children.push(LayerNode {
                            icon: Some(SceneIcon {
                                name: if open {
                                    "filetype:settings-dropdown".into()
                                } else {
                                    "filetype:settings-nav-forward".into()
                                },
                                rect: Rect([x + w - 28.0, y + (h - 13.0) * 0.5, 13.0, 13.0]),
                                opacity: 1.0,
                            }),
                            ..Default::default()
                        });
                        if layout.reveal <= 0.01 {
                            continue;
                        }
                        let mut details = LayerNode {
                            clip: Some(Rect([x, y + h, w, layout.reveal])),
                            ..Default::default()
                        };
                        let flags = app_flags(&config);
                        let motion = self.notification_app_motion.get(&app.key);
                        for (j, name) in APP_PERMISSION_LABELS.iter().enumerate() {
                            let row = layout.permission(j);
                            let [px, py, pw, ph] = row.0;
                            if py >= y + h + layout.reveal {
                                break;
                            }
                            details.children.push(app_permission_divider(px, py, pw));
                            details.children.push(row_label(
                                [px + 44.0, py, pw - 108.0, ph],
                                name,
                                13.0,
                                FG,
                                1,
                            ));
                            let progress = motion
                                .map_or(if flags[j] { 1.0 } else { 0.0 }, |m| m.toggles[j].value);
                            add_toggle_progress(
                                &mut details,
                                toggle_rect(row),
                                progress,
                                self.hover == Some(Hit::NotificationAppFlag(i, j)),
                            );
                        }
                        group.children.push(details);
                    }
                    body.children.push(group);
                }
            }
            _ => {
                let count = format!("{} notifications", self.notification_index.history.len());
                add_group(
                    &mut body,
                    c,
                    110.0 - scroll,
                    "Recent notifications",
                    &[(&count, "")],
                    false,
                    false,
                );
                add_button(
                    &mut body,
                    action_rect(row(110.0, 0)),
                    "Clear all",
                    !self.notification_index.history.is_empty(),
                    self.hover == Some(Hit::NotificationClear),
                    ButtonStyle::Filled,
                );
                let [x, y, w, _] = group_rect(c, 190.0 - scroll, 1).0;
                for (i, item) in self.notification_index.history.iter().enumerate() {
                    let y = y + i as f32 * 82.0;
                    let r = Rect([x, y, w, 74.0]);
                    if r.intersect(view).is_none() {
                        continue;
                    }
                    body.children.push(LayerNode {
                        panel: Some(plate(r, 8.0, GROUP_FILL)),
                        ..Default::default()
                    });
                    body.children.push(row_label(
                        [x + 12.0, y + 4.0, w - 156.0, 19.0],
                        &item.app,
                        12.0,
                        FG,
                        crate::renderer::hierarchy::BOLD_LEFT,
                    ));
                    body.children.push(row_label(
                        [x + w - 140.0, y + 4.0, 128.0, 19.0],
                        &item.when,
                        10.0,
                        SECONDARY,
                        3,
                    ));
                    body.children.push(row_label(
                        [x + 12.0, y + 24.0, w - 24.0, 19.0],
                        &item.title,
                        13.0,
                        FG,
                        1,
                    ));
                    body.children.push(row_label(
                        [x + 12.0, y + 43.0, w - 24.0, 28.0],
                        &item.body,
                        12.0,
                        SECONDARY,
                        crate::renderer::hierarchy::COMPACT_WRAP,
                    ));
                }
            }
        }
        root.children.push(body);
        let limit = self.notification_limit(c);
        if limit > 0.0 {
            let [x, y, w, h] = view.0;
            let thumb = (h * h / (h + limit)).max(20.0).min(h);
            root.children.push(LayerNode {
                panel: Some(plate(
                    Rect([x + w - 5.0, y + (h - thumb) * scroll / limit, 3.0, thumb]),
                    1.5,
                    [0.28, 0.34, 0.39, 0.25],
                )),
                ..Default::default()
            });
        }
        if let Some(status) = self.status.as_ref() {
            let [x, y, w, h] = view.0;
            let r = Rect([x + 12.0, y + h - 24.0, w - 24.0, 24.0]);
            root.children.push(LayerNode {
                panel: Some(plate(r, 5.0, WINDOW_FILL)),
                ..Default::default()
            });
            root.children.push(row_label(
                [x + 16.0, y + h - 22.0, w - 32.0, 20.0],
                status,
                11.0,
                SECONDARY,
                1,
            ));
        }
        // Paint the expanded picker last, above every row, without moving layout.
        if self.notification_tab == 0
            && let Some(kind) = self.notification_menu.kind
        {
            let mut overlay = LayerNode {
                clip: Some(view),
                ..Default::default()
            };
            self.notification_picker(
                &mut overlay,
                action_rect(row(372.0, kind)),
                kind,
                self.notification_menu.gap(),
                self.notification_menu.animation.opacity(),
            );
            root.children.push(overlay);
        }
    }
}
