#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rustytoys::win32::hotkeys::{run_daemon_loop, stop_running_daemon};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--quit") {
        let _ = stop_running_daemon();
        return;
    }

    let _ = run_daemon_loop(false);
}
