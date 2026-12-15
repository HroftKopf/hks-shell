//! Render audio controls, meters and application mixer rows.

use super::*;
fn audio_icon(input: bool, d: Option<&crate::audio::Device>) -> &'static str {
    if input {
        return "filetype:settings-audio-mic";
    }
    let description = d
        .map(|d| format!("{} {}", d.name, d.description).to_lowercase())
        .unwrap_or_default();
    if description.contains("headphone") || description.contains("headset") {
        "filetype:settings-audio-headphones"
    } else if description.contains("hdmi") || description.contains("displayport") {
        "filetype:settings-audio-display"
    } else {
        "filetype:settings-audio-speaker"
    }
}
impl Settings {
    fn alert_picker(&self, root: &mut LayerNode, header: Rect, tone: &str, gap: f32, opacity: f32) {
        let items = ALERT_ITEMS.map(|(_, name)| name);
        let selected = ALERT_ITEMS
            .iter()
            .position(|(key, _)| *key == self.config.sound.alert_sound.as_str());
        let hover = match self.hover {
            Some(Hit::Audio(SoundHit::MenuItem(i))) => Some(i),
            _ => None,
        };
        Self::dropdown_picker(
            root,
            header,
            Dropdown {
                tone,
                items: &items,
                selected,
                hovered: self.hover == Some(Hit::Audio(SoundHit::AlertSound)),
                hover_item: hover,
                gap,
                opacity,
            },
        );
    }

