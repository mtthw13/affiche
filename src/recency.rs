//! Most-recently-used window order.
//!
//! The window server lists windows by stacking order, which drifts from "the order I used them"
//! (activating an app can raise several of its windows; windows on other displays interleave).
//! So we record focus changes ourselves, the way DockDoor and AltTab do:
//! - Every regular app gets an AX observer for `AXFocusedWindowChanged` / `AXMainWindowChanged`.
//!   A report only counts while that app is frontmost.
//! - When an app activates we do NOT read its focused window straight away: at that instant the
//!   app often still names the window it had before. We reserve the activation's place in the
//!   order and fill it in a moment later, once the app has settled.
//! - `focus::focus` notes the window it just raised.
//!
//! The same notifications (plus a few more: windows created or minimized, apps hidden or
//! shown, Space changes) tell `model.rs` that the window list needs refreshing.
//!
//! As in windows.rs, the ordering logic (`Mru`) is pure Rust and unit-tested; the OS glue
//! lives at the bottom.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{self, NonNull};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidHideApplicationNotification,
    NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
    NSWorkspaceDidUnhideApplicationNotification,
};
use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, kCFRunLoopCommonModes};
use objc2_foundation::{NSNotificationName, NSTimer};

use crate::windows::{WindowInfo, WindowState, window_id};
use crate::{ax, log, model};

/// When each window was last focused, as a logical clock (higher = more recent).
#[derive(Default)]
pub struct Mru {
    stamps: HashMap<u32, u64>,
    clock: u64,
}

/// Forget the oldest windows beyond this many (closed windows never get removed otherwise).
const CAP: usize = 512;

impl Mru {
    /// Reserve the next moment in time, to be filled in later with `touch_at`.
    pub fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// `id` was just focused.
    pub fn touch(&mut self, id: u32) {
        let now = self.tick();
        self.touch_at(id, now);
    }

    /// `id` was focused at `stamp`. Late news slots in behind whatever was focused since;
    /// news older than what we already know about `id` is ignored.
    pub fn touch_at(&mut self, id: u32, stamp: u64) {
        let known = self.stamps.entry(id).or_insert(0);
        *known = (*known).max(stamp);
        if self.stamps.len() > CAP
            && let Some(oldest) = self.stamps.iter().min_by_key(|(_, s)| **s).map(|(&id, _)| id)
        {
            self.stamps.remove(&oldest);
        }
    }

    /// Sort `list` (in stacking order) by recency. Windows we've seen focused come first, most
    /// recent first; the rest keep their stacking order after them. Minimized windows and
    /// hidden apps' windows go after all the others, in the same order among themselves.
    pub fn sort(&self, list: &mut [WindowInfo]) {
        list.sort_by_key(|w| (w.state != WindowState::Normal, Reverse(self.stamps.get(&w.id).copied().unwrap_or(0))));
    }
}

// ---------- OS glue (main thread only) ----------

/// How long after an activation we ask the app which window it focused.
const SETTLE_SECONDS: f64 = 0.2;

#[derive(Default)]
struct Watch {
    mru: Mru,
    /// One observer per app, by pid.
    observers: HashMap<i32, CFRetained<AXObserver>>,
    _tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

thread_local! {
    static WATCH: RefCell<Watch> = RefCell::new(Watch::default());
}

/// Start tracking. Call once on the main thread at launch.
pub fn start() {
    // SAFETY: reading AppKit-exported notification names.
    let (activated, launched, terminated, hidden, unhidden, space) = unsafe {
        (
            NSWorkspaceDidActivateApplicationNotification,
            NSWorkspaceDidLaunchApplicationNotification,
            NSWorkspaceDidTerminateApplicationNotification,
            NSWorkspaceDidHideApplicationNotification,
            NSWorkspaceDidUnhideApplicationNotification,
            NSWorkspaceActiveSpaceDidChangeNotification,
        )
    };
    let tokens = vec![
        on(activated, app_activated),
        on(launched, apps_changed),
        on(terminated, apps_changed),
        on(hidden, windows_changed),
        on(unhidden, windows_changed),
        on(space, windows_changed),
    ];
    WATCH.with(|w| w.borrow_mut()._tokens = tokens);
    let began = std::time::Instant::now();
    sync_observers();
    let apps = WATCH.with(|w| w.borrow().observers.len());
    log::line(format!("start-up: watching {apps} apps took {} ms", began.elapsed().as_millis()));
    // Nothing is mid-switch at launch, so the frontmost app's answer can be trusted right away.
    if let Some(id) = frontmost_other_pid().and_then(focused_window) {
        touch(id);
    }
}

fn on(name: &NSNotificationName, f: fn()) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let block = RcBlock::new(move |_note| {
        log::guard("a workspace notification", f);
    });
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: valid name and block; queue None delivers on the posting (main) thread.
    unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) }
}

