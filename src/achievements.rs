//! Fun badges, secret badges (easter eggs) and the level of the player's collection.
//!
//! The milestone badges (`badges.rs`) count up; these are one-off achievements found in
//! single games, streaks or odd moments. Secret ones are shown as "???" with a hint until
//! they are unlocked. Everything is computed from the game files, plus `extras.json` for
//! the few found outside of games (the Konami code on the statistics page, April 1).

use crate::store::{Game, Rating};
use chrono::{Datelike, TimeZone, Timelike};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Rarity {
    Common,
    Rare,
    Epic,
    Legendary,
}

impl Rarity {
    pub fn xp(self) -> u64 {
        match self {
            Rarity::Common => 50,
            Rarity::Rare => 100,
            Rarity::Epic => 200,
            Rarity::Legendary => 400,
        }
    }
}

#[derive(Serialize, Debug)]
pub struct Def {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    /// What it takes (shown once unlocked, or always for badges that are not secret).
    pub desc: &'static str,
    /// Riddle shown instead of the name and description while a secret badge is locked.
    pub hint: &'static str,
    pub secret: bool,
    pub rarity: Rarity,
}

const fn fun(id: &'static str, name: &'static str, icon: &'static str, desc: &'static str, rarity: Rarity) -> Def {
    Def { id, name, icon, desc, hint: "", secret: false, rarity }
}
const fn secret(id: &'static str, name: &'static str, icon: &'static str, desc: &'static str, hint: &'static str, rarity: Rarity) -> Def {
    Def { id, name, icon, desc, hint, secret: true, rarity }
}

use Rarity::*;

pub const DEFS: &[Def] = &[
    // In a single game.
    fun("good-sport", "Good Sport", "🤝", "3 or more \"gg\" or \"wp\" from others in one game", Common),
    fun("wholesome-lobby", "Wholesome Lobby", "🌸", "5 positive messages and nothing negative or toxic in one game", Rare),
    fun("silent-treatment", "Silent Treatment", "🤐", "A whole game in which nobody else typed a word", Rare),
    fun("punching-bag", "Punching Bag", "🥊", "5 toxic messages in one game", Rare),
    fun("main-character", "Main Character", "🎬", "3 different players were toxic in one game", Rare),
    fun("tilt-proof", "Tilt-Proof", "🧘", "Won a game with 3 or more toxic messages", Rare),
    fun("humbled", "Humbled", "🙃", "Lost a game in which an enemy said \"ez\"", Common),
    fun("jungle-diff", "It's Always the Jungler", "🌲", "Someone blamed the jungle", Common),
    fun("report-magnet", "Report Magnet", "📝", "3 calls to \"report\" in one game", Common),
    fun("ff-enthusiasts", "Surrender Enthusiasts", "🏳️", "3 calls to surrender in one game", Common),
    fun("chatroom", "Chatroom Simulator", "💬", "60 messages from others in one game", Rare),
    fun("ping-pong", "Ping Pong", "🏓", "40 automated pings in one game", Common),
    fun("tower-of-babel", "Tower of Babel", "🗼", "Insults in 3 languages in one game", Epic),
    fun("poet", "Poet Laureate", "📜", "Received an insult with an originality of 9 or 10", Epic),
    fun("marathon", "Marathon", "⏳", "A game that lasted 50 minutes or more", Rare),
    fun("speedrun", "Speedrun", "⚡", "A finished game shorter than 20 minutes", Common),
    fun("night-owl", "Night Owl", "🦉", "Started a game between midnight and 5 am", Common),
    fun("early-bird", "Early Bird", "🐦", "Started a game between 5 and 8 am", Common),
    fun("diff-checker", "Diff Checker", "📏", "3 messages about a \"diff\" or \"gap\" in one game", Common),
    fun("my-bad", "Apology Accepted", "🙏", "3 apologies (\"sorry\", \"mb\") in one game", Common),
    fun("polite-society", "Polite Society", "🎩", "5 messages with \"please\" or \"thanks\" in one game", Common),
    fun("laugh-track", "Laugh Track", "😂", "5 messages with a laugh (\"lol\", \"xd\", \"haha\") in one game", Common),
    fun("monologue", "Monologue", "🎤", "One player wrote 20 messages in one game", Rare),
    fun("jekyll-hyde", "Jekyll and Hyde", "🎭", "The same player was both positive and toxic in one game", Rare),
    fun("first-blood", "First Blood", "🩸", "The very first message of a game was toxic", Rare),
    fun("last-word", "The Last Word", "🚪", "The very last message of a game was toxic", Rare),
    fun("friendly-fire", "Friendly Fire", "🎯", "3 toxic messages from your own team in one game", Rare),
    fun("equal-opportunity", "Equal Opportunity", "⚖️", "Both teams were toxic in one game", Rare),
    // Across games.
    fun("just-one-more", "Just One More", "🎲", "5 games on one day", Rare),
    fun("redemption-arc", "Redemption Arc", "🌅", "Won after 3 or more losses in a row", Rare),
    fun("hot-streak", "On Fire", "🔥", "3 wins in a row", Rare),
    fun("losers-queue", "Loser's Queue", "💀", "3 losses in a row (it's not you, it's them)", Common),
    fun("zen-master", "Zen Master", "☯️", "3 clean games in a row", Epic),
    fun("one-trick", "One-Trick Pony", "🐴", "25 games with the same champion", Epic),
    fun("champion-ocean", "Champion Ocean", "🌊", "Games with 10 different champions", Rare),
    fun("collector", "Curator", "🖼️", "50 different insults in your collection", Epic),
    fun("pioneer", "Pioneer", "🧭", "Found a secret badge as one of the first 10 players worldwide (world leaderboard)", Legendary),
    // Secret.
    secret("nice", "Nice.", "😏", "A game that ended with exactly 69 messages", "A number some people find funny.", Rare),
    secret("leet", "1337", "🕶️", "1337 messages read in total", "Elite numbers.", Epic),
    secret("over-9000", "It's Over 9000!", "📈", "More than 9000 messages read in total", "What does the scouter say?", Legendary),
    secret("uno-reverse", "Uno Reverse", "🔄", "Someone answered with \"no u\"", "Return to sender.", Rare),
    secret("caps-lock", "Caps Lock Cruise Control", "📢", "A toxic message in capitals with 15 or more letters", "LOUD.", Rare),
    secret("novelist", "Novelist", "📚", "A negative message with 25 words or more", "Someone had a lot to say.", Rare),
    secret("broken-record", "Broken Record", "💿", "The same player sent the same text 3 times in one game", "...and again. And again.", Common),
    secret("groundhog-day", "Groundhog Day", "🦫", "The same insult in 3 different games", "Haven't I heard this before?", Epic),
    secret("fourth-wall", "Breaking the Fourth Wall", "🧱", "Someone in the chat called someone toxic", "They noticed.", Rare),
    secret("clown-fiesta", "Clown Fiesta", "🤡", "Someone called someone a clown", "Honk honk.", Common),
    secret("lobby-unanimous", "Lobby Unanimous", "🗳️", "5 different players were toxic in one game", "Everyone agreed on something.", Legendary),
    secret("midnight", "Midnight Gamer", "🌙", "A game that started on one day and ended on the next", "Started one day, ended another.", Rare),
    secret("unlucky", "Unlucky", "🐈‍⬛", "Played on a Friday the 13th", "Check the calendar.", Epic),
    secret("festive-flame", "Festive Flame", "🎄", "Insulted on Christmas or New Year", "Peace on earth? Not in this lobby.", Epic),
    secret("konami", "Up Up Down Down", "🎮", "Entered the Konami code on the statistics page", "A code older than League.", Epic),
    secret("april-fools", "Fooled", "🃏", "Opened the statistics on April 1", "Nothing is what it seems on one day a year.", Epic),
    secret("skill-issue", "Skill Issue", "🧩", "Someone diagnosed a \"skill issue\"", "The shortest diagnosis in gaming.", Common),
    secret("uninstall", "Disk Cleanup", "🗑️", "Someone told someone to uninstall", "Free up some space.", Common),
    secret("touch-grass", "Touch Grass", "🌱", "Someone recommended touching grass", "Nature is calling.", Rare),
    secret("yo-mama", "Family Business", "👵", "An insult that brought somebody's mother into it", "Leave the family out of this.", Rare),
    secret("riddler", "The Riddler", "❓", "A message of nothing but 3 or more question marks", "Many questions, no words.", Rare),
    secret("never-surrender", "Never Surrender", "🛡️", "Won a game with 3 or more calls to surrender", "They had already given up.", Rare),
    secret("dont-panic", "Don't Panic", "🐬", "A game that lasted exactly 42 minutes", "The answer to everything, in minutes.", Epic),
    secret("make-a-wish", "Make a Wish", "🌠", "Started a game at 11:11 or 22:22", "Look at the clock at the right moment.", Epic),
    secret("trick-or-treat", "Trick or Treat", "🎃", "Played on Halloween", "Boo.", Epic),
    secret("valentine", "Love Is in the Air", "💘", "A positive message on Valentine's Day", "Roses are red, minions are blue.", Epic),
    secret("pi-day", "Irrational", "🥧", "Played on March 14", "3.14159...", Epic),
    secret("leap-day", "Leap of Faith", "🐸", "Played on February 29", "Rarer than a good teammate.", Legendary),
];

