use crate::color::Rgb;
use crate::config::{AppConfig, ColorFormat};
use crate::resizer::{ResizePreset, resize_batch};
use crate::win32::hotkeys::{HotkeyEvent, sync_flags};
use crate::win32::locksmith::{LockingProcess, find_locking_processes, kill_process};
use crate::win32::ocr::recognize_text;
use crate::win32::picker_overlay::{run_color_picker_overlay, run_snip_overlay};
use crate::win32::spotlight::run_spotlight_overlay;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Dashboard,
    ColorPicker,
    FindMyMouse,
    TextExtractor,
    FileLocksmith,
    ImageResizer,
}

enum WorkerMsg {
    ColorPicked(Rgb),
    OcrDone(Result<String, String>),
    LocksmithDone(PathBuf, Result<Vec<LockingProcess>, String>),
    ResizeDone(Vec<Result<PathBuf, String>>),
}

pub struct RustyToysApp {
    config: AppConfig,
    page: Page,
    hotkey_rx: mpsc::Receiver<HotkeyEvent>,
    worker_tx: mpsc::Sender<WorkerMsg>,
    worker_rx: mpsc::Receiver<WorkerMsg>,

    // Color Picker Editor state
    active_color: Rgb,
    hex_input: String,
    picker_busy: bool,

    // Text Extractor state
    last_ocr_text: String,
    ocr_busy: bool,

    // File Locksmith state
    locksmith_target: Option<PathBuf>,
    locksmith_results: Vec<LockingProcess>,
    locksmith_busy: bool,

    // Image Resizer state
    resizer_files: Vec<PathBuf>,
    resizer_preset: ResizePreset,
    resizer_custom_w: u32,
    resizer_custom_h: u32,
    resizer_keep_aspect: bool,
    resizer_log: Vec<String>,
    resizer_busy: bool,

    // Toast notification
    toast: Option<(String, Instant)>,
}

impl RustyToysApp {
    pub fn new(cc: &eframe::CreationContext<'_>, hotkey_rx: mpsc::Receiver<HotkeyEvent>) -> Self {
        apply_powertoys_dark_theme(&cc.egui_ctx);
        let config = AppConfig::load();
        sync_flags(
            config.color_picker_enabled,
            config.text_extractor_enabled,
            config.find_my_mouse_enabled,
            config.find_my_mouse_double_tap_ms,
        );

        let initial_color = config
            .color_history
            .first()
            .copied()
            .map(Rgb::from_array)
            .unwrap_or(Rgb::new(0, 120, 212));

        let (worker_tx, worker_rx) = mpsc::channel();

        Self {
            config,
            page: Page::Dashboard,
            hotkey_rx,
            worker_tx,
            worker_rx,
            active_color: initial_color,
            hex_input: initial_color.to_hex(),
            picker_busy: false,
            last_ocr_text: String::new(),
            ocr_busy: false,
            locksmith_target: None,
            locksmith_results: Vec::new(),
            locksmith_busy: false,
            resizer_files: Vec::new(),
            resizer_preset: ResizePreset::Medium,
            resizer_custom_w: 1280,
            resizer_custom_h: 720,
            resizer_keep_aspect: true,
            resizer_log: Vec::new(),
            resizer_busy: false,
            toast: None,
        }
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
        sync_flags(
            self.config.color_picker_enabled,
            self.config.text_extractor_enabled,
            self.config.find_my_mouse_enabled,
            self.config.find_my_mouse_double_tap_ms,
        );
        if let Err(e) = self.config.save() {
            self.show_toast(format!("Config save failed: {e}"));
        }
    }

    fn trigger_color_picker(&mut self, ctx: &egui::Context) {
        if self.picker_busy {
            return;
        }
        self.picker_busy = true;
        let tx = self.worker_tx.clone();
        let ctx_clone = ctx.clone();
        thread::spawn(move || {
            if let Some(rgb) = run_color_picker_overlay() {
                let _ = tx.send(WorkerMsg::ColorPicked(rgb));
            } else {
                // Signal completion without changing color
                ctx_clone.request_repaint();
            }
            ctx_clone.request_repaint();
        });
    }

    fn trigger_text_extractor(&mut self, ctx: &egui::Context) {
        if self.ocr_busy {
            return;
        }
        self.ocr_busy = true;
        let tx = self.worker_tx.clone();
        let ctx_clone = ctx.clone();
        thread::spawn(move || {
            if let Some(captured) = run_snip_overlay() {
                let res = recognize_text(&captured);
                let _ = tx.send(WorkerMsg::OcrDone(res));
            } else {
                let _ = tx.send(WorkerMsg::OcrDone(Err("Cancelled".into())));
            }
            ctx_clone.request_repaint();
        });
    }

