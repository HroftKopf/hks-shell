mod app;
mod clipboard;
mod config;
mod geometry;
mod ipc;
mod reap;
mod renderer;
mod search;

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

fn main() {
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
            }
            return;
        }
        Err(err) => {
            eprintln!("hks-shell: failed to bind the IPC socket: {err}");
            return;
        }
    };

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

    // Drain the initial output events (incl. xdg-output logical size) so the
    // panel is centred against the real screen size on the very first show, not
    // the fallback default.
    event_queue
        .roundtrip(&mut app)
        .expect("initial Wayland roundtrip failed");

    // A bare launch is the hotkey press that started us: show immediately so the
    // first press opens the launcher rather than just spawning a hidden daemon.
    if !start_hidden {
        app.show(&queue_handle);
    }

    // Event loop: poll the Wayland fd (for events + the ~25fps caret tick) and
    // the toggle socket together.
    let frame = Duration::from_millis(40);
    let mut last_frame = Instant::now();

    while app.running() {
        let _ = connection.flush();
        event_queue
            .dispatch_pending(&mut app)
            .expect("Wayland event dispatch error");
        if !app.running() {
            break;
        }

        let Some(read_guard) = event_queue.prepare_read() else {
            continue;
        };

        let mut remaining = frame.saturating_sub(last_frame.elapsed());
        // While animating, don't block in poll — let the Fifo (vsync) present in
        // render() pace frames to the monitor's refresh instead of a fixed 15ms
        // cap (which pinned animations to ~66fps regardless of refresh rate).
        if app.key_held()
            || app.scrolling()
            || app.mode_animating()
            || app.sel_grow_animating()
            || app.panel_animating()
            || app.reveal_animating()
            || app.ui_intro_animating()
            || app.geometry_animating()
        {
            remaining = remaining.min(Duration::from_millis(2));
        }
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
        event_queue
            .dispatch_pending(&mut app)
            .expect("Wayland event dispatch error");

        app.tick_key_repeat();
        app.tick_scroll();
        app.tick_mode();
        app.tick_sel_grow();
        app.tick_panel();
        app.tick_reveal();
        app.tick_intro();
        app.tick_geometry();

        // Drain toggle requests. Only a connection that actually sends the
        // toggle message counts: `ipc::try_become_daemon` probes liveness with a
        // bare connect + immediate close, which must NOT toggle (that would make
        // every hotkey press toggle twice — probe + real — a net no-op). A probe
        // reads as EOF (0 bytes); a real request delivers "toggle". A short read
        // timeout bounds any client that connects and holds without writing, so
        // the UI can never be frozen indefinitely (the reason we don't block).
        if sock_ready {
            while let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let mut buf = [0u8; 16];
                if matches!(stream.read(&mut buf), Ok(n) if n > 0) {
                    app.toggle(&queue_handle);
                }
            }
        }

        if last_frame.elapsed() >= frame {
            last_frame = Instant::now();
            app.reload_config_if_changed();
            app.flush_usage();
            app.tick_clipboard();
            app.update_caret();
        }

        // One coalesced, vsync-paced present per iteration: the ticks above set a
        // dirty flag rather than each presenting, so overlapping animations don't
        // divide the effective framerate.
        if app.take_dirty() {
            app.flush_render(&queue_handle);
        }
    }
}
