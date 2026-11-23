# Affiche: what to build next

*Product requirements. 2026-11-23. Companion to [feature-map.html](feature-map.html).*

## 1. Summary

AltTab and DockDoor between them have about 90 distinct features and several hundred settings
(DockDoor alone ships ~1,280 interface strings). Most of that surface lets each user tune a
dozen sizes, delays and colours. Affiche covers the core of both apps with **no settings at all**.

The proposal: close the few gaps you would notice in daily use, and keep everything else out.
That comes to **5 features now, 6 later, about 40 skipped on purpose**. Affiche stays a menu-bar
app with a short menu and no settings window.

## 2. Principles (what "elegant" means here)

1. **Behaviour instead of options.** When the two apps offer a setting, pick the value that is right
   for nearly everyone and ship that. Where the right answer depends on the situation, adapt
   automatically. Example: minimized windows always appear, always at the end and dimmed, so
   nobody needs a toggle.
2. **No settings window.** Anything that must be a choice is a checkmark in the ◧ menu. If a choice
   can't be a checkmark, it probably shouldn't exist.
3. **Follow the system.** Use the system appearance, accent colour, Reduce Motion and the native
   glass material. Don't build sliders for opacity, blur or corner radius.
4. **One vocabulary for both panels.** The Option-Tab switcher and the Dock preview are the same
   panel, so they list the same windows, use the same dimming for minimized windows, and accept
   the same keys and clicks.
5. **No network code, ever.** That rules out updaters, crash reporters, feedback forms and licences,
   which take up a large share of both apps' settings.
6. **Fast is a feature.** The panel appears instantly on ⌥Tab; a feature that needs a delay or a
   loading state isn't worth it.

## 3. Now: parity essentials

These are the gaps you would hit within a day of replacing AltTab and DockDoor.

### 3.1 Windows from every Space, plus minimized and hidden ones
**Today:** only windows on the current Space; minimized and hidden windows are missing. It's the
biggest difference from both apps (both show everything by default).

**Behaviour**
- ⌥Tab lists windows from all Spaces and all screens, most recently used first.
- Minimized windows and windows of hidden apps come **after** all visible windows, shown dimmed
  with a small glyph (a "–" for minimized, an eye-slash for hidden). Choosing one un-minimizes or
  unhides it and focuses it.
- Fullscreen windows appear like any other window; choosing one switches to its Space.
- The Dock preview uses the same list, filtered to the hovered app.

**Notes for the build**
- Windows on other Spaces aren't in Accessibility's per-app window list, so a second pass with
  `CGWindowListCopyWindowInfo` (without `OptionOnScreenOnly`) plus the private `_AXUIElementGetWindow`
  bridge is needed to match them up. AltTab does this the same way. The current filter
  (normal window layer, minimum size, has an owner) still applies.
- Thumbnails: ScreenCaptureKit can capture windows on other Spaces. Minimized windows can't be
  captured, so show the last cached thumbnail, or else the app icon on a plain tile.
- Focusing a window on another Space: raising it and activating the app makes macOS switch Space.

### 3.2 ⌥` shows the current app's windows
**Today:** there is one shortcut.

