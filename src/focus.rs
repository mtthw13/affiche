//! Bring one specific window to the front.
//!
//! CoreGraphics identifies windows by `CGWindowID`; Accessibility identifies them by
//! `AXUIElement`. The private (but long-stable, and used by every window switcher)
//! `_AXUIElementGetWindow` maps one to the other.

use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_application_services::{AXError, AXUIElement};

use crate::{ax, recency};
use crate::windows::WindowInfo;

unsafe extern "C" {
    fn _AXUIElementGetWindow(element: &AXUIElement, out: *mut u32) -> AXError;
}

pub fn focus(w: &WindowInfo) {
    recency::touch(w.id);
    // SAFETY: creating an AX element for a pid is always allowed; it's just a handle.
    let app = unsafe { AXUIElement::new_application(w.pid) };
    for win in ax::elements(&app, "AXWindows") {
        let mut id = 0u32;
        // SAFETY: `win` is a valid window element and `id` is a valid out pointer.
        if unsafe { _AXUIElementGetWindow(&win, &mut id) } == AXError::Success && id == w.id {
            if ax::attr(&win, "AXMinimized").is_some() {
                ax::set_bool(&win, "AXMinimized", false);
            }
            ax::set_bool(&win, "AXMain", true);
            ax::perform(&win, "AXRaise");
            break;
        }
    }
    ax::set_bool(&app, "AXFrontmost", true);
    if let Some(running) = NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid) {
        running.activateWithOptions(NSApplicationActivationOptions::empty());
    }
}
