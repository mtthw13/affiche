//! Window thumbnails, captured from the window server on a background thread.
//!
//! Capture is asynchronous: a background thread captures each window, and we hop
//! to the main thread to build the `NSImage` and hand it to the UI. Captured images are cached
//! by window id so a re-opened switcher shows the last thumbnail instantly while it refreshes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::NSImage;
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage,
    CGImageAlphaInfo, CGImageByteOrderInfo, CGInterpolationQuality,
};
use objc2_foundation::NSSize;

/// Longest side of a captured thumbnail, in pixels (2× for Retina sharpness).
const MAX_PIXELS: f64 = 640.0;

thread_local! {
    static CACHE: RefCell<HashMap<u32, Retained<NSImage>>> = RefCell::new(HashMap::new());
    /// The first batch ever requested, timed for the log: when, how many, how many arrived.
    static FIRST_BATCH: RefCell<Option<(std::time::Instant, usize, usize)>> = const { RefCell::new(None) };
    static FIRST_BATCH_DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The permission check is logged once per session.
static LOGGED_CHECK: AtomicBool = AtomicBool::new(false);

pub fn cached(id: u32) -> Option<Retained<NSImage>> {
    CACHE.with(|c| c.borrow().get(&id).cloned())
}

/// Drop the cached thumbnails of windows that no longer exist. `ids` are the windows that do.
pub fn retain(ids: &[u32]) {
    CACHE.with(|c| c.borrow_mut().retain(|id, _| ids.contains(id)));
}

/// A CGImage moving from the capture thread to the main thread.
struct SendImage(CFRetained<CGImage>);
// SAFETY: CGImage is immutable and documented as thread-safe.
unsafe impl Send for SendImage {}

/// Capture fresh thumbnails for `ids`; `on_ready(id, image)` runs on the main thread for each.
///
/// Does nothing without Screen Recording permission: the "Grant permissions…" menu item is
/// the only place Affiche asks for it. Captures go straight to the window server on one
/// background thread (no ScreenCaptureKit, so no `replayd` and none of its dialogs).
pub fn refresh(ids: Vec<u32>, on_ready: fn(u32, &NSImage)) {
    if ids.is_empty() {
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
    let now = Instant::now();
    let fresh = |id: &u32| CAPTURED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(id).copied()).is_some_and(|t| now.duration_since(t) < FRESH);
    let wanted: VecDeque<u32> = ids.into_iter().filter(|id| !fresh(id)).collect();
    let (lock, wake) = queue();
    // The latest request replaces whatever was still waiting: only the panel on screen matters.
    *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some((wanted, on_ready));
    wake.notify_one();
}

/// Drop the captures still waiting (the panel that wanted them has closed), so they don't
/// keep the window server busy while the chosen window comes forward.
pub fn cancel() {
    let (lock, _) = queue();
    *lock.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// How many slow captures were logged (at most 20 a session).
static SLOW_LOGGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A window captured this recently isn't captured again.
const FRESH: Duration = Duration::from_secs(2);

/// When each window was last captured (written by the capture thread).
static CAPTURED: Mutex<Option<HashMap<u32, Instant>>> = Mutex::new(None);

type Job = (VecDeque<u32>, fn(u32, &NSImage));

/// The waiting captures, and the capture thread that works through them one at a time.
fn queue() -> &'static (Mutex<Option<Job>>, Condvar) {
    static QUEUE: OnceLock<(Mutex<Option<Job>>, Condvar)> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let _ = std::thread::Builder::new().name("thumbnails".into()).spawn(|| {
            let (lock, wake) = queue();
            loop {
                let (id, on_ready) = {
                    let mut job = lock.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some((ids, on_ready)) = job.as_mut() {
                            if let Some(id) = ids.pop_front() {
                                break (id, *on_ready);
                            }
                            *job = None;
                        }
                        job = wake.wait(job).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let began = Instant::now();
                objc2::rc::autoreleasepool(|_| capture_one(id, on_ready));
                let took = began.elapsed();
                if took > Duration::from_millis(60) && SLOW_LOGGED.fetch_add(1, Ordering::Relaxed) < 20 {
                    crate::log::line(format!("slow thumbnail: window {id} took {} ms to capture", took.as_millis()));
                }
                CAPTURED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, Instant::now());
            }
        });
        (Mutex::new(None), Condvar::new())
    })
}

fn capture_one(id: u32, on_ready: fn(u32, &NSImage)) {
    let Some(full) = crate::skylight::capture_window(id) else { return };
    let (w, h) = (CGImage::width(Some(&full)) as f64, CGImage::height(Some(&full)) as f64);
    if w < 2.0 || h < 2.0 {
        return;
    }
    // Nominal resolution: one pixel per point, so the pixel size is the window's size.
    let point_size = CGSize { width: w, height: h };
    let image = shrink(&full, w, h).unwrap_or(full);
    let image = SendImage(image);
    DispatchQueue::main().exec_async(move || {
        let image = image;
        crate::log::guard("delivering a thumbnail", || deliver(id, image.0, point_size, on_ready));
    });
}

/// Scale `image` down so its longest side is at most `MAX_PIXELS`, to keep the cache small.
fn shrink(image: &CGImage, w: f64, h: f64) -> Option<CFRetained<CGImage>> {
    let scale = MAX_PIXELS / w.max(h);
    if scale >= 1.0 {
        return None;
    }
    let (nw, nh) = (((w * scale) as usize).max(1), ((h * scale) as usize).max(1));
    let space = CGColorSpace::new_device_rgb()?;
    let info = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    // SAFETY: null data lets CoreGraphics allocate; 8-bit BGRA with a computed row size.
    let ctx = unsafe { CGBitmapContextCreate(std::ptr::null_mut(), nw, nh, 8, 0, Some(&space), info) }?;
    CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::Medium);
    let rect = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: nw as f64, height: nh as f64 } };
    CGContext::draw_image(Some(&ctx), rect, Some(image));
    CGBitmapContextCreateImage(Some(&ctx))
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