pub fn def(id: &str) -> Option<&'static Def> {
    DEFS.iter().find(|d| d.id == id)
}

/// Unlocked achievements: id and the game it was first reached in (none for extras).
pub type Unlocked = BTreeMap<&'static str, Option<String>>;

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect()
}

fn has_word(text: &str, list: &[&str]) -> bool {
    words(text).iter().any(|w| list.contains(&w.as_str()))
}

/// Whether one of the phrases occurs as whole words, whatever the punctuation.
fn has_phrase(text: &str, list: &[&str]) -> bool {
    let t = format!(" {} ", words(text).join(" "));
    list.iter().any(|p| t.contains(&format!(" {p} ")))
}

// Rules about one message, used to unlock a badge and to show the chat line behind it.
const DIFF: &[&str] = &["diff", "gap"];
const SORRY: &[&str] = &["sorry", "sry", "mb", "my bad"];
const POLITE: &[&str] = &["please", "pls", "plz", "thanks", "thank you", "thx", "ty", "tysm"];
const SURRENDER: &[&str] = &["ff", "ff15", "surrender", "ffs15"];
const SKILL_ISSUE: &[&str] = &["skill issue", "skill issues"];
const UNINSTALL: &[&str] = &["uninstall", "uninstalling", "uninstalled", "deinstall"];
const GRASS: &[&str] = &["touch grass", "touch some grass", "touching grass"];
const MOTHER: &[&str] = &["mom", "moms", "mum", "mums", "mother", "mothers", "mama", "mamas", "mutter"];

fn laughs(text: &str) -> bool {
    words(text).iter().any(|w| {
        matches!(w.as_str(), "lol" | "lmao" | "lmfao" | "rofl")
            || (w.starts_with('x') && w.len() >= 2 && w[1..].chars().all(|c| c == 'd'))
            || (w.len() >= 4 && w.contains("haha") && w.chars().all(|c| c == 'h' || c == 'a'))
    })
}

fn only_question_marks(text: &str) -> bool {
    let t: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3 && t.iter().all(|&c| c == '?')
}

/// Older versions sometimes glued a system message onto a chat line: never count those as
/// long or loud messages.
fn system_text(text: &str) -> bool {
    let t = text.to_lowercase();
    ["filtered a message", "zero-tolerance", "is asking for assistance", "has been slain", "is on a rampage"].iter().any(|s| t.contains(s))
}

fn local(ms: i64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::Local.timestamp_millis_opt(ms).single()
}

fn finished(g: &Game) -> bool {
    g.end_ms.is_some() && matches!(g.result.as_deref(), Some("win") | Some("loss"))
}

