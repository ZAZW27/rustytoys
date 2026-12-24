# RustyToys (`v0.2.0`)

A lightweight, native Rust clone of **Microsoft PowerToys** — engineered around a dedicated Win32 `RegisterHotKey` + System Tray Runner, functional Rust core modules, and a Windows 11 **WinUI 3 / Fluent Dark** Settings & ColorPickerUI clone.

- **Disk footprint**: ~5 MB single standalone `.exe` (vs. ~794 MB for Microsoft PowerToys)
- **Idle memory**: ~15–25 MB RAM in System Tray (vs. ~300–500+ MB across 10+ processes)
- **Zero WebView2 / .NET runtime**: Pure native Win32 + WinRT + `eframe`/`egui` OpenGL

## Implemented PowerToys Modules (18 Tools)

| Module | Global Shortcut / Trigger | Highlights |
|---|---|---|
| **Color Picker (`v2.1`)** | `Win + Shift + C` | Live floating pill + scroll-zoom pixel grid loupe, auto-imports your local PowerToys 20-color history, 6-shade tonal strip, interactive circular HSV Color Wheel, and all **16 PowerToys formats** (`HEX`, `RGB`, `HSL`, `HSV`, `CMYK`, `HSB`, `HSI`, `HWB`, `NCol`, `CIEXYZ`, `CIELAB`, `Oklab`, `Oklch`, `VEC4`, `Decimal`, `HEX Int`) |
| **Find My Mouse (`v1.1`)** | `2× Left Ctrl`, `Shake Mouse`, or `Win + Shift + F` | UIPI-safe (works over elevated windows like Task Manager), smooth 500ms `9× → 1×` animated zoom-in spotlight |
| **Text Extractor** | `Win + Shift + T` | Multi-monitor screen-snip overlay + native WinRT `Windows.Media.Ocr` → instant clipboard copy |
| **Always On Top** | `Win + ~` or `Win + Ctrl + T` | Pins/unpins foreground window (`HWND_TOPMOST`) + tints Windows 11 DWM border (`#CC1C4C`) + chime |
| **Screen Ruler (Measure Tool)** | `Win + Ctrl + Shift + M` | Pixel-tolerance edge-detection crosshairs (`#FF4500` with end-feet) + rectangular drag ruler; click copies `W × H` |
| **Light Switch** | `Win + Ctrl + Shift + D` | Toggles Windows 11 System & App Dark/Light mode + broadcasts `WM_SETTINGCHANGE` live |
| **Awake** | System Tray / Settings | Prevents system sleep & optional display sleep via `SetThreadExecutionState` |
| **Shortcut Guide** | `Win + Shift + /` | Full-screen Windows 11 & RustyToys shortcut cheat-sheet overlay |
| **Mouse Pointer Crosshairs** | `Win + Alt + P` | Click-through layered full-screen cursor crosshairs |
| **Mouse Highlighter** | `Win + Shift + H` | Click-through layered overlay drawing fading gold/blue click ripples |
| **Cursor Wrap** | `Win + Alt + U` | Seamlessly wraps cursor across virtual desktop edges |
| **Paste as Plain Text** | `Win + Ctrl + Alt + V` | Strips HTML/RTF clipboard formatting and pastes clean plain text |
| **File Locksmith** | Settings UI / `--locksmith <path>` | Windows Restart Manager (`RmGetList`) process inspector + 1-click End Task |
| **Image Resizer** | Settings UI / `--resize <paths...>` | Batch Lanczos3 resize with PowerToys presets (`Small`, `Medium`, `Large`, `Phone`, `Custom`) |
| **PowerRename** | Settings UI | Bulk regex & plain-text search/replace, enumeration, case transforms, live diff preview, and 1-click Undo |
| **Hosts File Editor** | Settings UI | Structured parser/filter/editor for `C:\Windows\System32\drivers\etc\hosts` |
| **Environment Variables** | Settings UI | Searchable environment inspector with split `PATH` breakdown |
| **Registry Preview** | Settings UI | Tree + raw viewer/editor for `.reg` files (UTF-16LE & UTF-8) |

See [`docs/POWERTOYS_PARITY_ROADMAP.md`](docs/POWERTOYS_PARITY_ROADMAP.md) for the complete local PowerToys v0.99.1 schema snapshot and Wave 2 roadmap (`FancyZones`, `PowerToys Run`, `Peek`, `Crop and Lock`, `Quick Accent`, `Keyboard Manager`, `Workspaces`, `ZoomIt`).

## Build & Run

```powershell
cargo test
cargo build --release
.\target\release\rustytoys.exe
```
