//! ToxiCount: counts positive, negative and toxic chat messages in online games
//! (League of Legends first; more games through adapters, see `adapters`).
//! Live overlay, a summary after every game, overall statistics.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adapters;
mod achievements;
mod badges;
mod claude;
mod config;
mod engine;
mod http;
mod image;
mod install;
mod leaderboard;
mod ocr;
mod phone;
mod rater;
mod reveal;
mod server;
mod setup;
mod sound;
mod store;
mod update;

use eframe::egui;
use engine::{Shared, State};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Riot's required notice for products using its games (General Policies), shown in the setup
/// window, on the statistics page and in the README.
pub const RIOT_DISCLAIMER: &str = "ToxiCount isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.";

fn main() -> eframe::Result<()> {
    unsafe {
        // Real pixels for the screen capture, also at 125 % / 150 % scaling.
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let first_start = !config::exists();
    let cfg = config::load();
    install::remove_legacy_token();
    // "--prepare=claude,local" from the installer: set these up in the setup window, then start.
    let prepare = std::env::args().find_map(|a| a.strip_prefix("--prepare=").map(str::to_string));
    let mode = std::env::args().nth(1).filter(|m| !m.starts_with("--prepare="));
    if mode.as_deref() == Some("--setup") {
        // "--setup --prepare=claude,local": the installer asks to set these up right away.
        return setup::run(&cfg, &prepare.unwrap_or_default());
    }
    // First start by hand (not by the autostart watcher): ask the setup questions first.
    if (first_start || prepare.is_some()) && mode.is_none() && std::env::var("TOXICOUNT_AUTO").is_err() {
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--setup");
            if let Some(p) = &prepare {
                cmd.arg(format!("--prepare={p}"));
            }
            let _ = cmd.status();
        }
    }
    let cfg = config::load();
    if mode.as_deref() == Some("--watch") {
        watcher(&cfg);
        return Ok(());
    }
    if let Some(mode) = mode {
        check_mode(&mode, &cfg);
        return Ok(());
    }
    config::log("Started");
    store::migrate_files();

    let shared: Shared = Arc::new(Mutex::new(State::default()));
    {
        let (c, s) = (cfg.clone(), shared.clone());
        std::thread::spawn(move || engine::client_loop(c, s));
        let (c, s) = (cfg.clone(), shared.clone());
        std::thread::spawn(move || engine::ocr_loop(c, s));
        let (c, s) = (cfg.clone(), shared.clone());
        std::thread::spawn(move || engine::rating_loop(c, s));
        let (p, s) = (cfg.port, shared.clone());
        std::thread::spawn(move || server::start(p, s));
        let (p, s) = (cfg.port, shared.clone());
        std::thread::spawn(move || engine::badge_loop(p, s));
        leaderboard::init(&cfg.leaderboard_url);
        let s = shared.clone();
        std::thread::spawn(move || leaderboard::sync_loop(s));
        let s = shared.clone();
        std::thread::spawn(move || update::auto_loop(s));
        if cfg.phone_enabled {
            let p = cfg.phone_port;
            std::thread::spawn(move || phone::start(p));
        }
    }

    let (sw, _) = screen_size();
    let x = if cfg.overlay_x < 0.0 { sw + cfg.overlay_x } else { cfg.overlay_x };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(window_icon())
            .with_title("ToxiCount")
            .with_inner_size([300.0, 120.0])
            .with_position([x, cfg.overlay_y])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false),
        ..Default::default()
    };
    let s = shared.clone();
    let result = eframe::run_native(
        "ToxiCount",
        options,
        Box::new(move |_cc| Ok(Box::new(Overlay { shared, port: cfg.port, click_through: false, notice_icons: None }))),
    );
    // Closed with Alt+F4.
    if !update::recording(&s) {
        update::on_quit();
    }
    result
}

