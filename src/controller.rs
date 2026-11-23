//! Glue between the inputs (event tap, Dock observer, clicks, timers) and the two panels.
//! Everything here runs on the main thread, so state lives in a `thread_local`.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSImage, NSScreen, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSTimer};

use crate::eventtap::{self, Key};
use crate::hotkey::{Action, State, SwitcherState};
use crate::ui::{self, Kind, Panel, Placement};
use crate::windows::{self, WindowInfo};
use crate::settings::{self, Setting};
use crate::{closing, dock, focus, recency, thumbs};

/// How long the pointer may be away from both the Dock icon and the preview before it hides.
const DOCK_GRACE_TICKS: u32 = 2;

struct Controller {
    mtm: MainThreadMarker,
    machine: SwitcherState,
    switcher: Panel,
    switcher_windows: Vec<WindowInfo>,
    /// Key codes whose key-down we swallowed, so we swallow the matching key-up too.
    swallowed: Vec<i64>,
    dock: Panel,
    dock_windows: Vec<WindowInfo>,
    dock_app: Option<std::path::PathBuf>,
    dock_item: Option<NSRect>,
    dock_away_ticks: u32,
}

thread_local! {
    static CONTROLLER: RefCell<Option<Controller>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Controller) -> R) -> Option<R> {
    CONTROLLER.with(|c| c.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn start(mtm: MainThreadMarker) {
    let c = Controller {
        mtm,
        machine: SwitcherState::new(),
        switcher: Panel::new(mtm, Kind::Switcher),
        switcher_windows: Vec::new(),
        swallowed: Vec::new(),
        dock: Panel::new(mtm, Kind::Dock),
        dock_windows: Vec::new(),
        dock_app: None,
        dock_item: None,
        dock_away_ticks: 0,
    };
    CONTROLLER.with(|cell| *cell.borrow_mut() = Some(c));

    recency::start();
    crate::snap::start(mtm);
    install_inputs();
    // Retry every 2 s: permissions may be granted later, and the Dock may be relaunched.
    schedule(2.0, install_inputs);
    // Watch the pointer while a Dock preview is up.
    schedule(0.15, dock_tick);
}

fn schedule(seconds: f64, f: fn()) {
    let block = RcBlock::new(move |_timer| f());
    // SAFETY: the run loop retains the timer, and the timer retains the block.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, true, &block) };
}

fn install_inputs() {
    if !crate::permissions::accessibility_granted() {
        return;
    }
    eventtap::install();
    dock::ensure_installed();
}

// ---------- Option-Tab switcher ----------

/// Called by the event tap. Returns true to swallow the key event.
pub fn on_key(key: Key) -> bool {
    with(|c| c.on_key(key)).unwrap_or(false)
}

impl Controller {
    fn on_key(&mut self, key: Key) -> bool {
        let ev = match key {
            Key::Up(code) => {
                if let Some(i) = self.swallowed.iter().position(|&k| k == code) {
                    self.swallowed.remove(i);
                    return true;
                }
                return false;
            }
            Key::Snap(cmd, code, repeat) => {
                if self.machine.state != State::Idle {
                    return false;
                }
                if !repeat {
                    self.swallowed.push(code);
                    crate::snap::run(cmd, self.mtm);
                }
                return true;
            }
            Key::Modifier(ev) | Key::Down(ev, _) => ev,
        };
        let opening = ev.opens() && self.machine.state == State::Idle && self.machine.option_held;
        if opening {
            let mut list = windows::list_windows();
            if ev.is_grave() {
                // ⌥`: only the front app's windows.
                let front = NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier());
                list.retain(|w| Some(w.pid) == front);
            }
            recency::sort(&mut list);
            self.switcher_windows = list;
        }
        let was_showing = self.machine.state != State::Idle;
        let action = self.machine.on_event(ev, self.switcher_windows.len(), self.switcher.frames());
        match action {
            Action::None => {}
            Action::Highlight(i) => {
                if self.switcher.is_visible() {
                    self.switcher.set_highlight(Some(i));
                } else {
                    self.dock.hide();
                    self.switcher.show(&self.switcher_windows, Placement::Center, Some(i));
                    thumbs::refresh(self.switcher_windows.iter().map(|w| w.id).collect(), thumbnail_ready);
                }
            }
            Action::Activate(i) => {
                self.switcher.hide();
                if let Some(w) = self.switcher_windows.get(i) {
                    focus::focus(w);
                }
            }
            Action::Cancel => self.switcher.hide(),
            Action::Close(i) => self.close_window(Kind::Switcher, i),
            Action::Quit(i) => self.quit_app(Kind::Switcher, i),
        }
        let swallow = matches!(key, Key::Down(..)) && (was_showing || action != Action::None);
        if swallow && let Key::Down(_, code) = key {
            self.swallowed.push(code);
        }
        swallow
    }
}

// ---------- Clicks and thumbnails ----------

pub fn tile_clicked(kind: Kind, index: usize) {
    with(|c| {
        let window = match kind {
            Kind::Switcher => {
                c.machine.reset();
                c.switcher.hide();
                c.switcher_windows.get(index).cloned()
            }
            Kind::Dock => {
                c.dock.hide();
                c.dock_app = None;
                c.dock_windows.get(index).cloned()
            }
        };
        if let Some(w) = window {
            focus::focus(&w);
        }
    });
}

/// The pointer entered or moved inside tile `index`. Ignored unless it actually moved, so a
/// panel appearing (or scrolling) under a still pointer keeps its keyboard/default selection.
pub fn tile_hovered(kind: Kind, index: usize) {
    with(|c| match kind {
        Kind::Switcher => {
            if c.switcher.pointer_moved() {
                c.machine.select(index);
                c.switcher.set_highlight(Some(index));
            }
        }
        Kind::Dock => {
            if c.dock.pointer_moved() {
                c.dock.set_highlight(Some(index));
            }
        }
    });
}

// ---------- Closing windows and quitting apps ----------

pub fn close_clicked(kind: Kind, index: usize) {
    with(|c| c.close_window(kind, index));
}

/// An app's name in the switcher's app list: select that app's most recent window.
pub fn app_clicked(kind: Kind, index: usize) {
    with(|c| {
        if kind == Kind::Switcher && index < c.switcher_windows.len() {
            c.machine.select(index);
            c.switcher.set_highlight(Some(index));
        }
    });
}

pub fn quit_clicked(kind: Kind, index: usize) {
    with(|c| c.quit_app(kind, index));
}

impl Controller {
    fn list(&mut self, kind: Kind) -> &mut Vec<WindowInfo> {
        match kind {
            Kind::Switcher => &mut self.switcher_windows,
            Kind::Dock => &mut self.dock_windows,
        }
    }

    fn close_window(&mut self, kind: Kind, index: usize) {
        let Some(w) = self.list(kind).get(index).cloned() else { return };
        closing::close_window(&w);
        self.list(kind).retain(|o| o.id != w.id);
        if settings::get(Setting::QuitWithLastWindow) && !closing::has_other_windows(w.pid, &[w.id]) {
            closing::quit_app(w.pid);
            self.list(kind).retain(|o| o.pid != w.pid);
        }
        self.after_removal(kind, index);
    }

    fn quit_app(&mut self, kind: Kind, index: usize) {
        let Some(pid) = self.list(kind).get(index).map(|w| w.pid) else { return };
        closing::quit_app(pid);
        self.list(kind).retain(|w| w.pid != pid);
        self.after_removal(kind, index);
    }

    /// Redraw a panel after windows left it, keeping the selection near where it was.
    /// (An app may still keep a window open, e.g. to ask about unsaved changes; it shows up
    /// again the next time the panel opens.)
    fn after_removal(&mut self, kind: Kind, index: usize) {
        match kind {
            Kind::Switcher => {
                if self.switcher_windows.is_empty() {
                    self.machine.reset();
                    self.switcher.hide();
                    return;
                }
                let i = index.min(self.switcher_windows.len() - 1);
                self.machine.select(i);
                self.switcher.show(&self.switcher_windows, Placement::Center, Some(i));
            }
            Kind::Dock => {
                let (Some(item), false) = (self.dock_item, self.dock_windows.is_empty()) else {
                    self.dock.hide();
                    self.dock_app = None;
                    return;
                };
                let i = index.min(self.dock_windows.len() - 1);
                self.dock.show(&self.dock_windows, Placement::NearDock(item), Some(i));
            }
        }
    }
}

fn thumbnail_ready(id: u32, image: &NSImage) {
    with(|c| {
        c.switcher.set_thumbnail(id, image);
        c.dock.set_thumbnail(id, image);
    });
}

// ---------- Dock previews ----------

pub fn dock_hover_changed() {
    with(|c| c.dock_hover_changed());
}

impl Controller {
    fn dock_hover_changed(&mut self) {
        if self.switcher.is_visible() {
            return;
        }
        let Some(hovered) = dock::hovered() else {
            return; // Pointer left the icon: dock_tick decides when to hide.
        };
        if self.dock.is_visible() && self.dock_app.as_deref() == Some(hovered.app_path.as_path()) {
            return;
        }
        let pids = dock::pids_for(&hovered.app_path);
        let mut list: Vec<WindowInfo> = windows::list_windows().into_iter().filter(|w| pids.contains(&w.pid)).collect();
        recency::sort(&mut list);
        if list.is_empty() {
            self.dock.hide();
            self.dock_app = None;
            return;
        }
        let item = ax_to_cocoa(hovered.frame, self.mtm);
        // Start on the top-left tile (the app's most recently used window), like the switcher's default.
        self.dock.show(&list, Placement::NearDock(item), Some(0));
        thumbs::refresh(list.iter().map(|w| w.id).collect(), thumbnail_ready);
        self.dock_windows = list;
        self.dock_app = Some(hovered.app_path);
        self.dock_item = Some(item);
        self.dock_away_ticks = 0;
    }

    fn dock_tick(&mut self) {
        if !self.dock.is_visible() {
            return;
        }
        let mouse = NSEvent::mouseLocation();
        let near_panel = ui::contains(inflate(self.dock.frame(), 8.0), mouse);
        let near_item = self.dock_item.is_some_and(|r| ui::contains(inflate(r, 4.0), mouse));
        let on_same_icon = dock::hovered().is_some_and(|h| Some(h.app_path) == self.dock_app);
        if near_panel || (near_item && on_same_icon) {
            self.dock_away_ticks = 0;
            return;
        }
        self.dock_away_ticks += 1;
        if self.dock_away_ticks >= DOCK_GRACE_TICKS {
            self.dock.hide();
            self.dock_app = None;
            // The pointer may already be on another icon.
            self.dock_hover_changed();
        }
    }
}

fn dock_tick() {
    with(|c| c.dock_tick());
}

fn inflate(r: NSRect, by: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(r.origin.x - by, r.origin.y - by),
        NSSize::new(r.size.width + 2.0 * by, r.size.height + 2.0 * by),
    )
}

/// AX uses a top-left origin on the primary screen; Cocoa uses bottom-left.
fn ax_to_cocoa(r: objc2_core_foundation::CGRect, mtm: MainThreadMarker) -> NSRect {
    let primary_height = NSScreen::screens(mtm).iter().next().map(|s| s.frame().size.height).unwrap_or(0.0);
    NSRect::new(
        NSPoint::new(r.origin.x, primary_height - r.origin.y - r.size.height),
        NSSize::new(r.size.width, r.size.height),
    )
}
