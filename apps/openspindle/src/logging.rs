//! The app's log: every crate's `log::` records go to the host's AppLog, and so do panics.

use std::backtrace::{Backtrace, BacktraceStatus};
use std::sync::Arc;

use openspindle_host::diagnostics::{AppLog, LogLevel, LogSource};

/// The global logger: forwards records to the AppLog. Our crates log at every level; libraries'
/// debug and info chatter (winit, eframe, wgpu) stays out, their warnings and errors don't.
struct Logger(Arc<AppLog>);

fn level(level: log::Level) -> LogLevel {
    match level {
        log::Level::Error => LogLevel::Error,
        log::Level::Warn => LogLevel::Warn,
        log::Level::Info => LogLevel::Info,
        log::Level::Debug | log::Level::Trace => LogLevel::Debug,
    }
}

fn ours(target: &str) -> bool {
    target.starts_with("openspindle")
}

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        (ours(metadata.target()) || metadata.level() <= log::Level::Warn)
            && level(metadata.level()) <= self.0.level()
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let text = if ours(record.target()) {
            record.args().to_string()
        } else {
            format!("{}: {}", record.target(), record.args())
        };
        self.0.write(level(record.level()), LogSource::Main, &text, None);
    }

    fn flush(&self) {
        log::Log::flush(self.0.as_ref());
    }
}

/// Installs the AppLog as the global logger. Records before it opens wait in memory.
pub fn install(log: &Arc<AppLog>) {
    if log::set_boxed_logger(Box::new(Logger(log.clone()))).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
}

/// Panics before error reports start (main.rs, `install_reports`) go to the log, with a
/// backtrace when RUST_BACKTRACE asks for one, and then to the default hook, which prints them
/// as before. The reports' hook replaces this one once the log is open.
pub fn install_panic_hook(log: Arc<AppLog>) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let mut text = format!("Panic in thread {}: {info}", thread.name().unwrap_or("unnamed"));
        let backtrace = Backtrace::capture();
        if backtrace.status() == BacktraceStatus::Captured {
            text.push_str(&format!("\n{backtrace}"));
        }
        log.write(LogLevel::Error, LogSource::Main, &text, None);
        log::Log::flush(log.as_ref());
        default(info);
    }));
}