fn apps_changed() {
    sync_observers();
    model::request(false);
}

fn windows_changed() {
    model::request(false);
}

/// Record a window as just used.
pub fn touch(id: u32) {
    WATCH.with(|w| w.borrow_mut().mru.touch(id));
}

/// Reserve the current moment, to be filled in later with `touch_at`.
pub fn tick() -> u64 {
    WATCH.with(|w| w.borrow_mut().mru.tick())
}

/// `id` was focused at `stamp` (from `tick`).
pub fn touch_at(id: u32, stamp: u64) {
    WATCH.with(|w| w.borrow_mut().mru.touch_at(id, stamp));
}

/// Sort a stacking-order listing by recency. Instant: no other app is asked anything.
pub fn sort(list: &mut [WindowInfo]) {
    WATCH.with(|w| w.borrow().mru.sort(list));
}

fn own_pid() -> i32 {
    std::process::id() as i32
}

fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier())
}

/// The frontmost app, unless that is us.
pub fn frontmost_other_pid() -> Option<i32> {
    frontmost_pid().filter(|&pid| pid != own_pid())
}

/// Ask `pid` which window it has focused. Any thread; waits for the app to answer.
pub fn focused_window(pid: i32) -> Option<u32> {
    // SAFETY: creating an AX handle for a pid is always allowed.
    let app = unsafe { AXUIElement::new_application(pid) };
    let win = ax::attr(&app, "AXFocusedWindow")?.downcast::<AXUIElement>().ok()?;
    window_id(&win)
}

fn app_activated() {
    sync_observers();
    model::request(false);
    let Some(pid) = frontmost_other_pid() else { return };
    if !WATCH.with(|w| w.borrow().observers.contains_key(&pid)) {
        add_observer(pid); // Not a regular app (e.g. a menu-bar app showing a window).
    }
    // The activation happened now; which window it landed on is only reliable a moment later.
    let stamp = WATCH.with(|w| w.borrow_mut().mru.tick());
    let block = RcBlock::new(move |_timer| {
        log::guard("settling an activation", || {
            if let Some(id) = focused_window(pid) {
                touch_at(id, stamp);
            }
        });
    });
    // SAFETY: the run loop retains the timer, and the timer retains the block.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(SETTLE_SECONDS, false, &block) };
}

/// Observe every regular app that is running, and drop observers of apps that quit.
/// Apps we failed to observe (not ready yet, Accessibility not granted) are retried next time.
fn sync_observers() {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    let running: Vec<(i32, bool)> = apps
        .iter()
        .map(|a| (a.processIdentifier(), a.activationPolicy() == NSApplicationActivationPolicy::Regular))
        .collect();
    let gone: Vec<CFRetained<AXObserver>> = WATCH.with(|w| {
        let observers = &mut w.borrow_mut().observers;
        let pids: Vec<i32> = observers.keys().copied().filter(|p| !running.iter().any(|r| r.0 == *p)).collect();
        pids.iter().filter_map(|p| observers.remove(p)).collect()
    });
    if let Some(main) = CFRunLoop::main() {
        for observer in gone {
            // SAFETY: the observer is valid.
            let source = unsafe { observer.run_loop_source() };
            // SAFETY: reading a CoreFoundation-exported constant.
            main.remove_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        }
    }
    for (pid, regular) in running {
        if regular && pid != own_pid() && !WATCH.with(|w| w.borrow().observers.contains_key(&pid)) {
            add_observer(pid);
        }
    }
}

fn add_observer(pid: i32) {
    if let Some(observer) = observe(pid) {
        WATCH.with(|w| w.borrow_mut().observers.insert(pid, observer));
    }
}

fn observe(pid: i32) -> Option<CFRetained<AXObserver>> {
    let mut observer: *mut AXObserver = ptr::null_mut();
    // SAFETY: `on_focus` matches AXObserverCallback; `observer` is a valid out pointer.
    let err = unsafe { AXObserver::create(pid, Some(on_focus), NonNull::from(&mut observer)) };
    let observer = NonNull::new(observer).filter(|_| err == AXError::Success)?;
    // SAFETY: AXObserverCreate returned a +1 retained observer.
    let observer = unsafe { CFRetained::from_raw(observer) };
    // SAFETY: creating an AX handle for a pid is always allowed.
    let app = unsafe { AXUIElement::new_application(pid) };
    // The pid rides along as the refcon so the callback knows which app spoke.
    // (Not AXFocusedUIElementChanged: AltTab found subscribing to it harms some apps.)
    for name in FOCUS_NOTIFICATIONS {
        // SAFETY: valid observer, element and notification name; the refcon is never dereferenced.
        let err = unsafe { observer.add_notification(&app, &CFString::from_str(name), pid as usize as *mut c_void) };
        if err != AXError::Success {
            return None;
        }
    }
    // These only keep the window list fresh; not every app offers them, and that's fine.
    for name in LIST_NOTIFICATIONS {
        // SAFETY: as above.
        unsafe { observer.add_notification(&app, &CFString::from_str(name), pid as usize as *mut c_void) };
    }
    let main = CFRunLoop::main()?;
    // SAFETY: the observer is valid.
    let source = unsafe { observer.run_loop_source() };
    // SAFETY: reading a CoreFoundation-exported constant.
    main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    Some(observer)
}

