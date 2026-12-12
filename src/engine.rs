//! Ablaufsteuerung: Spielphasen aus dem Client, Nachrichten sammeln, OCR, Bewertung.

use crate::claude;
use crate::config::{log, Config};
use crate::lcu::{self, Lcu};
use crate::ocr;
use crate::store::{self, Bewertung, Spiel};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Zustand {
    pub client_verbunden: bool,
    /// Rohe Phase aus dem Client, z. B. "InProgress".
    pub phase: String,
    pub ocr_soll: bool,
    pub ocr_status: String,
    pub bewertung_status: String,
    pub aktuell: Option<Spiel>,
    pub letztes: Option<Spiel>,
    /// Zuletzt erreichte Badges für den Hinweis im Overlay.
    pub meilenstein: Option<(String, Instant)>,
}

pub type Geteilt = Arc<Mutex<Zustand>>;

/// Alle Spiele, chronologisch. Spiele im Speicher sind aktueller als die Dateien.
pub fn alle_spiele_aktuell(geteilt: &Geteilt) -> Vec<Spiel> {
    let (aktuell, letztes) = {
        let z = geteilt.lock().unwrap();
        (z.aktuell.clone(), z.letztes.clone())
    };
    let mut spiele = store::alle_spiele();
    for s in [letztes, aktuell].into_iter().flatten() {
        spiele.retain(|x| x.id != s.id);
        spiele.push(s);
    }
    spiele.sort_by_key(|s| s.start_ms);
    spiele
}

/// Prüft alle 10 Sekunden, ob neue Badges erreicht wurden: Hinweis im Overlay und Badge-Bild.
pub fn meilenstein_schleife(port: u16, geteilt: Geteilt) {
    // Höchststand merken: Zahlen können kurz sinken (Nachbessern, Neubewertung), ein Badge zählt nur einmal.
    let mut vorher = crate::meilenstein::stand(&alle_spiele_aktuell(&geteilt));
    loop {
        std::thread::sleep(Duration::from_secs(10));
        let jetzt = crate::meilenstein::stand(&alle_spiele_aktuell(&geteilt));
        let neu = crate::meilenstein::neu_erreicht(&vorher, &jetzt);
        vorher = vorher.max(&jetzt);
        if neu.is_empty() {
            continue;
        }
        let text = neu.iter().map(|b| b.text()).collect::<Vec<_>>().join(" · ");
        log(&format!("Badge unlocked: {text}"));
        geteilt.lock().unwrap().meilenstein = Some((text, Instant::now()));
        let ordner = crate::bild::ordner().join("badges");
        let _ = std::fs::create_dir_all(&ordner);
        for b in neu {
            let datei = format!("toxicount_badge_{}.png", b.kennung());
            if let Err(e) = crate::bild::erzeugen(port, &format!("badge={}", b.kennung()), &ordner.join(&datei)) {
                log(&format!("Badge image failed ({datei}): {e}"));
            }
        }
    }
}

