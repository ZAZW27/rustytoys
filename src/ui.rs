use crate::color::{ColorFormat, Hsv, Rgb};
use crate::config::{AppConfig, AwakeMode, ColorActivationAction, FindMouseActivation};
use crate::power_rename::{
    CaseTransform, PowerRenameOptions, RenameScope, apply_renames, preview_renames, undo_renames,
};
use crate::resizer::{ResizePreset, resize_batch};
use crate::win32::hotkeys::{
    UiNotification, dispatch_color_picker, dispatch_find_my_mouse, dispatch_screen_ruler,
    dispatch_shortcut_guide, dispatch_text_extractor, register_egui_context,
    registered_hotkeys_status, sync_runner_config, unhide_settings_hwnd,
};
use crate::win32::locksmith::{LockingProcess, find_locking_processes, kill_process};
use crate::win32::spotlight::{
    is_crosshairs_active, is_highlighter_active, toggle_mouse_crosshairs,
    toggle_mouse_highlighter,
};
use crate::win32::systools::{
    HostEntry, RegKeySection, apply_awake_state, parse_reg_content, read_system_hosts,
    toggle_windows_light_dark,
};
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const ACCENT_CYAN: egui::Color32 = egui::Color32::from_rgb(96, 205, 255); // Win11 #60CDFF
const BG_MICA: egui::Color32 = egui::Color32::from_rgb(32, 32, 32); // #202020
const CARD_BG: egui::Color32 = egui::Color32::from_rgb(43, 43, 43); // #2B2B2B
const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(58, 58, 58); // #3A3A3A
const MUTED_TEXT: egui::Color32 = egui::Color32::from_rgb(166, 166, 166);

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
    MouseExtras,
    TextExtractor,
    FileLocksmith,
    ImageResizer,
    PowerRename,
    HostsEditor,
    EnvVars,
    RegistryPreview,
}

enum WorkerMsg {
    LocksmithDone(PathBuf, Result<Vec<LockingProcess>, String>),
    ResizeDone(Vec<Result<PathBuf, String>>),
}

pub struct RustyToysApp {
    config: AppConfig,
    page: Page,
    allow_quit: bool,
    hotkey_rx: mpsc::Receiver<UiNotification>,
    worker_tx: mpsc::Sender<WorkerMsg>,
    worker_rx: mpsc::Receiver<WorkerMsg>,

    // Color Picker v2.1 state + circular HSV wheel texture
    active_color: Rgb,
    active_hsv: Hsv,
    hex_input: String,
    show_format_settings: bool,
    wheel_texture: Option<egui::TextureHandle>,
    wheel_cached_v: u8,
    picker_busy: bool,

    // Text Extractor
    last_ocr_text: String,
    ocr_busy: bool,

    // Screen Ruler
    last_measurement: String,

    // File Locksmith
    locksmith_target: Option<PathBuf>,
    locksmith_results: Vec<LockingProcess>,
    locksmith_busy: bool,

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

    // Hosts / Env / Registry Preview
    hosts_entries: Vec<HostEntry>,
    hosts_filter: String,
    env_filter: String,
    reg_path: Option<PathBuf>,
    reg_raw: String,
    reg_sections: Vec<RegKeySection>,

    toast: Option<(String, Instant)>,
}

