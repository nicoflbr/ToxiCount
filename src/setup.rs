//! Setup window (`toxicount.exe --setup`, also shown on the first start): who rates the
//! messages, the world leaderboard question and autostart with League.

use crate::config::{self, Config};
use crate::rater::{self, Choice, Status};
use eframe::egui;
use std::sync::{Arc, Mutex};

const GOLD: egui::Color32 = egui::Color32::from_rgb(200, 170, 110);
const GREEN: egui::Color32 = egui::Color32::from_rgb(63, 179, 127);
const RED: egui::Color32 = egui::Color32::from_rgb(229, 83, 75);
const GREY: egui::Color32 = egui::Color32::from_rgb(150, 156, 172);

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Rating,
    Leaderboard,
    Autostart,
    Done,
}

struct Setup {
    page: Page,
    /// Filled by a background thread (Ollama and Claude checks take a moment).
    status: Arc<Mutex<Option<Status>>>,
    choice: Choice,
    choice_from_recommendation: bool,
    join: bool,
    name: String,
    autostart: bool,
    message: String,
    summary: Vec<String>,
}

pub fn run(cfg: &Config) -> eframe::Result<()> {
    let status = Arc::new(Mutex::new(None));
    {
        let (s, c) = (status.clone(), cfg.clone());
        std::thread::spawn(move || *s.lock().unwrap() = Some(rater::detect(&c)));
    }
    let lb = crate::leaderboard::settings();
    let installed = !crate::installed_by_installer()
        && std::env::current_exe().map(|p| p == config::data_dir().join("app").join("toxicount.exe")).unwrap_or(false);
    let app = Setup {
        page: Page::Rating,
        status,
        choice: Choice::from_config(cfg),
        // Without an existing choice the recommendation is applied once it is known.
        choice_from_recommendation: true,
        join: lb.enabled,
        name: lb.name,
        autostart: installed || autostart_registered(),
        message: String::new(),
        summary: Vec::new(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("ToxiCount setup").with_inner_size([560.0, 470.0]).with_resizable(false),
        ..Default::default()
    };
    eframe::run_native("ToxiCount setup", options, Box::new(move |_cc| Ok(Box::new(app))))
}

fn autostart_registered() -> bool {
    std::process::Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "ToxiCount"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn check(ui: &mut egui::Ui, ok: bool, text: &str) {
    ui.label(egui::RichText::new(format!("{} {text}", if ok { "OK  " } else { "No  " })).color(if ok { GREEN } else { GREY }));
}

impl Setup {
    fn rating(&mut self, ui: &mut egui::Ui) {
        ui.heading("Who rates the chat messages?");
        ui.add_space(6.0);
        let status = self.status.lock().unwrap().clone();
        let Some(st) = status else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking Claude Code and Ollama...");
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            return;
        };
        if std::mem::take(&mut self.choice_from_recommendation) && !self.had_choice() {
            self.choice = st.recommended.clone();
        }
        check(ui, st.claude_cli, "Claude Code installed");
        check(ui, st.claude_token, "Claude token set up (claude setup-token, see README)");
        check(ui, st.ollama_running, &if st.ollama_running { format!("Ollama running, {} models", st.ollama_models.len()) } else { "Ollama running".into() });
        ui.add_space(6.0);
        ui.label(egui::RichText::new(format!("Recommended: {}", st.reason)).color(GOLD));
        ui.add_space(8.0);
        ui.radio_value(&mut self.choice.backend, "claude".to_string(), "Claude (subscription, most accurate)");
        ui.radio_value(&mut self.choice.backend, "ollama".to_string(), "Local model with Ollama (no subscription, faster, a bit less accurate)");
        ui.add_enabled_ui(self.choice.backend == "claude", |ui| {
            ui.checkbox(&mut self.choice.fallback, "Use the local model when Claude is not available");
        });
        let mut models: Vec<String> = st.ollama_models.clone();
        for m in rater::PREFERRED_MODELS {
            if !models.iter().any(|x| x == m) {
                models.push(m.to_string());
            }
        }
        ui.horizontal(|ui| {
            ui.label("Local model:");
            egui::ComboBox::from_id_salt("model").selected_text(self.choice.ollama_model.clone()).show_ui(ui, |ui| {
                for m in &models {
                    let installed = st.ollama_models.contains(m);
                    ui.selectable_value(&mut self.choice.ollama_model, m.clone(), if installed { m.clone() } else { format!("{m} (not installed)") });
                }
            });
        });
        let needs_local = self.choice.backend == "ollama" || self.choice.fallback;
        if needs_local && !st.ollama_models.contains(&self.choice.ollama_model) {
            ui.label(egui::RichText::new(format!("Install first: winget install Ollama.Ollama, then ollama pull {}", self.choice.ollama_model)).color(RED).small());
        }
        if self.choice.backend == "claude" && !(st.claude_cli && st.claude_token) {
            ui.label(egui::RichText::new("Claude is not ready yet: install Claude Code and run claude setup-token (see README).").color(RED).small());
        }
    }

    /// Whether config.json already held a choice before this setup (not the defaults).
    fn had_choice(&self) -> bool {
        // Defaults are "claude" with fallback on; a changed config means the player chose before.
        let c = config::read();
        c.rating_backend != "claude" || !c.rating_fallback || c.ollama_model != Config::default().ollama_model
    }

    fn leaderboard(&mut self, ui: &mut egui::Ui) {
        ui.heading("Join the world leaderboard?");
        ui.add_space(6.0);
        ui.label("Compare yourself with other ToxiCount players: most insults collected, highest share of positive messages, longest streak of clean games, most positive messages this week.");
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Shared per finished game: only the counts (positive, negative, toxic), win or loss and the start time, under a name you choose. No chat texts (sharing your most original insults is a separate choice on the statistics page), never names of other players, no Riot ID. You can leave at any time on the statistics page, which deletes all your data online.").color(GREY));
        ui.add_space(10.0);
        ui.checkbox(&mut self.join, "Yes, I want to take part");
        ui.add_enabled_ui(self.join, |ui| {
            ui.horizontal(|ui| {
                ui.label("Display name:");
                ui.add(egui::TextEdit::singleline(&mut self.name).char_limit(20).hint_text("3 to 20 characters"));
            });
        });
    }

    fn autostart(&mut self, ui: &mut egui::Ui) {
        ui.heading("Start with League?");
        ui.add_space(6.0);
        if crate::installed_by_installer() {
            ui.label("ToxiCount can start by itself as soon as the League client runs and quit again after it closes. For this a small watcher is added to Windows autostart.");
        } else {
            ui.label("ToxiCount can start by itself as soon as the League client runs and quit again after it closes. For this the program is copied to Documents\\ToxiCount\\app and a small watcher is added to Windows autostart.");
        }
        ui.add_space(10.0);
        ui.checkbox(&mut self.autostart, "Start ToxiCount automatically with League");
    }

    /// Saves everything. Returns an error to show instead of going on.
    fn finish(&mut self) -> Result<(), String> {
        self.summary.clear();
        self.choice.save();
        let c = &self.choice;
        self.summary.push(if c.backend == "claude" {
            format!("Rating: Claude{}", if c.fallback { format!(", local fallback {}", c.ollama_model) } else { String::new() })
        } else {
            format!("Rating: local model {}", c.ollama_model)
        });
        let lb = crate::leaderboard::settings();
        if self.join {
            let name = crate::leaderboard::opt_in(&self.name)?;
            self.summary.push(format!("World leaderboard: taking part as {name}"));
        } else if lb.enabled {
            crate::leaderboard::leave()?;
            self.summary.push("World leaderboard: left, data deleted".into());
        } else {
            self.summary.push("World leaderboard: not taking part".into());
        }
        if self.autostart {
            let out = crate::install_autostart();
            self.summary.push(if out.contains("FAILED") || out.contains("Cannot") { format!("Autostart: problem: {}", out.lines().next().unwrap_or("")) } else { "Autostart with League: on".into() });
        } else {
            crate::remove_autostart();
            self.summary.push("Autostart: off (start toxicount.exe yourself)".into());
        }
        config::log(&format!("Setup finished: {}", self.summary.join("; ")));
        Ok(())
    }
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Panel::bottom("buttons").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let back = match self.page {
                    Page::Leaderboard => Some(Page::Rating),
                    Page::Autostart => Some(Page::Leaderboard),
                    _ => None,
                };
                if let Some(p) = back {
                    if ui.button("Back").clicked() {
                        self.page = p;
                        self.message.clear();
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match self.page {
                    Page::Rating => {
                        if ui.button("Next").clicked() {
                            self.page = Page::Leaderboard;
                        }
                    }
                    Page::Leaderboard => {
                        if ui.button("Next").clicked() {
                            let n = self.name.trim().chars().count();
                            if self.join && !(3..=20).contains(&n) {
                                self.message = "Please enter a display name with 3 to 20 characters.".into();
                            } else {
                                self.message.clear();
                                self.page = Page::Autostart;
                            }
                        }
                    }
                    Page::Autostart => {
                        if ui.button("Finish").clicked() {
                            match self.finish() {
                                Ok(()) => {
                                    self.message.clear();
                                    self.page = Page::Done;
                                }
                                Err(e) => self.message = e,
                            }
                        }
                    }
                    Page::Done => {
                        if ui.button("Close").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                });
            });
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.label(egui::RichText::new("ToxiCount").strong().size(20.0).color(GOLD));
            let step = match self.page {
                Page::Rating => "Step 1 of 3",
                Page::Leaderboard => "Step 2 of 3",
                Page::Autostart => "Step 3 of 3",
                Page::Done => "Done",
            };
            ui.label(egui::RichText::new(step).color(GREY).small());
            ui.separator();
            match self.page {
                Page::Rating => self.rating(ui),
                Page::Leaderboard => self.leaderboard(ui),
                Page::Autostart => self.autostart(ui),
                Page::Done => {
                    ui.heading("All set");
                    ui.add_space(6.0);
                    for line in &self.summary {
                        ui.label(line);
                    }
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("You can change everything later on the statistics page or with toxicount.exe --setup.").color(GREY));
                }
            }
            if !self.message.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&self.message).color(RED));
            }
        });
    }
}
