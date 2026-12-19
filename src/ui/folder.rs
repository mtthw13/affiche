//! Folder rows use file URLs directly, including for native drag and drop.
use super::*;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSWorkspace,
};
use objc2_foundation::{NSArray, NSURL};
use std::cell::Cell;
use std::path::Path;

struct File {
    url: Retained<NSURL>,
    down: Cell<Option<NSPoint>>,
    hover: Retained<NSView>,
}

define_class!(
    // SAFETY: all access is confined to the main thread.
    #[unsafe(super(NSButton, NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AfficheFileButton"]
    #[ivars = File]
    struct FileButton;

    impl FileButton {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _: Option<&NSEvent>) -> bool { true }

        #[unsafe(method(mouseEntered:))]
        fn entered(&self, _: &NSEvent) { self.ivars().hover.setHidden(false); }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _: &NSEvent) { self.ivars().hover.setHidden(true); }

        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            self.ivars().down.set(Some(event.locationInWindow()));
            self.highlight(true);
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            self.highlight(false);
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            if self.ivars().down.take().is_some() && contains(self.bounds(), point) {
                let url = self.ivars().url.clone();
                crate::controller::dismiss_folder();
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            let Some(start) = self.ivars().down.get() else { return };
            let p = event.locationInWindow();
            if (start.x-p.x).hypot(start.y-p.y) < 4.0 { return; }
            self.ivars().down.set(None);
            self.highlight(false);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), ProtocolObject::from_ref(&*self.ivars().url));
            let local = self.convertPoint_fromView(p, None);
            let frame = rect(local.x-16., local.y-16., 32., 32.);
            let icon = NSWorkspace::sharedWorkspace().iconForFile(&self.ivars().url.path().unwrap_or_default());
            // SAFETY: AppKit accepts an NSImage as the dragging contents.
            unsafe { item.setDraggingFrame_contents(frame, Some(&icon)); }
            self.beginDraggingSessionWithItems_event_source(&NSArray::from_slice(&[&*item]), event, ProtocolObject::from_ref(self));
        }
    }

    unsafe impl NSObjectProtocol for FileButton {}
    unsafe impl NSDraggingSource for FileButton {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn mask(&self, _: &NSDraggingSession, _: NSDraggingContext) -> NSDragOperation {
            NSDragOperation::Copy | NSDragOperation::Link
        }
    }
);

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

const WIDTH: f64 = 388.;
const ROW: f64 = 38.;
const HEADER: f64 = 64.;

fn tint(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a)
}

fn surface(view: &NSView, color: &NSColor, radius: f64) {
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        let cg = color.CGColor();
        // SAFETY: CALayer retains its background color.
        unsafe {
            let _: () = msg_send![&*layer, setBackgroundColor: &*cg];
            let _: () = msg_send![&*layer, setCornerRadius: radius];
        }
    }
}

struct Rows(MainThreadMarker);

impl Rows {
    fn label(&self, parent: &NSView, title: &str, frame: NSRect, size: f64, bold: bool, right: bool) {
        let label = NSTextField::labelWithString(&NSString::from_str(title), self.0);
        let font = if bold {
            NSFont::boldSystemFontOfSize(size)
        } else {
            NSFont::systemFontOfSize(size)
        };
        label.setFont(Some(&font));
        if size <= 12. {
            label.setTextColor(Some(&tint(0.76, 0.80, 0.87, 1.)));
        }
        if right {
            label.setAlignment(objc2_app_kit::NSTextAlignment::Right);
        }
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        label.setFrame(frame);
        parent.addSubview(&label);
    }

