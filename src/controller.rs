//! Glue between the inputs (event tap, Dock observer, clicks, timers) and the two panels.
//! Everything here runs on the main thread, so state lives in a `thread_local`.
//!
//! Nothing here waits on another app. Panels open from the window list `model.rs` keeps in
//! memory, and are corrected a moment later (`model_updated`) if that list had gone stale.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSImage, NSScreen, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSTimer};

use crate::eventtap::{self, Key};
use crate::hotkey::{Action, State, SwitcherState};
use crate::ui::{self, Kind, Panel, Placement};
use crate::windows::WindowInfo;
use crate::settings::{self, Setting};
use crate::{ax, closing, dock, focus, log, model, recency, thumbs};

/// How long the pointer may be away from both the Dock icon and the preview before it hides.
const DOCK_GRACE_TICKS: u32 = 7;
/// How long a window we closed (or an app we quit) stays out of the panels while it is still
/// going away. One that is still there after this (it asked about unsaved changes) comes back.
const CLOSING_GRACE: Duration = Duration::from_secs(5);

/// Which windows the switcher is showing.
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    /// ⌥Tab: every window.
    All,
    /// ⌥`: the windows of the app that was frontmost when it opened.
    App(Option<i32>),
}

impl Scope {
    fn placement(self) -> Placement {
        match self {
            Self::All => Placement::Center,
            Self::App(_) => Placement::CurrentApp,
        }
    }
}

struct Controller {
    mtm: MainThreadMarker,
    machine: SwitcherState,
    switcher: Panel,
    switcher_windows: Vec<WindowInfo>,
    switcher_scope: Scope,
    /// The selection is still the one the switcher opened with (no Tab, arrow or hover since).
    switcher_untouched: bool,
    /// Key codes whose key-down we swallowed, so we swallow the matching key-up too.
    swallowed: Vec<i64>,
    dock: Panel,
    dock_windows: Vec<WindowInfo>,
    dock_app: Option<std::path::PathBuf>,
    folder: Option<crate::folder::Folder>,
    folders: crate::folder::Cache,
    candidate: Option<HoverCandidate>,
    dock_item: Option<NSRect>,
    dock_away_ticks: u32,
    /// Windows we asked to close and apps we asked to quit, and when.
    closed: Vec<(u32, Instant)>,
    quitting: Vec<(i32, Instant)>,
    /// How many times the switcher has opened (the first two are timed in the log).
    switcher_opens: u32,
    /// "Quit with last window": apps to quit if they turn out to have no other window, once
    /// the window list has been read after the given request (see `model::request`).
    pending_quit: Vec<(i32, u64)>,
    /// Option-Tab was pressed before the first window list existed: open as soon as it does.
    open_when_listed: Option<crate::hotkey::KeyEvent>,
    /// Icons and thumbnails were fetched once after the first window list.
    warmed: bool,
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
        switcher_scope: Scope::All,
        switcher_untouched: true,
        swallowed: Vec::new(),
        dock: Panel::new(mtm, Kind::Dock),
        dock_windows: Vec::new(),
        dock_app: None,
        folder: None,
        folders: Default::default(),
        candidate: None,
        dock_item: None,
        dock_away_ticks: 0,
        switcher_opens: 0,
        closed: Vec::new(),
        quitting: Vec::new(),
        pending_quit: Vec::new(),
        open_when_listed: None,
        warmed: false,
    };
    CONTROLLER.with(|cell| *cell.borrow_mut() = Some(c));
    let began = Instant::now();

    ax::set_global_timeout();
    recency::start();
    model::start();
    crate::snap::start(mtm);
    crate::carbonkeys::install();
    install_inputs();
    // Retry every 2 s: permissions may be granted later, and the Dock may be relaunched.
    schedule(2.0, install_inputs);
    // Watch the pointer while a Dock preview is up.
    schedule(0.05, dock_tick);
    schedule(0.1, option_watch);
    // Safety net: the window list is refreshed when something changes, and once a minute anyway.
    schedule(60.0, || {
        model::request(false);
    });
    log::line(format!("start-up: ready for keys {} ms after launch ({} ms of it setting up inputs)", log::since_launch().as_millis(), began.elapsed().as_millis()));
}

