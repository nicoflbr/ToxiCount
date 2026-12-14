//! Access to the local API of the League client (LCU).
//!
//! On start the client writes a `lockfile` to its install folder:
//! `LeagueClient:<pid>:<port>:<password>:https`. With it, HTTPS requests to
//! `127.0.0.1:<port>` with user `riot` are possible. The certificate is self-signed,
//! so it is not verified (localhost only). Everything is read only.

use crate::adapters::ClientMessage;
use crate::http::dechunk;
use base64::Engine as _;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

pub struct Lcu {
    port: u16,
    auth: String,
    tls: native_tls::TlsConnector,
}

/// Install folder from the configuration or from the Riot metadata.
pub fn league_folder(configured: &str) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        return Some(PathBuf::from(configured.trim()));
    }
    let yaml = std::fs::read_to_string(
        r"C:\ProgramData\Riot Games\Metadata\league_of_legends.live\league_of_legends.live.product_settings.yaml",
    )
    .ok()?;
    for line in yaml.lines() {
        if let Some(rest) = line.trim().strip_prefix("product_install_full_path:") {
            return Some(PathBuf::from(rest.trim().trim_matches('"')));
        }
    }
    None
}

/// Port from the lockfile, if the client is really running (the port answers).
/// A lockfile alone is not enough: it stays behind after a client crash.
pub fn client_running(configured: &str) -> bool {
    league_folder(configured)
        .and_then(|f| std::fs::read_to_string(f.join("lockfile")).ok())
        .and_then(|s| s.split(':').nth(2).and_then(|p| p.trim().parse::<u16>().ok()))
        .map(|p| TcpStream::connect_timeout(&([127, 0, 0, 1], p).into(), Duration::from_millis(500)).is_ok())
        .unwrap_or(false)
}

impl Lcu {
    /// Connects if the client is running (lockfile present).
    pub fn connect(folder: &std::path::Path) -> Option<Lcu> {
        let content = std::fs::read_to_string(folder.join("lockfile")).ok()?;
        let parts: Vec<&str> = content.trim().split(':').collect();
        if parts.len() < 5 {
            return None;
        }
        let port: u16 = parts[2].parse().ok()?;
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("riot:{}", parts[3]));
        let tls = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .build()
            .ok()?;
        Some(Lcu { port, auth, tls })
    }

    /// GET request returning JSON. `None` on error or a non-2xx status.
    pub fn get(&self, path: &str) -> Option<Value> {
        let body = self.request(path).ok()?;
        serde_json::from_slice(&body).ok()
    }

    fn request(&self, path: &str) -> std::io::Result<Vec<u8>> {
        get_local(&self.tls, self.port, Some(&self.auth), path)
    }

    /// Champions in the running match and whether they are on the player's team, from the
    /// game's Live Client Data API (port 2999, only while a match runs, no login needed).
    /// Only champions and teams are kept, no player names.
    pub fn live_players(&self) -> Option<Vec<crate::adapters::Player>> {
        let body = get_local(&self.tls, 2999, None, "/liveclientdata/allgamedata").ok()?;
        let data: Value = serde_json::from_slice(&body).ok()?;
        parse_live_players(&data)
    }
}

/// Own team from `activePlayer`, then every champion with its side.
pub fn parse_live_players(data: &Value) -> Option<Vec<crate::adapters::Player>> {
    let me = data["activePlayer"]["riotId"].as_str().or(data["activePlayer"]["summonerName"].as_str())?;
    let all = data["allPlayers"].as_array()?;
    let id = |p: &Value| p["riotId"].as_str().or(p["summonerName"].as_str()).unwrap_or("").to_string();
    let own_team = all.iter().find(|p| id(p) == me)?["team"].as_str()?.to_string();
    let players: Vec<crate::adapters::Player> = all
        .iter()
        .filter_map(|p| {
            let character = p["championName"].as_str()?.to_string();
            Some(crate::adapters::Player { character, ally: p["team"].as_str() == Some(own_team.as_str()) })
        })
        .collect();
    (!players.is_empty()).then_some(players)
}

/// GET to a local HTTPS port of the client or the game (self-signed certificate).
fn get_local(tls: &native_tls::TlsConnector, port: u16, auth: Option<&str>, path: &str) -> std::io::Result<Vec<u8>> {
        let error = |t: &str| std::io::Error::other(t.to_string());
        let tcp = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2))?;
        tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut s = tls.connect("127.0.0.1", tcp).map_err(|e| error(&e.to_string()))?;
        let auth = auth.map(|a| format!("Authorization: Basic {a}\r\n")).unwrap_or_default();
        let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Accept: application/json\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes())?;
        let mut raw = Vec::new();
        // With "Connection: close" the stream ends after the response.
        let _ = s.read_to_end(&mut raw);
        let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| error("no header"))?;
        let head = String::from_utf8_lossy(&raw[..end]).to_lowercase();
        let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(error(&format!("HTTP {status}")));
        }
        let body = &raw[end + 4..];
        if head.contains("transfer-encoding: chunked") {
            Ok(dechunk(body))
        } else {
            Ok(body.to_vec())
        }
}

