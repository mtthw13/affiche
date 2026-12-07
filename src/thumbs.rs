//! Window thumbnails via ScreenCaptureKit (the only non-deprecated way to capture a window).
//!
//! Capture is asynchronous: ScreenCaptureKit calls us back on a background queue, and we hop
//! to the main thread to build the `NSImage` and hand it to the UI. Captured images are cached
//! by window id so a re-opened switcher shows the last thumbnail instantly while it refreshes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::NSImage;
use objc2_core_foundation::{CFRetained, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSError, NSSize};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};

/// Longest side of a captured thumbnail, in pixels (2× for Retina sharpness).
const MAX_PIXELS: f64 = 640.0;

thread_local! {
    static CACHE: RefCell<HashMap<u32, Retained<NSImage>>> = RefCell::new(HashMap::new());
    /// The first batch ever requested, timed for the log: when, how many, how many arrived.
    static FIRST_BATCH: RefCell<Option<(std::time::Instant, usize, usize)>> = const { RefCell::new(None) };
    static FIRST_BATCH_DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// ScreenCaptureKit refused once this session; asking again would show macOS's dialog again.
static REFUSED: AtomicBool = AtomicBool::new(false);
/// The permission check is logged once per session.
static LOGGED_CHECK: AtomicBool = AtomicBool::new(false);

pub fn cached(id: u32) -> Option<Retained<NSImage>> {
    CACHE.with(|c| c.borrow().get(&id).cloned())
}

/// Drop the cached thumbnails of windows that no longer exist. `ids` are the windows that do.
pub fn retain(ids: &[u32]) {
    CACHE.with(|c| c.borrow_mut().retain(|id, _| ids.contains(id)));
}

/// A CGImage moving from ScreenCaptureKit's queue to the main thread.
struct SendImage(CFRetained<CGImage>);
// SAFETY: CGImage is immutable and documented as thread-safe.
unsafe impl Send for SendImage {}

/// Capture fresh thumbnails for `ids`; `on_ready(id, image)` runs on the main thread for each.
///
/// Does nothing without Screen Recording permission: asking ScreenCaptureKit for content then
/// makes macOS show its own permission dialog, and that dialog belongs to the menu's
/// "Request permissions" item only.
pub fn refresh(ids: Vec<u32>, on_ready: fn(u32, &NSImage)) {
    if ids.is_empty() || REFUSED.load(Ordering::Relaxed) {
        return;
    }
    let granted = crate::permissions::screen_recording_granted();
    if !LOGGED_CHECK.swap(true, Ordering::Relaxed) {
        crate::log::line(format!("thumbnails: Screen Recording granted = {granted}"));
    }
    if !granted {
        return;
    }
    if !FIRST_BATCH_DONE.replace(true) {
        FIRST_BATCH.with(|b| *b.borrow_mut() = Some((std::time::Instant::now(), ids.len(), 0)));
    }
    let block = RcBlock::new(move |content: *mut SCShareableContent, err: *mut NSError| {
        // SAFETY: ScreenCaptureKit passes a valid object or null.
        let Some(content) = (unsafe { content.as_ref() }) else {
            // The permission check said yes but ScreenCaptureKit said no (and macOS may have
            // shown its dialog). Never ask again this session.
            REFUSED.store(true, Ordering::Relaxed);
            // SAFETY: a valid NSError or null.
            let why = unsafe { err.as_ref() }.map_or("no error given".to_string(), |e| format!("{} {}", e.domain(), e.code()));
            crate::log::line(format!("thumbnails: ScreenCaptureKit refused ({why}); not asking again until relaunch"));
            return;
        };
        // SAFETY: plain getter.
        for window in unsafe { content.windows() }.iter() {
            // SAFETY: plain getters on a valid SCWindow.
            let (id, frame) = unsafe { (window.windowID(), window.frame()) };
            if !ids.contains(&id) || frame.size.width < 1.0 || frame.size.height < 1.0 {
                continue;
            }
            let scale = (MAX_PIXELS / frame.size.width.max(frame.size.height)).min(2.0);
            // SAFETY: standard ScreenCaptureKit setup on freshly created objects.
            unsafe {
                let filter = SCContentFilter::initWithDesktopIndependentWindow(
                    SCContentFilter::alloc(),
                    &window,
                );
                let config = SCStreamConfiguration::new();
                config.setWidth((frame.size.width * scale) as usize);
                config.setHeight((frame.size.height * scale) as usize);
                config.setShowsCursor(false);
                config.setIgnoreShadowsSingleWindow(true);
                let point_size = CGSize { width: frame.size.width, height: frame.size.height };
                let handler = RcBlock::new(move |image: *mut CGImage, _err: *mut NSError| {
                    let Some(image) = NonNull::new(image) else { return };
                    // SAFETY: the image is valid for the duration of the callback; retain it.
                    let image = SendImage(CFRetained::retain(image));
                    DispatchQueue::main().exec_async(move || {
                        let image = image;
                        crate::log::guard("delivering a thumbnail", || deliver(id, image.0, point_size, on_ready));
                    });
                });
                SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                    &filter,
                    &config,
                    Some(&handler),
                );
            }
        }
    });
    // SAFETY: the block lives as long as ScreenCaptureKit needs it (it retains it).
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, false, &block,
        );
    }
}

fn deliver(id: u32, image: CFRetained<CGImage>, size: CGSize, on_ready: fn(u32, &NSImage)) {
    let _mtm = MainThreadMarker::new().expect("dispatched to main queue");
    let ns = NSImage::initWithCGImage_size(NSImage::alloc(), &image, NSSize::new(size.width, size.height));
    CACHE.with(|c| c.borrow_mut().insert(id, ns.clone()));
    FIRST_BATCH.with(|b| {
        let mut batch = b.borrow_mut();
        let Some((began, wanted, got)) = batch.as_mut() else { return };
        *got += 1;
        let ms = began.elapsed().as_millis();
        if *got == 1 {
            crate::log::line(format!("first thumbnails: the first of {wanted} arrived after {ms} ms"));
        }
        // Not every window can be captured, so "all" may never come; three quarters will do.
        if *got * 4 >= *wanted * 3 {
            crate::log::line(format!("first thumbnails: {got} of {wanted} arrived after {ms} ms"));
            *batch = None;
        }
    });
    on_ready(id, &ns);
}
