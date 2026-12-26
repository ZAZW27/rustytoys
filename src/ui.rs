use rustytoys::color::{ColorFormat, Hsv, Rgb};
use rustytoys::config::{
    AppConfig, AwakeMode, ColorActivationAction, FindMouseActivation, HighlighterStyle,
};
use rustytoys::power_rename::{
    CaseTransform, PowerRenameOptions, RenameScope, apply_renames, preview_renames, undo_renames,
};
use rustytoys::resizer::{ResizePreset, resize_batch};
use rustytoys::win32::hotkeys::{
    current_cfg, dispatch_color_picker, dispatch_find_my_mouse, dispatch_screen_ruler,
    dispatch_shortcut_guide, dispatch_text_extractor, ensure_daemon_running, is_daemon_running,
    stop_running_daemon,
};
use rustytoys::win32::integration::{
    is_context_menu_enabled, is_startup_enabled, set_context_menu_enabled, set_startup_enabled,
    sibling_exe_paths,
};
use rustytoys::win32::locksmith::{
    LockingProcess, LocksmithScanReport, kill_process, kill_process_group,
    scan_locking_processes_detailed,
};
use rustytoys::win32::spotlight::{is_highlighter_active, toggle_mouse_highlighter};
use rustytoys::win32::systools::toggle_windows_light_dark;
use eframe::egui;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const ACCENT_CYAN: egui::Color32 = egui::Color32::from_rgb(96, 205, 255);
const BG_MICA: egui::Color32 = egui::Color32::from_rgb(32, 32, 32);
const CARD_BG: egui::Color32 = egui::Color32::from_rgb(43, 43, 43);
const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(58, 58, 58);
const MUTED_TEXT: egui::Color32 = egui::Color32::from_rgb(166, 166, 166);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppIcon {
    RustyToys,
    ColorPicker,
    AlwaysOnTop,
    FindMyMouse,
    MouseHighlighter,
    TextExtractor,
    FileLocksmith,
    ImageResizer,
    PowerRename,
    ScreenRuler,
    Awake,
    LightSwitch,
    ShortcutGuide,
    PastePlain,
}

impl AppIcon {
    const ALL: [Self; 14] = [
        Self::RustyToys,
        Self::ColorPicker,
        Self::AlwaysOnTop,
        Self::FindMyMouse,
        Self::MouseHighlighter,
        Self::TextExtractor,
        Self::FileLocksmith,
        Self::ImageResizer,
        Self::PowerRename,
        Self::ScreenRuler,
        Self::Awake,
        Self::LightSwitch,
        Self::ShortcutGuide,
        Self::PastePlain,
    ];