pub fn phase_text(phase: &str) -> &'static str {
    match phase {
        "" => "Client not running",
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

fn ist_ingame(phase: &str) -> bool {
    matches!(phase, "GameStart" | "InProgress" | "Reconnect")
}

fn gehoert_zum_spiel(phase: &str) -> bool {
    matches!(
        phase,
        "ChampSelect" | "GameStart" | "InProgress" | "Reconnect" | "WaitingForStats" | "PreEndOfGame" | "EndOfGame"
    )
}

/// Schließt das laufende Spiel ab und merkt es als "letztes".
/// Gibt die Spiel-ID zurück, wenn ein echtes Spiel (mit In-Game-Phase) endete.
fn abschliessen(z: &mut Zustand, war_ingame: bool) -> Option<String> {
    let Some(mut spiel) = z.aktuell.take() else { return None };
    spiel.ende_ms = Some(chrono::Local::now().timestamp_millis());
    if !war_ingame {
        spiel.ergebnis = Some("abgebrochen".into());
        if spiel.nachrichten.is_empty() {
            spiel.loeschen();
            return None;
        }
    }
    spiel.speichern();
    log(&format!("Game {} finished: {:?}, {} messages", spiel.id, spiel.ergebnis, spiel.nachrichten.len()));
    let id = war_ingame.then(|| spiel.id.clone());
    z.letztes = Some(spiel);
    id
}

/// Nach Spielende: auf die letzten Bewertungen warten, dann Spielkarte und Gesamtkarte als PNG speichern.
fn bilder_nach_spielende(port: u16, geteilt: Geteilt, id: String) {
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            let offen = {
                let z = geteilt.lock().unwrap();
                z.letztes.as_ref().filter(|s| s.id == id).map(|s| s.zaehler().offen).unwrap_or(0)
            };
            if offen == 0 {
                break;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        let ordner = crate::bild::ordner();
        for (abfrage, datei) in [(format!("spiel={id}"), format!("toxicount_{id}.png")), ("gesamt=1".to_string(), "toxicount_all_games.png".to_string())] {
            match crate::bild::erzeugen(port, &abfrage, &ordner.join(&datei)) {
                Ok(()) => log(&format!("Image saved: {datei}")),
                Err(e) => log(&format!("Image export failed ({datei}): {e}")),
            }
        }
    });
}

/// Ohne Aktivität seit dieser Zeit gilt ein offenes Spiel als verwaist.
const VERWAIST_MS: i64 = 20 * 60 * 1000;

fn letzte_aktivitaet(s: &Spiel) -> i64 {
    s.nachrichten.iter().map(|n| n.zeit_ms).max().unwrap_or(0).max(s.start_ms)
}

/// Schließt verwaiste offene Spiele früherer Sitzungen (z. B. nach einem Absturz).
fn verwaiste_schliessen() {
    let jetzt = chrono::Local::now().timestamp_millis();
    for mut s in store::alle_spiele() {
        if s.ende_ms.is_none() && letzte_aktivitaet(&s) < jetzt - VERWAIST_MS {
            s.ende_ms = Some(letzte_aktivitaet(&s));
            s.speichern();
            log(&format!("Closed stale open game {}", s.id));
        }
    }
}

