# Affiche

A small macOS menu-bar app, written in Rust, that does two jobs:

- **Option-Tab window switcher:** hold ⌥ and press Tab to get a panel of window thumbnails.
  Tab moves forward, Shift-Tab back, releasing ⌥ switches, Esc cancels. You can also click a tile.
- **Dock previews:** rest the pointer on a Dock icon to see that app's windows; click one to focus it.

It replaces AltTab and DockDoor.

**Privacy stance:** Affiche contains no network code: no auto-updater, crash reporter, telemetry or
web lookups. Every dependency is an `objc2-*` binding to Apple's own frameworks. You build it yourself.

## Install

```bash
./scripts/setup-signing.sh   # once: stable signature so permissions survive rebuilds
./scripts/make-app.sh
open /Applications/Affiche.app
```

Then click ◧ in the menu bar → **Request permissions…**, and tick Affiche under System Settings →
Privacy & Security → **Device Control and Data Access** (formerly Accessibility) and **Screen & System Audio Recording**. Quit and reopen Affiche after granting
that one. You only need to do this once.

| Permission | Why |
|---|---|
| Device Control and Data Access (Accessibility) | To see Option-Tab key presses, to see which Dock icon the pointer is over, and to focus windows |
| Screen & System Audio Recording | To read window titles and capture window thumbnails |

## Known limits

- Shows windows on the current Space only; minimised windows are not listed.
- No settings yet (shortcut, tile size and theme are fixed).

## Code map

| File | What it does |
|---|---|
| `src/hotkey.rs` | Option-Tab state machine (pure Rust, unit-tested) |
| `src/eventtap.rs` | System-wide key tap that feeds the state machine |
| `src/windows.rs` | Lists real windows, front to back |
| `src/thumbs.rs` | Window thumbnails via ScreenCaptureKit, cached |
| `src/ui.rs` | The floating panel of tiles, shared by both features |
| `src/dock.rs` | Detects the hovered Dock icon via Accessibility |
| `src/focus.rs` | Raises and focuses a chosen window |
| `src/controller.rs` | Wires inputs to the panels |
| `src/app.rs` | Menu-bar item and menu |

```bash
cargo run -- --list-windows   # print every real window, then exit
cargo test
cargo clippy --all-targets -- -D warnings
```
