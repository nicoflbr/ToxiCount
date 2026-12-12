//! Bewertung der Nachrichten über die Claude Code CLI (läuft über das Claude-Abo).
//!
//! Für den Betrieb ohne interaktive Anmeldung braucht die CLI einen langlebigen
//! Token: einmal `claude setup-token` ausführen und den Token als
//! Benutzer-Umgebungsvariable `CLAUDE_CODE_OAUTH_TOKEN` setzen.

use crate::store::Bewertung;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Eine zu bewertende Nachricht.
pub struct Eingabe {
    pub quelle: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ergebnis {
    pub bewertung: Bewertung,
    pub toxisch: bool,
    /// Englische Übersetzung, nur bei toxischen Nachrichten in einer anderen Sprache.
    pub uebersetzung: Option<String>,
}

/// Sucht die CLI: Konfiguration, dann PATH, dann die Kopie der Claude-Desktop-App.
pub fn finden(konfiguriert: &str) -> Option<PathBuf> {
    if !konfiguriert.trim().is_empty() {
        return Some(PathBuf::from(konfiguriert.trim()));
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join("claude.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let basis = PathBuf::from(std::env::var("APPDATA").ok()?).join("Claude").join("claude-code");
    let mut kandidaten: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for version in std::fs::read_dir(basis).ok()?.flatten() {
        for sub in std::fs::read_dir(version.path()).into_iter().flatten().flatten() {
            let p = sub.path().join("claude.exe");
            if let Ok(m) = std::fs::metadata(&p) {
                kandidaten.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), p));
            }
        }
    }
    kandidaten.sort();
    kandidaten.pop().map(|(_, p)| p)
}

pub fn prompt(nachrichten: &[Eingabe]) -> String {
    let mut p = String::from(
        "Du bewertest Chat-Nachrichten aus League of Legends. Die Texte koennen Deutsch, Englisch, \
Gaming-Slang oder Fehler aus der Texterkennung enthalten.\n\
Fuer jede Nachricht:\n\
- s = \"pos\": freundlich, lobend, aufmunternd, ehrlich gemeintes gg/wp, Entschuldigung.\n\
- s = \"neg\": Flame, Vorwuerfe, Spott, eindeutiger Sarkasmus, Druck zum Aufgeben (ff, ff15), Fragezeichen-Spam, \"gg ez\", Jammern ueber Mitspieler.\n\
- Sarkasmus nur annehmen, wenn er klar erkennbar ist: die vorherigen Nachrichten zeigen Frust oder Streit, oder es gibt deutliche Zeichen wie \"/s\", \"wow great job...\" nach einem Vorwurf, uebertriebenes Lob mit Spott-Emote. Ohne solche Hinweise Nachrichten woertlich nehmen: \"well that went really good\" ist positiv.\n\
- Gaming-Komplimente sind positiv, auch wenn sie wie ein Vorwurf klingen: \"are you smurfing\", \"smurf?\", \"how are you so good\", \"stop smurfing pls\", \"youre cracked\", \"insane\". Nur negativ, wenn klar abwertend gemeint (\"smurf kid ruining games\").\n\
- s = \"neu\": reine Information oder Absprache (\"drag 1 min\", \"mid mia\", \"ok\", Pick-Absprachen, Timer).\n\
- t = true nur bei toxischem Verhalten: Beleidigung, Rassismus, Sexismus, Drohung, Wunsch zu Schaden, gezieltes Niedermachen einer Person. Sonst false.\n\
- [censored] steht fuer ein Schimpfwort, das der Filter des Spiels ausgeblendet hat. Nachrichten wie \"go [censored] yourself\", \"[censored] you\", \"[censored] yourself\" sind Beleidigungen: s = \"neg\", t = true. Zeichensalat mitten im Satz kann ebenfalls ein gefiltertes Schimpfwort sein.\n\
- e: nur wenn t = true und die Nachricht nicht auf Englisch ist: sinngemaesse englische Uebersetzung (kurz, ohne Erklaerung). Englische Nachrichten mit [censored] gelten als Englisch: kein e. Sonst e weglassen.\n\
Antworte ausschliesslich mit einem JSON-Array, ein Eintrag pro Nachricht, ohne weiteren Text:\n\
[{\"i\":0,\"s\":\"neu\",\"t\":false},{\"i\":1,\"s\":\"neg\",\"t\":true,\"e\":\"uninstall the game, idiot\"}]\n\nNachrichten:\n",
    );
    for (i, n) in nachrichten.iter().enumerate() {
        let text: String = n.text.replace(['\n', '\r'], " ").chars().take(300).collect();
        p.push_str(&format!("{i} [{}]: {text}\n", n.quelle));
    }
    p
}

