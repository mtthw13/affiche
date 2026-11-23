//! Affiche — a privacy-first window switcher and Dock previewer for macOS.
//! No network code. See README.md.

mod app;
mod ax;
mod controller;
mod dock;
mod eventtap;
mod closing;
mod focus;
mod grid;
mod hotkey;
mod layout;
mod login;
mod permissions;
mod recency;
mod settings;
mod skylight;
mod snap;
mod thumbs;
mod ui;
mod windows;

fn main() {
    if std::env::args().any(|a| a == "--list-windows") {
        print_windows();
        return;
    }
    if let Some(i) = std::env::args().position(|a| a == "--snapshot") {
        let dir = std::env::args().nth(i + 1).unwrap_or_else(|| ".".into());
        snapshot(&dir);
        return;
    }
    app::run();
}

/// Debug aid: draw the tile panel in a few highlight states to PNG files in `dir`.
fn snapshot(dir: &str) {
    use objc2_foundation::{NSDate, NSRunLoop};
    let mtm = objc2::MainThreadMarker::new().expect("main thread");
    let _app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let list: Vec<_> = windows::list_windows().into_iter().take(8).collect();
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
    let list = windows::list_windows();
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