    fn png_bytes(self) -> &'static [u8] {
        match self {
            Self::RustyToys => include_bytes!("../assets/icons/RustyToys.png"),
            Self::ColorPicker => include_bytes!("../assets/icons/ColorPicker.png"),
            Self::AlwaysOnTop => include_bytes!("../assets/icons/AlwaysOnTop.png"),
            Self::FindMyMouse => include_bytes!("../assets/icons/FindMyMouse.png"),
            Self::MouseHighlighter => include_bytes!("../assets/icons/MouseHighlighter.png"),
            Self::TextExtractor => include_bytes!("../assets/icons/TextExtractor.png"),
            Self::FileLocksmith => include_bytes!("../assets/icons/FileLocksmith.png"),
            Self::ImageResizer => include_bytes!("../assets/icons/ImageResizer.png"),
            Self::PowerRename => include_bytes!("../assets/icons/PowerRename.png"),
            Self::ScreenRuler => include_bytes!("../assets/icons/ScreenRuler.png"),
            Self::Awake => include_bytes!("../assets/icons/Awake.png"),
            Self::LightSwitch => include_bytes!("../assets/icons/LightSwitch.png"),
            Self::ShortcutGuide => include_bytes!("../assets/icons/ShortcutGuide.png"),
            Self::PastePlain => include_bytes!("../assets/icons/PastePlain.png"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    ColorPicker,
    Awake,
    LightSwitch,
    ScreenRuler,
    ShortcutGuide,
    AlwaysOnTop,
    FindMyMouse,
    MouseHighlighter,
    TextExtractor,
    FileLocksmith,
    ImageResizer,
    PowerRename,
}

impl Page {
    pub fn icon(self) -> AppIcon {
        match self {
            Self::Dashboard => AppIcon::RustyToys,
            Self::ColorPicker => AppIcon::ColorPicker,
            Self::Awake => AppIcon::Awake,
            Self::LightSwitch => AppIcon::LightSwitch,
            Self::ScreenRuler => AppIcon::ScreenRuler,
            Self::ShortcutGuide => AppIcon::ShortcutGuide,
            Self::AlwaysOnTop => AppIcon::AlwaysOnTop,
            Self::FindMyMouse => AppIcon::FindMyMouse,
            Self::MouseHighlighter => AppIcon::MouseHighlighter,
            Self::TextExtractor => AppIcon::TextExtractor,
            Self::FileLocksmith => AppIcon::FileLocksmith,
            Self::ImageResizer => AppIcon::ImageResizer,
            Self::PowerRename => AppIcon::PowerRename,
        }
    }
}

enum WorkerMsg {
    ResizeDone(Vec<Result<PathBuf, String>>),
}

pub struct RustyToysApp {
    icons: HashMap<AppIcon, egui::TextureHandle>,
    config: AppConfig,
    page: Page,
    compact_popup: bool,
    worker_tx: mpsc::Sender<WorkerMsg>,
    worker_rx: mpsc::Receiver<WorkerMsg>,

    // System integration status
    startup_on: bool,
    context_menu_on: bool,

    // Color Picker v2.1 state
    active_color: Rgb,
    active_hsv: Hsv,
    hex_input: String,
    show_format_settings: bool,
    wheel_texture: Option<egui::TextureHandle>,
    wheel_cached_v: u8,

    // Text Extractor
    last_ocr_text: String,

    // File Locksmith
    locksmith_target: Option<PathBuf>,
    locksmith_results: Vec<LockingProcess>,
    locksmith_app_icons: HashMap<String, egui::TextureHandle>,
    locksmith_expanded: BTreeSet<String>,
    locksmith_elapsed_ms: Option<f64>,

    // Image Resizer
    resizer_files: Vec<PathBuf>,
    resizer_preset: ResizePreset,
    resizer_custom_w: u32,
    resizer_custom_h: u32,
    resizer_keep_aspect: bool,
    resizer_log: Vec<String>,
    resizer_busy: bool,

    // PowerRename
    rename_files: Vec<PathBuf>,
    rename_opts: PowerRenameOptions,
    rename_last_undo: Vec<(PathBuf, PathBuf)>,

    toast: Option<(String, Instant)>,
}

impl RustyToysApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial_page: Page,
        compact_popup: bool,
        initial_locksmith: Option<PathBuf>,
        initial_resize: Vec<PathBuf>,
    ) -> Self {
        apply_winui3_dark_theme(&cc.egui_ctx);
        let config = AppConfig::load();
        let initial_color = config
            .color_history
            .first()
            .copied()
            .map(Rgb::from_array)
            .unwrap_or(Rgb::new(41, 158, 222));
        let active_hsv = initial_color.to_hsv();
        let (worker_tx, worker_rx) = mpsc::channel();

        let icons = load_fluent_icons(&cc.egui_ctx);

        let mut app = Self {
            icons,
            config,
            page: initial_page,
            compact_popup,
            worker_tx,
            worker_rx,
            startup_on: is_startup_enabled(),
            context_menu_on: is_context_menu_enabled(),
            active_color: initial_color,
            active_hsv,
            hex_input: initial_color.to_hex(),
            show_format_settings: false,
            wheel_texture: None,
            wheel_cached_v: 255,
            last_ocr_text: String::new(),
            locksmith_target: None,
            locksmith_results: Vec::new(),
            locksmith_app_icons: HashMap::new(),
            locksmith_expanded: BTreeSet::new(),
            locksmith_elapsed_ms: None,
            resizer_files: initial_resize,
            resizer_preset: ResizePreset::Medium,
            resizer_custom_w: 135,
            resizer_custom_h: 89,
            resizer_keep_aspect: true,
            resizer_log: Vec::new(),
            resizer_busy: false,
            rename_files: Vec::new(),
            rename_opts: PowerRenameOptions::default(),
            rename_last_undo: Vec::new(),
            toast: None,
        };

        if let Some(target) = initial_locksmith {
            // Sub-25ms NT kernel scan runs synchronously before Frame 1 -> zero loading screen!
            app.run_locksmith_scan_instant(target, &cc.egui_ctx);
        }
        app
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn copy_to_clipboard(&mut self, text: &str, label: &str) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_owned())) {
            Ok(()) => self.show_toast(format!("Copied {label}: {text}")),
            Err(e) => self.show_toast(format!("Clipboard error: {e}")),
        }
    }

    fn save_config(&mut self) {
        if let Err(e) = self.config.save() {
            self.show_toast(format!("Save error: {e}"));
        }
    }

    fn set_active_color(&mut self, rgb: Rgb) {
        self.active_color = rgb;
        self.active_hsv = rgb.to_hsv();
        self.hex_input = rgb.to_hex();
    }

    fn apply_locksmith_report(
        &mut self,
        path: PathBuf,
        res: Result<LocksmithScanReport, String>,
        ctx: &egui::Context,
        toast_when_empty: bool,
    ) {
        self.locksmith_target = Some(path);
        match res {
            Ok(report) => {
                self.locksmith_elapsed_ms = Some(report.elapsed_ms);
                for proc_item in &report.processes {
                    let key = if !proc_item.exe_path.is_empty() {
                        proc_item.exe_path.to_lowercase()
                    } else {
                        proc_item.name.to_lowercase()
                    };
                    if !self.locksmith_app_icons.contains_key(&key)
                        && let Some(ref rgba) = proc_item.icon_rgba_32
                        && rgba.len() == 32 * 32 * 4
                    {
                        let img = egui::ColorImage::from_rgba_unmultiplied([32, 32], rgba);
                        let tex = ctx.load_texture(
                            format!("lock_exe_icon_{key}"),
                            img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.locksmith_app_icons.insert(key, tex);
                    }
                }
                if toast_when_empty && report.processes.is_empty() {
                    self.show_toast("No locking processes found — file/folder is unlocked!");
                }
                self.locksmith_results = report.processes;
            }
            Err(e) => {
                self.locksmith_results.clear();
                self.show_toast(e);
            }
        }
    }

    fn run_locksmith_scan_instant(&mut self, path: PathBuf, ctx: &egui::Context) {
        let res = scan_locking_processes_detailed(&path);
        self.apply_locksmith_report(path, res, ctx, false);
    }

    fn poll_workers(&mut self) {
        while let Ok(msg) = self.worker_rx.try_recv() {
            match msg {
                WorkerMsg::ResizeDone(results) => {
                    self.resizer_busy = false;
                    self.resizer_log.clear();
                    let mut ok_n = 0usize;
                    for r in results {
                        match r {
                            Ok(p) => {
                                ok_n += 1;
                                self.resizer_log.push(format!("Saved: {}", p.display()));
                            }
                            Err(e) => self.resizer_log.push(format!("Error: {e}")),
                        }
                    }
                    self.show_toast(format!("Resized {ok_n} image(s)"));
                }
            }
        }
    }

    fn icon_tex(&self, ic: AppIcon) -> Option<egui::TextureId> {
        self.icons.get(&ic).map(egui::TextureHandle::id)
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            if let Some(tid) = self.icon_tex(AppIcon::RustyToys) {
                ui.add(egui::Image::new((tid, egui::vec2(26.0, 26.0))));
                ui.add_space(4.0);
            }
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("RustyToys")
                            .strong()
                            .size(17.5)
                            .color(egui::Color32::WHITE),
                    );
                    ui.label(egui::RichText::new("v0.3").size(11.0).color(ACCENT_CYAN));
                });
                ui.label(egui::RichText::new("On-Demand Architecture").size(10.5).color(MUTED_TEXT));
            });
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            self.nav_item(ui, Page::Dashboard, "Dashboard");

            nav_category(ui, "System & Quick Tools");
            self.nav_item(ui, Page::ColorPicker, "Color Picker");
            self.nav_item(ui, Page::Awake, "Awake");
            self.nav_item(ui, Page::LightSwitch, "Light Switch");
            self.nav_item(ui, Page::ScreenRuler, "Screen Ruler");
            self.nav_item(ui, Page::ShortcutGuide, "Shortcut Guide");

            nav_category(ui, "Windowing");
            self.nav_item(ui, Page::AlwaysOnTop, "Always On Top");

            nav_category(ui, "Mouse Utilities");
            self.nav_item(ui, Page::FindMyMouse, "Find My Mouse");
            self.nav_item(ui, Page::MouseHighlighter, "Mouse Highlighter");

            nav_category(ui, "Files & Text");
            self.nav_item(ui, Page::TextExtractor, "Text Extractor");
            self.nav_item(ui, Page::FileLocksmith, "File Locksmith");
            self.nav_item(ui, Page::ImageResizer, "Image Resizer");
            self.nav_item(ui, Page::PowerRename, "PowerRename");
        });
    }

    fn nav_item(&mut self, ui: &mut egui::Ui, target: Page, label: &str) {
        let selected = self.page == target;
        let desired = egui::vec2(ui.available_width(), 32.0);
        let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
        let icon_tid = self.icon_tex(target.icon());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            if selected || resp.hovered() {
                let bg = if selected {
                    egui::Color32::from_rgb(45, 45, 48)
                } else {
                    egui::Color32::from_rgb(38, 38, 41)
                };
                painter.rect_filled(rect, 6.0, bg);
            }
            if selected {
                let bar = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 2.0, rect.center().y - 8.0),
                    egui::vec2(3.0, 16.0),
                );
                painter.rect_filled(bar, 1.5, ACCENT_CYAN);
            }
            let text_x = if let Some(tid) = icon_tid {
                let icon_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 10.0, rect.center().y - 9.0),
                    egui::vec2(18.0, 18.0),
                );
                painter.image(
                    tid,
                    icon_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                rect.left() + 34.0
            } else {
                rect.left() + 14.0
            };
            painter.text(
                egui::pos2(text_x, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.5),
                if selected {
                    egui::Color32::WHITE
                } else {
                    egui::Color32::from_rgb(222, 222, 222)
                },
            );
        }
        if resp.clicked() {
            self.page = target;
        }
        ui.add_space(2.0);
    }

    fn render_dashboard(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(
            ui,
            self.icon_tex(AppIcon::RustyToys),
            "Dashboard",
            "Pure Win32 background listener (rustytoysd.exe) + zero-idle-RAM on-demand UI.",
        );

        let daemon_alive = is_daemon_running();
        settings_card_with_icon(
            ui,
            self.icon_tex(AppIcon::RustyToys),
            "On-Demand Background Listener (rustytoysd.exe)",
            if daemon_alive {
                "Running in System Tray (~2-4 MB RAM). Closing this Settings window frees 100% of GUI RAM!"
            } else {
                "Stopped. Click Start Listener to activate global shortcuts."
            },
            |ui| {
                if daemon_alive {
                    if ui.button("Stop Listener").clicked() {
                        let _ = stop_running_daemon();
                    }
                    ui.colored_label(egui::Color32::from_rgb(80, 220, 125), "ACTIVE");
                } else if ui.button("Start Listener").clicked() {
                    if let Err(e) = ensure_daemon_running() {
                        self.toast = Some((e, Instant::now()));
                    }
                }
            },
        );

        // Windows Startup & Explorer Context Menu Toggles
        let mut startup_toggle = self.startup_on;
        settings_card(
            ui,
            "Run RustyToys Listener at Windows Startup",
            "Registers rustytoysd.exe in HKCU\\...\\CurrentVersion\\Run (no Admin required).",
            |ui| {
                if fluent_toggle(ui, &mut startup_toggle).changed() {
                    if let Ok((daemon_exe, _)) = sibling_exe_paths() {
                        match set_startup_enabled(startup_toggle, &daemon_exe) {
                            Ok(()) => {
                                self.startup_on = startup_toggle;
                            }
                            Err(e) => self.toast = Some((e, Instant::now())),
                        }
                    }
                }
            },
        );

        let mut ctx_toggle = self.context_menu_on;
        settings_card(
            ui,
            "Explorer Right-Click Menu (File Locksmith & Image Resizer)",
            "Right-click any file/folder -> 'Unlock with File Locksmith' or 'Resize with Image Resizer'.",
            |ui| {
                if fluent_toggle(ui, &mut ctx_toggle).changed() {
                    if let Ok((_, gui_exe)) = sibling_exe_paths() {
                        match set_context_menu_enabled(ctx_toggle, &gui_exe) {
                            Ok(()) => {
                                self.context_menu_on = ctx_toggle;
                            }
                            Err(e) => self.toast = Some((e, Instant::now())),
                        }
                    }
                }
            },
        );

        ui.add_space(8.0);
        ui.strong("Active Modules (13 Utilities)");
        ui.add_space(6.0);

        let mut changed = false;
        let mut nav_to: Option<Page> = None;

        settings_card_with_icon(ui, self.icon_tex(AppIcon::ColorPicker), "Color Picker", "Live pixel-grid loupe + circular HSV Color Wheel.", |ui| {
            keycap_row(ui, &["Win", "Shift", "C"]);
            if ui.button("Pick").clicked() {
                dispatch_color_picker();
            }
            if fluent_toggle(ui, &mut self.config.color_picker_enabled).changed() {
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::AlwaysOnTop), "Always On Top", "Pin window + PowerToys sound + custom border thickness.", |ui| {
            keycap_row(ui, &["Win", "~"]);
            if fluent_toggle(ui, &mut self.config.always_on_top_enabled).changed() {
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::FindMyMouse), "Find My Mouse", "144Hz dirty-rect spotlight overlay.", |ui| {
            keycap_row(ui, &["2x Ctrl"]);
            if ui.button("Test").clicked() {
                dispatch_find_my_mouse();
            }
            if fluent_toggle(ui, &mut self.config.find_my_mouse_enabled).changed() {
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::MouseHighlighter), "Mouse Highlighter", "Customizable 144Hz click highlights.", |ui| {
            keycap_row(ui, &["Win", "Shift", "H"]);
            if fluent_toggle(ui, &mut self.config.mouse_highlighter_enabled).changed() {
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::TextExtractor), "Text Extractor", "Native Windows.Media.Ocr screen-snip.", |ui| {
            keycap_row(ui, &["Win", "Shift", "T"]);
            if ui.button("Snip").clicked() {
                dispatch_text_extractor();
            }
            if fluent_toggle(ui, &mut self.config.text_extractor_enabled).changed() {
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::FileLocksmith), "File Locksmith", "Find & terminate processes locking files via Explorer right-click.", |ui| {
            if ui.button("Open").clicked() {
                nav_to = Some(Page::FileLocksmith);
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::ImageResizer), "Image Resizer", "Batch resize images via Explorer right-click or presets.", |ui| {
            if ui.button("Open").clicked() {
                nav_to = Some(Page::ImageResizer);
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::PowerRename), "PowerRename", "Bulk regex & plain-text rename with live preview & undo.", |ui| {
            if ui.button("Open").clicked() {
                nav_to = Some(Page::PowerRename);
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::ScreenRuler), "Screen Ruler", "Pixel-tolerance edge-detect & box ruler.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "M"]);
            if ui.button("Measure").clicked() {
                dispatch_screen_ruler();
            }
            if fluent_toggle(ui, &mut self.config.screen_ruler_enabled).changed() {
                changed = true;
            }
        });

        let mut is_awake = matches!(self.config.awake_mode, AwakeMode::Indefinite);
        settings_card_with_icon(ui, self.icon_tex(AppIcon::Awake), "Awake", "Keep PC & screen awake without altering your Windows power plan.", |ui| {
            if fluent_toggle(ui, &mut is_awake).changed() {
                self.config.awake_mode = if is_awake {
                    AwakeMode::Indefinite
                } else {
                    AwakeMode::Off
                };
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::LightSwitch), "Light Switch", "Toggle Windows 11 System & App Dark/Light mode.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "D"]);
            if fluent_toggle(ui, &mut self.config.light_switch_enabled).changed() {
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::ShortcutGuide), "Shortcut Guide", "Full-screen cheat-sheet overlay for Windows 11 & RustyToys.", |ui| {
            keycap_row(ui, &["Win", "Shift", "/"]);
            if ui.button("Show").clicked() {
                dispatch_shortcut_guide();
            }
            if fluent_toggle(ui, &mut self.config.shortcut_guide_enabled).changed() {
                changed = true;
            }
        });

        settings_card_with_icon(ui, self.icon_tex(AppIcon::PastePlain), "Paste as Plain Text", "Strip rich text formatting on paste.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Alt", "V"]);
            if fluent_toggle(ui, &mut self.config.paste_plain_enabled).changed() {
                changed = true;
            }
        });

        if let Some(target) = nav_to {
            self.page = target;
        }
        if changed {
            self.save_config();
        }
    }

    fn ensure_wheel_texture(&mut self, ctx: &egui::Context, val_pct: f32) -> egui::TextureId {
        let v_byte = (val_pct.clamp(5.0, 100.0) * 2.55).round() as u8;
        if self.wheel_texture.is_none() || (self.wheel_cached_v as i16 - v_byte as i16).abs() >= 2 {
            let size = 184usize;
            let center = (size as f32 - 1.0) * 0.5;
            let radius = center - 2.0;
            let mut rgba = vec![0u8; size * size * 4];
            for y in 0..size {
                for x in 0..size {
                    let dx = x as f32 - center;
                    let dy = y as f32 - center;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let idx = (y * size + x) * 4;
                    if dist <= radius + 1.0 {
                        let mut angle = dy.atan2(dx).to_degrees();
                        if angle < 0.0 {
                            angle += 360.0;
                        }
                        let sat = ((dist / radius) * 100.0).clamp(0.0, 100.0);
                        let c = Rgb::from_hsv(Hsv {
                            h: angle,
                            s: sat,
                            v: val_pct.clamp(5.0, 100.0),
                        });
                        let alpha = ((radius + 1.0 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                        rgba[idx] = c.r;
                        rgba[idx + 1] = c.g;
                        rgba[idx + 2] = c.b;
                        rgba[idx + 3] = alpha;
                    }
                }
            }
            let img = egui::ColorImage::from_rgba_unmultiplied([size, size], &rgba);
            self.wheel_cached_v = v_byte;
            self.wheel_texture = Some(ctx.load_texture(
                "hsv_color_wheel",
                img,
                egui::TextureOptions::LINEAR,
            ));
        }
        self.wheel_texture.as_ref().unwrap().id()
    }

    fn render_color_picker(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            if let Some(tid) = self.icon_tex(AppIcon::ColorPicker) {
                ui.add(egui::Image::new((tid, egui::vec2(28.0, 28.0))));
                ui.add_space(4.0);
            }
            let pick_btn = egui::Button::new(
                egui::RichText::new("Pick a color")
                    .strong()
                    .color(egui::Color32::from_rgb(16, 16, 16)),
            )
            .fill(ACCENT_CYAN)
            .min_size(egui::vec2(105.0, 32.0));
            if ui.add(pick_btn).clicked() {
                dispatch_color_picker();
            }
            ui.add_space(6.0);
            keycap_row(ui, &["Win", "Shift", "C"]);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.compact_popup && ui.button("All Settings").clicked() {
                    self.compact_popup = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(880.0, 610.0)));
                }
                if ui
                    .selectable_label(self.show_format_settings, "Settings & Formats")
                    .clicked()
                {
                    self.show_format_settings = !self.show_format_settings;
                }
            });
        });
        ui.add_space(8.0);

        // 20-color History strip
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                let hist = self.config.color_history.clone();
                let mut picked_hist: Option<Rgb> = None;
                for arr in hist {
                    let c = Rgb::from_array(arr);
                    let is_curr = c == self.active_color;
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                    let painter = ui.painter();
                    painter.circle_filled(
                        rect.center(),
                        11.0,
                        egui::Color32::from_rgb(c.r, c.g, c.b),
                    );
                    painter.circle_stroke(
                        rect.center(),
                        11.5,
                        egui::Stroke::new(
                            if is_curr { 2.2_f32 } else { 1.0_f32 },
                            if is_curr {
                                egui::Color32::WHITE
                            } else {
                                egui::Color32::from_rgb(80, 80, 80)
                            },
                        ),
                    );
                    if resp.on_hover_text(c.to_hex()).clicked() {
                        picked_hist = Some(c);
                    }
                }
                if let Some(c) = picked_hist {
                    self.set_active_color(c);
                }
            });
        });
        ui.add_space(8.0);

        // 6-Shade Tonal Bar
        let shades = self.active_color.shades_6();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let each_w = ((ui.available_width() - 15.0) / 6.0).max(46.0);
            for (idx, shade) in shades.iter().enumerate() {
                let fill = egui::Color32::from_rgb(shade.r, shade.g, shade.b);
                let fg = if shade.prefers_dark_text() {
                    egui::Color32::from_rgb(20, 20, 20)
                } else {
                    egui::Color32::WHITE
                };
                let label = if idx == 2 {
                    format!("[ {} ]", shade.to_hex())
                } else {
                    shade.to_hex()
                };
                let btn = egui::Button::new(egui::RichText::new(label).color(fg).size(11.5))
                    .fill(fill)
                    .corner_radius(6.0)
                    .min_size(egui::vec2(each_w, 40.0));
                if ui.add(btn).clicked() {
                    self.set_active_color(*shade);
                }
            }
        });
        ui.add_space(10.0);

        if self.show_format_settings {
            self.render_color_picker_settings_drawer(ui);
            return;
        }

        ui.columns(2, |cols| {
            egui::Frame::NONE
                .fill(CARD_BG)
                .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                .corner_radius(8.0)
                .inner_margin(10.0)
                .show(&mut cols[0], |ui| {
                    ui.vertical_centered(|ui| {
                        let tex_id = self.ensure_wheel_texture(ctx, self.active_hsv.v);
                        let wheel_sz = egui::vec2(172.0, 172.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(wheel_sz, egui::Sense::click_and_drag());
                        ui.painter().image(
                            tex_id,
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                        let center = rect.center();
                        let radius = wheel_sz.x * 0.5 - 3.0;
                        if (resp.clicked() || resp.dragged())
                            && let Some(pos) = resp.interact_pointer_pos()
                        {
                            let dx = pos.x - center.x;
                            let dy = pos.y - center.y;
                            let mut angle = dy.atan2(dx).to_degrees();
                            if angle < 0.0 {
                                angle += 360.0;
                            }
                            let sat = (((dx * dx + dy * dy).sqrt() / radius) * 100.0)
                                .clamp(0.0, 100.0);
                            self.active_hsv.h = angle;
                            self.active_hsv.s = sat;
                            self.active_color = Rgb::from_hsv(self.active_hsv);
                            self.hex_input = self.active_color.to_hex();
                        }
                        let rad_ang = self.active_hsv.h.to_radians();
                        let r_dist = (self.active_hsv.s / 100.0) * radius;
                        let thumb = egui::pos2(
                            center.x + rad_ang.cos() * r_dist,
                            center.y + rad_ang.sin() * r_dist,
                        );
                        ui.painter().circle_stroke(
                            thumb,
                            6.5,
                            egui::Stroke::new(2.2_f32, egui::Color32::WHITE),
                        );
                        ui.painter().circle_stroke(
                            thumb,
                            8.0,
                            egui::Stroke::new(1.0_f32, egui::Color32::BLACK),
                        );

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Brightness").size(12.0).color(MUTED_TEXT));
                            if ui
                                .add(
                                    egui::Slider::new(&mut self.active_hsv.v, 5.0..=100.0)
                                        .show_value(false),
                                )
                                .changed()
                            {
                                self.active_color = Rgb::from_hsv(self.active_hsv);
                                self.hex_input = self.active_color.to_hex();
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("HEX").size(12.0).color(MUTED_TEXT));
                            if ui
                                .add(egui::TextEdit::singleline(&mut self.hex_input).desired_width(92.0))
                                .changed()
                                && let Some(parsed) = Rgb::from_hex(&self.hex_input)
                            {
                                self.active_color = parsed;
                                self.active_hsv = parsed.to_hsv();
                            }
                        });
                    });
                });

            let visible = self.config.color_picker_visible_formats.clone();
            let with_hash = self.config.color_picker_hex_with_hash;
            let mut copy_req: Option<(String, &'static str)> = None;
            egui::ScrollArea::vertical().show(&mut cols[1], |ui| {
                for fmt in visible {
                    let val = self.active_color.format(fmt, with_hash);
                    egui::Frame::NONE
                        .fill(CARD_BG)
                        .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                        .corner_radius(7.0)
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(fmt.label())
                                        .size(12.0)
                                        .color(MUTED_TEXT)
                                        .strong(),
                                );
                                ui.add_space(6.0);
                                ui.monospace(egui::RichText::new(&val).size(13.5).color(egui::Color32::WHITE));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Copy").clicked() {
                                            copy_req = Some((val.clone(), fmt.label()));
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(5.0);
                }
            });
            if let Some((text, label)) = copy_req {
                self.copy_to_clipboard(&text, label);
            }
        });
    }

    fn render_color_picker_settings_drawer(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        settings_card(
            ui,
            "Activation Behavior (Win + Shift + C)",
            "Choose what happens when you press Win + Shift + C.",
            |ui| {
                egui::ComboBox::from_id_salt("cp_act")
                    .selected_text(match self.config.color_picker_activation {
                        ColorActivationAction::PickAndOpenEditor => "Pick a color and open editor",
                        ColorActivationAction::PickOnly => "Only pick a color (0 GUI RAM!)",
                        ColorActivationAction::OpenEditorOnly => "Open editor only",
                    })
                    .show_ui(ui, |ui| {
                        for (val, text) in [
                            (ColorActivationAction::PickAndOpenEditor, "Pick a color and open editor"),
                            (ColorActivationAction::PickOnly, "Only pick a color (0 GUI RAM!)"),
                            (ColorActivationAction::OpenEditorOnly, "Open editor only"),
                        ] {
                            if ui
                                .selectable_value(&mut self.config.color_picker_activation, val, text)
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    });
            },
        );
        settings_card(ui, "Default Copied Format", "Auto-copied on click.", |ui| {
            egui::ComboBox::from_id_salt("cp_def_fmt")
                .selected_text(self.config.color_picker_default_format.label())
                .show_ui(ui, |ui| {
                    for fmt in ColorFormat::ALL {
                        if ui
                            .selectable_value(
                                &mut self.config.color_picker_default_format,
                                fmt,
                                fmt.label(),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });
        settings_card(ui, "Include leading # in HEX", "Toggle #RRGGBB vs rrggbb.", |ui| {
            if fluent_toggle(ui, &mut self.config.color_picker_hex_with_hash).changed() {
                changed = true;
            }
        });

        ui.strong("Visible Formats (16 PowerToys v2.1 Color Spaces)");
        ui.add_space(4.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            for fmt in ColorFormat::ALL {
                let mut vis = self.config.is_format_visible(fmt);
                let sample = self.active_color.format(fmt, self.config.color_picker_hex_with_hash);
                settings_card(ui, fmt.label(), &sample, |ui| {
                    if fluent_toggle(ui, &mut vis).changed() {
                        self.config.toggle_format_visible(fmt);
                        changed = true;
                    }
                });
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_always_on_top(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(
            ui,
            self.icon_tex(AppIcon::AlwaysOnTop),
            "Always On Top",
            "Pins active window with exact PowerToys pin/unpin WAV sounds and configurable border thickness.",
        );
        let mut changed = false;
        settings_card(ui, "Enable Always On Top", "Supports both Win + ~ and Win + Ctrl + T.", |ui| {
            keycap_row(ui, &["Win", "~"]);
            if fluent_toggle(ui, &mut self.config.always_on_top_enabled).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Show Colored Window Border", "Click-through rounded frame tracking the pinned window.", |ui| {
            let mut col = egui::Color32::from_rgb(
                self.config.always_on_top_color[0],
                self.config.always_on_top_color[1],
                self.config.always_on_top_color[2],
            );
            if ui.color_edit_button_srgba(&mut col).changed() {
                self.config.always_on_top_color = [col.r(), col.g(), col.b()];
                changed = true;
            }
            if fluent_toggle(ui, &mut self.config.always_on_top_border).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Border Thickness (px)", "1 px uses native DWM; 2-16 px renders a rounded frame.", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.always_on_top_thickness, 1..=16))
                .changed()
            {
                changed = true;
            }
        });
        settings_card(ui, "Border Opacity (%)", "PowerToys default: 84-88%", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.always_on_top_opacity_pct, 25..=100))
                .changed()
            {
                changed = true;
            }
        });
        settings_card(ui, "Play PowerToys Pin / Unpin Sound", "Uses Speech On.wav / Speech Sleep.wav (exact AlwaysOnTop.exe sounds).", |ui| {
            if fluent_toggle(ui, &mut self.config.always_on_top_sound).changed() {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_find_my_mouse(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(
            ui,
            self.icon_tex(AppIcon::FindMyMouse),
            "Find My Mouse (144Hz Dirty-Rect Engine)",
            "Updates only the small cursor bounding rect via UpdateLayeredWindowIndirect (~60x faster).",
        );
        let mut changed = false;
        settings_card(ui, "Enable Find My Mouse", "Trigger via 2x Left Ctrl, Shake, or Win+Shift+F.", |ui| {
            if ui.button("Test Spotlight").clicked() {
                dispatch_find_my_mouse();
            }
            if fluent_toggle(ui, &mut self.config.find_my_mouse_enabled).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Activation Method", "UIPI-safe — works over elevated apps.", |ui| {
            egui::ComboBox::from_id_salt("fmm_act")
                .selected_text(match self.config.find_my_mouse_activation {
                    FindMouseActivation::DoubleLeftCtrl => "Press Left Ctrl twice",
                    FindMouseActivation::ShakeMouse => "Shake mouse",
                    FindMouseActivation::ShortcutOnly => "Win + Shift + F only",
                })
                .show_ui(ui, |ui| {
                    for (v, lbl) in [
                        (FindMouseActivation::DoubleLeftCtrl, "Press Left Ctrl twice"),
                        (FindMouseActivation::ShakeMouse, "Shake mouse"),
                        (FindMouseActivation::ShortcutOnly, "Win + Shift + F only"),
                    ] {
                        if ui
                            .selectable_value(&mut self.config.find_my_mouse_activation, v, lbl)
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });
        settings_card(ui, "Spotlight Radius (px)", "Clear inner circle radius.", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_radius, 50..=260))
                .changed()
            {
                changed = true;
            }
        });
        settings_card(ui, "Backdrop Darkness (%)", "Default: 50%", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_opacity_pct, 15..=90))
                .changed()
            {
                changed = true;
            }
        });
        settings_card(ui, "Zoom-in Animation Duration (ms)", "Lower = snappier (40 ms = near-instant).", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_anim_ms, 40..=600))
                .changed()
            {
                changed = true;
            }
        });
        settings_card(ui, "Initial Zoom Multiplier", "Starting zoom factor before easing in.", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_initial_zoom, 1.0..=9.0))
                .changed()
            {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_mouse_highlighter(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(
            ui,
            self.icon_tex(AppIcon::MouseHighlighter),
            "Mouse Highlighter",
            "144Hz dirty-rect click highlighter with customizable colors, opacity, style, and easing smoothness.",
        );
        let mut changed = false;
        let mut live_active = is_highlighter_active();

        settings_card(ui, "Toggle Active Session Now", "Press Win + Shift + H anywhere to toggle while working.", |ui| {
            keycap_row(ui, &["Win", "Shift", "H"]);
            if fluent_toggle(ui, &mut live_active).changed() {
                let _ = toggle_mouse_highlighter(current_cfg);
            }
        });

        settings_card(ui, "Left-Click & Right-Click Colors", "Customize primary and secondary click colors.", |ui| {
            let mut r_col = egui::Color32::from_rgb(
                self.config.highlighter_right_color[0],
                self.config.highlighter_right_color[1],
                self.config.highlighter_right_color[2],
            );
            if ui.color_edit_button_srgba(&mut r_col).changed() {
                self.config.highlighter_right_color = [r_col.r(), r_col.g(), r_col.b()];
                changed = true;
            }
            ui.label("Right:");
            let mut l_col = egui::Color32::from_rgb(
                self.config.highlighter_left_color[0],
                self.config.highlighter_left_color[1],
                self.config.highlighter_left_color[2],
            );
            if ui.color_edit_button_srgba(&mut l_col).changed() {
                self.config.highlighter_left_color = [l_col.r(), l_col.g(), l_col.b()];
                changed = true;
            }
            ui.label("Left:");
        });

        settings_card(ui, "Highlight Visual Style", "Choose disc, soft glow, or expanding ripple ring.", |ui| {
            egui::ComboBox::from_id_salt("mh_style")
                .selected_text(self.config.highlighter_style.label())
                .show_ui(ui, |ui| {
                    for st in HighlighterStyle::ALL {
                        if ui
                            .selectable_value(&mut self.config.highlighter_style, st, st.label())
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
        });

        settings_card(ui, "Highlight Opacity (%)", "Peak alpha on click.", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.highlighter_opacity_pct, 10..=100))
                .changed()
            {
                changed = true;
            }
        });

        settings_card(ui, "Highlight Radius (px)", "Base click circle size.", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.highlighter_radius, 10..=100))
                .changed()
            {
                changed = true;
            }
        });

        settings_card(ui, "Fade Duration (ms)", "How long each click ripple lingers.", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.highlighter_fade_ms, 120..=1600))
                .changed()
            {
                changed = true;
            }
        });

        settings_card(
            ui,
            "Animation Easing Smoothness",
            "1 = Linear, 2 = Smooth Quadratic, 3 = Silky Cubic, 4 = Snappy Quartic.",
            |ui| {
                if ui
                    .add(egui::Slider::new(&mut self.config.highlighter_smoothness, 1..=4))
                    .changed()
                {
                    changed = true;
                }
            },
        );

        if changed {
            self.save_config();
        }
    }

    fn render_awake(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(ui, self.icon_tex(AppIcon::Awake), "Awake", "Prevent Windows from sleeping without touching your power plan.");
        let mut changed = false;
        let mut is_indef = matches!(self.config.awake_mode, AwakeMode::Indefinite);
        settings_card(ui, "Keep Awake Indefinitely", "Enforced by rustytoysd.exe in the background.", |ui| {
            if fluent_toggle(ui, &mut is_indef).changed() {
                self.config.awake_mode = if is_indef {
                    AwakeMode::Indefinite
                } else {
                    AwakeMode::Off
                };
                changed = true;
            }
        });
        settings_card(ui, "Keep Screen On", "Also keep monitors awake.", |ui| {
            if fluent_toggle(ui, &mut self.config.awake_keep_display_on).changed() {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_light_switch(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(ui, self.icon_tex(AppIcon::LightSwitch), "Light Switch", "Flip Windows 11 System & Apps between Dark and Light mode.");
        let mut changed = false;
        settings_card(ui, "Enable Light Switch Shortcut", "Win + Ctrl + Shift + D", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "D"]);
            if fluent_toggle(ui, &mut self.config.light_switch_enabled).changed() {
                changed = true;
            }
        });
        if ui.button("Toggle Windows Dark / Light Theme Now").clicked() {
            match toggle_windows_light_dark() {
                Ok(light) => self.show_toast(format!(
                    "Windows theme switched to {}",
                    if light { "Light" } else { "Dark" }
                )),
                Err(e) => self.show_toast(e),
            }
        }
        if changed {
            self.save_config();
        }
    }

    fn render_screen_ruler(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(ui, self.icon_tex(AppIcon::ScreenRuler), "Screen Ruler", "Live edge-detection crosshairs (#FF4500) & rectangular pixel ruler.");
        let mut changed = false;
        settings_card(ui, "Enable Screen Ruler", "Click while measuring to copy W x H to clipboard.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "M"]);
            if ui.button("Launch Ruler").clicked() {
                dispatch_screen_ruler();
            }
            if fluent_toggle(ui, &mut self.config.screen_ruler_enabled).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Edge Detection Pixel Tolerance", "Default: 30", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.screen_ruler_tolerance, 5..=120))
                .changed()
            {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_shortcut_guide(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(ui, self.icon_tex(AppIcon::ShortcutGuide), "Shortcut Guide", "Full-screen cheat-sheet overlay for Windows 11 & RustyToys.");
        let mut changed = false;
        settings_card(ui, "Enable Shortcut Guide", "Win + Shift + /", |ui| {
            keycap_row(ui, &["Win", "Shift", "/"]);
            if ui.button("Show Overlay").clicked() {
                dispatch_shortcut_guide();
            }
            if fluent_toggle(ui, &mut self.config.shortcut_guide_enabled).changed() {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_text_extractor(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(ui, self.icon_tex(AppIcon::TextExtractor), "Text Extractor", "Snip any screen area to copy text via native Windows.Media.Ocr.");
        let mut changed = false;
        settings_card(ui, "Enable Text Extractor", "Copies recognized text straight to clipboard.", |ui| {
            keycap_row(ui, &["Win", "Shift", "T"]);
            if ui.button("Snip Text Now").clicked() {
                dispatch_text_extractor();
            }
            if fluent_toggle(ui, &mut self.config.text_extractor_enabled).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Join OCR Lines Into Single Line", "Collapse line breaks.", |ui| {
            if fluent_toggle(ui, &mut self.config.text_extractor_single_line).changed() {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
        ui.add_space(6.0);
        ui.label("Scratchpad (paste with Ctrl+V to verify OCR):");
        ui.add_sized(
            egui::vec2(ui.available_width(), 180.0),
            egui::TextEdit::multiline(&mut self.last_ocr_text).font(egui::TextStyle::Monospace),
        );
    }

    fn render_file_locksmith(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let header_title = self
            .locksmith_target
            .as_ref()
            .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "File Locksmith".to_string());

        ui.horizontal(|ui| {
            if let Some(tid) = self.icon_tex(AppIcon::FileLocksmith) {
                ui.add(egui::Image::new((tid, egui::vec2(26.0, 26.0))));
                ui.add_space(4.0);
            }
            ui.label(
                egui::RichText::new(&header_title)
                    .size(21.0)
                    .strong()
                    .color(egui::Color32::WHITE),
            );
            if let Some(ms) = self.locksmith_elapsed_ms {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("{ms:.1} ms"))
                        .size(11.5)
                        .color(ACCENT_CYAN),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.compact_popup && ui.button("All Settings").clicked() {
                    self.compact_popup = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(880.0, 610.0)));
                }
                if let Some(target) = self.locksmith_target.clone()
                    && ui.button("Refresh").on_hover_text("Re-scan open kernel handles").clicked()
                {
                    self.run_locksmith_scan_instant(target, ctx);
                }
            });
        });

        if let Some(ref t) = self.locksmith_target {
            ui.label(
                egui::RichText::new(t.display().to_string())
                    .size(11.5)
                    .color(MUTED_TEXT),
            );
        } else {
            ui.label(
                egui::RichText::new(
                    "Right-click any file or folder in Explorer -> 'Unlock with File Locksmith', or pick below.",
                )
                .size(12.5)
                .color(MUTED_TEXT),
            );
        }
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            if ui.button("Select File...").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_file()
            {
                self.run_locksmith_scan_instant(p, ctx);
            }
            if ui.button("Select Folder...").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.run_locksmith_scan_instant(p, ctx);
            }
        });
        ui.add_space(10.0);

        if self.locksmith_results.is_empty() {
            egui::Frame::NONE
                .fill(CARD_BG)
                .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("No locking processes found — this file or folder is unlocked.")
                            .size(13.5)
                            .color(MUTED_TEXT),
                    );
                });
            return;
        }

        enum LockAction {
            KillGroup(Vec<u32>, String),
            KillSinglePid(u32),
            ToggleExpand(String),
        }
        let mut action: Option<LockAction> = None;
        let fallback_icon = self.icon_tex(AppIcon::FileLocksmith);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for p in &self.locksmith_results {
                let icon_key = if !p.exe_path.is_empty() {
                    p.exe_path.to_lowercase()
                } else {
                    p.name.to_lowercase()
                };
                let app_icon_tid = self
                    .locksmith_app_icons
                    .get(&icon_key)
                    .map(egui::TextureHandle::id)
                    .or(fallback_icon);
                let expanded = self.locksmith_expanded.contains(&icon_key);

                egui::Frame::NONE
                    .fill(CARD_BG)
                    .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(tid) = app_icon_tid {
                                ui.add(egui::Image::new((tid, egui::vec2(24.0, 24.0))));
                                ui.add_space(6.0);
                            }
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&p.name)
                                        .size(14.5)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                );
                                let sub = if p.pids.len() == 1 {
                                    format!(
                                        "PID {}  •  {} locked path{}",
                                        p.pid,
                                        p.locked_paths.len(),
                                        if p.locked_paths.len() == 1 { "" } else { "s" }
                                    )
                                } else {
                                    format!(
                                        "{} processes  •  {} locked path{}",
                                        p.pids.len(),
                                        p.locked_paths.len(),
                                        if p.locked_paths.len() == 1 { "" } else { "s" }
                                    )
                                };
                                ui.label(egui::RichText::new(sub).size(11.5).color(MUTED_TEXT));
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let chev = if expanded { "▴" } else { "▾" };
                                if ui
                                    .add(
                                        egui::Button::new(egui::RichText::new(chev).size(13.0))
                                            .min_size(egui::vec2(28.0, 30.0)),
                                    )
                                    .on_hover_text("Show PIDs & locked paths")
                                    .clicked()
                                {
                                    action = Some(LockAction::ToggleExpand(icon_key.clone()));
                                }

                                let end_btn = egui::Button::new(
                                    egui::RichText::new("End task")
                                        .size(13.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(egui::Color32::from_rgb(56, 56, 60))
                                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(76, 76, 82)))
                                .min_size(egui::vec2(96.0, 30.0));
                                if ui.add(end_btn).clicked() {
                                    action = Some(LockAction::KillGroup(p.pids.clone(), p.name.clone()));
                                }
                            });
                        });

                        if expanded {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(4.0);
                            if !p.exe_path.is_empty() {
                                ui.label(
                                    egui::RichText::new(format!("Executable: {}", p.exe_path))
                                        .size(11.5)
                                        .color(MUTED_TEXT),
                                );
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new("PIDs:").size(11.5).strong());
                                for &single_pid in &p.pids {
                                    if ui
                                        .small_button(format!("PID {single_pid}  ✕"))
                                        .on_hover_text("Terminate only this PID")
                                        .clicked()
                                    {
                                        action = Some(LockAction::KillSinglePid(single_pid));
                                    }
                                }
                            });
                            ui.add_space(4.0);
                            for lp in p.locked_paths.iter().take(12) {
                                ui.monospace(egui::RichText::new(lp).size(11.0).color(egui::Color32::from_rgb(205, 205, 210)));
                            }
                            if p.locked_paths.len() > 12 {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "... and {} more locked path(s)",
                                        p.locked_paths.len() - 12
                                    ))
                                    .size(11.0)
                                    .color(MUTED_TEXT),
                                );
                            }
                        }
                    });
                ui.add_space(6.0);
            }
        });

        match action {
            Some(LockAction::ToggleExpand(k)) => {
                if !self.locksmith_expanded.remove(&k) {
                    self.locksmith_expanded.insert(k);
                }
            }
            Some(LockAction::KillGroup(pids, app_name)) => match kill_process_group(&pids, &app_name) {
                Ok(n) => {
                    self.show_toast(format!("Ended {app_name} ({n} process{})", if n == 1 { "" } else { "es" }));
                    std::thread::sleep(Duration::from_millis(60));
                    if let Some(t) = self.locksmith_target.clone() {
                        self.run_locksmith_scan_instant(t, ctx);
                    }
                }
                Err(e) => self.show_toast(e),
            },
            Some(LockAction::KillSinglePid(pid)) => match kill_process(pid) {
                Ok(()) => {
                    self.show_toast(format!("Terminated PID {pid}"));
                    std::thread::sleep(Duration::from_millis(60));
                    if let Some(t) = self.locksmith_target.clone() {
                        self.run_locksmith_scan_instant(t, ctx);
                    }
                }
                Err(e) => self.show_toast(e),
            },
            None => {}
        }
    }

    fn render_image_resizer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header_with_icon(ui, self.icon_tex(AppIcon::ImageResizer), "Image Resizer", "Batch resize images via Explorer right-click or file picker.");
        ui.horizontal(|ui| {
            if ui.button("Add Images...").clicked()
                && let Some(files) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                    .pick_files()
            {
                self.resizer_files = files;
            }
            if !self.resizer_files.is_empty() && ui.button("Clear").clicked() {
                self.resizer_files.clear();
            }
            ui.label(format!("{} selected", self.resizer_files.len()));
        });
        ui.add_space(8.0);

        settings_card(ui, "Size Preset", "Writes <name>_<preset>.<ext> next to originals.", |ui| {
            egui::ComboBox::from_id_salt("ir_preset")
                .selected_text(self.resizer_preset.label())
                .show_ui(ui, |ui| {
                    for p in ResizePreset::ALL {
                        ui.selectable_value(&mut self.resizer_preset, p, p.label());
                    }
                });
        });

        if self.resizer_preset == ResizePreset::Custom {
            settings_card(ui, "Custom Dimensions (px)", "Default: 135 x 89", |ui| {
                ui.add(egui::DragValue::new(&mut self.resizer_custom_w).range(16..=8192).prefix("W: "));
                ui.add(egui::DragValue::new(&mut self.resizer_custom_h).range(16..=8192).prefix("H: "));
            });
        }

        let keep = &mut self.resizer_keep_aspect;
        settings_card(ui, "Preserve Aspect Ratio", "Fit within target dimensions.", |ui| {
            let _ = fluent_toggle(ui, keep);
        });

        if ui
            .add_enabled(
                !self.resizer_busy && !self.resizer_files.is_empty(),
                egui::Button::new("Resize Selected Images"),
            )
            .clicked()
        {
            self.resizer_busy = true;
            let files = self.resizer_files.clone();
            let (w, h) = self
                .resizer_preset
                .dimensions()
                .unwrap_or((self.resizer_custom_w, self.resizer_custom_h));
            let suffix = self.resizer_preset.suffix().to_string();
            let keep_aspect = self.resizer_keep_aspect;
            let tx = self.worker_tx.clone();
            let ctx_clone = ctx.clone();
            thread::spawn(move || {
                let res = resize_batch(&files, w, h, keep_aspect, &suffix);
                let _ = tx.send(WorkerMsg::ResizeDone(res));
                ctx_clone.request_repaint();
            });
        }

        if !self.resizer_log.is_empty() {
            ui.add_space(8.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                for l in &self.resizer_log {
                    ui.monospace(l);
                }
            });
        }
    }

    fn render_power_rename(&mut self, ui: &mut egui::Ui) {
        page_header_with_icon(ui, self.icon_tex(AppIcon::PowerRename), "PowerRename", "Bulk regex & plain-text rename with live preview and Undo.");
        ui.horizontal(|ui| {
            if ui.button("Select Files...").clicked()
                && let Some(files) = rfd::FileDialog::new().pick_files()
            {
                self.rename_files = files;
            }
            if ui.button("Add Folder Files...").clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
                && let Ok(rd) = std::fs::read_dir(dir)
            {
                self.rename_files = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file())
                    .collect();
            }
            if !self.rename_last_undo.is_empty() && ui.button("Undo Last Rename").clicked() {
                match undo_renames(&self.rename_last_undo) {
                    Ok(n) => {
                        self.rename_files =
                            self.rename_last_undo.iter().map(|(o, _)| o.clone()).collect();
                        self.rename_last_undo.clear();
                        self.show_toast(format!("Reverted {n} file(s)"));
                    }
                    Err(e) => self.show_toast(e),
                }
            }
        });
        ui.add_space(8.0);

        egui::Frame::NONE
            .fill(CARD_BG)
            .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
            .corner_radius(8.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Search:");
                    ui.text_edit_singleline(&mut self.rename_opts.search);
                    ui.label("Replace:");
                    ui.text_edit_singleline(&mut self.rename_opts.replace);
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.rename_opts.use_regex, "Regex");
                    ui.checkbox(&mut self.rename_opts.match_all, "Match All");
                    ui.checkbox(&mut self.rename_opts.case_sensitive, "Case Sensitive");
                    ui.checkbox(&mut self.rename_opts.enumerate, "Enumerate (1), (2)");
                    egui::ComboBox::from_id_salt("pr_scope")
                        .selected_text(self.rename_opts.scope.label())
                        .show_ui(ui, |ui| {
                            for sc in RenameScope::ALL {
                                ui.selectable_value(&mut self.rename_opts.scope, sc, sc.label());
                            }
                        });
                    egui::ComboBox::from_id_salt("pr_case")
                        .selected_text(self.rename_opts.case_transform.label())
                        .show_ui(ui, |ui| {
                            for ct in CaseTransform::ALL {
                                ui.selectable_value(
                                    &mut self.rename_opts.case_transform,
                                    ct,
                                    ct.label(),
                                );
                            }
                        });
                });
            });

        ui.add_space(8.0);
        match preview_renames(&self.rename_files, &self.rename_opts) {
            Err(e) => {
                ui.colored_label(egui::Color32::from_rgb(255, 110, 110), e);
            }
            Ok(plans) => {
                let changed_n = plans.iter().filter(|p| p.changed).count();
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} file(s)  |  {} will be renamed",
                        plans.len(),
                        changed_n
                    ));
                    if ui
                        .add_enabled(changed_n > 0, egui::Button::new("Apply Rename"))
                        .clicked()
                    {
                        match apply_renames(&plans) {
                            Ok(applied) => {
                                let n = applied.len();
                                self.rename_files = applied.iter().map(|(_, r)| r.clone()).collect();
                                self.rename_last_undo = applied;
                                self.show_toast(format!("Renamed {n} file(s)"));
                            }
                            Err(e) => self.show_toast(e),
                        }
                    }
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("pr_preview_grid")
                        .striped(true)
                        .num_columns(2)
                        .min_col_width(220.0)
                        .show(ui, |ui| {
                            ui.strong("Original");
                            ui.strong("Renamed");
                            ui.end_row();
                            for p in &plans {
                                let orig_name = p
                                    .original
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                let new_name = p
                                    .renamed
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                ui.monospace(orig_name);
                                if p.changed {
                                    ui.colored_label(ACCENT_CYAN, new_name);
                                } else {
                                    ui.label(egui::RichText::new(new_name).color(MUTED_TEXT));
                                }
                                ui.end_row();
                            }
                        });
                });
            }
        }
    }
}

