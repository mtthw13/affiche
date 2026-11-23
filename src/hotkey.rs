//! The Option-Tab state machine. Pure Rust, no macOS calls, so it is fully unit-tested.
//!
//! `eventtap.rs` turns real key presses into `KeyEvent`s and feeds them here; the returned
//! `Action` tells the controller what to do with the switcher panel.
//!
//! Behaviour:
//!   - Option on its own does nothing.
//!   - Option held + Tab opens the switcher with the SECOND window selected (index 1),
//!     because the first is the one you're already in. With one window, select 0.
//!   - Option held + ` opens it the same way; the controller lists only the front app's windows.
//!   - Each further Tab (or `) moves forward; Shift-Tab (Shift-`) moves back. Both wrap around.
//!   - Left/Right move one tile and wrap; Up/Down move one row and stop at the edges.
//!   - Return focuses the selection straight away.
//!   - Releasing Option while showing → `Activate(index)` and back to Idle.
//!   - Escape while showing → `Cancel` and back to Idle (nothing is focused).
//!   - Tab without Option held does nothing (it's a normal Tab for the focused app).
//!   - With zero windows, Option+Tab does nothing.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    OptionDown,
    OptionUp,
    Tab,
    ShiftTab,
    /// The key above Tab (`), for the front app's windows.
    Grave,
    ShiftGrave,
    Left,
    Right,
    Up,
    Down,
    Return,
    Escape,
}

impl KeyEvent {
    /// Keys that open the switcher when Option is held.
    pub fn opens(self) -> bool {
        matches!(self, KeyEvent::Tab | KeyEvent::ShiftTab | KeyEvent::Grave | KeyEvent::ShiftGrave)
    }

