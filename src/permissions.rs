//! The two privacy permissions this app needs, and nothing else.
//!
//! - Accessibility: to read and focus other apps' windows (and later, the Dock's icons).
//! - Screen Recording: to read window titles and capture thumbnails.
//!
//! The `*_granted` checks never show a dialog. Only `request()` does, and it is only
//! called when you click "Request permissions" in the menu.

use objc2_application_services::{AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CFType};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};

pub fn accessibility_granted() -> bool {
    // SAFETY: plain C function with no arguments.
    unsafe { AXIsProcessTrusted() }
}

pub fn screen_recording_granted() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Shows the system prompts for whichever permissions are still missing.
pub fn request() {
    if !accessibility_granted() {
        // Build the options dictionary { kAXTrustedCheckOptionPrompt: true }.
        // SAFETY: reading an extern static exported by the framework.
        let key: &CFString = unsafe { kAXTrustedCheckOptionPrompt };
        let yes: &CFBoolean = CFBoolean::new(true);
        let dict = CFDictionary::<CFType, CFType>::from_slices(&[key.as_ref()], &[yes.as_ref()]);
        // SAFETY: the dictionary has the key/value types Apple documents.
        unsafe { AXIsProcessTrustedWithOptions(Some(dict.as_opaque())) };
    }
    if !screen_recording_granted() {
        CGRequestScreenCaptureAccess();
    }
}
