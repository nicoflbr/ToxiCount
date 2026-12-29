//! Game adapters: everything that differs from game to game.
//!
//! The rest of ToxiCount (OCR capture and matching, rating, overlay, statistics, badges,
//! images) works the same for every game. An adapter tells it:
//! - whether the game is running and in which phase (before, in, after a game),
//! - chat messages the game offers through an API (e.g. champ select, post game),
//! - the result after the game,
//! - where the in-game chat is on screen and how its OCR lines become messages,
//! - game-specific hints for the rating (pings, slang).
//!
//! New game: copy `template.rs` to `<game>.rs` (or a folder like `league/` if it needs
//! more than one file), implement [`GameAdapter`] and add it to [`create`] and [`IDS`].
//! See "Writing a game adapter" in the README.

pub mod league;
#[cfg(test)]
mod template;

use crate::config::{Config, Region};
use crate::ocr::{Line, OcrLine};

/// Phase of the game, as far as ToxiCount cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    /// Client or game open, no match (menu, lobby, queue).
    #[default]
    Idle,
    /// Match found, before it starts (e.g. champ select). Starts a new game record.
    PreGame,
    /// The match is running: the in-game chat is read with OCR.
    InGame,
    /// Match over (stats screen, post game lobby). The game is finished when the phase
    /// goes back to Idle, a new PreGame starts, or the client closes.
    PostGame,
}

/// What the adapter reports on every poll (about every 1.5 s).
#[derive(Debug, Default)]
pub struct Status {
    pub phase: Phase,
    /// Short text for the overlay, e.g. "Champ Select".
    pub label: String,
    /// Chat messages from an API (not OCR). They are deduplicated by `id`, so the adapter
    /// may return the whole history every time.
    pub messages: Vec<ClientMessage>,
    /// Result after the game, once known. Only asked for when `want_result` is set.
    pub result: Option<GameResult>,
    /// The player's own name as it appears as sender in the chat, to skip own messages.
    pub own_name: Option<String>,
    /// Characters in the running match and whether they are on the player's team, if the
    /// game tells. Empty when unknown. Only characters and sides, no player names.
    pub players: Vec<Player>,
}

/// A character in the running match.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// Champion, agent, hero ... as shown in the chat sender ("Cassiopeia").
    pub character: String,
    /// On the player's own team (the player included).
    pub ally: bool,
}

/// A chat message from the game's API.
#[derive(Debug, Clone)]
pub struct ClientMessage {
    /// Unique and stable, e.g. "<conversation>/<message id>".
    pub id: String,
    pub text: String,
    pub own: bool,
    pub time_ms: i64,
    /// Channel shown to the rating, e.g. "champselect", "postgame".
    pub source: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameResult {
    pub won: bool,
    /// Champion, agent, hero ... the player played. May be empty.
    pub character: String,
    /// Id of the match in the game's own system, 0 if unknown.
    pub match_id: i64,
}

pub trait GameAdapter: Send {
    /// Short stable id, stored in every game file ("lol"). Never change it.
    fn id(&self) -> &'static str;
    /// Display name, also used in the rating prompt ("League of Legends").
    fn name(&self) -> &'static str;
    /// Cheap check whether the game or its client is running (for autostart and auto selection).
    fn is_running(&self, cfg: &Config) -> bool;
    /// Whether a match runs right now, without the game's API. Updates wait for it, also when
    /// ToxiCount has no connection to the client.
    fn match_running(&self) -> bool {
        false
    }
    /// Current state. `None` if the game is not running (any more). Called about every 1.5 s.
    fn poll(&mut self, cfg: &Config, want_result: bool) -> Option<Status>;
    /// Default chat region on screen (fractions of the screen size). The user can override
    /// it per game in `config.json` (`ocr_regions`).
    fn chat_region(&self) -> Region;
    /// Turns the OCR lines of one capture (top to bottom) into chat messages. Lines that are
    /// not chat (kill feed, system texts, UI numbers) must be dropped here.
    fn parse_chat(&self, raw: &[OcrLine]) -> Vec<Line>;
    /// Automated messages that need no rating (e.g. League's alt-click pings).
    fn is_ping(&self, _text: &str) -> bool {
        false
    }
    /// Players the game itself reports for a hidden toxic message in this capture (League:
    /// "We've filtered a message from X containing zero-tolerance language"), as read.
    fn filtered_senders(&self, _raw: &[OcrLine]) -> Vec<String> {
        Vec::new()
    }
    /// Extra rules for the rating prompt, one "- ..." line each, ending with a newline.
    /// Empty if the general rules are enough.
    fn rating_hints(&self) -> &'static str {
        ""
    }
}

/// Ids of all adapters, in the order used by the automatic selection.
pub const IDS: &[&str] = &["lol"];

/// Creates an adapter by id. Games stored before adapters existed have the id "lol".
pub fn create(id: &str) -> Option<Box<dyn GameAdapter>> {
    match id {
        "lol" => Some(Box::new(league::League::default())),
        _ => None,
    }
}

/// All adapters to consider: the configured one, or all for "auto".
pub fn candidates(cfg: &Config) -> Vec<Box<dyn GameAdapter>> {
    let wanted = cfg.game.trim();
    if wanted.is_empty() || wanted == "auto" {
        IDS.iter().filter_map(|id| create(id)).collect()
    } else {
        create(wanted).into_iter().collect()
    }
}

/// Chat region for a game: user setting from `config.json` or the adapter's default.
pub fn chat_region(cfg: &Config, adapter: &dyn GameAdapter) -> Region {
    cfg.ocr_regions.get(adapter.id()).cloned().unwrap_or_else(|| adapter.chat_region())
}

/// Whether a process with this exe name runs (case-insensitive), for adapters without an API.
pub fn process_running(exe: &str) -> bool {
    let mut cmd = std::process::Command::new("tasklist");
    cmd.args(["/FI", &format!("IMAGENAME eq {exe}"), "/NH", "/FO", "CSV"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&format!("\"{}\"", exe.to_lowercase())))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry() {
        for id in IDS {
            let a = create(id).expect("every id in IDS can be created");
            assert_eq!(a.id(), *id);
        }
        assert!(create("unknown").is_none());
    }
}
