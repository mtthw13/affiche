//! Affiche — a privacy-first window switcher and Dock previewer for macOS.
//! No network code. See README.md.

mod app;
mod ax;
mod controller;
mod dock;
mod eventtap;
mod focus;
mod hotkey;
mod permissions;
mod thumbs;
mod ui;
mod windows;

fn main() {
    if std::env::args().any(|a| a == "--list-windows") {
        print_windows();
        return;
    }
    app::run();
}

fn print_windows() {
    let list = windows::list_windows();
    println!("{:>7}  {:>6}  {:<24}  {:<40}  size", "id", "pid", "app", "title");
    for w in &list {
        let (_, _, width, height) = w.bounds;
        println!(
            "{:>7}  {:>6}  {:<24}  {:<40}  {}x{}",
            w.id,
            w.pid,
            truncate(&w.owner, 24),
            truncate(&w.title, 40),
            width as i64,
            height as i64
        );
    }
    println!("\n{} windows.", list.len());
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
