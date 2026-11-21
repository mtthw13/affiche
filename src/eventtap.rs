//! A CoreGraphics event tap: sees every key press system-wide (needs Accessibility permission)
//! and can swallow the ones that belong to the switcher (Option-Tab, Escape while open).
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

const KEY_TAB: i64 = 48;
const KEY_ESCAPE: i64 = 53;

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
    /// A switcher-relevant key going down.
    Down(KeyEvent),
    /// Tab or Escape going up (swallowed if its key-down was).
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
        CGEventType::KeyDown if code == KEY_TAB => Some(Key::Down(if flags.contains(CGEventFlags::MaskShift) {
            KeyEvent::ShiftTab
        } else {
            KeyEvent::Tab
        })),
        CGEventType::KeyDown if code == KEY_ESCAPE => Some(Key::Down(KeyEvent::Escape)),
        CGEventType::KeyUp if code == KEY_TAB || code == KEY_ESCAPE => Some(Key::Up(code)),
        _ => None,
    };
    let swallow = match key {
        Some(key) => crate::controller::on_key(key),
        None => false,
    };
    if swallow { ptr::null_mut() } else { event.as_ptr() }
}

pub fn keycode_of(ev: KeyEvent) -> i64 {
    match ev {
        KeyEvent::Escape => KEY_ESCAPE,
        _ => KEY_TAB,
    }
}
