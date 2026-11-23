//! Window enumeration: every real window on every Space, including minimized windows and
//! windows of hidden apps.
//!
//! Two layers, on purpose:
//! - The OS calls (`list_windows`, `ax_window`) read the window server and Accessibility.
//! - `keep_window()` and `classify()` are *pure* Rust on plain data, so they are unit-tested.
//!
//! Where the data comes from:
//! - The window server (`CGWindowListCopyWindowInfo`) lists every window, front to back, but
//!   off-screen ones include plenty of invisible helper windows.
//! - Accessibility (`AXWindows`) tells real windows apart and says which are minimized, but
//!   only for the current Space. For windows on other Spaces we ask the window server which
//!   Space they're on and confirm them through `skylight::all_ax_windows`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use objc2_app_kit::NSRunningApplication;
use objc2_application_services::{AXError, AXUIElement};
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowName, kCGWindowNumber,
    kCGWindowOwnerName, kCGWindowOwnerPID,
};

use crate::ax;
use crate::skylight::{self, SpacePlace};

/// How a listed window is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    /// On screen, or on another Space.
    Normal,
    /// Minimized into the Dock.
    Minimized,
    /// Its app is hidden (⌘H).
    Hidden,
}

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
    pub state: WindowState,
}

/// Windows smaller than this (in points) are tooltips, status-bar helpers, etc.
const MIN_SIDE: f64 = 50.0;

/// Pure filter: is this a "real" app window a switcher should show?
/// Layer 0 is the normal window layer; menus, the Dock and overlays live on higher layers.
pub fn keep_window(w: &WindowInfo) -> bool {
    let (_, _, width, height) = w.bounds;
    w.layer == 0 && width >= MIN_SIDE && height >= MIN_SIDE && !w.owner.is_empty()
}

/// What Accessibility knows about a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxKnown {
    /// Not one of the app's real windows (or we couldn't tell).
    Unknown,
    Window { minimized: bool },
}

/// Pure: should an off-screen window be listed, and how?
/// On-screen windows are always `Normal`; this decides for the rest.
pub fn classify(ax: AxKnown, app_hidden: bool, place: SpacePlace) -> Option<WindowState> {
    match ax {
        AxKnown::Unknown => None,
        AxKnown::Window { minimized: true } => Some(WindowState::Minimized),
        AxKnown::Window { minimized: false } if app_hidden => Some(WindowState::Hidden),
        AxKnown::Window { minimized: false } => match place {
            SpacePlace::Other => Some(WindowState::Normal),
            // Off screen on a Space that's showing, yet neither minimized nor hidden: a helper.
            SpacePlace::Current | SpacePlace::Nowhere => None,
        },
    }
}

/// Raw row from the window server.
struct Raw {
    info: WindowInfo,
    on_screen: bool,
}

/// List every real window, front to back (on-screen first, in stacking order).
pub fn list_windows() -> Vec<WindowInfo> {
    let own_pid = std::process::id() as i32;
    let raws: Vec<Raw> = raw_windows().into_iter().filter(|r| keep_window(&r.info) && r.info.pid != own_pid).collect();

    // Accessibility windows, per app, only for apps that have off-screen candidates.
    let mut per_app: HashMap<i32, AppWindows> = HashMap::new();
    let mut out = Vec::new();
    for raw in raws {
        if raw.on_screen {
            out.push(raw.info);
            continue;
        }
        // Minimized windows and hidden apps' windows still belong to a Space; the many
        // invisible helper windows don't. Checking that first is cheap and spares asking
        // most apps over Accessibility (several ms each).
        let place = match skylight::space_place(raw.info.id) {
            Some(SpacePlace::Nowhere) => continue,
            Some(place) => place,
            None => SpacePlace::Nowhere,
        };
        let pid = raw.info.pid;
        let app = per_app.entry(pid).or_insert_with(|| AppWindows::read(pid));
        let mut known = app.known(raw.info.id);
        if known == AxKnown::Unknown && place == SpacePlace::Other {
            known = other_space_window(pid, raw.info.id);
        }
        if let Some(state) = classify(known, app.hidden, place) {
            out.push(WindowInfo { state, ..raw.info });
        }
    }
    out
}

