//! PulseAudio JSON protocol and event subscription.
use super::playback::{ALERT_STREAM, CHANNEL_TEST_STREAM, INTERNAL_SOUND_PROPERTY};
use super::{Device, Snapshot};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
pub(super) fn run(args: &[&str]) -> Result<String, String> {
    let out = Command::new("timeout")
        .args(["--kill-after=1s", "2s", "pactl"])
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if msg.is_empty() {
            format!("pactl failed: {}", out.status)
        } else {
            msg
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
// Internal effects and output probes never belong to the application mixer.
#[derive(serde::Deserialize)]
struct ServerInfo {
    default_sink_name: Option<String>,
    default_source_name: Option<String>,
    server_name: String,
}

fn decode<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("Invalid pactl JSON: {e}"))
}

fn channels(row: &serde_json::Value) -> Result<Vec<(String, u32)>, String> {
    let Some(volume) = row.get("volume").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    // pactl writes one object member per channel, in server order. Keep
    // this order for multichannel writes instead of sorting by key.
    volume
        .as_object()
        .ok_or("Invalid pactl volume")?
        .iter()
        .map(|(channel, value)| {
            let n = value["value"]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or("Invalid pactl channel volume")?;
            Ok((channel.clone(), n))
        })
        .collect()
}

pub(super) fn parse_devices(text: &str, input: bool) -> Result<Vec<Device>, String> {
    let rows: Vec<serde_json::Value> = decode(text)?;
    let mut devices = Vec::new();
    for row in rows {
        let name = row["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing pactl device name")?;
        if input && (name.ends_with(".monitor") || row["properties"]["device.class"] == "monitor") {
            continue;
        }
        devices.push(Device {
            name: name.into(),
            description: row["description"].as_str().unwrap_or(name).into(),
            muted: row["mute"].as_bool().ok_or("Missing pactl mute state")?,
            channels: channels(&row)?,
            ..Device::default()
        });
    }
    Ok(devices)
}

pub(super) fn parse_streams(text: &str) -> Result<Vec<Device>, String> {
    let rows: Vec<serde_json::Value> = decode(text)?;
    let mut streams = Vec::new();
    for row in rows {
        let props = &row["properties"];
        let property = |key: &str| props[key].as_str().unwrap_or_default();
        let app = property("application.name");
        let media = property("media.name");
        let role = property("media.role");
        if !property("event.id").is_empty()
            || property(INTERNAL_SOUND_PROPERTY) == "1"
            || property("module-stream-restore.id") == "sink-input-by-media-role:event"
            || ["event", "notification", "system"]
                .iter()
                .any(|r| role.eq_ignore_ascii_case(r))
            || app.eq_ignore_ascii_case("System Sounds")
            || app.eq_ignore_ascii_case("System Notifications")
            || matches!(media, ALERT_STREAM | CHANNEL_TEST_STREAM)
        {
            continue;
        }
        let id = row["index"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or("Invalid pactl stream ID")?;
        let description = [app, media]
            .into_iter()
            .find(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Audio stream {id}"));
        let app_pid = match &props["application.process.id"] {
            serde_json::Value::Number(n) => n.to_string(),
            _ => property("application.process.id").into(),
        };
        streams.push(Device {
            name: id.to_string(),
            description,
            channels: channels(&row)?,
            muted: row["mute"].as_bool().unwrap_or_default(),
            app_id: property("application.id").into(),
            app_binary: property("application.process.binary").into(),
            app_icon: property("application.icon_name").into(),
            app_pid,
            media_name: media.into(),
        });
    }
    streams.sort_by_key(|d| d.name.parse::<u32>().unwrap_or(0));
    Ok(streams)
}

pub(super) fn snapshot() -> Result<Snapshot, String> {
    let info: ServerInfo = decode(&run(&["-f", "json", "info"])?)?;
    let list = |kind: &str| run(&["-f", "json", "list", kind]);
    let (streams, stream_error) = match list("sink-inputs").and_then(|s| parse_streams(&s)) {
        Ok(streams) => (streams, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    Ok(Snapshot {
        streams,
        stream_error,
        outputs: parse_devices(&list("sinks")?, false)?,
        inputs: parse_devices(&list("sources")?, true)?,
        output: info.default_sink_name.unwrap_or_default(),
        input: info.default_source_name.unwrap_or_default(),
        server: info.server_name,
        error: None,
    })
}

// One subscription per open Sound session. EOF wakes the reader even if
// no event arrived, so it can reconnect without a permanent polling timer.
pub(super) struct Subscription {
    child: Child,
    pub(super) live: Arc<AtomicBool>,
}

impl Subscription {
    pub(super) fn start(refresh: mpsc::SyncSender<()>) -> Option<Self> {
        let mut child = Command::new("pactl")
            .arg("subscribe")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let live = Arc::new(AtomicBool::new(true));
        let running = live.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if [
                    " on sink #",
                    " on source #",
                    " on server #",
                    " on card #",
                    " on sink-input #",
                ]
                .iter()
                .any(|kind| line.contains(kind))
                {
                    let _ = refresh.try_send(());
                }
            }
            running.store(false, Ordering::Release);
            let _ = refresh.try_send(());
        });
        Some(Self { child, live })
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
