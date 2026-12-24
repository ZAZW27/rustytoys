#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod color;
mod config;
mod resizer;
mod ui;
mod win32;

use eframe::egui;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> eframe::Result<()> {
    // Ensure crisp 1:1 physical pixel coordinates for screen capture & multi-monitor overlays
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let hotkey_rx = win32::hotkeys::spawn_hotkey_listener();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustyToys")
            .with_inner_size([740.0, 520.0])
            .with_min_inner_size([640.0, 440.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RustyToys",
        options,
        Box::new(move |cc| Ok(Box::new(ui::RustyToysApp::new(cc, hotkey_rx)))),
    )
}