/// Badges that one more message could take away again. They are only decided once the game is
/// over and every message is rated, and then stored in the game (`Game::earned`).
pub fn decided_at_end(g: &Game) -> Vec<&'static str> {
    let c = g.counts();
    if g.end_ms.is_none() || g.result.as_deref() == Some("cancelled") || c.pending > 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    if c.positive + c.negative + c.neutral == 69 {
        out.push("nice");
    }
    if c.positive >= 5 && c.negative == 0 && c.toxic == 0 {
        out.push("wholesome-lobby");
    }
    if g.messages.iter().rev().find(|m| !m.own && m.rating != Some(Rating::Ping)).is_some_and(|m| m.toxic) {
        out.push("last-word");
    }
    out
}

/// Stores newly decided badges in the game. Returns whether anything changed.
pub fn keep_earned(g: &mut Game) -> bool {
    let new: Vec<String> = decided_at_end(g).into_iter().filter(|id| !g.earned.iter().any(|e| e == id)).map(str::to_string).collect();
    g.earned.extend_from_slice(&new);
    !new.is_empty()
}

/// Everything unlocked so far. `extras` are the ids found outside of games.
pub fn unlocked(games: &[Game], extras: &BTreeSet<String>) -> Unlocked {
    let mut out = Unlocked::new();
    fn hit(id: &'static str, game: &Game, out: &mut Unlocked) {
        out.entry(id).or_insert_with(|| Some(game.id.clone()));
    }
    let (mut total, mut wins, mut losses, mut clean_run) = (0u64, 0u32, 0u32, 0u32);
    let mut champions: HashMap<String, u32> = HashMap::new();
    let mut insults: BTreeSet<String> = BTreeSet::new();
    let mut games_per_day: HashMap<chrono::NaiveDate, u32> = HashMap::new();
    let mut insult_games: HashMap<String, BTreeSet<String>> = HashMap::new();
    for g in games {
        if g.result.as_deref() == Some("cancelled") {
            continue;
        }
        let others: Vec<_> = g.messages.iter().filter(|m| !m.own).collect();
        let pings = others.iter().filter(|m| m.rating == Some(Rating::Ping)).count();
        let real: Vec<_> = others.iter().filter(|m| m.rating != Some(Rating::Ping)).collect();
        let toxic: Vec<_> = real.iter().filter(|m| m.toxic).collect();
        let toxic_senders: BTreeSet<_> = toxic.iter().map(|m| m.sender.as_str()).collect();
        let count_word = |list: &[&str]| real.iter().filter(|m| has_word(&m.text, list)).count();
        let win = g.result.as_deref() == Some("win");
        let loss = g.result.as_deref() == Some("loss");

        if count_word(&["gg", "wp", "ggwp", "ggs", "gj"]) >= 3 {
            hit("good-sport", g, &mut out);
        }
        let decided = decided_at_end(g);
        for id in ["nice", "wholesome-lobby", "last-word"] {
            if decided.contains(&id) || g.earned.iter().any(|e| e == id) {
                hit(id, g, &mut out);
            }
        }
        if finished(g) && real.is_empty() {
            hit("silent-treatment", g, &mut out);
        }
        if toxic.len() >= 5 {
            hit("punching-bag", g, &mut out);
        }
        if toxic_senders.len() >= 3 {
            hit("main-character", g, &mut out);
        }
        if toxic_senders.len() >= 5 {
            hit("lobby-unanimous", g, &mut out);
        }
        if win && toxic.len() >= 3 {
            hit("tilt-proof", g, &mut out);
        }
        if loss && real.iter().any(|m| m.team == "enemy" && has_word(&m.text, &["ez", "ezz", "ezpz"])) {
            hit("humbled", g, &mut out);
        }
        let jungle = ["jungle", "jungler", "jg", "jgl", "jngl", "jung"];
        if real.iter().any(|m| (m.toxic || m.rating == Some(Rating::Negative)) && has_word(&m.text, &jungle)) {
            hit("jungle-diff", g, &mut out);
        }
        if count_word(&["report", "reported", "reporting", "reprot", "reporrt"]) >= 3 {
            hit("report-magnet", g, &mut out);
        }
        if count_word(&["ff", "ff15", "surrender", "ffs15"]) >= 3 {
            hit("ff-enthusiasts", g, &mut out);
        }
        let count_phrase = |list: &[&str]| real.iter().filter(|m| has_phrase(&m.text, list)).count();
        if win && count_phrase(SURRENDER) >= 3 {
            hit("never-surrender", g, &mut out);
        }
        if count_phrase(DIFF) >= 3 {
            hit("diff-checker", g, &mut out);
        }
        if count_phrase(SORRY) >= 3 {
            hit("my-bad", g, &mut out);
        }
        if count_phrase(POLITE) >= 5 {
            hit("polite-society", g, &mut out);
        }
        if real.iter().filter(|m| laughs(&m.text)).count() >= 5 {
            hit("laugh-track", g, &mut out);
        }
        let mut per_sender: HashMap<&str, u32> = HashMap::new();
        for m in real.iter().filter(|m| !m.sender.is_empty()) {
            *per_sender.entry(m.sender.as_str()).or_default() += 1;
        }
        if per_sender.values().any(|&n| n >= 20) {
            hit("monologue", g, &mut out);
        }
        if real.iter().any(|m| m.rating == Some(Rating::Positive) && !m.sender.is_empty() && toxic_senders.contains(m.sender.as_str())) {
            hit("jekyll-hyde", g, &mut out);
        }
        if real.first().is_some_and(|m| m.toxic) {
            hit("first-blood", g, &mut out);
        }
        let from_team = |team: &str| toxic.iter().filter(|m| m.team == team).count();
        if from_team("ally") >= 3 {
            hit("friendly-fire", g, &mut out);
        }
        if from_team("ally") > 0 && from_team("enemy") > 0 {
            hit("equal-opportunity", g, &mut out);
        }
        if count_phrase(SKILL_ISSUE) > 0 {
            hit("skill-issue", g, &mut out);
        }
        if count_phrase(UNINSTALL) > 0 {
            hit("uninstall", g, &mut out);
        }
        if count_phrase(GRASS) > 0 {
            hit("touch-grass", g, &mut out);
        }
        if toxic.iter().any(|m| has_phrase(&m.text, MOTHER)) {
            hit("yo-mama", g, &mut out);
        }
        if real.iter().any(|m| only_question_marks(&m.text)) {
            hit("riddler", g, &mut out);
        }
        if real.len() >= 60 {
            hit("chatroom", g, &mut out);
        }
        if pings >= 40 {
            hit("ping-pong", g, &mut out);
        }
        let languages: BTreeSet<_> = g.messages.iter().filter_map(|m| m.insult_language()).collect();
        if languages.len() >= 3 {
            hit("tower-of-babel", g, &mut out);
        }
        if toxic.iter().any(|m| m.originality.unwrap_or(0) >= 9 && !m.originality_local) {
            hit("poet", g, &mut out);
        }
        if let (Some(start), Some(end)) = (local(g.start_ms), g.end_ms.and_then(local)) {
            let minutes = (end - start).num_minutes();
            if finished(g) && minutes >= 50 {
                hit("marathon", g, &mut out);
            }
            if finished(g) && (8..20).contains(&minutes) {
                hit("speedrun", g, &mut out);
            }
            if finished(g) && minutes == 42 {
                hit("dont-panic", g, &mut out);
            }
            if end.date_naive() != start.date_naive() {
                hit("midnight", g, &mut out);
            }
        }
        if let Some(start) = local(g.start_ms) {
            match start.hour() {
                0..=4 => hit("night-owl", g, &mut out),
                5..=7 => hit("early-bird", g, &mut out),
                _ => {}
            }
            if start.day() == 13 && start.weekday() == chrono::Weekday::Fri {
                hit("unlucky", g, &mut out);
            }
            if matches!((start.hour(), start.minute()), (11, 11) | (22, 22)) {
                hit("make-a-wish", g, &mut out);
            }
            match (start.month(), start.day()) {
                (10, 31) => hit("trick-or-treat", g, &mut out),
                (3, 14) => hit("pi-day", g, &mut out),
                (2, 29) => hit("leap-day", g, &mut out),
                (2, 14) if real.iter().any(|m| m.rating == Some(Rating::Positive)) => hit("valentine", g, &mut out),
                _ => {}
            }
            if finished(g) {
                let today = games_per_day.entry(start.date_naive()).or_default();
                *today += 1;
                if *today >= 5 {
                    hit("just-one-more", g, &mut out);
                }
            }
            let festive = matches!((start.month(), start.day()), (12, 24..=26) | (12, 31) | (1, 1));
            if festive && !toxic.is_empty() {
                hit("festive-flame", g, &mut out);
            }
        }
        if real.iter().any(|m| {
            let t = format!(" {} ", words(&m.text).join(" "));
            t.contains(" no u ") || t.contains(" uno reverse ") || t.contains(" no you ")
        }) {
            hit("uno-reverse", g, &mut out);
        }
        if toxic.iter().any(|m| {
            let letters: Vec<char> = m.text.chars().filter(|c| c.is_alphabetic()).collect();
            letters.len() >= 15 && letters.iter().all(|c| !c.is_lowercase()) && !system_text(&m.text)
        }) {
            hit("caps-lock", g, &mut out);
        }
        if real.iter().any(|m| (m.toxic || m.rating == Some(Rating::Negative)) && words(&m.text).len() >= 25 && !system_text(&m.text)) {
            hit("novelist", g, &mut out);
        }
        let mut repeats: HashMap<(&str, String), u32> = HashMap::new();
        for m in &real {
            let key = words(&m.text).join(" ");
            if !key.is_empty() {
                *repeats.entry((m.sender.as_str(), key)).or_default() += 1;
            }
        }
        if repeats.values().any(|&n| n >= 3) {
            hit("broken-record", g, &mut out);
        }
        if real.iter().any(|m| has_word(&m.text, &["toxic", "toxicity"])) {
            hit("fourth-wall", g, &mut out);
        }
        if real.iter().any(|m| has_word(&m.text, &["clown", "clowns", "clownery"])) {
            hit("clown-fiesta", g, &mut out);
        }

        // Across games.
        total += real.len() as u64;
        if total >= 1337 {
            hit("leet", g, &mut out);
        }
        if total > 9000 {
            hit("over-9000", g, &mut out);
        }
        for m in &toxic {
            if m.text == crate::store::FILTERED_TEXT {
                continue;
            }
            let key = words(&m.text).join(" ");
            if key.is_empty() {
                continue;
            }
            insults.insert(key.clone());
            insult_games.entry(key).or_default().insert(g.id.clone());
        }
        if insults.len() >= 50 {
            hit("collector", g, &mut out);
        }
        if insult_games.values().any(|s| s.len() >= 3) {
            hit("groundhog-day", g, &mut out);
        }
        if !g.champion.is_empty() {
            *champions.entry(g.champion.clone()).or_default() += 1;
            if champions.values().any(|&n| n >= 25) {
                hit("one-trick", g, &mut out);
            }
            if champions.len() >= 10 {
                hit("champion-ocean", g, &mut out);
            }
        }
        if finished(g) {
            if win && losses >= 3 {
                hit("redemption-arc", g, &mut out);
            }
            (wins, losses) = if win { (wins + 1, 0) } else { (0, losses + 1) };
            if wins >= 3 {
                hit("hot-streak", g, &mut out);
            }
            if losses >= 3 {
                hit("losers-queue", g, &mut out);
            }
            let c = g.counts();
            let clean = c.toxic == 0 && c.pending == 0 && c.positive + c.negative + c.neutral > 0;
            clean_run = if clean { clean_run + 1 } else { 0 };
            if clean_run >= 3 {
                hit("zen-master", g, &mut out);
            }
        }
    }
    for id in extras {
        if let Some(d) = DEFS.iter().find(|d| d.id == id.as_str() && EXTRAS.contains(&d.id)) {
            out.entry(d.id).or_insert(None);
        }
    }
    out
}

