mod animation;
mod app;
#[cfg(not(feature = "launcher-only"))]
mod audio;
mod clipboard;
mod config;
mod diagnostics;
#[cfg(not(feature = "launcher-only"))]
mod displays;
mod frame;
mod geometry;
mod ipc;
mod launch;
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
mod update;
#[cfg(not(feature = "launcher-only"))]
mod wallpaper;
#[cfg(not(feature = "launcher-only"))]
mod window;

use wayland_client::{Connection, globals::registry_queue_init};

use std::os::fd::AsFd;
use std::time::Instant;

use rustix::event::Timespec;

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
    diagnostics::init();
    if let Some(result) = launch::run_helper() {
        if let Err(error) = result {
            eprintln!("hks-shell: launch failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some(update::PROBE) {
        println!("{}", update::VERSION);
        return;
    }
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

    let inherited = std::env::args().nth(1).as_deref() == Some(update::RESUME);
    let mut server = match ipc::Server::start(start_hidden, inherited) {
        Ok(Some(server)) => server,
        Ok(None) => return,
        Err(err) => {
            eprintln!("hks-shell: cannot initialize IPC: {err}");
            std::process::exit(1);
        }
    };

    if inherited {
        reap::resume(std::env::args().skip(3));
    }
    let mut installation = update::Installation::detect();
    log::debug!("event=daemon_start");
    let connection =
        Connection::connect_to_env().expect("failed to connect to the Wayland compositor");

    let (globals, mut event_queue) =
        registry_queue_init::<App>(&connection).expect("failed to init Wayland registry");
    let queue_handle = event_queue.handle();

    let mut app = App::new(&globals, &queue_handle);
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

    let clipboard_monitor = clipboard::Monitor::start();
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
        let (wl_ready, sock_ready) = server.wait(connection.as_fd(), &timeout);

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

        if sock_ready {
            let _span = crate::perf::slow_span(crate::perf::Stage::SlowIpc);
            for _ in 0..server.drain() {
                app.toggle(&queue_handle);
            }
        }

        // Apply the latest clipboard snapshot on open and flush usage on close,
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
                app.tick_clipboard(&clipboard_monitor);
            }
            app.tick_search();
            app.update_caret();
            // The user may still be typing when an installation completes.
            // Finish the close animation and flush usage before switching.
            if !app.has_ui()
                && server.idle()
                && let Some(file) = installation
                    .as_mut()
                    .and_then(update::Installation::replacement)
            {
                #[cfg(not(feature = "launcher-only"))]
                notifications::stop_bridge(&mut notification_bridge);
                if let Err(error) = update::resume(file, &server) {
                    log::error!("daemon handoff failed: {error}");
                    #[cfg(not(feature = "launcher-only"))]
                    {
                        notification_bridge = notifications::start_bridge();
                    }
                }
            }
        }

        // One coalesced, vsync-paced present per iteration: the ticks above set a
        // dirty flag rather than each presenting, so overlapping animations don't
        // divide the effective framerate.
        if app.take_dirty() {
            app.flush_render(&queue_handle);
        }
    }
    #[cfg(not(feature = "launcher-only"))]
    notifications::stop_bridge(&mut notification_bridge);
    crate::perf::report();
}
