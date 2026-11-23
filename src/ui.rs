//! The floating panel of window tiles, shared by the Option-Tab switcher and the Dock preview.
//!
//! Each tile: small app icon and title along the top, thumbnail (or app icon until the
//! thumbnail arrives) below.
//! A transparent button over the tile makes it clickable; its tag is the tile index.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSTrackingArea, NSTrackingAreaOptions,
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSBackingStoreType, NSButton,
    NSColor, NSControl, NSEvent, NSFont, NSImage, NSImageScaling, NSImageView, NSLineBreakMode,
    NSPanel, NSPopUpMenuWindowLevel, NSResponder, NSRunningApplication, NSScreen, NSScrollView, NSTextField,
    NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::windows::{WindowInfo, WindowState};

const TILE_W: f64 = 230.0;
const TILE_H: f64 = 176.0;
const GAP: f64 = 8.0;
const PAD: f64 = 14.0;
const ICON: f64 = 22.5;
/// Opacity of a minimized or hidden window's thumbnail.
const DIMMED: f64 = 0.45;
/// At most this many rows are visible; further rows scroll.
const MAX_ROWS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Switcher,
    Dock,
}

/// Where to put the panel.
#[derive(Clone, Copy, Debug)]
pub enum Placement {
    /// Centred on the screen under the mouse.
    Center,
    /// Next to a Dock icon whose frame (Cocoa coordinates, origin bottom-left) is given.
    NearDock(NSRect),
}

define_class!(
    // SAFETY: NSButton has no special subclassing requirements; ivars are plain Copy data.
    #[unsafe(super(NSButton, NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AfficheTileButton"]
    #[ivars = Kind]
    struct TileButton;

    impl TileButton {
        /// The panel never becomes key, so the first click must count.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        // Entering a tile, or moving within it, selects it. The controller ignores these
        // unless the pointer really moved (a panel appearing or scrolling under a still
        // pointer must not steal the selection). Leaving a tile keeps the selection.
        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: Option<&NSEvent>) {
            crate::controller::tile_hovered(*self.ivars(), self.tag() as usize);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: Option<&NSEvent>) {
            crate::controller::tile_hovered(*self.ivars(), self.tag() as usize);
        }
    }
);

define_class!(
    // SAFETY: NSObject has no subclassing requirements; ivars are plain Copy data.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AfficheTileTarget"]
    #[ivars = Kind]
    struct TileTarget;

    impl TileTarget {
        #[unsafe(method(tileClicked:))]
        fn tile_clicked(&self, sender: Option<&AnyObject>) {
            let Some(sender) = sender else { return };
            // SAFETY: the sender is always one of our NSButtons.
            let tag: isize = unsafe { msg_send![sender, tag] };
            crate::controller::tile_clicked(*self.ivars(), tag as usize);
        }
    }

    unsafe impl NSObjectProtocol for TileTarget {}
);

struct Tile {
    window_id: u32,
    /// Holds everything in the tile; removed from the panel when the tile goes away.
    container: Retained<NSView>,
    /// Accent-coloured rounded rect behind the tile; faded in and out to show selection.
    highlight: Retained<NSView>,
    thumb: Retained<NSImageView>,
}

pub struct Panel {
    mtm: MainThreadMarker,
    panel: Retained<NSPanel>,
    content: Retained<NSVisualEffectView>,
    /// Scrolls the tile grid when there are more than `MAX_ROWS` rows.
    scroll: Retained<NSScrollView>,
    /// The scroll view's document view; tiles live here.
    grid: Retained<NSView>,
    target: Retained<TileTarget>,
    kind: Kind,
    tiles: Vec<Tile>,
    highlighted: Option<usize>,
    /// Pointer position when last checked; hover only counts if it has changed since.
    last_mouse: NSPoint,
    /// Tiles per row in the current layout (for Up/Down keys).
    cols: usize,
}

