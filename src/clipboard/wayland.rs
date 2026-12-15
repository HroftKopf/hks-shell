//! One data-control subscription per daemon. The worker monitors the Wayland
//! socket and at most one nonblocking transfer. There is no idle timer.

use std::io::{self, PipeReader, PipeWriter};
use std::sync::Mutex;

use rustix::event::{PollFd, PollFlags, poll};
use smithay_client_toolkit::reexports::protocols_wlr::data_control::v1::client as wlr;
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols::ext::data_control::v1::client as ext;

use super::Clip;
use super::history::{History, Updates};
use super::offer::Formats;
use super::transfer::Transfer;
use ext::ext_data_control_manager_v1::ExtDataControlManagerV1 as ExtManager;
use wlr::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1 as WlrManager;

#[derive(Default)]
pub struct Monitor {
    updates: Updates,
    // Closing this end wakes the worker even with a stalled selection owner.
    _lifetime: Option<PipeWriter>,
}

impl Monitor {
    pub fn start() -> Self {
        Self::spawn().unwrap_or_else(|_| {
            log::warn!("clipboard history worker unavailable");
            Self::default()
        })
    }

    fn spawn() -> io::Result<Self> {
        let (stop, lifetime) = io::pipe()?;
        let history = History::default();
        let updates = history.updates.clone();
        std::thread::Builder::new()
            .name("hks-clipboard".into())
            .spawn(move || {
                if run(stop, history).is_err() {
                    log::warn!("clipboard history stopped, Wayland connection unavailable");
                }
            })?;
        Ok(Self {
            updates,
            _lifetime: Some(lifetime),
        })
    }

    pub fn take(&self) -> Option<Vec<Clip>> {
        self.updates.take()
    }
}

enum Manager {
    Ext(ExtManager),
    Wlr(WlrManager),
}

impl Manager {
    fn bind(globals: &GlobalList, qh: &QueueHandle<Watcher>) -> Option<Self> {
        globals
            .bind(qh, 1..=1, ())
            .map(Self::Ext)
            .or_else(|_| globals.bind(qh, 1..=1, ()).map(Self::Wlr))
            .ok()
    }
}

struct Watcher {
    manager: Manager,
    seat: Option<(u32, WlSeat)>,
    pending: Option<Transfer>,
}

impl Watcher {
    // Subscribe to the first advertised seat. Rebind when it disappears.
    fn attach(
        &mut self,
        registry: &wl_registry::WlRegistry,
        globals: &GlobalListContents,
        qh: &QueueHandle<Self>,
    ) {
        if self.seat.is_some() {
            return;
        }
        let Some((name, version)) = globals.with_list(|list| {
            list.iter()
                .find(|g| g.interface == WlSeat::interface().name)
                .map(|g| (g.name, g.version.min(5)))
        }) else {
            return;
        };
        let seat = registry.bind(name, version, qh, ());
        match &self.manager {
            Manager::Ext(m) => {
                m.get_data_device(&seat, qh, name);
            }
            Manager::Wlr(m) => {
                m.get_data_device(&seat, qh, name);
            }
        }
        self.seat = Some((name, seat));
    }

    fn active(&self, name: u32) -> bool {
        self.seat
            .as_ref()
            .is_some_and(|(current, _)| *current == name)
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Watcher {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        globals: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::GlobalRemove { name } = event
            && state.active(name)
        {
            state.pending = None;
            if let Some((_, seat)) = state.seat.take()
                && seat.version() >= 5
            {
                seat.release();
            }
        }
        state.attach(registry, globals, qh);
    }
}

delegate_noop!(Watcher: ignore WlSeat);
delegate_noop!(Watcher: ExtManager);
delegate_noop!(Watcher: WlrManager);

// Both protocols have identical offer and selection events. Bind only one.
macro_rules! data_control {
    ($device:ty, $opcode:path, $offer:ty) => {
        impl Dispatch<$offer, Mutex<Formats>> for Watcher {
            fn event(_: &mut Self, _: &$offer, event: <$offer as Proxy>::Event,
                formats: &Mutex<Formats>, _: &Connection, _: &QueueHandle<Self>) {
                type Event = <$offer as Proxy>::Event;
                if let Event::Offer { mime_type } = event {
                    formats.lock().unwrap().add(mime_type);
                }
            }
        }

        impl Dispatch<$device, u32> for Watcher {
            event_created_child!(Watcher, $device, [
                $opcode => ($offer, Mutex::new(Formats::default()))
            ]);

            fn event(state: &mut Self, device: &$device, event: <$device as Proxy>::Event,
                seat: &u32, _: &Connection, _: &QueueHandle<Self>) {
                type Event = <$device as Proxy>::Event;
                match event {
                    Event::Selection { id } => {
                        if state.active(*seat) {
                            // Drop any unfinished previous transfer, even on a
                            // clear, non-text offer or confidential selection.
                            state.pending = id.as_ref().and_then(|offer| {
                                let formats = offer.data::<Mutex<Formats>>()?;
                                formats.lock().ok()?.receive(|mime, fd| offer.receive(mime, fd))
                            });
                        }
                        if let Some(offer) = id { offer.destroy(); }
                    }
                    Event::PrimarySelection { id: Some(offer) } => offer.destroy(),
                    Event::Finished => {
                        if state.active(*seat) { state.pending = None; }
                        device.destroy();
                    }
                    _ => {}
                }
            }
        }
    };
}

data_control!(
    ext::ext_data_control_device_v1::ExtDataControlDeviceV1,
    ext::ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE,
    ext::ext_data_control_offer_v1::ExtDataControlOfferV1
);
data_control!(
    wlr::zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
    wlr::zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE,
    wlr::zwlr_data_control_offer_v1::ZwlrDataControlOfferV1
);

fn run(stop: PipeReader, mut history: History) -> Result<(), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Watcher>(&conn)?;
    let qh = queue.handle();
    let Some(manager) = Manager::bind(&globals, &qh) else {
        log::info!("clipboard history disabled, no data-control protocol");
        return Ok(());
    };
    let mut state = Watcher {
        manager,
        seat: None,
        pending: None,
    };
    state.attach(globals.registry(), globals.contents(), &qh);
    loop {
        queue.dispatch_pending(&mut state)?;
        let interest = match conn.flush() {
            Ok(()) => PollFlags::IN,
            Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {
                PollFlags::IN | PollFlags::OUT
            }
            Err(e) => return Err(e.into()),
        };
        if let Some(transfer) = &mut state.pending {
            match transfer.receive() {
                Ok(Some(bytes)) => {
                    history.record(bytes);
                    state.pending = None;
                }
                Ok(None) => {}
                Err(_) => state.pending = None,
            }
        }

        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let mut fds = [
            PollFd::new(&conn, interest),
            PollFd::new(&stop, PollFlags::IN),
            PollFd::new(&stop, PollFlags::empty()),
        ];
        let (count, timeout) = if let Some(transfer) = &state.pending {
            fds[2] = PollFd::new(&transfer.reader, PollFlags::IN);
            (3, Some(transfer.timeout()))
        } else {
            (2, None)
        };
        match poll(&mut fds[..count], timeout.as_ref()) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        if !fds[1].revents().is_empty() {
            return Ok(());
        }
        if fds[0]
            .revents()
            .intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR)
        {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}
