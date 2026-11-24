//! A second way to hear Option-Tab and Option-`: system hotkeys (Carbon `RegisterEventHotKey`).
//!
//! The key tap (`eventtap.rs`) is the main way, but macOS hides every key press from key taps
//! while any app has Secure Keyboard Entry on, and that state can get stuck on after the lock
//! screen. System hotkeys are still delivered then. They need no permission.
//!
//! While the switcher is open, the keys used inside it are registered the same way.
//!
//! When the tap is working it sees the key first and swallows it, so the hotkey never fires;
//! a press the tap did see is ignored here in any case (`tap_saw_it`).

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::hotkey::KeyEvent;

const KEY_TAB: u32 = 48;
const KEY_GRAVE: u32 = 50;
const OPTION: u32 = 0x0800;
const SHIFT: u32 = 0x0200;
/// 'keyb', kEventHotKeyPressed, '----', 'hkid', and our own signature 'AFCH'.
const CLASS_KEYBOARD: u32 = 0x6B65_7962;
const HOT_KEY_PRESSED: u32 = 5;
const PARAM_DIRECT_OBJECT: u32 = 0x2D2D_2D2D;
const TYPE_HOT_KEY_ID: u32 = 0x686B_6964;
const SIGNATURE: u32 = 0x4146_4348;

const KEYS: [(u32, u32, KeyEvent); 4] = [
    (KEY_TAB, OPTION, KeyEvent::Tab),
    (KEY_TAB, OPTION | SHIFT, KeyEvent::ShiftTab),
    (KEY_GRAVE, OPTION, KeyEvent::Grave),
    (KEY_GRAVE, OPTION | SHIFT, KeyEvent::ShiftGrave),
];

/// Registered only while the switcher is open (Option is down then): moving, choosing,
/// cancelling, closing a window and quitting an app.
const NAVIGATION: [(u32, KeyEvent); 9] = [
    (123, KeyEvent::Left),
    (124, KeyEvent::Right),
    (125, KeyEvent::Down),
    (126, KeyEvent::Up),
    (36, KeyEvent::Return),
    (76, KeyEvent::Return),
    (53, KeyEvent::Escape),
    (13, KeyEvent::Close),
    (12, KeyEvent::Quit),
];
/// Hotkey ids of the navigation keys start here.
const NAVIGATION_BASE: u32 = 100;

thread_local! {
    /// The navigation hotkeys while they are registered.
    static REGISTERED: RefCell<Vec<*mut c_void>> = const { RefCell::new(Vec::new()) };
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    class: u32,
    kind: u32,
}

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: HotKeyId,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(hot_key: *mut c_void) -> i32;
    fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        wanted_type: u32,
        actual_type: *mut u32,
        size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> i32;
}

/// When the key tap last saw any key go down (ms since launch, plus one).
static TAP_SAW: AtomicU64 = AtomicU64::new(0);
static SAID: AtomicBool = AtomicBool::new(false);

/// Register the navigation keys while the switcher is open and release them when it closes,
/// so ⌥← and the rest type as usual the rest of the time. Main thread only; cheap to repeat.
pub fn set_navigation(on: bool) {
    REGISTERED.with(|r| {
        let mut refs = r.borrow_mut();
        if on == !refs.is_empty() {
            return;
        }
        if !on {
            for hot_key in refs.drain(..) {
                // SAFETY: each pointer came from RegisterEventHotKey and is released once.
                unsafe { UnregisterEventHotKey(hot_key) };
            }
            return;
        }
        for (i, (code, _)) in NAVIGATION.iter().enumerate() {
            let mut hot_key = ptr::null_mut();
            let id = HotKeyId { signature: SIGNATURE, id: NAVIGATION_BASE + i as u32 };
            // SAFETY: the out-pointer is valid for the call.
            let status = unsafe { RegisterEventHotKey(*code, OPTION, id, GetApplicationEventTarget(), 0, &mut hot_key) };
            if status == 0 && !hot_key.is_null() {
                refs.push(hot_key);
            }
        }
    });
}

/// The key tap saw this press itself; the hotkey for it, if it fires too, is a duplicate.
pub fn tap_saw_it() {
    TAP_SAW.store(crate::log::since_launch().as_millis() as u64 + 1, Ordering::SeqCst);
}

/// Register the hotkeys. Call once on the main thread at launch.
pub fn install() {
    let spec = EventTypeSpec { class: CLASS_KEYBOARD, kind: HOT_KEY_PRESSED };
    // SAFETY: `pressed` matches the Carbon handler signature and uses no user data; the spec
    // is copied by the call.
    let status = unsafe {
        let target = GetApplicationEventTarget();
        let mut status = InstallEventHandler(target, pressed, 1, &spec, ptr::null_mut(), ptr::null_mut());
        for (i, (code, modifiers, _)) in KEYS.iter().enumerate() {
            if status != 0 {
                break;
            }
            let mut hot_key = ptr::null_mut();
            let id = HotKeyId { signature: SIGNATURE, id: i as u32 };
            status = RegisterEventHotKey(*code, *modifiers, id, target, 0, &mut hot_key);
        }
        status
    };
    if status == 0 {
        crate::log::line("system hotkeys registered (Option-Tab keeps working under Secure Keyboard Entry)");
    } else {
        crate::log::line(format!("system hotkeys could not be registered (error {status})"));
    }
}

unsafe extern "C" fn pressed(_next: *mut c_void, event: *mut c_void, _user_data: *mut c_void) -> i32 {
    crate::log::guard("a system hotkey", || {
        let mut id = HotKeyId::default();
        // SAFETY: `event` is valid during the call and `id` has the size we pass.
        let status = unsafe {
            GetEventParameter(
                event,
                PARAM_DIRECT_OBJECT,
                TYPE_HOT_KEY_ID,
                ptr::null_mut(),
                size_of::<HotKeyId>(),
                ptr::null_mut(),
                (&raw mut id).cast(),
            )
        };
        if status != 0 || id.signature != SIGNATURE {
            return;
        }
        let ev = if id.id >= NAVIGATION_BASE {
            NAVIGATION.get((id.id - NAVIGATION_BASE) as usize).map(|(_, ev)| *ev)
        } else {
            KEYS.get(id.id as usize).map(|(_, _, ev)| *ev)
        };
        let Some(ev) = ev else { return };
        let now = crate::log::since_launch().as_millis() as u64 + 1;
        let seen = TAP_SAW.load(Ordering::SeqCst);
        if seen != 0 && now.saturating_sub(seen) < 150 {
            return;
        }
        if !SAID.swap(true, Ordering::SeqCst) {
            crate::log::line("Option-Tab arrived as a system hotkey: the key tap did not see it");
        }
        crate::controller::hotkey_pressed(ev);
    });
    0
}
