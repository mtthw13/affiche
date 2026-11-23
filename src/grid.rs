//! Where the tiles go inside the panel, ↑ ↓ navigation, and the switcher's list of apps.
//! Pure Rust, no macOS calls, so it is fully unit-tested.
//!
//! Frames use a top-left origin with y growing downwards, relative to the panel's content.
//! The panel flips them into AppKit's bottom-left coordinates.

pub const TILE_W: f64 = 230.0;
pub const TILE_H: f64 = 176.0;
pub const GAP: f64 = 8.0;
/// Space between the panel's edge and its contents.
pub const PAD: f64 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    fn center(self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// One frame per window, in list order.
    pub tiles: Vec<Frame>,
    pub width: f64,
    pub height: f64,
}

/// How many tiles fit side by side in `width` (minus `inset` on each side).
fn fit(width: f64, inset: f64) -> usize {
    ((width - 2.0 * inset + GAP) / (TILE_W + GAP)).floor().max(1.0) as usize
}

fn span(n: usize, size: f64) -> f64 {
    n as f64 * size + n.saturating_sub(1) as f64 * GAP
}

/// Total height of `rows` rows of the flat layout.
pub fn rows_height(rows: usize) -> f64 {
    2.0 * PAD + span(rows.max(1), TILE_H)
}

/// A plain grid of `n` tiles no wider than `max_width`.
pub fn flat(n: usize, max_width: f64) -> Layout {
    let cols = n.clamp(1, fit(max_width, PAD));
    let rows = n.div_ceil(cols).max(1);
    let tiles = (0..n)
        .map(|i| Frame {
            x: PAD + (i % cols) as f64 * (TILE_W + GAP),
            y: PAD + (i / cols) as f64 * (TILE_H + GAP),
            w: TILE_W,
            h: TILE_H,
        })
        .collect();
    Layout { tiles, width: 2.0 * PAD + span(cols, TILE_W), height: rows_height(rows) }
}

/// The tile above (`up`) or below tile `i`: the nearest row in that direction, then the tile
/// in it closest horizontally. Stays put at the top or bottom edge.
pub fn vertical_neighbor(tiles: &[Frame], i: usize, up: bool) -> usize {
    let Some(&here) = tiles.get(i) else { return i };
    let (cx, cy) = here.center();
    let dy = |f: &Frame| if up { cy - f.center().1 } else { f.center().1 - cy };
    let Some(row_dy) = tiles.iter().map(dy).filter(|&d| d > 1.0).min_by(f64::total_cmp) else {
        return i;
    };
    tiles
        .iter()
        .enumerate()
        .filter(|(_, f)| (dy(f) - row_dy).abs() <= 1.0)
        .min_by(|(_, a), (_, b)| (a.center().0 - cx).abs().total_cmp(&(b.center().0 - cx).abs()))
        .map_or(i, |(j, _)| j)
}

/// The apps in a window list, in order of their first (most recent) window:
/// (index of that window, how many windows the app has).
pub fn apps<K: PartialEq>(keys: &[K]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        match out.iter_mut().find(|(first, _)| keys[*first] == *k) {
            Some((_, n)) => *n += 1,
            None => out.push((i, 1)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A width that fits exactly `cols` tiles in the flat layout.
    fn width_for(cols: usize) -> f64 {
        2.0 * PAD + span(cols, TILE_W)
    }

    #[test]
    fn flat_wraps_into_rows() {
        let l = flat(7, width_for(3));
        assert_eq!(l.width, width_for(3));
        assert_eq!(l.height, rows_height(3));
        assert_eq!(l.tiles[3], Frame { x: PAD, y: PAD + TILE_H + GAP, w: TILE_W, h: TILE_H });
    }

    #[test]
    fn flat_with_few_windows_is_narrow() {
        assert_eq!(flat(2, 5000.0).width, width_for(2));
    }

    #[test]
    fn up_down_move_by_row_and_stop_at_edges() {
        // 7 tiles in rows of 3:  0 1 2 / 3 4 5 / 6
        let t = flat(7, width_for(3)).tiles;
        assert_eq!(vertical_neighbor(&t, 1, true), 1);
        assert_eq!(vertical_neighbor(&t, 1, false), 4);
        assert_eq!(vertical_neighbor(&t, 4, false), 6);
        assert_eq!(vertical_neighbor(&t, 6, false), 6);
        assert_eq!(vertical_neighbor(&t, 6, true), 3);
    }

    #[test]
    fn apps_in_order_of_first_window() {
        assert_eq!(apps(&[7, 3, 7, 7, 5, 3]), vec![(0, 3), (1, 2), (4, 1)]);
        assert_eq!(apps::<i32>(&[]), Vec::<(usize, usize)>::new());
    }
}
