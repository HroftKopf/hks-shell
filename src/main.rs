mod animation;
mod app;
#[cfg(not(feature = "launcher-only"))]
mod audio;
mod clipboard;
mod config;
#[cfg(not(feature = "launcher-only"))]
mod displays;
mod frame;
mod geometry;
mod ipc;
#[cfg(all(feature = "lab", not(feature = "launcher-only"), hks_liquid_rust_lab))]
mod liquid_lab;
#[cfg(not(feature = "launcher-only"))]
mod notifications;
mod perf;
mod reap;
mod renderer;
mod search;
#[cfg(not(feature = "launcher-only"))]
mod settings;
#[cfg(not(feature = "launcher-only"))]
mod system_glass;
#[cfg(not(feature = "launcher-only"))]
mod wallpaper;
#[cfg(not(feature = "launcher-only"))]
mod window;

use smithay_client_toolkit::{
    output::OutputState, registry::RegistryState, seat::SeatState, shell::wlr_layer::LayerShell,
};
use wayland_client::{Connection, globals::registry_queue_init, protocol::wl_compositor};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use std::io::Read;
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use app::App;

// Fast reopening is the normal daemon behavior. The explicit zero
// overrides preserve a low-memory/cold-renderer profiling path.
pub(crate) fn gpu_persistence_enabled() -> bool {
    std::env::var("HKS_PERSIST_GPU").as_deref() != Ok("0")
}
fn gpu_prewarm_enabled() -> bool {
    gpu_persistence_enabled() && std::env::var("HKS_GPU_PREWARM").as_deref() != Ok("0")
}

#[cfg(feature = "launcher-only")]
fn run_component(_: &str) {
    eprintln!("hks-shell: this component requires the Full Shell edition");
    std::process::exit(2);
}

#[cfg(not(feature = "launcher-only"))]
fn run_component(component: &str) {
    match component {
        "--settings" | "--notification-center" => window::run_settings(),
        "--notification-view" => window::run_notifications(),
        #[cfg(feature = "lab")]
        _ => window::lab::run(component),
        #[cfg(not(feature = "lab"))]
        _ => {
            eprintln!("hks-shell: {component} requires a build with --features lab");
            std::process::exit(2);
        }
    }
}

