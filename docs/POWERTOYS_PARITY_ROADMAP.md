# PowerToys v0.99.1 Reference Snapshot & RustyToys Parity Roadmap

Snapshotted directly from local Microsoft PowerToys `v0.99.1` (`C:\Users\zazw\AppData\Local\Microsoft\PowerToys\*`) and Microsoft PowerToys MIT architecture (`Runner` + independent module triggers + WinUI 3 Fluent dark Settings).

## Core Runner Architecture (`src/win32/runner.rs`)

- **Dedicated Win32 Message Loop (`HWND`)**: Independent of the Settings GUI window.
- **`RegisterHotKey` (`WM_HOTKEY`)**: System-wide chord hotkeys that work across all windows (including elevated apps like Task Manager, unlike `WH_KEYBOARD_LL` alone) and fire immediately with zero UI-focus dependency.
- **`Shell_NotifyIconW` System Tray**: Closing the Settings window hides `rustytoys` to the system tray (exact PowerToys behavior) with a native right-click context menu (`Open Settings`, quick triggers, `Exit`).
- **Low-level cursor/modifier watcher**: Handles non-chord gestures (`2× Left Ctrl` & `Shake Mouse` for Find My Mouse, screen-edge `Cursor Wrap`, and `Mouse Highlighter` / `Crosshairs`).

## Module Inventory & Exact Local Schema Snapshot

### Wave 1 — Implemented Native Modules (v0.2.0)

| # | PowerToys Module | Local Shortcut / Trigger | Key Local Properties Snapshotted | Status |
|---|---|---|---|---|
| 1 | **Color Picker** (`v2.1`) | `Win + Shift + C` | `activationaction=1` (Pick & open editor), `colorhistorylimit=20`, imports `ColorPicker/colorHistory.json`, all 16 formats (`HEX`, `RGB`, `HSL`, `HSV`, `CMYK`, `HSB`, `HSI`, `HWB`, `NCol`, `CIEXYZ`, `CIELAB`, `Oklab`, `Oklch`, `VEC4`, `Decimal`, `HEX Int`), scroll-zoom pixel loupe, interactive HSV Color Wheel + 6-shade strip | Implemented |
| 2 | **Find My Mouse** (`v1.1`) | `2× Left Ctrl`, `Shake Mouse`, or `Win + Shift + F` | `overlay_opacity=50` (50%), `spotlight_radius=100`, `animation_duration_ms=500`, `spotlight_initial_zoom=9` (animated 9× → 1× zoom-in) | Implemented |
| 3 | **Text Extractor** (`v1.0`) | `Win + Shift + T` | Screen-snip overlay + native WinRT `Windows.Media.Ocr`, single-line vs multiline mode, auto-clipboard | Implemented |
| 4 | **Always On Top** (`v1.0`) | `Win + ~` (`code 192`) & `Win + Ctrl + T` | Toggles `HWND_TOPMOST` on foreground window, draws `#CC1C4C` border overlay frame + DWM border color (`DwmSetWindowAttribute`) + sound chime | Implemented |
| 5 | **Awake** (`v0.94`) | System Tray / Settings | `SetThreadExecutionState` (`Off`, `Keep Awake Indefinitely`, `Keep Awake Timed`, `keepDisplayOn` toggle) | Implemented |
| 6 | **Light Switch** (`v1.0`) | `Win + Ctrl + Shift + D` | Toggles Windows 11 System & App light/dark theme (`Personalize` registry + `WM_SETTINGCHANGE` broadcast) | Implemented |
| 7 | **Screen Ruler (Measure Tool)** | `Win + Ctrl + Shift + M` | `PixelTolerance=30`, `MeasureCrossColor=#FF4500`, `DrawFeetOnCross=true`, live edge-raycast crosshair + box pixel ruler, click copies `W × H` | Implemented |
| 8 | **Mouse Pointer Crosshairs** | `Win + Alt + P` | Click-through layered full-screen crosshair tracking cursor | Implemented |
| 9 | **Mouse Highlighter** | `Win + Shift + H` | Click-through layered overlay highlighting left/right mouse clicks with fading circles | Implemented |
| 10 | **Cursor Wrap** | `Win + Alt + U` | Wraps cursor seamlessly across virtual desktop edges | Implemented |
| 11 | **Shortcut Guide** | `Win + Shift + /` (`code 191`) | `overlay_opacity=90`, full-screen Windows + RustyToys shortcut overlay | Implemented |
| 12 | **File Locksmith** | UI + `--locksmith <path>` CLI | Windows Restart Manager (`RmStartSession`/`RmGetList`) + `TerminateProcess` | Implemented |
| 13 | **Image Resizer** | UI + `--resize <paths>` CLI | Presets: `Small (854×480)`, `Medium (1366×768)`, `Large (1920×1080)`, `Phone (320×568)`, `Custom (135×89)` + Fit/Fill/Stretch | Implemented |
| 14 | **PowerRename** | UI + Batch Engine | Regex + plain text search/replace, match all/first, case sensitivity, filename/extension scope, item enumeration, case transform, live diff preview & undo | Implemented |
| 15 | **Hosts File Editor** | Settings / Tool View | Structured parser/viewer/filter for `C:\Windows\System32\drivers\etc\hosts` entries (active toggle, IP, hostnames, comments) | Implemented |
| 16 | **Environment Variables** | Settings / Tool View | Inspect & edit User (`HKCU\Environment`) and view System (`HKLM`) variables with PATH entry splitter | Implemented |
| 17 | **Registry Preview** | Settings / Tool View | Parse, tree-visualize, and edit `.reg` files cleanly before merging | Implemented |
| 18 | **Paste as Plain Text** | `Win + Ctrl + Alt + V` | Strips rich formatting from clipboard and pastes clean plain text | Implemented |

### Wave 2 — Advanced Desktop / Shell Subsystem Roadmap (Planned Next)

| # | PowerToys Module | Shortcut | Subsystem Notes |
|---|---|---|---|
| 19 | **FancyZones** | `Win + Shift + ~` (Editor), `Shift + Drag` | Zone layout engine (Grid/Columns/Rows/Focus) + `MoveWindow` snapping on Shift-drag |
| 20 | **PowerToys Run / Command Palette** | `Alt + Space` | Fast Start Menu / PATH app launcher, calculator (`=`), window walker (`<`), process killer (`!`), web search (`??`) |
| 21 | **Peek** | `Ctrl + Space` | Selected Explorer item quick-look preview window (images, text/code, metadata) |
| 22 | **Crop and Lock** | `Win + Ctrl + Shift + T` | DWM `DwmRegisterThumbnail` live cropped mini-window |
| 23 | **Quick Accent** | Hold letter + `Space`/Arrows | Diacritic toolbar (`toolbar_position = Top center`, `300ms`) |
| 24 | **Keyboard Manager** | `Win + Shift + Q` | Key & shortcut remapping rules in `WH_KEYBOARD_LL` |
| 25 | **Workspaces** | Editor / Launcher | Snapshot open window positions/paths and relaunch layout |
| 26 | **ZoomIt** | Live zoom / draw | Live screen magnification & annotation canvas |
| 27 | **New+ / File Explorer Previews / MWB** | Shell COM / Network | Template file creator, Explorer preview handlers, network KVM |
