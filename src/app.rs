//! The menu-bar shell: no Dock icon, one status-bar item, one menu.
//!
//! AppKit is an Objective-C framework built on *target–action*: a menu item stores an
//! object (target) and a method name (selector) and sends that message when clicked.
//! Rust has no Objective-C classes, so `define_class!` creates one at runtime for us.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAboutPanelOptionCredits, NSApplication, NSApplicationActivationPolicy, NSControlStateValueOff,
    NSControlStateValueOn, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar, NSVariableStatusItemLength,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSString};

use crate::{login, permissions};

const TAG_ACCESSIBILITY: isize = 1;
const TAG_SCREEN: isize = 2;
const TAG_LOGIN: isize = 3;
const TAG_SECURE: isize = 4;

const CREDITS: &str = concat!("Build ", env!("AFFICHE_COMMIT"), "\n", "No network code: no updater, crash reporter or telemetry.\n\
    Built on the objc2 crates (MIT or Apache-2.0).");

define_class!(
    // SAFETY: NSObject has no special subclassing requirements, and we don't implement Drop.
    #[unsafe(super(NSObject))]
    // AppKit objects must only be touched on the main thread. `MainThreadOnly` makes the
    // compiler enforce that: you need a `MainThreadMarker` (proof you're on it) to create one.
    #[thread_kind = MainThreadOnly]
    #[name = "AfficheMenuController"]
    struct MenuController;

    impl MenuController {
        #[unsafe(method(requestPermissions:))]
        fn request_permissions(&self, _sender: Option<&AnyObject>) {
            permissions::request();
        }

        #[unsafe(method(toggleLogin:))]
        fn toggle_login(&self, _sender: Option<&AnyObject>) {
            login::set_enabled(!login::enabled());
        }

        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _sender: Option<&AnyObject>) {
            crate::settings::show(self.mtm());
        }

        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            show_about(self.mtm());
        }
    }

    unsafe impl NSObjectProtocol for MenuController {}

    unsafe impl NSMenuDelegate for MenuController {
        /// Refresh the permission lines and the login checkmark every time the menu opens,
        /// so they're never stale (both can be changed in System Settings).
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, menu: &NSMenu) {
            refresh_status_lines(menu);
        }
    }
);

impl MenuController {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: `init` is NSObject's designated initialiser and takes no arguments.
        unsafe { msg_send![Self::alloc(mtm), init] }
    }
}

fn status_line(name: &str, granted: bool) -> Retained<NSString> {
    let mark = if granted { "✓ granted" } else { "✗ not granted" };
    NSString::from_str(&format!("{name}: {mark}"))
}

fn show_about(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    let credits = NSAttributedString::initWithString(NSAttributedString::alloc(), &NSString::from_str(CREDITS));
    // SAFETY: reading an AppKit-exported constant.
    let key = unsafe { NSAboutPanelOptionCredits };
    let options = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[credits.as_ref()]);
    // A menu-bar app isn't active, so bring the panel in front of the current app.
    app.activate();
    // SAFETY: the options dictionary uses a documented key with an attributed-string value.
    unsafe { app.orderFrontStandardAboutPanelWithOptions(&options) };
}

fn refresh_status_lines(menu: &NSMenu) {
    if let Some(item) = menu.itemWithTag(TAG_LOGIN) {
        item.setState(if login::enabled() { NSControlStateValueOn } else { NSControlStateValueOff });
    }
    if let Some(item) = menu.itemWithTag(TAG_ACCESSIBILITY) {
        item.setTitle(&status_line("Device Control and Data Access", permissions::accessibility_granted()));
    }
    if let Some(item) = menu.itemWithTag(TAG_SECURE) {
        item.setHidden(!crate::eventtap::secure_input());
    }
    if let Some(item) = menu.itemWithTag(TAG_SCREEN) {
        item.setTitle(&status_line("Screen & System Audio Recording", permissions::screen_recording_granted()));
    }
}

fn item(mtm: MainThreadMarker, title: &str, action: Option<objc2::runtime::Sel>, key: &str) -> Retained<NSMenuItem> {
    // SAFETY: the selector, if any, names a method that exists on the item's target.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}

/// Builds the menu-bar item and runs the AppKit event loop. Never returns.
pub fn run() {
    // We are on the main thread because `main` calls us directly; this proves it to the compiler.
    let mtm = MainThreadMarker::new().expect("Affiche must start on the main thread");
    crate::log::init();
    crate::log::watch_main_thread();

    let app = NSApplication::sharedApplication(mtm);
    // Accessory = menu-bar app: no Dock icon, no app menu.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let controller = MenuController::new(mtm);
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    menu.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*controller)));

    let about = item(mtm, "About Affiche", Some(sel!(showAbout:)), "");
    // SAFETY (both): `controller` lives for the app's lifetime and has these methods.
    unsafe { about.setTarget(Some(&controller)) };
    menu.addItem(&about);
    let settings_item = item(mtm, "Settings…", Some(sel!(showSettings:)), ",");
    // SAFETY: `controller` lives for the app's lifetime and has this method.
    unsafe { settings_item.setTarget(Some(&controller)) };
    menu.addItem(&settings_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let login_item = item(mtm, "Open at Login", Some(sel!(toggleLogin:)), "");
    unsafe { login_item.setTarget(Some(&controller)) };
    login_item.setTag(TAG_LOGIN);
    menu.addItem(&login_item);
    menu.addItem(&NSMenuItem::separatorItem(mtm));

    for tag in [TAG_ACCESSIBILITY, TAG_SCREEN] {
        let line = item(mtm, "", None, "");
        line.setTag(tag);
        line.setEnabled(false);
        menu.addItem(&line);
    }
    let secure = item(mtm, "Secure Keyboard Entry is on in another app (shortcuts still work)", None, "");
    secure.setTag(TAG_SECURE);
    secure.setEnabled(false);
    menu.addItem(&secure);
    refresh_status_lines(&menu);

    let request = item(mtm, "Grant permissions…", Some(sel!(requestPermissions:)), "");
    // SAFETY: `controller` lives until `app.run()` returns (i.e. for the app's lifetime).
    unsafe { request.setTarget(Some(&controller)) };
    menu.addItem(&request);

    menu.addItem(&NSMenuItem::separatorItem(mtm));
    for hint in ["⌥⇥  switch windows", "⌥`  switch this app's windows",
        "While switching: W closes a window, Q quits its app",
        "Hover a Dock icon for previews",
        "⌃⌥← ⌃⌥→  snap to half; again for wide",
        "⌃⌥↩  maximize",
        "⌃⌥O  overlap the two front windows",
        "Drag a window to a screen edge to snap",
    ] {
        let line = item(mtm, hint, None, "");
        line.setEnabled(false);
        menu.addItem(&line);
    }
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    // No target: the message travels up the responder chain and NSApplication handles `terminate:`.
    menu.addItem(&item(mtm, "Quit Affiche", Some(sel!(terminate:)), "q"));

    let status_item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status_item.button(mtm) {
        button.setTitle(&NSString::from_str("◧"));
    }
    status_item.setMenu(Some(&menu));

    login::enable_on_first_launch();
    crate::controller::start(mtm);

    // `controller`, `menu` and `status_item` are still in scope here, so they stay alive
    // while the event loop runs. If they were dropped, the menu-bar icon would vanish.
    app.run();
}
