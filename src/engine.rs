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
    pub badge_notice: Option<BadgeNotice>,
    /// Set by a statistics reset, so the badge loop starts counting from zero again.
    pub badges_reset: bool,
    /// Level of the player's collection, for the overlay (set by the badge loop).
    pub level: Option<u64>,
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

/// What the overlay shows after unlocking badges or a level.
#[derive(Clone)]
pub struct BadgeNotice {
    /// Names joined with " · ", also written to the log.
    pub text: String,
    /// Small transparent PNGs of the new badges (missing if Edge could not draw them).
    pub icons: Vec<std::path::PathBuf>,
    /// New level, if the collection leveled up.
    pub level_up: Option<u64>,
    /// Short name shown for a few seconds next to the pictures, e.g. "Zen Master +1".
    pub title: String,
    /// Epic or legendary badge, high milestone or level up: stronger glow.
    pub special: bool,
    pub since: Instant,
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
        // Score and translation stay while the message stays negative (an insult corrected to a taunt).
        if !toxic && rating != Rating::Negative {
            m.translation = None;
            m.lang = None;
            m.originality = None;
            m.originality_local = false;
        }
        // Marked as an insult by the player: "no insult" (0) no longer fits, score it again.
        if toxic && m.originality == Some(0) {
            m.originality = None;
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

/// Stores the badges that are decided when a game is over in its file (the last
/// game, with `all` every stored game).
fn keep_earned_badges(shared: &Shared, all: bool) {
    // Locked the whole time, so a correction cannot write the same file in between.
    let mut s = shared.lock().unwrap();
    let s = &mut *s;
    let live: Vec<String> = s.current.iter().chain(s.last.iter()).map(|g| g.id.clone()).collect();
    if let Some(g) = s.last.as_mut() {
        if crate::achievements::keep_earned(g) {
            g.save();
        }
    }
    if !all {
        return;
    }
    for mut g in store::all_games() {
        if !live.contains(&g.id) && crate::achievements::keep_earned(&mut g) {
            g.save();
        }
    }
}

/// Checks every 10 seconds for newly unlocked badges, fun badges and level ups: hint in the
/// overlay and a badge image.
pub fn badge_loop(port: u16, shared: Shared) {
    use crate::achievements;
    // Keep the high-water mark: counts can drop for a moment (OCR correction, re-rating),
    // a badge only counts once.
    keep_earned_badges(&shared, true);
    let games = all_games_live(&shared);
    let mut before = crate::badges::progress(&games);
    let mut fun_before: std::collections::BTreeSet<&'static str> =
        achievements::unlocked(&games, &achievements::load_extras()).into_keys().collect();
    let mut level_before = achievements::level(&games, &achievements::unlocked(&games, &achievements::load_extras())).level;
    let mut sets_before: std::collections::BTreeSet<&'static str> =
        achievements::completed_sets(&achievements::unlocked(&games, &achievements::load_extras())).iter().map(|s| s.id).collect();
    shared.lock().unwrap().level = Some(level_before);
    loop {
        std::thread::sleep(Duration::from_secs(10));
        keep_earned_badges(&shared, false);
        let games = all_games_live(&shared);
        let now = crate::badges::progress(&games);
        let fun_now = achievements::unlocked(&games, &achievements::load_extras());
        let level_now = achievements::level(&games, &fun_now).level;
        if std::mem::take(&mut shared.lock().unwrap().badges_reset) {
            before = now;
            fun_before.extend(fun_now.keys());
            level_before = level_now;
            sets_before.extend(achievements::completed_sets(&fun_now).iter().map(|s| s.id));
            shared.lock().unwrap().level = Some(level_now);
            continue;
        }
        let new_sets: Vec<&'static achievements::Set> =
            achievements::completed_sets(&fun_now).into_iter().filter(|s| !sets_before.contains(s.id)).collect();
        sets_before.extend(new_sets.iter().map(|s| s.id));
        let new = crate::badges::newly_unlocked(&before, &now);
        before = before.max(&now);
        let new_fun: Vec<&'static achievements::Def> =
            fun_now.keys().filter(|id| !fun_before.contains(*id)).filter_map(|id| achievements::def(id)).collect();
        fun_before.extend(fun_now.keys());
        let level_up = level_now > level_before;
        level_before = level_before.max(level_now);
        shared.lock().unwrap().level = Some(level_before);
        if new.is_empty() && new_fun.is_empty() && new_sets.is_empty() && !level_up {
            continue;
        }
        let mut parts: Vec<String> = new.iter().map(|b| b.text()).collect();
        // No emoji here: the overlay font has none.
        parts.extend(new_fun.iter().map(|d| format!("{}{}", d.name, if d.secret { " (secret!)" } else { "" })));
        parts.extend(new_sets.iter().map(|s| format!("Set complete: {} (new title)", s.name)));
        if level_up {
            parts.push(format!("Level up! Level {level_before}, {}", achievements::title(level_before)));
        }
        let text = parts.join(" · ");
        log(&format!("Badge unlocked: {text}"));
        let ids: Vec<String> = new.iter().map(|b| b.id()).chain(new_fun.iter().map(|d| format!("fun-{}", d.id))).collect();
        // Waiting to be revealed after the game (cards to turn over).
        let mut reveal = ids.clone();
        reveal.extend(new_sets.iter().map(|s| format!("set-{}", s.id)));
        if level_up {
            reveal.push(format!("level-{level_before}"));
        }
        crate::reveal::add(&reveal);
        // Small pictures for the overlay first (quick), the story images after that.
        let icon_dir = std::env::temp_dir().join("toxicount-icons");
        let _ = std::fs::create_dir_all(&icon_dir);
        let icons = ids
            .iter()
            .take(4)
            .filter_map(|id| {
                let file = icon_dir.join(format!("{id}.png"));
                match crate::image::render_icon(port, id, &file) {
                    Ok(()) => Some(file),
                    Err(e) => {
                        log(&format!("Badge icon failed ({id}): {e}"));
                        None
                    }
                }
            })
            .collect();
        let level_up = level_up.then_some(level_before);
        let special = level_up.is_some() || !new_sets.is_empty() || ids.iter().any(|id| crate::badges::special(id));
        // The biggest news by name first: a set, a fun badge (nicer names), a milestone; plus how many more.
        let first = new_sets
            .first()
            .map(|s| format!("Set: {}", s.name))
            .or_else(|| new_fun.first().map(|d| d.name.to_string()))
            .or_else(|| new.first().map(|b| b.text()))
            .unwrap_or_else(|| "Level up!".into());
        let more = parts.len().saturating_sub(1);
        let title = if more > 0 { format!("{first} +{more}") } else { first };
        shared.lock().unwrap().badge_notice = Some(BadgeNotice { text, icons, level_up, title, special, since: Instant::now() });
        if crate::config::read().badge_sound {
            crate::sound::chime(special);
        }
        let dir = crate::image::dir().join("badges");
        let _ = std::fs::create_dir_all(&dir);
        for id in ids {
            let file = format!("toxicount_badge_{id}.png");
            if let Err(e) = crate::image::render(port, &format!("badge={id}"), &dir.join(&file)) {
                log(&format!("Badge image failed ({file}): {e}"));
            }
            // Special badges also get an animated card for the phone.
            if crate::badges::special(&id) {
                let file = format!("toxicount_badge_{id}.gif");
                if let Err(e) = crate::image::render_animated(port, &format!("badge={id}"), &dir.join(&file)) {
                    log(&format!("Animated badge image failed ({file}): {e}"));
                }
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

/// Claude is the chosen rater (taunts are only scored by Claude).
fn by_claude(cfg: &crate::config::Config) -> bool {
    matches!(cfg.rating_backend.trim().to_ascii_lowercase().as_str(), "" | "claude")
}

/// After the game: wait for the last ratings, then save the game card and the overall card as PNG.
/// `by_claude`: Claude rates, so taunts that are not toxic get a score too (the card lists them).
fn images_after_game(port: u16, shared: Shared, id: String, by_claude: bool) {
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            // Pending ratings, and insults whose originality is not scored yet (card lists them).
            let pending = {
                let s = shared.lock().unwrap();
                s.last.as_ref().filter(|g| g.id == id).map(|g| g.counts().pending as usize + g.messages.iter().filter(|m| m.needs_originality(by_claude)).count()).unwrap_or(0)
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
                    images_after_game(cfg.port, shared.clone(), id, by_claude(&cfg));
                }
                last_phase = Phase::Idle;
            }
            if auto && s.current.is_none() && since.elapsed() > Duration::from_secs(180) {
                log("Game client closed, quitting (autostart)");
                crate::update::on_quit();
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
                images_after_game(cfg.port, shared.clone(), id, by_claude(&cfg));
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
                images_after_game(cfg.port, shared.clone(), id, by_claude(&cfg));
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
        let (lines, filtered) = match reader.read_raw(&adapters::chat_region(&cfg, a)) {
            Ok(raw) => {
                error_logged = false;
                (a.parse_chat(&raw), a.filtered_senders(&raw))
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
        let now = chrono::Local::now().timestamp_millis();
        let hidden = add_filtered(game, &filtered, &own_name, &players, now);
        for own in &hidden {
            log(&format!("Message hidden by the game for zero-tolerance language: {}", if *own { "own" } else { "counted as toxic" }));
        }
        let mut added = !hidden.is_empty();
        if lines.is_empty() {
            if added {
                game.save();
            }
            continue;
        }
        let index: Vec<usize> =
            game.messages.iter().enumerate().filter(|(_, m)| m.source == "ingame").map(|(i, _)| i).collect();
        let known: Vec<ocr::Known> = index
            .iter()
            .map(|&i| &game.messages[i])
            .map(|m| ocr::Known { sender: m.sender.clone(), text: m.text.clone(), time_ms: m.time_ms })
            .collect();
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
            m.originality = None;
            m.originality_local = false;
            m.corrected = None;
        }
        for line in update.new {
            let text = line.text.clone();
            let own = ocr::is_own_sender(&line.sender, &own_name);
            // A champion that is in nobody's team: a misread line ("po]ÄrM-3 (V]adjrnjr): Sion"),
            // the clean reading follows in one of the next captures.
            if !own && !champion_possible(&line.sender, &players) {
                continue;
            }
            let key = format!("ocr|{}|{}", line.timestamp, ocr::normalize(&format!("{}{}", line.sender, text)));
            game.add(key, now, "ingame", line.sender.clone(), text.clone(), own);
            added = true;
            if let Some(m) = game.messages.last_mut() {
                m.channel = line.channel.clone();
                m.team = team_of(&line.sender, &players).to_string();
            }
            // Obvious pings need no rating by Claude. Pings have no channel and often start with
            // a champion of the match, also when the rest is misread ("Yone us [censored] Fkßh").
            if a.is_ping(&text) || (line.channel.is_empty() && starts_like_ping(&text, &players)) {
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
                    .map(|m| (m.rating, m.toxic, m.lang.clone(), m.translation.clone(), m.originality, m.originality_local));
                if let (Some((rating, toxic, lang, translation, originality, local)), Some(m)) = (earlier, game.messages.last_mut()) {
                    m.rating = rating;
                    m.toxic = toxic;
                    m.lang = lang;
                    m.translation = translation;
                    m.originality = originality;
                    m.originality_local = local;
                }
            }
        }
        if added || corrected {
            game.save();
        }
    }
}

/// Key for comparing champion names: folded letters, only letters and digits.
fn champion_key(s: &str) -> String {
    ocr::fold(&ocr::normalize(s)).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether the champion in a sender can be one of the match. True when the teams or the
/// champion are unknown; false only for a champion that resembles nobody's.
pub(crate) fn champion_possible(sender: &str, players: &[adapters::Player]) -> bool {
    let champ = champion_key(&ocr::sender_champion(sender));
    players.is_empty() || champ.len() < 3 || players.iter().any(|p| ocr::similarity(&champion_key(&p.character), &champ) >= 0.6)
}

/// A short line without channel that starts with a champion of the match: an alt-click ping
/// ("Nautilus Hexflash", "Yone us [censored] Fkßh"), not chat about that champion ("yone you suck").
pub(crate) fn starts_like_ping(text: &str, players: &[adapters::Player]) -> bool {
    let t = text.replace(ocr::CENSORED, " ");
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.is_empty() || words.len() > 3 {
        return false;
    }
    const CHAT: &[&str] = &["you", "u", "ur", "your", "is", "pls", "please", "go", "gank", "no", "why", "stop", "so", "and"];
    if words.get(1).is_some_and(|w| CHAT.contains(&w.to_lowercase().as_str())) {
        return false;
    }
    let first = champion_key(words[0]);
    let two = champion_key(&words[..words.len().min(2)].join(""));
    // A name cut off by a gap: "Luci [censored] n +arrler" is "Lucian Barrier".
    let cut = text.find(ocr::CENSORED).map(|i| champion_key(&text[..i])).filter(|c| c.len() >= 4);
    players.iter().map(|p| champion_key(&p.character)).any(|c| c.len() >= 3 && (c == first || c == two || cut.as_ref().is_some_and(|h| c.starts_with(h.as_str()))))
}

/// Adds the messages the game hid and reported as zero-tolerance language, once per player and
/// game (the player is muted afterwards). The sender is taken from earlier chat lines of that
/// player, so the champion and team are known. Returns for each added message whether it is own.
fn add_filtered(game: &mut Game, names: &[String], own_name: &str, players: &[adapters::Player], now: i64) -> Vec<bool> {
    let mut added = Vec::new();
    for name in names {
        let n = ocr::fold(&ocr::normalize(name));
        if n.chars().count() < 3 {
            continue;
        }
        let same = |s: &str| {
            let k = ocr::fold(&ocr::sender_name(s));
            k == n || ocr::similarity(&k, &n) >= 0.75
        };
        let sender = game.messages.iter().rev().filter(|m| m.source == "ingame").map(|m| m.sender.clone()).find(|s| same(s)).unwrap_or_else(|| name.trim().to_string());
        let key = format!("ocr|filtered|{}", ocr::fold(&ocr::sender_name(&sender)));
        if game.has_key(&key) {
            continue;
        }
        let own = ocr::is_own_sender(&sender, own_name);
        game.add(key, now, "ingame", sender.clone(), store::FILTERED_TEXT.into(), own);
        if let Some(m) = game.messages.last_mut() {
            m.team = team_of(&sender, players).to_string();
            m.rating = Some(Rating::Negative);
            m.toxic = !own;
            // No text: nothing to score for originality.
            m.originality = Some(0);
        }
        added.push(own);
    }
    added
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

    /// Lines from the game on 2026-12-15.
    #[test]
    fn misread_lines_and_pings() {
        let p = |c: &str, ally: bool| Player { character: c.into(), ally };
        let players = [p("Vladimir", true), p("Malphite", true), p("Yone", false), p("Nautilus", false), p("Miss Fortune", false)];
        // Unreadable champions are dropped, slightly misread or unknown ones kept.
        assert!(!super::champion_possible("po]ÄrM-3 (V]adjrnjr)", &players));
        assert!(!super::champion_possible("• • rn Scayerper] 993 (Pla]phjce)", &players));
        assert!(super::champion_possible("Apoltanis (Vladimlr)", &players));
        assert!(super::champion_possible("Scavenger 1995 (Malphite)", &players));
        assert!(super::champion_possible("x (Zed)", &[]));
        assert!(super::champion_possible("[Team] Name", &players));
        // Pings without channel.
        for t in ["Yone us [censored] Fkßh", "Nautilus Hexflash", "Miss Fortune Bullet", "yone"] {
            assert!(super::starts_like_ping(t, &players), "{t}");
        }
        // A name cut off by a gap, but not typed chat before a hidden word.
        assert!(super::starts_like_ping("Naut [censored] n +arrler", &players));
        assert!(!super::starts_like_ping("shut [censored] up", &players));
        for t in ["yone you suck", "nautilus is so bad here", "gj", "ty", "Zed Flash"] {
            assert!(!super::starts_like_ping(t, &players), "{t}");
        }
    }

    #[test]
    fn zero_tolerance_notice() {
        let p = |c: &str, ally: bool| Player { character: c.into(), ally };
        let players = [p("Vel'Koz", true)];
        let mut g = crate::store::Game::new("lol");
        g.add("a".into(), 0, "ingame", "iczfaceroll (VelKoz)".into(), "generational throw".into(), false);
        // Three readings of the same notice in several captures: one toxic message.
        for name in ["iczfaceroll", "itzfaceroll", "iafaceroll"] {
            super::add_filtered(&mut g, &[name.to_string()], "ShacIowns", &players, 5);
        }
        assert_eq!(g.messages.len(), 2);
        let m = &g.messages[1];
        assert_eq!((m.sender.as_str(), m.team.as_str(), m.toxic, m.originality), ("iczfaceroll (VelKoz)", "ally", true, Some(0)));
        assert_eq!(m.insult_language(), None);
        assert!(!m.needs_originality(true));
        // Own notice: not counted.
        super::add_filtered(&mut g, &["Shaclowns".to_string()], "ShacIowns", &players, 6);
        assert!(g.messages[2].own && !g.messages[2].toxic);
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
/// Rates the originality of up to one batch of insults that still need it, running games
/// first. Returns whether there was anything to do, an error if the backend failed.
/// Stored games are only searched with `archive`, the running and the last game always.
fn catch_up_originality(shared: &Shared, backend: &crate::rater::Backend, tries: &mut HashMap<(String, u64), u32>, archive: bool) -> Result<bool, String> {
    let by_claude = !backend.is_local();
    let wanted = |g: &Game, m: &store::Message| m.needs_originality(by_claude) && tries.get(&(g.id.clone(), m.uid)).copied().unwrap_or(0) < 3;
    let batch = backend.batch_size();
    let mut games: Vec<Game> = {
        let s = shared.lock().unwrap();
        s.current.iter().chain(s.last.iter()).filter(|g| g.messages.iter().any(|m| wanted(g, m))).cloned().collect()
    };
    let live: Vec<String> = games.iter().map(|g| g.id.clone()).collect();
    if games.is_empty() && archive {
        let skip: Vec<String> = {
            let s = shared.lock().unwrap();
            s.current.iter().chain(s.last.iter()).map(|g| g.id.clone()).collect()
        };
        games = store::all_games().into_iter().filter(|g| !skip.contains(&g.id) && g.messages.iter().any(|m| wanted(g, m))).collect();
    }
    let Some(game_type) = games.first().map(|g| g.game.clone()) else { return Ok(false) };
    let mut job: Vec<(String, u64)> = Vec::new();
    let mut insults: Vec<claude::Insult> = Vec::new();
    for g in games.iter().filter(|g| g.game == game_type) {
        for m in g.messages.iter().filter(|m| wanted(g, m)) {
            if job.len() < batch {
                job.push((g.id.clone(), m.uid));
                insults.push(claude::Insult {
                    text: m.text.clone(),
                    translation: m.translation.clone(),
                    ally_all_chat: m.channel == "all" && m.team == "ally",
                });
            }
        }
    }
    let adapter = adapters::create(&game_type).or_else(|| adapters::create("lol"));
    let info = adapter.as_deref().map(|a| claude::GameInfo { name: a.name(), hints: "" }).unwrap_or(claude::GameInfo { name: "an online game", hints: "" });
    let scores = match backend.rate_originality(&info, &insults) {
        Ok(s) => s,
        Err(e) => {
            log(&format!("Originality rating failed ({}): {e}", backend.label()));
            return Err(e);
        }
    };
    let apply = |game: &mut Game, tries: &mut HashMap<(String, u64), u32>| {
        let mut changed = false;
        for ((gid, uid), score) in job.iter().zip(scores.iter()) {
            if *gid != game.id {
                continue;
            }
            // Still an insult? The player may have corrected it in the meantime.
            let Some(m) = game.messages.iter_mut().find(|m| m.uid == *uid && m.needs_originality(by_claude)) else { continue };
            match score {
                Some((o, translation)) => {
                    m.originality = Some(*o);
                    m.originality_local = !by_claude;
                    if m.translation.is_none() {
                        m.translation = translation.clone();
                    }
                    changed = true;
                }
                None => *tries.entry((gid.clone(), *uid)).or_insert(0) += 1,
            }
        }
        if changed {
            game.save();
        }
    };
    let rated = scores.iter().filter(|s| s.is_some()).count();
    {
        let mut s = shared.lock().unwrap();
        let s = &mut *s;
        for game in s.current.iter_mut().chain(s.last.iter_mut()) {
            apply(game, tries);
        }
    }
    for id in job.iter().map(|(g, _)| g).collect::<std::collections::BTreeSet<_>>() {
        if !live.contains(id) {
            if let Some(mut game) = store::load(id) {
                apply(&mut game, tries);
            }
        }
    }
    log(&format!("Originality rated: {rated} of {} insults ({})", job.len(), backend.label()));
    Ok(true)
}

pub fn rating_loop(cfg: Config, shared: Shared) {
    let mut choice: Option<crate::rater::Choice> = None;
    let mut rater = crate::rater::Rater { primary: Err(String::new()), fallback: None };
    let mut attempts: HashMap<(String, u64), u32> = HashMap::new();
    let mut pause_until = Instant::now();
    let mut primary_down_until = Instant::now();
    let mut last_archive_check = Instant::now() - Duration::from_secs(3600);
    let mut next_archive_originality = Instant::now();
    // After an error (e.g. usage limit reached) the originality waits, new messages do not.
    let mut originality_pause_until = Instant::now();
    let mut originality_tries: HashMap<(String, u64), u32> = HashMap::new();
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
            // Another backend may manage the insults the last one gave no score for.
            originality_tries.clear();
            originality_pause_until = Instant::now();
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
            // 3. Nothing to rate: insults still without originality (older games, or rated by the local model).
            //    Not during a game: a catch-up call would hold up the rating of new messages.
            if !shared.lock().unwrap().in_game && Instant::now() >= originality_pause_until {
                let archive = Instant::now() >= next_archive_originality;
                let found = catch_up_originality(&shared, backend, &mut originality_tries, archive);
                if found.is_err() {
                    originality_pause_until = Instant::now() + Duration::from_secs(30);
                }
                if archive && found != Ok(true) {
                    next_archive_originality = Instant::now() + Duration::from_secs(120);
                }
            }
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

        let local = backend.is_local();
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
                        m.originality = v.originality;
                        m.originality_local = v.originality.is_some() && local;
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