/// The chat line behind a fun badge, for the reveal ("unlocked by: ..."): the message that
/// fulfilled the rule in the game it was first reached in. None for badges that are not about
/// one message (streaks, times, counts).
pub fn trigger(id: &str, games: &[Game], unlocked: &Unlocked) -> Option<String> {
    let game_id = unlocked.get(id)?.as_ref()?;
    let g = games.iter().find(|g| &g.id == game_id)?;
    let real: Vec<_> = g.messages.iter().filter(|m| !m.own && m.rating != Some(Rating::Ping)).collect();
    let negative = |m: &&&crate::store::Message| m.toxic || m.rating == Some(Rating::Negative);
    let loud = |m: &&&crate::store::Message| {
        let letters: Vec<char> = m.text.chars().filter(|c| c.is_alphabetic()).collect();
        m.toxic && letters.len() >= 15 && letters.iter().all(|c| !c.is_lowercase()) && !system_text(&m.text)
    };
    let found = match id {
        "good-sport" => real.iter().find(|m| has_word(&m.text, &["gg", "wp", "ggwp", "ggs", "gj"])),
        "humbled" => real.iter().find(|m| m.team == "enemy" && has_word(&m.text, &["ez", "ezz", "ezpz"])),
        "jungle-diff" => real.iter().find(|m| negative(m) && has_word(&m.text, &["jungle", "jungler", "jg", "jgl", "jngl", "jung"])),
        "report-magnet" => real.iter().find(|m| has_word(&m.text, &["report", "reported", "reporting", "reprot", "reporrt"])),
        "ff-enthusiasts" => real.iter().find(|m| has_word(&m.text, &["ff", "ff15", "surrender", "ffs15"])),
        "uno-reverse" => real.iter().find(|m| {
            let t = format!(" {} ", words(&m.text).join(" "));
            t.contains(" no u ") || t.contains(" uno reverse ") || t.contains(" no you ")
        }),
        "caps-lock" => real.iter().find(loud),
        "novelist" => real.iter().find(|m| negative(m) && words(&m.text).len() >= 25 && !system_text(&m.text)),
        "fourth-wall" => real.iter().find(|m| has_word(&m.text, &["toxic", "toxicity"])),
        "clown-fiesta" => real.iter().find(|m| has_word(&m.text, &["clown", "clowns", "clownery"])),
        "tower-of-babel" => real.iter().find(|m| m.toxic && m.translation.is_some()),
        "broken-record" => {
            let mut seen: HashMap<(&str, String), u32> = HashMap::new();
            real.iter().find(|m| {
                let n = seen.entry((m.sender.as_str(), words(&m.text).join(" "))).or_default();
                *n += 1;
                *n >= 3
            })
        }
        "diff-checker" => real.iter().find(|m| has_phrase(&m.text, DIFF)),
        "my-bad" => real.iter().find(|m| has_phrase(&m.text, SORRY)),
        "polite-society" => real.iter().find(|m| has_phrase(&m.text, POLITE)),
        "laugh-track" => real.iter().find(|m| laughs(&m.text)),
        "never-surrender" => real.iter().find(|m| has_phrase(&m.text, SURRENDER)),
        "skill-issue" => real.iter().find(|m| has_phrase(&m.text, SKILL_ISSUE)),
        "uninstall" => real.iter().find(|m| has_phrase(&m.text, UNINSTALL)),
        "touch-grass" => real.iter().find(|m| has_phrase(&m.text, GRASS)),
        "yo-mama" => real.iter().find(|m| m.toxic && has_phrase(&m.text, MOTHER)),
        "riddler" => real.iter().find(|m| only_question_marks(&m.text)),
        "valentine" => real.iter().find(|m| m.rating == Some(Rating::Positive)),
        "first-blood" => real.first(),
        "last-word" => real.last(),
        // The most original insult of the game.
        "friendly-fire" => real
            .iter()
            .filter(|m| m.toxic && m.team == "ally" && m.text != crate::store::FILTERED_TEXT)
            .max_by_key(|m| (m.originality.unwrap_or(0), m.time_ms)),
        "equal-opportunity" | "poet" | "punching-bag" | "main-character" | "lobby-unanimous" | "tilt-proof" | "festive-flame" => real
            .iter()
            .filter(|m| m.toxic && m.text != crate::store::FILTERED_TEXT)
            .max_by_key(|m| (m.originality.unwrap_or(0), m.time_ms)),
        _ => None,
    }?;
    let text: String = found.text.chars().take(160).collect();
    Some(match &found.translation {
        Some(t) if t != &found.text => format!("{text} (EN: {})", t.chars().take(160).collect::<String>()),
        _ => text,
    })
}

