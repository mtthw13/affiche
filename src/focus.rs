//! Bring one specific window to the front: un-minimize it or unhide its app if needed, and
//! switch to its Space if it lives on another one.
//!
//! CoreGraphics identifies windows by `CGWindowID`; Accessibility identifies them by
//! `AXUIElement`. `windows::ax_window` maps one to the other, on any Space.

use std::time::{Duration, Instant};

use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_application_services::AXUIElement;

use crate::windows::{self, WindowInfo, WindowState};
use crate::{ax, model, recency, skylight};

/// Focus `w`. Returns at once: the work, which waits on the window's app, happens on the
/// commands thread.
pub fn focus(w: &WindowInfo) {
    recency::touch(w.id);
    let w = w.clone();
    let asked = Instant::now();
    model::run_later(move || {
        let waited = asked.elapsed();
        let mut steps = Vec::new();
        let began = Instant::now();
        focus_now(&w, &mut steps);
        let took = began.elapsed();
        // Only slow ones are logged: a busy app can hold up the Accessibility calls.
        if waited + took > SLOW {
            let steps: Vec<String> = steps.iter().map(|(name, d)| format!("{name} {} ms", d.as_millis())).collect();
            crate::log::line(format!(
                "slow focus of a {} window: waited {} ms behind other commands, then took {} ms ({})",
                w.owner,
                waited.as_millis(),
                took.as_millis(),
                steps.join(", ")
            ));
        }
    });
}

const SLOW: Duration = Duration::from_millis(150);

fn focus_now(w: &WindowInfo, steps: &mut Vec<(&'static str, Duration)>) {
    let mut t = Instant::now();
    let mut step = |name: &'static str, steps: &mut Vec<(&'static str, Duration)>| {
        steps.push((name, t.elapsed()));
        t = Instant::now();
    };
    let running = NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid);
    if w.state == WindowState::Hidden
        && let Some(app) = &running
    {
        app.unhide();
    }
    step("unhide", steps);
    let window = windows::ax_window(w.pid, w.id);
    step("find window", steps);
    if let Some(win) = &window
        && w.state == WindowState::Minimized
    {
        ax::set_bool(win, "AXMinimized", false);
    }
    // The window server call picks the exact window and switches Space if needed; AX then
    // raises it above the app's other windows.
    let forwarded = skylight::bring_forward(w.pid, w.id);
    step("bring forward", steps);
    if let Some(win) = &window {
        ax::set_bool(win, "AXMain", true);
        ax::perform(win, "AXRaise");
    }
    step("raise", steps);
    if !forwarded {
        // SAFETY: creating an AX element for a pid is always allowed; it's just a handle.
        let app = unsafe { AXUIElement::new_application(w.pid) };
        ax::set_bool(&app, "AXFrontmost", true);
        if let Some(running) = running {
            running.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }
}