/// The Accessibility element for a listed window, on any Space.
pub fn ax_window(pid: i32, id: u32) -> Option<CFRetained<AXUIElement>> {
    // SAFETY: creating an AX handle for a pid is always allowed.
    let app = unsafe { AXUIElement::new_application(pid) };
    if let Some(el) = ax::elements(&app, "AXWindows").into_iter().find(|w| window_id(w) == Some(id)) {
        return Some(el);
    }
    BRUTE.with(|b| b.borrow().get(&pid).and_then(|e| e.windows.iter().find(|(wid, _)| *wid == id).map(|(_, el)| el.clone())))
        .or_else(|| {
            refresh_brute(pid);
            BRUTE.with(|b| b.borrow().get(&pid).and_then(|e| e.windows.iter().find(|(wid, _)| *wid == id).map(|(_, el)| el.clone())))
        })
}

// ---------- Accessibility lookups ----------

unsafe extern "C" {
    fn _AXUIElementGetWindow(element: &AXUIElement, out: *mut u32) -> AXError;
}

pub fn window_id(el: &AXUIElement) -> Option<u32> {
    let mut id = 0u32;
    // SAFETY: `el` is a valid AX element and `id` a valid out pointer.
    (unsafe { _AXUIElementGetWindow(el, &mut id) } == AXError::Success && id != 0).then_some(id)
}

fn is_minimized(el: &AXUIElement) -> bool {
    ax::attr(el, "AXMinimized").and_then(|v| v.downcast::<CFBoolean>().ok()).is_some_and(|b| b.as_bool())
}

/// One app's current-Space windows, from `AXWindows`.
struct AppWindows {
    hidden: bool,
    minimized: HashMap<u32, bool>,
}

impl AppWindows {
    fn read(pid: i32) -> Self {
        let hidden = NSRunningApplication::runningApplicationWithProcessIdentifier(pid).is_some_and(|a| a.isHidden());
        // SAFETY: creating an AX handle for a pid is always allowed.
        let app = unsafe { AXUIElement::new_application(pid) };
        // A hung app must not freeze the switcher.
        // SAFETY: plain AX call on a valid element.
        unsafe { app.set_messaging_timeout(0.25) };
        let minimized = ax::elements(&app, "AXWindows")
            .iter()
            .filter_map(|w| Some((window_id(w)?, is_minimized(w))))
            .collect();
        AppWindows { hidden, minimized }
    }

    fn known(&self, id: u32) -> AxKnown {
        match self.minimized.get(&id) {
            Some(&minimized) => AxKnown::Window { minimized },
            None => AxKnown::Unknown,
        }
    }
}

/// Windows found by the slow all-Spaces search, per app.
struct BruteEntry {
    windows: Vec<(u32, CFRetained<AXUIElement>)>,
    /// Window ids the last search already looked for (found or not), so we don't repeat it.
    checked: HashSet<u32>,
}

thread_local! {
    static BRUTE: RefCell<HashMap<i32, BruteEntry>> = RefCell::new(HashMap::new());
}

fn refresh_brute(pid: i32) {
    let windows: Vec<(u32, CFRetained<AXUIElement>)> =
        skylight::all_ax_windows(pid).into_iter().filter_map(|el| Some((window_id(&el)?, el))).collect();
    let mut checked: HashSet<u32> = windows.iter().map(|(id, _)| *id).collect();
    BRUTE.with(|b| {
        if let Some(old) = b.borrow().get(&pid) {
            checked.extend(old.checked.iter().copied());
        }
    });
    BRUTE.with(|b| b.borrow_mut().insert(pid, BruteEntry { windows, checked }));
}

