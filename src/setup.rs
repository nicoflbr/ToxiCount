//! Setup window (`toxicount.exe --setup`, also shown on the first start): who rates the
//! messages (and setting up Claude or the local model from nothing), the world leaderboard
//! question and autostart with League.

use crate::config::{self, Config};
use crate::install;
use crate::rater::{self, Choice, Status};
use eframe::egui;
use std::sync::{Arc, Mutex};

use crate::{BRAND as GREEN, GOLD, RED};
const GREY: egui::Color32 = egui::Color32::from_rgb(150, 156, 172);

/// A setup job: Claude Code with the player's own sign-in, checking the player's API key, or
/// Ollama with the local model.
#[derive(PartialEq, Clone, Copy, Debug)]
enum Job {
    Claude,
    ApiKey,
    Local,
}

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Rating,
    Leaderboard,
    Autostart,
    Done,
}

/// Window title. An update looks for it, to not close the setup while it works.
pub const TITLE: &str = "ToxiCount setup";

struct Setup {
    page: Page,
    /// Filled by a background thread (Ollama and Claude checks take a moment).
    status: Arc<Mutex<Option<Status>>>,
    choice: Choice,
    choice_from_recommendation: bool,
    join: bool,
    name: String,
    autostart: bool,
    auto_update: bool,
    message: String,
    summary: Vec<String>,
    cfg: Config,
    progress: install::Shared,
    /// Job running or last run, and jobs still to run (from the installer's choice).
    job: Option<Job>,
    queue: Vec<Job>,
    /// API key typed into the setup; cleared once it is checked and saved.
    api_key: String,
}

/// `prepare`: jobs the installer asked for ("claude", "local"), started right away.
pub fn run(cfg: &Config, prepare: &str) -> eframe::Result<()> {
    let status = Arc::new(Mutex::new(None));
    detect(&status, cfg);
    let queue = prepare
        .split(',')
        .filter_map(|j| match j.trim() {
            "claude" => Some(Job::Claude),
            "local" => Some(Job::Local),
            _ => None,
        })
        .collect();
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
        auto_update: cfg.auto_update,
        message: String::new(),
        summary: Vec::new(),
        cfg: cfg.clone(),
        progress: Arc::new(Mutex::new(install::Progress::default())),
        job: None,
        queue,
        api_key: String::new(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(crate::window_icon()).with_title(TITLE).with_inner_size([600.0, 600.0]).with_resizable(false),
        ..Default::default()
    };
    eframe::run_native(TITLE, options, Box::new(move |_cc| Ok(Box::new(app))))
}