fn schedule(seconds: f64, f: fn()) {
    let block = RcBlock::new(move |_timer| {
        log::guard("a timer", f);
    });
    // SAFETY: the run loop retains the timer, and the timer retains the block.
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, true, &block) };
}

fn install_inputs() {
    if !crate::permissions::accessibility_granted() {
        eventtap::waiting_for_permission();
        return;
    }
    eventtap::install();
    eventtap::watch_secure_input();
    dock::ensure_installed();
}

/// Option-Tab or Option-` arrived as a system hotkey (`carbonkeys.rs`) because the key tap
/// could not see it. Option's release is then noticed by `option_watch`.
pub fn hotkey_pressed(ev: crate::hotkey::KeyEvent) {
    const NO_KEY_CODE: i64 = -1;
    with(|c| {
        c.on_key(Key::Modifier(crate::hotkey::KeyEvent::OptionDown));
        c.on_key(Key::Down(ev, NO_KEY_CODE));
        // No key-up will come through the tap for this press.
        c.swallowed.retain(|&k| k != NO_KEY_CODE);
    });
}

/// For the log: what the switcher knows at this moment.
pub fn describe() -> String {
    with(|c| {
        format!(
            "option held: {}, state: {:?}, windows listed: {}, windows for the switcher: {}",
            c.machine.option_held,
            c.machine.state,
            model::snapshot().len(),
            c.switcher_windows.len()
        )
    })
    .unwrap_or_else(|| "busy".into())
}

/// Option's release can go unseen, like its press. If the switcher is open and Option is in
/// fact up, act as if it had just been released.
fn option_watch() {
    with(|c| {
        if c.machine.state != State::Idle && !eventtap::option_down_now() {
            c.on_key(Key::Modifier(crate::hotkey::KeyEvent::OptionUp));
        }
        // Also covers the switcher closing by a click or because its windows went away.
        crate::carbonkeys::set_navigation(c.machine.state != State::Idle);
    });
}

// ---------- Option-Tab switcher ----------

/// Called by the event tap. Returns true to swallow the key event.
pub fn on_key(key: Key) -> bool {
    with(|c| c.on_key(key)).unwrap_or(false)
}

/// The key tap was off for a while and missed key presses. `option_held` is the truth now.
pub fn keys_resynced(option_held: bool) {
    with(|c| {
        c.swallowed.clear();
        c.machine.option_held = option_held;
        if !option_held && c.machine.state != State::Idle {
            // Option was released while we weren't looking: close without switching.
            c.machine.reset();
            c.switcher.hide();
        }
    });
}

impl Controller {
    fn on_key(&mut self, key: Key) -> bool {
        let swallow = self.handle_key(key);
        crate::carbonkeys::set_navigation(self.machine.state != State::Idle);
        swallow
    }

