//! Window snapping: move and resize the focused window from a shortcut, or when it is dragged
//! to a screen edge. The maths lives in `layout.rs`; this file talks to macOS.
//!
//! Shortcuts (from `eventtap.rs`):
//!   - ⌃⌥← / ⌃⌥→  left or right half; press again for the wide (80%) layout on that side.
//!   - ⌃⌥↩        maximize.
//!   - ⌃⌥O        overlapping pair: the front window and the one used before it each take 80%
//!     of the screen from opposite edges, so each keeps a strip you can click.
//!
//! Dragging: a global mouse monitor watches drags. When the focused window is being moved and
//! the pointer reaches the left, right or top edge of a screen, a footprint shows where the
//! window will land; releasing the mouse there snaps it.

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSEvent, NSEventMask, NSEventType, NSFloatingWindowLevel, NSPanel, NSScreen,
    NSView, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_application_services::AXUIElement;
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::layout::{self, Layout, Rect, Side};
use crate::skylight::{self, SpacePlace};
use crate::windows::{self, WindowState};
use crate::{ax, model, recency};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Left,
    Right,
    Maximize,
    Pair,
}

// ---------- Screens ----------

struct Screen {
    /// The whole screen.
    full: Rect,
    /// The part outside the menu bar and Dock.
    visible: Rect,
}

/// Height of the primary screen: AX y = this − Cocoa y.
fn primary_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm).iter().next().map(|s| s.frame().size.height).unwrap_or(0.0)
}

fn to_ax(r: NSRect, primary_height: f64) -> Rect {
    Rect { x: r.origin.x, y: primary_height - r.origin.y - r.size.height, w: r.size.width, h: r.size.height }
}

fn to_cocoa(r: Rect, primary_height: f64) -> NSRect {
    NSRect::new(NSPoint::new(r.x, primary_height - r.y - r.h), NSSize::new(r.w, r.h))
}

fn screens(mtm: MainThreadMarker) -> Vec<Screen> {
    let ph = primary_height(mtm);
    NSScreen::screens(mtm)
        .iter()
        .map(|s| Screen { full: to_ax(s.frame(), ph), visible: to_ax(s.visibleFrame(), ph) })
        .collect()
}

/// The screen containing a point, or else the primary screen.
fn screen_at(x: f64, y: f64, mtm: MainThreadMarker) -> Option<Screen> {
    let mut all = screens(mtm);
    let i = all.iter().position(|s| s.full.contains(x, y)).unwrap_or(0);
    (i < all.len()).then(|| all.swap_remove(i))
}

// ---------- Windows ----------

/// The frontmost app's focused window, unless it is ours or in native full screen.
fn focused() -> Option<(i32, CFRetained<AXUIElement>)> {
    let pid = NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier();
    if pid == std::process::id() as i32 {
        return None;
    }
    // SAFETY: creating an AX handle for a pid is always allowed.
    let app = unsafe { AXUIElement::new_application(pid) };
    let win = ax::attr(&app, "AXFocusedWindow")?.downcast::<AXUIElement>().ok()?;
    (!ax::bool(&win, "AXFullScreen")).then_some((pid, win))
}

fn rect_of(win: &AXUIElement) -> Option<Rect> {
    let f = ax::frame(win)?;
    Some(Rect { x: f.origin.x, y: f.origin.y, w: f.size.width, h: f.size.height })
}

fn place(win: &AXUIElement, r: Rect) {
    ax::set_frame(win, CGRect { origin: CGPoint { x: r.x, y: r.y }, size: CGSize { width: r.w, height: r.h } });
}

/// The most recently used other window on the same screen and a showing Space.
fn partner(front: &AXUIElement, screen: &Screen) -> Option<CFRetained<AXUIElement>> {
    let front_id = windows::window_id(front);
    let mut list = model::snapshot();
    recency::sort(&mut list);
    list.into_iter()
        .filter(|w| w.state == WindowState::Normal && Some(w.id) != front_id)
        .filter(|w| {
            let (x, y, width, height) = w.bounds;
            screen.full.contains(x + width / 2.0, y + height / 2.0)
        })
        .filter(|w| skylight::space_place(w.id).is_none_or(|p| p == SpacePlace::Current))
        .find_map(|w| windows::ax_window(w.pid, w.id))
}

/// Run a snapping shortcut on the focused window.
pub fn run(cmd: Command, mtm: MainThreadMarker) {
    let Some((_, win)) = focused() else { return };
    let Some(current) = rect_of(&win) else { return };
    let (cx, cy) = current.center();
    let Some(screen) = screen_at(cx, cy, mtm) else { return };
    let visible = screen.visible;
    match cmd {
        Command::Left => place(&win, layout::frame(layout::step(Side::Left, current, visible), visible)),
        Command::Right => place(&win, layout::frame(layout::step(Side::Right, current, visible), visible)),
        Command::Maximize => place(&win, layout::frame(Layout::Maximize, visible)),
        Command::Pair => {
            let (front, back) = layout::pair(current, visible);
            if let Some(other) = partner(&win, &screen) {
                place(&other, layout::frame(back, visible));
            }
            place(&win, layout::frame(front, visible));
        }
    }
}

// ---------- Drag to a screen edge ----------

#[derive(Default)]
struct Drag {
    /// A drag is in progress (we have seen at least one drag event since the last mouse-up).
    started: bool,
    /// The focused window's owner and frame when we first looked during this drag.
    tracked: Option<(i32, Rect)>,
    /// Where the window will snap if the mouse is released now, and on which screen area.
    pending: Option<(Layout, Rect)>,
    footprint: Option<Retained<NSPanel>>,
}

thread_local! {
    static DRAG: RefCell<Drag> = RefCell::new(Drag::default());
}

