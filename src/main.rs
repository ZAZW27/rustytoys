#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use eframe::egui;
use rustytoys::color::{ColorFormat, Rgb};
use rustytoys::win32::hotkeys::{ensure_daemon_running, run_daemon_loop};
use rustytoys::win32::integration::{
    set_context_menu_enabled, set_startup_enabled, sibling_exe_paths,
};
use rustytoys::win32::spotlight::render_spotlight_dirty_patch;
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> eframe::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(pos) = raw_args.iter().position(|a| a == "--locksmith-bench")
        && let Some(target_str) = raw_args.get(pos + 1)
    {
        match rustytoys::win32::locksmith::scan_locking_processes_detailed(std::path::Path::new(
            target_str,
        )) {
            Ok(rep) => {
                println!(
                    "RustyToys NT Kernel Locksmith: Scanned {} kernel handles in {:.2} ms -> {} locking app group(s):",
                    rep.scanned_handles,
                    rep.elapsed_ms,
                    rep.processes.len()
                );
                for p in &rep.processes {
                    println!(
                        "  - {} (PIDs: {:?}, {} locked path(s), icon={}B) -> {}",
                        p.name,
                        p.pids,
                        p.locked_paths.len(),
                        p.icon_rgba_32.as_ref().map_or(0, Vec::len),
                        p.exe_path
                    );
                }
            }
            Err(e) => eprintln!("Locksmith error: {e}"),
        }
        return Ok(());
    }
    if raw_args.iter().any(|a| a == "--self-test") {
        run_self_test_and_microbench();
        return Ok(());
    }
    if raw_args.iter().any(|a| a == "--install-system") {
        if let Ok((daemon_exe, gui_exe)) = sibling_exe_paths() {
            let _ = set_startup_enabled(true, &daemon_exe);
            let _ = set_context_menu_enabled(true, &gui_exe);
        }
        return Ok(());
    }
    if raw_args.iter().any(|a| a == "--uninstall-system") {
        if let Ok((daemon_exe, gui_exe)) = sibling_exe_paths() {
            let _ = set_startup_enabled(false, &daemon_exe);
            let _ = set_context_menu_enabled(false, &gui_exe);
        }
        return Ok(());
    }

    // Ensure the lightweight background listener (`rustytoysd.exe`) is active!
    let _ = ensure_daemon_running();

    let mut args = raw_args.into_iter();
    let mut initial_page = ui::Page::Dashboard;
    let mut compact_popup = false;
    let mut initial_locksmith: Option<PathBuf> = None;
    let mut initial_resize: Vec<PathBuf> = Vec::new();
    let mut win_size = [880.0_f32, 610.0_f32];
    let mut win_title = "RustyToys Settings";

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--color-picker" => {
                initial_page = ui::Page::ColorPicker;
                compact_popup = true;
                win_size = [610.0, 465.0];
                win_title = "RustyToys Color Picker";
            }
            "--locksmith" => {
                if let Some(p) = args.next() {
                    initial_page = ui::Page::FileLocksmith;
                    compact_popup = true;
                    win_size = [560.0, 390.0];
                    win_title = "RustyToys File Locksmith";
                    initial_locksmith = Some(PathBuf::from(p));
                }
            }
            "--resize" => {
                initial_page = ui::Page::ImageResizer;
                compact_popup = true;
                win_size = [560.0, 420.0];
                win_title = "RustyToys Image Resizer";
                for p in args.by_ref() {
                    initial_resize.push(PathBuf::from(p));
                }
            }
            _ => {}
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(win_title)
        .with_inner_size(win_size)
        .with_min_inner_size([480.0, 340.0]);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        win_title,
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::RustyToysApp::new(
                cc,
                initial_page,
                compact_popup,
                initial_locksmith,
                initial_resize,
            )))
        }),
    )
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icons/RustyToys.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn run_self_test_and_microbench() {
    let mut lines = Vec::new();
    let t_cfg0 = Instant::now();
    let cfg = rustytoys::config::AppConfig::default();
    let cfg_us = t_cfg0.elapsed().as_micros();
    lines.push(format!(
        "1. Config + PowerToys Color History Load ({} colors): {} us",
        cfg.color_history.len(),
        cfg_us
    ));

    let t_hk0 = Instant::now();
    match run_daemon_loop(true) {
        Ok(regs) => {
            let hk_us = t_hk0.elapsed().as_micros();
            lines.push(format!(
                "2. Daemon Hotkey Registration ({}/{} active): {} us ({:.2} ms)",
                regs.iter().filter(|(_, ok)| *ok).count(),
                regs.len(),
                hk_us,
                hk_us as f64 / 1000.0
            ));
        }
        Err(e) => lines.push(format!("2. Daemon Hotkey Registration ERROR: {e}")),
    }

    // Real dual-monitor (3840x1080) Spotlight Frame Render Benchmark: Full-frame vs Dirty-Rect
    let w = 3840i32;
    let h = 1080i32;
    let mut buf = vec![0x8000_0000u32; (w as usize) * (h as usize)];

    // Baseline: full-buffer fill + full-screen alpha pass (what naive overlays do)
    let t_full0 = Instant::now();
    let iters_full = 40;
    for i in 0..iters_full {
        buf.fill(0x8000_0000);
        let _ = render_spotlight_dirty_patch(&mut buf, w, h, None, 900 + i * 3, 540, 100.0, 128);
    }
    let full_avg_us = t_full0.elapsed().as_micros() as f64 / iters_full as f64;

    // Dirty-rect v0.3 engine (only restores previous patch + carves new patch)
    let mut prev: Option<RECT> = None;
    let iters_dirty = 400;
    let t_dirty0 = Instant::now();
    for i in 0..iters_dirty {
        prev = Some(render_spotlight_dirty_patch(
            &mut buf,
            w,
            h,
            prev,
            900 + (i % 120) * 3,
            540,
            100.0,
            128,
        ));
    }
    let dirty_avg_us = t_dirty0.elapsed().as_micros() as f64 / iters_dirty as f64;
    lines.push(format!(
        "3. Dual-Monitor (3840x1080) Spotlight CPU Render: Full-frame = {:.1} us/frame vs Dirty-Rect v0.3 = {:.1} us/frame ({:.1}x faster)",
        full_avg_us,
        dirty_avg_us,
        full_avg_us / dirty_avg_us.max(0.1)
    ));

    // All-16 color space conversion throughput
    let sample = Rgb::new(41, 158, 222);
    let t_col0 = Instant::now();
    let mut sink = 0usize;
    for _ in 0..1000 {
        for fmt in ColorFormat::ALL {
            sink += sample.format(fmt, true).len();
        }
    }
    let col_us = t_col0.elapsed().as_micros() as f64 / 1000.0;
    lines.push(format!(
        "4. All-16 Color Formats Compute Latency: {:.2} us per 16-format batch (sink={sink})",
        col_us
    ));

    // Windows.Media.Ocr engine probe
    let dummy = rustytoys::win32::CapturedRgba {
        width: 64,
        height: 64,
        bgra: vec![255u8; 64 * 64 * 4],
    };
    let t_ocr0 = Instant::now();
    let ocr_ok = rustytoys::win32::ocr::recognize_text(&dummy).is_ok();
    lines.push(format!(
        "5. Native Windows.Media.Ocr Cold Init + Probe: {} ({:.2} ms)",
        if ocr_ok { "OK" } else { "ERROR" },
        t_ocr0.elapsed().as_secs_f64() * 1000.0
    ));

    let out = lines.join("\r\n");
    println!("{out}");
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let _ = std::fs::write(dir.join("bench_report.txt"), &out);
    }
}