    fn symbol(&self, parent: &NSView, symbol: &str, frame: NSRect, color: &NSColor) {
        if let Some(img) =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), None)
        {
            let icon = NSImageView::imageViewWithImage(&img, self.0);
            icon.setContentTintColor(Some(color));
            icon.setFrame(frame);
            icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
            parent.addSubview(&icon);
        }
    }

    fn file_row(&self, parent: &NSView, path: &Path, directory: bool, y: f64, detail: &str, header: bool) {
        let Some(url) = NSURL::from_path(path, directory, None) else {
            return;
        };
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        let frame = if header {
            rect(8., 6., WIDTH - 16., 52.)
        } else {
            rect(8., y + 1., WIDTH - 24., ROW - 2.)
        };
        let hover = NSView::initWithFrame(NSView::alloc(self.0), frame);
        surface(&hover, &tint(0.25, 0.55, 1., 0.32), 8.);
        hover.setHidden(true);
        parent.addSubview(&hover);
        let this = FileButton::alloc(self.0).set_ivars(File {
            url,
            down: Cell::new(None),
            hover,
        });
        // SAFETY: NSButton's designated initializer.
        let button: Retained<FileButton> = unsafe { msg_send![super(this), initWithFrame: frame] };
        button.setBordered(false);
        button.setTransparent(true);
        let hint = if header {
            format!("Open {name} in Finder")
        } else {
            name.to_string()
        };
        button.setTitle(&NSString::from_str(&hint));
        button.setToolTip(Some(&NSString::from_str(&hint)));
        // SAFETY: the tracking area's owner is the button that holds it.
        let tracking = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                button.bounds(),
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&button),
                None,
            )
        };
        button.addTrackingArea(&tracking);
        if header {
            self.symbol(
                parent,
                "folder.fill",
                rect(18., 16., 34., 32.),
                &tint(0.36, 0.76, 1., 1.),
            );
            self.label(parent, &name, rect(62., 31., 260., 21.), 16., true, false);
            self.label(parent, detail, rect(62., 12., 268., 17.), 12., false, false);
            self.symbol(
                parent,
                "arrow.up.forward.square",
                rect(WIDTH - 42., 22., 20., 20.),
                &NSColor::secondaryLabelColor(),
            );
        } else {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let (symbol, color) = if directory {
                ("folder.fill", NSColor::systemCyanColor())
            } else {
                match ext.as_str() {
                    "pdf" => ("doc.richtext.fill", NSColor::systemRedColor()),
                    "csv" | "xls" | "xlsx" | "numbers" => ("tablecells.fill", NSColor::systemGreenColor()),
                    "jpg" | "jpeg" | "png" | "heic" | "gif" | "webp" => {
                        ("photo.fill", NSColor::systemPurpleColor())
                    }
                    "gpx" | "kml" => ("map.fill", NSColor::systemMintColor()),
                    "zip" | "tar" | "gz" => ("archivebox.fill", NSColor::systemOrangeColor()),
                    "mov" | "mp4" | "m4v" => ("film.fill", NSColor::systemPinkColor()),
                    "rtf" | "doc" | "docx" | "pages" => ("doc.text.fill", NSColor::systemBlueColor()),
                    _ => ("doc.fill", NSColor::lightGrayColor()),
                }
            };
            self.symbol(parent, symbol, rect(18., y + 9., 20., 20.), &color);
            self.label(parent, &name, rect(46., y + 10., 238., 18.), 13., false, false);
            self.label(parent, detail, rect(286., y + 10., WIDTH - 312., 17.), 12., false, true);
        }
        parent.addSubview(&button);
    }
}

impl Panel {
    fn folder_button(&self, parent: &NSView, tag: usize, title: &str, frame: NSRect, primary: bool, tip: &str) {
        let button = self.text_button(title, sel!(folderClicked:), tag);
        button.setFrame(frame);
        button.setToolTip(Some(&NSString::from_str(tip)));
        let color = if primary {
            tint(0.09, 0.41, 0.91, 1.)
        } else {
            tint(1., 1., 1., 0.08)
        };
        surface(&button, &color, 7.);
        parent.addSubview(&button);
    }

