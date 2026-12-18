# Changelog

What changed in each version of Affiche, newest first. Versions before 0.4.0 were not tagged.

## Unreleased

- Dock previews stay open as you move toward a window, even when the Dock changes size.
- Option and backtick show just the front app’s windows without the app list. Adding Shift
  starts at the last window for both this shortcut and Option-Tab.
- Turn on Tidy Folder in Settings to browse a Dock folder, sort its files, show hidden items,
  open files or drag them into another app.

## 0.4.0 — 2026-11-24

- Option-Tab keeps working while Secure Keyboard Entry is on (a password field, Terminal's menu
  option, or the lock screen leaving it stuck). The arrows, Return, Escape, W and Q work inside
  the switcher in that state too, and the menu says when it is on.
- The switcher and Dock previews open from a window list kept ready in the background, so a
  busy or frozen app can no longer hold up the keyboard.
- The first Option-Tab after launch is as quick as later ones: app icons are loaded once and
  thumbnails are fetched at launch.
- Option-Tab pressed in the first moments after launch opens as soon as the window list is ready.
- A small log, `~/Library/Logs/Affiche.log`, records start-up, missing permissions and anything
  that stops the keyboard shortcuts from working.
- About and the log show the version and the exact build.

## 0.3.0 — 2026-11-23

- Close windows (W) and quit apps (Q) from the switcher and from Dock previews.
- Window snapping: ⌃⌥← ⌃⌥→ ⌃⌥↩ ⌃⌥O, and dragging a window to a screen edge.
- The switcher shows windows from every Space, plus minimized and hidden ones.
- Open at Login.
- Windows are ordered by most recent use.
- Licensed under GPL-3.0.

## 0.1.0 — 2026-11-22

- Option-Tab switcher with thumbnails; Option-` for the front app's windows.
- Window previews when hovering a Dock icon.
- Menu-bar app with permission status; signed so permissions survive updates.
