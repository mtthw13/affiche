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
