//! PNG-Export: rendert die Karten-Seite der Statistik mit Edge im Headless-Modus.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::process::Command;
use std::time::{Duration, Instant};

/// Ordner für die exportierten Bilder.
pub fn ordner() -> PathBuf {
    let o = crate::config::datenordner().join("bilder");
    let _ = std::fs::create_dir_all(&o);
    o
}

/// Nur Spiel-IDs wie "2026-12-12_10-51-17" zulassen.
pub fn gueltige_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_')
}

/// Erzeugt ein PNG im Story-Format 1080 x 1920 (Instagram). `abfrage` ist "spiel=<id>" oder "gesamt=1".
/// Edge mit demselben Profilordner darf nur einmal gleichzeitig laufen, sonst
/// gibt die zweite Instanz an die erste ab und erzeugt kein Bild.
static RENDERN: Mutex<()> = Mutex::new(());

pub fn erzeugen(port: u16, abfrage: &str, ziel: &Path) -> Result<(), String> {
    let _sperre = RENDERN.lock().unwrap_or_else(|e| e.into_inner());
    let edge = crate::server::edge_pfad().ok_or("Microsoft Edge not found")?;
    let profil = std::env::temp_dir().join("toxicount-edge");
    let _ = std::fs::remove_file(ziel);
    let mut cmd = Command::new(edge);
    cmd.args([
        "--headless=new",
        "--disable-gpu",
        "--hide-scrollbars",
        "--no-first-run",
        "--force-device-scale-factor=1",
        "--window-size=1080,1920",
        "--virtual-time-budget=3000",
    ])
    .arg(format!("--user-data-dir={}", profil.display()))
    .arg(format!("--screenshot={}", ziel.display()))
    .arg(format!("http://127.0.0.1:{port}/karte?{abfrage}"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut kind = cmd.spawn().map_err(|e| format!("cannot start Edge: {e}"))?;
    let start = Instant::now();
    loop {
        if kind.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(45) {
            let _ = kind.kill();
            return Err("Edge did not finish within 45 s".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if ziel.is_file() { Ok(()) } else { Err("no image created".into()) }
}

/// Öffnet den Bilderordner im Explorer.
pub fn ordner_oeffnen() {
    let _ = Command::new("explorer").arg(ordner()).spawn();
}
