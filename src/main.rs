//! Affiche — a privacy-first window switcher and Dock previewer for macOS.
//! No network code. See README.md.

mod app;
mod ax;
mod carbonkeys;
mod controller;
mod dock;
mod eventtap;
mod closing;
mod focus;
mod folder;
mod grid;
mod hotkey;
mod layout;
mod log;
mod login;
mod menubar;
mod model;
mod permissions;
mod recency;
mod settings;
mod skylight;
mod snap;
mod thumbs;
mod ui;
mod windows;

fn main() {
    #[cfg(feature = "demo")]
    if std::env::args().nth(1).as_deref() == Some("--record-tidy-folder") {
        ui::record::run();
        return;
    }
    if std::env::args().any(|a| a == "--list-windows") {
        print_windows();
        return;
    }
    if std::env::args().any(|a| a == "--capture-test") {
        // Capture every listed window 3 times, timing it (checks the window-server capture path).
        let list = windows::list_windows(&[]);
        let began = std::time::Instant::now();
        let mut got = 0;
        for _ in 0..3 {
            for w in &list {
                if let Some(img) = skylight::capture_window(w.id) {
                    got += 1;
                    let _ = (objc2_core_graphics::CGImage::width(Some(&img)), objc2_core_graphics::CGImage::height(Some(&img)));
                }
            }
        }
        println!("{got} of {} captures in {} ms (Screen Recording granted = {})", list.len() * 3, began.elapsed().as_millis(), permissions::screen_recording_granted());
        return;
    }
    if std::env::args().any(|a| a == "--list-menu-items") {
        menubar::print_items();
        return;
    }
    if let Some(i) = std::env::args().position(|a| a == "--menubar-experiment") {
        menubar::experiment(&std::env::args().nth(i + 1).unwrap_or_else(|| ".".into()));
        return;
    }
    if let Some(i) = std::env::args().position(|a| a == "--snapshot") {
        let dir = std::env::args().nth(i + 1).unwrap_or_else(|| ".".into());
        snapshot(&dir);
        return;
    }
    if let Some(i) = std::env::args().position(|a| a == "--press-option-tab") {
        let hold_ms = std::env::args().nth(i + 1).and_then(|a| a.parse().ok()).unwrap_or(1500);
        press_option_tab(hold_ms);
        return;
    }
    app::run();
}

/// Debug aid: press Option-Tab as if on the keyboard, hold Option for `hold_ms`, then press
/// Escape and let go. For checking a running Affiche from a script; start it with
/// `open -n -a Affiche --args --press-option-tab`, so it runs with the app's own permission.
fn press_option_tab(hold_ms: u64) {
    use objc2_core_graphics::{CGEvent, CGEventFlags, CGEventTapLocation};
    use std::{thread::sleep, time::Duration};
    const OPTION: u16 = 58;
    const TAB: u16 = 48;
    const ESCAPE: u16 = 53;
    let post = |key: u16, down: bool, flags: CGEventFlags| {
        let event = CGEvent::new_keyboard_event(None, key, down);
        CGEvent::set_flags(event.as_deref(), flags);
        CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
        sleep(Duration::from_millis(30));
    };
    post(OPTION, true, CGEventFlags::MaskAlternate);
    post(TAB, true, CGEventFlags::MaskAlternate);
    post(TAB, false, CGEventFlags::MaskAlternate);
    sleep(Duration::from_millis(hold_ms));
    post(ESCAPE, true, CGEventFlags::MaskAlternate);
    post(ESCAPE, false, CGEventFlags::MaskAlternate);
    post(OPTION, false, CGEventFlags::empty());
}

/// Debug aid: draw the tile panel in a few highlight states to PNG files in `dir`.
fn snapshot(dir: &str) {
    use objc2_foundation::{NSDate, NSRunLoop};
    let mtm = objc2::MainThreadMarker::new().expect("main thread");
    let _app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let list: Vec<_> = windows::list_windows(&[]).into_iter().take(8).collect();
    let kind = if std::env::args().any(|a| a == "--dock") { ui::Kind::Dock } else { ui::Kind::Switcher };
    let mut panel = ui::Panel::new(mtm, kind);
    let settle = |secs: f64| NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(secs));
    panel.show(&list, ui::Placement::Center, Some(1));
    settle(0.3);
    println!("pointer moved since show (should be false): {}", panel.pointer_moved());
    panel.snapshot(&format!("{dir}/1-initial-highlight-1.png"));
    panel.set_highlight(Some(2));
    settle(0.5);
    panel.snapshot(&format!("{dir}/2-moved-to-2.png"));
    panel.set_highlight(None);
    settle(0.5);
    panel.snapshot(&format!("{dir}/3-none.png"));
}

fn print_windows() {
    let start = std::time::Instant::now();
    let list = windows::list_windows(&[]);
    let took = start.elapsed();
    println!("{:>7}  {:>6}  {:<24}  {:<40}  {:<9}  size", "id", "pid", "app", "title", "state");
    for w in &list {
        let (_, _, width, height) = w.bounds;
        println!(
            "{:>7}  {:>6}  {:<24}  {:<40}  {:<9}  {}x{}",
            w.id,
            w.pid,
            truncate(&w.owner, 24),
            truncate(&w.title, 40),
            format!("{:?}", w.state),
            width as i64,
            height as i64
        );
    }
    println!("\n{} windows, listed in {} ms.", list.len(), took.as_millis());
    if !permissions::screen_recording_granted() {
        println!("Titles are blank: this terminal doesn't have Screen Recording permission.");
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max - 1).collect::<String>() + "…"
    }
}
