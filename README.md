# Affiche

A small macOS menu-bar app, written in Rust, that does two jobs: Option-Tab window switching
with thumbnails, and window previews when you hover over a Dock icon. It replaces AltTab and DockDoor.

**Privacy stance:** Affiche contains no network code: no auto-updater, crash reporter, telemetry or
web lookups. Every dependency is an `objc2-*` binding to Apple's own frameworks. You build it yourself.

It needs two macOS permissions. No app that does this job can avoid them:

| Permission | Why |
|---|---|
| Accessibility | To focus other apps' windows and to see which Dock icon the pointer is over |
| Screen Recording | To read window titles and capture window thumbnails |

Status: stage 1 of 8 (the menu-bar shell and window listing). The roadmap is in [LEARNING.md](LEARNING.md).