/// Hauptschleife für den Client: Phasen und Client-Chat. Läuft im eigenen Thread.
pub fn client_schleife(cfg: Config, geteilt: Geteilt) {
    verwaiste_schliessen();
    let mut letzte_phase = String::new();
    let mut lcu: Option<Lcu> = None;
    let mut eigene_id = String::new();
    let mut war_ingame = false;
    let mut ergebnis_geholt = false;
    // Vom Autostart gestartet: beenden, wenn der League-Client eine Weile geschlossen ist.
    let auto = std::env::var("TOXICOUNT_AUTO").is_ok();
    let mut getrennt_seit: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_millis(1500));
        if lcu.is_none() {
            if let Some(ordner) = lcu::league_ordner(&cfg.league_ordner) {
                lcu = Lcu::verbinden(&ordner);
                if let Some(l) = &lcu {
                    eigene_id = l.eigene_id().unwrap_or_default();
                    log("Connected to the League client");
                }
            }
        }
        let phase = lcu.as_ref().and_then(|l| l.phase());
        let Some(phase) = phase else {
            if lcu.is_some() {
                log("Lost connection to the client");
            }
            lcu = None;
            let seit = *getrennt_seit.get_or_insert_with(Instant::now);
            let mut z = geteilt.lock().unwrap();
            // Client nach dem Spiel geschlossen (oder lange weg): Spiel trotzdem abschließen.
            let nach_spiel = matches!(letzte_phase.as_str(), "WaitingForStats" | "PreEndOfGame" | "EndOfGame");
            if z.aktuell.is_some() && (nach_spiel || seit.elapsed() > Duration::from_secs(600)) {
                if let Some(id) = abschliessen(&mut z, war_ingame) {
                    bilder_nach_spielende(cfg.port, geteilt.clone(), id);
                }
                letzte_phase.clear();
            }
            if auto && z.aktuell.is_none() && seit.elapsed() > Duration::from_secs(180) {
                log("League client closed, quitting (autostart)");
                std::process::exit(0);
            }
            z.client_verbunden = false;
            z.ocr_soll = false;
            z.phase.clear();
            continue;
        };
        let l = lcu.as_ref().unwrap();
        getrennt_seit = None;
        letzte_phase = phase.clone();

        // Ergebnis außerhalb der Sperre holen (Netzwerk).
        let ergebnis = if phase == "EndOfGame" && !ergebnis_geholt { l.ergebnis() } else { None };
        let nachrichten = if gehoert_zum_spiel(&phase) { l.spiel_nachrichten(&eigene_id) } else { Vec::new() };

        let mut z = geteilt.lock().unwrap();
        z.client_verbunden = true;
        z.phase = phase.clone();

        // Neues Champ Select nach einem fertigen Spiel: altes abschließen.
        if phase == "ChampSelect" && z.aktuell.as_ref().map(|s| s.ergebnis.is_some()).unwrap_or(false) {
            if let Some(id) = abschliessen(&mut z, true) {
                bilder_nach_spielende(cfg.port, geteilt.clone(), id);
            }
        }
        if gehoert_zum_spiel(&phase) {
            if z.aktuell.is_none() {
                // Tool während eines Spiels neu gestartet: offenes Spiel mit frischer Aktivität fortsetzen.
                let jetzt = chrono::Local::now().timestamp_millis();
                let offen = store::alle_spiele()
                    .into_iter()
                    .rev()
                    .find(|s| s.ende_ms.is_none() && letzte_aktivitaet(s) > jetzt - VERWAIST_MS);
                war_ingame = offen.is_some() && phase != "ChampSelect";
                ergebnis_geholt = false;
                match offen {
                    Some(s) if phase != "ChampSelect" => {
                        log(&format!("Resumed open game {}", s.id));
                        z.aktuell = Some(s);
                    }
                    _ => {
                        z.aktuell = Some(Spiel::neu());
                        log("New game started");
                    }
                }
            }
            if ist_ingame(&phase) {
                war_ingame = true;
            }
        } else if z.aktuell.is_some() {
            if let Some(id) = abschliessen(&mut z, war_ingame) {
                bilder_nach_spielende(cfg.port, geteilt.clone(), id);
            }
        }
        z.ocr_soll = ist_ingame(&phase);

        let Some(spiel) = z.aktuell.as_mut() else { continue };
        let mut geaendert = false;
        if let Some((sieg, champ, id)) = ergebnis {
            spiel.ergebnis = Some(if sieg { "sieg" } else { "niederlage" }.into());
            spiel.champion = champ;
            spiel.spiel_id = id;
            ergebnis_geholt = true;
            geaendert = true;
        }
        for n in nachrichten {
            // Alte Post-Game-Chats früherer Spiele ignorieren.
            if n.zeit_ms < spiel.start_ms - 120_000 || spiel.hat_schluessel(&n.id) {
                continue;
            }
            let absender = if n.eigene { "Me".to_string() } else { String::new() };
            spiel.hinzufuegen(n.id, n.zeit_ms, n.quelle, absender, n.text, n.eigene);
            geaendert = true;
        }
        if geaendert {
            spiel.speichern();
        }
    }
}

