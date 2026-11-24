//! A CoreGraphics event tap: sees every key press system-wide (needs Accessibility permission)
//! and can swallow the ones that belong to the switcher (Option-Tab, Option-`, and the
//! navigation, W and Q keys while it is open) or to window snapping (⌃⌥← ⌃⌥→ ⌃⌥↩ ⌃⌥O).
//!
//! The tap is attached to the main run loop, so the callback always runs on the main thread.
//! Every key press on the Mac waits for that callback, so it must return at once: nothing it
//! calls may wait on another app (see `model.rs`).

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

use crate::hotkey::KeyEvent;
use crate::snap::Command;

const KEY_TAB: i64 = 48;
const KEY_GRAVE: i64 = 50;
const KEY_RETURN: i64 = 36;
const KEY_ENTER: i64 = 76;
const KEY_ESCAPE: i64 = 53;
const KEY_LEFT: i64 = 123;
const KEY_RIGHT: i64 = 124;
const KEY_DOWN: i64 = 125;
const KEY_UP: i64 = 126;
const KEY_O: i64 = 31;
const KEY_W: i64 = 13;
const KEY_Q: i64 = 12;

thread_local! {
    static TAP: RefCell<Option<CFRetained<CFMachPort>>> = const { RefCell::new(None) };
}

/// Creates the tap. Fails (returns false) until Accessibility permission is granted.
///
/// Called every couple of seconds, so it also watches over an existing tap: macOS switches a
/// tap off when its callback is slow, and the notice it sends (handled in `callback`) can go
/// missing. A tap found off is switched back on here.
pub fn install() -> bool {
    let enabled = TAP.with(|t| t.borrow().as_ref().map(|tap| CGEvent::tap_is_enabled(tap)));
    if let Some(enabled) = enabled {
        if !enabled {
            reenable("found switched off");
        }
        return true;
    }
    let mask: u64 = (1 << CGEventType::KeyDown.0) | (1 << CGEventType::KeyUp.0) | (1 << CGEventType::FlagsChanged.0);
    // SAFETY: `callback` matches CGEventTapCallBack and ignores `user_info` (null).
    let Some(tap) = (unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(callback),
            ptr::null_mut(),
        )
    }) else {
        log_once(&TAP_REFUSED, "macOS refused the key tap although Accessibility reads as granted; Option-Tab cannot work until it is re-granted (remove Affiche from the Accessibility list and add it again)");
        return false;
    };
    let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
        return false;
    };
    let Some(main) = CFRunLoop::main() else { return false };
    // SAFETY: reading a CoreFoundation-exported constant.
    main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    CGEvent::tap_enable(&tap, true);
    TAP.with(|t| *t.borrow_mut() = Some(tap));
    crate::log::line("key tap installed");
    // Option may already be down (pressed before the tap existed): start from the truth.
    let flags = CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState);
    crate::controller::keys_resynced(flags.contains(CGEventFlags::MaskAlternate));
    true
}

static TAP_REFUSED: AtomicBool = AtomicBool::new(false);
static SEEN_KEY: AtomicBool = AtomicBool::new(false);
static SEEN_OPTION_TAB: AtomicBool = AtomicBool::new(false);
static UNANSWERED: AtomicU32 = AtomicU32::new(0);
/// 0 unknown, 1 off, 2 on: the last Secure Keyboard Entry state written to the log.
static SECURE: AtomicU32 = AtomicU32::new(0);

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

/// Some app has Secure Keyboard Entry on (a password field, or Terminal's menu option).
/// While it is, macOS hides every key press from key taps, so Option-Tab cannot be seen.
pub fn secure_input() -> bool {
    // SAFETY: plain C function with no arguments.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Is Option down right now, according to macOS (not our own bookkeeping)?
pub fn option_down_now() -> bool {
    CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState).contains(CGEventFlags::MaskAlternate)
}

/// Write Secure Keyboard Entry changes to the log. Called every couple of seconds.
pub fn watch_secure_input() {
    let now = if secure_input() { 2 } else { 1 };
    if SECURE.swap(now, Ordering::SeqCst) != now {
        crate::log::line(if now == 2 {
            "Secure Keyboard Entry is ON in some app: macOS hides all key presses from Affiche, so Option-Tab cannot work until it is off"
        } else {
            "Secure Keyboard Entry is off"
        });
    }
}
static NOT_TRUSTED: AtomicBool = AtomicBool::new(false);

fn log_once(flag: &AtomicBool, msg: &str) {
    if !flag.swap(true, Ordering::SeqCst) {
        crate::log::line(msg);
    }
}

/// Accessibility is not granted, so there is no tap yet. Said once in the log.
pub fn waiting_for_permission() {
    log_once(&NOT_TRUSTED, "Accessibility is not granted to this copy of Affiche: no key tap, Option-Tab is off until it is granted (menu: Grant permissions…)");
}

/// Switch the tap back on. Keys pressed or released while it was off were never seen, so the
/// controller is told what is actually held now.
fn reenable(why: &str) {
    crate::log::line(format!("key tap {why}; switching it back on"));
    TAP.with(|t| {
        if let Some(tap) = t.borrow().as_ref() {
            CGEvent::tap_enable(tap, true);
        }
    });
    let flags = CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState);
    crate::controller::keys_resynced(flags.contains(CGEventFlags::MaskAlternate));
}

