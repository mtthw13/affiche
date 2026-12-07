//! Private window-server and Accessibility calls that public APIs don't cover:
//! - which Space a window is on (to list windows on other Spaces),
//! - an Accessibility handle for a window on another Space (AX only lists the current Space),
//! - bringing one specific window forward, even on another Space,
//! - capturing one window's image for its thumbnail (in-process, without ScreenCaptureKit).
//!
//! AltTab, yabai and other switchers rely on the same calls; they have been stable for years.
//! They are looked up at runtime with `dlsym`, so if a future macOS drops one, Affiche keeps
//! running and simply falls back to current-Space behaviour.

use std::ffi::{CStr, c_void};
use std::sync::OnceLock;

use objc2_application_services::AXUIElement;
use objc2_core_foundation::{CFArray, CFData, CFNumber, CFRetained};

unsafe extern "C" {
    fn dlopen(path: *const i8, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const i8) -> *mut c_void;
}

const RTLD_LAZY: i32 = 1;

/// Mask for `CGSCopySpacesForWindows`: Spaces currently shown on any display.
const SPACES_CURRENT: i32 = 5;
/// Mask for `CGSCopySpacesForWindows`: every Space.
const SPACES_ALL: i32 = 7;

/// `kCPSUserGenerated`: the activation counts as the user's own.
const CPS_USER_GENERATED: u32 = 0x200;

#[repr(C)]
#[derive(Default)]
struct Psn {
    high: u32,
    low: u32,
}

type MainConnection = unsafe extern "C" fn() -> i32;
type CopySpacesForWindows = unsafe extern "C" fn(i32, i32, *const CFArray) -> *mut CFArray;
type CreateWithRemoteToken = unsafe extern "C" fn(*const CFData) -> *mut AXUIElement;
type GetProcessForPid = unsafe extern "C" fn(i32, *mut Psn) -> i32;
type SetFrontProcess = unsafe extern "C" fn(*const Psn, u32, u32) -> i32;
type PostEventRecord = unsafe extern "C" fn(*const Psn, *const u8) -> i32;
type HwCaptureWindowList = unsafe extern "C" fn(i32, *const u32, u32, u32) -> *mut CFArray;

struct Api {
    main_connection: Option<MainConnection>,
    copy_spaces: Option<CopySpacesForWindows>,
    remote_token: Option<CreateWithRemoteToken>,
    process_for_pid: Option<GetProcessForPid>,
    set_front: Option<SetFrontProcess>,
    post_event: Option<PostEventRecord>,
    capture: Option<HwCaptureWindowList>,
}

// SAFETY: the struct only holds plain C function pointers.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

fn api() -> &'static Api {
    static API: OnceLock<Api> = OnceLock::new();
    API.get_or_init(|| {
        let open = |path: &CStr| {
            // SAFETY: a valid C string; dlopen returns null on failure.
            unsafe { dlopen(path.as_ptr(), RTLD_LAZY) }
        };
        let skylight = open(c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight");
        let services = open(c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices");
        let find = |handle: *mut c_void, name: &CStr| -> *mut c_void {
            if handle.is_null() {
                return std::ptr::null_mut();
            }
            // SAFETY: valid handle and C string.
            unsafe { dlsym(handle, name.as_ptr()) }
        };
        // SAFETY (all transmutes): each symbol has the C signature of the type it is cast to,
        // as used by AltTab and yabai; a null pointer becomes None.
        unsafe {
            Api {
                main_connection: std::mem::transmute::<*mut c_void, Option<MainConnection>>(find(skylight, c"SLSMainConnectionID")),
                copy_spaces: std::mem::transmute::<*mut c_void, Option<CopySpacesForWindows>>(find(skylight, c"SLSCopySpacesForWindows")),
                remote_token: std::mem::transmute::<*mut c_void, Option<CreateWithRemoteToken>>(find(services, c"_AXUIElementCreateWithRemoteToken")),
                process_for_pid: std::mem::transmute::<*mut c_void, Option<GetProcessForPid>>(find(services, c"GetProcessForPID")),
                set_front: std::mem::transmute::<*mut c_void, Option<SetFrontProcess>>(find(skylight, c"_SLPSSetFrontProcessWithOptions")),
                post_event: std::mem::transmute::<*mut c_void, Option<PostEventRecord>>(find(skylight, c"SLPSPostEventRecordTo")),
                capture: std::mem::transmute::<*mut c_void, Option<HwCaptureWindowList>>(find(skylight, c"SLSHWCaptureWindowList")),
            }
        }
    })
}

/// Where a window lives, as far as Spaces go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpacePlace {
    /// On a Space that is showing right now (on some display).
    Current,
    /// Only on Spaces that aren't showing.
    Other,
    /// Not on any Space (helper windows, or the lookup isn't available).
    Nowhere,
}

