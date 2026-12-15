use super::*;
use super::{
    controls::scaled_channels,
    pulse::{parse_devices, parse_streams, run},
};
use std::time::Duration;
#[test]
#[ignore = "private PulseAudio null sink in CI"]
fn private_pulse_events() {
    if std::env::var("HKS_TEST_AUDIO").as_deref() != Ok("1") {
        return;
    }
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap();
    assert_eq!(
        std::env::var("PULSE_SERVER").unwrap(),
        format!("unix:{runtime}/hks-test-pulse")
    );
    let audio = Audio::new();
    let receive = || {
        let Ok(Update::Snapshot(_, state)) = audio.rx.recv_timeout(Duration::from_secs(5)) else {
            panic!("no mixer update");
        };
        assert_eq!(state.error, None);
        assert_eq!(state.stream_error, None);
        assert_eq!(state.output, "hks_ci");
        state
    };
    let initial = receive();
    assert!(initial.inputs.is_empty());
    assert!(initial.device(false).unwrap().stereo());
    assert!(
        initial
            .streams
            .iter()
            .any(|d| d.media_name == "hks-ci-tone")
    );
    // Once the subscription is active, even the old two-second fallback
    // interval must not launch more pactl snapshots.
    assert!(matches!(
        audio.rx.recv_timeout(Duration::from_millis(2400)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    run(&["set-sink-mute", "hks_ci", "1"]).unwrap();
    assert!(receive().device(false).unwrap().muted);
    println!("Verified JSON audio devices, playback, idle subscription and external mute");
}

#[test]
fn devices_and_balance() {
    let d = parse_devices(
        r#"[{"name":"sink.a","description":"Speakers","mute":false,
          "volume":{"front-left":{"value":32768},"front-right":{"value":65536}}}]"#,
        false,
    )
    .unwrap();
    assert_eq!(d[0].description, "Speakers");
    assert_eq!(d[0].volume(), 100);
    assert!(d[0].stereo());
    assert_eq!(d[0].balance(), 0.75);
    assert!(
        parse_devices(r#"[{"name":"sink.a.monitor"}]"#, true)
            .unwrap()
            .is_empty()
    );
    assert!(
        parse_devices(
            r#"[{"name":"mic","mute":true,"volume":{"mono":{"value":-1}}}]"#,
            true
        )
        .is_err()
    );
    assert!(parse_streams("not json").is_err());
}
#[test]
fn channel_order_and_optional_properties_survive_pipewire_json() {
    let streams = parse_streams(r#"[{"index":17,"mute":true,
            "volume":{"front-right":{"value":44},"front-left":{"value":22}},
            "properties":{"application.process.id":432,"application.name":"Музыка","media.name":"A \"song\""}
        },{"index":2,"properties":null}]"#).unwrap();
    assert_eq!(streams[0].description, "Audio stream 2");
    assert_eq!(streams[1].description, "Музыка");
    assert_eq!(streams[1].app_pid, "432");
    assert!(streams[1].muted);
    assert_eq!(streams[1].channels[0], ("front-right".into(), 44));
    assert_eq!(streams[1].media_name, "A \"song\"");
}

mod mute_tests {
    use super::*;
    #[test]
    fn rapid_mute_and_stale_snapshots() {
        let (tx, commands) = mpsc::channel();
        let (updates, rx) = mpsc::channel();
        let device = Device {
            name: "sink".into(),
            ..Default::default()
        };
        let snapshot = Snapshot {
            outputs: vec![device],
            output: "sink".into(),
            ..Default::default()
        };

        let mut audio = Audio::with_channels(tx, rx, mpsc::sync_channel(1).0);
        audio.state = snapshot.clone();
        audio.ready = true;
        audio.toggle_mute(false);
        assert!(audio.muted(false));
        audio.toggle_mute(false);
        assert!(!audio.muted(false));
        let (id, action) = commands.recv().unwrap();
        updates.send(Update::Ack(id, action, None)).unwrap();
        audio.poll();
        assert!(!audio.muted(false));
        let (id, action) = commands.recv().unwrap();
        updates
            .send(Update::Ack(id, action, Some("failed".into())))
            .unwrap();
        audio.poll();
        assert!(audio.muted(false));
        updates.send(Update::Snapshot(0, snapshot)).unwrap();
        audio.poll();
        assert!(audio.muted(false));
    }
}

mod live_slider_tests {
    use super::*;
    #[test]
    fn updates_preserve_channel_ratio_and_coalesce_only_same_control() {
        let c = vec![("front-left".into(), 32768), ("front-right".into(), 65536)];
        let a = Action::Volume(false, "sink".into(), c.clone(), 50);
        let b = Action::Volume(false, "sink".into(), c.clone(), 80);
        assert!(same_slider(&a, &b));
        assert!(!same_slider(&a, &Action::Mute(false, "sink".into(), true)));
        let v = scaled_channels(&c, 50);
        assert_eq!(v[0].1, 16384);
        assert_eq!(v[1].1, 32768);
    }
}

mod mixer_tests {
    use super::*;
    #[test]
    fn parses_playback_stream_and_optimistic_controls() {
        let mut d = parse_streams(
            r#"[{"index":42,"mute":false,
            "volume":{"front-left":{"value":65536},"front-right":{"value":32768}},
            "properties":{"application.name":"Firefox","media.name":"Music"}}]"#,
        )
        .unwrap();
        assert_eq!(d[0].name, "42");
        assert_eq!(d[0].description, "Firefox");
        let c = d[0].channels.clone();
        apply_stream(&mut d[0], &Action::StreamVolume("42".into(), c, 50));
        assert_eq!(d[0].volume(), 50);
        apply_stream(&mut d[0], &Action::StreamMute("42".into(), true));
        assert!(d[0].muted);
    }
}

