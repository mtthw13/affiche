//! Most-recently-used window order.
//!
//! The window server lists windows by stacking order, which drifts from "the order I used them"
//! (activating an app can raise several of its windows; windows on other displays interleave).
//! So we record focus changes ourselves:
//! - NSWorkspace tells us when another app becomes active → note its focused window and move
//!   our single AX observer onto that app.
//! - The AX observer reports `AXFocusedWindowChanged` within the active app.
//! - `focus::focus` notes the window it just raised.
//!
//! As in windows.rs, the ordering logic (`Mru`) is pure Rust and unit-tested; the OS glue
//! lives at the bottom.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{NSWorkspace, NSWorkspaceDidActivateApplicationNotification};
use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, kCFRunLoopCommonModes};

use crate::ax;
use crate::windows::WindowInfo;

/// Window ids, most recent first.
#[derive(Default)]
pub struct Mru {
    order: Vec<u32>,
}

/// Forget windows beyond this many (closed windows never get removed otherwise).
const CAP: usize = 512;

impl Mru {
    /// `id` was just focused.
    pub fn touch(&mut self, id: u32) {
        self.order.retain(|&x| x != id);
        self.order.insert(0, id);
        self.order.truncate(CAP);
    }

    /// Sort `list` (in stacking order) by recency. Windows we've seen focused come first, most
    /// recent first; the rest keep their stacking order after them.
    pub fn sort(&self, list: &mut [WindowInfo]) {
        list.sort_by_key(|w| self.order.iter().position(|&x| x == w.id).unwrap_or(usize::MAX));
    }

    /// Seed from a stacking-order listing, keeping anything already known in front.
    pub fn seed(&mut self, list: &[WindowInfo]) {
        for w in list {
            if !self.order.contains(&w.id) {
                self.order.push(w.id);
            }
        }
        self.order.truncate(CAP);
    }
}

// ---------- OS glue (main thread only) ----------

unsafe extern "C" {
    fn _AXUIElementGetWindow(element: &AXUIElement, out: *mut u32) -> AXError;
}

struct Watch {
    mru: Mru,
    /// Observer on the active app: (pid, observer).
    observer: Option<(i32, CFRetained<AXObserver>)>,
    _activation: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

thread_local! {
    static WATCH: RefCell<Watch> = RefCell::new(Watch { mru: Mru::default(), observer: None, _activation: None });
}

/// Start tracking. Call once on the main thread at launch.
pub fn start(initial: &[WindowInfo]) {
    WATCH.with(|w| w.borrow_mut().mru.seed(initial));
    let block = RcBlock::new(|_note| app_activated());
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: valid name and block; queue None delivers on the posting (main) thread.
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidActivateApplicationNotification),
            None,
            None,
            &block,
        )
    };
    WATCH.with(|w| w.borrow_mut()._activation = Some(token));
    app_activated();
}

/// Record a window as just used.
pub fn touch(id: u32) {
    WATCH.with(|w| w.borrow_mut().mru.touch(id));
}

/// Sort a stacking-order listing by recency. First re-reads the focused window, in case a
/// notification was missed (e.g. Accessibility was granted after launch).
pub fn sort(list: &mut [WindowInfo]) {
    if let Some(id) = frontmost_focused_window() {
        touch(id);
    }
    WATCH.with(|w| w.borrow().mru.sort(list));
}

fn window_id(el: &AXUIElement) -> Option<u32> {
    let mut id = 0u32;
    // SAFETY: `el` is a valid AX element and `id` a valid out pointer.
    (unsafe { _AXUIElementGetWindow(el, &mut id) } == AXError::Success && id != 0).then_some(id)
}

fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier())
}

fn frontmost_focused_window() -> Option<u32> {
    let pid = frontmost_pid()?;
    if pid == std::process::id() as i32 {
        return None;
    }
    // SAFETY: creating an AX handle for a pid is always allowed.
    let app = unsafe { AXUIElement::new_application(pid) };
    let win = ax::attr(&app, "AXFocusedWindow")?.downcast::<AXUIElement>().ok()?;
    window_id(&win)
}

fn app_activated() {
    if let Some(id) = frontmost_focused_window() {
        touch(id);
    }
    let Some(pid) = frontmost_pid() else { return };
    if pid == std::process::id() as i32 {
        return; // Keep watching the previous app; our own panels aren't windows we list.
    }
    if WATCH.with(|w| w.borrow().observer.as_ref().map(|o| o.0) == Some(pid)) {
        return;
    }
    let observer = observe(pid);
    // Dropping the old observer removes its run-loop source with it.
    WATCH.with(|w| w.borrow_mut().observer = observer.map(|o| (pid, o)));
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
    // SAFETY: valid observer, element and notification name; refcon unused.
    let err = unsafe {
        observer.add_notification(&app, &CFString::from_str("AXFocusedWindowChanged"), ptr::null_mut())
    };
    if err != AXError::Success {
        return None;
    }
    let main = CFRunLoop::main()?;
    // SAFETY: the observer is valid.
    let source = unsafe { observer.run_loop_source() };
    // SAFETY: reading a CoreFoundation-exported constant.
    main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    Some(observer)
}

unsafe extern "C-unwind" fn on_focus(
    _observer: NonNull<AXObserver>,
    element: NonNull<AXUIElement>,
    _notification: NonNull<CFString>,
    _refcon: *mut c_void,
) {
    // SAFETY: AX passes a valid element (the newly focused window) for the callback's duration.
    if let Some(id) = window_id(unsafe { element.as_ref() }) {
        touch(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: u32) -> WindowInfo {
        WindowInfo { id, pid: 1, owner: "App".into(), title: String::new(), bounds: (0.0, 0.0, 100.0, 100.0), layer: 0 }
    }

    fn ids(list: &[WindowInfo]) -> Vec<u32> {
        list.iter().map(|w| w.id).collect()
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
    fn seed_appends_behind_known() {
        let mut m = Mru::default();
        m.touch(2);
        m.seed(&[win(1), win(2), win(3)]);
        let mut list = vec![win(3), win(1), win(2)];
        m.sort(&mut list);
        assert_eq!(ids(&list), [2, 1, 3]);
    }

    #[test]
    fn capped() {
        let mut m = Mru::default();
        for id in 0..(CAP as u32 + 10) {
            m.touch(id);
        }
        assert_eq!(m.order.len(), CAP);
        assert_eq!(m.order[0], CAP as u32 + 9);
    }
}
