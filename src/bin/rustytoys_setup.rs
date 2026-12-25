#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use rustytoys::win32::integration::{
    InstallOptions, default_install_dir, perform_full_install, perform_full_uninstall,
};
use std::path::PathBuf;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

#[cfg(feature = "bundle-installer")]
const PAYLOAD_DAEMON: &[u8] = include_bytes!("../../target/release/rustytoysd.exe");
#[cfg(not(feature = "bundle-installer"))]
const PAYLOAD_DAEMON: &[u8] = &[];

#[cfg(feature = "bundle-installer")]
const PAYLOAD_GUI: &[u8] = include_bytes!("../../target/release/rustytoys.exe");
#[cfg(not(feature = "bundle-installer"))]
const PAYLOAD_GUI: &[u8] = &[];

const ACCENT_CYAN: egui::Color32 = egui::Color32::from_rgb(96, 205, 255);
const BG_DARK: egui::Color32 = egui::Color32::from_rgb(32, 32, 32);
const CARD_BG: egui::Color32 = egui::Color32::from_rgb(43, 43, 43);
const CARD_BORDER: egui::Color32 = egui::Color32::from_rgb(58, 58, 58);
const MUTED: egui::Color32 = egui::Color32::from_rgb(168, 168, 168);
const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/icons/RustyToys.png");

fn load_app_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let uninstall_mode = args.iter().any(|a| a == "--uninstall");
    let silent_mode = args.iter().any(|a| a == "--silent");

    if silent_mode {
        if uninstall_mode {
            let _ = perform_full_uninstall(&default_install_dir());
        } else {
            let opts = InstallOptions {
                install_dir: default_install_dir(),
                enable_startup: true,
                enable_context_menu: true,
                create_start_menu: true,
                create_desktop_shortcut: false,
                launch_after_install: true,
            };
            let _ = perform_full_install(&opts, PAYLOAD_DAEMON, PAYLOAD_GUI);
        }
        return Ok(());
    }

    let title = if uninstall_mode {
        "Uninstall RustyToys"
    } else {
        "RustyToys Setup"
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([540.0, 440.0])
        .with_resizable(false);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            let mut vis = egui::Visuals::dark();
            vis.window_fill = BG_DARK;
            vis.panel_fill = BG_DARK;
            cc.egui_ctx.set_visuals(vis);
            Ok(Box::new(SetupWizard::new(&cc.egui_ctx, uninstall_mode)))
        }),
    )
}

struct SetupWizard {
    logo_tex: Option<egui::TextureHandle>,
    uninstall_mode: bool,
    install_dir_str: String,
    enable_startup: bool,
    enable_context_menu: bool,
    create_start_menu: bool,
    create_desktop_shortcut: bool,
    launch_after_install: bool,
    status_msg: Option<(bool, String)>,
    finished: bool,
}

impl SetupWizard {
    fn new(ctx: &egui::Context, uninstall_mode: bool) -> Self {
        let logo_tex = image::load_from_memory(APP_ICON_PNG).ok().map(|img| {
            let resized =
                image::imageops::resize(&img.into_rgba8(), 64, 64, image::imageops::FilterType::Lanczos3);
            let col = egui::ColorImage::from_rgba_unmultiplied([64, 64], resized.as_raw());
            ctx.load_texture("setup_rustytoys_logo", col, egui::TextureOptions::LINEAR)
        });
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| {
                if uninstall_mode {
                    p.parent().map(PathBuf::from)
                } else {
                    None
                }
            })
            .unwrap_or_else(default_install_dir);

        Self {
            logo_tex,
            uninstall_mode,
            install_dir_str: dir.to_string_lossy().into_owned(),
            enable_startup: true,
            enable_context_menu: true,
            create_start_menu: true,
            create_desktop_shortcut: false,
            launch_after_install: true,
            status_msg: None,
            finished: false,
        }
    }
}