/// Check modes for the setup. Output goes to `check.txt` in the data folder,
/// because the release build has no console window.
fn check_mode(mode: &str, cfg: &config::Config) {
    let mut out = String::new();
    match mode {
        // Reads the configured chat region (or the whole screen with --ocr-test-full).
        "--ocr-test" | "--ocr-test-full" => {
            let adapter = check_adapter(cfg);
            let region = if mode == "--ocr-test-full" {
                config::Region { x: 0.0, y: 0.0, width: 1.0, height: 1.0 }
            } else {
                adapters::chat_region(cfg, adapter.as_ref())
            };
            out += &format!("Game: {}\n", adapter.name());
            match ocr::Reader::new(cfg) {
                Ok(r) => match r.with_debug().read_raw(&region) {
                    Ok(lines) => {
                        out += &format!("{} lines recognized (image: ocr_last.bmp)\n", lines.len());
                        for l in &lines {
                            out += &format!("{:>5.0} {:>5.0} {:>3.0}  {}\n", l.x, l.y, l.h, l.text);
                        }
                        out += "\nRecognized chat messages:\n";
                        for c in adapter.parse_chat(&lines) {
                            out += &format!("  [{}] {} : {}\n", c.timestamp, c.sender, c.text);
                        }
                    }
                    Err(e) => out += &format!("Error: {e}\n"),
                },
                Err(e) => out += &format!("Error: {e}\n"),
            }
        }
        // Replays ocr_history.txt through the recognition and shows which messages would be counted.
        "--ocr-replay" => {
            let path = std::env::args()
                .nth(2)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| config::data_dir().join("ocr_history.txt"));
            match std::fs::read_to_string(&path) {
                Err(e) => out += &format!("Cannot read {}: {e}\n", path.display()),
                Ok(content) => {
                    // Optional: starting state from a game file (third parameter). Its messages
                    // count as old, so the double reading window does not apply to them.
                    let mut stored: Vec<ocr::Known> = std::env::args()
                        .nth(3)
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .and_then(|s| serde_json::from_str::<store::Game>(&s).ok())
                        .map(|g| {
                            g.messages
                                .into_iter()
                                .filter(|m| m.source == "ingame")
                                .map(|m| ocr::Known { sender: m.sender, text: m.text, time_ms: i64::MIN / 2 })
                                .collect()
                        })
                        .unwrap_or_default();
                    let start = stored.len();
                    // Same path as the live engine (alignment, confirmation, leaked tails, double readings).
                    let adapter = check_adapter(cfg);
                    let own_name = std::env::var("TOXICOUNT_OWN_NAME").unwrap_or_default();
                    let mut tracker = ocr::Tracker::default();
                    // Optional: TOXICOUNT_REPLAY_TEAMS = a game file whose senders with a team give
                    // the champions of the match, for the same filters as the live engine.
                    let players: Vec<adapters::Player> = std::env::var("TOXICOUNT_REPLAY_TEAMS")
                        .ok()
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .and_then(|s| serde_json::from_str::<store::Game>(&s).ok())
                        .map(|g| {
                            let mut p: Vec<adapters::Player> = Vec::new();
                            for m in g.messages.iter().filter(|m| !m.team.is_empty()) {
                                let c = m.sender.rfind('(').map(|i| m.sender[i + 1..].trim_end_matches(')').to_string()).unwrap_or_default();
                                if !c.is_empty() && !p.iter().any(|x| x.character == c) {
                                    p.push(adapters::Player { character: c, ally: m.team == "ally" });
                                }
                            }
                            p
                        })
                        .unwrap_or_default();
                    // The history stores only the time of day: count a jump backwards as the next
                    // day, so lines of an earlier day never count as recent.
                    let (mut day, mut last) = (0i64, 0i64);
                    for block in content.split("=== ").filter(|b| !b.trim().is_empty()) {
                        let mut lines = block.lines();
                        let time = lines.next().unwrap_or("").trim().to_string();
                        let clock = ocr::history_time_ms(&time).unwrap_or(last);
                        if clock < last {
                            day += 1;
                        }
                        last = clock;
                        let now = day * 86_400_000 + clock;
                        let raw: Vec<ocr::OcrLine> = lines.filter_map(ocr::history_line).collect();
                        for name in adapter.filtered_senders(&raw) {
                            out += &format!("{time}  hidden by the game (zero-tolerance): {name}\n");
                        }
                        let image = adapter.parse_chat(&raw);
                        let update = tracker.step(&stored, &image, &own_name, now);
                        for (si, text) in update.improved {
                            out += &format!("{time}  improved: {} -> {text}\n", stored[si].text);
                            stored[si].text = text;
                        }
                        for n in update.new {
                            if !ocr::is_own_sender(&n.sender, &own_name) && !engine::champion_possible(&n.sender, &players) {
                                out += &format!("{time}  dropped (unknown champion): {} : {}\n", n.sender, n.text);
                                continue;
                            }
                            let ping = if adapter.is_ping(&n.text) || (n.channel.is_empty() && engine::starts_like_ping(&n.text, &players)) { "  (ping)" } else { "" };
                            out += &format!("{time}  new: {} : {}{ping}\n", n.sender, n.text);
                            stored.push(ocr::Known { sender: n.sender, text: n.text, time_ms: now });
                        }
                    }
                    out += &format!("\n{} messages counted ({} from the starting state):\n", stored.len(), start);
                    for n in &stored[start..] {
                        out += &format!("  {}\n", n.text);
                    }
                }
            }
        }
        // Autostart: copies the program to the data folder and registers the watcher under
        // HKCU\...\Run. The watcher starts ToxiCount as soon as the League client is running.
        "--install-autostart" => out += &install_autostart(),
        "--remove-autostart" => {
            out += &format!("Autostart entry removed: {}\n", if remove_autostart() { "ok" } else { "not found" });
        }
        // Used by the uninstaller: deletes the player's data from the world leaderboard.
        // For the uninstaller: what the setup installed (--extras-summary <file>), and removing it.
        "--extras-summary" => {
            let text = install::extras_summary().join("\n");
            match std::env::args().nth(2) {
                Some(file) => {
                    let _ = std::fs::write(file, text);
                }
                None => println!("{text}"),
            }
            return;
        }
        "--remove-extras" => {
            for l in install::remove_extras(&cfg.ollama_url) {
                println!("{l}");
            }
            return;
        }
        "--leaderboard-leave" => {
            leaderboard::init(&cfg.leaderboard_url);
            match leaderboard::leave() {
                Ok(()) => out += "World leaderboard: left, online data deleted (or never joined)\n",
                Err(e) => out += &format!("World leaderboard: leaving failed: {e}\n"),
            }
        }
        // Rates sample messages with the configured backend (some in other languages, to test the translation).
        // Runs a setup job in the console: --setup-run claude | local (same as the setup window's buttons).
        "--setup-run" => {
            let what = std::env::args().nth(2).unwrap_or_default();
            let p: install::Shared = Default::default();
            let c = cfg.clone();
            match what.as_str() {
                "claude" => install::start(&p, move |p| install::setup_claude(p, &c.claude_path, &c.claude_model)),
                "local" => {
                    let model = std::env::args().nth(3).unwrap_or_else(|| rater::PREFERRED_MODELS[0].to_string());
                    install::start(&p, move |p| install::setup_local(p, &c.ollama_url, &model))
                }
                _ => {
                    println!("Usage: --setup-run claude | local");
                    return;
                }
            }
            let (mut step, mut seen) = (String::new(), std::collections::HashSet::new());
            loop {
                std::thread::sleep(std::time::Duration::from_millis(400));
                let s = p.lock().unwrap().clone();
                if s.step != step {
                    println!("== {}", s.step);
                    step = s.step.clone();
                }
                for l in s.log.iter().chain(std::iter::once(&s.hint)).filter(|l| !l.is_empty()) {
                    if seen.insert(l.clone()) {
                        println!("   {l}");
                    }
                }
                if let Some(r) = s.result {
                    println!("{}", match r { Ok(m) => format!("OK: {m}"), Err(e) => format!("FAILED: {e}") });
                    return;
                }
            }
        }
        "--claude-test" | "--rating-test" => {
            let samples = [
                "gg wp, well played", "well that went really good", "ff15 jungle diff", "drag 1 min", "uninstall du hurensohn",
                "?", "nice gank!", "go [censored] yourself", "wow great job jungle, 0 ganks", "are you smurfing",
                "smurf kid ruining games", "du bist so ein spast", "putain de merde t'es nul",
                "your map awareness is a loading screen", "noob",
            ];
            let inputs: Vec<claude::Input> =
                samples.iter().map(|t| claude::Input { source: "ingame".into(), text: t.to_string(), ..Default::default() }).collect();
            match rater::Backend::from_config(cfg) {
                Err(e) => out += &format!("{e}\n"),
                Ok(backend) => {
                    out += &format!("Backend: {}\n", backend.label());
                    let start = std::time::Instant::now();
                    let a = check_adapter(cfg);
                    let info = claude::GameInfo { name: a.name(), hints: a.rating_hints() };
                    match backend.rate(&info, &[], &inputs) {
                        Ok(verdicts) => {
                            for (t, v) in samples.iter().zip(verdicts) {
                                out += &format!("{t:35} => {v:?}\n");
                            }
                        }
                        Err(e) => out += &format!("Error: {e}\n"),
                    }
                    out += &format!("Duration: {:.1} s\n", start.elapsed().as_secs_f32());
                }
            }
        }
        // For comparing rating models: writes the exact prompt for every case of an evaluation
        // file ([{context: [...], message: {...}}]) as a JSON list to the second file.
        "--prompt-dump" => {
            let input = |v: &serde_json::Value| claude::Input {
                source: v["source"].as_str().unwrap_or("ingame").into(),
                sender: v["sender"].as_str().unwrap_or("").into(),
                text: v["text"].as_str().unwrap_or("").into(),
                own: v["own"].as_bool().unwrap_or(false),
                channel: v["channel"].as_str().unwrap_or("").into(),
                team: v["team"].as_str().unwrap_or("").into(),
            };
            let (from, to) = (std::env::args().nth(2).unwrap_or_default(), std::env::args().nth(3).unwrap_or_default());
            match std::fs::read_to_string(&from).ok().and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(&s).ok()) {
                None => out += "Usage: --prompt-dump <eval.json> <prompts.json> (cases: {context, message} or {context, messages})\n",
                Some(cases) => {
                    let a = check_adapter(cfg);
                    let info = claude::GameInfo { name: a.name(), hints: a.rating_hints() };
                    let prompts: Vec<String> = cases
                        .iter()
                        .map(|c| {
                            let context: Vec<claude::Input> = c["context"].as_array().map(|a| a.iter().map(input).collect()).unwrap_or_default();
                            // One message ("message") or a batch as in a live game ("messages").
                            let messages: Vec<claude::Input> = match c["messages"].as_array() {
                                Some(a) => a.iter().map(input).collect(),
                                None => vec![input(&c["message"])],
                            };
                            claude::prompt(&info, &context, &messages)
                        })
                        .collect();
                    let _ = std::fs::write(&to, serde_json::to_string(&prompts).unwrap_or_default());
                    out += &format!("{} prompts written\n", prompts.len());
                }
            }
        }
        // Like --prompt-dump for the originality prompt: [{text, translation?, ally_all_chat?}] in
        // batches of 25 as in the catch-up, one prompt per batch.
        "--originality-dump" => {
            let (from, to) = (std::env::args().nth(2).unwrap_or_default(), std::env::args().nth(3).unwrap_or_default());
            match std::fs::read_to_string(&from).ok().and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(&s).ok()) {
                None => out += "Usage: --originality-dump <messages.json> <prompts.json> (entries: {text, translation, ally_all_chat})\n",
                Some(list) => {
                    let a = check_adapter(cfg);
                    let info = claude::GameInfo { name: a.name(), hints: "" };
                    let insults: Vec<claude::Insult> = list
                        .iter()
                        .map(|v| claude::Insult {
                            text: v["text"].as_str().unwrap_or("").into(),
                            translation: v["translation"].as_str().map(String::from),
                            ally_all_chat: v["ally_all_chat"].as_bool().unwrap_or(false),
                        })
                        .collect();
                    let prompts: Vec<String> = insults.chunks(25).map(|c| claude::originality_prompt(&info, c)).collect();
                    let _ = std::fs::write(&to, serde_json::to_string(&prompts).unwrap_or_default());
                    out += &format!("{} prompts written\n", prompts.len());
                }
            }
        }
        // Looks for a new version, without loading or installing it.
        "--update-check" => {
            out += &match update::updater().check() {
                Ok(Some(v)) => format!("Version {v} is available (this is {}): {}\n", update::VERSION, update::PAGE),
                Ok(None) => format!("Version {} is the latest version\n", update::VERSION),
                Err(e) => format!("Update check failed: {e}\n"),
            };
        }
        // Checks the connection to the League client.
        // Level and fun badges from the stored games.
        "--level" => {
            let games = store::all_games();
            let unlocked = achievements::unlocked(&games, &achievements::load_extras());
            let lv = achievements::level(&games, &unlocked);
            out += &format!("Level {} ({}), {} XP, {}/{} to the next level\n", lv.level, lv.title, lv.xp, lv.into, lv.needed);
            for (label, xp) in &lv.sources {
                out += &format!("  {label}: {xp}\n");
            }
            out += &format!("{} of {} fun and secret badges:\n", unlocked.len(), achievements::DEFS.len());
            for (id, game) in &unlocked {
                let d = achievements::def(id).unwrap();
                out += &format!("  {} {} ({:?}) in {}\n", d.icon, d.name, d.rarity, game.as_deref().unwrap_or("-"));
            }
        }
        "--client-test" => match adapters::league::lcu::league_folder(&cfg.league_folder) {
            None => out += "League folder not found\n",
            Some(f) => {
                out += &format!("League folder: {}\n", f.display());
                match adapters::league::lcu::Lcu::connect(&f) {
                    None => out += "Client not running (no lockfile)\n",
                    Some(l) => {
                        out += &format!("Phase: {:?}\n", l.phase());
                        out += &format!("Own chat ID: {:?}\n", l.own_id());
                        out += &format!("Own name: {:?}\n", l.own_name());
                        let n = l.game_messages(&l.own_id().unwrap_or_default());
                        out += &format!("{} messages in champ select / post game chats\n", n.len());
                    }
                }
            }
        },
        _ => out += "Unknown mode. Available: --setup, --setup-run, --ocr-test, --ocr-test-full, --ocr-replay, --rating-test, --prompt-dump, --client-test, --update-check, --install-autostart, --remove-autostart, --leaderboard-leave, --extras-summary, --remove-extras, --watch\n",
    }
    print!("{out}");
    let _ = std::fs::write(config::data_dir().join("check.txt"), out);
}