impl eframe::App for RustyToysApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_workers();
        if self.compact_popup && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if !self.compact_popup {
            egui::SidePanel::left("winui_sidebar")
                .resizable(false)
                .exact_width(196.0)
                .frame(
                    egui::Frame::NONE
                        .fill(BG_MICA)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(45, 45, 45))),
                )
                .show(ctx, |ui| {
                    self.render_sidebar(ui);
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG_MICA)
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.page {
                    Page::Dashboard => self.render_dashboard(ui),
                    Page::ColorPicker => self.render_color_picker(ui, ctx),
                    Page::Awake => self.render_awake(ui),
                    Page::LightSwitch => self.render_light_switch(ui),
                    Page::ScreenRuler => self.render_screen_ruler(ui),
                    Page::ShortcutGuide => self.render_shortcut_guide(ui),
                    Page::AlwaysOnTop => self.render_always_on_top(ui),
                    Page::FindMyMouse => self.render_find_my_mouse(ui),
                    Page::MouseHighlighter => self.render_mouse_highlighter(ui),
                    Page::TextExtractor => self.render_text_extractor(ui),
                    Page::FileLocksmith => self.render_file_locksmith(ui, ctx),
                    Page::ImageResizer => self.render_image_resizer(ui, ctx),
                    Page::PowerRename => self.render_power_rename(ui),
                });

                if let Some((ref msg, ts)) = self.toast {
                    if ts.elapsed() < Duration::from_millis(2600) {
                        egui::Area::new(egui::Id::new("fluent_toast"))
                            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -14.0))
                            .show(ctx, |ui| {
                                egui::Frame::NONE
                                    .fill(egui::Color32::from_rgb(38, 48, 62))
                                    .stroke(egui::Stroke::new(1.0_f32, ACCENT_CYAN))
                                    .corner_radius(8.0)
                                    .inner_margin(egui::Margin::symmetric(14, 9))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(msg)
                                                .color(egui::Color32::WHITE)
                                                .size(13.0),
                                        );
                                    });
                            });
                    } else {
                        self.toast = None;
                    }
                }
            });
    }
}

