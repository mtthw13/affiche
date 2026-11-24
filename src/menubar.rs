//! Menu-bar items (status items) of every app, read through Accessibility.

use objc2_app_kit::NSWorkspace;
use objc2_application_services::AXUIElement;
use objc2_core_foundation::CGRect;

use crate::ax;

#[derive(Debug, Clone)]
pub struct Item {
    pub pid: i32,
    pub app: String,
    pub bundle: String,
    pub title: String,
    pub identifier: String,
    pub frame: CGRect,
}

pub fn list_items() -> Vec<Item> {
    let mut out = Vec::new();
    for app in NSWorkspace::sharedWorkspace().runningApplications().iter() {
        let pid = app.processIdentifier();
        // SAFETY: plain AX constructor.
        let el = unsafe { AXUIElement::new_application(pid) };
        let Some(bar) = ax::attr(&el, "AXExtrasMenuBar").and_then(|v| v.downcast::<AXUIElement>().ok()) else {
            continue;
        };
        for child in ax::elements(&bar, "AXChildren") {
            out.push(Item {
                pid,
                app: app.localizedName().map(|s| s.to_string()).unwrap_or_default(),
                bundle: app.bundleIdentifier().map(|s| s.to_string()).unwrap_or_default(),
                title: ax::string(&child, "AXTitle").or_else(|| ax::string(&child, "AXDescription")).unwrap_or_default(),
                identifier: ax::string(&child, "AXIdentifier").unwrap_or_default(),
                frame: ax::frame(&child).unwrap_or_default(),
            });
        }
    }
    out.sort_by(|a, b| a.frame.origin.x.total_cmp(&b.frame.origin.x));
    out
}

pub fn print_items() {
    for i in list_items() {
        let f = i.frame;
        println!(
            "{:>6} {:<22} {:<40} {:<24} {:<30} x={:<6} y={:<4} w={:<5} h={}",
            i.pid, i.app, i.bundle, i.title, i.identifier, f.origin.x, f.origin.y, f.size.width, f.size.height
        );
    }
    println!("trusted: {}", crate::permissions::accessibility_granted());
}

/// Debug experiment: add a divider item, widen it, and report where items end up.
pub fn experiment(dir: &str) {
    use objc2_app_kit::{NSApplication, NSStatusBar};
    use objc2_foundation::{NSDate, NSRunLoop, NSString};
    let mtm = objc2::MainThreadMarker::new().expect("main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let settle = |secs: f64| NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(secs));
    let bar = NSStatusBar::systemStatusBar();
    let item = bar.statusItemWithLength(20.0);
    if let Some(b) = item.button(mtm) {
        b.setTitle(&NSString::from_str("|"));
    }
    settle(1.0);
    println!("--- divider 20pt");
    print_items();
    capture(&format!("{dir}/bar-normal.png"));
    let menus_end = app_menus_end().unwrap_or(400.0);
    let divider_x = item.button(mtm).and_then(|b| b.window()).map(|w| w.frame().origin.x).unwrap_or(0.0);
    let len = divider_x + 20.0 - menus_end - 40.0;
    println!("menus end {menus_end}, divider x {divider_x}, len {len}");
    item.setLength(len);
    settle(1.0);
    println!("--- divider computed");
    print_items();
    capture(&format!("{dir}/bar-1000.png"));
    if let Some(chevron) = find_chevron() {
        let f = ax::frame(&chevron).unwrap_or_default();
        click(f.origin.x + f.size.width / 2.0, f.origin.y + f.size.height / 2.0);
        settle(1.0);
        let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-R0,0,1920,200", &format!("{dir}/pressed.png")]).status();
        println!("--- after pressing chevron");
        print_items();
        click(f.origin.x + f.size.width / 2.0, f.origin.y + f.size.height / 2.0);
        settle(0.5);
    }
    item.setLength(20.0);
    settle(1.0);
    println!("--- divider back to 20pt");
    print_items();
}

/// Right edge of the front app's menus (File, Edit, …), in screen points.
fn app_menus_end() -> Option<f64> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    // SAFETY: plain AX constructor.
    let el = unsafe { AXUIElement::new_application(app.processIdentifier()) };
    let bar = ax::attr(&el, "AXMenuBar")?.downcast::<AXUIElement>().ok()?;
    ax::elements(&bar, "AXChildren").iter().filter_map(|c| ax::frame(c)).map(|f| f.origin.x + f.size.width).reduce(f64::max)
}

fn find_chevron() -> Option<objc2_core_foundation::CFRetained<AXUIElement>> {
    for app in NSWorkspace::sharedWorkspace().runningApplications().iter() {
        if app.bundleIdentifier().map(|s| s.to_string()).as_deref() != Some("com.apple.MenuBarAgent") {
            continue;
        }
        // SAFETY: plain AX constructor.
        let el = unsafe { AXUIElement::new_application(app.processIdentifier()) };
        let bar = ax::attr(&el, "AXExtrasMenuBar")?.downcast::<AXUIElement>().ok()?;
        for child in ax::elements(&bar, "AXChildren") {
            let d = ax::string(&child, "AXDescription").or_else(|| ax::string(&child, "AXTitle")).unwrap_or_default();
            if d.contains("Hidden") {
                println!("actions: {:?}", actions(&child));
                return Some(child);
            }
        }
    }
    None
}

fn actions(el: &AXUIElement) -> Vec<String> {
    let mut out: *const objc2_core_foundation::CFArray = std::ptr::null();
    // SAFETY: valid out pointer.
    unsafe { el.copy_action_names(std::ptr::NonNull::from(&mut out)) };
    let Some(p) = std::ptr::NonNull::new(out as *mut objc2_core_foundation::CFArray) else { return vec![] };
    // SAFETY: +1 retained array of CFStrings.
    let a: objc2_core_foundation::CFRetained<objc2_core_foundation::CFArray<objc2_core_foundation::CFString>> = unsafe { objc2_core_foundation::CFRetained::from_raw(p.cast()) };
    a.iter().map(|s| s.to_string()).collect()
}

fn click(x: f64, y: f64) {
    use objc2_core_graphics::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};
    let p = objc2_core_foundation::CGPoint { x, y };
    for ty in [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
        let e = CGEvent::new_mouse_event(None, ty, p, CGMouseButton::Left);
        CGEvent::post(CGEventTapLocation::HIDEventTap, e.as_deref());
    }
}

fn capture(path: &str) {
    let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-R0,0,1920,34", path]).status();
}
