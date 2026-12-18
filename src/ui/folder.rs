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

struct Rows(MainThreadMarker);

impl Rows {
    fn folder_label(&self, parent: &NSView, title: &str, frame: NSRect, size: f64, bold: bool) {
        let label = NSTextField::labelWithString(&NSString::from_str(title), self.0);
        let font = if bold {
            NSFont::boldSystemFontOfSize(size)
        } else {
            NSFont::systemFontOfSize(size)
        };
        label.setFont(Some(&font));
        if !bold {
            label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        }
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        label.setFrame(frame);
        parent.addSubview(&label);
    }

    fn file_row(&self, parent: &NSView, path: &Path, directory: bool, y: f64, detail: &str) {
        let Some(url) = NSURL::from_path(path, directory, None) else {
            return;
        };
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        let frame = rect(10., y, 306., 42.);
        let this = FileButton::alloc(self.0).set_ivars(File {
            url,
            down: Cell::new(None),
        });
        // SAFETY: NSButton's designated initializer.
        let button: Retained<FileButton> = unsafe { msg_send![super(this), initWithFrame: frame] };
        button.setBordered(false);
        button.setTitle(&NSString::from_str(""));
        button.setToolTip(Some(&NSString::from_str(&name)));
        button.setWantsLayer(true);
        if let Some(layer) = button.layer() {
            let color = NSColor::whiteColor().colorWithAlphaComponent(0.07).CGColor();
            // SAFETY: standard CALayer properties.
            unsafe {
                let _: () = msg_send![&*layer,setBackgroundColor:&*color];
                let _: () = msg_send![&*layer,setCornerRadius:8.0f64];
            }
        }
        let symbol = if directory { "folder.fill" } else { "doc.fill" };
        if let Some(image) =
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(symbol), None)
        {
            let icon = NSImageView::imageViewWithImage(&image, self.0);
            icon.setFrame(rect(20., y + 9., 24., 24.));
            icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
            if directory {
                icon.setContentTintColor(Some(&NSColor::systemTealColor()));
            }
            parent.addSubview(&icon);
        }
        self.folder_label(parent, &name, rect(54., y + 19., 248., 18.), 13., true);
        self.folder_label(parent, detail, rect(54., y + 4., 248., 15.), 11., false);
        parent.addSubview(&button);
    }
}

impl Panel {
    pub fn show_folder(&mut self, folder: &crate::folder::Folder, item: NSRect) {
        self.clear();
        let placement = Placement::NearDock(item);
        let Some(screen) = screen_for(placement, self.mtm) else {
            return;
        };
        let rows = folder.visible();
        let count = rows.len();
        let doc_h = 12. + count.clamp(1, 100) as f64 * 46.;
        let body = doc_h.min(380.).min(screen.visibleFrame().size.height * 0.65);
        let size = NSSize::new(332., body + 82.);
        let origin = position(placement, size, screen.frame(), screen.visibleFrame());
        self.panel.setFrame_display(NSRect::new(origin, size), false);
        self.content.setFrame(NSRect::new(NSPoint::default(), size));
        self.scroll.setFrame(rect(0., 0., 332., body));
        self.grid.setFrame(rect(0., 0., 316., doc_h));
        let sort = if folder.by_name { "Name" } else { "Date modified" };
        let order = if folder.by_name ^ folder.reverse { "↑" } else { "↓" };
        let hidden = if folder.hidden { "Hide hidden" } else { "Show hidden" };
        let mut x = 12.;
        let controls = if folder.needs_access() {
            [(3, "Allow access…"), (4, "Files & Folders…"), (5, "Retry")]
        } else {
            [(0, sort), (1, order), (2, hidden)]
        };
        for (tag, title) in controls {
            let b = self.text_button(title, sel!(folderClicked:), tag);
            b.setFrameOrigin(NSPoint::new(x, body + 4.));
            x += b.frame().size.width + 7.;
            self.content.addSubview(&b);
            self.extras
                .push(Retained::into_super(Retained::into_super(Retained::into_super(b))));
        }
        // The folder itself stays fixed above the scrollable files.
        let detail = if count > 100 {
            format!("Show in Finder · first 100 of {count}")
        } else {
            "Open in Finder ↗".into()
        };
        let header = NSView::initWithFrame(NSView::alloc(self.mtm), rect(0., body + 32., 332., 42.));
        Rows(self.mtm).file_row(&header, &folder.path, true, 0., &detail);
        self.content.addSubview(&header);
        self.extras.push(header);
        if count == 0 {
            let message = match folder.entries.as_deref() {
                None => "Loading…",
                Some(Err(_)) if folder.needs_access() => "Allow Affiche to show files in this folder.",
                Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => "This folder is no longer available.",
                Some(Err(_)) => "Can’t read this folder. Try again in Finder.",
                _ => "No visible items",
            };
            Rows(self.mtm).folder_label(&self.grid, message, rect(20., 20., 288., 20.), 13., false);
        }
        // Keep an extra screen of rows ready for immediate scrolling. Build
        // the rest after the first frame, only if this specific list is still attached.
        let list = NSView::initWithFrame(NSView::alloc(self.mtm), self.grid.bounds());
        self.grid.addSubview(&list);
        let mut deferred = Vec::new();
        for (i, row) in rows.iter().take(100).enumerate() {
            let kind = if row.directory {
                "Folder".into()
            } else {
                row.path
                    .extension()
                    .map(|e| e.to_string_lossy().to_uppercase())
                    .unwrap_or_else(|| "File".into())
            };
            let detail = match row.modified.and_then(|m| m.elapsed().ok()).map(|d| d.as_secs() / 60) {
                None => kind,
                Some(0) => format!("{kind} · just now"),
                Some(m @ 1..60) => format!("{kind} · {m} min ago"),
                Some(m @ 60..1440) => format!("{kind} · {} h ago", m / 60),
                Some(m) => format!("{kind} · {} d ago", m / 1440),
            };
            let y = doc_h - 46. * (i + 1) as f64;
            if i < 18 {
                Rows(self.mtm).file_row(&list, &row.path, row.directory, y, &detail);
            } else {
                deferred.push((row.path.clone(), row.directory, y, detail));
            }
        }
        self.grid.scrollRectToVisible(rect(0., doc_h - body, 310., body));
        self.panel.orderFrontRegardless();
        if !deferred.is_empty() {
            let mtm = self.mtm;
            let fill = block2::RcBlock::new(move |_timer| {
                if list.window().is_none() { return; }
                for (path, directory, y, detail) in &deferred {
                    Rows(mtm).file_row(&list, path, *directory, *y, detail);
                }
            });
            // SAFETY: non-repeating timer, installed on the main run loop only.
            unsafe { objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.016, false, &fill) };
        }
    }
}