impl RustyToysApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: AppConfig,
        hotkey_rx: mpsc::Receiver<UiNotification>,
        initial_page: Page,
        initial_locksmith: Option<PathBuf>,
        initial_resize: Vec<PathBuf>,
    ) -> Self {
        apply_winui3_dark_theme(&cc.egui_ctx);
        register_egui_context(cc.egui_ctx.clone());
        sync_runner_config(&config);
        apply_awake_state(config.awake_mode, config.awake_keep_display_on);

        let initial_color = config
            .color_history
            .first()
            .copied()
            .map(Rgb::from_array)
            .unwrap_or(Rgb::new(41, 158, 222));
        let active_hsv = initial_color.to_hsv();

        let (worker_tx, worker_rx) = mpsc::channel();
        let hosts_entries = read_system_hosts().unwrap_or_default();

        let mut app = Self {
            config,
            page: initial_page,
            allow_quit: false,
            hotkey_rx,
            worker_tx,
            worker_rx,
            active_color: initial_color,
            active_hsv,
            hex_input: initial_color.to_hex(),
            show_format_settings: false,
            wheel_texture: None,
            wheel_cached_v: 255,
            picker_busy: false,
            last_ocr_text: String::new(),
            ocr_busy: false,
            last_measurement: String::new(),
            locksmith_target: None,
            locksmith_results: Vec::new(),
            locksmith_busy: false,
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
            hosts_entries,
            hosts_filter: String::new(),
            env_filter: String::new(),
            reg_path: None,
            reg_raw: String::new(),
            reg_sections: Vec::new(),
            toast: None,
        };

        if let Some(target) = initial_locksmith {
            app.trigger_locksmith_scan(target, &cc.egui_ctx);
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
        sync_runner_config(&self.config);
        apply_awake_state(self.config.awake_mode, self.config.awake_keep_display_on);
        let _ = self.config.save();
    }

    fn set_active_color(&mut self, rgb: Rgb) {
        self.active_color = rgb;
        self.active_hsv = rgb.to_hsv();
        self.hex_input = rgb.to_hex();
    }

    fn bring_window_to_front(&self, ctx: &egui::Context) {
        unhide_settings_hwnd();
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn trigger_color_picker(&mut self, _ctx: &egui::Context) {
        dispatch_color_picker();
    }

    fn trigger_text_extractor(&mut self, _ctx: &egui::Context) {
        dispatch_text_extractor();
    }

    fn trigger_find_my_mouse(&self) {
        dispatch_find_my_mouse();
    }

    fn trigger_screen_ruler(&mut self, _ctx: &egui::Context) {
        dispatch_screen_ruler();
    }

    fn trigger_locksmith_scan(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.locksmith_target = Some(path.clone());
        self.locksmith_busy = true;
        let tx = self.worker_tx.clone();
        let ctx_clone = ctx.clone();
        thread::spawn(move || {
            let res = find_locking_processes(&path);
            let _ = tx.send(WorkerMsg::LocksmithDone(path, res));
            ctx_clone.request_repaint();
        });
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        while let Ok(note) = self.hotkey_rx.try_recv() {
            match note {
                UiNotification::OpenSettings => self.bring_window_to_front(ctx),
                UiNotification::ColorPicked {
                    rgb,
                    open_editor,
                    copied,
                } => {
                    self.set_active_color(rgb);
                    self.config = self.config.with_recorded_color(rgb.to_array());
                    self.save_config();
                    if !copied.is_empty() {
                        self.show_toast(format!("Copied: {copied}"));
                    }
                    if open_editor {
                        self.page = Page::ColorPicker;
                        self.bring_window_to_front(ctx);
                    }
                }
                UiNotification::OcrExtracted(text) => {
                    self.last_ocr_text = text;
                    self.show_toast("Copied extracted OCR text to clipboard");
                }
                UiNotification::RulerMeasured(dim) => {
                    self.last_measurement = dim.clone();
                    self.show_toast(format!("Copied measurement: {dim}"));
                }
                UiNotification::Toast(t) => self.show_toast(t),
                UiNotification::CursorWrapToggled(on) => {
                    self.config.cursor_wrap_enabled = on;
                    self.save_config();
                    self.show_toast(if on { "Cursor Wrap ON" } else { "Cursor Wrap OFF" });
                }
                UiNotification::ExitApp => {
                    self.allow_quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        while let Ok(msg) = self.worker_rx.try_recv() {
            match msg {
                WorkerMsg::LocksmithDone(path, res) => {
                    self.locksmith_busy = false;
                    self.locksmith_target = Some(path);
                    match res {
                        Ok(list) => {
                            if list.is_empty() {
                                self.show_toast("No locking processes found");
                            }
                            self.locksmith_results = list;
                        }
                        Err(e) => {
                            self.locksmith_results.clear();
                            self.show_toast(e);
                        }
                    }
                }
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

    // -----------------------------------------------------------------------
    // WinUI 3 Sidebar Navigation
    // -----------------------------------------------------------------------
    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("RustyToys")
                    .strong()
                    .size(18.0)
                    .color(egui::Color32::WHITE),
            );
            ui.label(egui::RichText::new("v0.2").size(11.0).color(ACCENT_CYAN));
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("PowerToys in Native Rust").size(11.0).color(MUTED_TEXT));
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical().show(ui, |ui| {
            self.nav_item(ui, Page::Dashboard, "Dashboard");

            nav_category(ui, "System Tools");
            self.nav_item(ui, Page::ColorPicker, "Color Picker");
            self.nav_item(ui, Page::Awake, "Awake");
            self.nav_item(ui, Page::LightSwitch, "Light Switch");
            self.nav_item(ui, Page::ScreenRuler, "Screen Ruler");
            self.nav_item(ui, Page::ShortcutGuide, "Shortcut Guide");
            self.nav_item(ui, Page::HostsEditor, "Hosts File Editor");
            self.nav_item(ui, Page::EnvVars, "Environment Variables");
            self.nav_item(ui, Page::RegistryPreview, "Registry Preview");

            nav_category(ui, "Windowing");
            self.nav_item(ui, Page::AlwaysOnTop, "Always On Top");

            nav_category(ui, "Mouse Utilities");
            self.nav_item(ui, Page::FindMyMouse, "Find My Mouse");
            self.nav_item(ui, Page::MouseExtras, "Crosshairs / Highlighter");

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
            painter.text(
                egui::pos2(rect.left() + 14.0, rect.center().y),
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

    // -----------------------------------------------------------------------
    // Pages
    // -----------------------------------------------------------------------

    fn render_dashboard(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(
            ui,
            "Dashboard",
            "Active modules, system tray behavior, and live Windows RegisterHotKey status.",
        );

        // System Tray & Hotkey Registration Health Card
        let regs = registered_hotkeys_status();
        let ok_count = regs.iter().filter(|(_, ok)| *ok).count();
        let total = regs.len();

        let mut changed = false;
        settings_card(
            ui,
            "Run in System Tray (Close hides window)",
            "Keep global shortcuts active in the background at ~15 MB RAM when closing Settings.",
            |ui| {
                if fluent_toggle(ui, &mut self.config.minimize_to_tray).changed() {
                    changed = true;
                }
            },
        );

        egui::Frame::NONE
            .fill(CARD_BG)
            .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
            .corner_radius(8.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let badge_col = if ok_count == total && total > 0 {
                        egui::Color32::from_rgb(75, 210, 120)
                    } else {
                        egui::Color32::from_rgb(255, 185, 60)
                    };
                    ui.colored_label(
                        badge_col,
                        format!("System Global Hotkeys Registered: {ok_count}/{total}"),
                    );
                    if ok_count < total {
                        ui.label(
                            egui::RichText::new("(Exit Microsoft PowerToys if a shortcut conflicts)")
                                .size(11.5)
                                .color(MUTED_TEXT),
                        );
                    }
                });
                ui.collapsing("View per-shortcut registration status", |ui| {
                    for (name, ok) in &regs {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                if *ok {
                                    egui::Color32::from_rgb(80, 220, 125)
                                } else {
                                    egui::Color32::from_rgb(255, 100, 100)
                                },
                                if *ok { "OK" } else { "CONFLICT" },
                            );
                            ui.label(name);
                        });
                    }
                });
            });
        ui.add_space(10.0);

        // Quick Module Toggle Cards (PowerToys Dashboard layout)
        ui.strong("Quick Access & Module Toggles");
        ui.add_space(6.0);

        let mut pick_now = false;
        let mut ocr_now = false;
        let mut spot_now = false;
        let mut ruler_now = false;

        settings_card(ui, "Color Picker", "Pick colors from anywhere on screen & open Color Wheel editor.", |ui| {
            keycap_row(ui, &["Win", "Shift", "C"]);
            if ui.button("Launch").clicked() {
                pick_now = true;
            }
            if fluent_toggle(ui, &mut self.config.color_picker_enabled).changed() {
                changed = true;
            }
        });

        settings_card(ui, "Find My Mouse", "Animated 9x zoom spotlight locating your cursor.", |ui| {
            keycap_row(ui, &["2x Ctrl"]);
            if ui.button("Test").clicked() {
                spot_now = true;
            }
            if fluent_toggle(ui, &mut self.config.find_my_mouse_enabled).changed() {
                changed = true;
            }
        });

        settings_card(ui, "Text Extractor", "Copy text from any image/video via native Windows OCR.", |ui| {
            keycap_row(ui, &["Win", "Shift", "T"]);
            if ui.button("Snip").clicked() {
                ocr_now = true;
            }
            if fluent_toggle(ui, &mut self.config.text_extractor_enabled).changed() {
                changed = true;
            }
        });

        settings_card(ui, "Always On Top", "Pin active window above all others with #CC1C4C border.", |ui| {
            keycap_row(ui, &["Win", "~"]);
            if fluent_toggle(ui, &mut self.config.always_on_top_enabled).changed() {
                changed = true;
            }
        });

        settings_card(ui, "Screen Ruler", "Pixel-tolerance edge-detect & box measurement tool.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "M"]);
            if ui.button("Measure").clicked() {
                ruler_now = true;
            }
            if fluent_toggle(ui, &mut self.config.screen_ruler_enabled).changed() {
                changed = true;
            }
        });

        settings_card(ui, "Light Switch", "Flip Windows 11 System & Apps between Dark and Light mode.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "D"]);
            if fluent_toggle(ui, &mut self.config.light_switch_enabled).changed() {
                changed = true;
            }
        });

        settings_card(ui, "Paste as Plain Text", "Paste clipboard text stripped of rich formatting.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Alt", "V"]);
            if fluent_toggle(ui, &mut self.config.paste_plain_enabled).changed() {
                changed = true;
            }
        });

        if changed {
            self.save_config();
        }
        if pick_now {
            self.trigger_color_picker(ctx);
        }
        if ocr_now {
            self.trigger_text_extractor(ctx);
        }
        if spot_now {
            self.trigger_find_my_mouse();
        }
        if ruler_now {
            self.trigger_screen_ruler(ctx);
        }
    }

    // -----------------------------------------------------------------------
    // PowerToys ColorPickerUI + Interactive Circular HSV Color Wheel
    // -----------------------------------------------------------------------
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
                        // Smooth 1px anti-aliased edge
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
        // PowerToys ColorPickerUI Top Bar: Eyedropper + 20-color History Circles + Settings toggle
        ui.horizontal(|ui| {
            let pick_btn = egui::Button::new(
                egui::RichText::new("Pick a color")
                    .strong()
                    .color(egui::Color32::from_rgb(16, 16, 16)),
            )
            .fill(ACCENT_CYAN)
            .min_size(egui::vec2(105.0, 32.0));
            if ui.add_enabled(!self.picker_busy, pick_btn).clicked() {
                self.trigger_color_picker(ctx);
            }
            ui.add_space(6.0);
            keycap_row(ui, &["Win", "Shift", "C"]);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(self.show_format_settings, "Settings & Formats")
                    .clicked()
                {
                    self.show_format_settings = !self.show_format_settings;
                }
            });
        });

        ui.add_space(8.0);

        // History strip (PowerToys circular swatches)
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

        // PowerToys 6-Shade Tonal Strip (click any shade to select!)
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
                    .min_size(egui::vec2(each_w, 42.0));
                if ui.add(btn).clicked() {
                    self.set_active_color(*shade);
                }
            }
        });

        ui.add_space(12.0);

        if self.show_format_settings {
            self.render_color_picker_settings_drawer(ui);
            return;
        }

        // Main Split: Left = Clean Circular Color Wheel + Brightness Slider | Right = PowerToys Format Cards
        ui.columns(2, |cols| {
            // LEFT: Circular HSV Color Wheel
            egui::Frame::NONE
                .fill(CARD_BG)
                .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                .corner_radius(8.0)
                .inner_margin(12.0)
                .show(&mut cols[0], |ui| {
                    ui.vertical_centered(|ui| {
                        let tex_id = self.ensure_wheel_texture(ctx, self.active_hsv.v);
                        let wheel_sz = egui::vec2(176.0, 176.0);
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

                        // Draw crisp thumb ring on the wheel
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

                        ui.add_space(8.0);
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

            // RIGHT: PowerToys Color Format Cards (1-click Copy)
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
            "Choose what happens when you press the Color Picker shortcut.",
            |ui| {
                egui::ComboBox::from_id_salt("cp_act")
                    .selected_text(match self.config.color_picker_activation {
                        ColorActivationAction::PickAndOpenEditor => "Pick a color and open editor",
                        ColorActivationAction::PickOnly => "Only pick a color (copy directly)",
                        ColorActivationAction::OpenEditorOnly => "Open editor only",
                    })
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(
                                &mut self.config.color_picker_activation,
                                ColorActivationAction::PickAndOpenEditor,
                                "Pick a color and open editor",
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        if ui
                            .selectable_value(
                                &mut self.config.color_picker_activation,
                                ColorActivationAction::PickOnly,
                                "Only pick a color (copy directly)",
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        if ui
                            .selectable_value(
                                &mut self.config.color_picker_activation,
                                ColorActivationAction::OpenEditorOnly,
                                "Open editor only",
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
            },
        );

        settings_card(
            ui,
            "Default Copied Color Format",
            "Format automatically copied to clipboard upon picking.",
            |ui| {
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
            },
        );

        settings_card(
            ui,
            "Include leading # in HEX",
            "Toggle between #RRGGBB and bare rrggbb (PowerToys %Rex%Grx%Blx).",
            |ui| {
                if fluent_toggle(ui, &mut self.config.color_picker_hex_with_hash).changed() {
                    changed = true;
                }
            },
        );

        ui.add_space(6.0);
        ui.strong("Visible Color Formats in Editor (All 16 PowerToys v2.1 Formats)");
        ui.add_space(6.0);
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

    fn render_awake(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Awake", "Keep your PC awake on demand without altering your Windows power plan.");
        let mut changed = false;

        let mut is_indef = matches!(self.config.awake_mode, AwakeMode::Indefinite);
        settings_card(
            ui,
            "Keep Awake Indefinitely",
            "Prevents Windows from sleeping until turned off.",
            |ui| {
                if fluent_toggle(ui, &mut is_indef).changed() {
                    self.config.awake_mode = if is_indef {
                        AwakeMode::Indefinite
                    } else {
                        AwakeMode::Off
                    };
                    changed = true;
                }
            },
        );

        settings_card(
            ui,
            "Keep Screen On",
            "Also prevent monitors from turning off while Awake is active.",
            |ui| {
                if fluent_toggle(ui, &mut self.config.awake_keep_display_on).changed() {
                    changed = true;
                }
            },
        );

        if changed {
            self.save_config();
        }
    }

    fn render_light_switch(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Light Switch", "Instantly switch Windows 11 System & Apps between Dark and Light mode.");
        let mut changed = false;
        settings_card(ui, "Enable Light Switch Shortcut", "Global shortcut: Win + Ctrl + Shift + D", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "D"]);
            if fluent_toggle(ui, &mut self.config.light_switch_enabled).changed() {
                changed = true;
            }
        });
        if ui.button("Toggle Windows Dark / Light Theme Now").clicked() {
            match toggle_windows_light_dark() {
                Ok(is_light) => self.show_toast(format!(
                    "Windows theme switched to {}",
                    if is_light { "Light" } else { "Dark" }
                )),
                Err(e) => self.show_toast(e),
            }
        }
        if changed {
            self.save_config();
        }
    }

    fn render_screen_ruler(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(
            ui,
            "Screen Ruler (Measure Tool)",
            "Measure pixel bounds with live edge-detection crosshairs (#FF4500) or drag a rectangle.",
        );
        let mut changed = false;
        settings_card(ui, "Enable Screen Ruler", "Click while measuring to copy W x H to clipboard.", |ui| {
            keycap_row(ui, &["Win", "Ctrl", "Shift", "M"]);
            if ui.button("Launch Ruler").clicked() {
                self.trigger_screen_ruler(ctx);
            }
            if fluent_toggle(ui, &mut self.config.screen_ruler_enabled).changed() {
                changed = true;
            }
        });
        settings_card(
            ui,
            "Edge Detection Pixel Tolerance",
            "Per-channel RGB delta threshold (PowerToys default: 30).",
            |ui| {
                if ui
                    .add(egui::Slider::new(&mut self.config.screen_ruler_tolerance, 5..=120))
                    .changed()
                {
                    changed = true;
                }
            },
        );
        if !self.last_measurement.is_empty() {
            ui.add_space(6.0);
            ui.monospace(format!("Last copied measurement: {}", self.last_measurement));
        }
        if changed {
            self.save_config();
        }
    }

    fn render_shortcut_guide(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Shortcut Guide", "Full-screen cheat-sheet overlay for Windows 11 & RustyToys shortcuts.");
        let mut changed = false;
        settings_card(ui, "Enable Shortcut Guide", "Press Win + Shift + / anywhere.", |ui| {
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

    fn render_always_on_top(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Always On Top",
            "Pin any window above other windows using your local PowerToys shortcut (Win + ~ or Win + Ctrl + T).",
        );
        let mut changed = false;
        settings_card(ui, "Enable Always On Top", "Supports both Win + ~ and Win + Ctrl + T.", |ui| {
            keycap_row(ui, &["Win", "~"]);
            if fluent_toggle(ui, &mut self.config.always_on_top_enabled).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Show Colored Window Border", "Tints the Windows 11 DWM border while pinned.", |ui| {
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
        settings_card(ui, "Play Sound on Pin / Unpin", "Plays a subtle chime when toggling.", |ui| {
            if fluent_toggle(ui, &mut self.config.always_on_top_sound).changed() {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_find_my_mouse(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Find My Mouse",
            "Smooth 500ms animated 9x zoom-in spotlight locating your cursor across monitors.",
        );
        let mut changed = false;
        settings_card(ui, "Enable Find My Mouse", "Also triggerable via Win + Shift + F.", |ui| {
            if ui.button("Test Spotlight").clicked() {
                self.trigger_find_my_mouse();
            }
            if fluent_toggle(ui, &mut self.config.find_my_mouse_enabled).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Activation Method", "Works even over elevated windows like Task Manager.", |ui| {
            egui::ComboBox::from_id_salt("fmm_act")
                .selected_text(match self.config.find_my_mouse_activation {
                    FindMouseActivation::DoubleLeftCtrl => "Press Left Ctrl twice",
                    FindMouseActivation::ShakeMouse => "Shake mouse",
                    FindMouseActivation::ShortcutOnly => "Win + Shift + F only",
                })
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(
                            &mut self.config.find_my_mouse_activation,
                            FindMouseActivation::DoubleLeftCtrl,
                            "Press Left Ctrl twice",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.config.find_my_mouse_activation,
                            FindMouseActivation::ShakeMouse,
                            "Shake mouse",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .selectable_value(
                            &mut self.config.find_my_mouse_activation,
                            FindMouseActivation::ShortcutOnly,
                            "Win + Shift + F only",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                });
        });
        settings_card(ui, "Spotlight Radius (px)", "PowerToys default: 100 px", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_radius, 50..=260))
                .changed()
            {
                changed = true;
            }
        });
        settings_card(ui, "Overlay Opacity (%)", "PowerToys default: 50%", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_opacity_pct, 15..=90))
                .changed()
            {
                changed = true;
            }
        });
        settings_card(ui, "Zoom-in Animation Duration (ms)", "PowerToys default: 500 ms", |ui| {
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_anim_ms, 150..=1200))
                .changed()
            {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_mouse_extras(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Mouse Crosshairs, Highlighter & Cursor Wrap", "Additional PowerToys mouse utilities.");
        let mut cross = is_crosshairs_active();
        settings_card(ui, "Mouse Pointer Crosshairs", "Full-screen crosshairs centered on cursor.", |ui| {
            keycap_row(ui, &["Win", "Alt", "P"]);
            if fluent_toggle(ui, &mut cross).changed() {
                let _ = toggle_mouse_crosshairs();
            }
        });

        let mut high = is_highlighter_active();
        settings_card(ui, "Mouse Highlighter", "Displays fading gold/blue circles when you click.", |ui| {
            keycap_row(ui, &["Win", "Shift", "H"]);
            if fluent_toggle(ui, &mut high).changed() {
                let _ = toggle_mouse_highlighter();
            }
        });

        let mut changed = false;
        settings_card(ui, "Cursor Wrap", "Wraps mouse cursor seamlessly across virtual desktop edges.", |ui| {
            keycap_row(ui, &["Win", "Alt", "U"]);
            if fluent_toggle(ui, &mut self.config.cursor_wrap_enabled).changed() {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }
    }

    fn render_text_extractor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(
            ui,
            "Text Extractor",
            "Snip any region of your screen to copy text via native Windows.Media.Ocr.",
        );
        let mut changed = false;
        settings_card(ui, "Enable Text Extractor", "Copies recognized text straight to clipboard.", |ui| {
            keycap_row(ui, &["Win", "Shift", "T"]);
            if ui
                .add_enabled(!self.ocr_busy, egui::Button::new("Snip Text Now"))
                .clicked()
            {
                self.trigger_text_extractor(ctx);
            }
            if fluent_toggle(ui, &mut self.config.text_extractor_enabled).changed() {
                changed = true;
            }
        });
        settings_card(ui, "Join OCR Lines Into Single Line", "Collapse line breaks when copying paragraphs.", |ui| {
            if fluent_toggle(ui, &mut self.config.text_extractor_single_line).changed() {
                changed = true;
            }
        });
        if changed {
            self.save_config();
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("Last Extracted Text");
            if !self.last_ocr_text.is_empty() && ui.button("Copy").clicked() {
                let t = self.last_ocr_text.clone();
                self.copy_to_clipboard(&t, "OCR");
            }
        });
        ui.add_space(4.0);
        ui.add_sized(
            egui::vec2(ui.available_width(), 200.0),
            egui::TextEdit::multiline(&mut self.last_ocr_text).font(egui::TextStyle::Monospace),
        );
    }

    fn render_file_locksmith(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(ui, "File Locksmith", "Find which processes are locking a file or directory and terminate them.");
        ui.horizontal(|ui| {
            if ui.button("Select File...").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_file()
            {
                self.trigger_locksmith_scan(p, ctx);
            }
            if ui.button("Select Folder...").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.trigger_locksmith_scan(p, ctx);
            }
            if let Some(target) = self.locksmith_target.clone()
                && ui.button("Refresh").clicked()
            {
                self.trigger_locksmith_scan(target, ctx);
            }
        });

        if let Some(ref t) = self.locksmith_target {
            ui.add_space(6.0);
            ui.monospace(format!("Inspecting: {}", t.display()));
        }
        ui.add_space(8.0);

        if self.locksmith_busy {
            ui.label("Querying Windows Restart Manager...");
            return;
        }
        if self.locksmith_results.is_empty() {
            ui.label(egui::RichText::new("No locking processes found.").color(MUTED_TEXT));
            return;
        }

        let mut kill_pid: Option<u32> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for p in &self.locksmith_results {
                let sub = if p.service_short_name.is_empty() {
                    format!("PID {}", p.pid)
                } else {
                    format!("PID {}  |  Service: {}", p.pid, p.service_short_name)
                };
                settings_card(ui, &p.name, &sub, |ui| {
                    if ui
                        .button(egui::RichText::new("End Task").color(egui::Color32::from_rgb(255, 115, 115)))
                        .clicked()
                    {
                        kill_pid = Some(p.pid);
                    }
                });
            }
        });

        if let Some(pid) = kill_pid {
            match kill_process(pid) {
                Ok(()) => {
                    self.show_toast(format!("Terminated PID {pid}"));
                    if let Some(t) = self.locksmith_target.clone() {
                        self.trigger_locksmith_scan(t, ctx);
                    }
                }
                Err(e) => self.show_toast(e),
            }
        }
    }

    fn render_image_resizer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(ui, "Image Resizer", "Batch resize images using your snapshotted PowerToys presets.");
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
            settings_card(ui, "Custom Dimensions (px)", "Snapshotted default: 135 x 89", |ui| {
                ui.add(egui::DragValue::new(&mut self.resizer_custom_w).range(16..=8192).prefix("W: "));
                ui.add(egui::DragValue::new(&mut self.resizer_custom_h).range(16..=8192).prefix("H: "));
            });
        }

        let keep = &mut self.resizer_keep_aspect;
        settings_card(ui, "Preserve Aspect Ratio", "Fit within target dimensions without stretching.", |ui| {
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
        page_header(ui, "PowerRename", "Bulk regex & plain-text rename with live diff preview and 1-click Undo.");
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
                        self.rename_files = self.rename_last_undo.iter().map(|(o, _)| o.clone()).collect();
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
                    ui.label("Search for:");
                    ui.text_edit_singleline(&mut self.rename_opts.search);
                    ui.label("Replace with:");
                    ui.text_edit_singleline(&mut self.rename_opts.replace);
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.rename_opts.use_regex, "Use Regex");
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
                        "{} file(s) loaded  |  {} will be renamed",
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

    fn render_hosts_editor(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "Hosts File Viewer & Editor",
            "Structured view of C:\\Windows\\System32\\drivers\\etc\\hosts.",
        );
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.hosts_filter);
            if ui.button("Reload System Hosts").clicked() {
                match read_system_hosts() {
                    Ok(list) => self.hosts_entries = list,
                    Err(e) => self.show_toast(e),
                }
            }
            if ui.button("+ Add Entry").clicked() {
                self.hosts_entries.push(HostEntry {
                    enabled: true,
                    ip: "127.0.0.1".into(),
                    hosts: "example.local".into(),
                    comment: String::new(),
                });
            }
            if ui.button("Copy Formatted Hosts").clicked() {
                let out = crate::win32::systools::serialize_hosts_entries(&self.hosts_entries);
                self.copy_to_clipboard(&out, "hosts content");
            }
        });
        ui.add_space(8.0);

        let q = self.hosts_filter.to_lowercase();
        let mut delete_idx: Option<usize> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, entry) in self.hosts_entries.iter_mut().enumerate() {
                if !q.is_empty()
                    && !entry.ip.to_lowercase().contains(&q)
                    && !entry.hosts.to_lowercase().contains(&q)
                    && !entry.comment.to_lowercase().contains(&q)
                {
                    continue;
                }
                egui::Frame::NONE
                    .fill(CARD_BG)
                    .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                    .corner_radius(6.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let _ = fluent_toggle(ui, &mut entry.enabled);
                            ui.add(egui::TextEdit::singleline(&mut entry.ip).desired_width(120.0));
                            ui.add(egui::TextEdit::singleline(&mut entry.hosts).desired_width(200.0));
                            ui.add(
                                egui::TextEdit::singleline(&mut entry.comment)
                                    .hint_text("comment")
                                    .desired_width(120.0),
                            );
                            if ui.small_button("X").clicked() {
                                delete_idx = Some(i);
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        });
        if let Some(idx) = delete_idx {
            self.hosts_entries.remove(idx);
        }
    }

    fn render_env_vars(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Environment Variables", "Inspect active environment variables and split PATH entries cleanly.");
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.env_filter);
        });
        ui.add_space(8.0);

        let q = self.env_filter.to_lowercase();
        let mut vars: Vec<(String, String)> = std::env::vars()
            .filter(|(k, v)| {
                q.is_empty()
                    || k.to_lowercase().contains(&q)
                    || v.to_lowercase().contains(&q)
            })
            .collect();
        vars.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));

        let mut copy_req: Option<(String, String)> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (k, v) in vars {
                if k.eq_ignore_ascii_case("PATH") {
                    egui::Frame::NONE
                        .fill(CARD_BG)
                        .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                        .corner_radius(7.0)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.collapsing(egui::RichText::new("PATH (click to view split entries)").strong(), |ui| {
                                for item in v.split(';').filter(|s| !s.is_empty()) {
                                    ui.monospace(item);
                                }
                            });
                        });
                } else {
                    settings_card(ui, &k, &v, |ui| {
                        if ui.small_button("Copy").clicked() {
                            copy_req = Some((v.clone(), k.clone()));
                        }
                    });
                }
            }
        });
        if let Some((val, key)) = copy_req {
            self.copy_to_clipboard(&val, &key);
        }
    }

    fn render_registry_preview(&mut self, ui: &mut egui::Ui) {
        page_header(ui, "Registry Preview", "Open and inspect .reg files as a clean key/value tree before applying.");
        ui.horizontal(|ui| {
            if ui.button("Open .reg File...").clicked()
                && let Some(p) = rfd::FileDialog::new().add_filter("Registry", &["reg"]).pick_file()
            {
                if let Ok(bytes) = std::fs::read(&p) {
                    // Handle both UTF-16LE (standard regedit export) and UTF-8
                    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
                        let u16s: Vec<u16> = bytes[2..]
                            .chunks_exact(2)
                            .map(|c| u16::from_le_bytes([c[0], c[1]]))
                            .collect();
                        String::from_utf16_lossy(&u16s)
                    } else {
                        String::from_utf8_lossy(&bytes).into_owned()
                    };
                    self.reg_sections = parse_reg_content(&text);
                    self.reg_raw = text;
                    self.reg_path = Some(p);
                }
            }
            if let Some(ref p) = self.reg_path {
                ui.monospace(p.display().to_string());
            }
        });
        ui.add_space(8.0);

        ui.columns(2, |cols| {
            cols[0].strong("Parsed Registry Keys");
            cols[0].add_space(4.0);
            egui::ScrollArea::vertical().id_salt("reg_tree").show(&mut cols[0], |ui| {
                for sec in &self.reg_sections {
                    ui.collapsing(egui::RichText::new(&sec.key_path).color(ACCENT_CYAN), |ui| {
                        for (name, val) in &sec.values {
                            ui.horizontal(|ui| {
                                ui.strong(name);
                                ui.monospace(val);
                            });
                        }
                    });
                }
            });

            cols[1].strong("Raw .reg Content");
            cols[1].add_space(4.0);
            if cols[1]
                .add_sized(
                    egui::vec2(cols[1].available_width(), 320.0),
                    egui::TextEdit::multiline(&mut self.reg_raw).font(egui::TextStyle::Monospace),
                )
                .changed()
            {
                self.reg_sections = parse_reg_content(&self.reg_raw);
            }
        });
    }
}

