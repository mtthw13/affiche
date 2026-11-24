//! Bring one specific window to the front: un-minimize it or unhide its app if needed, and
//! switch to its Space if it lives on another one.
//!
//! CoreGraphics identifies windows by `CGWindowID`; Accessibility identifies them by
//! `AXUIElement`. `windows::ax_window` maps one to the other, on any Space.

use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_application_services::AXUIElement;

use crate::windows::{self, WindowInfo, WindowState};
use crate::{ax, model, recency, skylight};

/// Focus `w`. Returns at once: the work, which waits on the window's app, happens on the
/// commands thread.
pub fn focus(w: &WindowInfo) {
    recency::touch(w.id);
    let w = w.clone();
    model::run_later(move || focus_now(&w));
}

fn focus_now(w: &WindowInfo) {
    let running = NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid);
    if w.state == WindowState::Hidden
        && let Some(app) = &running
    {
        app.unhide();
    }
    let window = windows::ax_window(w.pid, w.id);
    if let Some(win) = &window
        && w.state == WindowState::Minimized
    {
        ax::set_bool(win, "AXMinimized", false);
    }
    // The window server call picks the exact window and switches Space if needed; AX then
    // raises it above the app's other windows.
    let forwarded = skylight::bring_forward(w.pid, w.id);
    if let Some(win) = &window {
        ax::set_bool(win, "AXMain", true);
        ax::perform(win, "AXRaise");
    }
    if !forwarded {
        // SAFETY: creating an AX element for a pid is always allowed; it's just a handle.
        let app = unsafe { AXUIElement::new_application(w.pid) };
        ax::set_bool(&app, "AXFrontmost", true);
        if let Some(running) = running {
            running.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }
}