/// A window on another Space: is it real, and is it minimized?
fn other_space_window(pid: i32, id: u32) -> AxKnown {
    let seen = BRUTE.with(|b| b.borrow().get(&pid).is_some_and(|e| e.checked.contains(&id)));
    if !seen {
        refresh_brute(pid);
        BRUTE.with(|b| {
            if let Some(e) = b.borrow_mut().get_mut(&pid) {
                e.checked.insert(id);
            }
        });
    }
    BRUTE.with(|b| {
        b.borrow()
            .get(&pid)
            .and_then(|e| e.windows.iter().find(|(wid, _)| *wid == id))
            .map_or(AxKnown::Unknown, |(_, el)| AxKnown::Window { minimized: is_minimized(el) })
    })
}

// ---------- Window server ----------

fn raw_windows() -> Vec<Raw> {
    // All windows, not just on-screen ones: other Spaces, minimized and hidden windows too.
    let options = CGWindowListOption::OptionAll | CGWindowListOption::ExcludeDesktopElements;
    let Some(array) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
        return Vec::new();
    };
    // SAFETY: Apple documents every element of this array as a CFDictionary.
    let array: CFRetained<CFArray<CFDictionary>> = unsafe { CFRetained::cast_unchecked(array) };
    array.iter().filter_map(|d| read_window(&d)).collect()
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

fn read_window(dict: &CFDictionary) -> Option<Raw> {
    // SAFETY: reading CoreGraphics-exported constants.
    let (k_num, k_pid, k_layer, k_owner, k_name, k_bounds, k_onscreen) = unsafe {
        (kCGWindowNumber, kCGWindowOwnerPID, kCGWindowLayer, kCGWindowOwnerName, kCGWindowName, kCGWindowBounds, kCGWindowIsOnscreen)
    };

    let bounds_dict = value(dict, k_bounds)?.downcast::<CFDictionary>().ok()?;
    let mut rect = CGRect::default();
    // SAFETY: `rect` is a valid, writable CGRect for the duration of the call.
    let ok = unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds_dict), &mut rect) };
    if !ok {
        return None;
    }
    let on_screen = value(dict, k_onscreen).and_then(|v| v.downcast::<CFBoolean>().ok()).is_some_and(|b| b.as_bool());

    Some(Raw {
        info: WindowInfo {
            id: number(dict, k_num)? as u32,
            pid: number(dict, k_pid)? as i32,
            layer: number(dict, k_layer).unwrap_or(0) as i32,
            owner: string(dict, k_owner),
            // Empty unless this process has Screen Recording permission (macOS privacy rule).
            title: string(dict, k_name),
            bounds: (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height),
            state: WindowState::Normal,
        },
        on_screen,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(layer: i32, w: f64, h: f64, owner: &str) -> WindowInfo {
        WindowInfo {
            id: 1,
            pid: 1,
            owner: owner.into(),
            title: String::new(),
            bounds: (0.0, 0.0, w, h),
            layer,
            state: WindowState::Normal,
        }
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

    const WIN: AxKnown = AxKnown::Window { minimized: false };
    const MIN: AxKnown = AxKnown::Window { minimized: true };

    #[test]
    fn minimized_windows_are_listed_anywhere() {
        for place in [SpacePlace::Current, SpacePlace::Other, SpacePlace::Nowhere] {
            assert_eq!(classify(MIN, false, place), Some(WindowState::Minimized));
        }
    }

    #[test]
    fn hidden_app_windows_are_listed() {
        assert_eq!(classify(WIN, true, SpacePlace::Current), Some(WindowState::Hidden));
        assert_eq!(classify(WIN, true, SpacePlace::Other), Some(WindowState::Hidden));
    }

    #[test]
    fn minimized_beats_hidden() {
        assert_eq!(classify(MIN, true, SpacePlace::Current), Some(WindowState::Minimized));
    }

    #[test]
    fn other_space_windows_are_normal() {
        assert_eq!(classify(WIN, false, SpacePlace::Other), Some(WindowState::Normal));
    }

    #[test]
    fn offscreen_helpers_on_current_space_are_dropped() {
        assert_eq!(classify(WIN, false, SpacePlace::Current), None);
        assert_eq!(classify(WIN, false, SpacePlace::Nowhere), None);
    }

    #[test]
    fn non_windows_are_dropped() {
        assert_eq!(classify(AxKnown::Unknown, true, SpacePlace::Other), None);
    }
}
