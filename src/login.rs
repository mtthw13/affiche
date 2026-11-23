//! "Open at Login" through `SMAppService.mainApp` (macOS 13+), which is what System Settings →
//! General → Login Items lists. ServiceManagement has no objc2 crate in our dependency set, so
//! we link the framework and send the few messages we need ourselves.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::msg_send;
use objc2_foundation::{NSString, NSUserDefaults};

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

/// `SMAppServiceStatus.enabled`.
const STATUS_ENABLED: isize = 1;

/// Remembers that we already turned the login item on once, so unticking it sticks.
const DEFAULTS_KEY: &str = "LoginItemOfferedOnce";

fn main_app() -> Option<Retained<AnyObject>> {
    let class = AnyClass::get(c"SMAppService")?;
    // SAFETY: `mainAppService` is a class property returning an SMAppService.
    unsafe { msg_send![class, mainAppService] }
}

pub fn enabled() -> bool {
    // SAFETY: `status` returns an NSInteger (SMAppServiceStatus).
    main_app().is_some_and(|s| {
        let status: isize = unsafe { msg_send![&*s, status] };
        status == STATUS_ENABLED
    })
}

pub fn set_enabled(on: bool) {
    let Some(service) = main_app() else { return };
    // We don't need the error details, so pass NULL for the NSError** out-parameter.
    let no_error: *mut *mut AnyObject = std::ptr::null_mut();
    // SAFETY: both methods take an optional NSError** and return BOOL.
    let ok: bool = unsafe {
        if on {
            msg_send![&*service, registerAndReturnError: no_error]
        } else {
            msg_send![&*service, unregisterAndReturnError: no_error]
        }
    };
    if !ok {
        eprintln!("Affiche: couldn't change Open at Login");
    }
}

/// Open at Login is on by default: turn it on the first time Affiche runs, and never again.
pub fn enable_on_first_launch() {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(DEFAULTS_KEY);
    if defaults.boolForKey(&key) {
        return;
    }
    set_enabled(true);
    defaults.setBool_forKey(true, &key);
}
