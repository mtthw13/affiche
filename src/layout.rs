//! Window layout maths. Pure Rust, no macOS calls, so it is fully unit-tested.
//!
//! All rectangles are in Accessibility coordinates: global points, origin at the top-left of
//! the primary screen, y growing downwards.
//!
//! Layouts:
//!   - Halves: the left or right half of the screen.
//!   - Wide: `WIDE` (80%) of the screen, anchored to the left or right edge. Two wide windows on
//!     opposite sides overlap in the middle, and each keeps a strip the other doesn't cover, so
//!     one click on the strip brings that window forward.
//!   - Maximize: the whole usable screen.

/// Share of the screen width a wide window takes.
pub const WIDE: f64 = 0.8;
/// How close (in points) the pointer must be to a screen edge to snap a dragged window.
pub const EDGE: f64 = 6.0;
/// Frames this close (in points) count as the same; some apps resize in steps.
const TOLERANCE: f64 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn center(self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    LeftHalf,
    RightHalf,
    LeftWide,
    RightWide,
    Maximize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The frame a layout gives a window on a screen whose usable area is `visible`.
pub fn frame(layout: Layout, visible: Rect) -> Rect {
    let Rect { x, y, w, h } = visible;
    let half = (w / 2.0).floor();
    let wide = (w * WIDE).floor();
    match layout {
        Layout::LeftHalf => Rect { x, y, w: half, h },
        Layout::RightHalf => Rect { x: x + half, y, w: w - half, h },
        Layout::LeftWide => Rect { x, y, w: wide, h },
        Layout::RightWide => Rect { x: x + w - wide, y, w: wide, h },
        Layout::Maximize => visible,
    }
}

pub fn close(a: Rect, b: Rect) -> bool {
    (a.x - b.x).abs() <= TOLERANCE
        && (a.y - b.y).abs() <= TOLERANCE
        && (a.w - b.w).abs() <= TOLERANCE
        && (a.h - b.h).abs() <= TOLERANCE
}

/// The layout a snap-left or snap-right shortcut gives: the half, or, if the window is already
/// in that half, the wide layout on the same side. Pressing again goes back to the half.
pub fn step(side: Side, current: Rect, visible: Rect) -> Layout {
    let (half, wide) = match side {
        Side::Left => (Layout::LeftHalf, Layout::LeftWide),
        Side::Right => (Layout::RightHalf, Layout::RightWide),
    };
    if close(current, frame(half, visible)) { wide } else { half }
}

/// Layouts for an overlapping pair: (front window, the window behind it). The front window
/// keeps the side it is already nearer to.
pub fn pair(front: Rect, visible: Rect) -> (Layout, Layout) {
    if front.center().0 > visible.center().0 {
        (Layout::RightWide, Layout::LeftWide)
    } else {
        (Layout::LeftWide, Layout::RightWide)
    }
}

/// Where a window dragged to (x, y) should snap: left edge → left half, right edge → right
/// half, top edge → maximize. `screen` is the whole screen the pointer is on.
pub fn edge_zone(x: f64, y: f64, screen: Rect) -> Option<Layout> {
    if !screen.contains(x, y) {
        None
    } else if x < screen.x + EDGE {
        Some(Layout::LeftHalf)
    } else if x >= screen.x + screen.w - EDGE {
        Some(Layout::RightHalf)
    } else if y < screen.y + EDGE {
        Some(Layout::Maximize)
    } else {
        None
    }
}

/// Is a window being moved (not resized, not left alone) between two readings of its frame?
pub fn moved(before: Rect, now: Rect) -> bool {
    let same_size = (before.w - now.w).abs() < 1.0 && (before.h - now.h).abs() < 1.0;
    let shifted = (before.x - now.x).abs() >= 1.0 || (before.y - now.y).abs() >= 1.0;
    same_size && shifted
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0.0, y: 0.0, w: 1728.0, h: 1117.0 };
    /// Below a 38-point menu bar, above a 70-point Dock.
    const VISIBLE: Rect = Rect { x: 0.0, y: 38.0, w: 1728.0, h: 1009.0 };

    #[test]
    fn halves_tile_the_screen_exactly() {
        let l = frame(Layout::LeftHalf, VISIBLE);
        let r = frame(Layout::RightHalf, VISIBLE);
        assert_eq!(l, Rect { x: 0.0, y: 38.0, w: 864.0, h: 1009.0 });
        assert_eq!(r, Rect { x: 864.0, y: 38.0, w: 864.0, h: 1009.0 });
    }

    #[test]
    fn halves_of_an_odd_width_leave_no_gap() {
        let v = Rect { x: 0.0, y: 0.0, w: 1001.0, h: 600.0 };
        let l = frame(Layout::LeftHalf, v);
        let r = frame(Layout::RightHalf, v);
        assert_eq!(l.x + l.w, r.x);
        assert_eq!(r.x + r.w, 1001.0);
    }

    #[test]
    fn wide_windows_overlap_and_each_keeps_a_strip() {
        let l = frame(Layout::LeftWide, VISIBLE);
        let r = frame(Layout::RightWide, VISIBLE);
        assert_eq!(l.w, 1382.0);
        assert_eq!(r.w, 1382.0);
        assert_eq!(l.x, 0.0);
        assert_eq!(r.x + r.w, 1728.0);
        // The strip of each window the other never covers.
        assert_eq!(r.x - l.x, 346.0);
        assert_eq!((r.x + r.w) - (l.x + l.w), 346.0);
        assert!(r.x < l.x + l.w, "they overlap in the middle");
    }

    #[test]
    fn layouts_respect_a_second_screen_offset() {
        let v = Rect { x: 1728.0, y: -200.0, w: 2560.0, h: 1415.0 };
        assert_eq!(frame(Layout::RightHalf, v), Rect { x: 3008.0, y: -200.0, w: 1280.0, h: 1415.0 });
        assert_eq!(frame(Layout::Maximize, v), v);
    }

    #[test]
    fn repeated_shortcut_alternates_half_and_wide() {
        let anywhere = Rect { x: 300.0, y: 200.0, w: 800.0, h: 600.0 };
        assert_eq!(step(Side::Left, anywhere, VISIBLE), Layout::LeftHalf);
        let half = frame(Layout::LeftHalf, VISIBLE);
        assert_eq!(step(Side::Left, half, VISIBLE), Layout::LeftWide);
        let wide = frame(Layout::LeftWide, VISIBLE);
        assert_eq!(step(Side::Left, wide, VISIBLE), Layout::LeftHalf);
        // The other side always starts from its half.
        assert_eq!(step(Side::Right, half, VISIBLE), Layout::RightHalf);
        assert_eq!(step(Side::Right, frame(Layout::RightHalf, VISIBLE), VISIBLE), Layout::RightWide);
    }

    #[test]
    fn step_tolerates_apps_that_resize_in_steps() {
        let mut nearly = frame(Layout::LeftHalf, VISIBLE);
        nearly.w -= 9.0;
        nearly.h -= 12.0;
        assert_eq!(step(Side::Left, nearly, VISIBLE), Layout::LeftWide);
    }

    #[test]
    fn pair_keeps_the_front_window_on_its_side() {
        let on_left = Rect { x: 50.0, y: 100.0, w: 700.0, h: 500.0 };
        let on_right = Rect { x: 1000.0, y: 100.0, w: 700.0, h: 500.0 };
        assert_eq!(pair(on_left, VISIBLE), (Layout::LeftWide, Layout::RightWide));
        assert_eq!(pair(on_right, VISIBLE), (Layout::RightWide, Layout::LeftWide));
    }

    #[test]
    fn edge_zones() {
        assert_eq!(edge_zone(2.0, 500.0, SCREEN), Some(Layout::LeftHalf));
        assert_eq!(edge_zone(1726.0, 500.0, SCREEN), Some(Layout::RightHalf));
        assert_eq!(edge_zone(800.0, 1.0, SCREEN), Some(Layout::Maximize));
        // Corners go to the side.
        assert_eq!(edge_zone(0.0, 0.0, SCREEN), Some(Layout::LeftHalf));
        assert_eq!(edge_zone(800.0, 500.0, SCREEN), None);
        assert_eq!(edge_zone(800.0, 1116.0, SCREEN), None, "the bottom edge does nothing");
        assert_eq!(edge_zone(-5.0, 500.0, SCREEN), None, "off this screen");
    }

    #[test]
    fn moved_means_same_size_new_place() {
        let a = Rect { x: 100.0, y: 100.0, w: 800.0, h: 600.0 };
        assert!(moved(a, Rect { x: 140.0, ..a }));
        assert!(!moved(a, a));
        assert!(!moved(a, Rect { x: 140.0, w: 760.0, ..a }), "resizing from the left edge");
    }
}
