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
- Rule since 2026-11-24: the main thread never waits on another app. The window list is read on a
  worker thread (`src/model.rs`) and panels open from the last published copy; focusing and
  closing run on a second thread. Accessibility calls time out after 0.3 s process-wide.
- If Option-Tab misbehaves, read `~/Library/Logs/Affiche.log` first.
- Secure Keyboard Entry (a password field, Terminal's menu option, or `loginwindow` stuck after the
  lock screen) hides all key presses from the key tap. `src/carbonkeys.rs` registers Option-Tab and
  Option-` as system hotkeys, and the switcher's own keys while it is open, so it keeps working.
  Found on the MacBook Pro on 2026-11-24; the log says when Secure Keyboard Entry is on.
- `open -n -a Affiche --args --press-option-tab 2500` presses Option-Tab from a script (the
  agent shell itself may not post keys).

## Versions and features (since 2026-11-24)
- The version is written in one place, `Cargo.toml`. `scripts/make-app.sh` copies it into the app
  and uses the number of commits as the build number. About and the first log line show the
  version and the git commit (a trailing `+` means uncommitted changes were built in).
- Numbering: 0.x. A new feature raises the middle number (0.5.0), a fix the last (0.4.1).
- To release: move the "Unreleased" entries in `CHANGELOG.md` under a new version heading, set
  that version in `Cargo.toml`, commit, then `git tag v0.5.0`.
- Every change the user would notice gets a line under "Unreleased" in `CHANGELOG.md`, in plain
  language, in the same commit.
- One branch per feature; merge to `main` only after the user has tried it on the MacBook Pro.
  `main` is the build the user runs.
- A feature that is unfinished or risky ships behind a switch in Settings, off by default.
- Backlog: GitHub Issues on mtthw13/affiche, labelled `feature` or `bug`. The Mini reaches
  GitHub through the GitHub CLI (`/opt/homebrew/bin/gh`, logged in on 2026-11-24).
