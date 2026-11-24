//! Small helpers over the Accessibility (AX) API: read attributes as Rust values.
//!
//! AX attribute names are C `#define` string macros, so the bindings don't export them;
//! we build them from their documented string values ("AXWindows", "AXRaise", …).

use std::ptr::{self, NonNull};

use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect, CGSize,
};

pub fn cfstr(s: &str) -> CFRetained<CFString> {
    CFString::from_str(s)
}

/// How long any Accessibility call in this process waits for the other app to answer.
/// (The system default is about six seconds, long enough for one hung app to freeze us.)
pub const TIMEOUT_SECONDS: f32 = 0.3;

/// Apply `TIMEOUT_SECONDS` to every Accessibility call we make. Call once at launch.
pub fn set_global_timeout() {
    // SAFETY: plain AX calls; a timeout set on the system-wide element applies process-wide.
    unsafe { AXUIElement::new_system_wide().set_messaging_timeout(TIMEOUT_SECONDS) };
}

/// An Accessibility handle that may be used from another thread.
pub struct SendElement(pub CFRetained<AXUIElement>);
// SAFETY: an AXUIElement is an immutable handle (a pid and an element id); the AX calls that
// take one are safe to make from any thread.
unsafe impl Send for SendElement {}

/// Copy one attribute. Returns None on any AX error (missing attribute, app not responding…).
pub fn attr(el: &AXUIElement, name: &str) -> Option<CFRetained<CFType>> {
    let mut out: *const CFType = ptr::null();
    // SAFETY: `out` is a valid place to write one +1 retained CFTypeRef.
    let err = unsafe { el.copy_attribute_value(&cfstr(name), NonNull::from(&mut out)) };
    if err != AXError::Success {
        return None;
    }
    // SAFETY: on success AX hands us ownership of a +1 retained object (or null).
    NonNull::new(out as *mut CFType).map(|p| unsafe { CFRetained::from_raw(p) })
}

pub fn string(el: &AXUIElement, name: &str) -> Option<String> {
    Some(attr(el, name)?.downcast::<CFString>().ok()?.to_string())
}

pub fn url_path(el: &AXUIElement, name: &str) -> Option<std::path::PathBuf> {
    attr(el, name)?.downcast::<CFURL>().ok()?.to_file_path()
}

/// Like `elements`, but None if the app did not answer (it is hung, busy or quitting),
/// rather than answering that it has none.
pub fn elements_if_answered(el: &AXUIElement, name: &str) -> Option<Vec<CFRetained<AXUIElement>>> {
    let mut out: *const CFType = ptr::null();
    // SAFETY: `out` is a valid place to write one +1 retained CFTypeRef.
    let err = unsafe { el.copy_attribute_value(&cfstr(name), NonNull::from(&mut out)) };
    if err == AXError::CannotComplete {
        return None;
    }
    // SAFETY: on success AX hands us ownership of a +1 retained object (or null).
    let value = NonNull::new(out as *mut CFType).filter(|_| err == AXError::Success).map(|p| unsafe { CFRetained::from_raw(p) });
    let Some(array) = value.and_then(|v| v.downcast::<CFArray>().ok()) else {
        return Some(Vec::new());
    };
    // SAFETY: these attributes are documented as arrays of AXUIElementRef.
    let array: CFRetained<CFArray<AXUIElement>> = unsafe { CFRetained::cast_unchecked(array) };
    Some(array.iter().collect())
}

/// An attribute whose value is an array of UI elements (AXChildren, AXWindows, …).
pub fn elements(el: &AXUIElement, name: &str) -> Vec<CFRetained<AXUIElement>> {
    let Some(array) = attr(el, name).and_then(|v| v.downcast::<CFArray>().ok()) else {
        return Vec::new();
    };
    // SAFETY: these attributes are documented as arrays of AXUIElementRef.
    let array: CFRetained<CFArray<AXUIElement>> = unsafe { CFRetained::cast_unchecked(array) };
    array.iter().collect()
}

/// AXPosition + AXSize as a rect in AX coordinates (global, origin top-left of the main screen).
pub fn frame(el: &AXUIElement) -> Option<CGRect> {
    let pos = attr(el, "AXPosition")?.downcast::<AXValue>().ok()?;
    let size = attr(el, "AXSize")?.downcast::<AXValue>().ok()?;
    let mut p = CGPoint::default();
    let mut s = CGSize::default();
    // SAFETY: each pointer is valid for the struct type named by the AXValueType.
    let ok = unsafe {
        pos.value(AXValueType::CGPoint, NonNull::from(&mut p).cast())
            && size.value(AXValueType::CGSize, NonNull::from(&mut s).cast())
    };
    ok.then_some(CGRect { origin: p, size: s })
}

pub fn set_bool(el: &AXUIElement, name: &str, value: bool) {
    // SAFETY: AX accepts a CFBoolean for boolean attributes.
    unsafe { el.set_attribute_value(&cfstr(name), CFBoolean::new(value)) };
}

pub fn perform(el: &AXUIElement, action: &str) {
    // SAFETY: plain AX call on a valid element.
    unsafe { el.perform_action(&cfstr(action)) };
}

/// Move and resize a window. `r` is in AX coordinates.
/// Size is set before and after the move: a window can't grow past the edge of the screen it
/// is on, so the first resize may be clipped until the move has happened.
pub fn set_frame(el: &AXUIElement, r: CGRect) {
    let (mut p, mut s) = (r.origin, r.size);
    // SAFETY: each pointer is valid for the struct type named by the AXValueType; AX copies it.
    let (pos, size) = unsafe {
        (
            AXValue::new(AXValueType::CGPoint, NonNull::from(&mut p).cast()),
            AXValue::new(AXValueType::CGSize, NonNull::from(&mut s).cast()),
        )
    };
    let (Some(pos), Some(size)) = (pos, size) else { return };
    // SAFETY: AX accepts AXValues for these attributes.
    unsafe {
        el.set_attribute_value(&cfstr("AXSize"), &size);
        el.set_attribute_value(&cfstr("AXPosition"), &pos);
        el.set_attribute_value(&cfstr("AXSize"), &size);
    }
}

pub fn bool(el: &AXUIElement, name: &str) -> bool {
    attr(el, name).and_then(|v| v.downcast::<CFBoolean>().ok()).is_some_and(|b| b.as_bool())
}