/// The ToxiCount icon for the windows (64 x 64 RGBA, made from assets/logo.png).
pub fn window_icon() -> std::sync::Arc<egui::IconData> {
    std::sync::Arc::new(egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 })
}

/// Whether this copy was installed by the Windows installer (its uninstaller sits next to it).
/// Then the program stays where it is: autostart uses it directly and updates come from the installer.
pub fn installed_by_installer() -> bool {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("unins000.exe").exists())).unwrap_or(false)
}

/// Removes the autostart entry. Returns whether there was one.
pub fn remove_autostart() -> bool {
    std::process::Command::new("reg")
        .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "ToxiCount", "/f"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Autostart: registers the watcher under HKCU\...\Run. The watcher starts ToxiCount as soon as
/// the League client is running. Without the installer the program is first copied to the data
/// folder, so the zip folder can be deleted.
pub fn install_autostart() -> String {
    let mut out = String::new();
    let source = std::env::current_exe().unwrap_or_default();
    let copy = config::data_dir().join("app").join("toxicount.exe");
    let target = if installed_by_installer() {
        // A copy from an earlier zip install would be outdated; it is only a program copy.
        if copy.exists() && copy != source {
            let _ = std::fs::remove_file(&copy);
        }
        source
    } else {
        let _ = std::fs::create_dir_all(copy.parent().unwrap_or(&copy));
        if source != copy {
            if let Err(e) = std::fs::copy(&source, &copy) {
                out += &format!("Cannot copy program (is ToxiCount running from there?): {e}\n");
            }
        }
        copy
    };
    let value = format!("\"{}\" --watch", target.display());
    // Hidden: also called by the installer of an automatic update.
    let ok = install::hidden(&mut std::process::Command::new("reg"))
        .args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "ToxiCount", "/t", "REG_SZ", "/d", &value, "/f"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    out += &format!("Autostart entry: {}\nProgram: {}\n", if ok { "ok" } else { "FAILED" }, target.display());
    if ok && std::process::Command::new(&target).arg("--watch").spawn().is_ok() {
        out += "Watcher started.\n";
    }
    out
}

/// Screen size in logical points (for the overlay position).
fn screen_size() -> (f32, f32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0;
    (w as f32 / dpi.max(1.0), h as f32 / dpi.max(1.0))
}

struct Overlay {
    shared: Shared,
    port: u16,
    /// In game, mouse clicks pass through the overlay into the game.
    click_through: bool,
    /// Badge pictures of the current notice, loaded once per notice (keyed by its time).
    notice_icons: Option<(std::time::Instant, Vec<egui::TextureHandle>)>,
}

/// How long the badge notice stays in the overlay.
const NOTICE_SECS: f32 = 15.0;

/// Reads a PNG (8 bit, RGB or RGBA) into an egui image.
fn load_png(path: &std::path::Path) -> Option<egui::ColorImage> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let size = [info.width as usize, info.height as usize];
    let data = &buf[..info.buffer_size()];
    match info.color_type {
        png::ColorType::Rgba => Some(egui::ColorImage::from_rgba_unmultiplied(size, data)),
        png::ColorType::Rgb => Some(egui::ColorImage::from_rgb(size, data)),
        _ => None,
    }
}

