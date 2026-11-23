//! Closing windows and quitting apps.
//!
//! A window is closed by pressing its close button through Accessibility, exactly as if you
//! clicked the red button, so apps still ask about unsaved changes. Apps are quit with
//! `NSRunningApplication.terminate`, the same as choosing Quit from their menu.

use objc2_app_kit::NSRunningApplication;
use objc2_application_services::AXUIElement;
use objc2_core_foundation::CFRetained;

use crate::ax;
use crate::windows::{self, WindowInfo};

/// Press the window's close button. Returns false if it has none (or can't be reached).
pub fn close_window(w: &WindowInfo) -> bool {
    let Some(win) = windows::ax_window(w.pid, w.id) else { return false };
    let Some(button) = ax::attr(&win, "AXCloseButton") else { return false };
    // SAFETY: AXCloseButton is documented to hold an AXUIElement.
    let button: CFRetained<AXUIElement> = unsafe { CFRetained::cast_unchecked(button) };
    ax::perform(&button, "AXPress");
    true
}

pub fn quit_app(pid: i32) {
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        app.terminate();
    }
}

/// Does the app have windows other than `closed` (on any Space, minimized or hidden)?
pub fn has_other_windows(pid: i32, closed: &[u32]) -> bool {
    windows::list_windows().iter().any(|w| w.pid == pid && !closed.contains(&w.id))
}
