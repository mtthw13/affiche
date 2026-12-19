//! The floating panel of window tiles, shared by the Option-Tab switcher and the Dock preview.
//!
//! Each tile: small app icon and title along the top, thumbnail (or app icon until the
//! thumbnail arrives) below.
//! A transparent button over the tile makes it clickable; its tag is the tile index.
//! The selected tile shows a × (close window) button. The switcher also lists its apps on the
//! right, each with a quit button; the Dock preview has a Quit button above its tiles.

mod folder;
#[cfg(feature = "demo")]
pub mod record;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSTrackingArea, NSTrackingAreaOptions,
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSBackingStoreType, NSButton,
    NSColor, NSControl, NSEvent, NSFont, NSImage, NSImageScaling, NSImageView, NSLineBreakMode,
    NSPanel, NSPopUpMenuWindowLevel, NSResponder, NSRunningApplication, NSScreen, NSScrollView, NSTextField,
    NSView, NSVisualEffectBlendingMode, NSCellImagePosition, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};

use crate::grid::{self, Frame, GAP, PAD, TILE_H, TILE_W};

thread_local! {
    /// App icons by pid. Asking a running app for its icon takes a few milliseconds, and a
    /// panel needs one per tile, so each is asked for once.
    static ICONS: std::cell::RefCell<std::collections::HashMap<i32, Option<Retained<NSImage>>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The icon of the app with this pid, remembered after the first call.
pub fn app_icon(pid: i32) -> Option<Retained<NSImage>> {
    ICONS.with(|icons| {
        icons
            .borrow_mut()
            .entry(pid)
            .or_insert_with(|| NSRunningApplication::runningApplicationWithProcessIdentifier(pid).and_then(|a| a.icon()))
            .clone()
    })
}

/// Forget the icons of apps that are gone (a pid can be given to another app later).
pub fn retain_icons(pids: &[i32]) {
    ICONS.with(|icons| icons.borrow_mut().retain(|pid, _| pids.contains(pid)));
}
use crate::settings::{self, Setting};
use crate::windows::{WindowInfo, WindowState};

const ICON: f64 = 22.5;
/// Side of the × button on a tile.
const CONTROL: f64 = 20.0;
/// Width of the switcher's app list.
const SIDE_W: f64 = 200.0;
/// Height of one row in the app list, and of its "Apps" title.
const ROW_H: f64 = 28.0;
/// Height of the Dock preview's Quit bar.
const BAR_H: f64 = 30.0;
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
    /// Centred, without the all-apps sidebar.
    CurrentApp,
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
    // SAFETY: NSButton has no special subclassing requirements, and we don't implement Drop.
    #[unsafe(super(NSButton, NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AfficheActionButton"]
    /// A small button (×, quit, an app's row) that works on the first click in our never-key panel.
    struct ActionButton;

    impl ActionButton {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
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
        #[unsafe(method(folderClicked:))]
        fn folder_clicked(&self, sender: &NSButton) {
            crate::controller::folder_action(sender.tag());
        }

        #[unsafe(method(tileClicked:))]
        fn tile_clicked(&self, sender: Option<&AnyObject>) {
            let Some(sender) = sender else { return };
            // SAFETY: the sender is always one of our NSButtons.
            let tag: isize = unsafe { msg_send![sender, tag] };
            crate::controller::tile_clicked(*self.ivars(), tag as usize);
        }

        #[unsafe(method(closeClicked:))]
        fn close_clicked(&self, sender: Option<&NSButton>) {
            if let Some(b) = sender {
                crate::controller::close_clicked(*self.ivars(), b.tag() as usize);
            }
        }

        #[unsafe(method(appClicked:))]
        fn app_clicked(&self, sender: Option<&NSButton>) {
            if let Some(b) = sender {
                crate::controller::app_clicked(*self.ivars(), b.tag() as usize);
            }
        }

        #[unsafe(method(quitClicked:))]
        fn quit_clicked(&self, sender: Option<&NSButton>) {
            if let Some(b) = sender {
                crate::controller::quit_clicked(*self.ivars(), b.tag() as usize);
            }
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
    /// Buttons shown only while the tile is selected.
    controls: Vec<Retained<NSView>>,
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
    /// The app list and the Quit bar, rebuilt on every show.
    extras: Vec<Retained<NSView>>,
    highlighted: Option<usize>,
    /// Pointer position when last checked; hover only counts if it has changed since.
    last_mouse: NSPoint,
    /// Tile frames in the current layout (for Up/Down keys).
    frames: Vec<Frame>,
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
        // Appear and disappear at once: macOS would otherwise fade the panel in and out.
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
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
        // Clip the WindowServer backdrop itself. A layer corner radius alone
        // clips the controls but leaves square blur pixels around the corners.
        let draw = block2::RcBlock::new(|bounds: NSRect| {
            NSColor::blackColor().setFill();
            objc2_app_kit::NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                bounds, 14., 14.,
            ).fill();
            objc2::runtime::Bool::YES
        });
        let mask = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(30., 30.), false, &draw);
        mask.setCapInsets(objc2_foundation::NSEdgeInsets { top: 14., left: 14., bottom: 14., right: 14. });
        content.setMaskImage(Some(&mask));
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

        Panel { mtm, panel, content, scroll, grid, target, kind, tiles: Vec::new(), extras: Vec::new(), highlighted: None, last_mouse: NSPoint::new(0.0, 0.0), frames: Vec::new() }
    }

    pub fn is_visible(&self) -> bool {
        self.panel.isVisible()
    }

    /// The selected tile, if any.
    pub fn highlighted(&self) -> Option<usize> {
        self.highlighted
    }

    /// Tile frames, in window order.
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    pub fn frame(&self) -> NSRect {
        self.panel.frame()
    }

    pub fn hide(&mut self) {
        self.panel.orderOut(None);
        crate::thumbs::cancel();
        self.clear();
    }

    fn clear(&mut self) {
        self.tiles.clear();
        for view in self.grid.subviews().iter() {
            view.removeFromSuperview();
        }
        for view in self.extras.drain(..) {
            view.removeFromSuperview();
        }
    }

    /// Rebuild the tiles for `windows` and show the panel.
    pub fn show(&mut self, windows: &[WindowInfo], placement: Placement, highlight: Option<usize>) {
        self.clear();
        let Some(screen) = screen_for(placement, self.mtm) else { return };
        let visible = screen.visibleFrame();
        let buttons = settings::get(Setting::ShowButtons);
        let pids: Vec<i32> = windows.iter().map(|w| w.pid).collect();
        let apps = if buttons && matches!(placement, Placement::Center) { grid::apps(&pids) } else { Vec::new() };
        let side_w = if apps.is_empty() { 0.0 } else { SIDE_W };
        let bar_h = if buttons && self.kind == Kind::Dock && !windows.is_empty() { BAR_H } else { 0.0 };

        let layout = grid::flat(windows.len(), visible.size.width * 0.92 - side_w);
        // The grid holds every row; the panel shows at most MAX_ROWS (and never more than
        // fits on screen) and scrolls the rest. A long app list can make it taller.
        let fit_height = visible.size.height * 0.92 - bar_h;
        let cols = layout.tiles.iter().filter(|f| f.y == PAD).count().max(1);
        let rows = windows.len().div_ceil(cols).max(1);
        let fit_rows = ((fit_height - 2.0 * PAD + GAP) / (TILE_H + GAP)).floor().max(1.0) as usize;
        let tiles_h = grid::rows_height(rows.min(MAX_ROWS).min(fit_rows));
        let list_h = if apps.is_empty() { 0.0 } else { 2.0 * PAD + (apps.len() + 1) as f64 * ROW_H };
        let body_h = tiles_h.max(list_h.min(fit_height));
        let doc_h = layout.height.max(body_h);
        let grid_w = layout.width;
        let (width, height) = (grid_w + side_w, body_h + bar_h);
        let flip = |f: Frame| NSRect::new(NSPoint::new(f.x, doc_h - f.y - f.h), NSSize::new(f.w, f.h));

        for (i, (w, f)) in windows.iter().zip(&layout.tiles).enumerate() {
            let tile = self.make_tile(i, w, flip(*f), buttons);
            self.grid.addSubview(&tile.container);
            self.tiles.push(tile);
        }
        self.frames = layout.tiles;

        if !apps.is_empty() {
            let list = self.make_app_list(windows, &apps, NSRect::new(NSPoint::new(grid_w, 0.0), NSSize::new(SIDE_W, body_h)));
            self.content.addSubview(&list);
            self.extras.push(list);
        }
        if bar_h > 0.0 {
            let owner = &windows[0].owner;
            let b = self.text_button(&format!("Quit {owner}"), sel!(quitClicked:), 0);
            let bw = b.frame().size.width;
            b.setFrame(NSRect::new(NSPoint::new(width - PAD - bw, body_h + 4.0), NSSize::new(bw, 20.0)));
            self.content.addSubview(&b);
            self.extras.push(Retained::into_super(Retained::into_super(Retained::into_super(b))));
        }

        let origin = position(placement, NSSize::new(width, height), screen.frame(), visible);
        self.panel.setFrame_display(NSRect::new(origin, NSSize::new(width, height)), true);
        self.content.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)));
        self.scroll.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(grid_w, body_h)));
        self.grid.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(grid_w, doc_h)));
        // Start at the top row (the grid isn't flipped, so the top is at max y).
        self.grid.scrollRectToVisible(NSRect::new(NSPoint::new(0.0, doc_h - body_h), NSSize::new(grid_w, body_h)));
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

    /// Move the selection highlight.
    pub fn set_highlight(&mut self, index: Option<usize>) {
        // Instant, not faded: when Tab or an arrow is pressed repeatedly, any fade makes the
        // selection lag behind the keys.
        if index != self.highlighted {
            self.set_highlight_now(index);
        }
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

    /// Show the highlight (and the ×) on tile `index` only.
    fn set_highlight_now(&mut self, index: Option<usize>) {
        for (i, tile) in self.tiles.iter().enumerate() {
            tile.highlight.setAlphaValue(if Some(i) == index { 1.0 } else { 0.0 });
            for c in &tile.controls {
                c.setHidden(Some(i) != index);
            }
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

    fn make_tile(&self, index: usize, w: &WindowInfo, frame: NSRect, buttons: bool) -> Tile {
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

        let app_icon = app_icon(w.pid);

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
        let control_count = if buttons { 1 } else { 0 };
        let label_w = size.width - ICON - 22.0 - control_count as f64 * (CONTROL + 2.0);
        label.setFrame(NSRect::new(NSPoint::new(8.0 + ICON + 6.0, size.height - 6.0 - ICON / 2.0 - 9.0), NSSize::new(label_w, 18.0)));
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

        // × at the right of the title row, on top of the tile-wide button so it gets its own clicks.
        let mut controls: Vec<Retained<NSView>> = Vec::new();
        if buttons {
            let y = size.height - 6.0 - ICON / 2.0 - CONTROL / 2.0;
            let frame = NSRect::new(NSPoint::new(size.width - 8.0 - CONTROL, y), NSSize::new(CONTROL, CONTROL));
            let b = self.symbol_button("xmark.circle.fill", "Close window (W)", sel!(closeClicked:), index, frame);
            b.setHidden(true);
            inner.addSubview(&b);
            controls.push(Retained::into_super(Retained::into_super(Retained::into_super(b))));
        }

        Tile { window_id: w.id, container: inner, highlight, thumb, controls }
    }

    fn symbol_button(&self, symbol: &str, tip: &str, action: objc2::runtime::Sel, tag: usize, frame: NSRect) -> Retained<ActionButton> {
        // SAFETY: NSButton's designated initialiser.
        let b: Retained<ActionButton> = unsafe { msg_send![ActionButton::alloc(self.mtm), initWithFrame: frame] };
        b.setBordered(false);
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), Some(&NSString::from_str(tip)));
        b.setImage(image.as_deref());
        b.setImagePosition(NSCellImagePosition::ImageOnly);
        b.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        b.setContentTintColor(Some(&NSColor::whiteColor()));
        b.setToolTip(Some(&NSString::from_str(tip)));
        self.wire(&b, action, tag);
        b
    }

    /// A small rounded text button (the Dock preview's "Quit …").
    fn text_button(&self, title: &str, action: objc2::runtime::Sel, tag: usize) -> Retained<ActionButton> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(10.0, 20.0));
        // SAFETY: NSButton's designated initialiser.
        let b: Retained<ActionButton> = unsafe { msg_send![ActionButton::alloc(self.mtm), initWithFrame: frame] };
        b.setBordered(false);
        let font = NSFont::systemFontOfSize_weight(11.0, unsafe { objc2_app_kit::NSFontWeightMedium });
        // SAFETY: reading AppKit-exported attribute-name constants.
        let (k_font, k_color) = unsafe { (objc2_app_kit::NSFontAttributeName, objc2_app_kit::NSForegroundColorAttributeName) };
        let white = NSColor::whiteColor();
        let attrs = NSDictionary::<NSString, AnyObject>::from_slices(&[k_font, k_color], &[font.as_ref(), white.as_ref()]);
        // SAFETY: the attributes dictionary uses documented keys with values of the right types.
        let title = unsafe {
            NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &NSString::from_str(title), Some(&attrs))
        };
        b.setAttributedTitle(&title);
        b.sizeToFit();
        let fitted = b.frame().size.width;
        b.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(fitted + 14.0, 20.0)));
        b.setWantsLayer(true);
        if let Some(layer) = b.layer() {
            let color = NSColor::whiteColor().colorWithAlphaComponent(0.14).CGColor();
            // SAFETY: standard CALayer properties; the layer retains the colour.
            unsafe {
                let _: () = msg_send![&*layer, setBackgroundColor: &*color];
                let _: () = msg_send![&*layer, setCornerRadius: 5.0f64];
            }
        }
        self.wire(&b, action, tag);
        b
    }

    fn wire(&self, b: &ActionButton, action: objc2::runtime::Sel, tag: usize) {
        b.setTag(tag as isize);
        // SAFETY: the target outlives the button (both owned by this Panel), and the selector
        // exists on TileTarget.
        unsafe {
            b.setTarget(Some(&self.target));
            b.setAction(Some(action));
        }
    }

    /// The switcher's list of apps: a divider, an "Apps" title, then one row per app (icon,
    /// name, window count, quit). Clicking a row selects the app's most recent window.
    /// Scrolls if there are more apps than fit.
    fn make_app_list(&self, windows: &[WindowInfo], apps: &[(usize, usize)], frame: NSRect) -> Retained<NSView> {
        let mtm = self.mtm;
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        let w = frame.size.width;
        let doc_h = (2.0 * PAD + (apps.len() + 1) as f64 * ROW_H).max(frame.size.height);
        let doc = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, doc_h)));

        let divider = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, PAD), NSSize::new(1.0, doc_h - 2.0 * PAD)));
        divider.setWantsLayer(true);
        if let Some(layer) = divider.layer() {
            let color = NSColor::whiteColor().colorWithAlphaComponent(0.12).CGColor();
            // SAFETY: standard CALayer property; the layer retains the colour.
            unsafe { let _: () = msg_send![&*layer, setBackgroundColor: &*color]; }
        }
        doc.addSubview(&divider);

        let left = 12.0;
        let right = w - PAD;
        let mut top = doc_h - PAD;
        let title = NSTextField::labelWithString(&NSString::from_str("Apps"), mtm);
        title.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        title.setTextColor(Some(&NSColor::whiteColor().colorWithAlphaComponent(0.5)));
        title.setFrame(NSRect::new(NSPoint::new(left, top - ROW_H / 2.0 - 7.0), NSSize::new(right - left, 14.0)));
        doc.addSubview(&title);
        top -= ROW_H;

        for &(first, count) in apps {
            let app = &windows[first];
            let y = top - ROW_H;
            let mid = y + ROW_H / 2.0;
            // The whole row selects the app's most recent window.
            let row = NSRect::new(NSPoint::new(left - 4.0, y), NSSize::new(right - left + 4.0, ROW_H));
            // SAFETY: NSButton's designated initialiser.
            let pick: Retained<ActionButton> = unsafe { msg_send![ActionButton::alloc(mtm), initWithFrame: row] };
            pick.setTransparent(true);
            self.wire(&pick, sel!(appClicked:), first);
            doc.addSubview(&pick);

            let icon = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::new(NSPoint::new(left, mid - 9.0), NSSize::new(18.0, 18.0)));
            icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
            icon.setImage(app_icon(app.pid).as_deref());
            doc.addSubview(&icon);

            let quit_x = right - CONTROL;
            let count_label = NSTextField::labelWithString(&NSString::from_str(&count.to_string()), mtm);
            count_label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
            count_label.setTextColor(Some(&NSColor::whiteColor().colorWithAlphaComponent(0.5)));
            count_label.setAlignment(objc2_app_kit::NSTextAlignment::Right);
            count_label.setFrame(NSRect::new(NSPoint::new(quit_x - 30.0, mid - 8.0), NSSize::new(24.0, 16.0)));
            doc.addSubview(&count_label);

            let name = NSTextField::labelWithString(&NSString::from_str(&app.owner), mtm);
            name.setFont(Some(&NSFont::systemFontOfSize(13.0)));
            name.setTextColor(Some(&NSColor::whiteColor()));
            name.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            let name_x = left + 18.0 + 8.0;
            name.setFrame(NSRect::new(NSPoint::new(name_x, mid - 8.5), NSSize::new(quit_x - 32.0 - name_x, 17.0)));
            doc.addSubview(&name);

            let quit = self.symbol_button(
                "power.circle.fill",
                &format!("Quit {}", app.owner),
                sel!(quitClicked:),
                first,
                NSRect::new(NSPoint::new(quit_x, mid - CONTROL / 2.0), NSSize::new(CONTROL, CONTROL)),
            );
            quit.setContentTintColor(Some(&NSColor::whiteColor().colorWithAlphaComponent(0.75)));
            doc.addSubview(&quit);
            top = y;
        }

        scroll.setDocumentView(Some(&doc));
        doc.scrollRectToVisible(NSRect::new(NSPoint::new(0.0, doc_h - frame.size.height), frame.size));
        Retained::into_super(scroll)
    }
}

fn screen_for(placement: Placement, mtm: MainThreadMarker) -> Option<Retained<NSScreen>> {
    let point = match placement {
        Placement::Center | Placement::CurrentApp => NSEvent::mouseLocation(),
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
        Placement::Center | Placement::CurrentApp => NSPoint::new(vx + (vw - size.width) / 2.0, vy + (vh - size.height) / 2.0),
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
