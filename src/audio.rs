//! Pulse-compatible sound controls. All server I/O runs off the Wayland thread.

mod controls;
mod mixer;
mod playback;
mod pulse;
#[cfg(test)]
mod tests;
mod workers;

pub use controls::Action;
use controls::{apply_display, apply_stream, same_slider, slider};
use mixer::{AppGroup, group_streams};
use playback::Meter;
pub use playback::play;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, Ordering},
    mpsc::{self, Receiver, Sender},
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
// Independent readers and writers: a slow discovery query must never
// sit ahead of a mute command. Revisions reject snapshots begun before a write.
enum Update {
    Snapshot(u64, Snapshot),
    Ack(u64, Action, Option<String>),
}
pub struct Audio {
    tx: Sender<(u64, Action)>,
    rx: Receiver<Update>,
    wake: mpsc::SyncSender<()>,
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
        let _ = self.wake.try_send(());
        self.wanted.store(false, Ordering::Release);
        // Guarantee capture ends on window close, even if a command is queued.
        self.active.lock().unwrap().take();
    }
}
impl Audio {
    fn with_channels(
        tx: Sender<(u64, Action)>,
        rx: Receiver<Update>,
        wake: mpsc::SyncSender<()>,
    ) -> Self {
        Self {
            tx,
            rx,
            wake,
            state: Snapshot::default(),
            ready: false,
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
        } else if let Some(d) = self.state.device(true)
            && !self.muted(true)
        {
            let name = d.name.clone();
            self.measuring = true;
            self.meter_source = Some(name.clone());
            self.wanted.store(true, Ordering::Release);
            self.send(Action::Meter(Some(name)));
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
