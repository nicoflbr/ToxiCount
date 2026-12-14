//! Control flow: game phases from the client, collecting messages, OCR, rating.

use crate::adapters::{self, GameAdapter, Phase};
use crate::claude;
use crate::config::{log, Config};
use crate::ocr;
use crate::store::{self, Game, Rating};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct State {
    pub client_connected: bool,
    /// Phase text from the game adapter for the overlay, e.g. "Champ Select".
    pub phase: String,
    /// A match is running: OCR reads the chat, the overlay lets clicks through.
    pub in_game: bool,
    pub ocr_status: String,
    pub rating_status: String,
    pub current: Option<Game>,
    pub last: Option<Game>,
    /// Most recently unlocked badges, for the hint in the overlay.
    pub badge_notice: Option<(String, Instant)>,
    /// Set by a statistics reset, so the badge loop starts counting from zero again.
    pub badges_reset: bool,
    /// Own player name from the game adapter, to recognize own messages in the OCR chat.
    pub own_name: String,
    /// Characters of the running match with their side, empty if unknown.
    pub players: Vec<adapters::Player>,
}

/// Resets the statistics: archives all games and clears the last game in memory.
/// Not possible while a game is running, because its messages are still being collected.
pub fn reset_stats(shared: &Shared) -> Result<usize, String> {
    let mut s = shared.lock().unwrap();
    if s.current.is_some() {
        return Err("Not possible during a game. Try again after the game.".into());
    }
    let n = store::archive_all()?;
    s.last = None;
    s.badges_reset = true;
    log(&format!("Statistics reset: {n} games archived"));
    Ok(n)
}

pub type Shared = Arc<Mutex<State>>;

/// Manual correction of a rating from the statistics page. The model's rating is kept in
/// `corrected`, and every correction is appended to `corrections.jsonl` (test and training
/// data, stays local). Choosing the model's rating again removes the correction.
pub fn correct(shared: &Shared, game_id: &str, uid: u64, rating: Rating, toxic: bool) -> Result<(), String> {
    let toxic = toxic && rating == Rating::Negative;
    let apply = |game: &mut Game| -> Result<serde_json::Value, String> {
        let pos = game.messages.iter().position(|m| m.uid == uid).ok_or("message not found")?;
        let context: Vec<serde_json::Value> = context_before(game, uid)
            .iter()
            .map(|c| serde_json::json!({ "source": c.source, "sender": c.sender, "text": c.text, "own": c.own, "channel": c.channel, "team": c.team }))
            .collect();
        let m = &mut game.messages[pos];
        if m.own {
            return Err("own messages are not rated".into());
        }
        let model = m.corrected.unwrap_or(store::Original { rating: m.rating, toxic: m.toxic });
        m.rating = Some(rating);
        m.toxic = toxic;
        if !toxic {
            m.translation = None;
            m.lang = None;
        }
        m.corrected = (model.rating != Some(rating) || model.toxic != toxic).then_some(model);
        let record = serde_json::json!({
            "time": chrono::Local::now().to_rfc3339(),
            "game": game.id, "game_type": game.game, "uid": uid,
            "context": context,
            "message": { "source": m.source, "sender": m.sender, "text": m.text, "own": m.own, "channel": m.channel, "team": m.team },
            "model": model, "user": { "rating": rating, "toxic": toxic },
        });
        game.save();
        Ok(record)
    };
    let record = {
        let mut s = shared.lock().unwrap();
        let s = &mut *s;
        match s.current.iter_mut().chain(s.last.iter_mut()).find(|g| g.id == game_id) {
            Some(g) => apply(g)?,
            None => apply(&mut store::load(game_id).ok_or("game not found")?)?,
        }
    };
    use std::io::Write;
    let path = crate::config::data_dir().join("corrections.jsonl");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{record}");
    }
    log(&format!("Rating corrected: game {game_id}, message {uid} -> {rating:?}{}", if toxic { ", toxic" } else { "" }));
    Ok(())
}

