# Handoff: where Affiche stands (2026-11-22)

## Goal
A privacy-first replacement for AltTab (Option-Tab switching with thumbnails) and DockDoor
(window previews when hovering Dock icons). No network code, ever; dependencies are Apple-framework
bindings only. Written in Rust (objc2 crates).

## Decisions
- The user does not write code; Claude builds everything. (The earlier guided-learning plan was dropped.)
- One menu-bar app does both jobs (no Dock icon).

## Status
- Both features are implemented. Build, clippy (`-D warnings`) and 21 tests pass.
- Not yet checked by eye: needs Device Control and Data Access (Accessibility) + Screen & System Audio Recording granted to `/Applications/Affiche.app`
  on the Mac Mini, then real use of Option-Tab and Dock hovering.
- Limits: current Space only, no minimised windows, no settings.

## Notes
- cargo lives in `~/.cargo/bin`, which isn't on the default PATH of agent shells.
- `scripts/make-app.sh` builds, ad-hoc signs and installs the app. It signs with the local "Affiche Local Signing" certificate (scripts/setup-signing.sh), so permissions survive rebuilds.
