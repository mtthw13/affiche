//! Window enumeration via CoreGraphics' `CGWindowListCopyWindowInfo`.
//!
//! Two layers, on purpose:
//! - `list_windows()` talks to macOS (FFI, CoreFoundation types, reference counting).
//! - `keep_window()` is *pure* Rust on plain data, so it can be unit-tested without a GUI.
//!   Keeping OS calls at the edge and logic in the middle is the single most useful habit
//!   for systems code — you'll reuse it for the Option-Tab state machine in hotkey.rs.

use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowName, kCGWindowNumber,
    kCGWindowOwnerName, kCGWindowOwnerPID,
};

/// Plain-old-data description of one window. Owns its Strings, so it outlives the
/// CoreFoundation objects it was read from (no borrowed lifetimes to fight with).
#[derive(Debug, Clone, PartialEq)]
pub struct WindowInfo {
    pub id: u32,
    pub pid: i32,
    pub owner: String,
    pub title: String,
    /// (x, y, width, height) in global screen points, origin top-left.
    pub bounds: (f64, f64, f64, f64),
    pub layer: i32,
}

/// Windows smaller than this (in points) are tooltips, status-bar helpers, etc.
const MIN_SIDE: f64 = 50.0;

/// Pure filter: is this a "real" app window a switcher should show?
/// Layer 0 is the normal window layer; menus, the Dock and overlays live on higher layers.
pub fn keep_window(w: &WindowInfo) -> bool {
    let (_, _, width, height) = w.bounds;
    w.layer == 0 && width >= MIN_SIDE && height >= MIN_SIDE && !w.owner.is_empty()
}

/// Ask the window server for all on-screen windows, front-to-back, and keep the real ones.
pub fn list_windows() -> Vec<WindowInfo> {
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    // Returns `Option<CFRetained<CFArray>>`: CFRetained is a smart pointer that calls
    // CFRelease when dropped — Rust's ownership replaces manual retain/release.
    let Some(array) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
        return Vec::new();
    };

    // SAFETY: Apple documents every element of this array as a CFDictionary. CoreFoundation
    // arrays are untyped, so we assert the element type ourselves — that's what `unsafe` means:
    // "compiler, trust me; I checked the docs".
    let array: CFRetained<CFArray<CFDictionary>> = unsafe { CFRetained::cast_unchecked(array) };

    let own_pid = std::process::id() as i32;
    let mut out = Vec::new();
    for dict in array.iter() {
        if let Some(w) = read_window(&dict)
            && keep_window(&w)
            && w.pid != own_pid
        {
            out.push(w);
        }
    }
    out
}

/// Look up `key` in an untyped CFDictionary. Returns a +1 retained value, or None.
fn value(dict: &CFDictionary, key: &CFString) -> Option<CFRetained<CFType>> {
    // SAFETY: keys of window-info dictionaries are CFStrings and values are CF objects.
    let typed: &CFDictionary<CFString, CFType> =
        unsafe { &*(dict as *const CFDictionary as *const CFDictionary<CFString, CFType>) };
    typed.get(key)
}

fn number(dict: &CFDictionary, key: &CFString) -> Option<i64> {
    value(dict, key)?.downcast::<CFNumber>().ok()?.as_i64()
}

fn string(dict: &CFDictionary, key: &CFString) -> String {
    value(dict, key)
        .and_then(|v| v.downcast::<CFString>().ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn read_window(dict: &CFDictionary) -> Option<WindowInfo> {
    // The `kCGWindow*` keys are `extern static`s exported by CoreGraphics; reading an
    // extern static is unsafe because Rust can't verify the linker gave us valid data.
    let (k_num, k_pid, k_layer, k_owner, k_name, k_bounds) = unsafe {
        (kCGWindowNumber, kCGWindowOwnerPID, kCGWindowLayer, kCGWindowOwnerName, kCGWindowName, kCGWindowBounds)
    };

    let bounds_dict = value(dict, k_bounds)?.downcast::<CFDictionary>().ok()?;
    let mut rect = CGRect::default();
    // SAFETY: `rect` is a valid, writable CGRect for the duration of the call.
    let ok = unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds_dict), &mut rect) };
    if !ok {
        return None;
    }

    Some(WindowInfo {
        id: number(dict, k_num)? as u32,
        pid: number(dict, k_pid)? as i32,
        layer: number(dict, k_layer).unwrap_or(0) as i32,
        owner: string(dict, k_owner),
        // Empty unless this process has Screen Recording permission (macOS privacy rule).
        title: string(dict, k_name),
        bounds: (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(layer: i32, w: f64, h: f64, owner: &str) -> WindowInfo {
        WindowInfo { id: 1, pid: 1, owner: owner.into(), title: String::new(), bounds: (0.0, 0.0, w, h), layer }
    }

    #[test]
    fn keeps_normal_windows() {
        assert!(keep_window(&win(0, 800.0, 600.0, "Safari")));
    }

    #[test]
    fn drops_higher_layers() {
        assert!(!keep_window(&win(25, 800.0, 600.0, "Dock")));
    }

    #[test]
    fn drops_tiny_windows() {
        assert!(!keep_window(&win(0, 20.0, 600.0, "Helper")));
        assert!(!keep_window(&win(0, 600.0, 10.0, "Helper")));
    }

    #[test]
    fn drops_ownerless_windows() {
        assert!(!keep_window(&win(0, 800.0, 600.0, "")));
    }
}
