#![windows_subsystem = "windows"]

use eframe::egui;
use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const BASE_URL: &str = "https://www.sagarsharma.in/downloads";
const WIN_WIDTH: f32 = 460.0;
const WIN_HEIGHT_COMPACT: f32 = 155.0;
const WIN_HEIGHT_EXPANDED: f32 = 340.0;

#[derive(Clone, PartialEq)]
enum AppStatus {
    Waiting,
    Downloading(f32),
    Installing,
    Done,
    Failed(String),
    Cancelled,
}

struct AppItem {
    slug: String,
    status: AppStatus,
}

struct SharedState {
    items: Vec<AppItem>,
    headline: String,
    overall_progress: f32,
    finished: bool,
    had_errors: bool,
}

fn parse_apps_from_exe_name() -> Vec<String> {
    let exe_path = match env::current_exe() {
        Ok(p) => p,
        Err(_) => return vec![],
    };
    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let clean = stem.split(" (").next().unwrap_or(stem);
    let Some((_, list_part)) = clean.split_once("--") else {
        return vec![];
    };

    list_part
        .split('+')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .collect()
}

fn run_worker(state: Arc<Mutex<SharedState>>, cancel: Arc<AtomicBool>, ctx: egui::Context) {
    let total = {
        let s = state.lock().unwrap();
        s.items.len()
    };

    if total == 0 {
        let mut s = state.lock().unwrap();
        s.headline = "No apps found in installer filename.".into();
        s.finished = true;
        s.had_errors = true;
        ctx.request_repaint();
        return;
    }

    let temp_dir = env::temp_dir().join(format!("kitcat_setup_{}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&temp_dir) {
        let mut s = state.lock().unwrap();
        s.headline = format!("Failed to create temp folder: {}", e);
        s.finished = true;
        s.had_errors = true;
        ctx.request_repaint();
        return;
    }

    for i in 0..total {
        if cancel.load(Ordering::Relaxed) {
            let mut s = state.lock().unwrap();
            for j in i..total {
                s.items[j].status = AppStatus::Cancelled;
            }
            s.headline = "Installation stopped by user.".into();
            s.finished = true;
            ctx.request_repaint();
            let _ = fs::remove_dir_all(&temp_dir);
            return;
        }

        let slug = {
            let mut s = state.lock().unwrap();
            let slug = s.items[i].slug.clone();
            s.items[i].status = AppStatus::Downloading(0.0);
            s.headline = format!("Downloading {} ({}/{})...", slug, i + 1, total);
            s.overall_progress = i as f32 / total as f32;
            ctx.request_repaint();
            slug
        };

        let url = format!("{}/{}/exe", BASE_URL, slug);
        let out_path = temp_dir.join(format!("{}-setup.exe", slug));

        let dl_result: Result<(), String> = (|| {
            let resp = ureq::get(&url)
                .set("User-Agent", "Kitcat-Suites-Installer/0.2")
                .call()
                .map_err(|e| format!("Download failed: {}", e))?;

            let content_len = resp
                .header("Content-Length")
                .and_then(|v| v.parse::<u64>().ok());

            let mut reader = resp.into_reader();
            let mut file =
                File::create(&out_path).map_err(|e| format!("Failed to create file: {}", e))?;

            let mut buf = [0u8; 32 * 1024];
            let mut downloaded: u64 = 0;

            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err("__CANCELLED__".into());
                }
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("Network read error: {}", e))?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n])
                    .map_err(|e| format!("Disk write error: {}", e))?;
                downloaded += n as u64;

                if let Some(total_bytes) = content_len {
                    if total_bytes > 0 {
                        let frac = (downloaded as f32 / total_bytes as f32).min(1.0);
                        let mut s = state.lock().unwrap();
                        s.items[i].status = AppStatus::Downloading(frac);
                        s.overall_progress = (i as f32 + frac * 0.7) / total as f32;
                        ctx.request_repaint();
                    }
                }
            }
            Ok(())
        })();

        match dl_result {
            Err(ref e) if e == "__CANCELLED__" => {
                let mut s = state.lock().unwrap();
                for j in i..total {
                    s.items[j].status = AppStatus::Cancelled;
                }
                s.headline = "Installation stopped by user.".into();
                s.finished = true;
                ctx.request_repaint();
                let _ = fs::remove_dir_all(&temp_dir);
                return;
            }
            Err(err_msg) => {
                let mut s = state.lock().unwrap();
                s.items[i].status = AppStatus::Failed(err_msg);
                s.had_errors = true;
                ctx.request_repaint();
                continue;
            }
            Ok(()) => {}
        }

        {
            let mut s = state.lock().unwrap();
            s.items[i].status = AppStatus::Installing;
            s.headline = format!("Installing {} ({}/{})...", slug, i + 1, total);
            s.overall_progress = (i as f32 + 0.75) / total as f32;
            ctx.request_repaint();
        }

        let install_res = Command::new(&out_path).arg("/S").status();
        let mut s = state.lock().unwrap();
        match install_res {
            Ok(status) if status.success() => {
                s.items[i].status = AppStatus::Done;
            }
            Ok(status) => {
                s.items[i].status = AppStatus::Failed(format!("Installer exited with {}", status));
                s.had_errors = true;
            }
            Err(e) => {
                s.items[i].status = AppStatus::Failed(format!("Failed to launch: {}", e));
                s.had_errors = true;
            }
        }
        s.overall_progress = (i + 1) as f32 / total as f32;
        ctx.request_repaint();
    }

    let _ = fs::remove_dir_all(&temp_dir);

    let mut s = state.lock().unwrap();
    s.overall_progress = 1.0;
    s.finished = true;
    s.headline = if s.had_errors {
        "Finished with errors — click Show details to view.".into()
    } else {
        "All selected apps installed successfully!".into()
    };
    ctx.request_repaint();
}