impl Panel {
    pub fn new(mtm: MainThreadMarker, kind: Kind) -> Self {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(TILE_W, TILE_H));
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: we keep our own strong reference, so AppKit must not release it on close.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setLevel(NSPopUpMenuWindowLevel);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setHidesOnDeactivate(false);
        panel.setFloatingPanel(true);
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // SAFETY: reading an AppKit-exported constant.
        let dark = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua });
        panel.setAppearance(dark.as_deref());

        let content = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), rect);
        content.setMaterial(NSVisualEffectMaterial::HUDWindow);
        content.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        content.setState(NSVisualEffectState::Active);
        content.setWantsLayer(true);
        if let Some(layer) = content.layer() {
            // SAFETY: standard CALayer properties.
            unsafe {
                let _: () = msg_send![&*layer, setCornerRadius: 14.0f64];
                let _: () = msg_send![&*layer, setMasksToBounds: true];
            }
        }
        panel.setContentView(Some(&content));

        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        let grid = NSView::initWithFrame(NSView::alloc(mtm), rect);
        scroll.setDocumentView(Some(&grid));
        content.addSubview(&scroll);

        let target: Retained<TileTarget> = {
            let this = TileTarget::alloc(mtm).set_ivars(kind);
            // SAFETY: NSObject's designated initialiser.
            unsafe { msg_send![super(this), init] }
        };

        Panel { mtm, panel, content, scroll, grid, target, kind, tiles: Vec::new(), highlighted: None, last_mouse: NSPoint::new(0.0, 0.0), cols: 1 }
    }

    pub fn is_visible(&self) -> bool {
        self.panel.isVisible()
    }

    /// Tiles per row.
    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn frame(&self) -> NSRect {
        self.panel.frame()
    }

    pub fn hide(&mut self) {
        self.panel.orderOut(None);
        for tile in self.tiles.drain(..) {
            tile.container.removeFromSuperview();
        }
    }

    /// Rebuild the tiles for `windows` and show the panel.
    pub fn show(&mut self, windows: &[WindowInfo], placement: Placement, highlight: Option<usize>) {
        for tile in self.tiles.drain(..) {
            tile.container.removeFromSuperview();
        }
        let Some(screen) = screen_for(placement, self.mtm) else { return };
        let visible = screen.visibleFrame();

        let max_cols = (((visible.size.width * 0.92) - 2.0 * PAD + GAP) / (TILE_W + GAP)).floor().max(1.0) as usize;
        let cols = windows.len().clamp(1, max_cols);
        self.cols = cols;
        let rows = windows.len().div_ceil(cols).max(1);
        let width = 2.0 * PAD + cols as f64 * TILE_W + (cols - 1) as f64 * GAP;
        let rows_tall = |n: usize| 2.0 * PAD + n as f64 * TILE_H + (n - 1) as f64 * GAP;
        // The grid holds every row; the panel shows at most MAX_ROWS (and never more than
        // fits on screen) and scrolls the rest.
        let grid_height = rows_tall(rows);
        let fit_rows = (((visible.size.height * 0.92) - 2.0 * PAD + GAP) / (TILE_H + GAP)).floor().max(1.0) as usize;
        let height = rows_tall(rows.min(MAX_ROWS).min(fit_rows));

        for (i, w) in windows.iter().enumerate() {
            let (row, col) = (i / cols, i % cols);
            let x = PAD + col as f64 * (TILE_W + GAP);
            let y = grid_height - PAD - (row + 1) as f64 * TILE_H - row as f64 * GAP;
            let tile = self.make_tile(i, w, NSRect::new(NSPoint::new(x, y), NSSize::new(TILE_W, TILE_H)));
            self.grid.addSubview(&tile.container);
            self.tiles.push(tile);
        }

        let origin = position(placement, NSSize::new(width, height), screen.frame(), visible);
        self.panel.setFrame_display(NSRect::new(origin, NSSize::new(width, height)), true);
        self.content.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)));
        self.scroll.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)));
        self.grid.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, grid_height)));
        // Start at the top row (the grid isn't flipped, so the top is at max y).
        self.grid.scrollRectToVisible(NSRect::new(NSPoint::new(0.0, grid_height - height), NSSize::new(width, height)));
        self.highlighted = None;
        self.last_mouse = NSEvent::mouseLocation();
        self.set_highlight_now(highlight);
        self.panel.orderFrontRegardless();
    }

    /// True if the pointer has moved since the last call (or since the panel appeared).
    pub fn pointer_moved(&mut self) -> bool {
        let now = NSEvent::mouseLocation();
        let moved = pointer_moved(self.last_mouse, now);
        self.last_mouse = now;
        moved
    }

    /// Move the selection highlight, fading between tiles.
    pub fn set_highlight(&mut self, index: Option<usize>) {
        if index == self.highlighted {
            return;
        }
        NSAnimationContext::beginGrouping();
        let ctx = NSAnimationContext::currentContext();
        ctx.setDuration(0.12);
        for (i, tile) in self.tiles.iter().enumerate() {
            let target = if Some(i) == index { 1.0 } else { 0.0 };
            if tile.highlight.alphaValue() != target {
                tile.highlight.animator().setAlphaValue(target);
            }
        }
        NSAnimationContext::endGrouping();
        self.highlighted = index;
        self.reveal(index);
    }

    /// Debug aid: render the panel's contents to a PNG (works without Screen Recording,
    /// because it draws our own views rather than capturing the screen).
    pub fn snapshot(&self, path: &str) {
        let view: &NSView = &self.content;
        let bounds = view.bounds();
        let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(bounds) else { return };
        view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        // SAFETY: PNG with no extra properties is always valid.
        let data = unsafe {
            rep.representationUsingType_properties(objc2_app_kit::NSBitmapImageFileType::PNG, &objc2_foundation::NSDictionary::new())
        };
        if let Some(data) = data {
            data.writeToFile_atomically(&NSString::from_str(path), true);
        }
    }

    /// Set the highlight without animating (used when the panel first appears).
    fn set_highlight_now(&mut self, index: Option<usize>) {
        for (i, tile) in self.tiles.iter().enumerate() {
            tile.highlight.setAlphaValue(if Some(i) == index { 1.0 } else { 0.0 });
        }
        self.highlighted = index;
        self.reveal(index);
    }

    /// Scroll so the tile at `index` is fully visible, with the grid padding around it.
    fn reveal(&self, index: Option<usize>) {
        let Some(tile) = index.and_then(|i| self.tiles.get(i)) else { return };
        let f = tile.container.frame();
        let padded = NSRect::new(
            NSPoint::new(f.origin.x, f.origin.y - PAD),
            NSSize::new(f.size.width, f.size.height + 2.0 * PAD),
        );
        self.grid.scrollRectToVisible(padded);
    }

    pub fn set_thumbnail(&self, window_id: u32, image: &NSImage) {
        for tile in self.tiles.iter().filter(|t| t.window_id == window_id) {
            tile.thumb.setImage(Some(image));
        }
    }

    fn make_tile(&self, index: usize, w: &WindowInfo, frame: NSRect) -> Tile {
        let mtm = self.mtm;
        let size = frame.size;

        let inner = NSView::initWithFrame(NSView::alloc(mtm), frame);
        // A layer-backed view with a coloured, rounded layer. (An NSBox doesn't redraw when its
        // alpha goes from 0 to 1, so the highlight never appeared.)
        let highlight = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), size));
        highlight.setWantsLayer(true);
        if let Some(layer) = highlight.layer() {
            let color = NSColor::controlAccentColor().colorWithAlphaComponent(0.55).CGColor();
            // SAFETY: standard CALayer properties; the layer retains the colour.
            unsafe {
                let _: () = msg_send![&*layer, setBackgroundColor: &*color];
                let _: () = msg_send![&*layer, setCornerRadius: 10.0f64];
            }
        }
        highlight.setAlphaValue(0.0);
        inner.addSubview(&highlight);

        let app_icon = NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid).and_then(|a| a.icon());

        let thumb_rect = NSRect::new(NSPoint::new(8.0, 8.0), NSSize::new(size.width - 16.0, size.height - 40.0));
        let thumb = NSImageView::initWithFrame(NSImageView::alloc(mtm), thumb_rect);
        thumb.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        let initial = crate::thumbs::cached(w.id).or_else(|| app_icon.clone());
        thumb.setImage(initial.as_deref());
        inner.addSubview(&thumb);

        // Minimized windows and hidden apps' windows: dimmed, with a small badge in the corner.
        let badge = match w.state {
            WindowState::Normal => None,
            WindowState::Minimized => Some("minus.circle.fill"),
            WindowState::Hidden => Some("eye.slash.circle.fill"),
        };
        if let Some(symbol) = badge {
            thumb.setAlphaValue(DIMMED);
            let side = 22.0;
            let view = NSImageView::initWithFrame(
                NSImageView::alloc(mtm),
                // Top-right of the thumbnail, just under the title row.
                NSRect::new(NSPoint::new(size.width - side - 10.0, size.height - 32.0 - side - 4.0), NSSize::new(side, side)),
            );
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), None);
            view.setImage(image.as_deref());
            view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
            view.setContentTintColor(Some(&NSColor::whiteColor()));
            inner.addSubview(&view);
        }

        let icon = NSImageView::initWithFrame(
            NSImageView::alloc(mtm),
            NSRect::new(NSPoint::new(8.0, size.height - 6.0 - ICON), NSSize::new(ICON, ICON)),
        );
        icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        icon.setImage(app_icon.as_deref());
        inner.addSubview(&icon);

        let text = if w.title.is_empty() || w.title == w.owner {
            w.owner.clone()
        } else {
            format!("{} — {}", w.owner, w.title)
        };
        let label = NSTextField::labelWithString(&NSString::from_str(&text), mtm);
        label.setFrame(NSRect::new(NSPoint::new(8.0 + ICON + 6.0, size.height - 6.0 - ICON / 2.0 - 9.0), NSSize::new(size.width - ICON - 22.0, 18.0)));
        label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        label.setTextColor(Some(&NSColor::whiteColor()));
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        inner.addSubview(&label);

        let bounds = NSRect::new(NSPoint::new(0.0, 0.0), size);
        let button: Retained<TileButton> = {
            let this = TileButton::alloc(mtm).set_ivars(self.kind);
            // SAFETY: NSButton's designated initialiser.
            unsafe { msg_send![super(this), initWithFrame: bounds] }
        };
        // Report the pointer entering/leaving the tile, even though our panel is never key.
        // SAFETY: the owner (the button) holds the tracking area, so it outlives it.
        let tracking = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                bounds,
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&button),
                None,
            )
        };
        button.addTrackingArea(&tracking);
        button.setTransparent(true);
        button.setTag(index as isize);
        // SAFETY: the target outlives the button (both owned by this Panel), and the
        // selector exists on TileTarget.
        unsafe {
            button.setTarget(Some(&self.target));
            button.setAction(Some(sel!(tileClicked:)));
        }
        inner.addSubview(&button);

        Tile { window_id: w.id, container: inner, highlight, thumb }
    }
}

