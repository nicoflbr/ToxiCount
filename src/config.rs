//! Einstellungen und Datenordner.
//!
//! Die Konfiguration liegt als `config.json` im Datenordner
//! (`Dokumente\ToxiCount`). Fehlt sie, wird sie mit Standardwerten angelegt.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Bildschirmbereich des In-Game-Chats, als Anteil der Bildschirmgröße (0.0 bis 1.0).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bereich {
    pub x: f32,
    pub y: f32,
    pub breite: f32,
    pub hoehe: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// League-Installationsordner. Leer: automatisch aus den Riot-Metadaten.
    pub league_ordner: String,
    /// Pfad zur Claude Code CLI. Leer: automatisch suchen.
    pub claude_pfad: String,
    /// Modell für die Bewertung.
    pub claude_modell: String,
    /// In-Game-Chat per Texterkennung lesen.
    pub ocr_aktiv: bool,
    /// Chat-Bereich auf dem Bildschirm.
    pub ocr_bereich: Bereich,
    /// Abstand zwischen zwei Bildschirmaufnahmen in Millisekunden.
    pub ocr_intervall_ms: u64,
    /// Helligkeitsschwelle 0 bis 255 für die Vorverarbeitung. 0 schaltet sie ab.
    pub ocr_schwelle: u8,
    /// OCR-Sprache, z. B. "de-DE" oder "en-US". Leer: Windows-Profilsprache.
    pub ocr_sprache: String,
    /// Letzte Aufnahme und erkannten Text in den Datenordner schreiben (zum Einstellen).
    pub ocr_debug: bool,
    /// Port der Statistikseite.
    pub port: u16,
    /// Bilder im lokalen WLAN fürs Handy bereitstellen (QR-Code auf der Statistikseite).
    pub handy_aktiv: bool,
    pub handy_port: u16,
    /// Startposition des Overlays in Pixeln. Negativ: von rechts gemessen.
    pub overlay_x: f32,
    pub overlay_y: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            league_ordner: String::new(),
            claude_pfad: String::new(),
            claude_modell: "sonnet".into(),
            ocr_aktiv: true,
            ocr_bereich: Bereich { x: 0.0, y: 0.60, breite: 0.33, hoehe: 0.28 },
            ocr_intervall_ms: 1500,
            ocr_schwelle: 150,
            ocr_sprache: String::new(),
            ocr_debug: false,
            port: 8770,
            handy_aktiv: true,
            handy_port: 8772,
            overlay_x: -330.0,
            overlay_y: 40.0,
        }
    }
}

/// `Dokumente\ToxiCount`, Unterordner `spiele` wird mit angelegt.
/// Ein Datenordner unter dem alten Namen `LoL-Chat-Auswertung` wird einmalig umbenannt.
pub fn datenordner() -> PathBuf {
    if let Ok(p) = std::env::var("TOXICOUNT_DATEN") {
        return PathBuf::from(p);
    }
    let dokumente = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join("Documents");
    let ordner = dokumente.join("ToxiCount");
    let alt = dokumente.join("LoL-Chat-Auswertung");
    if !ordner.exists() && alt.is_dir() {
        let _ = std::fs::rename(&alt, &ordner);
    }
    ordner
}

pub fn laden() -> Config {
    let ordner = datenordner();
    let _ = std::fs::create_dir_all(ordner.join("spiele"));
    let pfad = ordner.join("config.json");
    let cfg: Config = std::fs::read_to_string(&pfad)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    // Immer zurückschreiben, damit neue Felder sichtbar werden.
    if let Ok(s) = serde_json::to_string_pretty(&cfg) {
        let _ = std::fs::write(&pfad, s);
    }
    cfg
}

/// Einfaches Protokoll in `log.txt`, weil die Release-Version kein Konsolenfenster hat.
pub fn log(text: &str) {
    use std::io::Write;
    let zeile = format!("{} {}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), text);
    eprint!("{zeile}");
    let pfad = datenordner().join("log.txt");
    // Bei mehr als 1 MB neu beginnen.
    if std::fs::metadata(&pfad).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&pfad);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(pfad) {
        let _ = f.write_all(zeile.as_bytes());
    }
}