    pub(in crate::settings) fn sound_scene(&self, root: &mut LayerNode, c: Rect) {
        let Some(a) = self.audio.as_ref() else {
            return;
        };
        let count = self.sound_device_count();
        let is_input = self.sound_input;
        let scroll = self.sound_scroll.min(self.sound_max_scroll(c));
        let mut body = LayerNode {
            clip: Some(sound_view(c)),
            ..Default::default()
        };
        let after = scroll;
        let target = |h| sound_target(c, h, scroll, count, is_input);
        let output_device = if a.device_pending(false) {
            None
        } else {
            a.display_device(false)
        };
        let input_device = if a.device_pending(true) {
            None
        } else {
            a.display_device(true)
        };
        let output = output_device.as_ref();
        let input = input_device.as_ref();
        let value = |h: SoundHit, v: f32| {
            self.sound_drag
                .filter(|(target, _)| *target == h)
                .map_or(v, |(_, v)| v)
        };
        let out_v = value(
            SoundHit::Volume(false),
            output.map_or(0.0, |d| d.volume() as f32 / 100.0),
        );
        let in_v = value(
            SoundHit::Volume(true),
            input.map_or(0.0, |d| d.volume() as f32 / 100.0),
        );
        let balance = value(SoundHit::Balance, output.map_or(0.5, |d| d.balance()));
        let alert = value(
            SoundHit::AlertVolume,
            self.config.sound.alert_volume as f32 / 100.0,
        );
        let tone = match self.config.sound.alert_sound.as_str() {
            "glass" => "Glass",
            "pop" => "Pop",
            "none" => "None",
            _ => "Default",
        };
        let gap = self.alert_offset();
        let opacity = self.alert_animation.opacity();
        add_group(
            &mut body,
            c,
            EFFECTS_TOP - scroll,
            "Sound Effects",
            &[
                ("Interface sounds", ""),
                ("Alert volume", ""),
                ("Alert sound", ""),
                ("Test sound", ""),
            ],
            false,
            false,
        );
        add_button(
            &mut body,
            target(SoundHit::Preview),
            "Play",
            true,
            self.hover == Some(Hit::Audio(SoundHit::Preview)),
            ButtonStyle::Outlined,
        );
        add_toggle_progress(
            &mut body,
            target(SoundHit::Effects),
            self.toggle_progress(2, self.config.sound.interface_sounds),
            self.hover == Some(Hit::Audio(SoundHit::Effects)),
        );

        // Integrated segmented selector and directly selectable device list.
        let tabs = tabs_rect(c, after);
        let mut track = plate(tabs, 7.0, [0.90, 0.90, 0.91, 1.0]);
        track.transition = 0.0;
        body.children.push(LayerNode {
            panel: Some(track),
            ..Default::default()
        });
        let left = tab_rect(c, after, false);
        let right = tab_rect(c, after, true);
        let mut r = left;
        r.0[0] += (right.0[0] - left.0[0]) * self.tab_visual;
        let mut fill = plate(r, 5.0, [1.0; 4]);
        fill.transition = 0.0;
        fill.outline = [0.0, 0.0, 0.0, 0.07];
        fill.outline_width = 0.6;
        body.children.push(LayerNode {
            panel: Some(fill),
            ..Default::default()
        });
        for (i, name) in [(false, "Output"), (true, "Input")] {
            let r = tab_rect(c, after, i);
            body.children.push(row_label(r.0, name, 13.0, FG, 2));
        }
        // Animate geometry only; show the selected mode at full opacity immediately.
        let visual = self.tab_layout();
        let mut list = group_rect(c, DEVICES_TOP - scroll, 1);
        list.0[3] = visual.device_height;
        let device_clip = device_list_surface(list);
        let mut plate_bg = plate(device_clip, 9.0, GROUP_FILL);
        plate_bg.transition = 0.0;
        body.children.push(LayerNode {
            panel: Some(plate_bg),
            ..Default::default()
        });
        let mut ctrl_rect = group_rect(c, visual.controls_top - scroll, 1);
        ctrl_rect.0[3] = visual.controls_height;
        let mut plate_bg = plate(ctrl_rect, 9.0, GROUP_FILL);
        plate_bg.transition = 0.0;
        body.children.push(LayerNode {
            panel: Some(plate_bg),
            ..Default::default()
        });
        {
            let count = self.devices_for(is_input).len();
            let after = scroll;
            let mut variant = LayerNode::default();
            {
                let body = &mut variant;
                let list = group_rect(c, DEVICES_TOP - after, device_rows(count));
                let [lx, ly, lw, _] = list.0;
                body.children.push(label(
                    [lx + 4.0, ly - 23.0, lw - 8.0, 22.0],
                    if is_input {
                        "Input devices"
                    } else {
                        "Output devices"
                    },
                    13.0,
                    FG,
                ));
                let current = a.requested_device(is_input);
                if count == 0 {
                    body.children.push(label(
                        [lx + 12.0, ly + 8.0, lw - 24.0, 24.0],
                        if !a.ready {
                            "Loading audio devices…"
                        } else if a.state.error.is_some() {
                            "Audio backend unavailable"
                        } else {
                            "No devices available"
                        },
                        13.0,
                        SECONDARY,
                    ));
                }
                let mut rows = LayerNode {
                    clip: Some(device_clip),
                    ..Default::default()
                };
                for (i, d) in self.devices_for(is_input).iter().enumerate() {
                    let r = device_row(c, i, after);
                    if r.intersect(device_clip).is_none() {
                        continue;
                    }
                    let [x, y, w, h] = r.0;
                    let selected = d.name.as_str() == current;
                    let hovered = self.tab_motion.is_none()
                        && self.hover == Some(Hit::Audio(SoundHit::DeviceRow(i)));
                    if selected || hovered {
                        let mut fill = plate(
                            r,
                            5.0,
                            if selected {
                                [0.87, 0.88, 0.90, 1.0]
                            } else {
                                [0.92, 0.92, 0.93, 1.0]
                            },
                        );
                        fill.transition = 0.0;
                        rows.children.push(LayerNode {
                            panel: Some(fill),
                            ..Default::default()
                        });
                    }
                    rows.children.push(LayerNode {
                        icon: Some(SceneIcon {
                            name: audio_icon(is_input, Some(d)).into(),
                            rect: Rect([x + 9.0, y + (h - 18.0) * 0.5, 18.0, 18.0]),
                            opacity: 1.0,
                        }),
                        ..Default::default()
                    });
                    let name = if d.description.is_empty() {
                        &d.name
                    } else {
                        &d.description
                    };
                    rows.children.push(row_label(
                        [x + 36.0, y, (w - 66.0).max(1.0), h],
                        name,
                        13.0,
                        FG,
                        1,
                    ));
                    if selected {
                        let size = 16.0;
                        let accessory =
                            Rect([x + w - 18.0 - size * 0.5, y + (h - size) * 0.5, size, size]);
                        if a.device_pending(is_input) {
                            rows.children.push(row_label(
                                [accessory.0[0], y, size, h],
                                "…",
                                14.0,
                                ACCENT_TEXT,
                                2,
                            ));
                        } else {
                            rows.children.push(LayerNode {
                                icon: Some(SceneIcon {
                                    name: "filetype:settings-checkmark".into(),
                                    rect: accessory,
                                    opacity: 1.0,
                                }),
                                ..Default::default()
                            });
                        }
                    }
                }
                body.children.push(rows);
            }
            // Keep the selected controls at the interpolated top and clip to
            // the animated height so they cannot overlap Advanced.
            let after = scroll + controls_top(count) - visual.controls_top;
            let target = |h| sound_target(c, h, after, count, is_input);
            let mut controls_layer = LayerNode {
                clip: Some(Rect([
                    ctrl_rect.0[0],
                    ctrl_rect.0[1] - 23.0,
                    ctrl_rect.0[2],
                    ctrl_rect.0[3] + 23.0,
                ])),
                ..Default::default()
            };
            {
                let body = &mut controls_layer;
                let ctrl = visual.controls_top - scroll;
                if is_input {
                    add_group(
                        body,
                        c,
                        ctrl,
                        "Input settings",
                        &[
                            ("Input volume", ""),
                            ("Mute input", ""),
                            ("Input level", ""),
                        ],
                        false,
                        false,
                    );
                } else {
                    add_group(
                        body,
                        c,
                        ctrl,
                        "Output settings",
                        &[
                            ("Output volume", ""),
                            ("Balance", ""),
                            ("Mute output", ""),
                            ("Test output", ""),
                        ],
                        false,
                        false,
                    );
                }
                // The shared surface above supplies the background.
                if let Some(group) = body.children.last_mut() {
                    group.panel = None;
                }
                let mute = SoundHit::Mute(is_input);
                add_toggle_progress(
                    body,
                    target(mute),
                    self.toggle_progress(usize::from(is_input), a.muted(is_input)),
                    self.hover == Some(Hit::Audio(mute)),
                );
                for (h, v, enabled) in [
                    (SoundHit::Volume(false), out_v, output.is_some()),
                    (
                        SoundHit::Balance,
                        balance,
                        output.is_some_and(|d| d.stereo()),
                    ),
                    (SoundHit::Volume(true), in_v, input.is_some()),
                ] {
                    let r = target(h);
                    if r.0[2] <= 0.0 {
                        continue;
                    }
                    add_slider(body, r, v, enabled);
                    let [x, y, w, _] = r.0;
                    if h == SoundHit::Balance {
                        let target = target(SoundHit::ResetBalance);
                        let text = if !enabled {
                            "N/A"
                        } else if (v - 0.5).abs() < 0.005 {
                            "Center"
                        } else {
                            "Reset"
                        };
                        add_button(
                            body,
                            target,
                            text,
                            enabled,
                            self.hover == Some(Hit::Audio(SoundHit::ResetBalance)),
                            ButtonStyle::Outlined,
                        );
                    } else {
                        let text = if !a.ready {
                            "—".into()
                        } else {
                            format!("{:.0}%", v * 100.0)
                        };
                        body.children.push(row_label(
                            [x + w + 5.0, y, 52.0, 18.0],
                            &text,
                            11.0,
                            SECONDARY,
                            3,
                        ));
                    }
                }
                if !is_input {
                    let can_test =
                        output.is_some_and(|d| d.stereo() && d.volume() > 0) && !a.muted(false);
                    for (right, name) in [(false, "Left"), (true, "Right")] {
                        let hit = SoundHit::TestChannel(right);
                        add_button(
                            body,
                            target(hit),
                            name,
                            can_test,
                            self.hover == Some(Hit::Audio(hit)),
                            ButtonStyle::Outlined,
                        );
                    }
                }
                if is_input {
                    let r = target(SoundHit::Meter);
                    let [x, y, w, h] = r.0;
                    let meter_w = (w - 85.0).max(12.0);
                    let muted = a.muted(true);
                    let active = if muted {
                        0
                    } else {
                        meter_count(self.last_level)
                    };
                    let peak = if muted {
                        0
                    } else {
                        meter_count(self.peak_level)
                    };
                    for i in 0..METER_SEGMENTS {
                        let seg = meter_w / METER_SEGMENTS as f32;
                        let color = if i < active {
                            ACCENT
                        } else if peak > 0 && i + 1 == peak {
                            [0.24, 0.49, 0.89, 0.60]
                        } else {
                            [0.82, 0.82, 0.83, 1.0]
                        };
                        let mut segment = plate(
                            Rect([
                                x + i as f32 * seg,
                                y + h * 0.5 - 3.5,
                                (seg - 2.0).max(0.5),
                                7.0,
                            ]),
                            2.5,
                            color,
                        );
                        segment.transition = 0.0;
                        body.children.push(LayerNode {
                            panel: Some(segment),
                            ..Default::default()
                        });
                    }
                    let mic_label = if muted {
                        "Muted"
                    } else if input.is_none() {
                        "N/A"
                    } else if a.measuring {
                        "Stop"
                    } else {
                        "Test mic"
                    };
                    add_button(
                        body,
                        Rect([x + meter_w + 4.0, y + 4.0, 70.0, h - 8.0]),
                        mic_label,
                        !muted && input.is_some(),
                        self.hover == Some(Hit::Audio(SoundHit::Meter)),
                        ButtonStyle::Outlined,
                    );
                }
            }
            variant.children.push(controls_layer);
            body.children.push(variant);
        }
        // Shared controls remain fully opaque and track the changing section height.
        let r = target(SoundHit::AlertVolume);
        add_slider(&mut body, r, alert, true);
        let [x, y, w, _] = r.0;
        body.children.push(row_label(
            [x + w + 5.0, y, 52.0, 18.0],
            &format!("{:.0}%", alert * 100.0),
            11.0,
            SECONDARY,
            3,
        ));
        let server = if !a.ready {
            "Loading…"
        } else if a.state.server.contains("PipeWire") {
            "PipeWire"
        } else if a.state.server.is_empty() {
            "Unavailable"
        } else {
            "PulseAudio"
        };
        add_group(
            &mut body,
            c,
            visual.advanced_top - scroll,
            "Advanced",
            &[("Audio backend", server), ("Devices", "Refresh ›")],
            false,
            false,
        );
        let after = scroll + mixer_top(count, is_input) - visual.mixer_top;
        if let Some(err) = self
            .status
            .as_ref()
            .or(a.command_error.as_ref())
            .or(a.state.error.as_ref())
        {
            let [x, y, w, _] = group_row(c, visual.advanced_top, 2, scroll).0;
            body.children
                .push(label([x, y + 5.0, w, 38.0], err, 12.0, SECONDARY));
        }
        let (rows, mixer_height) = self.mixer_rows();
        let mixer = mixer_top(count, is_input);
        let empty = if !a.ready {
            "Loading audio streams…"
        } else if a.state.error.is_some() || a.state.stream_error.is_some() {
            "Audio mixer unavailable"
        } else {
            "No active playback streams"
        };
        if rows.is_empty() {
            add_group(
                &mut body,
                c,
                mixer - after,
                "Audio Mixer",
                &[(empty, "")],
                false,
                false,
            );
        } else {
            let groups = a.app_groups();
            let mut rect = group_rect(c, mixer - after, 1);
            rect.0[3] = mixer_height;
            let [gx, gy, gw, _] = rect.0;
            body.children.push(row_label(
                [gx + 4.0, gy - 23.0, gw - 8.0, 22.0],
                "Audio Mixer",
                13.0,
                FG,
                1,
            ));
            let mut plate_bg = plate(rect, 9.0, GROUP_FILL);
            plate_bg.transition = 0.0;
            body.children.push(LayerNode {
                panel: Some(plate_bg),
                ..Default::default()
            });
            let base = mixer_row(c, count, is_input, 0, after);
            for (i, layout) in rows.into_iter().enumerate() {
                let entry = layout.entry;
                let row = mixer_layout_rect(base, layout);
                let Some(clip) = mixer_visible_rect(base, layout).intersect(sound_view(c)) else {
                    continue;
                };
                let mut row_layer = LayerNode {
                    clip: Some(clip),
                    transform: crate::renderer::hierarchy::Transform {
                        opacity: layout.opacity,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let [x, y, w, h] = row.0;
                if i > 0 {
                    row_layer.children.push(LayerNode {
                        panel: Some(plate(
                            Rect([x + 12.0, y, w - 24.0, 1.0]),
                            0.5,
                            [0.28, 0.34, 0.39, 0.085],
                        )),
                        ..Default::default()
                    });
                }
                let (volume, mute, display, muted, mixed, enabled) = match entry {
                    MixerRow::App(key) => {
                        let Some(group) = groups.iter().find(|g| g.key == key) else {
                            continue;
                        };
                        let members = group
                            .members
                            .iter()
                            .filter_map(|&id| a.display_stream(id))
                            .collect::<Vec<_>>();
                        let muted = members.iter().all(|d| d.muted);
                        let mixed = !muted && members.iter().any(|d| d.muted);
                        let v = members.iter().map(|d| d.volume()).max().unwrap_or(0);
                        if group.members.len() > 1 {
                            let r = mixer_expand(row);
                            let [ex, ey, ew, eh] = r.0;
                            let name = if self.expanded_apps.contains(&key) {
                                "filetype:settings-dropdown"
                            } else {
                                "filetype:settings-nav-forward"
                            };
                            let icon_rect =
                                Rect([ex + (ew - 13.0) * 0.5, ey + (eh - 13.0) * 0.5, 13.0, 13.0]);
                            row_layer.children.push(LayerNode {
                                icon: Some(SceneIcon {
                                    name: name.into(),
                                    rect: icon_rect,
                                    opacity: 1.0,
                                }),
                                ..Default::default()
                            });
                        }
                        row_layer.children.push(LayerNode {
                            icon: Some(SceneIcon {
                                name: format!("mixer-app:{}\n{}", group.icon, group.title),
                                rect: Rect([x + 35.0, y + (h - 23.0) * 0.5, 23.0, 23.0]),
                                opacity: 1.0,
                            }),
                            ..Default::default()
                        });
                        row_layer.children.push(row_label(
                            [x + 65.0, y, (w * 0.52 - 76.0).max(1.0), h],
                            &group.title,
                            14.0,
                            FG,
                            1,
                        ));
                        (
                            SoundHit::AppVolume(key),
                            SoundHit::AppMute(key),
                            v,
                            muted,
                            mixed,
                            members.iter().any(|d| !d.channels.is_empty()),
                        )
                    }
                    MixerRow::Stream(id) => {
                        let Some(d) = a.display_stream(id) else {
                            continue;
                        };
                        let name = if d.media_name.is_empty() {
                            format!("Stream {id}")
                        } else {
                            d.media_name.clone()
                        };
                        row_layer.children.push(row_label(
                            [x + 65.0, y, (w * 0.52 - 76.0).max(1.0), h],
                            &name,
                            12.0,
                            SECONDARY,
                            1,
                        ));
                        (
                            SoundHit::StreamVolume(id),
                            SoundHit::StreamMute(id),
                            d.volume(),
                            d.muted,
                            false,
                            !d.channels.is_empty(),
                        )
                    }
                };
                let v = value(volume, display as f32 / 100.0);
                let r = mixer_volume(row);
                add_slider(&mut row_layer, r, v, enabled);
                let [x, y, w, h] = r.0;
                row_layer.children.push(row_label(
                    [x + w + 5.0, y, 42.0, h],
                    &format!("{:.0}%", v * 100.0),
                    11.0,
                    SECONDARY,
                    3,
                ));
                let r = mixer_mute(row);
                let [x, y, w, h] = r.0;
                if self.hover == Some(Hit::Audio(mute)) {
                    row_layer.children.push(LayerNode {
                        panel: Some(plate(r, 5.0, [0.0, 0.0, 0.0, 0.05])),
                        ..Default::default()
                    });
                }
                let icon = if muted {
                    "filetype:settings-audio-muted"
                } else if mixed {
                    "filetype:settings-audio-mixed"
                } else {
                    "filetype:settings-audio-speaker"
                };
                row_layer.children.push(LayerNode {
                    icon: Some(SceneIcon {
                        name: icon.into(),
                        rect: Rect([x + (w - 17.0) * 0.5, y + (h - 17.0) * 0.5, 17.0, 17.0]),
                        opacity: 1.0,
                    }),
                    ..Default::default()
                });
                body.children.push(row_layer);
            }
        }
        // Paint the growing white selector after every other Sound control.
        self.alert_picker(&mut body, target(SoundHit::AlertSound), tone, gap, opacity);
        root.children.push(body);
        let limit = self.sound_max_scroll(c);
        if limit > 0.0 {
            let [x, y, w, h] = sound_view(c).0;
            let thumb = (h * h / (h + limit)).max(20.0).min(h);
            let offset = (h - thumb) * scroll / limit;
            root.children.push(LayerNode {
                panel: Some(plate(
                    Rect([x + w - 5.0, y + offset, 3.0, thumb]),
                    1.5,
                    [0.28, 0.34, 0.39, 0.25],
                )),
                ..Default::default()
            });
        }
    }
}