/// Liest die Antwort der CLI. Fehlende Einträge bleiben `None`.
pub fn antwort_lesen(text: &str, anzahl: usize) -> Result<Vec<Option<Ergebnis>>, String> {
    let start = text.find('[').ok_or("no JSON list in the response")?;
    let ende = text.rfind(']').ok_or("no JSON list in the response")?;
    let liste: serde_json::Value =
        serde_json::from_str(&text[start..=ende]).map_err(|e| format!("JSON error: {e}"))?;
    let mut aus = vec![None; anzahl];
    for e in liste.as_array().ok_or("not a list")? {
        let Some(i) = e.get("i").and_then(|x| x.as_u64()).map(|x| x as usize) else { continue };
        if i >= anzahl {
            continue;
        }
        let bewertung = match e.get("s").and_then(|x| x.as_str()).unwrap_or("") {
            "pos" => Bewertung::Positiv,
            "neg" => Bewertung::Negativ,
            "neu" => Bewertung::Neutral,
            _ => continue,
        };
        let toxisch = e.get("t").and_then(|x| x.as_bool()).unwrap_or(false);
        let uebersetzung = e
            .get("e")
            .and_then(|x| x.as_str())
            .map(|x| x.trim().to_string())
            .filter(|x| toxisch && !x.is_empty());
        aus[i] = Some(Ergebnis { bewertung, toxisch, uebersetzung });
    }
    Ok(aus)
}

/// Ruft die CLI auf. Dauert typischerweise einige Sekunden.
pub fn bewerten(cli: &PathBuf, modell: &str, nachrichten: &[Eingabe]) -> Result<Vec<Option<Ergebnis>>, String> {
    if nachrichten.is_empty() {
        return Ok(Vec::new());
    }
    // Eigener leerer Arbeitsordner, damit keine Projektdateien (CLAUDE.md) mitgeladen werden.
    let arbeitsordner = std::env::temp_dir().join("toxicount");
    let _ = std::fs::create_dir_all(&arbeitsordner);

    let mut cmd = Command::new(cli);
    // Chattexte stammen von Fremden: die CLI bekommt keine Werkzeuge, keine MCP-Server und
    // keine Benutzereinstellungen (Hooks, Freigaben), damit eingeschleuste Anweisungen nichts ausführen.
    cmd.args(["-p", "--model", modell, "--output-format", "text", "--max-turns", "1"])
        .args(["--tools", "", "--strict-mcp-config", "--setting-sources", ""])
        .current_dir(&arbeitsordner)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut kind = cmd.spawn().map_err(|e| format!("cannot start CLI: {e}"))?;
    {
        let mut stdin = kind.stdin.take().ok_or("no stdin")?;
        stdin
            .write_all(prompt(nachrichten).as_bytes())
            .map_err(|e| format!("writing to CLI: {e}"))?;
    }
    let mut stdout = kind.stdout.take().ok_or("no stdout")?;
    let mut stderr = kind.stderr.take().ok_or("no stderr")?;
    let leser_out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let leser_err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = kind.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if start.elapsed() > Duration::from_secs(120) {
            let _ = kind.kill();
            return Err("CLI did not answer within 120 s".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let out = leser_out.join().unwrap_or_default();
    let err = leser_err.join().unwrap_or_default();
    if !status.success() {
        let grund = if out.trim().is_empty() { err.trim() } else { out.trim() };
        let grund: String = grund.chars().take(300).collect();
        return Err(format!("CLI error: {grund}"));
    }
    antwort_lesen(&out, nachrichten.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antwort_mit_text_drumherum() {
        let r = antwort_lesen("Hier: [{\"i\":1,\"s\":\"neg\",\"t\":true,\"e\":\"you idiot\"},{\"i\":0,\"s\":\"pos\",\"t\":false,\"e\":\"x\"}] fertig", 3).unwrap();
        assert_eq!(r[0], Some(Ergebnis { bewertung: Bewertung::Positiv, toxisch: false, uebersetzung: None }));
        assert_eq!(r[1], Some(Ergebnis { bewertung: Bewertung::Negativ, toxisch: true, uebersetzung: Some("you idiot".into()) }));
        assert_eq!(r[2], None);
    }

    #[test]
    fn kaputte_antwort() {
        assert!(antwort_lesen("Failed to authenticate", 1).is_err());
    }
}