fn screen_for(placement: Placement, mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let point = match placement {
        Placement::Center => NSEvent::mouseLocation(),
        Placement::NearDock(r) => NSPoint::new(r.origin.x + r.size.width / 2.0, r.origin.y + r.size.height / 2.0),
    };
    let screens = NSScreen::screens(mtm);
    screens
        .iter()
        .find(|s| contains(s.frame(), point))
        .or_else(|| NSScreen::mainScreen(mtm))
}

/// Pure: did the pointer move enough to count as the user pointing at something?
pub fn pointer_moved(before: NSPoint, now: NSPoint) -> bool {
    (now.x - before.x).abs() >= 1.0 || (now.y - before.y).abs() >= 1.0
}

pub fn contains(r: NSRect, p: NSPoint) -> bool {
    p.x >= r.origin.x && p.x <= r.origin.x + r.size.width && p.y >= r.origin.y && p.y <= r.origin.y + r.size.height
}

/// Pure layout maths: where the panel's bottom-left corner goes.
/// `screen` is the whole screen (used to find which edge the Dock is on, even when it
/// auto-hides); `visible` is the area outside the menu bar and Dock (used for clamping).
pub fn position(placement: Placement, size: NSSize, screen: NSRect, visible: NSRect) -> NSPoint {
    let (vx, vy, vw, vh) = (visible.origin.x, visible.origin.y, visible.size.width, visible.size.height);
    let p = match placement {
        Placement::Center => NSPoint::new(vx + (vw - size.width) / 2.0, vy + (vh - size.height) / 2.0),
        Placement::NearDock(item) => {
            let cx = item.origin.x + item.size.width / 2.0;
            let cy = item.origin.y + item.size.height / 2.0;
            let bottom = item.origin.y - screen.origin.y;
            let left = item.origin.x - screen.origin.x;
            let right = screen.origin.x + screen.size.width - (item.origin.x + item.size.width);
            if bottom <= left && bottom <= right {
                NSPoint::new(cx - size.width / 2.0, item.origin.y + item.size.height + 6.0)
            } else if left <= right {
                // Dock on the left.
                NSPoint::new(item.origin.x + item.size.width + 6.0, cy - size.height / 2.0)
            } else {
                // Dock on the right.
                NSPoint::new(item.origin.x - size.width - 6.0, cy - size.height / 2.0)
            }
        }
    };
    NSPoint::new(
        p.x.clamp(vx + 4.0, (vx + vw - size.width - 4.0).max(vx + 4.0)),
        p.y.clamp(screen.origin.y, (vy + vh - size.height).max(vy)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: NSRect = NSRect { origin: NSPoint { x: 0.0, y: 0.0 }, size: NSSize { width: 1000.0, height: 800.0 } };

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    #[test]
    fn still_pointer_is_not_a_move() {
        let p = NSPoint::new(100.0, 100.0);
        assert!(!pointer_moved(p, p));
        assert!(!pointer_moved(p, NSPoint::new(100.4, 99.7)));
        assert!(pointer_moved(p, NSPoint::new(103.0, 100.0)));
    }

    #[test]
    fn centres_on_screen() {
        let s = rect(0.0, 0.0, 1000.0, 800.0);
        let p = position(Placement::Center, NSSize::new(200.0, 100.0), s, s);
        assert_eq!((p.x, p.y), (400.0, 350.0));
    }

    #[test]
    fn bottom_dock_goes_above_icon() {
        // Visible area starts at y=70 because the Dock occupies the bottom 70 points.
        let p = position(Placement::NearDock(rect(500.0, 4.0, 60.0, 60.0)), NSSize::new(200.0, 100.0), SCREEN, rect(0.0, 70.0, 1000.0, 730.0));
        assert_eq!((p.x, p.y), (430.0, 70.0));
    }

    #[test]
    fn auto_hidden_bottom_dock_goes_above_icon() {
        let p = position(Placement::NearDock(rect(500.0, 4.0, 60.0, 60.0)), NSSize::new(200.0, 100.0), SCREEN, SCREEN);
        assert_eq!((p.x, p.y), (430.0, 70.0));
    }

    #[test]
    fn left_dock_goes_right_of_icon() {
        let p = position(Placement::NearDock(rect(4.0, 400.0, 60.0, 60.0)), NSSize::new(200.0, 100.0), SCREEN, rect(70.0, 0.0, 930.0, 800.0));
        assert_eq!((p.x, p.y), (74.0, 380.0));
    }

    #[test]
    fn clamps_to_screen_edge() {
        let p = position(Placement::NearDock(rect(5.0, 4.0, 60.0, 60.0)), NSSize::new(400.0, 100.0), SCREEN, rect(0.0, 70.0, 1000.0, 730.0));
        assert_eq!(p.x, 4.0);
    }
}