/// Liest im Spiel regelmäßig den Chat-Bereich per Texterkennung.
pub fn ocr_schleife(cfg: Config, geteilt: Geteilt) {
    if !cfg.ocr_aktiv {
        geteilt.lock().unwrap().ocr_status = "OCR off".into();
        return;
    }
    let leser = match ocr::Leser::neu(&cfg) {
        Ok(l) => l,
        Err(e) => {
            log(&e);
            geteilt.lock().unwrap().ocr_status = e;
            return;
        }
    };
    let mut fehler_gemeldet = false;
    let mut kandidaten_vorher: Vec<ocr::Zeile> = Vec::new();
    loop {
        std::thread::sleep(Duration::from_millis(cfg.ocr_intervall_ms.max(300)));
        if !geteilt.lock().unwrap().ocr_soll {
            geteilt.lock().unwrap().ocr_status = "OCR ready".into();
            continue;
        }
        let zeilen = match leser.lesen() {
            Ok(z) => {
                fehler_gemeldet = false;
                z
            }
            Err(e) => {
                if !fehler_gemeldet {
                    log(&format!("OCR error: {e}"));
                    fehler_gemeldet = true;
                }
                geteilt.lock().unwrap().ocr_status = format!("OCR error: {e}");
                continue;
            }
        };
        let mut z = geteilt.lock().unwrap();
        z.ocr_status = "OCR reading".into();
        let Some(spiel) = z.aktuell.as_mut() else { continue };
        if zeilen.is_empty() {
            continue;
        }
        let index: Vec<usize> =
            spiel.nachrichten.iter().enumerate().filter(|(_, n)| n.quelle == "ingame").map(|(i, _)| i).collect();
        let gespeichert: Vec<ocr::Zeile> = index
            .iter()
            .map(|&i| &spiel.nachrichten[i])
            .map(|n| ocr::Zeile { zeitstempel: String::new(), absender: n.absender.clone(), text: n.text.clone() })
            .collect();
        let abgleich = ocr::abgleichen(&gespeichert, &zeilen);
        // Vollständiger lesbare Texte übernehmen und neu bewerten lassen.
        let mut nachgebessert = false;
        for (gi, text) in abgleich.besser {
            let n = &mut spiel.nachrichten[index[gi]];
            n.text = text;
            n.bewertung = None;
            n.toxisch = false;
            n.uebersetzung = None;
            nachgebessert = true;
        }
        let kandidaten = abgleich.neue;
        let neue = ocr::bestaetigte(&kandidaten_vorher, &kandidaten);
        kandidaten_vorher = kandidaten;
        for zeile in &neue {
            let schluessel = format!(
                "ocr|{}|{}",
                zeile.zeitstempel,
                ocr::normalisieren(&format!("{}{}", zeile.absender, zeile.text))
            );
            let jetzt = chrono::Local::now().timestamp_millis();
            spiel.hinzufuegen(schluessel, jetzt, "ingame", zeile.absender.clone(), zeile.text.clone(), false);
        }
        if !neue.is_empty() || nachgebessert {
            spiel.speichern();
        }
    }
}

