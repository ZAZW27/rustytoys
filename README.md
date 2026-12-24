# rustytoys

A lightweight, native Rust alternative to Microsoft PowerToys — built with functional programming principles and designed to preserve the exact ergonomics of PowerToys at a fraction of the RAM and disk footprint.

## Modules

- **Color Picker (`Win + Shift + C`)**: Live floating pixel loupe (scroll to zoom), instant HEX clipboard copy, and a clean PowerToys-style Color Editor with color wheel, shade strip, and 1-click HEX / RGB / HSL / HSV / CMYK copy.
- **Find My Mouse (`Double-tap Left Ctrl`)**: Smooth native Win32 layered spotlight overlay tracking your cursor across multi-monitor setups.
- **Text Extractor (`Win + Shift + T`)**: Screen-snip overlay powered by native Windows OCR (`Windows.Media.Ocr`) — zero bundled ML models, instant clipboard copy.
- **File Locksmith**: Inspect and terminate processes locking any file or folder using the Windows Restart Manager API.
- **Image Resizer**: Fast batch image resizing with PowerToys presets (`Small`, `Medium`, `Large`, `Phone`, `Custom`).

## Architecture

- Pure functional core (`color`, `config`, `resizer`, hotkey state machine) with unit tests.
- Isolated Win32 / WinRT adapter layer (`src/win32/`) for screen capture, hooks, overlays, OCR, and Restart Manager.
- Native dark PowerToys-inspired UI (`eframe` / `egui`) with system tray integration.

## Build & Run

```powershell
cargo build --release
.\target\release\rustytoys.exe
```
