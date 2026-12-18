//! World leaderboard (opt-in). Uploads numbers per finished game (positive, negative,
//! toxic, result, clean) to the Cloudflare Worker in `leaderboard/`. With a second consent
//! ("share my most original insults") also the texts of the player's most original insults,
//! each checked by Claude first; never names of other players. The player picks a display
//! name; a random id stays on this PC in `leaderboard.json` and is the key for their data.
//! "Leave" deletes everything online, turning insult sharing off deletes the insults.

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
    /// The server knows the player (consent can be given before the server is set up).
    pub registered: bool,
    /// Last problem with the server, shown on the statistics page.
    pub last_error: String,
    /// Uploaded games and what was sent, to send changes (e.g. corrections) again.
    pub uploaded: BTreeMap<String, String>,
    /// Second consent: share the texts of the most original insults.
    pub share_insults: bool,
    /// Insults already handled (normalized text): "sent" or why they were not shared.
    pub insults_done: BTreeMap<String, String>,
    /// UTC day and number of insults sent that day (the server takes 3 a day).
    pub insults_day: String,
    pub insults_today: u32,
    /// Secret badges reported to the server: the player's rank among all finders and how many there are.
    pub finds: BTreeMap<String, Find>,
    /// Last time the ranks were fetched (the totals grow as others find the badge).
    pub finds_checked_ms: i64,
}

#[derive(Default, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Find {
    pub rank: u32,
    pub total: u32,
}

/// Up to this rank a find counts as "first" (Pioneer badge).
pub const PIONEER_RANK: u32 = 10;

/// Reports newly found secret badges (and every 6 hours all of them, for fresh totals) and
/// keeps the ranks. A rank up to `PIONEER_RANK` unlocks the Pioneer badge.
fn sync_finds(games: &[Game]) {
    let mut s = settings();
    let unlocked = crate::achievements::unlocked(games, &crate::achievements::load_extras());
    let secrets: Vec<&str> = unlocked.keys().filter(|id| crate::achievements::def(id).is_some_and(|d| d.secret)).copied().collect();
    let now = chrono::Utc::now().timestamp_millis();
    let new = secrets.iter().any(|id| !s.finds.contains_key(*id));
    // After a failure (e.g. an older server without this endpoint) wait an hour.
    static RETRY_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    if secrets.is_empty() || (!new && now - s.finds_checked_ms < 6 * 3_600_000) || now < RETRY_MS.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    RETRY_MS.store(now + 3_600_000, std::sync::atomic::Ordering::Relaxed);
    match post("/api/finds", &serde_json::json!({ "id": s.id, "badges": secrets })) {
        Ok(v) => {
            if let Ok(finds) = serde_json::from_value::<BTreeMap<String, Find>>(v["finds"].clone()) {
                for (id, f) in &finds {
                    if !s.finds.contains_key(id) {
                        log(&format!("World leaderboard: secret badge {id} found as #{} of {}", f.rank, f.total));
                    }
                }
                s.finds = finds;
            }
            s.finds_checked_ms = now;
            save(&s);
            RETRY_MS.store(0, std::sync::atomic::Ordering::Relaxed);
            if s.finds.values().any(|f| f.rank >= 1 && f.rank <= PIONEER_RANK) {
                crate::achievements::grant_pioneer();
            }
        }
        Err(e) => log(&format!("World leaderboard: secret badges not reported: {e}")),
    }
}

/// Insults with at least this originality are offered to the world list.
pub const MIN_SHARE_ORIGINALITY: u8 = 5;
const INSULTS_PER_DAY: u32 = 3;

/// An insult the player could share, best first.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub key: String,
    pub text: String,
    pub translation: Option<String>,
    pub originality: u8,
}

/// Normalized like the statistics page and the server: case, spaces, trailing punctuation.
pub fn insult_key(text: &str) -> String {
    let t = text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    t.trim_end_matches(|c: char| c.is_whitespace() || ".!?,".contains(c)).to_string()
}

/// Insults from games since joining, scored by Claude (not the local model), not handled yet,
/// best first. The same insult from several messages counts once with its average score.
pub fn candidates(games: &[Game], joined_ms: i64, done: &BTreeMap<String, String>) -> Vec<Candidate> {
    let mut groups: BTreeMap<String, (Candidate, u32, u32)> = BTreeMap::new();
    for g in games.iter().filter(|g| g.end_ms.unwrap_or(0) >= joined_ms) {
        for m in &g.messages {
            let taunt = m.toxic || m.rating == Some(crate::store::Rating::Negative);
            let Some(o) = m.originality.filter(|o| *o >= 1 && taunt && !m.own && !m.originality_local) else { continue };
            let key = insult_key(&m.text);
            if key.is_empty() || done.contains_key(&key) {
                continue;
            }
            let e = groups.entry(key.clone()).or_insert_with(|| {
                (Candidate { key, text: m.text.trim().to_string(), translation: m.translation.clone(), originality: 0 }, 0, 0)
            });
            e.1 += o as u32;
            e.2 += 1;
        }
    }
    let mut list: Vec<Candidate> = groups
        .into_values()
        .map(|(mut c, sum, n)| {
            c.originality = ((sum as f32 / n as f32).round() as u8).clamp(1, 10);
            c
        })
        .filter(|c| c.originality >= MIN_SHARE_ORIGINALITY)
        .collect();
    list.sort_by(|a, b| b.originality.cmp(&a.originality));
    list
}