    fn trigger_find_my_mouse(&self) {
        let radius = self.config.find_my_mouse_radius;
        let opacity = self.config.find_my_mouse_opacity;
        thread::spawn(move || {
            run_spotlight_overlay(radius, opacity);
        });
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
        while let Ok(evt) = self.hotkey_rx.try_recv() {
            match evt {
                HotkeyEvent::ColorPicker => self.trigger_color_picker(ctx),
                HotkeyEvent::TextExtractor => self.trigger_text_extractor(ctx),
                HotkeyEvent::FindMyMouse => self.trigger_find_my_mouse(),
            }
        }

        while let Ok(msg) = self.worker_rx.try_recv() {
            match msg {
                WorkerMsg::ColorPicked(rgb) => {
                    self.picker_busy = false;
                    self.active_color = rgb;
                    self.hex_input = rgb.to_hex();
                    self.config = self.config.with_recorded_color(rgb.to_array());
                    self.save_config();
                    let formatted = rgb.format(self.config.color_picker_default_format);
                    self.copy_to_clipboard(&formatted, self.config.color_picker_default_format.label());
                    if self.config.color_picker_open_editor_on_pick {
                        self.page = Page::ColorPicker;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                }
                WorkerMsg::OcrDone(res) => {
                    self.ocr_busy = false;
                    match res {
                        Ok(text) if !text.is_empty() => {
                            self.last_ocr_text = text.clone();
                            self.copy_to_clipboard(&text, "OCR text");
                            self.page = Page::TextExtractor;
                        }
                        Ok(_) => self.show_toast("No text detected in selected region"),
                        Err(e) if e == "Cancelled" => {}
                        Err(e) => self.show_toast(format!("OCR failed: {e}")),
                    }
                }
                WorkerMsg::LocksmithDone(path, res) => {
                    self.locksmith_busy = false;
                    self.locksmith_target = Some(path);
                    match res {
                        Ok(list) => {
                            let n = list.len();
                            self.locksmith_results = list;
                            if n == 0 {
                                self.show_toast("No locking processes found");
                            }
                        }
                        Err(e) => {
                            self.locksmith_results.clear();
                            self.show_toast(format!("Locksmith error: {e}"));
                        }
                    }
                }
                WorkerMsg::ResizeDone(results) => {
                    self.resizer_busy = false;
                    let mut ok_count = 0usize;
                    self.resizer_log.clear();
                    for r in results {
                        match r {
                            Ok(p) => {
                                ok_count += 1;
                                self.resizer_log.push(format!("Saved: {}", p.display()));
                            }
                            Err(e) => self.resizer_log.push(format!("Error: {e}")),
                        }
                    }
                    self.show_toast(format!("Resized {ok_count} image(s)"));
                }
            }
        }
    }

    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.heading(egui::RichText::new("RustyToys").strong().size(19.0));
        ui.label(
            egui::RichText::new("Native Rust PowerToys")
                .size(11.5)
                .color(egui::Color32::from_rgb(150, 155, 165)),
        );
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);

        let nav_items = [
            (Page::Dashboard, "Dashboard", ""),
            (Page::ColorPicker, "Color Picker", "Win+Shift+C"),
            (Page::FindMyMouse, "Find My Mouse", "2x Ctrl"),
            (Page::TextExtractor, "Text Extractor", "Win+Shift+T"),
            (Page::FileLocksmith, "File Locksmith", "Inspect"),
            (Page::ImageResizer, "Image Resizer", "Batch"),
        ];