/// All games in chronological order. Games in memory are newer than the files.
pub fn all_games_live(shared: &Shared) -> Vec<Game> {
    let (current, last) = {
        let s = shared.lock().unwrap();
        (s.current.clone(), s.last.clone())
    };
    let mut games = store::all_games();
    for g in [last, current].into_iter().flatten() {
        games.retain(|x| x.id != g.id);
        games.push(g);
    }
    games.sort_by_key(|g| g.start_ms);
    games
}

/// Checks every 10 seconds for newly unlocked badges: hint in the overlay and badge image.
pub fn badge_loop(port: u16, shared: Shared) {
    // Keep the high-water mark: counts can drop for a moment (OCR correction, re-rating),
    // a badge only counts once.
    let mut before = crate::badges::progress(&all_games_live(&shared));
    loop {
        std::thread::sleep(Duration::from_secs(10));
        let now = crate::badges::progress(&all_games_live(&shared));
        if std::mem::take(&mut shared.lock().unwrap().badges_reset) {
            before = now;
            continue;
        }
        let new = crate::badges::newly_unlocked(&before, &now);
        before = before.max(&now);
        if new.is_empty() {
            continue;
        }
        let text = new.iter().map(|b| b.text()).collect::<Vec<_>>().join(" · ");
        log(&format!("Badge unlocked: {text}"));
        shared.lock().unwrap().badge_notice = Some((text, Instant::now()));
        let dir = crate::image::dir().join("badges");
        let _ = std::fs::create_dir_all(&dir);
        for b in new {
            let file = format!("toxicount_badge_{}.png", b.id());
            if let Err(e) = crate::image::render(port, &format!("badge={}", b.id()), &dir.join(&file)) {
                log(&format!("Badge image failed ({file}): {e}"));
            }
        }
    }
}

/// Finishes the running game and keeps it as "last".
/// Returns the game id if a real game (with an in-game phase) ended.
fn finish(s: &mut State, was_ingame: bool) -> Option<String> {
    let mut game = s.current.take()?;
    game.end_ms = Some(chrono::Local::now().timestamp_millis());
    if !was_ingame {
        game.result = Some("cancelled".into());
        if game.messages.is_empty() {
            game.delete();
            return None;
        }
    }
    game.save();
    log(&format!("Game {} finished: {:?}, {} messages", game.id, game.result, game.messages.len()));
    let id = was_ingame.then(|| game.id.clone());
    s.last = Some(game);
    id
}

/// After the game: wait for the last ratings, then save the game card and the overall card as PNG.
fn images_after_game(port: u16, shared: Shared, id: String) {
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            let pending = {
                let s = shared.lock().unwrap();
                s.last.as_ref().filter(|g| g.id == id).map(|g| g.counts().pending).unwrap_or(0)
            };
            if pending == 0 {
                break;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        let dir = crate::image::dir();
        for (query, file) in [(format!("game={id}"), format!("toxicount_{id}.png")), ("all=1".to_string(), "toxicount_all_games.png".to_string())] {
            match crate::image::render(port, &query, &dir.join(&file)) {
                Ok(()) => log(&format!("Image saved: {file}")),
                Err(e) => log(&format!("Image export failed ({file}): {e}")),
            }
        }
    });
}

/// An open game without activity for this long counts as stale.
const STALE_MS: i64 = 20 * 60 * 1000;

/// Closes stale open games from earlier sessions (e.g. after a crash).
fn close_stale_games() {
    let now = chrono::Local::now().timestamp_millis();
    for mut g in store::all_games() {
        if g.end_ms.is_none() && g.last_activity() < now - STALE_MS {
            g.end_ms = Some(g.last_activity());
            g.save();
            log(&format!("Closed stale open game {}", g.id));
        }
    }
}

