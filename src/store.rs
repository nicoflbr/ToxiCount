//! Games, messages and their storage as JSON files.
//!
//! Each game is stored in `games\<start>.json`. These files are the only source for
//! the statistics; the statistics page reads them again on every request. Files with
//! the old German field names are still read (aliases) and written in English.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    #[serde(alias = "positiv")]
    Positive,
    #[serde(alias = "negativ")]
    Negative,
    Neutral,
    /// Automated alt-click ping (spell, item, cooldown or status), not typed by a person.
    /// Kept so the OCR recognizes the line again, but not counted anywhere.
    Ping,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    /// Unique id within the game.
    pub uid: u64,
    /// Key for recognizing a message again (client id or normalized OCR text).
    #[serde(alias = "schluessel")]
    pub key: String,
    #[serde(alias = "zeit_ms")]
    pub time_ms: i64,
    /// "champselect", "ingame" or "postgame".
    #[serde(alias = "quelle")]
    pub source: String,
    #[serde(alias = "absender")]
    pub sender: String,
    pub text: String,
    #[serde(default, alias = "eigene")]
    pub own: bool,
    #[serde(alias = "bewertung")]
    pub rating: Option<Rating>,
    #[serde(default, alias = "toxisch")]
    pub toxic: bool,
    /// English translation of insults in other languages.
    #[serde(default, alias = "uebersetzung", skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    /// Language of a toxic message as ISO 639-1 code ("en", "de", "sv").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// How original an insult or taunt is, 1 (standard like "noob") to 10 (creative, witty), for
    /// toxic and negative messages. 0: no insult or jab (a complaint, an ally giving us away in all
    /// chat), left out of the originality lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub originality: Option<u8>,
    /// The originality comes from the local model (less reliable); Claude rates it again when it can.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub originality_local: bool,
    /// Set when the player corrected the rating on the statistics page: what the model said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected: Option<Original>,
    /// Chat channel if read: "all" (enemies can read it too) or "team".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub channel: String,
    /// "ally" or "enemy" when the game told the teams, empty if unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub team: String,
}

/// The model's rating before a manual correction.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Original {
    pub rating: Option<Rating>,
    pub toxic: bool,
}

/// Text of a message the game hid and reported as zero-tolerance language: counted as toxic,
/// but there is no text to score or translate.
pub const FILTERED_TEXT: &str = "[message hidden by the game: zero-tolerance language]";

impl Message {
    /// Language of an insult from another player, for the languages badge. Older ratings
    /// have no language: without a translation they were English, otherwise unknown.
    pub fn insult_language(&self) -> Option<String> {
        if !self.toxic || self.own || self.rating == Some(Rating::Ping) || self.text == FILTERED_TEXT {
            return None;
        }
        match (&self.lang, &self.translation) {
            (Some(l), _) => Some(l.clone()),
            (None, None) => Some("en".into()),
            (None, Some(_)) => None,
        }
    }

