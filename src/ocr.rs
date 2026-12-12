//! In-Game-Chat per Texterkennung (Windows.Media.Ocr).
//!
//! Es wird nur ein Bildschirmausschnitt abfotografiert (GDI), kein Zugriff auf das
//! Spiel selbst. Funktioniert im Randlos- oder Fenstermodus, nicht im exklusiven Vollbild.

use crate::config::{Bereich, Config};
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
use windows::core::HSTRING;

pub struct Leser {
    engine: OcrEngine,
    bereich: Bereich,
    schwelle: u8,
    debug: bool,
}

/// Eine Zeile, wie die Texterkennung sie liefert, mit Lage im Bild (Pixel).
#[derive(Debug, Clone)]
pub struct OcrZeile {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub h: f32,
}

/// Eine erkannte Chatzeile.
#[derive(Debug, Clone, PartialEq)]
pub struct Zeile {
    pub zeitstempel: String,
    pub absender: String,
    pub text: String,
}

impl Leser {
    pub fn neu(cfg: &Config) -> Result<Leser, String> {
        unsafe {
            // WinRT braucht eine initialisierte COM-Umgebung im Thread.
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let engine = if cfg.ocr_sprache.trim().is_empty() {
            OcrEngine::TryCreateFromUserProfileLanguages()
        } else {
            let sprache = windows::Globalization::Language::CreateLanguage(&HSTRING::from(cfg.ocr_sprache.trim()))
                .map_err(|e| e.to_string())?;
            OcrEngine::TryCreateFromLanguage(&sprache)
        }
        .map_err(|e| format!("OCR not available: {e}"))?;
        Ok(Leser { engine, bereich: cfg.ocr_bereich.clone(), schwelle: cfg.ocr_schwelle, debug: cfg.ocr_debug })
    }

    /// Nimmt den Chat-Bereich auf und liefert die erkannten Chatzeilen.
    pub fn lesen(&self) -> Result<Vec<Zeile>, String> {
        let texte = self.lesen_roh(&self.bereich)?;
        Ok(zeilen_lesen(&texte))
    }

    /// Erkannter Text eines Bereichs, Zeile für Zeile mit Position, ohne Chat-Zerlegung.
    pub fn lesen_roh(&self, bereich: &Bereich) -> Result<Vec<OcrZeile>, String> {
        let (b, h, pixel) = aufnehmen(bereich)?;
        let (b2, h2, bild) = vorbereiten(b, h, &pixel, self.schwelle);
        if self.debug {
            let ordner = crate::config::datenordner();
            let _ = std::fs::write(ordner.join("ocr_letztes.bmp"), bmp(b2, h2, &bild));
        }
        let writer = DataWriter::new().map_err(|e| e.to_string())?;
        writer.WriteBytes(&bild).map_err(|e| e.to_string())?;
        let puffer = writer.DetachBuffer().map_err(|e| e.to_string())?;
        let sb = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &puffer,
            BitmapPixelFormat::Bgra8,
            b2 as i32,
            h2 as i32,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(|e| e.to_string())?;
        let ergebnis = self.engine.RecognizeAsync(&sb).map_err(|e| e.to_string())?.join().map_err(|e| e.to_string())?;
        let mut texte = Vec::new();
        for zeile in ergebnis.Lines().map_err(|e| e.to_string())? {
            let text = zeile.Text().map_err(|e| e.to_string())?.to_string_lossy();
            // Position aus dem ersten Wort: x links, y oben, h Zeilenhöhe.
            let (mut x, mut y, mut h) = (0.0, 0.0, 0.0);
            if let Some(wort) = zeile.Words().map_err(|e| e.to_string())?.into_iter().next() {
                let r = wort.BoundingRect().map_err(|e| e.to_string())?;
                (x, y, h) = (r.X, r.Y, r.Height);
            }
            texte.push(OcrZeile { text, x, y, h });
        }
        let texte = lesereihenfolge(texte);
        if self.debug {
            let inhalt: Vec<String> = texte.iter().map(|z| format!("{:>5.0} {:>5.0} {:>3.0}  {}", z.x, z.y, z.h, z.text)).collect();
            let ordner = crate::config::datenordner();
            let _ = std::fs::write(ordner.join("ocr_letztes.txt"), inhalt.join("\n"));
            // Verlauf aller nicht leeren Aufnahmen zum Nachvollziehen.
            if !inhalt.is_empty() {
                use std::io::Write;
                let pfad = ordner.join("ocr_verlauf.txt");
                if std::fs::metadata(&pfad).map(|m| m.len() > 2_000_000).unwrap_or(false) {
                    let _ = std::fs::remove_file(&pfad);
                }
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(pfad) {
                    let _ = writeln!(f, "=== {}\n{}", chrono::Local::now().format("%H:%M:%S%.3f"), inhalt.join("\n"));
                }
            }
        }
        Ok(texte)
    }

    pub fn mit_debug(mut self) -> Self {
        self.debug = true;
        self
    }
}

/// Bildschirmausschnitt als BGRA-Pixel.
fn aufnehmen(bereich: &Bereich) -> Result<(u32, u32, Vec<u8>), String> {
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let x = (bereich.x * sw as f32) as i32;
        let y = (bereich.y * sh as f32) as i32;
        let b = ((bereich.breite * sw as f32) as i32).clamp(16, sw);
        let h = ((bereich.hoehe * sh as f32) as i32).clamp(16, sh);

        let dc_schirm = GetDC(None);
        if dc_schirm.is_invalid() {
            return Err("GetDC failed".into());
        }
        let dc_mem = CreateCompatibleDC(Some(dc_schirm));
        let bmp = CreateCompatibleBitmap(dc_schirm, b, h);
        let alt = SelectObject(dc_mem, bmp.into());
        let ok = BitBlt(dc_mem, 0, 0, b, h, Some(dc_schirm), x, y, SRCCOPY);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: b,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixel = vec![0u8; (b * h * 4) as usize];
        let zeilen = GetDIBits(dc_mem, bmp, 0, h as u32, Some(pixel.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        SelectObject(dc_mem, alt);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc_mem);
        ReleaseDC(None, dc_schirm);
        ok.map_err(|e| format!("BitBlt: {e}"))?;
        if zeilen == 0 {
            return Err("GetDIBits failed".into());
        }
        Ok((b as u32, h as u32, pixel))
    }
}

/// Doppelte Größe und optional Schwellwert: helle Schrift wird schwarz auf Weiß.
/// Die Texterkennung arbeitet mit dunkler Schrift auf hellem Grund deutlich besser.
fn vorbereiten(b: u32, h: u32, pixel: &[u8], schwelle: u8) -> (u32, u32, Vec<u8>) {
    let (b2, h2) = (b * 2, h * 2);
    let mut aus = vec![0u8; (b2 * h2 * 4) as usize];
    for y in 0..h2 {
        for x in 0..b2 {
            let q = (((y / 2) * b + (x / 2)) * 4) as usize;
            let z = ((y * b2 + x) * 4) as usize;
            let (bl, gr, rt) = (pixel[q], pixel[q + 1], pixel[q + 2]);
            if schwelle > 0 {
                let hell = bl.max(gr).max(rt);
                let v = if hell >= schwelle { 0 } else { 255 };
                aus[z] = v;
                aus[z + 1] = v;
                aus[z + 2] = v;
            } else {
                aus[z] = bl;
                aus[z + 1] = gr;
                aus[z + 2] = rt;
            }
            aus[z + 3] = 255;
        }
    }
    (b2, h2, aus)
}

/// Minimale BMP-Datei zum Ansehen der Aufnahme.
fn bmp(b: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let groesse = 54 + bgra.len() as u32;
    let mut d = Vec::with_capacity(groesse as usize);
    d.extend_from_slice(b"BM");
    d.extend_from_slice(&groesse.to_le_bytes());
    d.extend_from_slice(&[0; 4]);
    d.extend_from_slice(&54u32.to_le_bytes());
    d.extend_from_slice(&40u32.to_le_bytes());
    d.extend_from_slice(&(b as i32).to_le_bytes());
    d.extend_from_slice(&(-(h as i32)).to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&32u16.to_le_bytes());
    d.extend_from_slice(&[0; 24]);
    d.extend_from_slice(bgra);
    d
}

/// Zerlegt eine einzelne OCR-Zeile mit Text, z. B. `[12:34] [All] Name (Ahri): text`.
#[cfg(test)]
pub fn zeile_lesen(roh: &str) -> Option<Zeile> {
    kopf_lesen(roh).filter(|z| !z.text.is_empty())
}

/// Setzt die OCR-Zeilen eines Bildes zu Chat-Nachrichten zusammen.
/// Die Texterkennung liest Absender und Nachricht oft als zwei Zeilen
/// (`[Team] Name (Ahri):` und darunter `gg`), lange Nachrichten brechen um.
/// Folgezeilen ohne eigenen Absender werden an die Nachricht davor gehängt, aber nur,
/// wenn sie auch räumlich passen: in derselben Bildzeile rechts vom Absender oder
/// in der nächsten Bildzeile am linken Rand (Umbruch). Fehlt ein Absender, weil die
/// Erkennung ihn verschluckt hat, wird der verwaiste Text so verworfen statt angehängt.
pub fn zeilen_lesen(roh: &[OcrZeile]) -> Vec<Zeile> {
    let mut aus = Vec::new();
    let mut i = 0;
    while i < roh.len() {
        let Some(mut z) = kopf_lesen(&roh[i].text) else {
            i += 1;
            continue;
        };
        let kopf = &roh[i];
        let h = kopf.h.max(1.0);
        let mut letzte_y = kopf.y;
        let mut j = i + 1;
        while j < roh.len() && ist_folgezeile(&roh[j].text) {
            let f = &roh[j];
            let gleiche_reihe = (f.y - letzte_y).abs() < 0.6 * h && f.x > kopf.x;
            let umbruch = f.y - letzte_y >= 0.6 * h && f.y - letzte_y <= 1.9 * h && f.x <= kopf.x + 1.5 * h;
            if !gleiche_reihe && !umbruch {
                break;
            }
            letzte_y = f.y;
            let t = f.text.trim();
            if !z.text.is_empty() {
                z.text.push(' ');
            }
            // Ein Bruch innerhalb derselben Bildzeile entsteht durch eine Lücke: Der
            // Schimpfwortfilter von League blendet das Wort aus ("go ____ yourself").
            if gleiche_reihe {
                z.text.push_str(ZENSIERT);
                z.text.push(' ');
            }
            z.text.push_str(t);
            j += 1;
        }
        // Kopf ohne Text: ganz ausgeblendete Nachricht oder verschluckter Rest.
        if z.text.is_empty() {
            z.text = ZENSIERT.to_string();
        }
        aus.push(z);
        i = j;
    }
    aus
}

/// Liest eine Zeile aus `ocr_verlauf.txt` ("    x     y   h  Text") zurück.
pub fn verlauf_zeile(zeile: &str) -> Option<OcrZeile> {
    let mut teile = zeile.trim_start().splitn(4, char::is_whitespace).filter(|t| !t.is_empty());
    let x: f32 = teile.next()?.parse().ok()?;
    let rest = zeile.trim_start()[zeile.trim_start().find(char::is_whitespace)?..].trim_start();
    let (y_text, rest) = rest.split_once(char::is_whitespace)?;
    let rest = rest.trim_start();
    let (h_text, text) = rest.split_once(char::is_whitespace)?;
    let _ = teile;
    Some(OcrZeile { text: text.trim().to_string(), x, y: y_text.parse().ok()?, h: h_text.parse().ok()? })
}

/// Sortiert die Zeilen von oben nach unten und innerhalb einer Bildzeile von links
/// nach rechts. Die Texterkennung liefert sie nicht immer in dieser Reihenfolge.
fn lesereihenfolge(mut zeilen: Vec<OcrZeile>) -> Vec<OcrZeile> {
    zeilen.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut reihe = 0usize;
    let mut reihe_y = f32::MIN;
    let mut mit_reihe: Vec<(usize, OcrZeile)> = Vec::with_capacity(zeilen.len());
    for z in zeilen {
        if z.y - reihe_y > 0.5 * z.h.max(1.0) {
            reihe += 1;
            reihe_y = z.y;
        }
        mit_reihe.push((reihe, z));
    }
    mit_reihe.sort_by(|(ra, a), (rb, b)| ra.cmp(rb).then(a.x.total_cmp(&b.x)));
    mit_reihe.into_iter().map(|(_, z)| z).collect()
}

/// Platzhalter für ein vom Spiel ausgeblendetes Wort.
pub const ZENSIERT: &str = "[censored]";

/// Typische Teile von Systemmeldungen im Chat (Kills, Objekte, Hinweise).
const SYSTEMTEXTE: &[&str] = &[
    "has slain", "has been slain", "has crushed", "destroyed", "first blood", "executed", "shutdown",
    "participate in the game", "afk", "has left", "reconnected", "hat getötet", "zerstört", "ausgeführt",
    // Team- und Serienmeldungen
    "scored an ace", "team has", "killing spree", "rampage", "unstoppable", "dominating", "godlike",
    "legendary", "double kill", "triple kill", "quadra kill", "penta kill", "has taken", "turret plating",
    "minions have spawned", "welcome to summoner", "voted to surrender", "surrender vote", "has disconnected",
    "is respawning", "has been killed", "bounties", "are available", "will spawn", "has spawned",
];

/// Eine Fortsetzung hat keinen eigenen Absender und sieht nicht nach Systemmeldung aus
/// (Kills enthalten "(Champion)", Hinweise wie "AFK Warning:" einen Doppelpunkt).
fn ist_folgezeile(zeile: &str) -> bool {
    let t = zeile.trim();
    let klein = t.to_lowercase();
    // Reine Zahlen stammen aus der Spieloberfläche (Gold, Schaden), nicht aus dem Chat.
    // "o", "O", "l", "I" sind oft verlesene Ziffern ("1 ooo" = "1 000").
    let chattext = t.chars().any(|c| c.is_alphabetic() && !"oOlI".contains(c)) || t.chars().all(|c| c == '?' || c == '!');
    !t.is_empty()
        && chattext
        && kopf_lesen(t).is_none()
        && !t.starts_with('[')
        && !t.contains(['(', ')', ':'])
        && !SYSTEMTEXTE.iter().any(|s| klein.contains(s))
}

/// Erkennt den Kopf einer Chatzeile (Zeitstempel, Kanal, Absender). Der Text darf leer sein.
/// Zeilen ohne Absender (Kills, Systemmeldungen) liefern `None`.
fn kopf_lesen(roh: &str) -> Option<Zeile> {
    let mut rest = roh.trim();
    let mut zeitstempel = String::new();
    // Zeitstempel "[12:34]" (OCR liest Klammern manchmal als "(" oder "l").
    if let Some(r) = rest.strip_prefix(['[', '(']) {
        if let Some(ende) = r.find([']', ')']) {
            let innen = &r[..ende];
            if innen.len() <= 6 && innen.contains(':') && innen.chars().all(|c| c.is_ascii_digit() || c == ':' || c == ' ') {
                zeitstempel = innen.replace(' ', "");
                rest = r[ende + 1..].trim_start();
            }
        }
    }
    // Kanal "[All]", "[Alle]", "[Team]", "[Party]".
    let mut kanal_da = false;
    for kanal in ["[All]", "[Alle]", "[Team]", "[Party]", "(All)", "(Alle)", "(Team)"] {
        if rest.get(..kanal.len()).map(|k| k.eq_ignore_ascii_case(kanal)).unwrap_or(false) {
            rest = rest[kanal.len()..].trim_start();
            kanal_da = true;
            break;
        }
    }
    let doppelpunkt = rest.find(':')?;
    let absender = rest[..doppelpunkt].trim();
    let text = rest[doppelpunkt + 1..].trim();
    if absender.is_empty() || absender.chars().count() > 40 {
        return None;
    }
    // Nur Zeilen mit "(Champion)" vor dem Doppelpunkt, Zeitstempel oder Kanal akzeptieren,
    // damit Systemtexte mit Doppelpunkt ("AFK Warning: ...") nicht als Chat zählen.
    if zeitstempel.is_empty() && !kanal_da && !absender.ends_with(')') {
        return None;
    }
    Some(Zeile { zeitstempel, absender: absender.to_string(), text: text.to_string() })
}

/// Text ohne Zensur-Platzhalter, normalisiert.
fn kern(text: &str) -> String {
    normalisieren(&text.replace(ZENSIERT, ""))
}

/// Gleiche Chatzeile trotz Lesefehlern. Der Absender wird oft verstümmelt gelesen,
/// beim Ein- und Ausblenden des Chats ist der Text abgeschnitten, und hinter einem
/// zensierten Wort fehlt manchmal der Rest. Eine Zeile ohne lesbaren Text passt daher
/// zu jeder Zeile desselben Absenders.
pub fn gleiche_zeile(a: &Zeile, b: &Zeile) -> bool {
    if aehnlichkeit(&normalisieren(&a.absender), &normalisieren(&b.absender)) < 0.5 {
        return false;
    }
    let (ka, kb) = (kern(&a.text), kern(&b.text));
    if ka.is_empty() || kb.is_empty() {
        return true;
    }
    let kurz = ka.chars().count().min(kb.chars().count());
    if kurz >= 3 && (ka.starts_with(&kb) || kb.starts_with(&ka)) {
        return true;
    }
    aehnlichkeit(&ka, &kb) >= 0.8
}

/// Welche Zeilen des aktuellen Bildes neue Nachrichten sind.
///
/// Das Bild wird an den zuletzt gespeicherten Nachrichten ausgerichtet (längste
/// gemeinsame Folge, Lesefehler erlaubt). Neue Nachrichten erscheinen im Chat immer
/// unten. Deshalb zählen nur Zeilen nach der letzten passenden Zeile, und davon
/// nur so viele, wie es mehr sind als gespeicherte Nachrichten nach dieser Stelle
/// (die übrigen sind dieselben Nachrichten, nur verlesen). Fehlende, abgeschnittene
/// oder verstümmelte Zeilen mitten im Bild werden so nie als neu gezählt.
#[cfg(test)]
pub fn neue_zeilen(gespeichert: &[Zeile], jetzt: &[Zeile]) -> Vec<Zeile> {
    abgleichen(gespeichert, jetzt).neue
}

/// Ergebnis des Abgleichs eines Bildes mit den gespeicherten Nachrichten.
#[derive(Debug, Default)]
pub struct Abgleich {
    /// Neue Nachrichten unten im Chat.
    pub neue: Vec<Zeile>,
    /// Gespeicherte Nachrichten, deren Text jetzt vollständiger lesbar ist:
    /// (Index in `gespeichert`, besserer Text).
    pub besser: Vec<(usize, String)>,
}

/// Wie `neue_zeilen`, liefert zusätzlich Nachbesserungen: War eine Nachricht nur als
/// `[censored]` oder abgeschnitten gespeichert und zeigt das Bild jetzt mehr Text,
/// wird dieser übernommen.
pub fn abgleichen(gespeichert: &[Zeile], jetzt: &[Zeile]) -> Abgleich {
    let versatz = gespeichert.len().saturating_sub(40);
    let s = &gespeichert[versatz..];
    let (n, m) = (s.len(), jetzt.len());
    if m == 0 {
        return Abgleich::default();
    }
    let passt: Vec<Vec<bool>> = s.iter().map(|a| jetzt.iter().map(|b| gleiche_zeile(a, b)).collect()).collect();
    let mut dp = vec![vec![0u16; m + 1]; n + 1];
    for i in 1..=n {
        for j in 1..=m {
            let diagonal = if passt[i - 1][j - 1] { dp[i - 1][j - 1] + 1 } else { 0 };
            dp[i][j] = diagonal.max(dp[i - 1][j]).max(dp[i][j - 1]);
        }
    }
    // Vom Ende her die letzte nötige Übereinstimmung suchen. Bildzeilen werden zuerst
    // übersprungen, damit die jüngste gespeicherte Nachricht so früh wie möglich im Bild
    // verankert wird (zwei gleiche "you" hintereinander zählen dann richtig).
    let (mut i, mut j) = (n, m);
    let mut paare = Vec::new();
    while i > 0 && j > 0 {
        if dp[i][j - 1] == dp[i][j] {
            j -= 1;
        } else if dp[i - 1][j] == dp[i][j] {
            i -= 1;
        } else {
            paare.push((i - 1, j - 1));
            i -= 1;
            j -= 1;
        }
    }
    let neue = match paare.first() {
        // Nichts passt: Chat war ausgeblendet, alles im Bild ist neu.
        None => jetzt.to_vec(),
        // Bildzeilen nach dem Anker der Reihe nach mit den gespeicherten Nachrichten nach
        // dem Anker vergleichen: Passende sind alt, der Rest ist neu. Verlesene Zeilen,
        // die dabei fälschlich als neu gelten, fängt die Bestätigung über zwei Bilder ab.
        Some(&(si, cj)) => {
            let rest = &s[si + 1..];
            let mut p = 0;
            let mut neu = Vec::new();
            for zeile in &jetzt[cj + 1..] {
                match (p..rest.len()).find(|&k| gleiche_zeile(&rest[k], zeile)) {
                    Some(k) => p = k + 1,
                    None => neu.push(zeile.clone()),
                }
            }
            neu
        }
    };
    let besser = paare
        .iter()
        .filter_map(|&(si, cj)| {
            let (alt, neu) = (kern(&s[si].text), kern(&jetzt[cj].text));
            // Ein vorhandenes "[censored]" vor echtem Text nicht durch eine Lesart ohne Lücke ersetzen.
            let zensur_bleibt = alt.is_empty() || jetzt[cj].text.starts_with(ZENSIERT) == s[si].text.starts_with(ZENSIERT);
            let vollstaendiger = !neu.is_empty() && neu.len() > alt.len() && neu.starts_with(&alt) && zensur_bleibt;
            vollstaendiger.then(|| (versatz + si, jetzt[cj].text.clone()))
        })
        .collect();
    Abgleich { neue, besser }
}

/// Neue Zeilen zählen erst, wenn sie auch im vorigen Bild schon neu waren.
/// Das filtert einmalige Lesefehler heraus, kostet aber eine Aufnahme Verzögerung.
pub fn bestaetigte(kandidaten_vorher: &[Zeile], neue: &[Zeile]) -> Vec<Zeile> {
    let mut frei = vec![true; kandidaten_vorher.len()];
    neue.iter()
        .filter(|n| match (0..kandidaten_vorher.len()).find(|&i| frei[i] && gleiche_zeile(&kandidaten_vorher[i], n)) {
            Some(i) => {
                frei[i] = false;
                true
            }
            None => false,
        })
        .cloned()
        .collect()
}

/// Vergleichsschlüssel: nur Kleinbuchstaben und Ziffern.
pub fn normalisieren(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Ähnlichkeit 0.0 bis 1.0 (Levenshtein), um OCR-Lesefehler derselben Zeile zu erkennen.
pub fn aehnlichkeit(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut vorher: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut aktuell = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let kosten = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            aktuell[j] = (vorher[j] + 1).min(aktuell[j - 1] + 1).min(vorher[j - 1] + kosten);
        }
        vorher = aktuell;
    }
    1.0 - vorher[b.len()] as f32 / a.len().max(b.len()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeilen() {
        assert_eq!(
            zeile_lesen("[12:34] [All] Kevin (Ahri): gg ez noobs"),
            Some(Zeile { zeitstempel: "12:34".into(), absender: "Kevin (Ahri)".into(), text: "gg ez noobs".into() })
        );
        assert_eq!(zeile_lesen("Kevin (Ahri): drag 1 min").map(|z| z.text), Some("drag 1 min".into()));
        assert_eq!(zeile_lesen("Kevin has slain Tom for first blood!"), None);
        assert_eq!(zeile_lesen("Drache: 1:20"), None);
        assert_eq!(zeile_lesen("[03:10] Tom (Lux): sry").map(|z| z.zeitstempel), Some("03:10".into()));
    }

    /// Echte OCR-Ausgabe aus einem Custom Game am 2026-12-12.
    #[test]
    fn zweizeilig_aus_dem_spiel() {
        // (Text, x, Reihe). Zeilenhöhe 20 px.
        let o = |t: &str, x: f32, reihe: f32| OcrZeile { text: t.into(), x, y: reihe * 24.0, h: 20.0 };
        let roh = vec![
            o("Type {help for a list of commands", 0.0, 0.0),
            o("AFK Warning: You must become active and participate in the game or you will be marked", 0.0, 1.0),
            o("[Team] Shaclowns (Akshan):", 0.0, 2.0),
            o("you", 330.0, 2.0),
            o("[Team] Shaclown kshan):", 0.0, 3.0),
            o("you", 330.0, 3.0),
            o("[Team] Shaclowns (Akshan): gg", 0.0, 4.0),
            o("Kevin (Ahri): das ist eine lange Nachricht die", 0.0, 5.0),
            o("umbricht", 2.0, 6.0),
        ];
        let z = zeilen_lesen(&roh);
        let texte: Vec<&str> = z.iter().map(|z| z.text.as_str()).collect();
        assert_eq!(texte, ["[censored] you", "[censored] you", "gg", "das ist eine lange Nachricht die umbricht"]);
    }

    /// "go fuck yourself" mit Schimpfwortfilter, echte Lage aus dem Spiel.
    #[test]
    fn zensiertes_wort() {
        let o = |t: &str, x: f32, y: f32| OcrZeile { text: t.into(), x, y, h: 34.0 };
        let roh = vec![
            o("[Team] Shaclowns (Akshan): go", 174.0, 186.0),
            o("yoursefl", 724.0, 186.0),
            o("[Team] Shaclowns (Akshan):", 174.0, 362.0),
            o("yourself", 678.0, 362.0),
        ];
        let texte: Vec<String> = zeilen_lesen(&roh).into_iter().map(|z| z.text).collect();
        assert_eq!(texte, ["go [censored] yoursefl", "[censored] yourself"]);
    }

    /// Falsche Reihenfolge und Systemtexte aus dem Spiel am 2026-12-12.
    #[test]
    fn systemtexte_nicht_anhaengen() {
        let o = |t: &str, x: f32, reihe: f32| OcrZeile { text: t.into(), x, y: reihe * 24.0, h: 20.0 };
        let roh = lesereihenfolge(vec![
            o("[Team] Shaclowns (Akshan): gg", 0.0, 2.0),
            o("AFK Warning: You must become active", 0.0, 0.0),
            o("and participate in the game or you will be marked", 0.0, 1.0),
            o("ShaclowßAk5han) has crushed the Eye of the", 0.0, 3.0),
            o("Herald", 0.0, 4.0),
        ]);
        let texte: Vec<String> = zeilen_lesen(&roh).into_iter().map(|z| z.text).collect();
        assert_eq!(texte, ["gg"]);
    }

    #[test]
    fn ace_meldung_nicht_anhaengen() {
        // Aufnahme aus dem Spiel: Absender verschluckt, darunter die Ace-Meldung.
        let o = |t: &str, x: f32, y: f32, h: f32| OcrZeile { text: t.into(), x, y, h };
        let roh = lesereihenfolge(vec![
            o("[Team] Shaclowns (Akshan): are you smurfing?", 172.0, 316.0, 34.0),
            o("Ally team has scored an ace!", 172.0, 360.0, 36.0),
            o("[Team] Shaclowns (Akshan): gg", 172.0, 404.0, 34.0),
            o("Shaclowns (Akshan): smurf?", 172.0, 448.0, 34.0),
            o("Ally team has scored an ace!", 172.0, 480.0, 26.0),
        ]);
        let texte: Vec<String> = zeilen_lesen(&roh).into_iter().map(|z| z.text).collect();
        assert_eq!(texte, ["are you smurfing?", "gg", "smurf?"]);
    }

    #[test]
    fn nachbessern() {
        let s = vec![z("A (Lux)", "you bastard"), z("A (Lux)", "[censored]")];
        let bild = vec![z("A (Lux)", "you bastard"), z("A (Lux)", "gj")];
        let a = abgleichen(&s, &bild);
        assert!(a.neue.is_empty());
        assert_eq!(a.besser, [(1, "gj".to_string())]);
        // Zahlen aus der Oberfläche werden nicht angehängt.
        let o = |t: &str, x: f32| OcrZeile { text: t.into(), x, y: 0.0, h: 34.0 };
        let roh = vec![o("[Team] A (Lux): you bastard", 174.0), o("1100", 900.0), o("1 ooo", 1000.0)];
        assert_eq!(zeilen_lesen(&roh)[0].text, "you bastard");
    }

    #[test]
    fn erst_im_zweiten_bild_zaehlen() {
        let a = z("Kevin (Ahri)", "gg");
        let muell = z("Kevin (Ahri)", "gq and partic");
        assert!(bestaetigte(&[], &[a.clone()]).is_empty());
        assert_eq!(bestaetigte(&[a.clone()], &[a.clone()]).len(), 1);
        assert!(bestaetigte(&[muell], &[a.clone()]).is_empty());
    }

    /// Verschluckte Kopfzeile: das verwaiste "you" darf nicht an die Nachricht davor.
    #[test]
    fn verschluckter_absender() {
        let o = |t: &str, x: f32, reihe: f32| OcrZeile { text: t.into(), x, y: reihe * 24.0, h: 20.0 };
        let roh = vec![
            o("[Team] Shaclowns (Akshan):", 0.0, 2.0),
            o("you", 330.0, 2.0),
            o("you", 330.0, 3.0),
        ];
        let texte: Vec<String> = zeilen_lesen(&roh).into_iter().map(|z| z.text).collect();
        assert_eq!(texte, ["[censored] you"]);
    }

    fn z(absender: &str, text: &str) -> Zeile {
        Zeile { zeitstempel: String::new(), absender: absender.into(), text: text.into() }
    }

    #[test]
    fn neue_zeilen_erkennen() {
        let a = z("Shaclowns (Akshan)", "you");
        let a_verlesen = z("Shaclown kshan)", "you");
        let b = z("Shaclowns (Akshan)", "gg");
        let c = z("Kevin (Ahri)", "drag 1 min");
        let anzahl = |g: &[Zeile], j: &[Zeile]| neue_zeilen(g, j).len();
        // Zweites "you" ist neu, nicht doppelt.
        assert_eq!(anzahl(&[a.clone()], &[a.clone(), a_verlesen.clone()]), 1);
        // Normales Weiterscrollen.
        assert_eq!(neue_zeilen(&[a.clone(), a.clone(), b.clone()], &[a.clone(), b.clone(), c.clone()]), [c.clone()]);
        // Nichts Neues, Lesefehler im Absender.
        assert_eq!(anzahl(&[a.clone(), b.clone()], &[a_verlesen.clone(), b.clone()]), 0);
        // Oben ausgeblendet.
        assert_eq!(anzahl(&[a.clone(), b.clone(), c.clone()], &[c.clone()]), 0);
        // Chat war ganz weg, neue Nachricht allein.
        assert_eq!(anzahl(&[a.clone(), b.clone()], &[c.clone()]), 1);
        // Eine Zeile im Bild verschluckt, danach wieder da: keine Doppelten.
        assert_eq!(anzahl(&[a.clone(), b.clone(), c.clone()], &[a.clone(), c.clone()]), 0);
        assert_eq!(anzahl(&[a.clone(), b.clone(), c.clone()], &[a.clone(), b.clone(), c.clone()]), 0);
        // Chat wieder geöffnet, voller Verlauf.
        assert_eq!(anzahl(&[a.clone(), a.clone(), b.clone(), c.clone()], &[a.clone(), a.clone(), b.clone(), c.clone()]), 0);
    }

    #[test]
    fn aehnlich() {
        assert!(aehnlichkeit("kevinahriggeznoobs", "kevlnahriggeznoobs") > 0.9);
        assert!(aehnlichkeit("abc", "xyz") < 0.1);
    }
}