/// Turns sharing of insult texts on or off. Off deletes the shared insults online.
pub fn set_share_insults(on: bool) -> Result<(), String> {
    let mut s = settings();
    if !s.enabled {
        return Err("join the world leaderboard first".into());
    }
    if !on && s.share_insults && s.registered {
        post("/api/insults/clear", &serde_json::json!({ "id": s.id }))?;
    }
    if !on {
        s.insults_done.clear();
    }
    s.share_insults = on;
    save(&s);
    log(if on { "World leaderboard: sharing most original insults" } else { "World leaderboard: insult sharing off, shared insults deleted" });
    Ok(())
}

/// Shares up to the daily limit of the player's best new insults, each checked by Claude first.
fn share_insults(games: &[Game]) {
    let mut s = settings();
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    if s.insults_day != today {
        s.insults_day = today;
        s.insults_today = 0;
    }
    let room = INSULTS_PER_DAY.saturating_sub(s.insults_today) as usize;
    let list: Vec<Candidate> = candidates(games, s.joined_ms, &s.insults_done).into_iter().take(room).collect();
    if list.is_empty() {
        save(&s);
        return;
    }
    // After a failed check wait 30 minutes instead of asking Claude every minute.
    static RETRY_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let now = chrono::Utc::now().timestamp_millis();
    if now < RETRY_MS.load(std::sync::atomic::Ordering::Relaxed) {
        save(&s);
        return;
    }
    // Only Claude decides what may be public, also when the local model rates.
    let cfg = crate::config::read();
    let Some(backend) = crate::rater::Backend::claude(&cfg) else { return };
    let insults: Vec<crate::claude::Insult> =
        list.iter().map(|c| crate::claude::Insult { text: c.text.clone(), translation: c.translation.clone(), ally_all_chat: false }).collect();
    let adapter = crate::adapters::create("lol");
    let info = crate::claude::GameInfo { name: adapter.as_deref().map(|a| a.name()).unwrap_or("an online game"), hints: "" };
    let ok = match backend.check_shareable(&info, &insults) {
        Ok(v) => v,
        Err(e) => {
            log(&format!("World leaderboard: insult check failed: {e}"));
            RETRY_MS.store(now + 30 * 60_000, std::sync::atomic::Ordering::Relaxed);
            save(&s);
            return;
        }
    };
    let mut send = Vec::new();
    for (c, ok) in list.iter().zip(ok) {
        if ok {
            send.push(c);
        } else {
            s.insults_done.insert(c.key.clone(), "not public (check)".into());
        }
    }
    if !send.is_empty() {
        let body: Vec<serde_json::Value> =
            send.iter().map(|c| serde_json::json!({ "text": c.text, "translation": c.translation, "originality": c.originality })).collect();
        match post("/api/insults", &serde_json::json!({ "id": s.id, "insults": body })) {
            Ok(v) => {
                let results = v["results"].as_array().cloned().unwrap_or_default();
                for (c, r) in send.iter().zip(results.iter()) {
                    match (r["ok"].as_bool(), r["reason"].as_str()) {
                        (Some(true), _) => {
                            s.insults_done.insert(c.key.clone(), "sent".into());
                            s.insults_today += 1;
                        }
                        // Over the limit: try again tomorrow.
                        (_, Some("too many today")) => s.insults_today = INSULTS_PER_DAY,
                        (_, reason) => {
                            s.insults_done.insert(c.key.clone(), format!("not public ({})", reason.unwrap_or("server")));
                        }
                    }
                }
                log(&format!("World leaderboard: {} insults shared", send.len()));
            }
            Err(e) => log(&format!("World leaderboard: insult upload failed: {e}")),
        }
    }
    save(&s);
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
/// The public ToxiCount leaderboard (Cloudflare Worker in `leaderboard/`).
pub const DEFAULT_URL: &str = "https://toxicount-leaderboard.toxicount.workers.dev";

/// Empty `leaderboard_url` means the public server; "off" turns the leaderboard off.
pub fn init(url: &str) {
    let url = match url.trim() {
        "" => DEFAULT_URL,
        u => u,
    };
    let _ = URL.set(url.trim_end_matches('/').to_string());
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

/// Consent with a display name. Stored locally first, so it also works from the setup window
/// before the leaderboard server exists; registration follows as soon as it is reachable.
pub fn opt_in(name: &str) -> Result<String, String> {
    let name = name.trim().split_whitespace().collect::<Vec<_>>().join(" ");
    let valid = (3..=20).contains(&name.chars().count()) && name.chars().all(|c| c.is_alphanumeric() || " _.-".contains(c));
    if !valid {
        return Err("Name: 3 to 20 letters, digits, space, _ . -".into());
    }
    let mut s = settings();
    if s.id.is_empty() {
        s.id = random_id()?;
    }
    if !s.enabled {
        s.enabled = true;
        s.joined_ms = chrono::Local::now().timestamp_millis();
    }
    if s.name != name {
        s.name = name.clone();
        s.registered = false;
    }
    save(&s);
    if url().is_some() {
        register()?;
    }
    Ok(name)
}

/// Registers (or renames) the player on the server.
fn register() -> Result<(), String> {
    let mut s = settings();
    match post("/api/join", &serde_json::json!({ "id": s.id, "name": s.name })) {
        Ok(v) => {
            s.name = v["name"].as_str().unwrap_or(&s.name).to_string();
            s.registered = true;
            s.last_error.clear();
            save(&s);
            log(&format!("World leaderboard joined as {}", s.name));
            Ok(())
        }
        Err(e) => {
            s.last_error = e.clone();
            save(&s);
            Err(e)
        }
    }
}

/// Deletes all data online, then stops sharing.
pub fn leave() -> Result<(), String> {
    let s = settings();
    // Without registration nothing is online yet.
    if !s.id.is_empty() && s.registered {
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
    // The model's ratings, not the player's corrections: correcting by hand does not change the board.
    let c = g.model_counts();
    if c.pending > 0 {
        return None;
    }
    let clean = c.toxic == 0 && c.positive + c.negative + c.neutral > 0;
    // Same limits as the server (leaderboard/src/worker.js), which cuts higher counts down anyway.
    Some(serde_json::json!({
        "key": g.id, "game": g.game, "start_ms": g.start_ms,
        "positive": c.positive.min(100), "negative": c.negative.min(100), "toxic": c.toxic.min(c.negative).min(30),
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
        if !s.registered {
            if register().is_err() {
                continue;
            }
            s = settings();
        }
        let running = shared.lock().unwrap().current.as_ref().map(|g| g.id.clone());
        let all = crate::engine::all_games_live(&shared);
        if s.share_insults && s.registered {
            let done: Vec<Game> = all.iter().filter(|g| Some(&g.id) != running.as_ref()).cloned().collect();
            share_insults(&done);
        }
        sync_finds(&all);
        s = settings();
        let todo: Vec<(String, serde_json::Value)> = all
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
                s.last_error.clear();
                save(&s);
            }
            Err(e) => {
                if e != last_error {
                    log(&format!("World leaderboard upload failed: {e}"));
                    s.last_error = e.clone();
                    save(&s);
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
        // A correction by hand changes the local counts, but not what is uploaded.
        g.messages[0].corrected = Some(crate::store::Original { rating: Some(Rating::Positive), toxic: false });
        g.messages[0].rating = Some(Rating::Negative);
        g.messages[0].toxic = true;
        assert_eq!(g.counts().toxic, 1);
        let e = entry(&g).unwrap();
        assert_eq!((e["positive"].as_u64(), e["toxic"].as_u64()), (Some(1), Some(0)));
        g.result = Some("cancelled".into());
        assert!(entry(&g).is_none());
    }

    #[test]
    fn insult_candidates() {
        let mut g = Game::new("lol");
        g.end_ms = Some(100);
        for (text, o, local) in [("Bronzie.", 6, false), ("bronzie", 8, false), ("noob", 1, false), ("map awareness", 9, true), ("loading screen brain", 9, false)] {
            g.add(text.into(), 0, "ingame", "x".into(), text.into(), false);
            let m = g.messages.last_mut().unwrap();
            m.rating = Some(Rating::Negative);
            m.toxic = true;
            m.originality = Some(o);
            m.originality_local = local;
        }
        // A witty taunt that is not toxic counts too, a positive message never.
        for (text, rating) in [("your map is a screensaver", Rating::Negative), ("nice map", Rating::Positive)] {
            g.add(text.into(), 0, "ingame", "x".into(), text.into(), false);
            let m = g.messages.last_mut().unwrap();
            m.rating = Some(rating);
            m.originality = Some(8);
        }
        let c = candidates(&[g.clone()], 0, &BTreeMap::new());
        assert_eq!(
            c.iter().map(|c| (c.key.as_str(), c.originality)).collect::<Vec<_>>(),
            [("loading screen brain", 9), ("your map is a screensaver", 8), ("bronzie", 7)]
        );
        let done = BTreeMap::from([("bronzie".to_string(), "sent".to_string())]);
        assert_eq!(candidates(&[g.clone()], 0, &done).len(), 2);
        assert!(candidates(&[g], 101, &BTreeMap::new()).is_empty(), "games before joining");
        assert_eq!(insult_key("  Noob   team!! "), "noob team");
    }

    #[test]
    fn ids() {
        let (a, b) = (random_id().unwrap(), random_id().unwrap());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