    /// An insult from another player that still needs an originality rating: none yet, or
    /// only one from the local model while Claude (`by_claude`) is available. Negative messages
    /// that are not toxic may be a witty taunt: only Claude checks those, the local model is not
    /// trained for it.
    pub fn needs_originality(&self, by_claude: bool) -> bool {
        let Some(rating) = self.rating else { return false };
        !self.own
            && rating != Rating::Ping
            && (self.toxic || (by_claude && rating == Rating::Negative))
            && (self.originality.is_none() || (self.originality_local && by_claude))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    /// File name without extension, e.g. "2026-12-12_20-15-03".
    pub id: String,
    /// Game adapter id ("lol"). Games from before adapters existed are League games.
    #[serde(default = "default_game")]
    pub game: String,
    pub start_ms: i64,
    #[serde(alias = "ende_ms")]
    pub end_ms: Option<i64>,
    /// "win", "loss", "cancelled" or null (unknown / running).
    #[serde(alias = "ergebnis")]
    pub result: Option<String>,
    #[serde(default)]
    pub champion: String,
    #[serde(default, alias = "spiel_id")]
    pub game_id: i64,
    #[serde(default, alias = "naechste_uid")]
    pub next_uid: u64,
    #[serde(alias = "nachrichten")]
    pub messages: Vec<Message>,
    /// Badges decided when the game was over (see `achievements::decided_at_end`). Kept, so a
    /// later correction does not take them away again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earned: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Counts {
    pub positive: u32,
    pub negative: u32,
    pub neutral: u32,
    pub toxic: u32,
    pub pending: u32,
}

fn default_game() -> String {
    "lol".into()
}

impl Game {
    pub fn new(game: &str) -> Game {
        let now = chrono::Local::now();
        Game {
            id: now.format("%Y-%m-%d_%H-%M-%S").to_string(),
            game: game.into(),
            start_ms: now.timestamp_millis(),
            end_ms: None,
            result: None,
            champion: String::new(),
            game_id: 0,
            next_uid: 0,
            messages: Vec::new(),
            earned: Vec::new(),
        }
    }

    pub fn add(&mut self, key: String, time_ms: i64, source: &str, sender: String, text: String, own: bool) {
        let uid = self.next_uid;
        self.next_uid += 1;
        self.messages.push(Message {
            uid,
            key,
            time_ms,
            source: source.into(),
            sender,
            text,
            own,
            rating: None,
            toxic: false,
            translation: None,
            lang: None,
            originality: None,
            originality_local: false,
            corrected: None,
            channel: String::new(),
            team: String::new(),
        });
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.messages.iter().any(|n| n.key == key)
    }

    pub fn counts(&self) -> Counts {
        self.counts_with(false)
    }

    /// Counts as the model rated, ignoring the player's corrections (for the world leaderboard,
    /// so it cannot be pushed up by correcting messages by hand).
    pub fn model_counts(&self) -> Counts {
        self.counts_with(true)
    }

    fn counts_with(&self, model: bool) -> Counts {
        let mut c = Counts::default();
        // Own messages are kept for the chat history, but never counted.
        for m in self.messages.iter().filter(|m| !m.own) {
            let (rating, toxic) = match (&m.corrected, model) {
                (Some(o), true) => (o.rating, o.toxic),
                _ => (m.rating, m.toxic),
            };
            match rating {
                Some(Rating::Positive) => c.positive += 1,
                Some(Rating::Negative) => c.negative += 1,
                Some(Rating::Neutral) => c.neutral += 1,
                Some(Rating::Ping) => continue,
                None => c.pending += 1,
            }
            if toxic {
                c.toxic += 1;
            }
        }
        c
    }

    /// Time of the last message, or the start if there is none.
    pub fn last_activity(&self) -> i64 {
        self.messages.iter().map(|m| m.time_ms).max().unwrap_or(0).max(self.start_ms)
    }

    pub fn path(&self) -> PathBuf {
        crate::config::data_dir().join("games").join(format!("{}.json", self.id))
    }

    pub fn save(&self) {
        let path = self.path();
        let tmp = path.with_extension("json.tmp");
        match serde_json::to_string_pretty(self) {
            Ok(s) => {
                if std::fs::write(&tmp, s).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            }
            Err(e) => crate::config::log(&format!("Saving failed: {e}")),
        }
    }

    pub fn delete(&self) {
        let _ = std::fs::remove_file(self.path());
    }

    /// Result values from older versions (German) in English.
    fn migrate(&mut self) {
        let english = match self.result.as_deref() {
            Some("sieg") => "win",
            Some("niederlage") => "loss",
            Some("abgebrochen") => "cancelled",
            _ => return,
        };
        self.result = Some(english.into());
    }
}

/// Rewrites game files from older versions (German field names) in English. Runs once at start.
pub fn migrate_files() {
    let dir = crate::config::data_dir().join("games");
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(s) = std::fs::read_to_string(e.path()) else { continue };
        if !s.contains("\"nachrichten\"") {
            continue;
        }
        if let Ok(mut g) = serde_json::from_str::<Game>(&s) {
            g.migrate();
            g.save();
        }
    }
}