        for (target, label, hint) in nav_items {
            let selected = self.page == target;
            let btn = egui::Button::new(
                egui::RichText::new(if hint.is_empty() {
                    label.to_string()
                } else {
                    format!("{label}\n{hint}")
                })
                .size(13.5),
            )
            .min_size(egui::vec2(ui.available_width(), 40.0))
            .fill(if selected {
                egui::Color32::from_rgb(0, 103, 192)
            } else {
                egui::Color32::TRANSPARENT
            });
            if ui.add(btn).clicked() {
                self.page = target;
            }
            ui.add_space(3.0);
        }
    }

    fn render_dashboard(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Dashboard");
        ui.label("Lightweight native Rust utilities with PowerToys ergonomics.");
        ui.add_space(12.0);

        let mut changed = false;

        egui::Grid::new("dash_grid")
            .num_columns(2)
            .spacing([14.0, 14.0])
            .show(ui, |ui| {
                // Color Picker Card
                card_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Color Picker");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.checkbox(&mut self.config.color_picker_enabled, "").changed() {
                                changed = true;
                            }
                        });
                    });
                    ui.label("Hotkey: Win + Shift + C");
                    ui.add_space(6.0);
                    if ui.button("Pick Color Now").clicked() {
                        self.trigger_color_picker(ctx);
                    }
                });

                // Find My Mouse Card
                card_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Find My Mouse");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.checkbox(&mut self.config.find_my_mouse_enabled, "").changed() {
                                changed = true;
                            }
                        });
                    });
                    ui.label("Hotkey: Double-tap Left Ctrl");
                    ui.add_space(6.0);
                    if ui.button("Test Spotlight").clicked() {
                        self.trigger_find_my_mouse();
                    }
                });
                ui.end_row();

                // Text Extractor Card
                card_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Text Extractor (OCR)");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.checkbox(&mut self.config.text_extractor_enabled, "").changed() {
                                changed = true;
                            }
                        });
                    });
                    ui.label("Hotkey: Win + Shift + T");
                    ui.add_space(6.0);
                    if ui.button("Capture Text Now").clicked() {
                        self.trigger_text_extractor(ctx);
                    }
                });

                // File Locksmith Card
                card_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("File Locksmith");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.checkbox(&mut self.config.file_locksmith_enabled, "").changed() {
                                changed = true;
                            }
                        });
                    });
                    ui.label("Inspect & kill locking processes");
                    ui.add_space(6.0);
                    if ui.button("Open Locksmith").clicked() {
                        self.page = Page::FileLocksmith;
                    }
                });
                ui.end_row();

                // Image Resizer Card
                card_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong("Image Resizer");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.checkbox(&mut self.config.image_resizer_enabled, "").changed() {
                                changed = true;
                            }
                        });
                    });
                    ui.label("Fast batch resize presets");
                    ui.add_space(6.0);
                    if ui.button("Open Resizer").clicked() {
                        self.page = Page::ImageResizer;
                    }
                });
                ui.end_row();
            });

        if changed {
            self.save_config();
        }
    }

    fn render_color_picker(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.heading("Color Picker");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.picker_busy, egui::Button::new("Pick from Screen (Win+Shift+C)"))
                    .clicked()
                {
                    self.trigger_color_picker(ctx);
                }
            });
        });
        ui.add_space(8.0);

        // 1. PowerToys-style 5-shade tonal bar
        let shades = self.active_color.shades();
        ui.horizontal(|ui| {
            let each_w = (ui.available_width() / 5.0 - 4.0).max(52.0);
            for (idx, shade) in shades.iter().enumerate() {
                let c32 = egui::Color32::from_rgb(shade.r, shade.g, shade.b);
                let txt_col = if shade.prefers_dark_text() {
                    egui::Color32::from_rgb(20, 20, 20)
                } else {
                    egui::Color32::WHITE
                };
                let label = if idx == 2 {
                    format!("* {}", shade.to_hex())
                } else {
                    shade.to_hex()
                };
                let btn = egui::Button::new(egui::RichText::new(label).color(txt_col).size(11.5))
                    .fill(c32)
                    .min_size(egui::vec2(each_w, 46.0));
                if ui.add(btn).clicked() {
                    self.active_color = *shade;
                    self.hex_input = shade.to_hex();
                }
            }
        });

        ui.add_space(12.0);

        // 2. Clean Color Wheel / Fine-tuner + 1-click Copy Formats side by side
        ui.columns(2, |cols| {
            // Left: Simple PowerToys-style Color Picker Wheel / Square
            cols[0].strong("Color Wheel / Adjust");
            cols[0].add_space(6.0);
            let mut c32 = egui::Color32::from_rgb(
                self.active_color.r,
                self.active_color.g,
                self.active_color.b,
            );
            if egui::color_picker::color_picker_color32(
                &mut cols[0],
                &mut c32,
                egui::color_picker::Alpha::Opaque,
            ) {
                self.active_color = Rgb::new(c32.r(), c32.g(), c32.b());
                self.hex_input = self.active_color.to_hex();
            }
            cols[0].add_space(6.0);
            cols[0].horizontal(|ui| {
                ui.label("HEX:");
                if ui.text_edit_singleline(&mut self.hex_input).changed() {
                    if let Some(parsed) = Rgb::from_hex(&self.hex_input) {
                        self.active_color = parsed;
                    }
                }
            });

            // Right: 1-Click Copy Rows
            cols[1].strong("Copy Formats");
            cols[1].add_space(6.0);
            let mut copy_req: Option<(String, &'static str)> = None;
            for fmt in ColorFormat::ALL {
                let val = self.active_color.format(fmt);
                cols[1].horizontal(|ui| {
                    ui.add_sized(
                        egui::vec2(48.0, 22.0),
                        egui::Label::new(egui::RichText::new(fmt.label()).strong()),
                    );
                    ui.monospace(&val);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Copy").clicked() {
                            copy_req = Some((val.clone(), fmt.label()));
                        }
                    });
                });
                cols[1].add_space(4.0);
            }
            if let Some((text, label)) = copy_req {
                self.copy_to_clipboard(&text, label);
            }

            cols[1].add_space(10.0);
            cols[1].separator();
            cols[1].add_space(6.0);

            let mut changed = false;
            cols[1].horizontal(|ui| {
                ui.label("Auto-copy format:");
                egui::ComboBox::from_id_salt("default_color_fmt")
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
            if cols[1]
                .checkbox(
                    &mut self.config.color_picker_open_editor_on_pick,
                    "Open Color Editor after picking",
                )
                .changed()
            {
                changed = true;
            }
            if changed {
                self.save_config();
            }
        });

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(6.0);
        ui.strong("Recent Colors");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let history = self.config.color_history.clone();
            for arr in history {
                let c = Rgb::from_array(arr);
                let btn = egui::Button::new("")
                    .fill(egui::Color32::from_rgb(c.r, c.g, c.b))
                    .min_size(egui::vec2(28.0, 28.0));
                if ui.add(btn).on_hover_text(c.to_hex()).clicked() {
                    self.active_color = c;
                    self.hex_input = c.to_hex();
                }
            }
        });
    }

    fn render_find_my_mouse(&mut self, ui: &mut egui::Ui) {
        ui.heading("Find My Mouse");
        ui.label("Double-tap Left Ctrl anywhere to spotlight your cursor. Click or press Esc to dismiss.");
        ui.add_space(12.0);

        let mut changed = false;
        if ui
            .checkbox(&mut self.config.find_my_mouse_enabled, "Enable Find My Mouse")
            .changed()
        {
            changed = true;
        }
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.label("Spotlight Radius (px):");
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_radius, 50..=260))
                .changed()
            {
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Backdrop Darkness:");
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_opacity, 60..=230))
                .changed()
            {
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Double-tap Window (ms):");
            if ui
                .add(egui::Slider::new(&mut self.config.find_my_mouse_double_tap_ms, 200..=700))
                .changed()
            {
                changed = true;
            }
        });

        if changed {
            self.save_config();
        }

        ui.add_space(12.0);
        if ui.button("Test Spotlight Now").clicked() {
            self.trigger_find_my_mouse();
        }
    }

    fn render_text_extractor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.heading("Text Extractor (Native Windows OCR)");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.ocr_busy, egui::Button::new("Snip Text (Win+Shift+T)"))
                    .clicked()
                {
                    self.trigger_text_extractor(ctx);
                }
            });
        });
        ui.label("Drag a box over any image or window. Recognized text is copied to your clipboard automatically.");
        ui.add_space(10.0);

        if ui
            .checkbox(&mut self.config.text_extractor_enabled, "Enable Win + Shift + T hotkey")
            .changed()
        {
            self.save_config();
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong("Last Extracted Text");
            if !self.last_ocr_text.is_empty() && ui.small_button("Copy Again").clicked() {
                let t = self.last_ocr_text.clone();
                self.copy_to_clipboard(&t, "OCR text");
            }
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_sized(
                egui::vec2(ui.available_width(), 220.0),
                egui::TextEdit::multiline(&mut self.last_ocr_text).font(egui::TextStyle::Monospace),
            );
        });
    }

    fn render_file_locksmith(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("File Locksmith");
        ui.label("Find which background processes are locking a file or folder and end them.");
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            if ui.button("Inspect File...").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_file() {
                    self.trigger_locksmith_scan(p, ctx);
                }
            }
            if ui.button("Inspect Folder...").clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    self.trigger_locksmith_scan(p, ctx);
                }
            }
            if let Some(ref target) = self.locksmith_target.clone() {
                if ui.button("Refresh").clicked() {
                    self.trigger_locksmith_scan(target.clone(), ctx);
                }
            }
        });

        if let Some(ref target) = self.locksmith_target {
            ui.add_space(6.0);
            ui.monospace(format!("Target: {}", target.display()));
        }

        ui.add_space(10.0);
        if self.locksmith_busy {
            ui.label("Scanning with Windows Restart Manager...");
            return;
        }

        if self.locksmith_results.is_empty() {
            ui.label("No locking processes currently listed.");
            return;
        }

        let mut kill_pid: Option<u32> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for proc in &self.locksmith_results {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&proc.name);
                        ui.monospace(format!("PID {}", proc.pid));
                        if !proc.service_short_name.is_empty() {
                            ui.label(format!("({})", proc.service_short_name));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(egui::RichText::new("End Task").color(egui::Color32::from_rgb(255, 110, 110)))
                                .clicked()
                            {
                                kill_pid = Some(proc.pid);
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
        });

        if let Some(pid) = kill_pid {
            match kill_process(pid) {
                Ok(()) => {
                    self.show_toast(format!("Terminated PID {pid}"));
                    if let Some(target) = self.locksmith_target.clone() {
                        self.trigger_locksmith_scan(target, ctx);
                    }
                }
                Err(e) => self.show_toast(e),
            }
        }
    }

    fn render_image_resizer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.heading("Image Resizer");
        ui.label("Batch resize images cleanly (never overwrites originals — writes *_<preset>.ext).");
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            if ui.button("Select Images...").clicked() {
                if let Some(files) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                    .pick_files()
                {
                    self.resizer_files = files;
                }
            }
            if !self.resizer_files.is_empty() && ui.button("Clear").clicked() {
                self.resizer_files.clear();
            }
            ui.label(format!("{} file(s) selected", self.resizer_files.len()));
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Preset:");
            egui::ComboBox::from_id_salt("resize_preset")
                .selected_text(self.resizer_preset.label())
                .show_ui(ui, |ui| {
                    for preset in ResizePreset::ALL {
                        ui.selectable_value(&mut self.resizer_preset, preset, preset.label());
                    }
                });
        });

        if self.resizer_preset == ResizePreset::Custom {
            ui.horizontal(|ui| {
                ui.label("Width:");
                ui.add(egui::DragValue::new(&mut self.resizer_custom_w).range(16..=8192));
                ui.label("Height:");
                ui.add(egui::DragValue::new(&mut self.resizer_custom_h).range(16..=8192));
            });
        }

        ui.checkbox(&mut self.resizer_keep_aspect, "Preserve aspect ratio (fit within bounds)");
        ui.add_space(8.0);

        let can_run = !self.resizer_busy && !self.resizer_files.is_empty();
        if ui
            .add_enabled(can_run, egui::Button::new("Resize Images"))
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
            ui.add_space(10.0);
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for line in &self.resizer_log {
                    ui.monospace(line);
                }
            });
        }
    }
}