impl eframe::App for RustyToysApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Intercept window [X] button -> hide to Windows System Tray when minimize_to_tray is ON!
        if ctx.input(|i| i.viewport().close_requested()) && self.config.minimize_to_tray && !self.allow_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        self.poll_events(ctx);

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

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG_MICA)
                    .inner_margin(egui::Margin::symmetric(20, 16)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| match self.page {
                    Page::Dashboard => self.render_dashboard(ui, ctx),
                    Page::ColorPicker => self.render_color_picker(ui, ctx),
                    Page::Awake => self.render_awake(ui),
                    Page::LightSwitch => self.render_light_switch(ui),
                    Page::ScreenRuler => self.render_screen_ruler(ui, ctx),
                    Page::ShortcutGuide => self.render_shortcut_guide(ui),
                    Page::AlwaysOnTop => self.render_always_on_top(ui),
                    Page::FindMyMouse => self.render_find_my_mouse(ui),
                    Page::MouseExtras => self.render_mouse_extras(ui),
                    Page::TextExtractor => self.render_text_extractor(ui, ctx),
                    Page::FileLocksmith => self.render_file_locksmith(ui, ctx),
                    Page::ImageResizer => self.render_image_resizer(ui, ctx),
                    Page::PowerRename => self.render_power_rename(ui),
                    Page::HostsEditor => self.render_hosts_editor(ui),
                    Page::EnvVars => self.render_env_vars(ui),
                    Page::RegistryPreview => self.render_registry_preview(ui),
                });

                if let Some((ref msg, ts)) = self.toast {
                    if ts.elapsed() < Duration::from_millis(2800) {
                        egui::Area::new(egui::Id::new("fluent_toast"))
                            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-18.0, -16.0))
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

// WinUI 3 Fluent Design Components
// ---------------------------------------------------------------------------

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

fn page_header(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(23.0)
            .strong()
            .color(egui::Color32::WHITE),
    );
    ui.add_space(2.0);
    ui.label(egui::RichText::new(subtitle).size(13.0).color(MUTED_TEXT));
    ui.add_space(14.0);
}

fn settings_card(
    ui: &mut egui::Ui,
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

/// Custom painted Windows 11 WinUI 3 pill ToggleSwitch.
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
        let r = 10.0;
        ui.painter().rect(
            rect,
            r,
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

/// Renders PowerToys-style elevated WinUI 3 keyboard keycaps (`[Win]` `[Shift]` `[C]`).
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