**Behaviour:** hold ⌥ and press \` to see only the front app's windows (all Spaces, minimized at
the end). Tab and \` both move forward while it's open. Same panel, same keys. This mirrors the
system ⌘\` and AltTab's default second shortcut. It's fixed, so there's nothing to configure.

### 3.3 Arrow keys and Return
**Today:** Tab and Shift-Tab only.

**Behaviour:** ← → move one tile, ↑ ↓ move one row in the grid, Return focuses the selection
without releasing ⌥. ⌃Arrow passes through to the system so Space switching still works. This is
a small addition to the state machine in `src/hotkey.rs`, with unit tests.

### 3.4 Start at login
**Behaviour:** an "Open at Login" checkmark in the ◧ menu, **on by default**. It uses
`SMAppService.mainApp`, which shows up correctly in System Settings → General → Login Items. That
needs the `objc2-service-management` crate, an Apple framework binding, so the dependency rule still
holds.

### 3.5 About Affiche
**Behaviour:** an "About Affiche" menu item that opens the standard macOS About panel: icon, name,
version, and a Credits area that reads: *No network code. Built on the objc2 crates (MIT/Apache-2.0).*
It replaces AltTab's About and Acknowledgments tabs and DockDoor's credits. There is no custom window.

**The menu after the "Now" work:**
```
About Affiche
──────────────
✓ Open at Login
──────────────
Permissions: Device Control ✓  Screen Recording ✓
Request permissions…
──────────────
Quit Affiche
```

## 4. Later: polish, in priority order

| # | Feature | Behaviour | Why it is elegant |
|---|---|---|---|
| 1 | **Auto-sized tiles** | With few windows, tiles are large. As the count grows they shrink until a minimum size, then rows scroll (today's 4-row cap stays). | Replaces about 6 sliders in AltTab and DockDoor. AltTab sells this as Pro. |
| 2 | **Native glass panel** | Use the system glass material (`NSGlassEffectView`, macOS 26+) behind the tiles, with today's look as the fallback. | Matches the OS. DockDoor exposes 8 knobs for this; Affiche needs none. |
| 3 | **Act on the selection** | While the switcher is open: W closes the window, Q quits the app, M minimizes, H hides. The panel stays open and the list updates in place. A faint hint line along the bottom of the panel lists the keys. | Saves a trip to the window. The hint makes the keys easy to find without a settings page. |
| 4 | **Close from a Dock preview** | On hover, a small × appears in the tile corner. Middle-click also closes. | The most-used action from DockDoor's toolbar, without traffic lights or "Close All". |
| 5 | **Type to search** | Typing while the switcher is open filters by app name and title. Backspace edits; Esc clears, and a second Esc cancels. | Scales to 30+ windows. Requires 3.1. |
| 6 | **Pass-through for VMs and remote desktop** | When the front app is a known VM or remote-desktop client (Parallels, VMware, VirtualBox, Microsoft Remote Desktop, Screen Sharing, Citrix, TeamViewer) **and** in fullscreen, ⌥Tab goes to that app. | AltTab's "Blacklists" tab handles this; a built-in list handles it with no UI. Only worth building if you use one of these apps. |

## 5. Deliberately out of scope

| Area | What both apps offer | Why not |
|---|---|---|
| Updates, crash reports, feedback forms, licences | Sparkle, App Center, GitHub-issue forms, Pro tiers | Network code. You build Affiche yourself. |
| Appearance sliders | Sizes, rows, fonts, icon size, radius, shadow, padding, colours, gradients, title position | Principle 1: choose good values. |
| Styles beyond thumbnails | App Icons and Titles styles; DockDoor's compact list | Auto-size covers the case of many windows. |
| Blacklists and title filters | Per bundle ID and title pattern | The built-in filter handles junk windows. Add a hard-coded skip list if needed. |
| Take over ⌘Tab | DockDoor's ⌘Tab enhancement | Affiche owns ⌥Tab and leaves the system switcher alone. |
| Live video previews, quality profiles, FPS | DockDoor | CPU and battery cost for little benefit. |
| Dock widgets | Music/Spotify controls with lyrics, calendar, folders | A different product. |
| Window gestures | DockDoor's title-bar, Dock and menu-bar gestures, aero shake | Snapping itself is in (halves, maximize, drag to edge, overlapping pair; added 2026-11-23); gestures are not. |
| Changing Dock click behaviour | Minimize-all on click, restore on click, quit on last window | Changes what the Dock does. Affiche only adds to it. |
| Trackpad swipe to open the switcher | AltTab and DockDoor | Conflicts with system gestures. |
| Vim keys, cursor follows focus, haptics, badges, Space labels, animations | Various | Niche; each one adds a setting. |
| Import/export/reset settings, language picker | Both | There are no settings. |

## 6. Success criteria

- After the "Now" work, you can uninstall AltTab and DockDoor and not want them back within a week
  of normal use.
- ⌥Tab draws the panel in under 50 ms with 40 windows across 4 Spaces (thumbnails may fill in afterwards).
- The ◧ menu stays under 8 items; there is no settings window.
- Still no network code: `grep` for `NSURLSession`, `URLRequest` and `CFNetwork` in `src/` finds nothing,
  and every dependency is an `objc2-*` binding or Apple's runtimes.
- `cargo test` covers the new key handling (arrows, Return, ⌥\`) and window ordering (minimized/hidden last).

## 7. Open questions

1. Should un-minimizing a window from the switcher put it back on its original Space or bring it
   to the current one? Proposal: its original Space, matching the Dock.
2. Do you use a VM or remote desktop in fullscreen? That decides whether item 6 in "Later" is built.
3. Should ⌥\` include minimized windows? Proposal: yes, last, same as ⌥Tab.
