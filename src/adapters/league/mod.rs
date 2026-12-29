//! League of Legends: phases, champ select / post game chat and the result through the
//! local client API (LCU), in-game chat through OCR.

pub mod chat;
pub mod lcu;

use super::{GameAdapter, GameResult, Phase, Status};
use crate::config::{log, Config, Region};
use crate::ocr::{Line, OcrLine};

#[derive(Default)]
pub struct League {
    lcu: Option<lcu::Lcu>,
    own_id: String,
    own_name: Option<String>,
    /// Champions and sides of the running match, asked once per match.
    players: Vec<super::Player>,
}

/// Raw client phase ("ChampSelect", "InProgress", ...) to the general phase.
pub fn phase(raw: &str) -> Phase {
    match raw {
        "ChampSelect" => Phase::PreGame,
        "GameStart" | "InProgress" | "Reconnect" => Phase::InGame,
        "WaitingForStats" | "PreEndOfGame" | "EndOfGame" => Phase::PostGame,
        _ => Phase::Idle,
    }
}

fn label(raw: &str) -> &'static str {
    match raw {
        "None" => "Client open",
        "Lobby" => "Lobby",
        "Matchmaking" => "In queue",
        "ReadyCheck" => "Match found",
        "ChampSelect" => "Champ Select",
        "GameStart" | "InProgress" | "Reconnect" => "In game",
        "WaitingForStats" | "PreEndOfGame" => "Game ending",
        "EndOfGame" => "Post game",
        _ => "Client open",
    }
}

impl GameAdapter for League {
    fn id(&self) -> &'static str {
        "lol"
    }

    fn name(&self) -> &'static str {
        "League of Legends"
    }

    fn is_running(&self, cfg: &Config) -> bool {
        lcu::client_running(&cfg.league_folder)
    }

    fn match_running(&self) -> bool {
        super::process_running("League of Legends.exe")
    }

    fn poll(&mut self, cfg: &Config, want_result: bool) -> Option<Status> {
        if self.lcu.is_none() {
            let folder = lcu::league_folder(&cfg.league_folder)?;
            let l = lcu::Lcu::connect(&folder)?;
            self.own_id = l.own_id().unwrap_or_default();
            self.own_name = None;
            log("Connected to the League client");
            self.lcu = Some(l);
        }
        let l = self.lcu.as_ref()?;
        let Some(raw) = l.phase() else {
            log("Lost connection to the client");
            self.lcu = None;
            return None;
        };
        if self.own_name.is_none() {
            self.own_name = l.own_name();
        }
        let phase = phase(&raw);
        let messages = if phase == Phase::Idle { Vec::new() } else { l.game_messages(&self.own_id) };
        let result = (want_result && raw == "EndOfGame")
            .then(|| l.result())
            .flatten()
            .map(|(won, character, match_id)| GameResult { won, character, match_id });
        // The game's own API (port 2999) answers once the match has loaded.
        if phase == Phase::InGame {
            if self.players.is_empty() {
                if let Some(p) = l.live_players() {
                    log(&format!("Teams known: {} champions", p.len()));
                    self.players = p;
                }
            }
        } else if phase != Phase::PostGame {
            self.players.clear();
        }
        Some(Status {
            phase,
            label: label(&raw).into(),
            messages,
            result,
            own_name: self.own_name.clone(),
            players: self.players.clone(),
        })
    }

    fn chat_region(&self) -> Region {
        Region { x: 0.0, y: 0.60, width: 0.33, height: 0.28 }
    }

    fn parse_chat(&self, raw: &[OcrLine]) -> Vec<Line> {
        chat::parse_lines(raw)
    }

    fn is_ping(&self, text: &str) -> bool {
        chat::is_ping(text)
    }

    fn filtered_senders(&self, raw: &[OcrLine]) -> Vec<String> {
        raw.iter().filter_map(|l| chat::filtered_sender(&l.text)).collect()
    }

    fn rating_hints(&self) -> &'static str {
        "- s = \"ping\": automated alt-click pings, not typed by a person: a champion name followed by an item, ability or summoner spell (\"Vayne Sheen\", \"Ambessa Eclipse\", \"Sona Flash\", \"Vayne R\"), item or status texts (\"Essence Reaver\", \"- Ready\", \"Mana 12%\", \"1329 Gold\", \"Warwick - Alive\"). Leftover garbage from the game UI after a ping does not change this.\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases() {
        assert_eq!(phase("ChampSelect"), Phase::PreGame);
        assert_eq!(phase("InProgress"), Phase::InGame);
        assert_eq!(phase("EndOfGame"), Phase::PostGame);
        assert_eq!(phase("Lobby"), Phase::Idle);
    }
}
