//! Closing windows and quitting apps.
//!
//! A window is closed by pressing its close button through Accessibility, exactly as if you
//! clicked the red button, so apps still ask about unsaved changes. Apps are quit with
//! `NSRunningApplication.terminate`, the same as choosing Quit from their menu.

use objc2_app_kit::NSRunningApplication;
use objc2_application_services::AXUIElement;
use objc2_core_foundation::CFRetained;

use crate::windows::{self, WindowInfo};
use crate::{ax, model};

/// Press the window's close button. Returns at once: the work, which waits on the window's
/// app, happens on the commands thread. Nothing happens if the window has no close button.
pub fn close_window(w: &WindowInfo) {
    let (pid, id) = (w.pid, w.id);
    model::run_later(move || {
        let Some(win) = windows::ax_window(pid, id) else { return };
        let Some(button) = ax::attr(&win, "AXCloseButton") else { return };
        // SAFETY: AXCloseButton is documented to hold an AXUIElement.
        let button: CFRetained<AXUIElement> = unsafe { CFRetained::cast_unchecked(button) };
        ax::perform(&button, "AXPress");
    });
}

pub fn quit_app(pid: i32) {
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        app.terminate();
    }
}