#[cfg(test)]
mod live_tests {
    #[test]
    fn players_with_sides() {
        let data = serde_json::json!({
            "activePlayer": { "riotId": "ShacIowns#EUW" },
            "allPlayers": [
                { "riotId": "ShacIowns#EUW", "championName": "Shaco", "team": "ORDER" },
                { "riotId": "ScoobySniffer#123", "championName": "Cassiopeia", "team": "ORDER" },
                { "riotId": "Gegner#1", "championName": "Udyr", "team": "CHAOS" }
            ]
        });
        let p = super::parse_live_players(&data).unwrap();
        assert_eq!(p.iter().map(|p| (p.character.as_str(), p.ally)).collect::<Vec<_>>(), [("Shaco", true), ("Cassiopeia", true), ("Udyr", false)]);
        assert!(super::parse_live_players(&serde_json::json!({})).is_none());
    }
}

/// Percent encoding for path segments (conversation ids contain `@`).
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Lcu {
    pub fn phase(&self) -> Option<String> {
        self.get("/lol-gameflow/v1/gameflow-phase").and_then(|v| v.as_str().map(String::from))
    }

    pub fn own_id(&self) -> Option<String> {
        self.get("/lol-chat/v1/me").and_then(|v| v.get("id").and_then(|x| x.as_str()).map(String::from))
    }

    /// Own Riot ID name (without tag), as it appears as sender in the in-game chat.
    pub fn own_name(&self) -> Option<String> {
        let v = self.get("/lol-chat/v1/me")?;
        ["gameName", "name"]
            .iter()
            .filter_map(|k| v.get(*k).and_then(|x| x.as_str()))
            .map(|s| s.trim().to_string())
            .find(|s| !s.is_empty())
    }

    /// Messages from champ select and post game chats. Private chats with friends
    /// are deliberately not read.
    pub fn game_messages(&self, own_id: &str) -> Vec<ClientMessage> {
        let mut out = Vec::new();
        let Some(Value::Array(conversations)) = self.get("/lol-chat/v1/conversations") else { return out };
        for c in conversations {
            let source = match c.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                "championSelect" => "champselect",
                "postGame" => "postgame",
                _ => continue,
            };
            let Some(id) = c.get("id").and_then(|t| t.as_str()) else { continue };
            let path = format!("/lol-chat/v1/conversations/{}/messages", encode(id));
            let Some(Value::Array(msgs)) = self.get(&path) else { continue };
            for m in msgs {
                let kind = m.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if kind == "system" || kind == "celebration" {
                    continue;
                }
                let text = m.get("body").and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let mid = m.get("id").and_then(|t| t.as_str()).unwrap_or("").to_string();
                let from = m.get("fromId").and_then(|t| t.as_str()).unwrap_or("");
                let time_ms = m
                    .get("timestamp")
                    .and_then(|t| t.as_str())
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .map(|d| d.timestamp_millis())
                    .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
                out.push(ClientMessage {
                    id: format!("{id}/{mid}"),
                    text,
                    own: !own_id.is_empty() && from == own_id,
                    time_ms,
                    source,
                });
            }
        }
        out
    }

    /// Result after the game: (won?, champion, game id).
    pub fn result(&self) -> Option<(bool, String, i64)> {
        let v = self.get("/lol-end-of-game/v1/eog-stats-block")?;
        let teams = v.get("teams")?.as_array()?;
        let mine = teams.iter().find(|t| t.get("isPlayerTeam").and_then(|b| b.as_bool()).unwrap_or(false))?;
        let won = mine.get("isWinningTeam").and_then(|b| b.as_bool()).unwrap_or(false);
        let champion = v
            .get("localPlayer")
            .and_then(|l| l.get("championName"))
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        let game_id = v.get("gameId").and_then(|g| g.as_i64()).unwrap_or(0);
        Some((won, champion, game_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked() {
        let raw = b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
        assert_eq!(dechunk(raw), b"Wikipedia");
    }

    #[test]
    fn encoding() {
        assert_eq!(encode("a@b.c/d"), "a%40b.c%2Fd");
    }
}