// ---- Sets ----

/// A group of fun badges. Completing it gives a title, a frame for the story cards and XP.
#[derive(Serialize, Debug)]
pub struct Set {
    pub id: &'static str,
    /// Also the title the set unlocks.
    pub name: &'static str,
    pub desc: &'static str,
    /// Color of the frame on the story cards.
    pub color: &'static str,
    pub members: &'static [&'static str],
}

pub const SET_XP: u64 = 300;

pub const SETS: &[Set] = &[
    Set { id: "chat", name: "Chat Connoisseur", desc: "All the classic chat moments", color: "#45d6e6",
        members: &["good-sport", "jungle-diff", "report-magnet", "ff-enthusiasts", "chatroom", "ping-pong"] },
    Set { id: "survivor", name: "Tilt Survivor", desc: "Took every hit the lobby had", color: "#ff4d5e",
        members: &["punching-bag", "main-character", "humbled", "tilt-proof", "losers-queue"] },
    Set { id: "clock", name: "Around the Clock", desc: "Played at every hour and for every length", color: "#d1ad36",
        members: &["night-owl", "early-bird", "marathon", "speedrun", "midnight"] },
    Set { id: "zen", name: "Inner Peace", desc: "Calm lobbies and calm wins", color: "#7ef84b",
        members: &["wholesome-lobby", "silent-treatment", "zen-master", "hot-streak"] },
    Set { id: "scholar", name: "World Scholar", desc: "Languages, poetry and a big collection", color: "#b98cff",
        members: &["tower-of-babel", "poet", "collector", "champion-ocean", "one-trick"] },
    Set { id: "detective", name: "Secret Detective", desc: "Found the chat's little secrets", color: "#ffb347",
        members: &["nice", "uno-reverse", "caps-lock", "clown-fiesta", "fourth-wall", "broken-record"] },
    Set { id: "smalltalk", name: "Small Talker", desc: "Manners, laughs and mood swings", color: "#ff8ad1",
        members: &["my-bad", "polite-society", "laugh-track", "diff-checker", "monologue", "jekyll-hyde"] },
];