/// How long the name stays next to the pictures.
const NAME_SECS: f32 = 3.0;
/// How long the glow behind the pictures pulses (longer for special badges).
fn glow_secs(special: bool) -> f32 {
    if special { 4.5 } else { 2.5 }
}

/// Strength (0.0 to 1.0) of the flash of the whole overlay after a new badge: soft pulses,
/// two for ordinary badges and three for special ones, each 0.8 s. Zero before and after.
fn overlay_flash(age: f32, special: bool) -> f32 {
    const PULSE_SECS: f32 = 0.8;
    let pulses = if special { 3 } else { 2 };
    if !(0.0..pulses as f32 * PULSE_SECS).contains(&age) {
        return 0.0;
    }
    let phase = (age % PULSE_SECS) / PULSE_SECS;
    (std::f32::consts::PI * phase).sin().powi(2)
}

/// Glow behind a badge picture: a ring that bursts outwards once, then a soft pulsing halo
/// that fades out. Gold for ordinary badges, violet for special ones.
fn badge_glow(painter: &egui::Painter, center: egui::Pos2, side: f32, age: f32, special: bool) {
    let color = if special { VIOLET } else { GOLD };
    let life = glow_secs(special);
    if age < 0.7 {
        let t = age / 0.7;
        let r = side * (0.35 + 0.65 * t);
        painter.circle_stroke(center, r, egui::Stroke::new(3.0 * (1.0 - t) + 0.5, color.gamma_multiply(1.0 - t)));
    }
    if age < life {
        let fade = 1.0 - (age / life).powi(2);
        let pulse = 1.0 + 0.12 * (age * std::f32::consts::TAU * 1.4).sin();
        for (k, alpha) in [(0.75, 0.10), (0.62, 0.16), (0.5, 0.24)] {
            painter.circle_filled(center, side * k * pulse, color.gamma_multiply(alpha * fade));
        }
    }
}

