//! A CoreGraphics event tap: sees every key press system-wide (needs Accessibility permission)
//! and can swallow the ones that belong to the switcher (Option-Tab, Option-`, and the
//! navigation, W and Q keys while it is open) or to window snapping (⌃⌥← ⌃⌥→ ⌃⌥↩ ⌃⌥O).
//!
//! The tap is attached to the main run loop, so the callback always runs on the main thread.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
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

pub fn installed() -> bool {
    TAP.with(|t| t.borrow().is_some())
}

/// Creates the tap. Fails (returns false) until Accessibility permission is granted.
pub fn install() -> bool {
    if installed() {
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
    true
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
    if ty == CGEventType::TapDisabledByTimeout || ty == CGEventType::TapDisabledByUserInput {
        TAP.with(|t| {
            if let Some(tap) = t.borrow().as_ref() {
                CGEvent::tap_enable(tap, true);
            }
        });
        return event.as_ptr();
    }
    // SAFETY: the event is valid for the duration of the callback.
    let ev = unsafe { event.as_ref() };
    let flags = CGEvent::flags(Some(ev));
    let code = CGEvent::integer_value_field(Some(ev), CGEventField::KeyboardEventKeycode);

    let key = match ty {
        CGEventType::FlagsChanged => Some(Key::Modifier(if flags.contains(CGEventFlags::MaskAlternate) {
            KeyEvent::OptionDown
        } else {
            KeyEvent::OptionUp
        })),
        CGEventType::KeyDown => match snap_command(code, flags) {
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
    if swallow { ptr::null_mut() } else { event.as_ptr() }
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