/// Start watching mouse drags. Needs no permission by itself; nothing happens until
/// Accessibility is granted, because the focused window can't be read.
pub fn start(mtm: MainThreadMarker) {
    let block = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: AppKit passes a valid event for the duration of the call.
        let ty = unsafe { event.as_ref() }.r#type();
        if ty == NSEventType::LeftMouseUp { drag_ended(mtm) } else { dragged(mtm) }
    });
    let monitor = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
        NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp,
        &block,
    );
    // The monitor lives for the life of the app.
    std::mem::forget(monitor);
}

fn zone_under_pointer(mtm: MainThreadMarker) -> Option<(Layout, Rect)> {
    let mouse = NSEvent::mouseLocation();
    zone_at(mouse.x, primary_height(mtm) - mouse.y, &screens(mtm))
}

/// Each side of a shared vertical edge belongs to the display under the pointer.
/// Keep shared top edges clear for dragging to a display above.
fn zone_at(x: f64, y: f64, all: &[Screen]) -> Option<(Layout, Rect)> {
    let screen = all.iter().find(|s| s.full.contains(x, y))?;
    let zone = layout::edge_zone(x, y, screen.full)?;
    if zone == Layout::Maximize && all.iter().any(|s| s.full.contains(x, screen.full.y - 1.0)) {
        return None;
    }
    Some((zone, screen.visible))
}

fn dragged(mtm: MainThreadMarker) {
    DRAG.with(|d| {
        let mut d = d.borrow_mut();
        if !d.started {
            d.started = true;
            d.tracked = focused().and_then(|(pid, win)| Some((pid, rect_of(&win)?)));
        }
        let Some((zone, visible)) = zone_under_pointer(mtm) else {
            if d.pending.take().is_some() {
                hide_footprint(&d);
            }
            return;
        };
        if d.pending == Some((zone, visible)) {
            return;
        }
        // Only now, at an edge, ask what the focused window is doing.
        let Some((pid, now)) = focused().and_then(|(pid, win)| Some((pid, rect_of(&win)?))) else { return };
        match d.tracked {
            Some((tracked_pid, before)) if tracked_pid == pid => {
                if layout::moved(before, now) {
                    d.pending = Some((zone, visible));
                    show_footprint(&mut d, layout::frame(zone, visible), mtm);
                }
            }
            // The click that started this drag brought another app forward after our first
            // look; start again from its window.
            _ => d.tracked = Some((pid, now)),
        }
    });
}

fn drag_ended(mtm: MainThreadMarker) {
    let pending = DRAG.with(|d| {
        let mut d = d.borrow_mut();
        d.started = false;
        d.tracked = None;
        let pending = d.pending.take();
        hide_footprint(&d);
        pending
    });
    if let Some((zone, visible)) = pending
        && zone_under_pointer(mtm) == pending
        && let Some((_, win)) = focused()
    {
        place(&win, layout::frame(zone, visible));
    }
}

fn hide_footprint(d: &Drag) {
    if let Some(panel) = &d.footprint {
        panel.orderOut(None);
    }
}

/// Show a translucent accent-coloured outline where the window will land.
fn show_footprint(d: &mut Drag, target: Rect, mtm: MainThreadMarker) {
    let panel = d.footprint.get_or_insert_with(|| make_footprint(mtm));
    let inset = 6.0;
    let r = Rect { x: target.x + inset, y: target.y + inset, w: target.w - 2.0 * inset, h: target.h - 2.0 * inset };
    panel.setFrame_display(to_cocoa(r, primary_height(mtm)), true);
    panel.orderFrontRegardless();
}

fn make_footprint(mtm: MainThreadMarker) -> Retained<NSPanel> {
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 100.0));
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        rect,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    // SAFETY: we keep our own strong reference, so AppKit must not release it on close.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setLevel(NSFloatingWindowLevel);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(false);
    panel.setHidesOnDeactivate(false);
    panel.setIgnoresMouseEvents(true);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    let view = NSView::initWithFrame(NSView::alloc(mtm), rect);
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        let fill = NSColor::controlAccentColor().colorWithAlphaComponent(0.22).CGColor();
        let border = NSColor::controlAccentColor().colorWithAlphaComponent(0.8).CGColor();
        // SAFETY: standard CALayer properties; the layer retains the colours.
        unsafe {
            let _: () = msg_send![&*layer, setBackgroundColor: &*fill];
            let _: () = msg_send![&*layer, setBorderColor: &*border];
            let _: () = msg_send![&*layer, setBorderWidth: 2.0f64];
            let _: () = msg_send![&*layer, setCornerRadius: 12.0f64];
        }
    }
    panel.setContentView(Some(&view));
    panel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_edge_selects_the_half_under_the_pointer() {
        let left = Rect { x: -1440.0, y: 0.0, w: 1440.0, h: 900.0 };
        let right = Rect { x: 0.0, y: -100.0, w: 1920.0, h: 1080.0 };
        let usable = Rect { y: 25.0, h: 875.0, ..left };
        let displays = [
            Screen { full: right, visible: right },
            Screen { full: left, visible: usable },
        ];
        assert_eq!(zone_at(-1.0, 300.0, &displays), Some((Layout::RightHalf, usable)));
        assert_eq!(zone_at(0.0, 300.0, &displays), Some((Layout::LeftHalf, right)));
        assert_eq!(zone_at(20.0, 300.0, &displays), None);
    }

    #[test]
    fn dragging_to_a_display_above_does_not_maximize() {
        let bottom = Rect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 };
        let top = Rect { y: -900.0, ..bottom };
        let displays = [bottom, top].map(|full| Screen { full, visible: full });
        assert_eq!(zone_at(500.0, 1.0, &displays), None);
        assert_eq!(zone_at(500.0, -899.0, &displays), Some((Layout::Maximize, top)));
    }
}