    pub fn show_folder(&mut self, folder: &crate::folder::Folder, item: NSRect) {
        self.clear();
        let placement = Placement::NearDock(item);
        let Some(screen) = screen_for(placement, self.mtm) else {
            return;
        };
        let rows = folder.visible();
        let count = rows.len();
        let denied = folder.needs_access();
        let ready = matches!(folder.entries.as_deref(), Some(Ok(_)));
        let toolbar = if ready { 36. } else { 0. };
        let doc_h = if denied {
            124.
        } else if count == 0 {
            76.
        } else {
            12. + count.min(100) as f64 * ROW
        };
        let body = doc_h.min(ROW * 9. + 12.).min(screen.visibleFrame().size.height * 0.65);
        let size = NSSize::new(WIDTH, body + HEADER + toolbar);
        let origin = position(placement, size, screen.frame(), screen.visibleFrame());
        self.panel.setFrame_display(NSRect::new(origin, size), false);
        self.content.setFrame(NSRect::new(NSPoint::default(), size));
        self.scroll.setFrame(rect(0., 0., WIDTH, body));
        self.grid.setFrame(rect(0., 0., WIDTH - 16., doc_h));

        let bg = NSView::initWithFrame(NSView::alloc(self.mtm), self.content.bounds());
        surface(&bg, &tint(0.055, 0.073, 0.115, 0.83), 14.);
        self.content.addSubview_positioned_relativeTo(
            &bg,
            objc2_app_kit::NSWindowOrderingMode::Below,
            Some(&self.scroll),
        );
        self.extras.push(bg);
        let top = NSView::initWithFrame(NSView::alloc(self.mtm), rect(0., body, WIDTH, HEADER + toolbar));
        let header = NSView::initWithFrame(NSView::alloc(self.mtm), rect(0., toolbar, WIDTH, HEADER));
        let subtitle = match count {
            _ if !ready => "Open in Finder".into(),
            1 => "1 item  ·  Open in Finder".into(),
            0..=100 => format!("{count} items  ·  Open in Finder"),
            _ => format!("First 100 of {count}  ·  Open in Finder"),
        };
        let draw = Rows(self.mtm);
        draw.file_row(&header, &folder.path, true, 0., &subtitle, true);
        top.addSubview(&header);
        if ready {
            let arrow = if folder.by_name ^ folder.reverse { "↑" } else { "↓" };
            let (name, date) = if folder.by_name {
                (format!("Name  {arrow}"), "Modified".into())
            } else {
                ("Name".into(), format!("Modified  {arrow}"))
            };
            self.folder_button(
                &top,
                usize::from(folder.by_name),
                &name,
                rect(15., 7., 72., 25.),
                folder.by_name,
                "Sort by name or reverse order",
            );
            self.folder_button(
                &top,
                usize::from(!folder.by_name),
                &date,
                rect(276., 7., 96., 25.),
                !folder.by_name,
                "Sort by date or reverse order",
            );
            let title = if folder.hidden {
                "✓  Hidden files"
            } else {
                "Show hidden files"
            };
            self.folder_button(
                &top,
                2,
                title,
                rect(119., 7., 125., 25.),
                folder.hidden,
                "Toggle hidden files",
            );
        }
        let line = NSView::initWithFrame(NSView::alloc(self.mtm), rect(16., 0., WIDTH - 32., 1.));
        surface(&line, &tint(1., 1., 1., 0.10), 0.);
        top.addSubview(&line);
        self.content.addSubview(&top);
        self.extras.push(top);
        if denied {
            draw.symbol(
                &self.grid,
                "lock.fill",
                rect(18., 79., 22., 22.),
                &NSColor::systemOrangeColor(),
            );
            draw.label(
                &self.grid,
                "Folder access needed",
                rect(50., 87., 310., 20.),
                14.,
                true,
                false,
            );
            draw.label(
                &self.grid,
                "Select this folder to see its files in Affiche.",
                rect(50., 65., 314., 18.),
                12.,
                false,
                false,
            );
            self.folder_button(
                &self.grid,
                3,
                "Allow Access…",
                rect(18., 18., 125., 32.),
                true,
                "Choose this folder",
            );
            self.folder_button(
                &self.grid,
                4,
                "Files & Folders…",
                rect(151., 18., 129., 32.),
                false,
                "Open Privacy & Security settings",
            );
            self.folder_button(
                &self.grid,
                5,
                "Retry",
                rect(288., 18., 78., 32.),
                false,
                "Read the folder again",
            );
        } else if count == 0 {
            let message = match folder.entries.as_deref() {
                None => "Reading folder…",
                Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => "This folder is no longer available.",
                Some(Err(_)) => "Can’t read this folder. Try opening it in Finder.",
                _ => "No visible files in this folder.",
            };
            draw.label(&self.grid, message, rect(20., 28., 345., 20.), 13., false, false);
        }
        if count == 0 {
            self.grid.scrollRectToVisible(self.grid.bounds());
            self.panel.orderFrontRegardless();
            return;
        }
        // Keep an extra screen of rows ready for immediate scrolling. Build
        // the rest after the first frame, only if this specific list is still attached.
        let list = NSView::initWithFrame(NSView::alloc(self.mtm), self.grid.bounds());
        self.grid.addSubview(&list);
        let mut deferred = Vec::new();
        for (i, row) in rows.iter().take(100).enumerate() {
            let detail = match row.modified.and_then(|m| m.elapsed().ok()).map(|d| d.as_secs() / 60) {
                None => "—".into(),
                Some(0) => "Just now".into(),
                Some(m @ 1..60) => format!("{m}m ago"),
                Some(m @ 60..1440) => format!("{}h ago", m / 60),

                Some(m) => format!("{}d ago", m / 1440),
            };
            let y = doc_h - 6. - ROW * (i + 1) as f64;
            if i < 18 {
                Rows(self.mtm).file_row(&list, &row.path, row.directory, y, &detail, false);
            } else {
                deferred.push((row.path.clone(), row.directory, y, detail));
            }
        }
        self.grid.scrollRectToVisible(rect(0., doc_h - body, WIDTH - 16., body));
        self.panel.orderFrontRegardless();
        if !deferred.is_empty() {
            let mtm = self.mtm;
            let fill = block2::RcBlock::new(move |_timer| {
                if list.window().is_none() {
                    return;
                }
                for (path, directory, y, detail) in &deferred {
                    Rows(mtm).file_row(&list, path, *directory, *y, detail, false);
                }
            });
            // SAFETY: non-repeating timer, installed on the main run loop only.
            unsafe {
                objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.016, false, &fill)
            };
        }
    }
}
