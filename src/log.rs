//! A small log file, `~/Library/Logs/Affiche.log`, for the things that are otherwise invisible
//! in a menu-bar app: a panic, the key tap being switched off by macOS, an app that stopped
//! answering. In normal operation only a few lines are written, at launch: how long start-up,
//! the first window list, the first thumbnails and the first two switcher opens took.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Past this size the log is moved aside (one old copy is kept) at the next launch.
const MAX_BYTES: u64 = 512 * 1024;

static FILE: Mutex<Option<File>> = Mutex::new(None);
static LAUNCHED: OnceLock<Instant> = OnceLock::new();

/// Time since `init` (zero before it).
pub fn since_launch() -> Duration {
    LAUNCHED.get().map_or(Duration::ZERO, |t| t.elapsed())
}

/// Open the log and record panics in it. Call once at launch.
pub fn init() {
    let _ = LAUNCHED.set(Instant::now());
    if let Some(home) = std::env::var_os("HOME") {
        let path = PathBuf::from(home).join("Library/Logs/Affiche.log");
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
            let _ = std::fs::rename(&path, path.with_extension("old.log"));
        }
        let file = OpenOptions::new().create(true).append(true).open(&path).ok();
        *FILE.lock().unwrap_or_else(|e| e.into_inner()) = file;
    }
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        line(format!("PANIC: {info}"));
        default(info);
    }));
    line(format!("started (version {}, build {})", env!("CARGO_PKG_VERSION"), env!("AFFICHE_COMMIT")));
}

/// Append one line, with the time (UTC).
pub fn line(msg: impl AsRef<str>) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let text = format!("{} {}\n", timestamp(secs), msg.as_ref());
    if let Some(file) = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = file.write_all(text.as_bytes());
    }
}

/// Run `f`, which macOS called (a key tap, an observer, a timer). A panic must not travel
/// back into the system's own code: it is logged (by the hook above) and the call is given up.
pub fn guard<R>(what: &str, f: impl FnOnce() -> R) -> Option<R> {
    let result = catch_unwind(AssertUnwindSafe(f));
    if result.is_err() {
        line(format!("recovered from a panic in: {what}"));
    }
    result.ok()
}

/// Pure: seconds since 1970 as `YYYY-MM-DD HH:MM:SSZ`.
fn timestamp(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Days to a calendar date (Howard Hinnant's civil-from-days).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_timestamps() {
        assert_eq!(timestamp(0), "1970-01-01 00:00:00Z");
        assert_eq!(timestamp(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(timestamp(1_795_526_462), "2026-11-24 13:21:02Z");
    }

    #[test]
    fn guard_survives_a_panic() {
        assert_eq!(guard("test", || 7), Some(7));
        assert_eq!(guard("test", || -> i32 { panic!("boom") }), None);
    }
}

/// Watch for the main thread being blocked: every half second, time how long a no-op job
/// takes to run there. A blocked main thread is what makes the switcher stick on screen.
pub fn watch_main_thread() {
    let _ = std::thread::Builder::new().name("main-watchdog".into()).spawn(|| {
        let mut logged = 0;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let (tx, rx) = std::sync::mpsc::channel();
            let sent = std::time::Instant::now();
            dispatch2::DispatchQueue::main().exec_async(move || {
                let _ = tx.send(());
            });
            let _ = rx.recv();
            let late = sent.elapsed();
            if late > Duration::from_millis(250) && logged < 50 {
                logged += 1;
                line(format!("main thread was blocked for {} ms", late.as_millis()));
            }
        }
    });
}