/// What the tap saw, translated for the controller.
pub enum Key {
    /// A switcher-relevant key going down, with its key code.
    Down(KeyEvent, i64),
    /// A snapping shortcut going down, with its key code and whether it is an auto-repeat.
    Snap(Command, i64, bool),
    /// A key going up (swallowed if its key-down was).
    Up(i64),
    /// Option pressed or released.
    Modifier(KeyEvent),
}

unsafe extern "C-unwind" fn callback(
    _proxy: CGEventTapProxy,
    ty: CGEventType,
    event: NonNull<CGEvent>,
    _user_info: *mut c_void,
) -> *mut CGEvent {
    // If anything in here panics, let the key through rather than unwinding into macOS.
    let swallow = crate::log::guard("the key tap", || {
        if ty == CGEventType::TapDisabledByTimeout {
            reenable("switched off by macOS (Affiche was too slow to answer)");
            return false;
        }
        if ty == CGEventType::TapDisabledByUserInput {
            reenable("switched off by user input");
            return false;
        }
        // SAFETY: the event is valid for the duration of the callback.
        let ev = unsafe { event.as_ref() };
        let flags = CGEvent::flags(Some(ev));
        let code = CGEvent::integer_value_field(Some(ev), CGEventField::KeyboardEventKeycode);

        log_once(&SEEN_KEY, &format!("key tap: first key event received, {} ms after launch", crate::log::since_launch().as_millis()));
        let alt_only = flags & (CGEventFlags::MaskAlternate | CGEventFlags::MaskCommand | CGEventFlags::MaskControl) == CGEventFlags::MaskAlternate;
        let option_tab = ty == CGEventType::KeyDown && alt_only && (code == KEY_TAB || code == KEY_GRAVE);
        if ty == CGEventType::KeyDown {
            crate::carbonkeys::tap_saw_it();
        }
        if option_tab {
            log_once(&SEEN_OPTION_TAB, "key tap: first Option-Tab received");
        }

        let key = match ty {
            CGEventType::FlagsChanged => Some(Key::Modifier(if flags.contains(CGEventFlags::MaskAlternate) {
                KeyEvent::OptionDown
            } else {
                KeyEvent::OptionUp
            })),
            CGEventType::KeyDown => match snap_command(code, flags) {
                // Trust the key's own flags over our memory of Option: its press can go
                // unseen (a key remapper, or a tap that was off for a moment).
                None if option_tab => {
                    crate::controller::on_key(Key::Modifier(KeyEvent::OptionDown));
                    key_down(code, flags).map(|ev| Key::Down(ev, code))
                }
                Some(cmd) => {
                    let repeat = CGEvent::integer_value_field(Some(ev), CGEventField::KeyboardEventAutorepeat) != 0;
                    Some(Key::Snap(cmd, code, repeat))
                }
                None => key_down(code, flags).map(|ev| Key::Down(ev, code)),
            },
            CGEventType::KeyUp => Some(Key::Up(code)),
            _ => None,
        };
        let swallow = match key {
            Some(key) => crate::controller::on_key(key),
            None => false,
        };
        if option_tab && !swallow && UNANSWERED.fetch_add(1, Ordering::SeqCst) < 5 {
            crate::log::line(format!("Option-Tab received but the switcher did not open ({})", crate::controller::describe()));
        }
        swallow
    });
    if swallow == Some(true) { ptr::null_mut() } else { event.as_ptr() }
}

/// Translate a key-down the switcher cares about. ⌃Arrow is left alone, so Space switching
/// keeps working while the switcher is open.
fn key_down(code: i64, flags: CGEventFlags) -> Option<KeyEvent> {
    let shift = flags.contains(CGEventFlags::MaskShift);
    let arrow = |ev| (!flags.contains(CGEventFlags::MaskControl)).then_some(ev);
    match code {
        KEY_TAB => Some(if shift { KeyEvent::ShiftTab } else { KeyEvent::Tab }),
        KEY_GRAVE => Some(if shift { KeyEvent::ShiftGrave } else { KeyEvent::Grave }),
        KEY_RETURN | KEY_ENTER => Some(KeyEvent::Return),
        KEY_ESCAPE => Some(KeyEvent::Escape),
        // Only acted on while the switcher is open; otherwise ⌥W and ⌥Q type as usual.
        KEY_W if !flags.contains(CGEventFlags::MaskCommand) => Some(KeyEvent::Close),
        KEY_Q if !flags.contains(CGEventFlags::MaskCommand) => Some(KeyEvent::Quit),
        KEY_LEFT => arrow(KeyEvent::Left),
        KEY_RIGHT => arrow(KeyEvent::Right),
        KEY_UP => arrow(KeyEvent::Up),
        KEY_DOWN => arrow(KeyEvent::Down),
        _ => None,
    }
}

/// ⌃⌥ plus an arrow, Return or O (and no ⌘ or ⇧) is a window snapping shortcut.
fn snap_command(code: i64, flags: CGEventFlags) -> Option<Command> {
    let wanted = CGEventFlags::MaskControl | CGEventFlags::MaskAlternate;
    let held = flags & (wanted | CGEventFlags::MaskCommand | CGEventFlags::MaskShift);
    if held != wanted {
        return None;
    }
    match code {
        KEY_LEFT => Some(Command::Left),
        KEY_RIGHT => Some(Command::Right),
        KEY_RETURN | KEY_ENTER => Some(Command::Maximize),
        KEY_O => Some(Command::Pair),
        _ => None,
    }
}
