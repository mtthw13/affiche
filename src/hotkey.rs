//! STAGE 2 EXERCISE — the Option-Tab state machine. You write this one.
//!
//! This file is deliberately pure Rust: no macOS calls. In stage 3 a CGEventTap will turn
//! real key presses into `KeyEvent`s and feed them here; whatever `Action` you return
//! decides what the UI does. Getting the logic right in isolation first is the point.
//!
//! How to work on it:
//!   1. Remove `#[ignore]` from one test at a time (start at the top).
//!   2. `cargo test hotkey` — watch it fail.
//!   3. Replace the `todo!()` below until it passes. Repeat.
//!
//! Behaviour to implement (each one has a test below):
//!   - Option on its own does nothing.
//!   - Option held + Tab opens the switcher with the SECOND window selected (index 1),
//!     because the first window is the one you're already in. With one window, select 0.
//!   - Each further Tab moves forward; Shift-Tab moves back. Both wrap around.
//!   - Releasing Option while showing → `Activate(index)` and back to Idle.
//!   - Escape while showing → `Cancel` and back to Idle (nothing is focused).
//!   - Tab without Option held does nothing (that's a normal Tab for the focused app).
//!   - With zero windows, Option+Tab does nothing.
//!
//! Hints (not solutions):
//!   - You need to remember whether Option is currently held *as well as* the state enum.
//!     Where should that bool live?
//!   - Wrapping backwards: `(i + n - 1) % n` avoids underflow on `usize`. Why does `i - 1` panic?
//!   - `match (&self.state, ev)` on a tuple keeps the cases readable.
//!   - `#[derive(PartialEq, Debug)]` on enums is what lets `assert_eq!` compare them.

#![allow(dead_code)] // Wired into the app in stage 3.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    OptionDown,
    OptionUp,
    Tab,
    ShiftTab,
    Escape,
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
    // TODO(you): what else do you need to remember between events?
}

impl SwitcherState {
    pub fn new() -> Self {
        SwitcherState { state: State::Idle }
    }

    /// Feed one key event in; get back what the UI should do.
    pub fn on_event(&mut self, ev: KeyEvent, window_count: usize) -> Action {
        let _ = (ev, window_count);
        todo!("stage 2: implement the Option-Tab state machine")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyEvent::*;

    fn feed(s: &mut SwitcherState, events: &[KeyEvent], n: usize) -> Action {
        let mut last = Action::None;
        for &e in events {
            last = s.on_event(e, n);
        }
        last
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn option_alone_does_nothing() {
        let mut s = SwitcherState::new();
        assert_eq!(s.on_event(OptionDown, 3), Action::None);
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn option_tab_selects_second_window() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab], 3), Action::Highlight(1));
        assert_eq!(s.state, State::Showing { index: 1 });
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn single_window_selects_it() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab], 1), Action::Highlight(0));
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn tab_moves_forward_and_wraps() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Tab], 3), Action::Highlight(2));
        assert_eq!(s.on_event(Tab, 3), Action::Highlight(0));
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn shift_tab_moves_back_and_wraps() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, ShiftTab], 3), Action::Highlight(0));
        assert_eq!(s.on_event(ShiftTab, 3), Action::Highlight(2));
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn releasing_option_activates() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Tab, OptionUp], 3), Action::Activate(2));
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn escape_cancels() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, Escape], 3), Action::Cancel);
        assert_eq!(s.state, State::Idle);
        // Releasing Option afterwards must not activate anything.
        assert_eq!(s.on_event(OptionUp, 3), Action::None);
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn tab_without_option_is_ignored() {
        let mut s = SwitcherState::new();
        assert_eq!(s.on_event(Tab, 3), Action::None);
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn no_windows_no_switcher() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab], 0), Action::None);
        assert_eq!(s.state, State::Idle);
    }

    #[test]
    #[ignore = "stage 2 exercise"]
    fn can_switch_twice_in_a_row() {
        let mut s = SwitcherState::new();
        assert_eq!(feed(&mut s, &[OptionDown, Tab, OptionUp], 3), Action::Activate(1));
        assert_eq!(feed(&mut s, &[OptionDown, Tab, OptionUp], 3), Action::Activate(1));
    }
}
