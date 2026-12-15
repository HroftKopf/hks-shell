//! Share volume and balance calculations between the UI and server commands.
use super::{Device, playback::play_channel, pulse::run};
#[derive(Clone, Debug)]
pub enum Action {
    Device(bool, String),
    Volume(bool, String, Vec<(String, u32)>, u32),
    Mute(bool, String, bool),
    StreamVolume(String, Vec<(String, u32)>, u32),
    StreamMute(String, bool),
    AppVolume(u64, Vec<(String, Vec<(String, u32)>)>, u32),
    AppMute(u64, Vec<String>, bool),
    Balance(String, u32, f32),
    TestChannel(String, bool),
    Meter(Option<String>),
    Refresh,
}
pub(super) fn scaled_channels(channels: &[(String, u32)], v: u32) -> Vec<(String, u32)> {
    let peak = channels.iter().map(|(_, v)| *v).max().unwrap_or(0);
    let target = v.min(100) * 65536 / 100;
    channels
        .iter()
        .map(|(name, v)| {
            (
                name.clone(),
                if peak == 0 {
                    target
                } else {
                    ((u64::from(*v) * u64::from(target) + u64::from(peak) / 2) / u64::from(peak))
                        as u32
                },
            )
        })
        .collect()
}
fn balance_channels(volume: u32, b: f32) -> [u32; 2] {
    let b = b.clamp(0.0, 1.0);
    let v = volume.min(100) as f32;
    [
        (v * (2.0 * (1.0 - b)).min(1.0)).round() as u32,
        (v * (2.0 * b).min(1.0)).round() as u32,
    ]
}
pub(super) fn same_slider(a: &Action, b: &Action) -> bool {
    match (a, b) {
        (Action::Volume(i, n, _, _), Action::Volume(j, m, _, _)) => i == j && n == m,
        (Action::Balance(n, _, _), Action::Balance(m, _, _)) => n == m,
        (Action::StreamVolume(n, _, _), Action::StreamVolume(m, _, _)) => n == m,
        (Action::AppVolume(n, _, _), Action::AppVolume(m, _, _)) => n == m,
        _ => false,
    }
}
pub(super) fn slider(a: &Action) -> bool {
    matches!(
        a,
        Action::Volume(..) | Action::Balance(..) | Action::StreamVolume(..) | Action::AppVolume(..)
    )
}
pub(super) fn apply_display(d: &mut Device, input: bool, action: &Action) {
    match action {
        Action::Volume(i, name, channels, v) if *i == input && *name == d.name => {
            d.channels = scaled_channels(channels, *v);
        }
        Action::Balance(name, v, b) if !input && *name == d.name && d.stereo() => {
            let [l, r] = balance_channels(*v, *b);
            d.channels[0].1 = l * 65536 / 100;
            d.channels[1].1 = r * 65536 / 100;
        }
        _ => {}
    }
}
pub(super) fn apply_stream(d: &mut Device, action: &Action) {
    match action {
        Action::StreamVolume(id, channels, v) if id == &d.name => {
            d.channels = scaled_channels(channels, *v)
        }
        Action::StreamMute(id, on) if id == &d.name => d.muted = *on,
        Action::AppVolume(_, members, v) => {
            if let Some((_, channels)) = members.iter().find(|(id, _)| id == &d.name) {
                d.channels = scaled_channels(channels, *v);
            }
        }
        Action::AppMute(_, members, on) if members.contains(&d.name) => d.muted = *on,
        _ => {}
    }
}
pub(super) fn apply(action: Action) -> Result<(), String> {
    let kind = |input| if input { "source" } else { "sink" };
    match action {
        Action::Device(input, name) => {
            run(&[&format!("set-default-{}", kind(input)), &name])?;
        }
        Action::Volume(input, name, channels, v) => {
            let mut args = vec![format!("set-{}-volume", kind(input)), name];
            if channels.is_empty() {
                args.push((v.min(100) * 65536 / 100).to_string());
            } else {
                args.extend(
                    scaled_channels(&channels, v)
                        .into_iter()
                        .map(|(_, v)| v.to_string()),
                );
            }
            let refs = args.iter().map(String::as_str).collect::<Vec<_>>();
            run(&refs)?;
        }
        Action::Mute(input, name, on) => {
            run(&[
                &format!("set-{}-mute", kind(input)),
                &name,
                if on { "1" } else { "0" },
            ])?;
        }
        Action::Balance(name, volume, b) => {
            let [l, r] = balance_channels(volume, b);
            run(&["set-sink-volume", &name, &format!("{l}%"), &format!("{r}%")])?;
        }
        Action::StreamVolume(id, channels, v) => {
            let mut args = vec!["set-sink-input-volume".to_owned(), id];
            if channels.is_empty() {
                args.push(format!("{}%", v.min(100)));
            } else {
                args.extend(
                    scaled_channels(&channels, v)
                        .into_iter()
                        .map(|(_, v)| v.to_string()),
                );
            }
            let refs = args.iter().map(String::as_str).collect::<Vec<_>>();
            run(&refs)?;
        }
        Action::StreamMute(id, on) => {
            run(&["set-sink-input-mute", &id, if on { "1" } else { "0" }])?;
        }
        Action::AppVolume(_, members, v) => {
            let mut error = None;
            for (id, channels) in members {
                if let Err(e) = apply(Action::StreamVolume(id, channels, v)) {
                    error = Some(e);
                }
            }
            if let Some(e) = error {
                return Err(e);
            }
        }
        Action::AppMute(_, members, on) => {
            let mut error = None;
            for id in members {
                if let Err(e) = apply(Action::StreamMute(id, on)) {
                    error = Some(e);
                }
            }
            if let Some(e) = error {
                return Err(e);
            }
        }
        Action::TestChannel(name, right) => play_channel(name, right)?,
        _ => {}
    }
    Ok(())
}
