//! Dock hover detection through Accessibility.
//!
//! The Dock exposes its icons as an `AXList` of `AXDockItem`s. When the pointer rests on an
//! icon the list's *selected children* change, and an `AXObserver` tells us so. That is the
//! same signal VoiceOver uses, and it needs only the Accessibility permission.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{self, NonNull};

use objc2_app_kit::NSRunningApplication;
use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, CGRect, kCFRunLoopCommonModes};
use objc2_foundation::NSString;

use crate::ax;

struct DockWatch {
    pid: i32,
    list: CFRetained<AXUIElement>,
    _observer: CFRetained<AXObserver>,
}

thread_local! {
    static WATCH: RefCell<Option<DockWatch>> = const { RefCell::new(None) };
}

/// The hovered Dock icon, for an app or folder.
pub struct Hovered {
    pub folder: bool,
    pub path: PathBuf,
    /// The icon's frame in AX coordinates (origin top-left of the main screen).
    pub frame: CGRect,
}

fn dock_pid() -> Option<i32> {
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str("com.apple.dock"));
    apps.iter().next().map(|a| a.processIdentifier())
}

/// Start (or restart, if the Dock was relaunched) watching. Returns whether we're watching.
pub fn ensure_installed() -> bool {
    let Some(pid) = dock_pid() else { return false };
    if WATCH.with(|w| w.borrow().as_ref().map(|w| w.pid) == Some(pid)) {
        return true;
    }
    // SAFETY: creating an AX handle for a pid is always allowed.
    let app = unsafe { AXUIElement::new_application(pid) };
    let Some(list) = ax::elements(&app, "AXChildren")
        .into_iter()
        .find(|el| ax::string(el, "AXRole").as_deref() == Some("AXList"))
    else {
        return false; // No Accessibility permission yet, or the Dock is still starting.
    };

    let mut observer: *mut AXObserver = ptr::null_mut();
    // SAFETY: `on_change` matches AXObserverCallback; `observer` is a valid out pointer.
    let err = unsafe { AXObserver::create(pid, Some(on_change), NonNull::from(&mut observer)) };
    let Some(observer) = NonNull::new(observer).filter(|_| err == AXError::Success) else {
        return false;
    };
    // SAFETY: AXObserverCreate returned a +1 retained observer.
    let observer = unsafe { CFRetained::from_raw(observer) };
    // SAFETY: valid observer, element and notification name; refcon unused.
    let err = unsafe {
        observer.add_notification(&list, &CFString::from_str("AXSelectedChildrenChanged"), ptr::null_mut())
    };
    if err != AXError::Success {
        return false;
    }
    let Some(main) = CFRunLoop::main() else { return false };
    // SAFETY: the observer is valid.
    let source = unsafe { observer.run_loop_source() };
    // SAFETY: reading a CoreFoundation-exported constant.
    main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });

    WATCH.with(|w| *w.borrow_mut() = Some(DockWatch { pid, list, _observer: observer }));
    true
}

unsafe extern "C-unwind" fn on_change(
    _observer: NonNull<AXObserver>,
    _element: NonNull<AXUIElement>,
    _notification: NonNull<CFString>,
    _refcon: *mut c_void,
) {
    crate::log::guard("a Dock notification", crate::controller::dock_hover_changed);
}

/// Which icon is the pointer over right now?
pub fn hovered() -> Option<Hovered> {
    WATCH.with(|w| {
        let w = w.borrow();
        let list = &w.as_ref()?.list;
        let item = ax::elements(list, "AXSelectedChildren").into_iter().next()?;
        let folder = match ax::string(&item, "AXSubrole")?.as_str() {
            "AXApplicationDockItem" => false,
            "AXFolderDockItem" | "AXDirectoryDockItem" => true,
            _ => return None,
        };
        Some(Hovered { folder, path: ax::url_path(&item, "AXURL")?, frame: ax::frame(&item)? })
    })
}

/// Process ids of running apps launched from `path`.
pub fn pids_for(path: &std::path::Path) -> Vec<i32> {
    objc2_app_kit::NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| {
            app.bundleURL()
                .and_then(|u| u.path())
                .is_some_and(|p| std::path::Path::new(&p.to_string()) == path)
        })
        .map(|app| app.processIdentifier())
        .collect()
}