/// The newly unlocked badges as small pictures (a level up as a gold dot), drawn right to left
/// in a right-aligned layout, with the name for the first seconds. Names on hover. Pop-in with
/// a glow at the start, fade-out at the end.
fn badge_notice(ui: &mut egui::Ui, n: &engine::BadgeNotice, icons: &[egui::TextureHandle]) {
    const SIDE: f32 = 40.0;
    let age = n.since.elapsed().as_secs_f32();
    let fade = ((NOTICE_SECS - age) / 1.0).clamp(0.0, 1.0);
    // Pop-in with a small overshoot.
    let t = (age / 0.35).min(1.0);
    let pop = 0.6 + 0.4 * (1.0 + 2.2 * (t - 1.0).powi(3) + 1.2 * (t - 1.0).powi(2));
    let side = SIDE * pop;
    ui.spacing_mut().item_spacing.x = 2.0;
    if let Some(level) = n.level_up {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(SIDE, SIDE), egui::Sense::hover());
        badge_glow(ui.painter(), rect.center(), SIDE, age, true);
        ui.painter().circle_filled(rect.center(), side * 0.4, GOLD.gamma_multiply(fade));
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, level.to_string(),
            egui::FontId::proportional(side * 0.42), egui::Color32::from_rgb(11, 13, 16).gamma_multiply(fade));
        response.on_hover_text(&n.text);
    }
    for t in icons.iter().rev() {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(SIDE, SIDE), egui::Sense::hover());
        badge_glow(ui.painter(), rect.center(), SIDE, age, n.special);
        let image = egui::Rect::from_center_size(rect.center(), egui::vec2(side, side));
        egui::Image::new(egui::load::SizedTexture::new(t.id(), egui::vec2(side, side)))
            .tint(egui::Color32::WHITE.gamma_multiply(fade))
            .paint_at(ui, image);
        response.on_hover_text(&n.text);
    }
    if age < NAME_SECS && !n.title.is_empty() {
        let alpha = ((NAME_SECS - age) / 0.4).clamp(0.0, 1.0) * (age / 0.25).min(1.0);
        let color = if n.special { VIOLET } else { GOLD };
        ui.add(egui::Label::new(egui::RichText::new(&n.title).color(color.gamma_multiply(alpha)).strong().size(13.0)).truncate());
    }
}