/// Main loop for the game client: finds the running game through the adapters, follows
/// its phases and collects chat messages from its API. Runs in its own thread.
pub fn client_loop(cfg: Config, shared: Shared) {
    close_stale_games();
    let mut adapter: Option<Box<dyn GameAdapter>> = None;
    let mut last_phase = Phase::Idle;
    let mut was_ingame = false;
    let mut result_fetched = false;
    // Started by autostart: quit when the game client has been closed for a while.
    let auto = std::env::var("TOXICOUNT_AUTO").is_ok();
    let mut disconnected_since: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_millis(1500));
        // Keep the adapter of a running game; otherwise look for one whose game runs.
        if adapter.is_none() {
            adapter = adapters::candidates(&cfg).into_iter().find(|a| a.is_running(&cfg));
            if let Some(a) = &adapter {
                log(&format!("Game detected: {}", a.name()));
            }
        }
        let status = adapter.as_mut().and_then(|a| a.poll(&cfg, !result_fetched));
        let Some(status) = status else {
            adapter = None;
            let since = *disconnected_since.get_or_insert_with(Instant::now);
            let mut s = shared.lock().unwrap();
            // Client closed after the game (or gone for long): finish the game anyway.
            if s.current.is_some() && (last_phase == Phase::PostGame || since.elapsed() > Duration::from_secs(600)) {
                if let Some(id) = finish(&mut s, was_ingame) {
                    images_after_game(cfg.port, shared.clone(), id);
                }
                last_phase = Phase::Idle;
            }
            if auto && s.current.is_none() && since.elapsed() > Duration::from_secs(180) {
                log("Game client closed, quitting (autostart)");
                std::process::exit(0);
            }
            s.client_connected = false;
            s.in_game = false;
            s.phase.clear();
            continue;
        };
        let game_id = adapter.as_ref().map(|a| a.id()).unwrap_or("lol");
        disconnected_since = None;
        let phase = status.phase;
        last_phase = phase;

        let mut s = shared.lock().unwrap();
        s.client_connected = true;
        s.phase = status.label.clone();
        if let Some(name) = status.own_name.filter(|n| *n != s.own_name) {
            log(&format!("Own name: {name}"));
            s.own_name = name;
        }
        s.players = status.players;

        // New match after a finished game: finish the old one.
        if phase == Phase::PreGame && s.current.as_ref().map(|g| g.result.is_some()).unwrap_or(false) {
            if let Some(id) = finish(&mut s, true) {
                images_after_game(cfg.port, shared.clone(), id);
            }
        }
        if phase != Phase::Idle {
            if s.current.is_none() {
                // Tool restarted during a game: continue an open game with recent activity.
                let now = chrono::Local::now().timestamp_millis();
                let open = store::all_games()
                    .into_iter()
                    .rev()
                    .find(|g| g.end_ms.is_none() && g.game == game_id && g.last_activity() > now - STALE_MS);
                was_ingame = open.is_some() && phase != Phase::PreGame;
                result_fetched = false;
                match open {
                    Some(g) if phase != Phase::PreGame => {
                        log(&format!("Resumed open game {}", g.id));
                        s.current = Some(g);
                    }
                    _ => {
                        s.current = Some(Game::new(game_id));
                        log("New game started");
                    }
                }
            }
            if phase == Phase::InGame {
                was_ingame = true;
            }
        } else if s.current.is_some() {
            if let Some(id) = finish(&mut s, was_ingame) {
                images_after_game(cfg.port, shared.clone(), id);
            }
        }
        s.in_game = phase == Phase::InGame;

        let Some(game) = s.current.as_mut() else { continue };
        let mut changed = false;
        if let Some(r) = status.result {
            game.result = Some(if r.won { "win" } else { "loss" }.into());
            game.champion = r.character;
            game.game_id = r.match_id;
            result_fetched = true;
            changed = true;
        }
        for m in status.messages {
            // Ignore old post game chats from earlier games.
            if m.time_ms < game.start_ms - 120_000 || game.has_key(&m.id) {
                continue;
            }
            let sender = if m.own { "Me".to_string() } else { String::new() };
            game.add(m.id, m.time_ms, m.source, sender, m.text, m.own);
            changed = true;
        }
        if changed {
            game.save();
        }
    }
}