    fn handle_key(&mut self, key: Key) -> bool {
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
            self.switcher_scope = if ev.is_grave() {
                // ⌥`: only the front app's windows.
                Scope::App(NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier()))
            } else {
                Scope::All
            };
            self.switcher_untouched = !matches!(ev, crate::hotkey::KeyEvent::ShiftGrave | crate::hotkey::KeyEvent::ShiftTab);
            // Open from memory now; `model_updated` corrects the panel if the list was stale.
            self.switcher_windows = self.switcher_list(model::snapshot());
            if model::request(true) > 0 && model::covered() == 0 {
                log::line(format!("Option-Tab pressed {} ms after launch, before the first window list was ready; opening when it is", log::since_launch().as_millis()));
                // Nothing to show yet: keep the key and open from `model_updated`.
                self.open_when_listed = Some(ev);
                if let Key::Down(_, code) = key {
                    self.swallowed.push(code);
                }
                return true;
            }
        }
        let was_showing = self.machine.state != State::Idle;
        let action = self.machine.on_event(ev, self.switcher_windows.len(), self.switcher.frames());
        match action {
            Action::None => {}
            Action::Highlight(i) => {
                if self.switcher.is_visible() {
                    self.switcher_untouched = false;
                    self.switcher.set_highlight(Some(i));
                } else {
                    self.show_switcher(i);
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

    /// Put the switcher on screen with `switcher_windows`, tile `i` selected.
    fn show_switcher(&mut self, i: usize) {
        self.dismiss_dock();
        let began = Instant::now();
        self.switcher.show(&self.switcher_windows, self.switcher_scope.placement(), Some(i));
        self.switcher_opens += 1;
        if self.switcher_opens <= 2 {
            log::line(format!(
                "switcher open #{}: {} windows, panel built in {} ms, {} ms after launch",
                self.switcher_opens,
                self.switcher_windows.len(),
                began.elapsed().as_millis(),
                log::since_launch().as_millis()
            ));
        }
        thumbs::refresh(self.switcher_windows.iter().map(|w| w.id).collect(), thumbnail_ready);
    }

    /// The first window list arrived after Option-Tab was pressed. Open now if Option is
    /// still down; if it was let go in the meantime, the press is forgotten.
    fn open_late(&mut self, ev: crate::hotkey::KeyEvent) {
        if self.machine.state != State::Idle || !self.machine.option_held {
            return;
        }
        self.switcher_windows = self.switcher_list(model::snapshot());
        if let Action::Highlight(i) = self.machine.on_event(ev, self.switcher_windows.len(), self.switcher.frames()) {
            self.show_switcher(i);
        }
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
                c.switcher_untouched = false;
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
            c.switcher_untouched = false;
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
        self.closed.push((w.id, Instant::now()));
        self.list(kind).retain(|o| o.id != w.id);
        // Whether that was the app's last window is decided from a fresh list (`model_updated`).
        let request = model::request(true);
        if settings::get(Setting::QuitWithLastWindow) {
            self.pending_quit.push((w.pid, request));
        }
        self.after_removal(kind, index);
    }

    fn quit_app(&mut self, kind: Kind, index: usize) {
        let Some(pid) = self.list(kind).get(index).map(|w| w.pid) else { return };
        closing::quit_app(pid);
        self.quitting.push((pid, Instant::now()));
        self.list(kind).retain(|w| w.pid != pid);
        self.after_removal(kind, index);
    }

    /// Redraw a panel after windows left it, keeping the selection near where it was.
    /// (An app may still keep a window open, e.g. to ask about unsaved changes; it shows up
    /// again after `CLOSING_GRACE`.)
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
                self.switcher.show(&self.switcher_windows, self.switcher_scope.placement(), Some(i));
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

// ---------- Keeping open panels in step with the window list ----------

/// `model.rs` published a fresh window list.
pub fn model_updated() {
    with(|c| c.model_updated());
}

impl Controller {
    /// `list` without the windows we are in the middle of closing.
    fn without_closing(&self, mut list: Vec<WindowInfo>) -> Vec<WindowInfo> {
        list.retain(|w| !self.closed.iter().any(|(id, _)| *id == w.id) && !self.quitting.iter().any(|(pid, _)| *pid == w.pid));
        list
    }

    /// What the switcher should show, given the full window list.
    fn switcher_list(&self, snapshot: Vec<WindowInfo>) -> Vec<WindowInfo> {
        let mut list = self.without_closing(snapshot);
        if let Scope::App(front) = self.switcher_scope {
            list.retain(|w| Some(w.pid) == front);
        }
        recency::sort(&mut list);
        list
    }

    /// What the preview for the Dock icon of `app` should show, given the full window list.
    fn dock_list(&self, app: &std::path::Path, snapshot: Vec<WindowInfo>) -> Vec<WindowInfo> {
        let pids = dock::pids_for(app);
        let mut list = self.without_closing(snapshot);
        list.retain(|w| pids.contains(&w.pid));
        recency::sort(&mut list);
        list
    }

    fn model_updated(&mut self) {
        let snapshot = model::snapshot();
        self.closed.retain(|(id, at)| at.elapsed() < CLOSING_GRACE && snapshot.iter().any(|w| w.id == *id));
        self.quitting.retain(|(pid, at)| at.elapsed() < CLOSING_GRACE && snapshot.iter().any(|w| w.pid == *pid));

        // "Quit with last window", for windows closed before this list was read.
        let covered = model::covered();
        let (ready, waiting): (Vec<_>, Vec<_>) = self.pending_quit.drain(..).partition(|(_, request)| *request <= covered);
        self.pending_quit = waiting;
        for (pid, _) in ready {
            let has_others = snapshot.iter().any(|w| w.pid == pid && !self.closed.iter().any(|(id, _)| *id == w.id));
            if !has_others && !self.quitting.iter().any(|(p, _)| *p == pid) {
                closing::quit_app(pid);
                self.quitting.push((pid, Instant::now()));
            }
        }

        // Have icons and thumbnails in memory before the first Option-Tab, so the first open
        // is as quick as the later ones.
        let pids: Vec<i32> = snapshot.iter().map(|w| w.pid).collect();
        ui::retain_icons(&pids);
        if !std::mem::replace(&mut self.warmed, true) {
            for pid in &pids {
                ui::app_icon(*pid);
            }
            thumbs::refresh(snapshot.iter().map(|w| w.id).collect(), thumbnail_ready);
        }
        if let Some(ev) = self.open_when_listed.take() {
            self.open_late(ev);
        }
        if self.switcher.is_visible() {
            self.refresh_switcher(snapshot.clone());
        }
        if self.dock.is_visible() {
            self.refresh_dock(snapshot);
        }
    }

    fn refresh_switcher(&mut self, snapshot: Vec<WindowInfo>) {
        let State::Showing { index } = self.machine.state else { return };
        let list = self.switcher_list(snapshot);
        if same_windows(&list, &self.switcher_windows) {
            return;
        }
        if list.is_empty() {
            self.machine.reset();
            self.switcher.hide();
            self.switcher_windows.clear();
            return;
        }
        let i = reselect(&self.switcher_windows, index, &list, self.switcher_untouched);
        let fresh = new_ids(&self.switcher_windows, &list);
        self.switcher_windows = list;
        self.machine.select(i);
        self.switcher.show(&self.switcher_windows, self.switcher_scope.placement(), Some(i));
        thumbs::refresh(fresh, thumbnail_ready);
    }

    fn refresh_dock(&mut self, snapshot: Vec<WindowInfo>) {
        let (Some(app), Some(item)) = (self.dock_app.clone(), self.dock_item) else { return };
        let list = self.dock_list(&app, snapshot);
        if same_windows(&list, &self.dock_windows) {
            return;
        }
        if list.is_empty() {
            self.dock.hide();
            self.dock_app = None;
            self.dock_windows.clear();
            return;
        }
        let highlight = self.dock.highlighted().map(|i| reselect(&self.dock_windows, i, &list, false));
        let fresh = new_ids(&self.dock_windows, &list);
        self.dock_windows = list;
        self.dock.show(&self.dock_windows, Placement::NearDock(item), highlight);
        thumbs::refresh(fresh, thumbnail_ready);
    }
}

/// Pure: would a panel look the same for both lists?
fn same_windows(a: &[WindowInfo], b: &[WindowInfo]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.id == y.id && x.state == y.state && x.title == y.title)
}

/// Pure: ids in `new` that weren't in `old` (they need a thumbnail).
fn new_ids(old: &[WindowInfo], new: &[WindowInfo]) -> Vec<u32> {
    new.iter().map(|w| w.id).filter(|id| !old.iter().any(|o| o.id == *id)).collect()
}

/// Pure: where the selection goes when a panel's list changes from `old` to `new` (not empty).
/// An untouched switcher keeps its opening choice, the second window; otherwise the selected
/// window stays selected, or, if it is gone, whatever took its place.
fn reselect(old: &[WindowInfo], index: usize, new: &[WindowInfo], untouched: bool) -> usize {
    if untouched {
        return if new.len() > 1 { 1 } else { 0 };
    }
    old.get(index)
        .and_then(|selected| new.iter().position(|w| w.id == selected.id))
        .unwrap_or(index.min(new.len().saturating_sub(1)))
}

fn thumbnail_ready(id: u32, image: &NSImage) {
    with(|c| {
        c.switcher.set_thumbnail(id, image);
        c.dock.set_thumbnail(id, image);
    });
}

// ---------- Dock previews ----------

struct HoverCandidate {
    path: std::path::PathBuf,
    since: Instant,
    point: NSPoint,
}

impl HoverCandidate {
    // A deliberate stop on another icon should switch previews. Crossing that icon
    // on the way to a far tile should not, even if the crossing takes several ticks.
    fn settled(&mut self, mouse: NSPoint, replacing: bool, now: Instant) -> bool {
        if replacing && (mouse.x - self.point.x).hypot(mouse.y - self.point.y) > 5.0 {
            self.since = now;
            self.point = mouse;
        }
        now.duration_since(self.since) >= Duration::from_millis(if replacing { 160 } else { 85 })
    }
}

pub fn dock_hover_changed() {
    with(|c| c.update_dock(false));
}

pub fn folder_action(tag: isize) {
    if (3..=5).contains(&tag) {
        let Some(Some((path, mtm))) = with(|c| {
            let folder = c.folder.as_mut().filter(|f| f.needs_access())?;
            let path = folder.path.clone();
            if tag == 5 {
                folder.entries = None;
                c.dock.show_folder(folder, c.dock_item?);
                c.prefetch_folder(path);
                return None;
            }
            c.dismiss_dock();
            Some((path, c.mtm))
        }) else { return };
        // Never open a system dialog while borrowing the controller or just passing an icon.
        if tag == 4 {
            crate::permissions::open_folder_settings();
        } else if crate::permissions::choose_folder(mtm, &path) {
            with(|c| c.prefetch_folder(path));
        }
        return;
    }
    with(|c| {
        let (Some(folder), Some(item)) = (&mut c.folder, c.dock_item) else { return };
        match tag {
            0 => { folder.by_name = !folder.by_name; folder.reverse = false; }
            1 => folder.reverse = !folder.reverse,
            2 => folder.hidden = !folder.hidden,
            _ => return,
        }
        c.dock.show_folder(folder, item);
    });
}

pub fn dismiss_folder() {
    with(|c| if c.folder.is_some() { c.dismiss_dock() });
}

impl Controller {
    fn dismiss_dock(&mut self) {
        self.dock.hide();
        self.folder = None;
        self.dock_app = None;
        self.dock_item = None;
        self.candidate = None;
        self.dock_windows.clear();
    }

    // Start reading during the hover delay, before constructing any views.
    fn prefetch_folder(&mut self, path: std::path::PathBuf) {
        if !self.folders.begin(&path) { return; }
        std::thread::spawn(move || {
            let entries = std::sync::Arc::new(crate::folder::read(&path));
            dispatch2::DispatchQueue::main().exec_async(move || {
                with(|c| {
                    c.folders.finish(path.clone(), entries.clone());
                    let (Some(folder), Some(item)) = (&mut c.folder, c.dock_item) else { return };
                    if folder.path != path { return; }
                    // Leave the scroll position and any file drag alone on a cache hit.
                    if let (Some(Ok(old)), Ok(new)) = (folder.entries.as_deref(), entries.as_ref())
                        && old == new { return; }
                    folder.entries = Some(entries);
                    c.dock.show_folder(folder, item);
                });
            });
        });
    }

    fn update_dock(&mut self, tick: bool) {
        if self.switcher.is_visible() || (tick && !self.dock.is_visible() && self.candidate.is_none()) {
            return;
        }
        let mouse = NSEvent::mouseLocation();
        let visible = self.dock.is_visible();
        if visible && self.folder.is_some() && !settings::get(Setting::TidyFolder) {
            self.dismiss_dock();
            return;
        }
        // Never let a late AX selection steal a panel from under the pointer.
        if visible && ui::contains(inflate(self.dock.frame(), 5.0), mouse) {
            self.candidate = None;
            self.dock_away_ticks = 0;
            return;
        }
        // A file drag can cross several other Dock icons.
        if NSEvent::pressedMouseButtons() != 0 {
            self.candidate = None;
            return;
        }
        let hovered = dock::hovered().filter(|h| !h.folder || settings::get(Setting::TidyFolder));
        if let Some(h) = hovered {
            let item = ax_to_cocoa(h.frame, self.mtm);
            // AX selection can arrive before magnification updates the frame. Give
            // it another sample, but never open on a stale selection away from the icon.
            let inside = ui::contains(inflate(item, 8.0), mouse);
            if inside || !tick {
                self.dock_away_ticks = 0;
                if visible && (self.dock_app.as_ref() == Some(&h.path)
                    || self.folder.as_ref().is_some_and(|f| f.path == h.path)) {
                    self.candidate = None;
                    self.dock_item = Some(item);
                    return;
                }
                // Sample the settled icon frame and ignore icons crossed briefly en route.
                let now = Instant::now();
                match &mut self.candidate {
                    Some(candidate) if candidate.path == h.path => {
                        if !inside || !candidate.settled(mouse, visible, now) { return; }
                        // Only show a loading state for genuinely slow volumes.
                        if h.folder && self.folders.get(&h.path).is_none()
                            && now.duration_since(candidate.since) < Duration::from_millis(300) {
                            return;
                        }
                    }
                    _ => {
                        if h.folder { self.prefetch_folder(h.path.clone()); }
                        self.candidate = Some(HoverCandidate { path: h.path, since: now, point: mouse });
                        return;
                    }
                }
                self.dismiss_dock();
                self.dock_item = Some(item);
                if h.folder {
                    let folder = crate::folder::Folder {
                        entries: self.folders.get(&h.path),
                        path: h.path,
                        ..Default::default()
                    };
                    self.dock.show_folder(&folder, item);
                    self.folder = Some(folder);
                } else {
                    let list = self.dock_list(&h.path, model::snapshot());
                    model::request(true);
                    if list.is_empty() { return; }
                    self.dock.show(&list, Placement::NearDock(item), Some(0));
                    thumbs::refresh(list.iter().map(|w| w.id).collect(), thumbnail_ready);
                    self.dock_windows = list;
                    self.dock_app = Some(h.path);
                }
                return;
            }
        }
        self.candidate = None;
        if !visible || !tick { return; }
        if self.dock_item.is_some_and(|item| {
            ui::contains(item, mouse) || in_transit(item, self.dock.frame(), mouse)
        }) {
            self.dock_away_ticks = 0;
        } else {
            self.dock_away_ticks += 1;
            if self.dock_away_ticks >= DOCK_GRACE_TICKS { self.dismiss_dock(); }
        }
    }
}

// A widening path from the icon centre to either far corner of the facing panel edge.
// This also covers the gap left when the Dock shrinks during a slow diagonal move.
fn in_transit(item: NSRect, panel: NSRect, mouse: NSPoint) -> bool {
    let cx = item.origin.x + item.size.width / 2.0;
    let cy = item.origin.y + item.size.height / 2.0;
    let bridge = |distance: f64, progress: f64, offset: f64, radius: f64, start: f64, size: f64| {
        if distance <= 0.0 || !(0.0..=distance).contains(&progress) { return false; }
        let t = progress / distance;
        let padding = radius * (1.0 - t) + 8.0;
        offset >= start * t - padding && offset <= (start + size) * t + padding
    };
    if panel.origin.y > cy {
        bridge(panel.origin.y - cy, mouse.y - cy, mouse.x - cx, item.size.width / 2.0, panel.origin.x - cx, panel.size.width)
    } else {
        let right = panel.origin.x > cx;
        let edge = if right { panel.origin.x } else { panel.origin.x + panel.size.width };
        let direction = if right { 1.0 } else { -1.0 };
        bridge((edge - cx) * direction, (mouse.x - cx) * direction, mouse.y - cy, item.size.height / 2.0, panel.origin.y - cy, panel.size.height)
    }
}

fn dock_tick() {
    with(|c| c.update_dock(true));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::WindowState;

    #[test]
    fn crossing_an_icon_does_not_replace_the_preview() {
        let since = Instant::now();
        let point = NSPoint::new(30., 20.);
        let mut hover = HoverCandidate { path: "Finder".into(), since, point };
        let later = |ms| since + Duration::from_millis(ms);
        assert!(!hover.settled(point, false, later(40)));
        assert!(hover.settled(point, false, later(90)));
        let moving = NSPoint::new(45., 33.);
        assert!(!hover.settled(moving, true, later(180)));
        assert!(!hover.settled(moving, true, later(300)));
        assert!(hover.settled(moving, true, later(350)));
    }

    #[test]
    fn transit_covers_diagonal_moves_but_not_neighbors() {
        let rect = |x,y,w,h| NSRect::new(NSPoint::new(x,y), NSSize::new(w,h));
        let bottom = rect(470.,0.,60.,60.);
        let panel = rect(100.,130.,800.,200.);
        assert!(in_transit(bottom,panel,NSPoint::new(720.,100.)));
        assert!(!in_transit(bottom,panel,NSPoint::new(560.,31.)));
        assert!(!in_transit(bottom,panel,NSPoint::new(100.,90.)));
        for (x,px,mx) in [(0.,130.,90.),(940.,670.,910.)] {
            let item = rect(x,470.,60.,60.);
            let panel = rect(px,100.,200.,800.);
            assert!(in_transit(item,panel,NSPoint::new(mx,700.)));
            assert!(!in_transit(item,panel,NSPoint::new(x+30.,580.)));
        }
    }

    fn win(id: u32) -> WindowInfo {
        WindowInfo { id, pid: 1, owner: "App".into(), title: String::new(), bounds: (0.0, 0.0, 100.0, 100.0), layer: 0, state: WindowState::Normal }
    }

    fn wins(ids: &[u32]) -> Vec<WindowInfo> {
        ids.iter().map(|&id| win(id)).collect()
    }

    #[test]
    fn same_windows_ignores_position_but_not_order_state_or_title() {
        let a = wins(&[1, 2, 3]);
        let mut moved = a.clone();
        moved[0].bounds = (5.0, 5.0, 100.0, 100.0);
        assert!(same_windows(&a, &moved));
        assert!(!same_windows(&a, &wins(&[2, 1, 3])));
        assert!(!same_windows(&a, &wins(&[1, 2])));
        let mut minimized = a.clone();
        minimized[1].state = WindowState::Minimized;
        assert!(!same_windows(&a, &minimized));
        let mut retitled = a.clone();
        retitled[2].title = "New".into();
        assert!(!same_windows(&a, &retitled));
    }

    #[test]
    fn untouched_switcher_keeps_the_opening_choice() {
        assert_eq!(reselect(&wins(&[1, 2, 3]), 1, &wins(&[2, 1, 3]), true), 1);
        assert_eq!(reselect(&wins(&[1, 2]), 1, &wins(&[1]), true), 0);
    }

    #[test]
    fn selection_follows_its_window() {
        assert_eq!(reselect(&wins(&[1, 2, 3]), 2, &wins(&[3, 1, 2]), false), 0);
        assert_eq!(reselect(&wins(&[1, 2, 3]), 1, &wins(&[4, 1, 2, 3]), false), 2);
    }

    #[test]
    fn selection_stays_in_place_when_its_window_is_gone() {
        assert_eq!(reselect(&wins(&[1, 2, 3]), 1, &wins(&[1, 3]), false), 1);
        assert_eq!(reselect(&wins(&[1, 2, 3]), 2, &wins(&[1, 2]), false), 1);
    }

    #[test]
    fn new_ids_are_the_ones_not_seen_before() {
        assert_eq!(new_ids(&wins(&[1, 2]), &wins(&[3, 1, 4])), [3, 4]);
    }
}