// Colors from the logo (same as the statistics page and the story cards).
pub const BRAND: egui::Color32 = egui::Color32::from_rgb(126, 248, 75);
pub const GOLD: egui::Color32 = egui::Color32::from_rgb(209, 173, 54);
/// Violet for special badges.
pub const VIOLET: egui::Color32 = egui::Color32::from_rgb(185, 140, 255);
pub const POSITIVE: egui::Color32 = egui::Color32::from_rgb(69, 214, 230);
pub const RED: egui::Color32 = egui::Color32::from_rgb(255, 77, 94);
pub const GREY: egui::Color32 = egui::Color32::from_rgb(150, 156, 172);

/// "Toxi" in brand green and "Count" in white, like the wordmark.
pub fn brand_title(ui: &mut egui::Ui, size: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(egui::RichText::new("Toxi").strong().italics().size(size).color(BRAND));
        ui.label(egui::RichText::new("Count").strong().italics().size(size).color(egui::Color32::WHITE));
    });
}

/// The whole overlay as a handle for moving it. Must be called before the contents are drawn:
/// egui gives a press to the topmost widget, so a handle on top would swallow button clicks.
/// It also senses clicks, so that a drag only starts once the mouse moves, not on every press.
fn move_area(ui: &mut egui::Ui) -> egui::Response {
    // Selectable labels would take the drag for themselves.
    ui.style_mut().interaction.selectable_labels = false;
    ui.interact(ui.max_rect(), ui.scope_id().with("drag"), egui::Sense::click_and_drag())
}

impl eframe::App for Overlay {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(Duration::from_millis(500));