mod app_mixer_tests {
    use super::*;
    #[test]
    fn groups_browser_streams_and_attributes_engine_by_pid() {
        let streams = vec![
            Device {
                name: "1".into(),
                description: "Zen".into(),
                app_binary: "zen".into(),
                app_pid: "123".into(),
                ..Default::default()
            },
            Device {
                name: "2".into(),
                description: "Zen".into(),
                ..Default::default()
            },
            Device {
                name: "3".into(),
                description: "WEBRTC VoiceEngine".into(),
                app_pid: "123".into(),
                ..Default::default()
            },
            Device {
                name: "4".into(),
                description: "dota2".into(),
                ..Default::default()
            },
        ];
        let g = group_streams(&streams);
        assert_eq!(g.len(), 2);
        let zen = g.iter().find(|g| g.title == "Zen Browser").unwrap();
        assert_eq!(zen.members, vec![1, 2, 3]);
    }
}

mod app_identity_tests {
    use super::*;
    #[test]
    fn enriches_missing_id_and_keeps_unattributed_engine_separate() {
        let streams = vec![
            Device {
                name: "1".into(),
                description: "Zen".into(),
                app_id: "app.zen_browser.zen".into(),
                app_binary: "zen".into(),
                ..Default::default()
            },
            Device {
                name: "2".into(),
                description: "Zen".into(),
                app_binary: "zen".into(),
                ..Default::default()
            },
            Device {
                name: "3".into(),
                description: "WEBRTC VoiceEngine".into(),
                ..Default::default()
            },
        ];
        let g = group_streams(&streams);
        assert_eq!(g.len(), 2);
        assert_eq!(
            g.iter().find(|g| g.title == "Zen Browser").unwrap().members,
            vec![1, 2]
        );
    }
}

mod notification_mixer_tests {
    use super::*;
    #[test]
    fn excludes_notifications_and_preview_without_hiding_app_playback() {
        let streams = parse_streams(r#"[
            {"index": 1, "properties": {"application.name": "Firefox", "media.role": "event", "media.name": "Message received"}},
            {"index": 2, "properties": {"application.name": "Firefox", "media.name": "Music", "media.role": "music"}},
            {"index": 3, "properties": {"media.role": "Notification", "application.name": "System Sounds"}},
            {"index": 4, "properties": {"application.name": "pacat", "media.name": "hks-shell.alert-preview"}},
            {"index": 5, "properties": {"application.name": "pacat", "media.name": "Other playback"}},
            {"index": 6, "properties": {"media.role": "event"}},
            {"index": 7, "properties": {"application.name": "pacat", "hks-shell.internal-sound": "1"}},
            {"index": 8, "properties": {"media.name": "hks-shell.channel-test"}},
            {"index": 9, "properties": {"application.name": "System Sounds"}},
            {"index": 10, "properties": {"event.id": "message-new-instant"}},
            {"index": 11, "properties": {"module-stream-restore.id": "sink-input-by-media-role:event"}},
            {"index": 12, "properties": {"application.name": "Discord", "media.role": "communication", "application.id": "com.discordapp.Discord"}},
            {"index": 13, "properties": {"application.name": "System Notifications"}},
            {"index": 14, "properties": {"media.role": "system"}}
        ]"#).unwrap();
        assert_eq!(
            streams.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            vec!["2", "5", "12"]
        );
        let groups = group_streams(&streams);
        assert_eq!(groups.len(), 3);
        assert_eq!(
            groups
                .iter()
                .find(|g| g.title == "Firefox")
                .unwrap()
                .members,
            vec![2]
        );
        assert_eq!(streams[2].app_id, "com.discordapp.Discord");
    }
}
