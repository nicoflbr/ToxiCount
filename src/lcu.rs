//! Zugriff auf die lokale Schnittstelle des League-Clients (LCU).
//!
//! Der Client schreibt beim Start eine `lockfile` in seinen Installationsordner:
//! `LeagueClient:<pid>:<port>:<passwort>:https`. Damit sind HTTPS-Anfragen an
//! `127.0.0.1:<port>` mit Benutzer `riot` möglich. Das Zertifikat ist selbst
//! signiert, daher wird es nicht geprüft (nur localhost). Alles wird nur gelesen.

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

/// Installationsordner aus der Konfiguration oder den Riot-Metadaten.
pub fn league_ordner(konfiguriert: &str) -> Option<PathBuf> {
    if !konfiguriert.trim().is_empty() {
        return Some(PathBuf::from(konfiguriert.trim()));
    }
    let yaml = std::fs::read_to_string(
        r"C:\ProgramData\Riot Games\Metadata\league_of_legends.live\league_of_legends.live.product_settings.yaml",
    )
    .ok()?;
    for zeile in yaml.lines() {
        if let Some(rest) = zeile.trim().strip_prefix("product_install_full_path:") {
            return Some(PathBuf::from(rest.trim().trim_matches('"')));
        }
    }
    None
}

impl Lcu {
    /// Verbindet sich, wenn der Client läuft (lockfile vorhanden).
    pub fn verbinden(ordner: &std::path::Path) -> Option<Lcu> {
        let inhalt = std::fs::read_to_string(ordner.join("lockfile")).ok()?;
        let teile: Vec<&str> = inhalt.trim().split(':').collect();
        if teile.len() < 5 {
            return None;
        }
        let port: u16 = teile[2].parse().ok()?;
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("riot:{}", teile[3]));
        let tls = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .build()
            .ok()?;
        Some(Lcu { port, auth, tls })
    }

    /// GET-Anfrage, liefert JSON. `None` bei Fehler oder HTTP-Status ungleich 2xx.
    pub fn get(&self, pfad: &str) -> Option<Value> {
        let antwort = self.anfrage(pfad).ok()?;
        serde_json::from_slice(&antwort).ok()
    }

    fn anfrage(&self, pfad: &str) -> std::io::Result<Vec<u8>> {
        let fehler = |t: &str| std::io::Error::other(t.to_string());
        let tcp = TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), Duration::from_secs(2))?;
        tcp.set_read_timeout(Some(Duration::from_secs(5)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut s = self.tls.connect("127.0.0.1", tcp).map_err(|e| fehler(&e.to_string()))?;
        let req = format!(
            "GET {pfad} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Basic {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
            self.port, self.auth
        );
        s.write_all(req.as_bytes())?;
        let mut roh = Vec::new();
        // Bei "Connection: close" endet der Stream nach der Antwort.
        let _ = s.read_to_end(&mut roh);
        let ende = roh
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or_else(|| fehler("kein Header"))?;
        let kopf = String::from_utf8_lossy(&roh[..ende]).to_lowercase();
        let status: u16 = kopf
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if !(200..300).contains(&status) {
            return Err(fehler(&format!("HTTP {status}")));
        }
        let rumpf = &roh[ende + 4..];
        if kopf.contains("transfer-encoding: chunked") {
            Ok(entchunken(rumpf))
        } else {
            Ok(rumpf.to_vec())
        }
    }
}

