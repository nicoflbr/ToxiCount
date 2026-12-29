//! Settings and data folder.
//!
//! The configuration is `config.json` in the data folder (`Documents\ToxiCount`).
//! If it is missing, it is created with default values. Old German key names are
//! still accepted when reading (aliases) and replaced on the next write.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Screen region of the in-game chat, as a fraction of the screen size (0.0 to 1.0).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    #[serde(alias = "breite")]
    pub width: f32,
    #[serde(alias = "hoehe")]
    pub height: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Game adapter: "auto" (the first running game) or an adapter id such as "lol".
    pub game: String,
    /// League install folder. Empty: detected from the Riot metadata.
    #[serde(alias = "league_ordner")]
    pub league_folder: String,
    /// Path to the Claude Code CLI. Empty: search automatically.
    #[serde(alias = "claude_pfad")]
    pub claude_path: String,
    /// Model used for rating.
    #[serde(alias = "claude_modell")]
    pub claude_model: String,
    /// The player's own Anthropic API key, encrypted for this Windows user ("dpapi:..."). Empty:
    /// Claude runs through the player's own sign-in in the Claude Code CLI.
    pub anthropic_api_key: String,
    /// Who rates the messages: "ollama" (local model) or "claude" (API key or Claude Code CLI).
    pub rating_backend: String,
    /// When Claude is not available (no token, error, timeout), rate with the local Ollama model instead.
    pub rating_fallback: bool,
    /// Address of the local Ollama server.
    pub ollama_url: String,
    /// Ollama model, e.g. "nicoflbr/toxicount-qwen4b" (fine-tuned for ToxiCount, best local model in our measurement).
    pub ollama_model: String,
    /// Read the in-game chat with text recognition.
    #[serde(alias = "ocr_aktiv")]
    pub ocr_enabled: bool,
    /// Chat region on screen per game adapter id. Missing: the adapter's default.
    pub ocr_regions: BTreeMap<String, Region>,
    /// Old single chat region (League only), moved to `ocr_regions["lol"]` on load.
    #[serde(alias = "ocr_bereich", skip_serializing)]
    pub ocr_region: Option<Region>,
    /// Time between two screen captures in milliseconds.
    #[serde(alias = "ocr_intervall_ms")]
    pub ocr_interval_ms: u64,
    /// Brightness threshold 0 to 255 for preprocessing. 0 disables it.
    #[serde(alias = "ocr_schwelle")]
    pub ocr_threshold: u8,
    /// OCR language, e.g. "de-DE" or "en-US". Empty: Windows profile language.
    #[serde(alias = "ocr_sprache")]
    pub ocr_language: String,
    /// Write the last capture, the recognized text and a log of all frames to the data folder.
    pub ocr_debug: bool,
    /// Port of the statistics page.
    pub port: u16,
    /// Serve the images in the local Wi-Fi for phones (QR code on the statistics page).
    #[serde(alias = "handy_aktiv")]
    pub phone_enabled: bool,
    #[serde(alias = "handy_port")]
    pub phone_port: u16,
    /// Address of the world leaderboard worker (https://...). Empty: the public ToxiCount server; "off": no leaderboard.
    pub leaderboard_url: String,
    /// Start position of the overlay in pixels. Negative: measured from the right.
    pub overlay_x: f32,
    pub overlay_y: f32,
    /// Short chime when a badge is unlocked.
    pub badge_sound: bool,
    /// Look for new versions on GitHub and install them after quitting. Off: no request without a click.
    pub auto_update: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            game: "auto".into(),
            league_folder: String::new(),
            claude_path: String::new(),
            claude_model: "sonnet".into(),
            anthropic_api_key: String::new(),
            rating_backend: "ollama".into(),
            rating_fallback: true,
            ollama_url: "http://127.0.0.1:11434".into(),
            ollama_model: "nicoflbr/toxicount-qwen4b".into(),
            ocr_enabled: true,
            ocr_regions: BTreeMap::new(),
            ocr_region: None,
            ocr_interval_ms: 1500,
            ocr_threshold: 150,
            ocr_language: String::new(),
            ocr_debug: false,
            port: 8770,
            phone_enabled: true,
            phone_port: 8772,
            leaderboard_url: String::new(),
            overlay_x: -330.0,
            overlay_y: 40.0,
            badge_sound: true,
            auto_update: false,
        }
    }
}

/// `Documents\ToxiCount`. Folders and files with their old German names are renamed once.
pub fn data_dir() -> PathBuf {
    if let Ok(p) = std::env::var("TOXICOUNT_DATA") {
        return PathBuf::from(p);
    }
    let documents = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join("Documents");
    let dir = documents.join("ToxiCount");
    migrate(&documents.join("LoL-Chat-Auswertung"), &dir);
    for (old, new) in [
        ("spiele", "games"),
        ("spiele-archiv", "games-archive"),
        ("bilder", "images"),
        ("programm", "app"),
        ("pruefung.txt", "check.txt"),
        ("ocr_verlauf.txt", "ocr_history.txt"),
        ("ocr_letztes.txt", "ocr_last.txt"),
        ("ocr_letztes.bmp", "ocr_last.bmp"),
    ] {
        migrate(&dir.join(old), &dir.join(new));
    }
    dir
}

fn migrate(old: &std::path::Path, new: &std::path::Path) {
    if old.exists() && !new.exists() {
        let _ = std::fs::rename(old, new);
    }
}

pub fn load() -> Config {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(dir.join("games"));
    let path = dir.join("config.json");
    let mut cfg: Config = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if let Some(r) = cfg.ocr_region.take() {
        cfg.ocr_regions.entry("lol".into()).or_insert(r);
    }
    // Always write back, so new fields show up.
    if let Ok(s) = serde_json::to_string_pretty(&cfg) {
        let _ = std::fs::write(&path, s);
    }
    cfg
}

/// Reads `config.json` without writing it back (for settings that change while running).
pub fn read() -> Config {
    std::fs::read_to_string(data_dir().join("config.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Whether `config.json` exists yet (first start: show the setup window).
pub fn exists() -> bool {
    data_dir().join("config.json").is_file()
}

/// Changes settings in `config.json` (read, change, write), e.g. from the setup window or the statistics page.
pub fn update(change: impl FnOnce(&mut Config)) -> Config {
    let mut cfg = load();
    change(&mut cfg);
    if let Ok(s) = serde_json::to_string_pretty(&cfg) {
        let _ = std::fs::write(data_dir().join("config.json"), s);
    }
    cfg
}

/// Simple log in `log.txt`, because the release build has no console window.
pub fn log(text: &str) {
    use std::io::Write;
    let line = format!("{} {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), text);
    eprint!("{line}");
    let path = data_dir().join("log.txt");
    // Start over above 1 MB.
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}