/// Checks Claude Code and Ollama in the background (takes a moment).
fn detect(status: &Arc<Mutex<Option<Status>>>, cfg: &Config) {
    let (s, c) = (status.clone(), cfg.clone());
    std::thread::spawn(move || {
        let st = rater::detect(&c);
        *s.lock().unwrap() = Some(st);
    });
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
        check(ui, st.claude_ready, if st.claude_api_key { "Claude ready (your API key)" } else { "Claude ready (Claude Code signed in)" });
        check(ui, st.ollama_running, &if st.ollama_running { format!("Ollama running, {} models", st.ollama_models.len()) } else { "Ollama running".into() });
        self.jobs(ui, &st);
        ui.add_space(6.0);
        ui.label(egui::RichText::new(format!("Recommended: {}", st.reason)).color(GOLD));
        ui.add_space(8.0);
        ui.radio_value(&mut self.choice.backend, "ollama".to_string(), "Local model with Ollama (free, everything stays on your PC)");
        ui.radio_value(&mut self.choice.backend, "claude".to_string(), "Claude (most accurate; your own API key or Claude Code)");
        ui.label(egui::RichText::new("With Claude the chat messages are sent to Anthropic (USA) for rating; player names are replaced by \"Player 1\", \"Player 2\" first. Through Claude Code it uses your Claude subscription: Anthropic's rules for other apps may change, an API key is the safe way.").color(GREY).small());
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
            ui.label(egui::RichText::new("The local model is not installed yet: use \"Install local model\" above.").color(RED).small());
        }
        if self.choice.backend == "claude" && !st.claude_ready {
            ui.label(egui::RichText::new("Claude is not ready yet: enter an API key or use \"Set up Claude\" above.").color(RED).small());
        }
    }

    /// Buttons to set up Claude or the local model from nothing, and the progress of a running job.
    fn jobs(&mut self, ui: &mut egui::Ui, st: &Status) {
        let p = self.progress.lock().unwrap().clone();
        // A finished job: use what it set up, then check again (the next queued job waits for it).
        if !p.running {
            if let Some(job) = self.job.take() {
                if matches!(p.result, Some(Ok(_))) {
                    let claude_ready = job != Job::Local || st.claude_ready;
                    match job {
                        Job::Claude | Job::ApiKey => self.choice.backend = "claude".into(),
                        Job::Local => {
                            self.choice.ollama_model = rater::PREFERRED_MODELS[0].to_string();
                            if claude_ready {
                                self.choice.fallback = true;
                            } else {
                                self.choice.backend = "ollama".into();
                            }
                        }
                    }
                    self.choice_from_recommendation = false;
                }
                // The job may have stored an API key.
                self.cfg = config::read();
                self.api_key.clear();
                *self.status.lock().unwrap() = None;
                detect(&self.status, &self.cfg);
                ui.ctx().request_repaint();
                return;
            }
            if !self.queue.is_empty() {
                let next = self.queue.remove(0);
                let done = match next {
                    Job::Claude | Job::ApiKey => st.claude_ready,
                    Job::Local => st.ollama_models.iter().any(|m| m == rater::PREFERRED_MODELS[0]),
                };
                if !done {
                    self.start(next);
                }
                ui.ctx().request_repaint();
                return;
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!p.running, |ui| {
                if !st.claude_ready && ui.button("Set up Claude").on_hover_text("Installs Claude Code if needed and opens its sign-in, where you sign in with your Claude subscription yourself.").clicked() {
                    self.start(Job::Claude);
                }
                if !st.ollama_models.iter().any(|m| m == rater::PREFERRED_MODELS[0])
                    && ui.button("Install local model").on_hover_text("Installs Ollama if needed (official installer, about 2 GB) and downloads the ToxiCount model (about 5 GB). Best with a graphics card with 6 GB video memory or more.").clicked()
                {
                    self.start(Job::Local);
                }
            });
        });
        if !st.claude_api_key {
            ui.horizontal(|ui| {
                ui.label("Claude API key:");
                ui.add(egui::TextEdit::singleline(&mut self.api_key).password(true).hint_text("sk-ant-api...").desired_width(220.0));
                ui.add_enabled_ui(!p.running && !self.api_key.trim().is_empty(), |ui| {
                    if ui.button("Check and save").clicked() {
                        self.start(Job::ApiKey);
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Pay per use, about 3 cents per game with Sonnet.").color(GREY).small());
                ui.hyperlink_to(egui::RichText::new("Create a key").small(), "https://console.anthropic.com/settings/keys");
            });
        } else if ui.small_button("Remove API key").clicked() {
            self.cfg = config::update(|c| c.anthropic_api_key.clear());
            *self.status.lock().unwrap() = None;
            detect(&self.status, &self.cfg);
        }
        if p.running || p.result.is_some() {
            ui.add_space(4.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if p.running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(&p.step);
                    });
                    if let Some(f) = p.fraction {
                        ui.add(egui::ProgressBar::new(f).show_percentage());
                    }
                    if !p.hint.is_empty() {
                        ui.label(egui::RichText::new(&p.hint).color(GOLD).small());
                    }
                    if !p.url.is_empty() {
                        ui.hyperlink_to("Browser did not open? Open the sign-in page", &p.url);
                    }
                    for l in p.log.iter().rev().take(4).rev() {
                        ui.label(egui::RichText::new(l).color(GREY).small());
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
                } else {
                    match &p.result {
                        Some(Ok(m)) => {
                            ui.label(egui::RichText::new(format!("OK  {m}")).color(GREEN));
                        }
                        Some(Err(e)) => {
                            ui.label(egui::RichText::new(format!("Setup failed: {e}")).color(RED));
                            for l in p.log.iter().rev().take(4).rev() {
                                ui.label(egui::RichText::new(l).color(GREY).small());
                            }
                            ui.label(egui::RichText::new("Try again with the button above, or see the README for the manual steps.").color(GREY).small());
                        }
                        None => {}
                    }
                }
            });
        }
    }

    fn start(&mut self, job: Job) {
        self.job = Some(job);
        let (cfg, model) = (self.cfg.clone(), rater::PREFERRED_MODELS[0].to_string());
        match job {
            Job::Claude => install::start(&self.progress, move |p| install::setup_claude(p, &cfg.claude_path, &cfg.claude_model)),
            Job::ApiKey => {
                let key = self.api_key.clone();
                install::start(&self.progress, move |p| install::setup_api_key(p, &key, &cfg.claude_model))
            }
            Job::Local => install::start(&self.progress, move |p| install::setup_local(p, &cfg.ollama_url, &model)),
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
        ui.hyperlink_to("Privacy details", "https://github.com/nicoflbr/ToxiCount/blob/master/PRIVACY.md");
        ui.add_space(4.0);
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
        ui.add_space(18.0);
        ui.heading("Stay up to date?");
        ui.add_space(6.0);
        ui.label(if crate::installed_by_installer() {
            "ToxiCount can look for new versions on GitHub and install them after you quit it, never during a game. Settings and statistics stay."
        } else {
            "ToxiCount can look for new versions on GitHub and tell you about them, never during a game. You download the new version yourself."
        });
        ui.label(egui::RichText::new("GitHub sees your IP address like with any download; nothing about you or your games is sent.").color(GREY).small());
        ui.add_space(10.0);
        ui.checkbox(&mut self.auto_update, if crate::installed_by_installer() { "Update ToxiCount automatically" } else { "Look for new versions automatically" });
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
        let auto_update = self.auto_update;
        config::update(|c| c.auto_update = auto_update);
        self.summary.push(format!("Automatic updates: {}", if auto_update { "on" } else { "off" }));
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
                        let busy = self.progress.lock().unwrap().running || !self.queue.is_empty();
                        if ui.add_enabled(!busy, egui::Button::new("Next")).clicked() {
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
            crate::brand_title(ui, 20.0);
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
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(crate::RIOT_DISCLAIMER).color(GREY).small());
                }
            }
            if !self.message.is_empty() {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(&self.message).color(RED));
            }
        });
    }
}