/// Bewertet offene Nachrichten gebündelt per Claude CLI.
pub fn bewertung_schleife(cfg: Config, geteilt: Geteilt) {
    let Some(cli) = claude::finden(&cfg.claude_pfad) else {
        let t = "Claude CLI not found (set claude_pfad in config.json)".to_string();
        log(&t);
        geteilt.lock().unwrap().bewertung_status = t;
        return;
    };
    log(&format!("Claude CLI: {}", cli.display()));
    geteilt.lock().unwrap().bewertung_status = "Rating ready".into();
    let mut versuche: HashMap<(String, u64), u32> = HashMap::new();
    let mut pause_bis = Instant::now();
    let mut letzte_archivpruefung = Instant::now() - Duration::from_secs(3600);
    loop {
        std::thread::sleep(Duration::from_secs(2));
        if Instant::now() < pause_bis {
            continue;
        }
        // 1. Offene Nachrichten aus laufendem und letztem Spiel.
        let (mut auftrag, mut aus_archiv): (Vec<(String, u64, claude::Eingabe)>, Option<Spiel>) = (Vec::new(), None);
        {
            let z = geteilt.lock().unwrap();
            for spiel in z.aktuell.iter().chain(z.letztes.iter()) {
                for n in spiel.nachrichten.iter().filter(|n| n.bewertung.is_none()) {
                    if auftrag.len() < 25 {
                        auftrag.push((spiel.id.clone(), n.uid, claude::Eingabe { quelle: n.quelle.clone(), text: n.text.clone() }));
                    }
                }
            }
        }
        // 2. Sonst gespeicherte Spiele mit offenen Nachrichten (z. B. nach einem CLI-Fehler).
        if auftrag.is_empty() && letzte_archivpruefung.elapsed() > Duration::from_secs(60) {
            letzte_archivpruefung = Instant::now();
            let (aktuell_id, letztes_id) = {
                let z = geteilt.lock().unwrap();
                (z.aktuell.as_ref().map(|s| s.id.clone()), z.letztes.as_ref().map(|s| s.id.clone()))
            };
            if let Some(spiel) = store::alle_spiele().into_iter().find(|s| {
                s.zaehler().offen > 0 && Some(&s.id) != aktuell_id.as_ref() && Some(&s.id) != letztes_id.as_ref()
            }) {
                for n in spiel.nachrichten.iter().filter(|n| n.bewertung.is_none()).take(25) {
                    auftrag.push((spiel.id.clone(), n.uid, claude::Eingabe { quelle: n.quelle.clone(), text: n.text.clone() }));
                }
                aus_archiv = Some(spiel);
            }
        }
        if auftrag.is_empty() {
            continue;
        }

        geteilt.lock().unwrap().bewertung_status = format!("Rating {} messages...", auftrag.len());
        let eingaben: Vec<claude::Eingabe> =
            auftrag.iter().map(|(_, _, e)| claude::Eingabe { quelle: e.quelle.clone(), text: e.text.clone() }).collect();
        let ergebnis = claude::bewerten(&cli, &cfg.claude_modell, &eingaben);
        let ergebnisse = match ergebnis {
            Ok(e) => e,
            Err(e) => {
                log(&format!("Rating failed: {e}"));
                let kurz = if e.contains("authenticate") || e.contains("login") {
                    "Claude token missing, see README (setup-token)".to_string()
                } else {
                    e
                };
                geteilt.lock().unwrap().bewertung_status = format!("Rating paused: {kurz}");
                pause_bis = Instant::now() + Duration::from_secs(30);
                continue;
            }
        };

        let anwenden = |spiel: &mut Spiel, versuche: &mut HashMap<(String, u64), u32>| {
            let mut geaendert = false;
            for ((sid, uid, _), erg) in auftrag.iter().zip(ergebnisse.iter()) {
                if *sid != spiel.id {
                    continue;
                }
                let Some(n) = spiel.nachrichten.iter_mut().find(|n| n.uid == *uid) else { continue };
                match erg {
                    Some(e) => {
                        n.bewertung = Some(e.bewertung);
                        n.toxisch = e.toxisch;
                        n.uebersetzung = e.uebersetzung.clone();
                        geaendert = true;
                    }
                    None => {
                        // Nach drei Versuchen ohne Antwort als neutral werten, sonst hängt die Schlange.
                        let v = versuche.entry((sid.clone(), *uid)).or_insert(0);
                        *v += 1;
                        if *v >= 3 {
                            n.bewertung = Some(Bewertung::Neutral);
                            geaendert = true;
                        }
                    }
                }
            }
            if geaendert {
                spiel.speichern();
            }
        };
        if let Some(mut spiel) = aus_archiv {
            anwenden(&mut spiel, &mut versuche);
        } else {
            let mut z = geteilt.lock().unwrap();
            let z = &mut *z;
            for spiel in z.aktuell.iter_mut().chain(z.letztes.iter_mut()) {
                anwenden(spiel, &mut versuche);
            }
        }
        geteilt.lock().unwrap().bewertung_status = "Rating ready".into();
    }
}
