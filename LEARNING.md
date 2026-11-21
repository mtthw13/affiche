# Learning path

Affiche is built in stages. Each stage leaves a working app, plus one piece **you** write, with tests
that check it. Do the stages in order.

## How to run

```bash
cargo run -- --list-windows   # print every real window, then exit
cargo run                     # start the menu-bar app (◧ in the menu bar; Quit with ⌘Q from its menu)
cargo test                    # run the tests (your exercise tests are #[ignore]d until you start)
```

A binary started from a terminal **inherits that terminal's permissions**. If `--list-windows` shows
blank titles, grant Screen Recording to your terminal app (System Settings → Privacy & Security).
Stage 8 packages Affiche as its own `.app` so it gets its own permissions.

## Roadmap

| # | Stage | Concepts you'll learn | macOS APIs | Crate | Who writes it |
|---|---|---|---|---|---|
| 1 | Menu-bar shell + window listing ✅ | FFI basics, `unsafe` and safety comments, `CFRetained` / `Retained` ownership, pure-core / impure-edge design | `NSApplication`, `NSStatusItem`, `CGWindowListCopyWindowInfo` | `objc2-app-kit`, `objc2-core-graphics` | Done |
| 2 | Option-Tab state machine | Enums as states, `match`, modular arithmetic, test-driven development | none (pure Rust) | — | **You** (`src/hotkey.rs`) |
| 3 | Global hotkey + switcher panel | C callbacks, raw pointers into Rust, run loops, borderless `NSPanel` | `CGEventTapCreate`, `NSPanel`, `NSRunningApplication.icon` | `objc2-core-graphics`, `objc2-app-kit` | I set it up; you wire in your state machine |
| 4 | Window thumbnails | async callbacks, `Send`/`Sync`, hopping back to the main thread, caching | `SCScreenshotManager`, `SCShareableContent` | `objc2-screen-capture-kit`, `block2` | Shared |
| 5 | Focusing the chosen window | Accessibility trees, private symbols via `extern "C"`, error enums | `AXUIElementCreateApplication`, `kAXRaiseAction`, `_AXUIElementGetWindow` | `objc2-application-services` | You |
| 6 | Dock hover detection | Observer pattern, callbacks with context pointers, debouncing | Dock's `AXList` / `AXDockItem`, `AXObserver` | `objc2-application-services` | Shared |
| 7 | Dock preview panel | Layout maths, positioning relative to the Dock edge, reusing stage 3–5 pieces | `NSPanel`, `NSScreen.visibleFrame` | `objc2-app-kit` | You |
| 8 | Packaging | Bundles, `Info.plist`, local ad-hoc code signing, why signing is what makes permissions stick | `codesign`, `LSUIElement` | — | Shared |

## What stage 1 teaches (read the code in this order)

1. `src/windows.rs`: how CoreFoundation's untyped arrays and dictionaries become a typed Rust struct.
   Look at every `// SAFETY:` comment: each explains why that `unsafe` block is actually sound.
   `keep_window` is pure and tested; `list_windows` is the thin, untested OS edge.
2. `src/permissions.rs`: the difference between *checking* a permission (silent) and *requesting* it
   (shows a dialog).
3. `src/app.rs`: `define_class!` creates an Objective-C class from Rust so AppKit can call it back
   (target–action). `MainThreadMarker` is a zero-sized "proof" that you're on the main thread. The
   compiler won't let you create UI objects without it.

## Stage 2 exercise: the Option-Tab state machine

Open `src/hotkey.rs`. The top of the file lists the required behaviours and hints. Then:

1. Remove `#[ignore = "stage 2 exercise"]` from the first test.
2. `cargo test hotkey`. It fails (the function is `todo!()`).
3. Write just enough to make it pass. Move to the next test.
4. You're done when all 10 pass and `cargo clippy --all-targets -- -D warnings` is clean.

Things to think about while you work:
- Why is `SwitcherState` a struct holding an enum, not just the enum?
- What should happen if the window count changes while the switcher is open? (No test for this yet.
  Write one.)
- Why is it useful that this file never touches macOS?

When it passes, ask me for stage 3 and I'll wire the real keyboard into your state machine.
