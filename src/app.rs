//! The menu-bar shell: no Dock icon, one status-bar item, one menu.
//!
//! AppKit is an Objective-C framework built on *target–action*: a menu item stores an
//! object (target) and a method name (selector) and sends that message when clicked.
//! Rust has no Objective-C classes, so `define_class!` creates one at runtime for us.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar,
    NSVariableStatusItemLength,
};
use objc2_foundation::NSString;

use crate::permissions;

const TAG_ACCESSIBILITY: isize = 1;
const TAG_SCREEN: isize = 2;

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
    }

    unsafe impl NSObjectProtocol for MenuController {}

    unsafe impl NSMenuDelegate for MenuController {
        /// Refresh the permission lines every time the menu opens, so they're never stale.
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

fn refresh_status_lines(menu: &NSMenu) {
    if let Some(item) = menu.itemWithTag(TAG_ACCESSIBILITY) {
        item.setTitle(&status_line("Device Control and Data Access", permissions::accessibility_granted()));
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

    let app = NSApplication::sharedApplication(mtm);
    // Accessory = menu-bar app: no Dock icon, no app menu.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let controller = MenuController::new(mtm);
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    menu.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*controller)));

    for tag in [TAG_ACCESSIBILITY, TAG_SCREEN] {
        let line = item(mtm, "", None, "");
        line.setTag(tag);
        line.setEnabled(false);
        menu.addItem(&line);
    }
    refresh_status_lines(&menu);

    let request = item(mtm, "Grant permissions…", Some(sel!(requestPermissions:)), "");
    // SAFETY: `controller` lives until `app.run()` returns (i.e. for the app's lifetime).
    unsafe { request.setTarget(Some(&controller)) };
    menu.addItem(&request);

    menu.addItem(&NSMenuItem::separatorItem(mtm));
    for hint in ["⌥⇥  switch windows", "Hover a Dock icon for previews"] {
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

    crate::controller::start(mtm);

    // `controller`, `menu` and `status_item` are still in scope here, so they stay alive
    // while the event loop runs. If they were dropped, the menu-bar icon would vanish.
    app.run();
}