/// Moves all game files to `games-archive\reset-<time>` (nothing is deleted).
/// Returns the number of archived games.
pub fn archive_all() -> Result<usize, String> {
    let data = crate::config::data_dir();
    let target = data.join("games-archive").join(format!("reset-{}", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")));
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let mut n = 0;
    for e in std::fs::read_dir(data.join("games")).map_err(|e| e.to_string())?.flatten() {
        if e.path().extension().map(|x| x == "json").unwrap_or(false) {
            std::fs::rename(e.path(), target.join(e.file_name())).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

/// One stored game by id.
pub fn load(id: &str) -> Option<Game> {
    let path = crate::config::data_dir().join("games").join(format!("{id}.json"));
    let mut g: Game = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    g.migrate();
    Some(g)
}

/// All stored games, oldest first.
pub fn all_games() -> Vec<Game> {
    let dir = crate::config::data_dir().join("games");
    let mut games: Vec<Game> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|s| serde_json::from_str::<Game>(&s).ok())
        .collect();
    for g in &mut games {
        g.migrate();
    }
    games.sort_by_key(|g| g.start_ms);
    games
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting() {
        let mut g = Game::new("lol");
        g.add("a".into(), 0, "ingame", "x".into(), "gg wp".into(), false);
        g.add("b".into(), 0, "ingame", "y".into(), "noob".into(), false);
        g.messages[0].rating = Some(Rating::Positive);
        g.messages[1].rating = Some(Rating::Negative);
        g.messages[1].toxic = true;
        let c = g.counts();
        assert_eq!((c.positive, c.negative, c.toxic, c.pending), (1, 1, 1, 0));
        assert!(g.has_key("a"));
    }

    #[test]
    fn reads_old_german_files() {
        let old = r#"{"id":"x","start_ms":1,"ende_ms":2,"ergebnis":"sieg","spiel_id":5,"naechste_uid":1,
            "nachrichten":[{"uid":0,"schluessel":"k","zeit_ms":1,"quelle":"ingame","absender":"a","text":"idiot",
            "eigene":false,"bewertung":"negativ","toxisch":true,"uebersetzung":"idiot"}]}"#;
        let mut g: Game = serde_json::from_str(old).unwrap();
        g.migrate();
        assert_eq!(g.result.as_deref(), Some("win"));
        assert_eq!(g.end_ms, Some(2));
        assert_eq!(g.messages[0].rating, Some(Rating::Negative));
        assert!(g.messages[0].toxic);
        assert!(serde_json::to_string(&g).unwrap().contains("\"messages\""));
    }
    #[test]
    fn which_messages_need_originality() {
        let mut g = Game::new("lol");
        for (rating, toxic) in [(Rating::Negative, true), (Rating::Negative, false), (Rating::Positive, false), (Rating::Ping, false)] {
            g.add("k".into(), 0, "ingame", "x".into(), "t".into(), false);
            let m = g.messages.last_mut().unwrap();
            m.rating = Some(rating);
            m.toxic = toxic;
        }
        let need = |g: &Game, by_claude| g.messages.iter().map(|m| m.needs_originality(by_claude)).collect::<Vec<_>>();
        // Taunts that are not toxic only with Claude.
        assert_eq!(need(&g, true), [true, true, false, false]);
        assert_eq!(need(&g, false), [true, false, false, false]);
        g.messages[1].originality = Some(0);
        g.messages[1].originality_local = true;
        assert_eq!(need(&g, true), [true, true, false, false]);
        g.messages[1].originality_local = false;
        assert_eq!(need(&g, true), [true, false, false, false]);
    }
}