fn nav_category(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(title)
                .size(11.0)
                .strong()
                .color(egui::Color32::from_rgb(135, 135, 140)),
        );
    });
    ui.add_space(3.0);
}

fn load_fluent_icons(ctx: &egui::Context) -> HashMap<AppIcon, egui::TextureHandle> {
    let mut map = HashMap::with_capacity(AppIcon::ALL.len());
    for ic in AppIcon::ALL {
        if let Ok(img) = image::load_from_memory(ic.png_bytes()) {
            let resized = image::imageops::resize(
                &img.into_rgba8(),
                64,
                64,
                image::imageops::FilterType::Lanczos3,
            );
            let col = egui::ColorImage::from_rgba_unmultiplied([64, 64], resized.as_raw());
            let tex = ctx.load_texture(format!("icon_{ic:?}"), col, egui::TextureOptions::LINEAR);
            map.insert(ic, tex);
        }
    }
    map
}

fn page_header_with_icon(
    ui: &mut egui::Ui,
    icon: Option<egui::TextureId>,
    title: &str,
    subtitle: &str,
) {
    ui.horizontal(|ui| {
        if let Some(tid) = icon {
            ui.add(egui::Image::new((tid, egui::vec2(34.0, 34.0))));
            ui.add_space(6.0);
        }
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .size(23.0)
                    .strong()
                    .color(egui::Color32::WHITE),
            );
            ui.add_space(2.0);
            ui.label(egui::RichText::new(subtitle).size(13.0).color(MUTED_TEXT));
        });
    });
    ui.add_space(14.0);
}

