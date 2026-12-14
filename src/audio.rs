//! Pulse-compatible sound controls. All server I/O runs off the Wayland thread.
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub description: String,
    pub channels: Vec<(String, u32)>,
    pub muted: bool,
    pub app_id: String,
    pub app_binary: String,
    pub app_pid: String,
    pub app_icon: String,
    pub media_name: String,
}
impl Device {
    pub fn volume(&self) -> u32 {
        ((u64::from(self.channels.iter().map(|(_, v)| *v).max().unwrap_or(0)) * 100 + 32768)
            / 65536) as u32
    }
    pub fn stereo(&self) -> bool {
        self.channels.len() == 2
            && self.channels[0].0 == "front-left"
            && self.channels[1].0 == "front-right"
    }
    pub fn balance(&self) -> f32 {
        if !self.stereo() {
            return 0.5;
        }
        let l = self.channels[0].1 as f32;
        let r = self.channels[1].1 as f32;
        let m = l.max(r);
        if m == 0.0 {
            0.5
        } else {
            (1.0 + (r - l) / m) * 0.5
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub streams: Vec<Device>,
    pub stream_error: Option<String>,
    pub output: String,
    pub input: String,
    pub server: String,
    pub error: Option<String>,
}
impl Snapshot {
    pub fn device(&self, input: bool) -> Option<&Device> {
        let (list, name) = if input {
            (&self.inputs, &self.input)
        } else {
            (&self.outputs, &self.output)
        };
        list.iter().find(|d| &d.name == name)
    }
}
fn run(args: &[&str]) -> Result<String, String> {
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
fn parse_devices(text: &str, input: bool) -> Vec<Device> {
    let mut list = Vec::new();
    let mut d = Device::default();
    let finish = |d: &mut Device, list: &mut Vec<Device>| {
        if !d.name.is_empty() && !(input && d.name.ends_with(".monitor")) {
            list.push(std::mem::take(d));
        } else {
            *d = Device::default();
        }
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Sink #") || t.starts_with("Source #") {
            finish(&mut d, &mut list);
        } else if let Some(v) = t.strip_prefix("Name: ") {
            d.name = v.into();
        } else if let Some(v) = t.strip_prefix("Description: ") {
            d.description = v.into();
        } else if let Some(v) = t.strip_prefix("Mute: ") {
            d.muted = v == "yes";
        } else if let Some(v) = t.strip_prefix("Volume: ") {
            d.channels = v
                .split(',')
                .filter_map(|s| {
                    let (name, value) = s.trim().split_once(':')?;
                    Some((name.into(), value.split_whitespace().next()?.parse().ok()?))
                })
                .collect();
        }
    }
    finish(&mut d, &mut list);
    list
}
// Internal effects and output probes never belong to the application mixer.
const INTERNAL_SOUND_PROPERTY: &str = "hks-shell.internal-sound";
const ALERT_STREAM: &str = "hks-shell.alert-preview";
const CHANNEL_TEST_STREAM: &str = "hks-shell.channel-test";
// Stream names are numeric Pulse sink-input IDs, not device names.
fn parse_streams(text: &str) -> Vec<Device> {
    let mut list = Vec::new();
    let mut d = Device::default();
    let mut app = String::new();
    let mut media = String::new();
    let mut role = String::new();
    let mut event = false;
    let mut internal = false;
    fn finish(
        list: &mut Vec<Device>,
        d: &mut Device,
        app: &mut String,
        media: &mut String,
        role: &mut String,
        event: &mut bool,
        internal: &mut bool,
    ) {
        // Use stream metadata, not a blanket filter of the application or pacat binary.
        let notification = *event
            || *internal
            || role.eq_ignore_ascii_case("event")
            || role.eq_ignore_ascii_case("notification")
            || role.eq_ignore_ascii_case("system")
            || app.eq_ignore_ascii_case("System Sounds")
            || app.eq_ignore_ascii_case("System Notifications")
            || matches!(media.as_str(), ALERT_STREAM | CHANNEL_TEST_STREAM);
        if !d.name.is_empty() && !notification {
            d.description = if !app.is_empty() {
                std::mem::take(app)
            } else if !media.is_empty() {
                media.clone()
            } else {
                format!("Audio stream {}", d.name)
            };
            d.media_name = media.clone();
            list.push(std::mem::take(d));
        } else {
            *d = Device::default();
        }
        app.clear();
        media.clear();
        role.clear();
        *event = false;
        *internal = false;
    }
    for line in text.lines() {
        let t = line.trim();
        if let Some(id) = t.strip_prefix("Sink Input #") {
            finish(
                &mut list,
                &mut d,
                &mut app,
                &mut media,
                &mut role,
                &mut event,
                &mut internal,
            );
            if id.parse::<u32>().is_ok() {
                d.name = id.into();
            }
        } else if let Some(v) = t.strip_prefix("Mute: ") {
            d.muted = v == "yes";
        } else if let Some(v) = t.strip_prefix("Volume: ") {
            d.channels = v
                .split(',')
                .filter_map(|s| {
                    let (name, value) = s.trim().split_once(':')?;
                    Some((name.into(), value.split_whitespace().next()?.parse().ok()?))
                })
                .collect();
        } else if let Some(v) = t.strip_prefix("application.name = ") {
            app = v.trim_matches('"').into();
        } else if let Some(v) = t.strip_prefix("media.name = ") {
            media = v.trim_matches('"').into();
        } else if let Some(v) = t.strip_prefix("media.role = ") {
            role = v.trim_matches('"').into();
        } else if let Some(v) = t.strip_prefix("event.id = ") {
            event = !v.trim_matches('"').is_empty();
        } else if let Some((key, value)) = t.split_once(" = ") {
            if key == INTERNAL_SOUND_PROPERTY {
                internal = value.trim_matches('"') == "1";
            } else if key == "module-stream-restore.id"
                && value.trim_matches('"') == "sink-input-by-media-role:event"
            {
                event = true;
            } else if key == "application.id" {
                d.app_id = value.trim_matches('"').into();
            } else if key == "application.process.binary" {
                d.app_binary = value.trim_matches('"').into();
            } else if key == "application.process.id" {
                d.app_pid = value.trim_matches('"').into();
            } else if key == "application.icon_name" {
                d.app_icon = value.trim_matches('"').into();
            }
        }
    }
    finish(
        &mut list,
        &mut d,
        &mut app,
        &mut media,
        &mut role,
        &mut event,
        &mut internal,
    );
    list.sort_by_key(|d| d.name.parse::<u32>().unwrap_or(0));
    list
}
#[derive(Clone, Debug)]
pub struct AppGroup {
    pub key: u64,
    pub title: String,
    pub icon: String,
    pub members: Vec<u32>,
}
fn generic_name(n: &str) -> bool {
    let n = n.to_lowercase();
    n.contains("voiceengine")
        || n == "webrtc"
        || n == "audio stream"
        || n.starts_with("audio stream ")
}
fn canonical(s: &str) -> String {
    let s = s.trim().to_ascii_lowercase();
    let s = s
        .rsplit('/')
        .next()
        .unwrap_or(&s)
        .trim_end_matches(".desktop");
    match s {
        "zen" | "zen-bin" | "zen-browser" | "app.zen_browser.zen" => "zen".into(),
        "dota2" | "dota 2" => "dota2".into(),
        "discord" | "discordcanary" | "com.discordapp.discord" => "discord".into(),
        _ => s.to_owned(),
    }
}
fn identity(d: &Device) -> String {
    if !d.app_id.is_empty() {
        format!("app:{}", canonical(&d.app_id))
    } else if !d.app_binary.is_empty() {
        format!("app:{}", canonical(&d.app_binary))
    } else if !generic_name(&d.description) {
        format!("app:{}", canonical(&d.description))
    } else {
        format!("stream:{}", d.name)
    }
}
fn app_title(d: &Device) -> String {
    let raw = if generic_name(&d.description) && !d.app_binary.is_empty() {
        d.app_binary.as_str()
    } else {
        d.description.as_str()
    };
    match canonical(raw).as_str() {
        "zen" => "Zen Browser".into(),
        "dota2" => "Dota 2".into(),
        "discord" => "Discord".into(),
        _ => {
            if generic_name(raw) {
                "Voice / audio stream".into()
            } else {
                raw.to_owned()
            }
        }
    }
}
pub fn group_streams(streams: &[Device]) -> Vec<AppGroup> {
    use std::{
        collections::BTreeMap,
        hash::{Hash, Hasher},
    };
    let mut groups: BTreeMap<String, AppGroup> = BTreeMap::new();
    for d in streams {
        let Ok(id) = d.name.parse::<u32>() else {
            continue;
        };
        // WebRTC often labels streams with an engine name. Attribute only
        // using matching process identity, never guess from the engine label.
        // Resolve incomplete metadata to a unique richer identity. An
        // engine name alone is not sufficient evidence of ownership.
        let owner = if d.app_id.is_empty() || generic_name(&d.description) {
            let mut candidates = streams
                .iter()
                .filter(|other| {
                    !generic_name(&other.description)
                        && (d.app_id.is_empty() || canonical(&d.app_id) == canonical(&other.app_id))
                        && ((!d.app_pid.is_empty() && d.app_pid == other.app_pid)
                            || (!d.app_binary.is_empty()
                                && canonical(&d.app_binary) == canonical(&other.app_binary))
                            || (!generic_name(&d.description)
                                && canonical(&d.description) == canonical(&other.description)))
                })
                .filter(|other| !other.app_id.is_empty() || !other.app_binary.is_empty())
                .collect::<Vec<_>>();
            if !d.app_pid.is_empty() && candidates.iter().any(|o| o.app_pid == d.app_pid) {
                candidates.retain(|o| o.app_pid == d.app_pid);
            }
            if candidates.iter().any(|o| !o.app_id.is_empty()) {
                candidates.retain(|o| !o.app_id.is_empty());
            }
            candidates
                .first()
                .copied()
                .filter(|first| {
                    candidates
                        .iter()
                        .all(|other| identity(other) == identity(first))
                })
                .unwrap_or(d)
        } else {
            d
        };
        let key = identity(owner);
        let entry = groups.entry(key.clone()).or_insert_with(|| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut h);
            let icon = if !owner.app_icon.is_empty() {
                owner.app_icon.clone()
            } else if !owner.app_id.is_empty() {
                owner.app_id.clone()
            } else if !owner.app_binary.is_empty() {
                owner.app_binary.clone()
            } else {
                canonical(&owner.description)
            };
            AppGroup {
                key: h.finish(),
                title: app_title(owner),
                icon,
                members: Vec::new(),
            }
        });
        entry.members.push(id);
    }
    let mut groups = groups.into_values().collect::<Vec<_>>();
    groups.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then(a.key.cmp(&b.key))
    });
    groups
}
fn snapshot() -> Result<Snapshot, String> {
    let info = run(&["info"])?;
    let value = |key: &str| {
        info.lines()
            .find_map(|l| l.strip_prefix(key))
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let (streams, stream_error) = match run(&["list", "sink-inputs"]) {
        Ok(s) => (parse_streams(&s), None),
        Err(e) => (Vec::new(), Some(e)),
    };
    Ok(Snapshot {
        streams,
        stream_error,
        outputs: parse_devices(&run(&["list", "sinks"])?, false),
        inputs: parse_devices(&run(&["list", "sources"])?, true),
        output: value("Default Sink:"),
        input: value("Default Source:"),
        server: value("Server Name:"),
        error: None,
    })
}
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
fn scaled_channels(channels: &[(String, u32)], v: u32) -> Vec<(String, u32)> {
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
fn same_slider(a: &Action, b: &Action) -> bool {
    match (a, b) {
        (Action::Volume(i, n, _, _), Action::Volume(j, m, _, _)) => i == j && n == m,
        (Action::Balance(n, _, _), Action::Balance(m, _, _)) => n == m,
        (Action::StreamVolume(n, _, _), Action::StreamVolume(m, _, _)) => n == m,
        (Action::AppVolume(n, _, _), Action::AppVolume(m, _, _)) => n == m,
        _ => false,
    }
}
fn slider(a: &Action) -> bool {
    matches!(
        a,
        Action::Volume(..) | Action::Balance(..) | Action::StreamVolume(..) | Action::AppVolume(..)
    )
}
fn apply_display(d: &mut Device, input: bool, action: &Action) {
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
fn apply_stream(d: &mut Device, action: &Action) {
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
fn apply(action: Action) -> Result<(), String> {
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
struct Meter(Child);
impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn meter(name: &str, peak: Arc<AtomicU8>) -> Result<Meter, String> {
    let mut child = Command::new("parec")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=8000",
            "--channels=1",
            "--latency-msec=40",
            "--device",
            name,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut pipe = child.stdout.take().ok_or("Microphone stream unavailable")?;
    std::thread::spawn(move || {
        let mut buf = [0u8; 640];
        while pipe.read_exact(&mut buf).is_ok() {
            let max = buf
                .chunks_exact(2)
                .map(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs() as u32)
                .max()
                .unwrap_or(0);
            peak.store((max * 100 / 32768).min(100) as u8, Ordering::Relaxed);
        }
        peak.store(0, Ordering::Relaxed);
    });
    Ok(Meter(child))
}
// Independent readers and writers: a slow discovery query must never
// sit ahead of a mute command. Revisions reject snapshots begun before a write.
enum Update {
    Snapshot(u64, Snapshot),
    Ack(u64, Action, Option<String>),
}
pub struct Audio {
    tx: Sender<(u64, Action)>,
    rx: Receiver<Update>,
    pub state: Snapshot,
    pub ready: bool,
    pub command_error: Option<String>,
    peak: Arc<AtomicU8>,
    pub measuring: bool,
    active: Arc<Mutex<Option<Meter>>>,
    wanted: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    meter_source: Option<String>,
    next: u64,
    confirmed: u64,
    snapshot_revision: u64,
    pending_mutes: Vec<(bool, String, u64, bool)>,
    pending_sliders: Vec<(u64, Action)>,
    pending_devices: Vec<(bool, u64, String)>,
    pending_stream_mutes: Vec<(u64, Action)>,
}
impl Drop for Audio {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        self.wanted.store(false, Ordering::Release);
        // Guarantee capture ends on window close, even if a command is queued.
        self.active.lock().unwrap().take();
    }
}
impl Audio {
    pub fn new() -> Self {
        let (tx, commands) = mpsc::channel::<(u64, Action)>();
        let (updates, rx) = mpsc::channel();
        let (refresh, refresh_rx) = mpsc::sync_channel::<()>(1);
        let peak = Arc::new(AtomicU8::new(0));
        let thread_peak = peak.clone();
        let active = Arc::new(Mutex::new(None::<Meter>));
        let wanted = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let revision = Arc::new(AtomicU64::new(0));
        let reader_revision = revision.clone();
        let reader_alive = alive.clone();
        let reader_updates = updates.clone();
        let subscription_refresh = refresh.clone();
        std::thread::spawn(move || {
            // Event-driven external changes, with a slow fallback if the
            // server disappears or subscribe is unavailable.
            let mut subscriber = Command::new("pactl")
                .arg("subscribe")
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok();
            if let Some(stdout) = subscriber.as_mut().and_then(|c| c.stdout.take()) {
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
                            let _ = subscription_refresh.try_send(());
                        }
                    }
                });
            }
            while reader_alive.load(Ordering::Acquire) {
                let before = reader_revision.load(Ordering::Acquire);
                let state = snapshot().unwrap_or_else(|e| Snapshot {
                    error: Some(e),
                    ..Default::default()
                });
                if !reader_alive.load(Ordering::Acquire) {
                    break;
                }
                if before == reader_revision.load(Ordering::Acquire)
                    && reader_updates
                        .send(Update::Snapshot(before, state))
                        .is_err()
                {
                    break;
                }
                match refresh_rx.recv_timeout(Duration::from_secs(2)) {
                    Ok(()) => {
                        std::thread::sleep(Duration::from_millis(45));
                        while refresh_rx.try_recv().is_ok() {}
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            if let Some(mut child) = subscriber {
                let _ = child.kill();
                let _ = child.wait();
            }
        });
        let worker_active = active.clone();
        let worker_wanted = wanted.clone();
        let worker_alive = alive.clone();
        std::thread::spawn(move || {
            let mut deferred = None;
            loop {
                let Some((mut id, mut action)) = deferred.take().or_else(|| commands.recv().ok())
                else {
                    break;
                };
                if !worker_alive.load(Ordering::Acquire) {
                    break;
                }
                // Collapse superseded slider values, without reordering mute,
                // device selection, or different slider controls.
                if slider(&action) {
                    while let Ok((next_id, next_action)) = commands.try_recv() {
                        if same_slider(&action, &next_action) {
                            id = next_id;
                            action = next_action;
                        } else {
                            deferred = Some((next_id, next_action));
                            break;
                        }
                    }
                }
                let error = match &action {
                    Action::Meter(name) => {
                        let mut active = worker_active.lock().unwrap();
                        active.take();
                        thread_peak.store(0, Ordering::Relaxed);
                        if let Some(name) = name {
                            if worker_alive.load(Ordering::Acquire)
                                && worker_wanted.load(Ordering::Acquire)
                            {
                                match meter(name, thread_peak.clone()) {
                                    Ok(m) => {
                                        *active = Some(m);
                                        None
                                    }
                                    Err(e) => Some(e),
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    _ => {
                        if matches!(
                            &action,
                            Action::Device(true, _) | Action::Mute(true, _, true)
                        ) {
                            worker_active.lock().unwrap().take();
                        }
                        apply(action.clone()).err()
                    }
                };
                revision.store(id, Ordering::Release);
                if updates.send(Update::Ack(id, action, error)).is_err() {
                    break;
                }
                let _ = refresh.try_send(());
            }
            worker_active.lock().unwrap().take();
        });
        Self {
            tx,
            rx,
            state: Snapshot::default(),
            ready: false,
            command_error: None,
            peak,
            measuring: false,
            active,
            wanted,
            alive,
            meter_source: None,
            next: 0,
            confirmed: 0,
            snapshot_revision: 0,
            pending_mutes: Vec::new(),
            pending_sliders: Vec::new(),
            pending_devices: Vec::new(),
            pending_stream_mutes: Vec::new(),
        }
    }
    pub fn send(&mut self, a: Action) -> u64 {
        self.next += 1;
        let id = self.next;
        if slider(&a) {
            self.pending_sliders
                .retain(|(_, old)| !same_slider(old, &a));
            self.pending_sliders.push((id, a.clone()));
        }
        if let Action::Device(input, name) = &a {
            self.pending_devices.retain(|(i, _, _)| i != input);
            self.pending_devices.push((*input, id, name.clone()));
        }
        if let Action::StreamMute(name, _) = &a {
            self.pending_stream_mutes
                .retain(|(_, old)| !matches!(old,Action::StreamMute(n,_) if n==name));
            self.pending_stream_mutes.push((id, a.clone()));
        }
        if let Action::AppMute(key, _, _) = &a {
            self.pending_stream_mutes
                .retain(|(_, old)| !matches!(old,Action::AppMute(k,_,_) if k==key));
            self.pending_stream_mutes.push((id, a.clone()));
        }
        let _ = self.tx.send((id, a));
        id
    }
    pub fn requested_device(&self, input: bool) -> &str {
        self.pending_devices
            .iter()
            .find(|(i, _, _)| *i == input)
            .map(|(_, _, name)| name.as_str())
            .unwrap_or(if input {
                self.state.input.as_str()
            } else {
                self.state.output.as_str()
            })
    }
    pub fn device_pending(&self, input: bool) -> bool {
        self.pending_devices.iter().any(|(i, _, _)| *i == input)
    }
    pub fn display_stream(&self, id: u32) -> Option<Device> {
        let mut d = self
            .state
            .streams
            .iter()
            .find(|d| d.name.parse::<u32>().ok() == Some(id))?
            .clone();
        let mut pending = self
            .pending_sliders
            .iter()
            .chain(self.pending_stream_mutes.iter())
            .collect::<Vec<_>>();
        pending.sort_by_key(|(id, _)| *id);
        for (_, a) in pending {
            apply_stream(&mut d, a);
        }
        Some(d)
    }
    pub fn app_groups(&self) -> Vec<AppGroup> {
        group_streams(&self.state.streams)
    }
    pub fn app_members(&self, key: u64) -> Vec<Device> {
        self.app_groups()
            .into_iter()
            .find(|g| g.key == key)
            .map(|g| {
                g.members
                    .into_iter()
                    .filter_map(|id| self.display_stream(id))
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn display_device(&self, input: bool) -> Option<Device> {
        let mut d = self.state.device(input)?.clone();
        for (_, a) in &self.pending_sliders {
            apply_display(&mut d, input, a);
        }
        Some(d)
    }
    pub fn muted(&self, input: bool) -> bool {
        self.state.device(input).is_some_and(|d| {
            self.pending_mutes
                .iter()
                .rev()
                .find(|(i, name, _, _)| *i == input && name == &d.name)
                .map_or(d.muted, |(_, _, _, v)| *v)
        })
    }
    pub fn toggle_mute(&mut self, input: bool) {
        let Some(d) = self.state.device(input) else {
            return;
        };
        let name = d.name.clone();
        let on = !self.muted(input);
        if input && on && self.measuring {
            self.stop_meter();
        }
        let id = self.send(Action::Mute(input, name.clone(), on));
        self.pending_mutes
            .retain(|(i, n, _, _)| *i != input || n != &name);
        self.pending_mutes.push((input, name, id, on));
    }
    pub fn stop_meter(&mut self) {
        self.wanted.store(false, Ordering::Release);
        self.measuring = false;
        self.meter_source = None;
        self.peak.store(0, Ordering::Relaxed);
        self.send(Action::Meter(None));
    }
    pub fn toggle_meter(&mut self) {
        if self.measuring {
            self.stop_meter();
        } else if let Some(d) = self.state.device(true) {
            if !self.muted(true) {
                let name = d.name.clone();
                self.measuring = true;
                self.meter_source = Some(name.clone());
                self.wanted.store(true, Ordering::Release);
                self.send(Action::Meter(Some(name)));
            }
        }
    }
    pub fn level(&self) -> u8 {
        if self.measuring {
            self.peak.load(Ordering::Relaxed)
        } else {
            0
        }
    }
    pub fn pending(&self) -> bool {
        self.confirmed < self.next
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(update) = self.rx.try_recv() {
            match update {
                Update::Snapshot(rev, s)
                    if rev >= self.confirmed && rev >= self.snapshot_revision =>
                {
                    self.snapshot_revision = rev;
                    changed |= !self.ready || s != self.state;
                    self.ready = true;
                    self.state = s;
                }
                Update::Snapshot(_, _) => {}
                Update::Ack(id, action, error) => {
                    self.confirmed = self.confirmed.max(id);
                    changed = true;
                    if slider(&action) {
                        if error.is_none() && self.snapshot_revision <= id {
                            for d in &mut self.state.outputs {
                                apply_display(d, false, &action);
                            }
                            for d in &mut self.state.inputs {
                                apply_display(d, true, &action);
                            }
                            for d in &mut self.state.streams {
                                apply_stream(d, &action);
                            }
                        }
                        self.pending_sliders.retain(|(seq, _)| *seq > id);
                    }
                    if matches!(&action, Action::StreamMute(..) | Action::AppMute(..)) {
                        if error.is_none() && self.snapshot_revision <= id {
                            for d in &mut self.state.streams {
                                apply_stream(d, &action);
                            }
                        }
                        self.pending_stream_mutes.retain(|(seq, _)| *seq != id);
                    }
                    if let Action::Device(input, name) = &action {
                        if error.is_none() && self.snapshot_revision <= id {
                            if *input {
                                self.state.input = name.clone();
                            } else {
                                self.state.output = name.clone();
                            }
                        }
                        self.pending_devices.retain(|(_, seq, _)| *seq != id);
                    }
                    if let Action::Mute(input, name, on) = &action {
                        // Successful acknowledgements update the confirmed value
                        // immediately. Failed ones remove the optimistic overlay.
                        if error.is_none() && self.snapshot_revision <= id {
                            let list = if *input {
                                &mut self.state.inputs
                            } else {
                                &mut self.state.outputs
                            };
                            if let Some(d) = list.iter_mut().find(|d| &d.name == name) {
                                d.muted = *on;
                            }
                        }
                        self.pending_mutes.retain(|(_, _, seq, _)| *seq != id);
                    }
                    if !matches!(&action, Action::Meter(None)) {
                        if error.is_some() && matches!(&action, Action::Meter(Some(_))) {
                            self.stop_meter();
                        }
                        self.command_error = error;
                    }
                }
            }
        }
        if self.measuring
            && (self.state.error.is_some()
                || self.muted(true)
                || self
                    .state
                    .device(true)
                    .is_none_or(|d| Some(&d.name) != self.meter_source.as_ref()))
        {
            self.stop_meter();
            changed = true;
        }
        changed
    }
}
// A short, quiet stereo probe, routed explicitly to the selected sink.
// It does not alter system volume, mute or balance.
fn play_channel(name: String, right: bool) -> Result<(), String> {
    let mut child = Command::new("timeout")
        .args([
            "--kill-after=1s",
            "2s",
            "pacat",
            "--playback",
            "--raw",
            "--format=s16le",
            "--rate=22050",
            "--channels=2",
            "--channel-map=front-left,front-right",
            "--volume=32768",
            "--stream-name",
            CHANNEL_TEST_STREAM,
            "--property",
            &format!("{INTERNAL_SOUND_PROPERTY}=1"),
            "--device",
            &name,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        if let Some(mut stdin) = child.stdin.take() {
            let mut bytes = Vec::with_capacity(22050);
            for i in 0..5512 {
                let t = i as f32 / 22050.0;
                let env = (t / 0.025).min(1.0) * ((0.25 - t) / 0.07).clamp(0.0, 1.0);
                let sample = ((t * 660.0 * std::f32::consts::TAU).sin() * env * 3500.0) as i16;
                let (l, r) = if right {
                    (0_i16, sample)
                } else {
                    (sample, 0_i16)
                };
                bytes.extend(l.to_le_bytes());
                bytes.extend(r.to_le_bytes());
            }
            let _ = stdin.write_all(&bytes);
        }
        let _ = child.wait();
    });
    Ok(())
}
pub fn play(prefs: &crate::config::Sound) {
    if prefs.alert_sound == "none" || prefs.alert_volume == 0 {
        return;
    }
    let frequency = match prefs.alert_sound.as_str() {
        "glass" => 880.0,
        "pop" => 420.0,
        _ => 660.0,
    };
    let volume = prefs.alert_volume.min(100) * 65536 / 100;
    std::thread::spawn(move || {
        let Ok(mut child) = Command::new("timeout")
            .args([
                "2s",
                "pacat",
                "--playback",
                "--raw",
                "--format=s16le",
                "--rate=22050",
                "--channels=1",
                "--stream-name",
                ALERT_STREAM,
                "--property",
                &format!("{INTERNAL_SOUND_PROPERTY}=1"),
                &format!("--volume={volume}"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let mut data = Vec::with_capacity(4000);
            for i in 0..2205 {
                let t = i as f32 / 22050.0;
                let env = (1.0 - t / 0.1).max(0.0).powi(2);
                let sample = ((t * frequency * std::f32::consts::TAU).sin() * env * 5000.0) as i16;
                data.extend(sample.to_le_bytes());
            }
            let _ = stdin.write_all(&data);
        }
        let _ = child.wait();
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn devices_and_balance() {
        let d = parse_devices(
            "Sink #2\n Name: sink.a\n Description: Speakers\n Mute: no\n Volume: front-left: 32768 / 50% / 0 dB, front-right: 65536 / 100% / 0 dB\n",
            false,
        );
        assert_eq!(d[0].description, "Speakers");
        assert_eq!(d[0].volume(), 100);
        assert!(d[0].stereo());
        assert_eq!(d[0].balance(), 0.75);
        assert!(parse_devices("Source #1\n Name: sink.a.monitor\n", true).is_empty());
    }
}

#[cfg(test)]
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
        let mut audio = Audio {
            tx,
            rx,
            state: snapshot.clone(),
            ready: true,
            command_error: None,
            peak: Arc::new(AtomicU8::new(0)),
            measuring: false,
            active: Arc::new(Mutex::new(None)),
            wanted: Arc::new(AtomicBool::new(false)),
            alive: Arc::new(AtomicBool::new(true)),
            meter_source: None,
            next: 0,
            confirmed: 0,
            snapshot_revision: 0,
            pending_mutes: Vec::new(),
            pending_sliders: Vec::new(),
            pending_devices: Vec::new(),
            pending_stream_mutes: Vec::new(),
        };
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

#[cfg(test)]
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

#[cfg(test)]
mod mixer_tests {
    use super::*;
    #[test]
    fn parses_playback_stream_and_optimistic_controls() {
        let mut d = parse_streams(
            "Sink Input #42\n Mute: no\n Volume: front-left: 65536 / 100% / 0 dB, front-right: 32768 / 50% / 0 dB\n Properties:\n application.name = \"Firefox\"\n media.name = \"Music\"\n",
        );
        assert_eq!(d[0].name, "42");
        assert_eq!(d[0].description, "Firefox");
        let c = d[0].channels.clone();
        apply_stream(&mut d[0], &Action::StreamVolume("42".into(), c, 50));
        assert_eq!(d[0].volume(), 50);
        apply_stream(&mut d[0], &Action::StreamMute("42".into(), true));
        assert!(d[0].muted);
    }
}

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
mod notification_mixer_tests {
    use super::*;
    #[test]
    fn excludes_notifications_and_preview_without_hiding_app_playback() {
        let streams = parse_streams(concat!(
            "Sink Input #1\n application.name = \"Firefox\"\n media.role = \"event\"\n media.name = \"Message received\"\n",
            "Sink Input #2\n application.name = \"Firefox\"\n media.name = \"Music\"\n media.role = \"music\"\n",
            "Sink Input #3\n media.role = \"Notification\"\n application.name = \"System Sounds\"\n",
            "Sink Input #4\n application.name = \"pacat\"\n media.name = \"hks-shell.alert-preview\"\n",
            "Sink Input #5\n application.name = \"pacat\"\n media.name = \"Other playback\"\n",
            "Sink Input #6\n media.role = \"event\"\n",
            "Sink Input #7\n application.name = \"pacat\"\n hks-shell.internal-sound = \"1\"\n",
            "Sink Input #8\n media.name = \"hks-shell.channel-test\"\n",
            "Sink Input #9\n application.name = \"System Sounds\"\n",
            "Sink Input #10\n event.id = \"message-new-instant\"\n",
            "Sink Input #11\n module-stream-restore.id = \"sink-input-by-media-role:event\"\n",
            "Sink Input #12\n application.name = \"Discord\"\n media.role = \"communication\"\n application.id = \"com.discordapp.Discord\"\n",
            "Sink Input #13\n application.name = \"System Notifications\"\n",
            "Sink Input #14\n media.role = \"system\"\n"
        ));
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