fn entchunken(mut daten: &[u8]) -> Vec<u8> {
    let mut aus = Vec::new();
    loop {
        let Some(zeilenende) = daten.windows(2).position(|w| w == b"\r\n") else { break };
        let groesse_text = String::from_utf8_lossy(&daten[..zeilenende]);
        let groesse = usize::from_str_radix(groesse_text.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        if groesse == 0 {
            break;
        }
        let start = zeilenende + 2;
        if start + groesse > daten.len() {
            aus.extend_from_slice(&daten[start..]);
            break;
        }
        aus.extend_from_slice(&daten[start..start + groesse]);
        daten = &daten[(start + groesse + 2).min(daten.len())..];
    }
    aus
}

/// Prozent-Kodierung für Pfadsegmente (Konversations-IDs enthalten `@`).
pub fn kodieren(s: &str) -> String {
    let mut aus = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            aus.push(b as char);
        } else {
            aus.push_str(&format!("%{b:02X}"));
        }
    }
    aus
}

/// Eine Chat-Nachricht aus dem Client.
pub struct ClientNachricht {
    pub id: String,
    pub text: String,
    pub eigene: bool,
    pub zeit_ms: i64,
    pub quelle: &'static str,
}

impl Lcu {
    pub fn phase(&self) -> Option<String> {
        self.get("/lol-gameflow/v1/gameflow-phase")
            .and_then(|v| v.as_str().map(String::from))
    }

    pub fn eigene_id(&self) -> Option<String> {
        self.get("/lol-chat/v1/me")
            .and_then(|v| v.get("id").and_then(|x| x.as_str()).map(String::from))
    }

    /// Nachrichten aus Champ-Select- und Post-Game-Chats. Private Chats mit Freunden
    /// werden bewusst nicht gelesen.
    pub fn spiel_nachrichten(&self, eigene_id: &str) -> Vec<ClientNachricht> {
        let mut aus = Vec::new();
        let Some(Value::Array(konv)) = self.get("/lol-chat/v1/conversations") else { return aus };
        for k in konv {
            let typ = k.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let quelle = match typ {
                "championSelect" => "champselect",
                "postGame" => "postgame",
                _ => continue,
            };
            let Some(id) = k.get("id").and_then(|t| t.as_str()) else { continue };
            let pfad = format!("/lol-chat/v1/conversations/{}/messages", kodieren(id));
            let Some(Value::Array(msgs)) = self.get(&pfad) else { continue };
            for m in msgs {
                let mtyp = m.get("type").and_then(|t| t.as_str()).unwrap_or("");
                if mtyp == "system" || mtyp == "celebration" {
                    continue;
                }
                let text = m.get("body").and_then(|t| t.as_str()).unwrap_or("").trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let mid = m.get("id").and_then(|t| t.as_str()).unwrap_or("").to_string();
                let von = m.get("fromId").and_then(|t| t.as_str()).unwrap_or("");
                let zeit_ms = m
                    .get("timestamp")
                    .and_then(|t| t.as_str())
                    .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                    .map(|d| d.timestamp_millis())
                    .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
                aus.push(ClientNachricht {
                    id: format!("{id}/{mid}"),
                    text,
                    eigene: !eigene_id.is_empty() && von == eigene_id,
                    zeit_ms,
                    quelle,
                });
            }
        }
        aus
    }

    /// Ergebnis nach dem Spiel: (Sieg?, Champion, Spiel-ID).
    pub fn ergebnis(&self) -> Option<(bool, String, i64)> {
        let v = self.get("/lol-end-of-game/v1/eog-stats-block")?;
        let teams = v.get("teams")?.as_array()?;
        let mein = teams
            .iter()
            .find(|t| t.get("isPlayerTeam").and_then(|b| b.as_bool()).unwrap_or(false))?;
        let sieg = mein.get("isWinningTeam").and_then(|b| b.as_bool()).unwrap_or(false);
        let champ = v
            .get("localPlayer")
            .and_then(|l| l.get("championName"))
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        let spiel_id = v.get("gameId").and_then(|g| g.as_i64()).unwrap_or(0);
        Some((sieg, champ, spiel_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked() {
        let roh = b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n";
        assert_eq!(entchunken(roh), b"Wikipedia");
    }

    #[test]
    fn kodierung() {
        assert_eq!(kodieren("a@b.c/d"), "a%40b.c%2Fd");
    }
}
