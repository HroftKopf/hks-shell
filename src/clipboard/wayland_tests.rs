//! Only run against the disposable headless compositor created by CI.
//! Uses real data-control offers and synthetic contents, never the desktop.

use super::{Clip, Monitor, read_query_async};
use std::time::{Duration, Instant};
use wl_clipboard_rs::copy::{self, MimeSource, MimeType, Options, ServeRequests, Source};

fn await_snapshot(monitor: &Monitor) -> Vec<Clip> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(history) = monitor.take() {
            return history;
        }
        assert!(Instant::now() < deadline, "no clipboard update");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn offer(text: &str, sensitive: bool, reads: usize) {
    let mut sources = vec![MimeSource {
        source: Source::Bytes(text.as_bytes().into()),
        mime_type: MimeType::Text,
    }];
    if sensitive {
        sources.push(MimeSource {
            source: Source::Bytes(b"secret".as_slice().into()),
            mime_type: MimeType::Specific("x-kde-passwordManagerHint".into()),
        });
    }
    let mut opts = Options::new();
    opts.serve_requests(ServeRequests::Only(reads));
    opts.copy_multi(sources).unwrap();
}

fn paste() -> String {
    read_query_async()
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .expect("explicit paste failed")
}

#[test]
#[ignore = "owns the selection on the private CI compositor"]
fn private_sway_history() {
    if std::env::var("HKS_TEST_CLIPBOARD").as_deref() != Ok("1") {
        return;
    }
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("WLR_BACKENDS").as_deref(), Ok("headless"));
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap();
    assert!(
        std::env::var("WAYLAND_DISPLAY")
            .unwrap()
            .starts_with(&format!("{runtime}/wayland-"))
    );
    assert!(std::env::var_os("WAYLAND_SOCKET").is_none());

    // A second automatic read would exhaust the source before Ctrl+V.
    offer("initial text", false, 2);
    let monitor = Monitor::start();
    let first = await_snapshot(&monitor);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].as_str(), "initial text");
    std::thread::sleep(Duration::from_millis(1250));
    assert_eq!(paste(), "initial text");
    assert!(monitor.take().is_none());

    // A confidential source serves exactly one request. Only an explicit
    // paste may consume it, and the next history snapshot must omit it.
    offer("private fixture", true, 1);
    std::thread::sleep(Duration::from_millis(150));
    assert!(monitor.take().is_none());
    assert_eq!(paste(), "private fixture");
    offer("следующий текст", false, 3);
    let later = await_snapshot(&monitor);
    assert_eq!(later.len(), 2);
    assert_eq!(later[0].as_str(), "следующий текст");
    assert_eq!(later[1].as_str(), "initial text");
    // A payload larger than a pipe must arrive intact through multiple wakes.
    let large = "abcd".repeat(64 * 1024);
    offer(&large, false, 3);
    let history = await_snapshot(&monitor);
    assert_eq!(history.len(), 3);
    assert!(history[0].as_str() == large);

    drop(monitor);
    copy::clear(copy::ClipboardType::Regular, copy::Seat::All).unwrap();
    println!("Verified initial selection, no idle rereads, confidential paste and streamed text");
}