        let (phase, in_game, connected, ocr_status, rating_status, current, last, badge, level) = {
            let s = self.shared.lock().unwrap();
            (
                s.phase.clone(),
                s.in_game,
                s.client_connected,
                s.ocr_status.clone(),
                s.rating_status.clone(),
                s.current.as_ref().map(|g| (g.counts(), last_toxic(g))),
                s.last.as_ref().map(|g| (g.counts(), g.result.clone())),
                s.badge_notice.as_ref().filter(|n| n.since.elapsed().as_secs_f32() < NOTICE_SECS).cloned(),
                s.level,
            )
        };
        if in_game != self.click_through {
            self.click_through = in_game;
            ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(in_game));
        }

        // A new badge flashes the whole overlay: the fill takes a little of the badge colour and
        // the border gets thicker. The extra border is painted inside the frame, so the layout
        // (and the window size) does not change.
        let flash = badge.as_ref().map_or(0.0, |n| overlay_flash(n.since.elapsed().as_secs_f32(), n.special));
        let flash_color = if badge.as_ref().is_some_and(|n| n.special) { VIOLET } else { GOLD };
        let mix = |from: u8, to: u8, t: f32| (from as f32 + (to as f32 - from as f32) * t).round() as u8;
        let tint = 0.18 * flash;
        let fill = egui::Color32::from_rgba_unmultiplied(
            mix(11, flash_color.r(), tint),
            mix(13, flash_color.g(), tint),
            mix(16, flash_color.b(), tint),
            if in_game { 170 } else { 225 },
        );
        let frame = egui::Frame::new()
            .fill(fill)
            .corner_radius(8.0)
            .inner_margin(10.0)
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(126, 248, 75, 80)));

        // Outside the game the overlay can be moved with the mouse.
        if move_area(ui).drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        let response = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                brand_title(ui, 14.0);
                // Status dot drawn by hand: the built-in fonts have no "●" glyph (showed as a box).
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, if connected { BRAND } else { GREY });
                let phase = if phase.is_empty() { "Game not running" } else { phase.as_str() };
                ui.label(egui::RichText::new(phase).color(GREY).small());
                if let Some(level) = level {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("Lv {level}")).color(GOLD).small().strong())
                            .on_hover_text(format!("Level {level}: {}", achievements::title(level)));
                    });
                }
            });

            if let Some(n) = &badge {
                if self.notice_icons.as_ref().map(|(since, _)| *since) != Some(n.since) {
                    let textures = n
                        .icons
                        .iter()
                        .filter_map(|p| Some(ctx.load_texture(p.display().to_string(), load_png(p)?, egui::TextureOptions::LINEAR)))
                        .collect();
                    self.notice_icons = Some((n.since, textures));
                }
                // Smooth pop-in and fade-out.
                let age = n.since.elapsed().as_secs_f32();
                if age < glow_secs(n.special).max(NAME_SECS) + 0.2 || age > NOTICE_SECS - 1.2 {
                    ctx.request_repaint_after(Duration::from_millis(16));
                }
            } else if self.notice_icons.is_some() {
                self.notice_icons = None;
            }

            // Counts on the left, newly unlocked badges on the right next to them.
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    if let Some((c, toxic)) = &current {
                        counts_row(ui, c);
                        if let Some(t) = toxic {
                            let short: String = t.chars().take(30).collect();
                            ui.label(egui::RichText::new(format!("Toxic: {short}")).color(BRAND).small());
                        }
                    } else if let Some((c, result)) = &last {
                        let label = match result.as_deref() {
                            Some("win") => "Last game: win",
                            Some("loss") => "Last game: loss",
                            Some("cancelled") => "Last game: cancelled",
                            _ => "Last game",
                        };
                        ui.label(egui::RichText::new(label).color(GREY).small());
                        counts_row(ui, c);
                    } else {
                        ui.label(egui::RichText::new("Waiting for the next game").color(GREY).small());
                    }
                });
                if let Some(n) = &badge {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge_notice(ui, n, self.notice_icons.as_ref().map(|(_, t)| t.as_slice()).unwrap_or(&[]));
                    });
                }
            });

            let notice = if rating_status.contains("paused") || rating_status.contains("not found") {
                Some((rating_status.as_str(), RED))
            } else if ocr_status.contains("error") || ocr_status.contains("not available") {
                Some((ocr_status.as_str(), RED))
            } else if rating_status.starts_with("Rating ") {
                Some((rating_status.as_str(), GREY))
            } else {
                None
            };
            if let Some((t, color)) = notice {
                let short: String = t.chars().take(60).collect();
                ui.label(egui::RichText::new(short).color(color).small());
            }

            // After the game: new badges wait to be revealed on the statistics page.
            let waiting = if in_game { 0 } else { reveal::count() };
            if waiting > 0 {
                let pulse = 0.75 + 0.25 * (ctx.input(|i| i.time) as f32 * 3.0).sin();
                let text = if waiting == 1 { "1 new badge: click to reveal".to_string() } else { format!("{waiting} new badges: click to reveal") };
                let button = egui::Button::new(egui::RichText::new(text).strong().color(egui::Color32::from_rgb(11, 13, 16)))
                    .fill(GOLD.gamma_multiply(pulse))
                    .corner_radius(4.0);
                if ui.add_sized([ui.available_width(), 24.0], button).clicked() {
                    server::open_at(self.port, "#reveal");
                }
                ctx.request_repaint_after(Duration::from_millis(50));
            }

            if !in_game {
                if let Some(version) = update::updater().newer()
                    && ui.small_button(egui::RichText::new(format!("New version {version}")).color(GOLD)).clicked()
                {
                    server::open_at(self.port, "#updates");
                }
                ui.horizontal(|ui| {
                    if ui.small_button("Statistics").clicked() {
                        server::open(self.port);
                    }
                    if ui.small_button("Images").clicked() {
                        image::open_dir();
                    }
                    if ui.small_button("Quit").clicked() {
                        if let Some(g) = &self.shared.lock().unwrap().current {
                            g.save();
                        }
                        if !update::recording(&self.shared) {
                            update::on_quit();
                        }
                        std::process::exit(0);
                    }
                });
            }
        });

        if flash > 0.0 {
            let stroke = egui::Stroke::new(1.0 + 2.0 * flash, flash_color.gamma_multiply(flash));
            ui.painter().rect_stroke(response.response.rect, 8.0, stroke, egui::StrokeKind::Inside);
        }

        let height = response.response.rect.height() + 2.0;
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(300.0, height)));
    }
}

