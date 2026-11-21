# Handoff: where Affiche stands (2026-11-22)

Written for a new Claude Code session (e.g. on the Mac Mini) picking this up.

## Goal
A privacy-first replacement for AltTab (Option-Tab window switching with thumbnails) and DockDoor
(window previews when hovering Dock icons). The founder's reason is privacy: the installed AltTab 11.9.2
bundles Sparkle and Microsoft App Center crash reporting, and DockDoor 1.41.0 bundles Sparkle plus
lyrics/iTunes/Pro-licence lookups. Both have automatic update checks switched on.

## Decisions made
- Written in **Rust** (objc2 crates), because the founder wants to build computer-science skills;
  this was chosen over Swift even though Swift would be shorter.
- **No network code**, ever. Dependencies are limited to Apple-framework bindings.
- **Guided learning:** Claude builds each stage's scaffolding; the founder writes one scoped piece per
  stage against pre-written tests. Don't write the founder's exercise for them.
- One menu-bar app does both jobs (no Dock icon).

## Status
- Stage 1 is done: menu-bar shell with permission status, `cargo run -- --list-windows`, and
  window filtering with 4 tests. Build, clippy (`-D warnings`) and tests all pass.
- Stage 2 is the founder's exercise: `src/hotkey.rs`, the Option-Tab state machine, with 10 `#[ignore]`d tests.
- Not committed yet as of this note.
- The full roadmap is in `LEARNING.md`.

## Notes for the next session
- The pennyworth implementer worker couldn't run `cargo` (non-interactive permission denials), so
  stage 1 was built directly by the supervising session.
- A binary run from a terminal inherits that terminal's Accessibility / Screen Recording permissions.
  Every new Mac needs those permissions granted again.