/// A window of the app took focus: recency changes (and maybe the list).
const FOCUS_NOTIFICATIONS: [&str; 2] = ["AXFocusedWindowChanged", "AXMainWindowChanged"];
/// The app's windows changed in a way that only the list cares about.
const LIST_NOTIFICATIONS: [&str; 5] =
    ["AXWindowCreated", "AXWindowMiniaturized", "AXWindowDeminiaturized", "AXApplicationHidden", "AXApplicationShown"];

unsafe extern "C-unwind" fn on_focus(
    _observer: NonNull<AXObserver>,
    element: NonNull<AXUIElement>,
    notification: NonNull<CFString>,
    refcon: *mut c_void,
) {
    log::guard("an app's window notification", || {
        model::request(false);
        // SAFETY: AX passes a valid notification name for the callback's duration.
        let name = unsafe { notification.as_ref() }.to_string();
        if !FOCUS_NOTIFICATIONS.contains(&name.as_str()) {
            return;
        }
        // A background app shuffling its windows says nothing about what the user is looking at.
        let pid = refcon as usize as i32;
        if frontmost_pid() != Some(pid) {
            return;
        }
        // SAFETY: AX passes a valid element (the newly focused window) for the callback's duration.
        if let Some(id) = window_id(unsafe { element.as_ref() }).or_else(|| focused_window(pid)) {
            touch(id);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: u32) -> WindowInfo {
        WindowInfo { id, pid: 1, owner: "App".into(), title: String::new(), bounds: (0.0, 0.0, 100.0, 100.0), layer: 0, state: crate::windows::WindowState::Normal }
    }

    fn ids(list: &[WindowInfo]) -> Vec<u32> {
        list.iter().map(|w| w.id).collect()
    }

    #[test]
    fn minimized_and_hidden_go_last() {
        let mut m = Mru::default();
        m.touch(3);
        m.touch(1); // most recent, but minimized
        let mut list = vec![win(1), win(2), win(3), win(4)];
        list[0].state = WindowState::Minimized;
        list[3].state = WindowState::Hidden;
        m.sort(&mut list);
        assert_eq!(ids(&list), [3, 2, 1, 4]);
    }

    #[test]
    fn most_recent_first() {
        let mut m = Mru::default();
        m.touch(1);
        m.touch(2);
        m.touch(3);
        m.touch(1);
        let mut list = vec![win(3), win(2), win(1)];
        m.sort(&mut list);
        assert_eq!(ids(&list), [1, 3, 2]);
    }

    #[test]
    fn unknown_windows_keep_stacking_order_after_known() {
        let mut m = Mru::default();
        m.touch(5);
        let mut list = vec![win(9), win(5), win(7)];
        m.sort(&mut list);
        assert_eq!(ids(&list), [5, 9, 7]);
    }

    #[test]
    fn late_news_slots_in_behind_newer_focus() {
        let mut m = Mru::default();
        m.touch(1);
        let activation = m.tick();
        m.touch(2);
        m.touch_at(3, activation);
        let mut list = vec![win(1), win(2), win(3)];
        m.sort(&mut list);
        assert_eq!(ids(&list), [2, 3, 1]);
    }

    #[test]
    fn older_news_cannot_demote() {
        let mut m = Mru::default();
        let old = m.tick();
        m.touch(1);
        m.touch(2);
        m.touch_at(2, old);
        let mut list = vec![win(1), win(2)];
        m.sort(&mut list);
        assert_eq!(ids(&list), [2, 1]);
    }

    #[test]
    fn capped() {
        let mut m = Mru::default();
        for id in 0..(CAP as u32 + 10) {
            m.touch(id);
        }
        assert_eq!(m.stamps.len(), CAP);
        assert!(m.stamps.contains_key(&(CAP as u32 + 9)));
        assert!(!m.stamps.contains_key(&0));
    }
}