impl eframe::App for RustyToysApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        // Keep polling global hotkeys lightly (~20 Hz idle = near-0% CPU)
        ctx.request_repaint_after(Duration::from_millis(50));

        egui::SidePanel::left("rustytoys_nav")
            .resizable(false)
            .exact_width(168.0)
            .show(ctx, |ui| {
                self.render_sidebar(ui);
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.page {
                Page::Dashboard => self.render_dashboard(ui, ctx),
                Page::ColorPicker => self.render_color_picker(ui, ctx),
                Page::FindMyMouse => self.render_find_my_mouse(ui),
                Page::TextExtractor => self.render_text_extractor(ui, ctx),
                Page::FileLocksmith => self.render_file_locksmith(ui, ctx),
                Page::ImageResizer => self.render_image_resizer(ui, ctx),
            }

            if let Some((ref msg, ts)) = self.toast {
                if ts.elapsed() < Duration::from_secs(3) {
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                        egui::Frame::group(ui.style())
                            .fill(egui::Color32::from_rgb(30, 50, 72))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(msg).color(egui::Color32::WHITE));
                            });
                    });
                } else {
                    self.toast = None;
                }
            }
        });
    }
}

fn card_frame(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .fill(egui::Color32::from_rgb(36, 36, 39))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(245.0);
            add_contents(ui);
        });
}

fn apply_powertoys_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = egui::Color32::from_rgb(28, 28, 30);
    visuals.panel_fill = egui::Color32::from_rgb(28, 28, 30);
    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(36, 36, 39);
    visuals.selection.bg_fill = egui::Color32::from_rgb(0, 120, 212);
    ctx.set_visuals(visuals);
}