/// Reads the chat region with text recognition at regular intervals during a game.
pub fn ocr_loop(cfg: Config, shared: Shared) {
    if !cfg.ocr_enabled {
        shared.lock().unwrap().ocr_status = "OCR off".into();
        return;
    }
    let reader = match ocr::Reader::new(&cfg) {
        Ok(r) => r,
        Err(e) => {
            log(&e);
            shared.lock().unwrap().ocr_status = e;
            return;
        }
    };
    let mut error_logged = false;
    let mut tracker = ocr::Tracker::default();
    // Chat format and region come from the adapter of the running game.
    let mut adapter: Option<Box<dyn GameAdapter>> = None;
    loop {
        std::thread::sleep(Duration::from_millis(cfg.ocr_interval_ms.max(300)));
        let game_id = {
            let mut s = shared.lock().unwrap();
            match s.current.as_ref().filter(|_| s.in_game).map(|g| g.game.clone()) {
                Some(id) => id,
                None => {
                    s.ocr_status = "OCR ready".into();
                    continue;
                }
            }
        };
        if adapter.as_ref().map(|a| a.id()) != Some(game_id.as_str()) {
            adapter = adapters::create(&game_id);
            tracker.reset();
        }
        let Some(a) = adapter.as_deref() else { continue };
        let lines = match reader.read_raw(&adapters::chat_region(&cfg, a)) {
            Ok(raw) => {
                error_logged = false;
                a.parse_chat(&raw)
            }
            Err(e) => {
                if !error_logged {
                    log(&format!("OCR error: {e}"));
                    error_logged = true;
                }
                shared.lock().unwrap().ocr_status = format!("OCR error: {e}");
                continue;
            }
        };
        let mut s = shared.lock().unwrap();
        s.ocr_status = "OCR reading".into();
        let own_name = s.own_name.clone();
        let players = s.players.clone();
        let Some(game) = s.current.as_mut() else { continue };
        if lines.is_empty() {
            continue;
        }
        let index: Vec<usize> =
            game.messages.iter().enumerate().filter(|(_, m)| m.source == "ingame").map(|(i, _)| i).collect();
        let known: Vec<ocr::Known> = index
            .iter()
            .map(|&i| &game.messages[i])
            .map(|m| ocr::Known { sender: m.sender.clone(), text: m.text.clone(), time_ms: m.time_ms })
            .collect();
        let now = chrono::Local::now().timestamp_millis();
        let update = tracker.step(&known, &lines, &own_name, now);
        // Take over more complete readings and have them rated again.
        let corrected = !update.improved.is_empty();
        for (si, text) in update.improved {
            let m = &mut game.messages[index[si]];
            m.text = text;
            m.rating = None;
            m.toxic = false;
            m.translation = None;
            m.lang = None;
            m.corrected = None;
        }
        let mut added = false;
        for line in update.new {
            let text = line.text.clone();
            let key = format!("ocr|{}|{}", line.timestamp, ocr::normalize(&format!("{}{}", line.sender, text)));
            let own = ocr::is_own_sender(&line.sender, &own_name);
            game.add(key, now, "ingame", line.sender.clone(), text.clone(), own);
            added = true;
            if let Some(m) = game.messages.last_mut() {
                m.channel = line.channel.clone();
                m.team = team_of(&line.sender, &players).to_string();
            }
            // Obvious pings need no rating by Claude.
            if a.is_ping(&text) {
                if let Some(m) = game.messages.last_mut() {
                    m.rating = Some(Rating::Ping);
                }
            } else if !own {
                // The same player repeating the same text gets the same rating, so one
                // message is not rated toxic once and harmless the next time.
                let (who, what) = (ocr::fold(&ocr::sender_name(&line.sender)), ocr::normalize(&text));
                let earlier = game.messages[..game.messages.len() - 1]
                    .iter()
                    .rev()
                    .find(|m| m.rating.is_some() && !m.own && ocr::normalize(&m.text) == what && ocr::fold(&ocr::sender_name(&m.sender)) == who)
                    .map(|m| (m.rating, m.toxic, m.lang.clone(), m.translation.clone()));
                if let (Some((rating, toxic, lang, translation)), Some(m)) = (earlier, game.messages.last_mut()) {
                    m.rating = rating;
                    m.toxic = toxic;
                    m.lang = lang;
                    m.translation = translation;
                }
            }
        }
        if added || corrected {
            game.save();
        }
    }
}

