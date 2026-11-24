//! The window list, kept ready in the background.
//!
//! Listing windows means asking other apps questions over Accessibility, and an app that is
//! busy or quitting can take a long time to answer. So the main thread never asks. A worker
//! thread does, and publishes the result here; Option-Tab and the Dock previews read the last
//! published list from memory (`snapshot`) and show it at once.
//!
//! The list is refreshed (`request`):
//! - when something changes: an app launches, quits, is activated, hidden or shown, a window is
//!   created, focused or minimized, the Space changes (see `recency.rs`);
//! - when a panel opens, so a list that was shown from memory is corrected a moment later
//!   (`controller::model_updated`) if it had gone stale;
//! - once a minute regardless, as a safety net.
//!
//! A second thread (`run_later`) carries out the commands that also talk to other apps:
//! focusing a window and pressing its close button.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use dispatch2::DispatchQueue;
use objc2::rc::autoreleasepool;

use crate::windows::{self, WindowInfo};
use crate::{controller, log, recency, thumbs};

/// Changes often come in bursts (an app opening five windows); wait this long for the burst
/// to end before listing. A panel opening doesn't wait.
const DEBOUNCE: Duration = Duration::from_millis(150);
/// A listing slower than this is worth a line in the log.
const SLOW: Duration = Duration::from_millis(500);

struct Request {
    /// A panel is waiting for this: list now.
    urgent: bool,
    /// The moment (on the recency clock) the request was made.
    stamp: u64,
    /// The frontmost app when a panel opened: its focused window is re-read, in case a focus
    /// notification was missed.
    front: Option<i32>,
}

type Job = Box<dyn FnOnce() + Send>;

/// The last published list, in stacking order (front to back).
static LIST: Mutex<Vec<WindowInfo>> = Mutex::new(Vec::new());
/// How many requests have been made, and how many of them the published list answers.
static REQUESTED: AtomicU64 = AtomicU64::new(0);
static COVERED: AtomicU64 = AtomicU64::new(0);
static LISTER: OnceLock<Sender<Request>> = OnceLock::new();
static COMMANDS: OnceLock<Sender<Job>> = OnceLock::new();

/// Start the background threads and the first listing. Call once, on the main thread.
pub fn start() {
    let (tx, rx) = mpsc::channel::<Request>();
    if LISTER.set(tx).is_ok() {
        let _ = std::thread::Builder::new().name("window-list".into()).spawn(move || {
            let mut previous = Vec::new();
            while let Ok(first) = rx.recv() {
                let mut req = first;
                let deadline = Instant::now() + DEBOUNCE;
                while !req.urgent {
                    match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                        Ok(next) => req = merge(req, next),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                while let Ok(next) = rx.try_recv() {
                    req = merge(req, next);
                }
                log::guard("listing windows", || list(&req, &mut previous));
            }
        });
    }
    let (tx, rx) = mpsc::channel::<Job>();
    if COMMANDS.set(tx).is_ok() {
        let _ = std::thread::Builder::new().name("window-commands".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                log::guard("a window command", || autoreleasepool(|_| job()));
            }
        });
    }
    request(false);
}

fn merge(a: Request, b: Request) -> Request {
    Request { urgent: a.urgent || b.urgent, stamp: a.stamp.max(b.stamp), front: b.front.or(a.front) }
}

/// The last published window list, front to back. Instant: no other app is asked anything.
pub fn snapshot() -> Vec<WindowInfo> {
    LIST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Ask for a fresh list; `controller::model_updated` runs on the main thread when it is
/// published. `urgent` when a panel is on screen waiting for it. Main thread only.
///
/// Returns this request's number: once `covered()` reaches it, the published list was read
/// after this call.
pub fn request(urgent: bool) -> u64 {
    let number = REQUESTED.fetch_add(1, Ordering::SeqCst) + 1;
    let front = if urgent { recency::frontmost_other_pid() } else { None };
    if let Some(tx) = LISTER.get() {
        let _ = tx.send(Request { urgent, stamp: recency::tick(), front });
    }
    number
}

/// The newest request the published list answers.
pub fn covered() -> u64 {
    COVERED.load(Ordering::SeqCst)
}

/// Run `job` on the commands thread, in order, off the main thread.
pub fn run_later(job: impl FnOnce() + Send + 'static) {
    if let Some(tx) = COMMANDS.get() {
        let _ = tx.send(Box::new(job));
    }
}

/// One listing, on the worker thread.
fn list(req: &Request, previous: &mut Vec<WindowInfo>) {
    let covers = REQUESTED.load(Ordering::SeqCst);
    let started = Instant::now();
    let (list, focused) = autoreleasepool(|_| {
        let list = windows::list_windows(previous);
        (list, req.front.and_then(recency::focused_window))
    });
    let took = started.elapsed();
    static FIRST: AtomicBool = AtomicBool::new(true);
    if FIRST.swap(false, Ordering::SeqCst) {
        log::line(format!(
            "first window list: {} windows in {} ms, ready {} ms after launch",
            list.len(),
            took.as_millis(),
            log::since_launch().as_millis()
        ));
    } else if took > SLOW {
        log::line(format!("listing {} windows took {} ms", list.len(), took.as_millis()));
    }
    *LIST.lock().unwrap_or_else(|e| e.into_inner()) = list.clone();
    *previous = list;
    COVERED.fetch_max(covers, Ordering::SeqCst);
    let stamp = req.stamp;
    DispatchQueue::main().exec_async(move || {
        log::guard("publishing the window list", || published(focused, stamp));
    });
}

/// Back on the main thread: a fresh list is in `snapshot()`.
fn published(focused: Option<u32>, stamp: u64) {
    if let Some(id) = focused {
        recency::touch_at(id, stamp);
    }
    let ids: Vec<u32> = snapshot().iter().map(|w| w.id).collect();
    thumbs::retain(&ids);
    controller::model_updated();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_requests_keep_the_most_demanding_parts() {
        let a = Request { urgent: true, stamp: 3, front: Some(10) };
        let b = Request { urgent: false, stamp: 5, front: None };
        let m = merge(a, b);
        assert!(m.urgent);
        assert_eq!((m.stamp, m.front), (5, Some(10)));
    }
}