    /// Opens the front-app-only switcher.
    pub fn is_grave(self) -> bool {
        matches!(self, KeyEvent::Grave | KeyEvent::ShiftGrave)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Showing { index: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Nothing for the UI to do.
    None,
    /// Show (or move the highlight in) the switcher panel.
    Highlight(usize),
    /// Hide the panel and focus this window.
    Activate(usize),
    /// Hide the panel without changing focus.
    Cancel,
}

pub struct SwitcherState {
    pub state: State,
    /// Whether Option is currently held down.
    pub option_held: bool,
}

impl SwitcherState {
    pub fn new() -> Self {
        SwitcherState { state: State::Idle, option_held: false }
    }

    /// Close the switcher without an action (e.g. after a mouse click picked a window).
    pub fn reset(&mut self) {
        self.state = State::Idle;
    }

    /// Move the selection to `index` (the pointer hovered a tile) if the switcher is open.
    pub fn select(&mut self, index: usize) {
        if let State::Showing { .. } = self.state {
            self.state = State::Showing { index };
        }
    }

    /// Feed one key event in; get back what the UI should do. `cols` is the number of tiles
    /// per row in the panel (for Up/Down).
    pub fn on_event(&mut self, ev: KeyEvent, window_count: usize, cols: usize) -> Action {
        use KeyEvent::*;
        match (self.state, ev) {
            (_, OptionDown) => {
                self.option_held = true;
                Action::None
            }
            (State::Showing { index }, OptionUp) => {
                self.option_held = false;
                self.state = State::Idle;
                Action::Activate(index)
            }
            (State::Idle, OptionUp) => {
                self.option_held = false;
                Action::None
            }
            (State::Idle, Tab | ShiftTab | Grave | ShiftGrave) => {
                if !self.option_held || window_count == 0 {
                    return Action::None;
                }
                let index = if window_count > 1 { 1 } else { 0 };
                self.state = State::Showing { index };
                Action::Highlight(index)
            }
            (State::Showing { index }, Tab | ShiftTab | Grave | ShiftGrave | Left | Right | Up | Down) => {
                if window_count == 0 {
                    self.state = State::Idle;
                    return Action::Cancel;
                }
                let n = window_count;
                let cols = cols.max(1);
                let index = index.min(n - 1);
                let index = match ev {
                    Tab | Grave | Right => (index + 1) % n,
                    ShiftTab | ShiftGrave | Left => (index + n - 1) % n,
                    Up => index.checked_sub(cols).unwrap_or(index),
                    // Down from a full row onto a shorter last row lands on its last tile.
                    _ if index / cols < (n - 1) / cols => (index + cols).min(n - 1),
                    _ => index,
                };
                self.state = State::Showing { index };
                Action::Highlight(index)
            }
            (State::Showing { index }, Return) => {
                self.state = State::Idle;
                Action::Activate(index.min(window_count.saturating_sub(1)))
            }
            (State::Showing { .. }, Escape) => {
                self.state = State::Idle;
                Action::Cancel
            }
            (State::Idle, Left | Right | Up | Down | Return | Escape) => Action::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyEvent::*;

    fn feed(s: &mut SwitcherState, events: &[KeyEvent], n: usize) -> Action {
        let mut last = Action::None;
        for &e in events {
            last = s.on_event(e, n, n);
        }
        last
    }

    #[test]
    fn option_alone_does_nothing() {
        let mut s = SwitcherState::new();
        assert_eq!(s.on_event(OptionDown, 3, 3), Action::None);
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    fn option_tab_selects_second_window() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab], 3), Action::Highlight(1));
        assert_eq!(s.state, State::Showing { index: 1 });
    }

    #[test]
    fn single_window_selects_it() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab], 1), Action::Highlight(0));
    }

    #[test]
    fn tab_moves_forward_and_wraps() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Tab], 3), Action::Highlight(2));
        assert_eq!(s.on_event(Tab, 3, 3), Action::Highlight(0));
    }

    #[test]
    fn shift_tab_moves_back_and_wraps() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, ShiftTab], 3), Action::Highlight(0));
        assert_eq!(s.on_event(ShiftTab, 3, 3), Action::Highlight(2));
    }

    #[test]
    fn releasing_option_activates() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Tab, OptionUp], 3), Action::Activate(2));
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    fn escape_cancels() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Escape], 3), Action::Cancel);
        assert_eq!(s.state, State::Idle);
        // Releasing Option afterwards must not activate anything.
        assert_eq!(s.on_event(OptionUp, 3, 3), Action::None);
    }

    #[test]
    fn tab_without_option_is_ignored() {
        let mut s = SwitcherState::new();
        assert_eq!(s.on_event(Tab, 3, 3), Action::None);
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    fn no_windows_no_switcher() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab], 0), Action::None);
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    fn window_count_shrinking_while_open_stays_in_range() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Tab], 5), Action::Highlight(2));
        assert_eq!(s.on_event(Tab, 2, 2), Action::Highlight(0));
    }

    #[test]
    fn shift_held_while_showing_keeps_switcher_open() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, OptionDown], 3), Action::None);
        assert_eq!(s.state, State::Showing { index: 1 });
    }

    #[test]
    fn grave_opens_and_moves_like_tab() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Grave], 3), Action::Highlight(1));
        assert_eq!(s.on_event(Grave, 3, 3), Action::Highlight(2));
        assert_eq!(s.on_event(ShiftGrave, 3, 3), Action::Highlight(1));
    }

    #[test]
    fn left_right_wrap() {
        let mut s = SwitcherState::new();
        feed(&mut s, &[OptionDown, Tab], 3);
        assert_eq!(s.on_event(Right, 3, 3), Action::Highlight(2));
        assert_eq!(s.on_event(Right, 3, 3), Action::Highlight(0));
        assert_eq!(s.on_event(Left, 3, 3), Action::Highlight(2));
    }

    #[test]
    fn up_down_move_by_row_and_stop_at_edges() {
        // 7 windows in rows of 3:  0 1 2 / 3 4 5 / 6
        let mut s = SwitcherState::new();
        feed(&mut s, &[OptionDown, Tab], 7); // index 1
        assert_eq!(s.on_event(Up, 7, 3), Action::Highlight(1));
        assert_eq!(s.on_event(Down, 7, 3), Action::Highlight(4));
        assert_eq!(s.on_event(Down, 7, 3), Action::Highlight(6));
        assert_eq!(s.on_event(Down, 7, 3), Action::Highlight(6));
        assert_eq!(s.on_event(Up, 7, 3), Action::Highlight(3));
    }

    #[test]
    fn return_activates_and_release_then_does_nothing() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Tab, Return], 3), Action::Activate(2));
        assert_eq!(s.state, State::Idle);
        assert_eq!(s.on_event(OptionUp, 3, 3), Action::None);
    }

    #[test]
    fn arrows_and_return_do_nothing_when_closed() {
        let mut s = SwitcherState::new();
        for ev in [Left, Right, Up, Down, Return] {
            assert_eq!(feed(&mut s, &[OptionDown, ev], 3), Action::None);
        }
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    fn can_switch_twice_in_a_row() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, OptionUp], 3), Action::Activate(1));
        assert_eq!(feed(&mut s, &[OptionDown, Tab, OptionUp], 3), Action::Activate(1));
    }
}