struct InstallerApp {
    state: Arc<Mutex<SharedState>>,
    cancel: Arc<AtomicBool>,
    expanded: bool,
}

impl InstallerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let slugs = parse_apps_from_exe_name();
        let items = slugs
            .into_iter()
            .map(|slug| AppItem {
                slug,
                status: AppStatus::Waiting,
            })
            .collect();

        let state = Arc::new(Mutex::new(SharedState {
            items,
            headline: "Preparing installation...".into(),
            overall_progress: 0.0,
            finished: false,
            had_errors: false,
        }));
        let cancel = Arc::new(AtomicBool::new(false));

        let state_bg = Arc::clone(&state);
        let cancel_bg = Arc::clone(&cancel);
        let ctx_bg = cc.egui_ctx.clone();
        thread::spawn(move || run_worker(state_bg, cancel_bg, ctx_bg));

        Self {
            state,
            cancel,
            expanded: false,
        }
    }
}

impl eframe::App for InstallerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let (headline, progress, finished, had_errors, rows) = {
            let s = self.state.lock().unwrap();
            let rows: Vec<(String, AppStatus)> = s
                .items
                .iter()
                .map(|it| (it.slug.clone(), it.status.clone()))
                .collect();
            (
                s.headline.clone(),
                s.overall_progress,
                s.finished,
                s.had_errors,
                rows,
            )
        };

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.strong("Kitcat Suites");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak("sagarsharma.in/apps");
                });
            });
            ui.separator();
            ui.add_space(6.0);

            if had_errors && finished {
                ui.colored_label(egui::Color32::from_rgb(239, 68, 68), &headline);
            } else if finished {
                ui.colored_label(egui::Color32::from_rgb(34, 197, 94), &headline);
            } else {
                ui.label(&headline);
            }

            ui.add_space(8.0);
            ui.add(
                egui::ProgressBar::new(progress)
                    .show_percentage()
                    .animate(!finished),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                let toggle_label = if self.expanded {
                    "Hide details (-)"
                } else {
                    "Show details (+)"
                };
                if ui.button(toggle_label).clicked() {
                    self.expanded = !self.expanded;
                    let h = if self.expanded {
                        WIN_HEIGHT_EXPANDED
                    } else {
                        WIN_HEIGHT_COMPACT
                    };
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        WIN_WIDTH, h,
                    )));
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if finished {
                        if ui.button("Close").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    } else {
                        let stopping = self.cancel.load(Ordering::Relaxed);
                        if ui
                            .add_enabled(!stopping, egui::Button::new(if stopping { "Stopping..." } else { "Stop" }))
                            .clicked()
                        {
                            self.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                });
            });

            if self.expanded {
                ui.add_space(8.0);
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for (slug, status) in &rows {
                            ui.horizontal(|ui| {
                                ui.strong(slug);
                                ui.label("—");
                                match status {
                                    AppStatus::Waiting => {
                                        ui.weak("Waiting");
                                    }
                                    AppStatus::Downloading(p) => {
                                        ui.label(format!("Downloading {:.0}%", p * 100.0));
                                    }
                                    AppStatus::Installing => {
                                        ui.label("Installing...");
                                    }
                                    AppStatus::Done => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(34, 197, 94),
                                            "Installed",
                                        );
                                    }
                                    AppStatus::Cancelled => {
                                        ui.weak("Cancelled");
                                    }
                                    AppStatus::Failed(err) => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(239, 68, 68),
                                            format!("Error: {}", err),
                                        );
                                    }
                                }
                            });
                        }
                    });
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../icon.png"))
        .expect("Failed to load icon.png");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([WIN_WIDTH, WIN_HEIGHT_COMPACT])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "Kitcat Suites Installer",
        options,
        Box::new(|cc| Ok(Box::new(InstallerApp::new(cc)))),
    )
}