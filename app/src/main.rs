//! Fleece: a chat window and a small AI coding workspace for your local Ollama models,
//! for Linux, Windows and Mac.

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod agent;
mod app;
mod chat_view;
mod code;
mod code_view;
mod dialogs;
mod editor;
mod images_view;
mod markdown;
mod listen;
mod policies;
mod save_chat;
mod shots;
mod speech;

pub const APP_ID: &str = "io.github.webhookstudios.Fleece";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What was asked for on the command line.
#[derive(Default, Clone)]
pub struct Args {
    pub send: Option<String>,
    pub code: Option<std::path::PathBuf>,
    pub models: bool,
    pub settings: bool,
}

const HELP: &str = "Usage: fleece [OPTION]

  -s, --send TEXT     Open a new chat and send this message
      --code FOLDER   Open a folder in Code mode
      --models        Open the window for downloading models
      --settings      Open the settings window
      --version       Show the version
  -h, --help          Show this help";

fn parse_args() -> Args {
    let mut args = Args::default();
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        match a.to_string_lossy().as_ref() {
            "-s" | "--send" => args.send = it.next().map(|v| v.to_string_lossy().to_string()),
            "--code" => {
                args.code = it.next().map(|v| {
                    let p = std::path::PathBuf::from(v);
                    std::path::absolute(&p).unwrap_or(p)
                })
            }
            "--models" => args.models = true,
            "--settings" => args.settings = true,
            "--version" => {
                println!("Fleece {VERSION}");
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => {
                if let Some(v) = other.strip_prefix("--send=") {
                    args.send = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--code=") {
                    args.code = Some(std::path::absolute(v).unwrap_or_else(|_| v.into()));
                } else {
                    eprintln!("fleece: unknown option {other}\n\n{HELP}");
                    std::process::exit(2);
                }
            }
        }
    }
    args
}

struct Shell(app::FleeceApp, Option<shots::Shots>);

impl eframe::App for Shell {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(events) = self.1.as_mut().and_then(|s| s.input.pop_front()) {
            raw.events.extend(events);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.0.frame_start(&ctx);
        if let Some(s) = &mut self.1 {
            s.tick(&ctx, &mut self.0);
        }
        match self.0.mode {
            app::Mode::Chat => chat_view::window(&mut self.0, ui),
            app::Mode::Code => code_view::window(&mut self.0, ui),
            app::Mode::Images => images_view::window(&mut self.0, ui),
            app::Mode::Speech => speech::window(&mut self.0, ui),
        }
        dialogs::show(&mut self.0, &ctx);
        if let Some(images) = &mut self.0.images {
            images_ui::dialogs(images, &ctx);
        }
        let a = &mut self.0;
        // One first-launch window at a time.
        if a.config.welcome_seen && sedge_kit::shared::overlays(&ctx, &mut a.follower, &mut a.config.theme, &mut a.config.scheme, &mut a.config.accent).changed {
            a.save_config();
        }
        self.0.frame_end(&ctx);
        open_links(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.0.on_exit();
    }
}

/// Opens clicked links in the web browser. Left to eframe they'd do nothing: it is built without
/// its own way to open them.
fn open_links(ctx: &egui::Context) {
    ctx.output_mut(|o| {
        o.commands.retain(|c| match c {
            egui::OutputCommand::OpenUrl(link) => {
                let _ = open::that_detached(&link.url);
                false
            }
            _ => true,
        });
    });
}

fn main() -> eframe::Result {
    let args = parse_args();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/fleece-256.png")).ok();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Fleece")
        .with_app_id(APP_ID)
        .with_inner_size([1320.0, 840.0])
        .with_min_inner_size([880.0, 560.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let shots = std::env::var_os("FLEECE_SHOT").is_some();
    // Test runs don't save their window size.
    let options = eframe::NativeOptions { viewport, persist_window: !shots, ..Default::default() };
    eframe::run_native("Fleece", options, Box::new(move |cc| Ok(Box::new(Shell(app::FleeceApp::new(cc, args), shots::Shots::from_env())))))
}
