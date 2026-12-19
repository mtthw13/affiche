# Affiche

A small macOS menu-bar app for switching, previewing and arranging windows.

- **Option-Tab window switcher:** hold ⌥ and press Tab to get a panel of window thumbnails from
  every Space, most recently used first; minimized windows and hidden apps' windows come last, dimmed.
  Tab or → moves forward, Shift-Tab or ← back, ↑ ↓ move a row; releasing ⌥ or pressing Return
  switches, Esc cancels. You can also click a tile. Hold Option and tap the backtick key (⌥\`, below Esc on a US keyboard)
  for a compact view of the front app’s windows. Add Shift to cycle backwards.
- **Dock previews:** rest the pointer on a Dock icon to see that app's windows; click one to focus it.
  Move diagonally to a preview even when Dock magnification is on.
- **Tidy Folder:** turn it on in Settings, then hover over a Dock folder. Sort by name or date,
  reverse the order, show hidden items, open a file or drag it into another app. The list
  shows the first 100 items in the chosen order. Click the folder name to open it in Finder.
  If macOS blocks a folder, click **Allow access…** and select it, then hover again.
  If access is still blocked, use **Files & Folders…** to enable the folder for Affiche.
- **Closing and quitting:** the selected tile has a × to close that window. The switcher lists its
  apps on the right, in order of use, each with a window count and a quit button; clicking an app
  selects its most recent window. While switching, W closes the selected window and Q quits its
  app. The Dock preview has a Quit button above its tiles.
- **Settings** (◧ → Settings…, ⌘,): show close and quit buttons, quit an app when you close its
  last window from Affiche, Open at Login.
- **Window snapping:** ⌃⌥← and ⌃⌥→ put the focused window in the left or right half of its screen;
  press again for a wide (80%) layout on that side. ⌃⌥↩ maximizes. Dragging a window to the left,
  right or top edge of a screen shows where it will land and snaps it on release.
- **Overlapping pair:** ⌃⌥O gives the front window and the one you used before it 80% of the screen
  each, from opposite edges. They overlap in the middle and each keeps a strip the other never
  covers, so one click switches between them.

It replaces AltTab and DockDoor, and the parts of Rectangle listed above.

## Mac mini recordings

These clips show Affiche with real TextEdit and Preview windows on a Mac mini.
The recording build limited the switcher to sample documents and used a sample folder for Tidy Folder.

[Open the interactive gallery](https://matthewliew.dev/?demo=mac-mini#affiche) to play one demo at a time or download the GIFs.

| All windows | Current app |
|---|---|
| ![Option and Tab cycle through four windows in TextEdit and Preview](docs/media/switcher.gif?v=macmini2) | ![Option and backtick cycle between two TextEdit documents](docs/media/current-app.gif?v=macmini2) |
| **Dock previews** | **Tidy Folder** |
| ![Select another Preview window from its Dock thumbnails](docs/media/dock-previews.gif?v=macmini2) | ![Tidy Folder sorts sample files by name and reverses the order](docs/media/tidy-folder.gif?v=18e9820d82ec) |

**Window snapping**

![Control, Option and Left snap a window to half width and then to 80%](docs/media/snapping.gif?v=macmini2)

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

## Versions

The version lives in `Cargo.toml`; [CHANGELOG.md](CHANGELOG.md) lists what changed in each one.
About Affiche shows the version and the exact build.

## Known limits

- The shortcuts, tile size and theme are fixed.
- Closing presses the window's own close button, so apps still ask about unsaved changes. The
  tile disappears straight away; a window that stays open comes back after a few seconds.
- Windows on other Spaces are found through private window-server calls (the same ones AltTab
  uses); if a future macOS removes them, Affiche falls back to the current Space.

## Code map

| File | What it does |
|---|---|
| `src/hotkey.rs` | Option-Tab state machine (pure Rust, unit-tested) |
| `src/eventtap.rs` | System-wide key tap that feeds the state machine |
| `src/windows.rs` | Lists real windows on every Space, incl. minimized and hidden |
| `src/model.rs` | Keeps the window list ready in the background, so panels open from memory |
| `src/skylight.rs` | Private window-server calls: Spaces, other-Space windows, focusing |
| `src/recency.rs` | Most-recently-used window order |
| `src/thumbs.rs` | Window thumbnails via ScreenCaptureKit, cached |
| `src/ui.rs` | The floating panel of tiles (plus the app list or Quit bar), shared by both features |
| `src/grid.rs` | Tile layout, ↑ ↓ navigation, the switcher's app list (pure, unit-tested) |
| `src/closing.rs` | Closes windows (via their close button) and quits apps |
| `src/settings.rs` | Stored settings and the Settings window |
| `src/layout.rs` | Snapping maths: halves, wide, edge zones (pure, unit-tested) |
| `src/snap.rs` | Moves windows for the snapping shortcuts and edge drags |
| `src/dock.rs` | Detects the hovered Dock icon via Accessibility |
| `src/focus.rs` | Raises and focuses a chosen window |
| `src/controller.rs` | Wires inputs to the panels |
| `src/app.rs` | Menu-bar item and menu, About panel |
| `src/login.rs` | Open at Login (SMAppService) |
| `src/log.rs` | Log file (`~/Library/Logs/Affiche.log`): panics, a switched-off key tap, slow listings |

```bash
cargo run -- --list-windows   # print every real window, then exit
cargo test
cargo clippy --all-targets -- -D warnings
```

## License

GPL-3.0. See [LICENSE](LICENSE).
