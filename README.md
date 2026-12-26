# <img src="assets/icons/RustyToys.png" width="36" align="top" alt="RustyToys" /> RustyToys (`v0.3.0` — On-Demand Split Architecture)

An ultra-lightweight, native Rust replacement for **Microsoft PowerToys** with custom **Windows 11 Fluent 2.5D icons** and an **on-demand two-binary architecture**:

1. **`rustytoysd.exe` (Pure Win32 Background Listener Daemon)**:
   - **Zero GUI, zero OpenGL, zero WebView2, zero .NET** loaded in background memory.
   - Listens for global shortcuts (`RegisterHotKey` + `WH_KEYBOARD_LL` explorer-swallow + UIPI-safe hardware fallback) and sits quietly in the Windows System Tray.
   - Runs lightweight Win32 overlays (**144 Hz Dirty-Rect Find My Mouse**, **144 Hz Mouse Highlighter**, **Always On Top**, **Screen Ruler**, **Text Extractor Windows OCR**, **Color Picker Loupe**, **Shortcut Guide**, **Light Switch**, **Paste Plain**) directly on demand and frees 100% of overlay buffers immediately when closed.
2. **`rustytoys.exe` (On-Demand WinUI 3 / Fluent Dark GUI)**:
   - Spawned **only when needed** (Settings, Color Wheel Editor after picking a color, Explorer right-click **File Locksmith**, **Image Resizer**, or **PowerRename**).
   - **Exits completely on window close — leaving `0 MB` of GUI/GPU memory in the background!**

## Active Modules (13 Focused Tools — Zero Bloat)

| Module | Trigger | Details |
|---|---|---|
| **Color Picker (`v2.1`)** | `Win + Shift + C` | Live pixel-grid loupe (scroll to zoom), 20-color PowerToys history, 6-shade bar, circular HSV Color Wheel, all 16 PowerToys formats (`HEX`, `RGB`, `HSL`, `Oklab`, `Oklch`, `CIELAB`, `CMYK`, etc.) |
| **Find My Mouse (`144Hz`)** | `2× Left Ctrl`, `Shake`, `Win + Shift + F` | Dirty-rect `UpdateLayeredWindowIndirect` engine (~60× faster frame render than full-frame GDI) |
| **Mouse Highlighter (`144Hz`)** | `Win + Shift + H` | Customizable left/right click colors, opacity, radius, fade duration, easing smoothness (1–4), and style (`Soft Glow`, `Filled Disc`, `Expanding Ring`) |
| **Always On Top** | `Win + ~` or `Win + Ctrl + T` | Exact PowerToys `Speech On.wav` / `Speech Sleep.wav` sounds + configurable `1–16 px` rounded border frame |
| **Text Extractor** | `Win + Shift + T` | Screen-snip + native WinRT `Windows.Media.Ocr` → instant clipboard copy |
| **File Locksmith** | Explorer Right-Click / `--locksmith` | Multi-threaded NT Kernel handle & FCB scanner (`NtQuerySystemInformation` + `NtQueryInformationFile`, ~15–25 ms regardless of folder size) + real Win32 app icons & 1-click End Task |
| **Image Resizer** | Explorer Right-Click / `--resize` | Batch Lanczos3 resize with PowerToys presets (`Small`, `Medium`, `Large`, `Phone`, `Custom`) |
| **PowerRename** | Settings UI | Bulk regex & plain-text rename with live diff preview and Undo |
| **Screen Ruler** | `Win + Ctrl + Shift + M` | Edge-detection crosshairs (`#FF4500` + end-feet) & box pixel measurement |
| **Light Switch** | `Win + Ctrl + Shift + D` | Flips Windows 11 System & App Dark/Light theme live |
| **Awake** | Settings / Daemon | Prevents Windows sleep (`SetThreadExecutionState`) |
| **Shortcut Guide** | `Win + Shift + /` | Full-screen Windows 11 & RustyToys shortcut cheat-sheet |
| **Paste as Plain Text** | `Win + Ctrl + Alt + V` | Strips rich text formatting from clipboard on paste |

## Install (Plug-and-Play Single-File Setup)

Download **`RustyToysSetup-v0.3.0-x64.exe`** from Releases (or build it locally below) and double-click it:
- Installs per-user to `%LOCALAPPDATA%\Programs\RustyToys` (no Admin / UAC prompt required)
- Registers **Windows Startup**, **Start Menu shortcut**, **Windows Settings → Installed Apps** uninstaller, and **File Explorer right-click menu** (*File Locksmith* & *Image Resizer*)
- Supports silent install/uninstall: `RustyToysSetup-v0.3.0-x64.exe --silent` and `--uninstall --silent`

## Build & Package From Source

```powershell
cargo test
powershell -ExecutionPolicy Bypass -File .\scripts\build-installer.ps1
# Produces: .\dist\RustyToysSetup-v0.3.0-x64.exe
```