/// "ally" or "enemy" for a chat sender like "ScoobySniffer (Cassiopeia)", by the champion in
/// brackets. Empty if the teams or the champion are unknown, or the champion is ambiguous.
fn team_of(sender: &str, players: &[adapters::Player]) -> &'static str {
    let key = |s: &str| ocr::fold(&ocr::normalize(s)).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let champ = key(&ocr::sender_champion(sender));
    if champ.len() < 3 {
        return "";
    }
    let mut hits = players.iter().filter(|p| {
        let c = key(&p.character);
        c == champ || ocr::similarity(&c, &champ) >= 0.75
    });
    match (hits.next(), hits.next()) {
        (Some(p), None) => if p.ally { "ally" } else { "enemy" },
        // Same champion on both teams (some modes) or a reading that fits two: unknown.
        _ => "",
    }
}

#[cfg(test)]
mod team_tests {
    use crate::adapters::Player;

    #[test]
    fn team_by_champion() {
        let p = |c: &str, ally: bool| Player { character: c.into(), ally };
        let players = [p("Shaco", true), p("Cassiopeia", true), p("Aurelion Sol", false), p("Kai'Sa", false)];
        assert_eq!(super::team_of("ScoobySniffer (Cassiopeia)", &players), "ally");
        assert_eq!(super::team_of("öbySniffer (Cassiopela)", &players), "ally");
        assert_eq!(super::team_of("Matsesaurus (Aurelion Sol)", &players), "enemy");
        assert_eq!(super::team_of("X (KaiSa)", &players), "enemy");
        assert_eq!(super::team_of("r)", &players), "");
        assert_eq!(super::team_of("Someone (Zed)", &players), "");
        assert_eq!(super::team_of("ScoobySniffer (Cassiopeia)", &[]), "");
    }
}

fn input(m: &store::Message) -> claude::Input {
    claude::Input {
        source: m.source.clone(),
        sender: m.sender.clone(),
        text: m.text.clone(),
        own: m.own,
        channel: m.channel.clone(),
        team: m.team.clone(),
    }
}

/// Up to 8 typed messages right before the message `uid`, as context for tone and sarcasm.
fn context_before(game: &Game, uid: u64) -> Vec<claude::Input> {
    let Some(pos) = game.messages.iter().position(|m| m.uid == uid) else { return Vec::new() };
    let mut out: Vec<claude::Input> =
        game.messages[..pos].iter().rev().filter(|m| m.rating != Some(Rating::Ping)).take(8).map(input).collect();
    out.reverse();
    out
}

