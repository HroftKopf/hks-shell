//! Level-filtered application diagnostics on stderr. Profiler output retains
//! its separate, machine-readable protocol.
use log::{Level, LevelFilter, Log, Metadata, Record};

struct Logger;

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("hks_shell") && metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!(
                "level={} target={} {}",
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

pub fn init() {
    static LOGGER: Logger = Logger;
    let level = std::env::var("HKS_LOG")
        .ok()
        .and_then(|value| value.parse::<LevelFilter>().ok())
        .unwrap_or(LevelFilter::Warn);
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(level);
    }
}

pub fn gpu_failure(event: &str, error: &str) {
    log::log!(Level::Error, "event={event} error={error:?}");
}

/// A missing compositor or required protocol is a session failure. Report
/// the failed operation without a panic or a backtrace on the user's desktop.
pub(crate) fn wayland_failure(operation: &str, error: impl std::fmt::Display) -> ! {
    log::error!(
        "event=wayland_failed operation={operation} error={:?} hint=\"Run hks-shell --doctor in your Wayland session\"",
        error.to_string()
    );
    std::process::exit(1)
}