pub fn completed_sets(unlocked: &Unlocked) -> Vec<&'static Set> {
    SETS.iter().filter(|s| s.members.iter().all(|m| unlocked.contains_key(m))).collect()
}

// ---- Titles ----

/// A title the player can show on the statistics page and the story cards.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Title {
    pub name: &'static str,
    /// Where it comes from, e.g. "Level 12" or "Set".
    pub source: String,
    /// Frame color on the story cards (set titles only).
    pub frame: Option<&'static str>,
}

/// All titles unlocked so far: level titles reached, completed sets, Pioneer.
pub fn titles(level: u64, unlocked: &Unlocked) -> Vec<Title> {
    let mut out: Vec<Title> =
        TITLES.iter().filter(|(l, _)| level >= *l).map(|(l, t)| Title { name: t, source: format!("Level {l}"), frame: None }).collect();
    out.extend(completed_sets(unlocked).into_iter().map(|s| Title { name: s.name, source: "Set".into(), frame: Some(s.color) }));
    if unlocked.contains_key("pioneer") {
        out.push(Title { name: "Pioneer", source: "Found a secret first".into(), frame: Some("#ffb347") });
    }
    out
}

fn profile_path() -> std::path::PathBuf {
    crate::config::data_dir().join("profile.json")
}

/// The chosen title, if it is still unlocked; otherwise the title of the current level.
pub fn chosen_title(level: u64, unlocked: &Unlocked) -> Title {
    let chosen: Option<String> = std::fs::read_to_string(profile_path())
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["title"].as_str().map(str::to_string));
    let all = titles(level, unlocked);
    chosen
        .and_then(|c| all.iter().find(|t| t.name == c).cloned())
        .unwrap_or(Title { name: title(level), source: format!("Level {level}"), frame: None })
}

/// Saves the chosen title (empty: follow the level). Only unlocked titles are accepted.
pub fn choose_title(name: &str, level: u64, unlocked: &Unlocked) -> bool {
    if !name.is_empty() && !titles(level, unlocked).iter().any(|t| t.name == name) {
        return false;
    }
    std::fs::write(profile_path(), serde_json::json!({ "title": name }).to_string()).is_ok()
}

// ---- Level ----

#[derive(Serialize, Debug, PartialEq)]
pub struct Level {
    pub level: u64,
    pub title: &'static str,
    /// Total experience.
    pub xp: u64,
    /// Experience within the current level and needed for the next one.
    pub into: u64,
    pub needed: u64,
    /// Where the experience came from: (label, points).
    pub sources: Vec<(&'static str, u64)>,
}

/// Experience for a level up from `level` to `level + 1`.
pub fn step(level: u64) -> u64 {
    200 + 100 * (level - 1)
}

pub const TITLES: &[(u64, &str)] = &[
    (1, "Fresh Summoner"),
    (3, "Chat Lurker"),
    (5, "Salt Collector"),
    (8, "Flame Spotter"),
    (12, "Tilt Analyst"),
    (16, "Salt Sommelier"),
    (20, "Toxicity Professor"),
    (25, "Keeper of the Chat"),
    (30, "Grand Archivist of Flame"),
    (40, "Unbothered Legend"),
    (50, "Chat Deity"),
];

pub fn title(level: u64) -> &'static str {
    TITLES.iter().rev().find(|(l, _)| level >= *l).map(|(_, t)| *t).unwrap_or("Fresh Summoner")
}

pub fn level(games: &[Game], unlocked: &Unlocked) -> Level {
    let p = crate::badges::progress(games);
    let tiers = crate::badges::unlocked_count(&p) as u64;
    let fun: u64 = unlocked.keys().filter_map(|id| def(id)).map(|d| d.rarity.xp()).sum();
    let mut sources = vec![
        ("Games tracked", p.games * 20),
        ("Clean games", p.clean * 20),
        ("Positive messages", p.positive * 2),
        ("Insults collected", p.insults * 3),
        ("Milestone badges", tiers * 100),
        ("Fun and secret badges", fun),
    ];
    let sets = completed_sets(unlocked).len() as u64;
    if sets > 0 {
        sources.push(("Completed sets", sets * SET_XP));
    }
    let xp: u64 = sources.iter().map(|(_, v)| v).sum();
    let (mut level, mut rest) = (1, xp);
    while rest >= step(level) {
        rest -= step(level);
        level += 1;
    }
    Level { level, title: title(level), xp, into: rest, needed: step(level), sources }
}

// ---- Extras (found outside of games) ----

fn extras_path() -> std::path::PathBuf {
    crate::config::data_dir().join("extras.json")
}