fn main() {
    if std::env::args().any(|arg| arg == "--edition") {
        println!(
            "{}",
            if cfg!(feature = "launcher-only") {
                "launcher"
            } else {
                "full"
            }
        );
        return;
    }
    // Reject unavailable entry points before touching IPC, Wayland or the config.
    if let Some(component) = std::env::args().find(|arg| {
        matches!(
            arg.as_str(),
            "--settings"
                | "--notification-center"
                | "--notification-view"
                | "--glass-lab"
                | "--glass-lab-flat"
                | "--glass-lab-scene"
                | "--scene-preview"
        )
    }) {
        run_component(&component);
        return;
    }
    // `--daemon` (used by spawn-at-startup) starts hidden; a bare invocation
    // (the hotkey) toggles a running daemon, or becomes one and shows.
    let start_hidden = std::env::args().any(|arg| arg == "--daemon");

    // Claim the daemon role atomically (bind-first; see ipc::try_become_daemon).
    // If a live daemon already owns the socket, a bare launch (the hotkey) tells
    // it to toggle, while `--daemon` (spawn-at-startup) just exits.
    let listener = match ipc::try_become_daemon() {
        Ok(Some(listener)) => listener,
        Ok(None) => {
            if !start_hidden {
                ipc::send_toggle();
            } else {
                eprintln!(
                    "hks-shell: daemon already running; new binary was not started. Stop the old daemon after installing an update."
                );
            }
            return;
        }
        Err(err) => {
            eprintln!("hks-shell: failed to bind the IPC socket: {err}");
            return;
        }
    };

    eprintln!("hks-shell: appearance-sync-v3 (live config, atomic replacement tracking)");
    let connection =
        Connection::connect_to_env().expect("failed to connect to the Wayland compositor");

    let (globals, mut event_queue) =
        registry_queue_init::<App>(&connection).expect("failed to init Wayland registry");
    let queue_handle = event_queue.handle();

    let registry_state = RegistryState::new(&globals);
    let seat_state = SeatState::new(&globals, &queue_handle);
    let output_state = OutputState::new(&globals, &queue_handle);

    let compositor: wl_compositor::WlCompositor = globals
        .bind(&queue_handle, 1..=6, ())
        .expect("compositor not available");
    let layer_shell = LayerShell::bind(&globals, &queue_handle).expect("layer shell not available");
    let viewporter: WpViewporter = globals
        .bind(&queue_handle, 1..=1, ())
        .expect("wp_viewporter not available");
    // Optional: lets us switch the pointer to a "hand" over clickable elements.
    // Absent on compositors without the cursor-shape protocol (cursor unchanged).
    let cursor_shape_manager: Option<WpCursorShapeManagerV1> =
        globals.bind(&queue_handle, 1..=1, ()).ok();
    // Optional: reports the output's fractional scale so we can render crisply at
    // any scale. Absent on compositors without the protocol (we fall back to 1.0).
    let fractional_scale_manager: Option<WpFractionalScaleManagerV1> =
        globals.bind(&queue_handle, 1..=1, ()).ok();

    let background_manager: Option<wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1> =
        globals.bind(&queue_handle, 1..=1, ()).ok();

    let mut app = App::new(
        registry_state,
        seat_state,
        output_state,
        compositor,
        layer_shell,
        viewporter,
        cursor_shape_manager,
        fractional_scale_manager,
        background_manager,
        search::Search::new(),
        config::Config::load(),
    );

    app.presentation_trace = perf::presentation::Trace::bind(&globals, &queue_handle);

    // Drain the initial output events (incl. xdg-output logical size) so the
    // panel is centred against the real screen size on the very first show, not
    // the fallback default.
    event_queue
        .roundtrip(&mut app)
        .expect("initial Wayland roundtrip failed");

    // The launcher owns the lifetime of the notification D-Bus bridge.
    #[cfg(not(feature = "launcher-only"))]
    let mut notification_bridge = if !perf::scripted() {
        notifications::start_bridge()
    } else {
        None
    };

    // Only the autostart daemon prewarms. A direct hotkey launch would simply
    // move the cold cost earlier on the same critical path.
    if start_hidden && gpu_prewarm_enabled() {
        app.prewarm_gpu(&connection, &queue_handle);
    }

    // A bare launch is the hotkey press that started us: show immediately so the
    // first press opens the launcher rather than just spawning a hidden daemon.
    if !start_hidden {
        app.show(&queue_handle);
    }

    let clipboard_updates = clipboard::monitor();
    let mut last_tick = Instant::now();
    if perf::scripted() {
        eprintln!("[profile] ready");
    }

    while app.running() {
        let _ = connection.flush();
        {
            let _span = crate::perf::slow_span(crate::perf::Stage::SlowDispatch);
            event_queue
                .dispatch_pending(&mut app)
                .expect("Wayland event dispatch error");
        }
        if !app.running() {
            break;
        }

        let Some(read_guard) = event_queue.prepare_read() else {
            continue;
        };

        let was_visible = app.has_ui();
        let remaining = app.frame_poll_budget(last_tick.elapsed());
        let timeout = Timespec {
            tv_sec: remaining.as_secs() as _,
            tv_nsec: remaining.subsec_nanos() as _,
        };
        let wl_fd = connection.as_fd();
        let sock_fd = listener.as_fd();
        let mut fds = [
            PollFd::new(&wl_fd, PollFlags::IN),
            PollFd::new(&sock_fd, PollFlags::IN),
        ];
        let _ = poll(&mut fds, Some(&timeout));
        let wl_ready = fds[0].revents().contains(PollFlags::IN);
        let sock_ready = fds[1].revents().contains(PollFlags::IN);

        if wl_ready {
            let _ = read_guard.read();
        } else {
            drop(read_guard);
        }
        {
            let _span = crate::perf::slow_span(crate::perf::Stage::SlowDispatch);
            event_queue
                .dispatch_pending(&mut app)
                .expect("Wayland event dispatch error");
        }

        app.tick_animations();

        // Drain toggle requests. Only a connection that actually sends the
        // toggle message counts: `ipc::try_become_daemon` probes liveness with a
        // bare connect + immediate close, which must NOT toggle (that would make
        // every hotkey press toggle twice — probe + real — a net no-op). A probe
        // reads as EOF (0 bytes); a real request delivers "toggle". A short read
        // timeout bounds any client that connects and holds without writing, so
        // the UI can never be frozen indefinitely (the reason we don't block).
        if sock_ready {
            let _span = crate::perf::slow_span(crate::perf::Stage::SlowIpc);
            while let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let mut buf = [0u8; 16];
                if matches!(stream.read(&mut buf), Ok(n) if n > 0) {
                    app.toggle(&queue_handle);
                }
            }
        }

        // Drain pending clipboard samples on open and flush usage on close,
        // even if the previous state had a longer timer.
        if was_visible != app.has_ui() || last_tick.elapsed() >= frame::tick_period(was_visible) {
            crate::perf::report_if_idle();
            last_tick = Instant::now();
            if app.has_ui() {
                let _span = crate::perf::slow_span(crate::perf::Stage::SlowConfig);
                app.reload_config_if_changed();
            }
            {
                let _span = crate::perf::slow_span(crate::perf::Stage::SlowUsage);
                app.flush_usage();
            }
            {
                let _span = crate::perf::slow_span(crate::perf::Stage::SlowClipboard);
                app.tick_clipboard(&clipboard_updates);
            }
            app.update_caret();
        }

        // One coalesced, vsync-paced present per iteration: the ticks above set a
        // dirty flag rather than each presenting, so overlapping animations don't
        // divide the effective framerate.
        if app.take_dirty() {
            app.flush_render(&queue_handle);
        }
    }
    #[cfg(not(feature = "launcher-only"))]
    if let Some(mut child) = notification_bridge.take() {
        drop(child.stdin.take());
        let _ = child.wait();
    }
    crate::perf::report();
}