fn settings_card(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    right_controls: impl FnOnce(&mut egui::Ui),
) {
    settings_card_with_icon(ui, None, title, subtitle, right_controls);
}

fn settings_card_with_icon(
    ui: &mut egui::Ui,
    icon: Option<egui::TextureId>,
    title: &str,
    subtitle: &str,
    right_controls: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::NONE
        .fill(CARD_BG)
        .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(tid) = icon {
                    ui.add(egui::Image::new((tid, egui::vec2(28.0, 28.0))));
                    ui.add_space(6.0);
                }
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .size(14.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                    );
                    if !subtitle.is_empty() {
                        ui.label(egui::RichText::new(subtitle).size(12.0).color(MUTED_TEXT));
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    right_controls(ui);
                });
            });
        });
    ui.add_space(6.0);
}

fn fluent_toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let desired = egui::vec2(40.0, 20.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
        let bg = if *on {
            ACCENT_CYAN
        } else {
            egui::Color32::from_rgb(45, 45, 45)
        };
        let border = if *on {
            ACCENT_CYAN
        } else {
            egui::Color32::from_rgb(145, 145, 145)
        };
        ui.painter().rect(
            rect,
            10.0,
            bg,
            egui::Stroke::new(1.2_f32, border),
            egui::StrokeKind::Inside,
        );
        let circle_x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), how_on);
        let knob_col = if *on {
            egui::Color32::from_rgb(18, 18, 18)
        } else {
            egui::Color32::from_rgb(215, 215, 215)
        };
        ui.painter()
            .circle_filled(egui::pos2(circle_x, rect.center().y), 6.0, knob_col);
    }
    resp
}

fn keycap_row(ui: &mut egui::Ui, keys: &[&str]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for k in keys {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgb(56, 56, 60))
                .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(84, 84, 90)))
                .corner_radius(4.0)
                .inner_margin(egui::Margin::symmetric(6, 3))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(*k)
                            .size(11.5)
                            .strong()
                            .color(egui::Color32::from_rgb(240, 240, 240)),
                    );
                });
        }
    });
}

fn apply_winui3_dark_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.window_fill = BG_MICA;
    v.panel_fill = BG_MICA;
    v.widgets.noninteractive.bg_fill = CARD_BG;
    v.widgets.inactive.bg_fill = egui::Color32::from_rgb(52, 52, 56);
    v.widgets.hovered.bg_fill = egui::Color32::from_rgb(64, 64, 70);
    v.widgets.active.bg_fill = ACCENT_CYAN;
    v.selection.bg_fill = egui::Color32::from_rgb(0, 103, 192);
    ctx.set_visuals(v);
}
