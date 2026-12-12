//! PNG export: renders the card page of the statistics server with Edge in headless mode.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Folder for the exported images.
pub fn dir() -> PathBuf {
    let d = crate::config::data_dir().join("images");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Only allow game ids like "2026-12-12_10-51-17".
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_')
}

/// Edge may only run once at a time with the same profile folder; otherwise the
/// second instance hands over to the first one and creates no image.
static RENDERING: Mutex<()> = Mutex::new(());

/// Creates a PNG in story format 1080 x 1920 (Instagram).
/// `query` is "game=<id>", "all=1" or "badge=<id>".
pub fn render(port: u16, query: &str, target: &Path) -> Result<(), String> {
    let _lock = RENDERING.lock().unwrap_or_else(|e| e.into_inner());
    let edge = crate::server::edge_path().ok_or("Microsoft Edge not found")?;
    let profile = std::env::temp_dir().join("toxicount-edge");
    let _ = std::fs::remove_file(target);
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
    .arg(format!("--user-data-dir={}", profile.display()))
    .arg(format!("--screenshot={}", target.display()))
    .arg(format!("http://127.0.0.1:{port}/card?{query}"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start Edge: {e}"))?;
    let start = Instant::now();
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(45) {
            let _ = child.kill();
            return Err("Edge did not finish within 45 s".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if target.is_file() { Ok(()) } else { Err("no image created".into()) }
}

/// Opens the image folder in Explorer.
pub fn open_dir() {
    let _ = Command::new("explorer").arg(dir()).spawn();
}
