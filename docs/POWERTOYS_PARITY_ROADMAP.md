# PowerToys Reference Snapshot & RustyToys v0.3 Architecture

## v0.3 On-Demand Split Architecture

- **`rustytoysd.exe` (`src/bin/rustytoysd.rs`)**: Pure Win32 message-loop & tray daemon. Zero `eframe`/`egui`/OpenGL linked into the binary. Hot-reloads `config_v3.toml` automatically when modified by the Settings UI.
- **`rustytoys.exe` (`src/main.rs`)**: On-demand WinUI 3 Fluent Dark GUI (`Settings`, compact `--color-picker` Color Wheel popup, compact `--locksmith "<path>"` Explorer dialog, compact `--resize "<path>"` dialog). Terminates completely on close (`0 MB` idle GUI footprint).

## Pruned Bloat (Removed in v0.3 per User Design)

- Removed: `Hosts File Editor`, `Environment Variables`, `Registry Preview`, `Mouse Pointer Crosshairs`, `Cursor Wrap`.

## Implemented & Tuned Core Modules (13)

1. **Color Picker (`Win + Shift + C`)** — Live pixel-grid loupe + scroll zoom + circular HSV Color Wheel + 6-shade bar + 16 formats + PowerToys history import.
2. **Find My Mouse (`2× Left Ctrl` / `Shake` / `Win + Shift + F`)** — 144 Hz dirty-rect `UpdateLayeredWindowIndirect` engine (`prcDirty` bounding patch).
3. **Mouse Highlighter (`Win + Shift + H`)** — 144 Hz dirty-rect engine with customizable left/right colors, opacity, radius, fade duration, easing smoothness (Linear/Quadratic/Cubic/Quartic), and visual style (`Soft Glow`, `Filled Disc`, `Expanding Ring`).
4. **Always On Top (`Win + ~` / `Win + Ctrl + T`)** — Exact `PowerToys.AlwaysOnTop.exe` system audio (`C:\Windows\Media\Speech On.wav` / `Speech Sleep.wav` via `PlaySoundW`) + configurable `1..=16 px` rounded tracking border frame.
5. **Text Extractor (`Win + Shift + T`)** — Screen-snip + native `Windows.Media.Ocr`.
6. **File Locksmith** — Per-user Explorer right-click menu (`HKCU\Software\Classes\*\shell\RustyToysLocksmith` & `Directory\shell`) + Restart Manager `RmGetList`.
7. **Image Resizer** — Per-user Explorer right-click menu on images + batch Lanczos3 presets.
8. **PowerRename** — Regex + enumeration + case transforms + live diff + Undo.
9. **Screen Ruler (`Win + Ctrl + Shift + M`)** — Pixel-tolerance edge-raycast (`#FF4500`) + box ruler.
10. **Light Switch (`Win + Ctrl + Shift + D`)** — Live Windows 11 Dark/Light toggle.
11. **Awake** — `SetThreadExecutionState` sleep prevention.
12. **Shortcut Guide (`Win + Shift + /`)** — Full-screen shortcut overlay.
13. **Paste as Plain Text (`Win + Ctrl + Alt + V`)** — Plain-text clipboard paste.
