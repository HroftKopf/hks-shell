//! Run discovery and command handling independently. A revision connects
//! successful reads with the writes that were already acknowledged.
use super::{
    Action, Audio, Snapshot, Update,
    controls::{apply, same_slider, slider},
    playback::meter,
    pulse::{Subscription, snapshot},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

impl Audio {
    pub fn new() -> Self {
        let (tx, commands) = mpsc::channel::<(u64, Action)>();
        let (updates, rx) = mpsc::channel();
        let (refresh, refresh_rx) = mpsc::sync_channel::<()>(1);

        let audio = Self::with_channels(tx, rx, refresh.clone());
        let revision = Arc::new(AtomicU64::new(0));
        let reader = Reader {
            revision: revision.clone(),
            alive: audio.alive.clone(),
            updates: updates.clone(),
            refresh: refresh.clone(),
        };
        std::thread::spawn(move || reader.run(refresh_rx));
        let worker_active = audio.active.clone();
        let worker_alive = audio.alive.clone();
        let worker_wanted = audio.wanted.clone();
        let thread_peak = audio.peak.clone();
        std::thread::spawn(move || {
            let mut deferred = None;
            while let Some((mut id, mut action)) = deferred.take().or_else(|| commands.recv().ok())
            {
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

        audio
    }
}
struct Reader {
    revision: Arc<AtomicU64>,
    alive: Arc<AtomicBool>,
    updates: mpsc::Sender<Update>,
    refresh: mpsc::SyncSender<()>,
}
impl Reader {
    fn run(self, refresh_rx: mpsc::Receiver<()>) {
        const RETRY: Duration = Duration::from_secs(5);
        let mut subscription = Subscription::start(self.refresh.clone());
        while self.alive.load(Ordering::Acquire) {
            let before = self.revision.load(Ordering::Acquire);
            let state = snapshot().unwrap_or_else(|e| Snapshot {
                error: Some(e),
                ..Default::default()
            });
            if !self.alive.load(Ordering::Acquire) {
                break;
            }
            let healthy = state.error.is_none()
                && state.stream_error.is_none()
                && subscription
                    .as_ref()
                    .is_some_and(|s| s.live.load(Ordering::Acquire));
            if before == self.revision.load(Ordering::Acquire)
                && self.updates.send(Update::Snapshot(before, state)).is_err()
            {
                break;
            }
            let event = if healthy {
                refresh_rx
                    .recv()
                    .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
            } else {
                refresh_rx.recv_timeout(RETRY)
            };
            match event {
                Ok(()) => {
                    std::thread::sleep(Duration::from_millis(45));
                    while refresh_rx.try_recv().is_ok() {}
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if subscription
                        .as_ref()
                        .is_none_or(|s| !s.live.load(Ordering::Acquire))
                    {
                        subscription = Subscription::start(self.refresh.clone());
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
}