/// Rates pending messages in batches. Backend and fallback come from config.json and can be
/// changed while running (setup window, statistics page). When Claude fails and the local
/// fallback is on, the local model rates for the next 5 minutes, then Claude is tried again.
pub fn rating_loop(cfg: Config, shared: Shared) {
    let mut choice: Option<crate::rater::Choice> = None;
    let mut rater = crate::rater::Rater { primary: Err(String::new()), fallback: None };
    let mut attempts: HashMap<(String, u64), u32> = HashMap::new();
    let mut pause_until = Instant::now();
    let mut primary_down_until = Instant::now();
    let mut last_archive_check = Instant::now() - Duration::from_secs(3600);
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let current = crate::rater::Choice::from_config(&crate::config::read());
        if choice.as_ref() != Some(&current) {
            rater = crate::rater::Rater::new(&cfg, &current);
            let text = match (&rater.primary, &rater.fallback) {
                (Ok(p), Some(f)) => format!("Rating with {}, fallback {}", p.label(), f.label()),
                (Ok(p), None) => format!("Rating with {}", p.label()),
                (Err(e), Some(f)) => format!("{e}; rating with fallback {}", f.label()),
                (Err(e), None) => e.clone(),
            };
            log(&text);
            shared.lock().unwrap().rating_status = if rater.primary.is_ok() || rater.fallback.is_some() { "Rating ready".into() } else { text };
            choice = Some(current);
            primary_down_until = Instant::now();
            pause_until = Instant::now();
        }
        if Instant::now() < pause_until {
            continue;
        }
        // The primary backend, unless it failed recently and a fallback exists.
        let use_fallback = rater.fallback.is_some() && (rater.primary.is_err() || Instant::now() < primary_down_until);
        let backend = match (&rater.primary, &rater.fallback) {
            (_, Some(f)) if use_fallback => f,
            (Ok(p), _) => p,
            (Err(_), _) => continue,
        };
        let batch = backend.batch_size();
        // 1. Pending messages from the running and the last game.
        let (mut job, mut from_archive): (Vec<(String, u64, claude::Input)>, Option<Game>) = (Vec::new(), None);
        let mut context = Vec::new();
        let mut job_game = String::new();
        {
            let s = shared.lock().unwrap();
            for game in s.current.iter().chain(s.last.iter()) {
                for m in game.messages.iter().filter(|m| m.rating.is_none() && !m.own) {
                    if job.is_empty() {
                        context = context_before(game, m.uid);
                        job_game = game.game.clone();
                    }
                    if job.len() < batch && game.game == job_game {
                        job.push((game.id.clone(), m.uid, input(m)));
                    }
                }
            }
        }
        // 2. Otherwise stored games with pending messages (e.g. after a CLI error).
        if job.is_empty() && last_archive_check.elapsed() > Duration::from_secs(60) {
            last_archive_check = Instant::now();
            let (current_id, last_id) = {
                let s = shared.lock().unwrap();
                (s.current.as_ref().map(|g| g.id.clone()), s.last.as_ref().map(|g| g.id.clone()))
            };
            if let Some(game) = store::all_games()
                .into_iter()
                .find(|g| g.counts().pending > 0 && Some(&g.id) != current_id.as_ref() && Some(&g.id) != last_id.as_ref())
            {
                for m in game.messages.iter().filter(|m| m.rating.is_none() && !m.own).take(batch) {
                    if job.is_empty() {
                        context = context_before(&game, m.uid);
                        job_game = game.game.clone();
                    }
                    job.push((game.id.clone(), m.uid, input(m)));
                }
                from_archive = Some(game);
            }
        }
        if job.is_empty() {
            continue;
        }

        shared.lock().unwrap().rating_status = format!("Rating {} messages...", job.len());
        let inputs: Vec<claude::Input> = job.iter().map(|(_, _, i)| i.clone()).collect();
        // A batch only holds messages of one game type (see below), so one prompt fits all.
        let adapter = adapters::create(&job_game).or_else(|| adapters::create("lol"));
        let info = adapter.as_deref().map(|a| claude::GameInfo { name: a.name(), hints: a.rating_hints() });
        let info = info.unwrap_or(claude::GameInfo { name: "an online game", hints: "" });
        let verdicts = match backend.rate(&info, &context, &inputs) {
            Ok(v) => v,
            Err(e) => {
                log(&format!("Rating failed ({}): {e}", backend.label()));
                let short = backend.short_error(&e);
                if !use_fallback && rater.fallback.is_some() {
                    // Claude failed: the local model takes over right away.
                    primary_down_until = Instant::now() + Duration::from_secs(300);
                    shared.lock().unwrap().rating_status = format!("Rating locally (Claude: {short})");
                    continue;
                }
                shared.lock().unwrap().rating_status = format!("Rating paused: {short}");
                pause_until = Instant::now() + Duration::from_secs(30);
                continue;
            }
        };

        let apply = |game: &mut Game, attempts: &mut HashMap<(String, u64), u32>| {
            let mut changed = false;
            for ((gid, uid, _), verdict) in job.iter().zip(verdicts.iter()) {
                if *gid != game.id {
                    continue;
                }
                let Some(m) = game.messages.iter_mut().find(|m| m.uid == *uid) else { continue };
                match verdict {
                    Some(v) => {
                        m.rating = Some(v.rating);
                        m.toxic = v.toxic;
                        m.translation = v.translation.clone();
                        m.lang = v.lang.clone();
                        changed = true;
                    }
                    None => {
                        // Rate as neutral after three attempts without an answer, otherwise the queue gets stuck.
                        let a = attempts.entry((gid.clone(), *uid)).or_insert(0);
                        *a += 1;
                        if *a >= 3 {
                            m.rating = Some(Rating::Neutral);
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                game.save();
            }
        };
        if let Some(mut game) = from_archive {
            apply(&mut game, &mut attempts);
        } else {
            let mut s = shared.lock().unwrap();
            let s = &mut *s;
            for game in s.current.iter_mut().chain(s.last.iter_mut()) {
                apply(game, &mut attempts);
            }
        }
        shared.lock().unwrap().rating_status = if use_fallback { "Rating ready (local fallback)".into() } else { "Rating ready".into() };
    }
}