pub fn load_extras() -> BTreeSet<String> {
    std::fs::read_to_string(extras_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Achievements found outside of games: on the statistics page, or through the world leaderboard.
const EXTRAS: &[&str] = &["konami", "april-fools", "pioneer"];

/// Records the Pioneer badge (a secret found among the first players worldwide).
pub fn grant_pioneer() {
    let mut set = load_extras();
    if set.insert("pioneer".to_string()) {
        let _ = std::fs::write(extras_path(), serde_json::to_string(&set).unwrap_or_default());
    }
}

/// Records a secret found on the statistics page. Only the known ones are accepted.
pub fn add_extra(id: &str) -> bool {
    if !matches!(id, "konami" | "april-fools") {
        return false;
    }
    if id == "april-fools" {
        let today = chrono::Local::now();
        if (today.month(), today.day()) != (4, 1) {
            return false;
        }
    }
    let mut set = load_extras();
    if set.insert(id.to_string()) {
        let _ = std::fs::write(extras_path(), serde_json::to_string(&set).unwrap_or_default());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Message;

    fn msg(sender: &str, text: &str, rating: Rating, toxic: bool) -> Message {
        let mut g = Game::new("lol");
        g.add(String::new(), 0, "ingame", sender.into(), text.into(), false);
        let mut m = g.messages.pop().unwrap();
        m.rating = Some(rating);
        m.toxic = toxic;
        m
    }

    fn game(id: &str, start: i64, minutes: i64, result: &str, messages: Vec<Message>) -> Game {
        let mut g = Game::new("lol");
        g.id = id.into();
        g.start_ms = start;
        g.end_ms = Some(start + minutes * 60_000);
        g.result = Some(result.into());
        g.champion = "Shaco".into();
        g.messages = messages;
        g
    }

    /// Tuesday 2026-12-15, 12:00 local time: no special day or hour.
    fn noon() -> i64 {
        chrono::Local.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap().timestamp_millis()
    }

    #[test]
    fn single_game_badges() {
        let msgs = vec![
            msg("A (Zed)", "jungle diff", Rating::Negative, false),
            msg("B (Lux)", "no u", Rating::Neutral, false),
            msg("C (Ahri)", "YOU ARE ALL TERRIBLE PLAYERS", Rating::Negative, true),
            msg("A (Zed)", "report shaco", Rating::Negative, false),
            msg("A (Zed)", "report shaco", Rating::Negative, false),
            msg("A (Zed)", "report shaco", Rating::Negative, false),
            msg("D (Jinx)", "what a clown", Rating::Negative, true),
            msg("E (Vi)", "idiot", Rating::Negative, true),
        ];
        let games = [game("g1", noon(), 30, "win", msgs)];
        let u = unlocked(&games, &BTreeSet::new());
        for id in ["jungle-diff", "uno-reverse", "caps-lock", "report-magnet", "broken-record", "clown-fiesta", "main-character", "tilt-proof"] {
            assert_eq!(u.get(id), Some(&Some("g1".to_string())), "{id}");
        }
        // The chat line behind a badge, for the reveal.
        assert_eq!(trigger("uno-reverse", &games, &u).as_deref(), Some("no u"));
        assert_eq!(trigger("caps-lock", &games, &u).as_deref(), Some("YOU ARE ALL TERRIBLE PLAYERS"));
        assert_eq!(trigger("broken-record", &games, &u).as_deref(), Some("report shaco"));
        assert_eq!(trigger("jungle-diff", &games, &u).as_deref(), Some("jungle diff"));
        assert_eq!(trigger("marathon", &games, &u), None);
        for id in ["punching-bag", "lobby-unanimous", "wholesome-lobby", "marathon", "speedrun", "konami"] {
            assert!(!u.contains_key(id), "{id}");
        }
    }

    #[test]
    fn decided_after_the_game_and_kept() {
        let msgs = |n: usize| (0..n).map(|i| msg("A (Zed)", &format!("hi {i}"), Rating::Positive, false)).collect::<Vec<_>>();
        let has = |g: &Game, id: &str| unlocked(std::slice::from_ref(g), &BTreeSet::new()).contains_key(id);
        let mut g = game("g1", noon(), 30, "win", msgs(69));
        // Still running: not decided yet.
        let end = g.end_ms.take();
        assert!(!keep_earned(&mut g) && !has(&g, "nice") && !has(&g, "wholesome-lobby"));
        // Over, but one message is not rated yet (it could be a ping or an insult).
        g.end_ms = end;
        g.messages[0].rating = None;
        assert!(!keep_earned(&mut g) && !has(&g, "nice") && !has(&g, "wholesome-lobby"));
        g.messages[0].rating = Some(Rating::Positive);
        assert!(has(&g, "nice") && has(&g, "wholesome-lobby"));
        assert!(keep_earned(&mut g) && !keep_earned(&mut g));
        // Stays after a correction and after saving and loading.
        g.messages[0].rating = Some(Rating::Ping);
        g.messages[1].rating = Some(Rating::Negative);
        let g: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
        assert!(has(&g, "nice") && has(&g, "wholesome-lobby"));
        // A game that went on to 70 messages does not count.
        assert!(!has(&game("g2", noon(), 30, "win", msgs(70)), "nice"));
    }

    #[test]
    fn chat_moment_badges() {
        let team = |mut m: Message, t: &str| {
            m.team = t.into();
            m
        };
        let neutral = |s: &str, t: &str| msg(s, t, Rating::Neutral, false);
        let mut msgs = vec![
            team(msg("A (Zed)", "uninstall pls", Rating::Negative, true), "ally"),
            team(msg("A (Zed)", "Skill-issue, touch some grass", Rating::Negative, true), "ally"),
            team(msg("B (Lux)", "your mom plays better", Rating::Negative, true), "enemy"),
            msg("A (Zed)", "nice one, ty", Rating::Positive, false),
            neutral("B (Lux)", "? ??"),
        ];
        for t in ["mid gap", "top diff", "jg diff", "mb", "my bad", "sry", "ff", "ff15", "ff pls", "ty", "thank you", "xD", "xdd", "LOL", "hahaha", "lmao"] {
            msgs.push(neutral("C (Ahri)", t));
        }
        msgs.extend((0..4).map(|i| neutral("C (Ahri)", &format!("word {i}"))));
        msgs.push(team(msg("D (Vi)", "bye idiots", Rating::Negative, true), "ally"));
        let games = [game("g1", noon(), 42, "win", msgs)];
        let u = unlocked(&games, &BTreeSet::new());
        for id in [
            "diff-checker", "my-bad", "polite-society", "laugh-track", "monologue", "jekyll-hyde", "first-blood", "last-word", "friendly-fire",
            "equal-opportunity", "skill-issue", "uninstall", "touch-grass", "yo-mama", "riddler", "never-surrender", "dont-panic",
        ] {
            assert!(u.contains_key(id), "{id}");
        }
        assert_eq!(trigger("riddler", &games, &u).as_deref(), Some("? ??"));
        assert_eq!(trigger("last-word", &games, &u).as_deref(), Some("bye idiots"));
        assert_eq!(trigger("yo-mama", &games, &u).as_deref(), Some("your mom plays better"));
        // Near misses.
        let near = vec![neutral("A (Zed)", "moment"), neutral("A (Zed)", "??"), neutral("A (Zed)", "x"), neutral("A (Zed)", "my mom calls"), neutral("A (Zed)", "ha")];
        let u = unlocked(&[game("g1", noon(), 43, "loss", near)], &BTreeSet::new());
        assert!(u.is_empty(), "{u:?}");
    }

    #[test]
    fn calendar_and_streak_badges() {
        let at = |mo, d, h, mi| chrono::Local.with_ymd_and_hms(2028, mo, d, h, mi, 0).unwrap().timestamp_millis();
        let one = |start| {
            let g = game("g1", start, 30, "win", vec![msg("A (Zed)", "nice", Rating::Positive, false)]);
            unlocked(&[g], &BTreeSet::new()).into_keys().collect::<Vec<_>>()
        };
        assert_eq!(one(at(10, 31, 12, 0)), ["trick-or-treat"]);
        assert_eq!(one(at(3, 14, 12, 0)), ["pi-day"]);
        assert_eq!(one(at(2, 29, 12, 0)), ["leap-day"]);
        assert_eq!(one(at(2, 14, 12, 0)), ["valentine"]);
        assert_eq!(one(at(6, 7, 22, 22)), ["make-a-wish"]);
        assert!(one(at(6, 7, 22, 23)).is_empty());
        // Three losses, a win, one more game: all on one day.
        let games: Vec<Game> = ["loss", "loss", "loss", "win", "loss"]
            .iter()
            .enumerate()
            .map(|(i, r)| game(&format!("g{i}"), noon() + i as i64 * 3_600_000, 30, r, vec![]))
            .collect();
        let u = unlocked(&games, &BTreeSet::new());
        assert_eq!(u.get("redemption-arc"), Some(&Some("g3".to_string())));
        assert_eq!(u.get("just-one-more"), Some(&Some("g4".to_string())));
        assert!(!unlocked(&games[..3], &BTreeSet::new()).contains_key("redemption-arc"));
    }

    #[test]
    fn streaks_and_extras() {
        let gg = || vec![msg("A (Zed)", "gg wp", Rating::Positive, false)];
        let games: Vec<Game> = (0..3).map(|i| game(&format!("g{i}"), noon() + i * 3_600_000, 25, "loss", gg())).collect();
        let mut extras = BTreeSet::new();
        extras.insert("konami".to_string());
        extras.insert("made-up".to_string());
        let u = unlocked(&games, &extras);
        assert_eq!(u.get("losers-queue"), Some(&Some("g2".to_string())));
        assert_eq!(u.get("zen-master"), Some(&Some("g2".to_string())));
        assert_eq!(u.get("konami"), Some(&None));
        assert!(!u.contains_key("made-up") && !u.contains_key("hot-streak"));
    }

    #[test]
    fn levels() {
        assert_eq!((step(1), step(2), step(10)), (200, 300, 1100));
        assert_eq!(title(1), "Fresh Summoner");
        assert_eq!(title(9), "Flame Spotter");
        assert_eq!(title(99), "Chat Deity");
        let lv = level(&[], &Unlocked::new());
        assert_eq!((lv.level, lv.xp, lv.into, lv.needed), (1, 0, 0, 200));
        // One finished clean game with one positive message: 20 + 20 + 2 XP, plus the badges
        // "1 game tracked" and "1 clean game" (200) and Zen Master is not reached yet.
        let g = game("g1", noon(), 25, "win", vec![msg("A (Zed)", "nice", Rating::Positive, false)]);
        let u = unlocked(std::slice::from_ref(&g), &BTreeSet::new());
        let lv = level(&[g], &u);
        assert_eq!(lv.xp, 242);
        assert_eq!((lv.level, lv.into, lv.needed), (2, 42, 300));
    }

    #[test]
    fn ids_unique_and_secrets_have_hints() {
        let ids: BTreeSet<_> = DEFS.iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), DEFS.len());
        assert!(DEFS.iter().filter(|d| d.secret).all(|d| !d.hint.is_empty()));
        assert!(!add_extra("anything"));
        assert!(!add_extra("pioneer"), "Pioneer only through the world leaderboard");
    }

    #[test]
    fn sets_and_titles() {
        let ids: BTreeSet<_> = SETS.iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), SETS.len());
        for s in SETS {
            assert!(s.members.iter().all(|m| def(m).is_some()), "{}", s.id);
        }
        let mut u = Unlocked::new();
        for m in SETS[3].members {
            u.insert(m, None);
        }
        assert_eq!(completed_sets(&u).iter().map(|s| s.id).collect::<Vec<_>>(), ["zen"]);
        let t = titles(5, &u);
        assert_eq!(t.iter().map(|t| t.name).collect::<Vec<_>>(), ["Fresh Summoner", "Chat Lurker", "Salt Collector", "Inner Peace"]);
        assert_eq!(t[3].frame, Some("#7ef84b"));
        u.insert("pioneer", None);
        assert!(titles(1, &u).iter().any(|t| t.name == "Pioneer"));
        // A completed set adds its XP.
        let lv = level(&[], &u);
        assert!(lv.sources.contains(&("Completed sets", SET_XP)));
    }
}
