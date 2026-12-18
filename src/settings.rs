//! User settings, stored in `NSUserDefaults` (~/Library/Preferences/local.affiche.plist),
//! and the Settings window that changes them.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSButton, NSColor, NSControlStateValueOff, NSControlStateValueOn,
    NSFont, NSTextField, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUserDefaults};

use crate::login;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// × on the selected tile, the switcher's app list, and Quit on Dock previews.
    ShowButtons,
    /// Closing an app's last window from Affiche also quits the app.
    QuitWithLastWindow,
    TidyFolder,
}

impl Setting {
    const ALL: [Setting; 3] = [Setting::ShowButtons, Setting::QuitWithLastWindow, Setting::TidyFolder];

    fn key(self) -> &'static str {
        match self {
            Setting::ShowButtons => "ShowCloseButtons",
            Setting::TidyFolder => "FolderPop", // Preserve the preference saved by earlier builds.
            Setting::QuitWithLastWindow => "QuitWithLastWindow",
        }
    }

    fn default(self) -> bool {
        match self {
            Setting::ShowButtons => true,
            Setting::QuitWithLastWindow | Setting::TidyFolder => false,
        }
    }

    fn tag(self) -> isize {
        Setting::ALL.iter().position(|&s| s == self).unwrap_or(0) as isize + 1
    }
}

/// Tag of the Open at Login checkbox (not stored in our defaults; see login.rs).
const TAG_LOGIN: isize = 100;

pub fn get(s: Setting) -> bool {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(s.key());
    if defaults.objectForKey(&key).is_none() {
        return s.default();
    }
    defaults.boolForKey(&key)
}

pub fn set(s: Setting, on: bool) {
    NSUserDefaults::standardUserDefaults().setBool_forKey(on, &NSString::from_str(s.key()));
}

// ---------- Settings window ----------

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and we don't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AfficheSettingsTarget"]
    struct SettingsTarget;

    impl SettingsTarget {
        #[unsafe(method(toggled:))]
        fn toggled(&self, sender: Option<&NSButton>) {
            let Some(button) = sender else { return };
            let on = button.state() == NSControlStateValueOn;
            if button.tag() == TAG_LOGIN {
                login::set_enabled(on);
            } else if let Some(&s) = Setting::ALL.iter().find(|s| s.tag() == button.tag()) {
                set(s, on);
            }
        }
    }

    unsafe impl NSObjectProtocol for SettingsTarget {}
);

struct Window {
    window: Retained<NSWindow>,
    checkboxes: Vec<Retained<NSButton>>,
    _target: Retained<SettingsTarget>,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

const WIDTH: f64 = 440.0;
const MARGIN: f64 = 20.0;

/// What the window shows, top to bottom.
enum Row {
    Section(&'static str),
    Check(&'static str, isize, &'static str),
    Note(&'static str),
}

const ROWS: &[Row] = &[
    Row::Section("Switcher and Dock previews"),
    Row::Check("Show close and quit buttons", 1, "× on the selected window; a list of apps to quit."),
    Row::Note("While holding ⌥ in the switcher: W closes the selected window, Q quits its app."),
    Row::Note("⌥ Tab shows all windows. ⌥ ` shows this app’s windows. Add Shift to go back."),
    Row::Check("Tidy Folder", 3, "Hover over a Dock folder to open or drag files."),
    Row::Section("Closing"),
    Row::Check("Quit an app when I close its last window", 2, "Only for windows closed from Affiche."),
    Row::Section("General"),
    Row::Check("Open at Login", TAG_LOGIN, ""),
];

fn row_height(row: &Row) -> f64 {
    match row {
        Row::Section(_) => 30.0,
        Row::Check(_, _, "") => 24.0,
        Row::Check(..) => 42.0,
        Row::Note(_) => 36.0,
    }
}

fn label(text: &str, font: Retained<NSFont>, secondary: bool, frame: NSRect, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let l = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    l.setFont(Some(&font));
    if secondary {
        l.setTextColor(Some(&NSColor::secondaryLabelColor()));
    }
    l.setFrame(frame);
    l
}

/// Show the Settings window (creating it the first time) and bring it to the front.
pub fn show(mtm: MainThreadMarker) {
    let exists = WINDOW.with(|w| w.borrow().is_some());
    if !exists {
        let built = build(mtm);
        WINDOW.with(|w| *w.borrow_mut() = Some(built));
    }
    WINDOW.with(|w| {
        let w = w.borrow();
        let Some(w) = w.as_ref() else { return };
        // Settings can also change elsewhere (Open at Login in the menu or System Settings).
        for b in &w.checkboxes {
            let on = if b.tag() == TAG_LOGIN {
                login::enabled()
            } else {
                Setting::ALL.iter().find(|s| s.tag() == b.tag()).is_some_and(|&s| get(s))
            };
            b.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        }
        // A menu-bar app isn't active, so activate it or the window opens behind others.
        NSApplication::sharedApplication(mtm).activate();
        w.window.makeKeyAndOrderFront(None);
    });
}

fn build(mtm: MainThreadMarker) -> Window {
    let height: f64 = 2.0 * MARGIN + ROWS.iter().map(row_height).sum::<f64>() - 8.0;
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, height));
    // SAFETY: standard window creation with a plain style mask.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: we keep our own strong reference, so AppKit must not release it on close.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str("Affiche Settings"));

    // SAFETY: NSObject's designated initialiser.
    let target: Retained<SettingsTarget> = unsafe { msg_send![SettingsTarget::alloc(mtm), init] };
    let content = NSView::initWithFrame(NSView::alloc(mtm), rect);
    let text_w = WIDTH - 2.0 * MARGIN;
    let mut checkboxes = Vec::new();
    // AppKit's y axis grows upwards, so lay out from the top down.
    let mut top = height - MARGIN;
    for row in ROWS {
        match *row {
            Row::Section(title) => {
                let f = NSRect::new(NSPoint::new(MARGIN, top - 20.0), NSSize::new(text_w, 18.0));
                content.addSubview(&label(title, NSFont::boldSystemFontOfSize(13.0), false, f, mtm));
            }
            Row::Check(title, tag, help) => {
                // SAFETY: the target outlives the checkbox (both kept in `Window`), and has `toggled:`.
                let b = unsafe {
                    NSButton::checkboxWithTitle_target_action(
                        &NSString::from_str(title),
                        Some(&target as &AnyObject),
                        Some(sel!(toggled:)),
                        mtm,
                    )
                };
                b.setTag(tag);
                b.setFrame(NSRect::new(NSPoint::new(MARGIN, top - 20.0), NSSize::new(text_w, 20.0)));
                content.addSubview(&b);
                checkboxes.push(b);
                if !help.is_empty() {
                    let f = NSRect::new(NSPoint::new(MARGIN + 20.0, top - 38.0), NSSize::new(text_w - 20.0, 16.0));
                    content.addSubview(&label(help, NSFont::systemFontOfSize(11.0), true, f, mtm));
                }
            }
            Row::Note(text) => {
                let f = NSRect::new(NSPoint::new(MARGIN + 20.0, top - 32.0), NSSize::new(text_w - 20.0, 30.0));
                content.addSubview(&label(text, NSFont::systemFontOfSize(11.0), true, f, mtm));
            }
        }
        top -= row_height(row);
    }
    window.setContentView(Some(&content));
    window.center();
    Window { window, checkboxes, _target: target }
}
