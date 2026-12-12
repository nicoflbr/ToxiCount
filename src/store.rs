//! Spiele, Nachrichten und ihre Speicherung als JSON-Dateien.
//!
//! Jedes Spiel liegt in `spiele\<start>.json`. Die Dateien sind die einzige Quelle
//! für die Statistik; die Statistikseite liest sie bei jedem Aufruf neu.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Bewertung {
    Positiv,
    Negativ,
    Neutral,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Nachricht {
    /// Eindeutige Kennung innerhalb des Spiels.
    pub uid: u64,
    /// Kennung zum Wiedererkennen (Client-ID oder normalisierter OCR-Text).
    pub schluessel: String,
    pub zeit_ms: i64,
    /// "champselect", "ingame" oder "postgame".
    pub quelle: String,
    pub absender: String,
    pub text: String,
    #[serde(default)]
    pub eigene: bool,
    pub bewertung: Option<Bewertung>,
    #[serde(default)]
    pub toxisch: bool,
    /// Englische Übersetzung fremdsprachiger Beleidigungen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uebersetzung: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spiel {
    /// Dateiname ohne Endung, z. B. "2026-12-12_20-15-03".
    pub id: String,
    pub start_ms: i64,
    pub ende_ms: Option<i64>,
    /// "sieg", "niederlage", "abgebrochen" oder null (unbekannt / läuft).
    pub ergebnis: Option<String>,
    #[serde(default)]
    pub champion: String,
    #[serde(default)]
    pub spiel_id: i64,
    #[serde(default)]
    pub naechste_uid: u64,
    pub nachrichten: Vec<Nachricht>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Zaehler {
    pub positiv: u32,
    pub negativ: u32,
    pub neutral: u32,
    pub toxisch: u32,
    pub offen: u32,
}

impl Spiel {
    pub fn neu() -> Spiel {
        let jetzt = chrono::Local::now();
        Spiel {
            id: jetzt.format("%Y-%m-%d_%H-%M-%S").to_string(),
            start_ms: jetzt.timestamp_millis(),
            ende_ms: None,
            ergebnis: None,
            champion: String::new(),
            spiel_id: 0,
            naechste_uid: 0,
            nachrichten: Vec::new(),
        }
    }

    pub fn hinzufuegen(&mut self, schluessel: String, zeit_ms: i64, quelle: &str, absender: String, text: String, eigene: bool) {
        let uid = self.naechste_uid;
        self.naechste_uid += 1;
        self.nachrichten.push(Nachricht {
            uid,
            schluessel,
            zeit_ms,
            quelle: quelle.into(),
            absender,
            text,
            eigene,
            bewertung: None,
            toxisch: false,
            uebersetzung: None,
        });
    }

    pub fn hat_schluessel(&self, s: &str) -> bool {
        self.nachrichten.iter().any(|n| n.schluessel == s)
    }

    pub fn zaehler(&self) -> Zaehler {
        let mut z = Zaehler::default();
        for n in &self.nachrichten {
            match n.bewertung {
                Some(Bewertung::Positiv) => z.positiv += 1,
                Some(Bewertung::Negativ) => z.negativ += 1,
                Some(Bewertung::Neutral) => z.neutral += 1,
                None => z.offen += 1,
            }
            if n.toxisch {
                z.toxisch += 1;
            }
        }
        z
    }

    pub fn pfad(&self) -> PathBuf {
        crate::config::datenordner().join("spiele").join(format!("{}.json", self.id))
    }

    pub fn speichern(&self) {
        let pfad = self.pfad();
        let tmp = pfad.with_extension("json.tmp");
        match serde_json::to_string_pretty(self) {
            Ok(s) => {
                if std::fs::write(&tmp, s).is_ok() {
                    let _ = std::fs::rename(&tmp, &pfad);
                }
            }
            Err(e) => crate::config::log(&format!("Speichern fehlgeschlagen: {e}")),
        }
    }

    pub fn loeschen(&self) {
        let _ = std::fs::remove_file(self.pfad());
    }
}

/// Alle gespeicherten Spiele, älteste zuerst.
pub fn alle_spiele() -> Vec<Spiel> {
    let ordner = crate::config::datenordner().join("spiele");
    let mut spiele: Vec<Spiel> = std::fs::read_dir(ordner)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|s| serde_json::from_str::<Spiel>(&s).ok())
        .collect();
    spiele.sort_by_key(|s| s.start_ms);
    spiele
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zaehlen() {
        let mut s = Spiel::neu();
        s.hinzufuegen("a".into(), 0, "ingame", "x".into(), "gg wp".into(), false);
        s.hinzufuegen("b".into(), 0, "ingame", "y".into(), "noob".into(), false);
        s.nachrichten[0].bewertung = Some(Bewertung::Positiv);
        s.nachrichten[1].bewertung = Some(Bewertung::Negativ);
        s.nachrichten[1].toxisch = true;
        let z = s.zaehler();
        assert_eq!((z.positiv, z.negativ, z.toxisch, z.offen), (1, 1, 1, 0));
        assert!(s.hat_schluessel("a"));
    }
}
