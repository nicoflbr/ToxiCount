//! World leaderboard (opt-in). Uploads only numbers per finished game (positive, negative,
//! toxic, result, clean) to the Cloudflare Worker in `leaderboard/`, never chat texts or
//! names of other players. The player picks a display name; a random id stays on this PC
//! in `leaderboard.json` and is the key for their data. "Leave" deletes everything online.

use crate::config::log;
use crate::engine::Shared;
use crate::store::Game;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

static URL: OnceLock<String> = OnceLock::new();

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub id: String,
    pub name: String,
    /// Games ending after this time are shared (consent given then).
    pub joined_ms: i64,
    /// Uploaded games and what was sent, to send changes (e.g. corrections) again.
    pub uploaded: BTreeMap<String, String>,
}

fn path() -> std::path::PathBuf {
    crate::config::data_dir().join("leaderboard.json")
}

pub fn settings() -> Settings {
    std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save(s: &Settings) {
    if let Ok(text) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(path(), text);
    }
}

/// Address of the worker from `leaderboard_url` in config.json. Empty: not set up.
pub fn init(url: &str) {
    let _ = URL.set(url.trim().trim_end_matches('/').to_string());
}

fn url() -> Option<&'static str> {
    URL.get().map(String::as_str).filter(|u| u.starts_with("https://") || u.starts_with("http://127.0.0.1:") || u.starts_with("http://localhost:"))
}

/// 128 random bits from the Windows system generator, as 32 hex digits.
fn random_id() -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
    let mut bytes = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn post(path: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    let base = url().ok_or("World leaderboard is not set up (leaderboard_url in config.json)")?;
    let r = crate::http::request("POST", &format!("{base}{path}"), &[], Some(&body.to_string()), Duration::from_secs(20))?;
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap_or_default();
    if r.status != 200 {
        return Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("HTTP {}", r.status)));
    }
    Ok(v)
}

pub fn join(name: &str) -> Result<String, String> {
    let mut s = settings();
    if s.id.is_empty() {
        s.id = random_id()?;
    }
    let v = post("/api/join", &serde_json::json!({ "id": s.id, "name": name }))?;
    s.name = v["name"].as_str().unwrap_or(name).to_string();
    if !s.enabled {
        s.enabled = true;
        s.joined_ms = chrono::Local::now().timestamp_millis();
    }
    save(&s);
    log(&format!("World leaderboard joined as {}", s.name));
    Ok(s.name)
}

/// Deletes all data online, then stops sharing.
pub fn leave() -> Result<(), String> {
    let s = settings();
    if !s.id.is_empty() {
        post("/api/leave", &serde_json::json!({ "id": s.id }))?;
    }
    save(&Settings::default());
    log("World leaderboard left, online data deleted");
    Ok(())
}

pub fn board() -> Result<serde_json::Value, String> {
    let base = url().ok_or("not set up")?;
    let r = crate::http::request("GET", &format!("{base}/api/leaderboard"), &[], None, Duration::from_secs(15))?;
    if r.status != 200 {
        return Err(format!("HTTP {}", r.status));
    }
    serde_json::from_slice(&r.body).map_err(|e| e.to_string())
}

/// What gets uploaded for a game, or `None` if it does not count (running, cancelled, unrated).
pub fn entry(g: &Game) -> Option<serde_json::Value> {
    let result = g.result.as_deref().filter(|r| *r == "win" || *r == "loss")?;
    g.end_ms?;
    let c = g.counts();
    if c.pending > 0 {
        return None;
    }
    let clean = c.toxic == 0 && c.positive + c.negative + c.neutral > 0;
    Some(serde_json::json!({
        "key": g.id, "game": g.game, "start_ms": g.start_ms,
        "positive": c.positive.min(150), "negative": c.negative.min(150), "toxic": c.toxic.min(c.negative).min(150),
        "result": result, "clean": clean,
    }))
}

/// Uploads new and changed games once a minute while sharing is on.
pub fn sync_loop(shared: Shared) {
    let mut last_error = String::new();
    loop {
        std::thread::sleep(Duration::from_secs(60));
        let mut s = settings();
        if !s.enabled || url().is_none() {
            continue;
        }
        let running = shared.lock().unwrap().current.as_ref().map(|g| g.id.clone());
        let todo: Vec<(String, serde_json::Value)> = crate::engine::all_games_live(&shared)
            .iter()
            .filter(|g| Some(&g.id) != running.as_ref() && g.end_ms.unwrap_or(0) >= s.joined_ms)
            .filter_map(|g| entry(g).map(|e| (g.id.clone(), e)))
            .filter(|(id, e)| s.uploaded.get(id) != Some(&e.to_string()))
            .take(50)
            .collect();
        if todo.is_empty() {
            continue;
        }
        let games: Vec<&serde_json::Value> = todo.iter().map(|(_, e)| e).collect();
        match post("/api/games", &serde_json::json!({ "id": s.id, "games": games })) {
            Ok(_) => {
                for (id, e) in &todo {
                    s.uploaded.insert(id.clone(), e.to_string());
                }
                save(&s);
                log(&format!("World leaderboard: {} games uploaded", todo.len()));
                last_error.clear();
            }
            Err(e) => {
                if e != last_error {
                    log(&format!("World leaderboard upload failed: {e}"));
                    last_error = e;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Rating;

    #[test]
    fn entries() {
        let mut g = Game::new("lol");
        g.add("a".into(), 0, "ingame", "x".into(), "gg".into(), false);
        assert!(entry(&g).is_none(), "running game");
        g.end_ms = Some(1);
        g.result = Some("win".into());
        assert!(entry(&g).is_none(), "unrated message");
        g.messages[0].rating = Some(Rating::Positive);
        let e = entry(&g).unwrap();
        assert_eq!((e["positive"].as_u64(), e["clean"].as_bool(), e["result"].as_str()), (Some(1), Some(true), Some("win")));
        g.result = Some("cancelled".into());
        assert!(entry(&g).is_none());
    }

    #[test]
    fn ids() {
        let (a, b) = (random_id().unwrap(), random_id().unwrap());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