fn counts_row(ui: &mut egui::Ui, c: &store::Counts) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("+{}", c.positive)).color(POSITIVE).size(20.0).strong());
        ui.label(egui::RichText::new(format!("-{}", c.negative)).color(RED).size(20.0).strong());
        ui.label(egui::RichText::new(format!("Tox {}", c.toxic)).color(BRAND).size(20.0).strong());
        if c.pending > 0 {
            ui.label(egui::RichText::new(format!("{} pending", c.pending)).color(GREY).small());
        }
    });
}

/// Watcher for the autostart: runs invisibly from login and starts ToxiCount as soon as
/// a supported game (client) is running and ToxiCount is not running yet.
fn watcher(cfg: &config::Config) {
    // Only one watcher at a time: the second one does not get the port and quits.
    let Ok(_lock) = std::net::TcpListener::bind(("127.0.0.1", cfg.port + 1)) else { return };
    config::log("Watcher started");
    let exe = std::env::current_exe().unwrap_or_default();
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], cfg.port));
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let Some(game) = adapters::candidates(cfg).into_iter().find(|a| a.is_running(cfg)) else { continue };
        if std::net::TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok() {
            continue;
        }
        config::log(&format!("{} detected, starting ToxiCount", game.name()));
        let _ = std::process::Command::new(&exe).env("TOXICOUNT_AUTO", "1").spawn();
        std::thread::sleep(Duration::from_secs(30));
    }
}

/// Adapter for the check modes: the running game, else the configured one, else League.
fn check_adapter(cfg: &config::Config) -> Box<dyn adapters::GameAdapter> {
    let mut all = adapters::candidates(cfg);
    match all.iter().position(|a| a.is_running(cfg)) {
        Some(i) => all.swap_remove(i),
        None if !all.is_empty() => all.swap_remove(0),
        None => Box::new(adapters::league::League::default()),
    }
}

/// Last toxic message of a game; insults in other languages are shown in English.
fn last_toxic(g: &store::Game) -> Option<String> {
    g.messages.iter().rev().find(|m| m.toxic && !m.own).map(|m| m.translation.clone().unwrap_or_else(|| m.text.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses at `from`, releases at `to` (relative to the button center or the label center)
    /// and returns (button clicked, move started).
    fn press(on_button: bool, offset: egui::Vec2, travel: egui::Vec2) -> (bool, bool) {
        let ctx = egui::Context::default();
        let (mut clicked, mut moved) = (false, false);
        let (mut button, mut label) = (egui::Rect::NOTHING, egui::Rect::NOTHING);
        let mut time = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 120.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                moved |= move_area(ui).drag_started();
                egui::Frame::new().inner_margin(10.0).show(ui, |ui| {
                    label = ui.label("Last game: win").rect;
                    let b = ui.small_button("Quit");
                    button = b.rect;
                    clicked |= b.clicked();
                });
            });
            output.textures_delta.clear();
            if on_button { button.center() } else { label.center() }
        };
        frame(vec![]);
        let from = frame(vec![]) + offset;
        let to = from + travel;
        let event = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        frame(vec![egui::Event::PointerMoved(from)]);
        frame(vec![event(from, true)]);
        frame(vec![egui::Event::PointerMoved(to)]);
        frame(vec![event(to, false)]);
        frame(vec![]);
        (clicked, moved)
    }

    #[test]
    fn overlay_flash_pulses_then_stops() {
        for (special, pulses) in [(false, 2), (true, 3)] {
            // Count the pulses: one rising crossing of 0.5 per pulse.
            let (mut count, mut above, mut t) = (0, false, 0.0_f32);
            while t < 4.0 {
                let v = overlay_flash(t, special);
                assert!((0.0..=1.0).contains(&v), "flash {v} at {t}");
                if v >= 0.5 && !above {
                    count += 1;
                }
                above = v >= 0.5;
                t += 0.001;
            }
            assert_eq!(count, pulses);
            assert_eq!(overlay_flash(0.0, special), 0.0);
            assert_eq!(overlay_flash(-1.0, special), 0.0);
            assert_eq!(overlay_flash(pulses as f32 * 0.8, special), 0.0);
            assert_eq!(overlay_flash(4.0, special), 0.0);
        }
    }

    #[test]
    fn overlay_buttons_are_clickable_and_the_rest_moves_the_window() {
        assert_eq!(press(true, egui::Vec2::ZERO, egui::Vec2::ZERO), (true, false));
        assert_eq!(press(true, egui::vec2(-8.0, -4.0), egui::Vec2::ZERO), (true, false));
        assert_eq!(press(false, egui::Vec2::ZERO, egui::vec2(40.0, 10.0)), (false, true));
    }
}