impl eframe::App for SetupWizard {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG_DARK)
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(ref tex) = self.logo_tex {
                        ui.add(egui::Image::new((tex.id(), egui::vec2(38.0, 38.0))));
                        ui.add_space(4.0);
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(if self.uninstall_mode {
                                    "Uninstall RustyToys"
                                } else {
                                    "RustyToys Setup"
                                })
                                .size(23.0)
                                .strong()
                                .color(egui::Color32::WHITE),
                            );
                            ui.label(
                                egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                    .size(12.5)
                                    .color(ACCENT_CYAN),
                            );
                        });
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new(if self.uninstall_mode {
                                "Removes RustyToys binaries, Start Menu shortcuts, Startup entry, and Explorer right-click items."
                            } else {
                                "Ultra-lightweight native Rust PowerToys (~1.6 MB background listener + on-demand tools)."
                            })
                            .size(12.5)
                            .color(MUTED),
                        );
                    });
                });
                ui.add_space(14.0);

                if self.uninstall_mode {
                    egui::Frame::NONE
                        .fill(CARD_BG)
                        .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                        .corner_radius(8.0)
                        .inner_margin(14.0)
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("Location to remove:").color(MUTED));
                            ui.monospace(&self.install_dir_str);
                        });
                    ui.add_space(18.0);

                    if !self.finished {
                        ui.horizontal(|ui| {
                            let btn = egui::Button::new(
                                egui::RichText::new("Uninstall RustyToys")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(egui::Color32::from_rgb(196, 43, 28))
                            .min_size(egui::vec2(165.0, 36.0));
                            if ui.add(btn).clicked() {
                                let path = PathBuf::from(self.install_dir_str.trim());
                                match perform_full_uninstall(&path) {
                                    Ok(msg) => {
                                        self.status_msg = Some((true, msg));
                                        self.finished = true;
                                    }
                                    Err(e) => self.status_msg = Some((false, e)),
                                }
                            }
                            if ui.button("Cancel").clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                } else {
                    // Install Location Card
                    egui::Frame::NONE
                        .fill(CARD_BG)
                        .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                        .corner_radius(8.0)
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("Installation Folder (Per-User, No Admin Needed)")
                                    .size(12.5)
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            );
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.install_dir_str)
                                        .desired_width(370.0),
                                );
                                if ui.button("Browse...").clicked()
                                    && let Some(dir) = rfd::FileDialog::new().pick_folder()
                                {
                                    self.install_dir_str = dir.to_string_lossy().into_owned();
                                }
                            });
                        });

                    ui.add_space(10.0);

                    // Options Card
                    egui::Frame::NONE
                        .fill(CARD_BG)
                        .stroke(egui::Stroke::new(1.0_f32, CARD_BORDER))
                        .corner_radius(8.0)
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.checkbox(
                                &mut self.enable_startup,
                                "Start RustyToys Listener automatically with Windows",
                            );
                            ui.add_space(3.0);
                            ui.checkbox(
                                &mut self.enable_context_menu,
                                "Add File Explorer right-click menu (File Locksmith & Image Resizer)",
                            );
                            ui.add_space(3.0);
                            ui.checkbox(&mut self.create_start_menu, "Create Start Menu shortcut");
                            ui.add_space(3.0);
                            ui.checkbox(
                                &mut self.create_desktop_shortcut,
                                "Create Desktop shortcut",
                            );
                            ui.add_space(3.0);
                            ui.checkbox(
                                &mut self.launch_after_install,
                                "Launch RustyToys immediately after installing",
                            );
                        });

                    ui.add_space(16.0);

                    if !self.finished {
                        let payload_mb =
                            (PAYLOAD_DAEMON.len() + PAYLOAD_GUI.len()) as f64 / (1024.0 * 1024.0);
                        ui.horizontal(|ui| {
                            let btn = egui::Button::new(
                                egui::RichText::new(format!(
                                    "Install RustyToys ({payload_mb:.1} MB)"
                                ))
                                .strong()
                                .color(egui::Color32::from_rgb(16, 16, 16)),
                            )
                            .fill(ACCENT_CYAN)
                            .min_size(egui::vec2(210.0, 38.0));
                            if ui.add(btn).clicked() {
                                let opts = InstallOptions {
                                    install_dir: PathBuf::from(self.install_dir_str.trim()),
                                    enable_startup: self.enable_startup,
                                    enable_context_menu: self.enable_context_menu,
                                    create_start_menu: self.create_start_menu,
                                    create_desktop_shortcut: self.create_desktop_shortcut,
                                    launch_after_install: self.launch_after_install,
                                };
                                match perform_full_install(&opts, PAYLOAD_DAEMON, PAYLOAD_GUI) {
                                    Ok(msg) => {
                                        self.status_msg = Some((true, msg));
                                        self.finished = true;
                                    }
                                    Err(e) => self.status_msg = Some((false, e)),
                                }
                            }

                            let existing = PathBuf::from(self.install_dir_str.trim())
                                .join("rustytoysd.exe")
                                .exists();
                            if existing && ui.button("Uninstall Existing").clicked() {
                                self.uninstall_mode = true;
                            }
                        });
                    }
                }

                if let Some((ok, ref msg)) = self.status_msg {
                    ui.add_space(12.0);
                    ui.colored_label(
                        if ok {
                            egui::Color32::from_rgb(85, 225, 130)
                        } else {
                            egui::Color32::from_rgb(255, 105, 105)
                        },
                        msg,
                    );
                }

                if self.finished {
                    ui.add_space(12.0);
                    let close_btn = egui::Button::new(egui::RichText::new("Finish & Close").strong())
                        .min_size(egui::vec2(140.0, 34.0));
                    if ui.add(close_btn).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            });
    }
}