/// Which Spaces is `window_id` on? Returns None if the private call is unavailable.
pub fn space_place(window_id: u32) -> Option<SpacePlace> {
    let api = api();
    let (connection, copy) = (api.main_connection?, api.copy_spaces?);
    let ids = CFArray::from_retained_objects(&[CFNumber::new_i64(window_id as i64)]);
    let count = |mask: i32| -> usize {
        // SAFETY: valid connection and CFArray of CFNumbers; the result is +1 retained or null.
        let out = unsafe { copy(connection(), mask, (&*ids as *const CFArray<CFNumber>).cast()) };
        let Some(out) = std::ptr::NonNull::new(out) else { return 0 };
        // SAFETY: a +1 retained CFArray.
        let out: CFRetained<CFArray> = unsafe { CFRetained::from_raw(out) };
        out.count() as usize
    };
    Some(if count(SPACES_CURRENT) > 0 {
        SpacePlace::Current
    } else if count(SPACES_ALL) > 0 {
        SpacePlace::Other
    } else {
        SpacePlace::Nowhere
    })
}

/// Accessibility handles for an app's windows on every Space. None if the app stopped
/// answering part-way (it is hung, busy or quitting), so the caller can try again later.
///
/// `AXWindows` only lists the current Space. Remote tokens address an app's AX elements by
/// number, so we try the first thousand and keep the ones that are real windows.
/// That is a thousand questions to the app: only ever call this off the main thread.
pub fn all_ax_windows(pid: i32) -> Option<Vec<CFRetained<AXUIElement>>> {
    let Some(create) = api().remote_token else { return Some(Vec::new()) };
    // An answer (even "no such element") comes back in well under a millisecond; one that
    // takes this long hit the Accessibility timeout, and the rest would too.
    let stalled = std::time::Duration::from_secs_f32(crate::ax::TIMEOUT_SECONDS * 0.8);
    let mut token = [0u8; 20];
    token[0..4].copy_from_slice(&pid.to_ne_bytes());
    token[8..12].copy_from_slice(&0x636f_636f_i32.to_ne_bytes()); // "coco"
    let mut out = Vec::new();
    for element_id in 0u64..1000 {
        token[12..20].copy_from_slice(&element_id.to_ne_bytes());
        let data = CFData::from_bytes(&token);
        // SAFETY: a valid 20-byte CFData; the result is +1 retained or null.
        let Some(el) = std::ptr::NonNull::new(unsafe { create(&*data) }) else { continue };
        // SAFETY: a +1 retained AXUIElement.
        let el: CFRetained<AXUIElement> = unsafe { CFRetained::from_raw(el) };
        let asked = std::time::Instant::now();
        let subrole = crate::ax::string(&el, "AXSubrole");
        if asked.elapsed() > stalled {
            return None;
        }
        if matches!(subrole.as_deref(), Some("AXStandardWindow" | "AXDialog")) {
            out.push(el);
        }
    }
    Some(out)
}

/// Bring `window_id` (owned by `pid`) to the front and make it key, switching Space if needed.
/// Returns false if the private calls aren't available.
pub fn bring_forward(pid: i32, window_id: u32) -> bool {
    let api = api();
    let (Some(process_for_pid), Some(set_front), Some(post_event)) = (api.process_for_pid, api.set_front, api.post_event)
    else {
        return false;
    };
    let mut psn = Psn::default();
    // SAFETY: valid out pointer.
    if unsafe { process_for_pid(pid, &mut psn) } != 0 {
        return false;
    }
    // SAFETY: valid PSN and window id.
    unsafe { set_front(&psn, window_id, CPS_USER_GENERATED) };
    // Two synthetic events make the window key (the same record yabai and AltTab send).
    let mut bytes = [0u8; 0xf8];
    bytes[0x04] = 0xf8;
    bytes[0x3a] = 0x10;
    bytes[0x3c..0x40].copy_from_slice(&window_id.to_ne_bytes());
    bytes[0x20..0x30].fill(0xff);
    for kind in [0x01, 0x02] {
        bytes[0x08] = kind;
        // SAFETY: valid PSN and a 0xf8-byte buffer.
        unsafe { post_event(&psn, bytes.as_ptr()) };
    }
    true
}

/// `kCGSCaptureIgnoreGlobalClipShape`: the whole window, even parts covered or off screen.
const CAPTURE_IGNORE_CLIP: u32 = 1 << 11;
/// `kCGSWindowCaptureNominalResolution`: 1 pixel per point; thumbnails don't need Retina.
const CAPTURE_NOMINAL: u32 = 1 << 9;

/// The current image of window `id`, straight from the window server. Needs Screen Recording
/// permission (callers check first). Unlike ScreenCaptureKit this never goes through
/// `replayd`, which is what kept showing macOS's "would like to record" dialog.
pub fn capture_window(id: u32) -> Option<CFRetained<objc2_core_graphics::CGImage>> {
    let api = api();
    let (Some(conn), Some(capture)) = (api.main_connection, api.capture) else { return None };
    // SAFETY: one valid window id; the call returns a +1 CFArray of CGImages, or null.
    let raw = unsafe { capture(conn(), &id, 1, CAPTURE_IGNORE_CLIP | CAPTURE_NOMINAL) };
    let raw = std::ptr::NonNull::new(raw)?;
    // SAFETY: +1 retained array we now own.
    let array: CFRetained<CFArray> = unsafe { CFRetained::from_raw(raw) };
    if array.count() < 1 {
        return None;
    }
    // SAFETY: index 0 exists; the element is a CGImage owned by the array, so retain it.
    let image = unsafe { array.value_at_index(0) } as *mut objc2_core_graphics::CGImage;
    let image = std::ptr::NonNull::new(image)?;
    Some(unsafe { CFRetained::retain(image) })
}
