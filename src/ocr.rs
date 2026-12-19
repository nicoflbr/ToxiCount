//! In-game chat via text recognition (Windows.Media.Ocr).
//!
//! Only a part of the screen is captured (GDI), there is no access to the game itself.
//! Works in borderless or windowed mode, not in exclusive fullscreen.

use crate::config::{Config, Region};
use windows::core::HSTRING;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

pub struct Reader {
    engine: OcrEngine,
    threshold: u8,
    debug: bool,
    /// Also save the captured image (7 MB each time), only for the check modes.
    save_image: bool,
}

/// A line as returned by the text recognition, with its position in the image (pixels).
#[derive(Debug, Clone)]
pub struct OcrLine {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub h: f32,
}

/// A recognized chat line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub timestamp: String,
    pub sender: String,
    pub text: String,
    /// Chat channel if it was readable: "all" (everyone, also the enemies) or "team".
    pub channel: String,
}

impl Reader {
    pub fn new(cfg: &Config) -> Result<Reader, String> {
        unsafe {
            // WinRT needs an initialized COM environment in the thread.
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let engine = if cfg.ocr_language.trim().is_empty() {
            OcrEngine::TryCreateFromUserProfileLanguages()
        } else {
            let language = windows::Globalization::Language::CreateLanguage(&HSTRING::from(cfg.ocr_language.trim()))
                .map_err(|e| e.to_string())?;
            OcrEngine::TryCreateFromLanguage(&language)
        }
        .map_err(|e| format!("OCR not available: {e}"))?;
        Ok(Reader { engine, threshold: cfg.ocr_threshold, debug: cfg.ocr_debug, save_image: false })
    }

    /// Recognized text of a region, line by line with position, without chat parsing.
    pub fn read_raw(&self, region: &Region) -> Result<Vec<OcrLine>, String> {
        let (w, h, pixels) = capture(region)?;
        let (w2, h2, image) = prepare(w, h, &pixels, self.threshold);
        if self.save_image {
            let dir = crate::config::data_dir();
            let _ = std::fs::write(dir.join("ocr_last.bmp"), bmp(w2, h2, &image));
        }
        let writer = DataWriter::new().map_err(|e| e.to_string())?;
        writer.WriteBytes(&image).map_err(|e| e.to_string())?;
        let buffer = writer.DetachBuffer().map_err(|e| e.to_string())?;
        let sb = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            w2 as i32,
            h2 as i32,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(|e| e.to_string())?;
        let result = self.engine.RecognizeAsync(&sb).map_err(|e| e.to_string())?.join().map_err(|e| e.to_string())?;
        let mut lines = Vec::new();
        for line in result.Lines().map_err(|e| e.to_string())? {
            let text = line.Text().map_err(|e| e.to_string())?.to_string_lossy();
            // Position from the first word: x left, y top, h line height.
            let (mut x, mut y, mut h) = (0.0, 0.0, 0.0);
            if let Some(word) = line.Words().map_err(|e| e.to_string())?.into_iter().next() {
                let r = word.BoundingRect().map_err(|e| e.to_string())?;
                (x, y, h) = (r.X, r.Y, r.Height);
            }
            lines.push(OcrLine { text, x, y, h });
        }
        let lines = reading_order(lines);
        if self.debug {
            let content: Vec<String> = lines.iter().map(|l| format!("{:>5.0} {:>5.0} {:>3.0}  {}", l.x, l.y, l.h, l.text)).collect();
            let dir = crate::config::data_dir();
            let _ = std::fs::write(dir.join("ocr_last.txt"), content.join("\n"));
            // History of all non-empty captures, for tracing problems.
            if !content.is_empty() {
                use std::io::Write;
                let path = dir.join("ocr_history.txt");
                rotate(&path, &dir.join("ocr_history.old.txt"), 2_000_000);
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                    let _ = writeln!(f, "=== {}\n{}", chrono::Local::now().format("%H:%M:%S%.3f"), content.join("\n"));
                }
            }
        }
        Ok(lines)
    }

    pub fn with_debug(mut self) -> Self {
        self.debug = true;
        self.save_image = true;
        self
    }
}

/// Moves a file that has grown beyond `max` bytes to `old`, replacing the one kept there.
fn rotate(path: &std::path::Path, old: &std::path::Path, max: u64) {
    if std::fs::metadata(path).map(|m| m.len() > max).unwrap_or(false) {
        let _ = std::fs::rename(path, old);
    }
}

/// Part of the screen as BGRA pixels.
fn capture(region: &Region) -> Result<(u32, u32, Vec<u8>), String> {
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let x = (region.x * sw as f32) as i32;
        let y = (region.y * sh as f32) as i32;
        let w = ((region.width * sw as f32) as i32).clamp(16, sw);
        let h = ((region.height * sh as f32) as i32).clamp(16, sh);

        let dc_screen = GetDC(None);
        if dc_screen.is_invalid() {
            return Err("GetDC failed".into());
        }
        let dc_mem = CreateCompatibleDC(Some(dc_screen));
        let bmp = CreateCompatibleBitmap(dc_screen, w, h);
        let old = SelectObject(dc_mem, bmp.into());
        let ok = BitBlt(dc_mem, 0, 0, w, h, Some(dc_screen), x, y, SRCCOPY);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let rows = GetDIBits(dc_mem, bmp, 0, h as u32, Some(pixels.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        SelectObject(dc_mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc_mem);
        ReleaseDC(None, dc_screen);
        ok.map_err(|e| format!("BitBlt: {e}"))?;
        if rows == 0 {
            return Err("GetDIBits failed".into());
        }
        Ok((w as u32, h as u32, pixels))
    }
}

/// Double size and optional threshold: bright text becomes black on white.
/// The text recognition works much better with dark text on a light background.
fn prepare(w: u32, h: u32, pixels: &[u8], threshold: u8) -> (u32, u32, Vec<u8>) {
    let (w2, h2) = (w * 2, h * 2);
    let mut out = vec![0u8; (w2 * h2 * 4) as usize];
    for y in 0..h2 {
        for x in 0..w2 {
            let src = (((y / 2) * w + (x / 2)) * 4) as usize;
            let dst = ((y * w2 + x) * 4) as usize;
            let (b, g, r) = (pixels[src], pixels[src + 1], pixels[src + 2]);
            if threshold > 0 {
                let bright = b.max(g).max(r);
                let v = if bright >= threshold { 0 } else { 255 };
                out[dst] = v;
                out[dst + 1] = v;
                out[dst + 2] = v;
            } else {
                out[dst] = b;
                out[dst + 1] = g;
                out[dst + 2] = r;
            }
            out[dst + 3] = 255;
        }
    }
    (w2, h2, out)
}

/// Minimal BMP file for viewing the capture.
fn bmp(w: u32, h: u32, bgra: &[u8]) -> Vec<u8> {
    let size = 54 + bgra.len() as u32;
    let mut d = Vec::with_capacity(size as usize);
    d.extend_from_slice(b"BM");
    d.extend_from_slice(&size.to_le_bytes());
    d.extend_from_slice(&[0; 4]);
    d.extend_from_slice(&54u32.to_le_bytes());
    d.extend_from_slice(&40u32.to_le_bytes());
    d.extend_from_slice(&(w as i32).to_le_bytes());
    d.extend_from_slice(&(-(h as i32)).to_le_bytes());
    d.extend_from_slice(&1u16.to_le_bytes());
    d.extend_from_slice(&32u16.to_le_bytes());
    d.extend_from_slice(&[0; 24]);
    d.extend_from_slice(bgra);
    d
}

/// Parses a line from `ocr_history.txt` ("    x     y   h  text") back.
pub fn history_line(line: &str) -> Option<OcrLine> {
    let mut parts = line.split_whitespace();
    let x: f32 = parts.next()?.parse().ok()?;
    let y: f32 = parts.next()?.parse().ok()?;
    let h: f32 = parts.next()?.parse().ok()?;
    let text = parts.collect::<Vec<_>>().join(" ");
    Some(OcrLine { text, x, y, h })
}

/// Sorts the lines from top to bottom and within one image row from left to right.
/// The text recognition does not always return them in this order.
pub fn reading_order(mut lines: Vec<OcrLine>) -> Vec<OcrLine> {
    lines.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut row = 0usize;
    let mut row_y = f32::MIN;
    let mut with_row: Vec<(usize, OcrLine)> = Vec::with_capacity(lines.len());
    for l in lines {
        if l.y - row_y > 0.5 * l.h.max(1.0) {
            row += 1;
            row_y = l.y;
        }
        with_row.push((row, l));
    }
    with_row.sort_by(|(ra, a), (rb, b)| ra.cmp(rb).then(a.x.total_cmp(&b.x)));
    with_row.into_iter().map(|(_, l)| l).collect()
}

/// Placeholder for a word hidden by the game.
pub const CENSORED: &str = "[censored]";

/// Common chat words in which the recognition reads "t" as "c" (League's font), whole words only.
/// Left out on purpose: "noc" (Nocturne) and other readings that are words themselves.
const MISREADS: &[(&str, &str)] = &[
    ("cy", "ty"), ("donc", "dont"), ("don'c", "don't"), ("doesnc", "doesnt"), ("didnc", "didnt"), ("isnc", "isnt"),
    ("wonc", "wont"), ("canc", "cant"), ("can'c", "can't"), ("cype", "type"), ("thac", "that"), ("whac", "what"),
    ("jusc", "just"), ("bcw", "btw"),
];

/// Corrects `MISREADS` and keeps the case. "donc" is also French ("so"), so it only becomes
/// "dont" next to an English word and without a French one.
pub fn fix_misreads(text: &str) -> String {
    const ENGLISH: &[&str] = &["i", "you", "u", "we", "they", "he", "she", "it", "the", "to", "my", "this", "that", "and", "if", "in", "is", "pls", "please", "why", "just"];
    const FRENCH: &[&str] = &["je", "tu", "il", "elle", "nous", "vous", "ils", "est", "c'est", "pas", "le", "la", "les", "un", "une", "des", "et", "que", "qui", "mais", "ca", "ça", "va", "faut", "moi", "toi", "j'ai", "du", "de"];
    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let has = |list: &[&str]| text.split_whitespace().any(|w| list.contains(&bare(w).as_str()));
    let mut out = String::with_capacity(text.len());
    for part in text.split_inclusive(char::is_whitespace) {
        let word = part.trim_matches(|c: char| !c.is_alphanumeric());
        let lower = word.to_lowercase();
        let hit = MISREADS.iter().find(|(wrong, _)| *wrong == lower);
        match hit {
            Some((wrong, right)) if *wrong != "donc" || (has(ENGLISH) && !has(FRENCH)) => {
                // Wrong and right have the same length: only the changed letters are replaced.
                let fixed: String = word
                    .chars()
                    .zip(wrong.chars().zip(right.chars()))
                    .map(|(c, (w, r))| if w == r { c } else if c.is_uppercase() { r.to_ascii_uppercase() } else { r })
                    .collect();
                out.push_str(&part.replacen(word, &fixed, 1));
            }
            _ => out.push_str(part),
        }
    }
    out
}

/// Player name of a sender like "Shaclowns (Shaco)", normalized.
pub fn sender_name(sender: &str) -> String {
    let name = match sender.rfind('(') {
        Some(i) if i > 0 => &sender[..i],
        _ => sender,
    };
    normalize(name)
}

/// Champion of a sender like "Shaclowns (Shaco)", normalized; empty without one.
pub fn sender_champion(sender: &str) -> String {
    match (sender.rfind('('), sender.trim_end().ends_with(')')) {
        (Some(i), true) => normalize(&sender[i + 1..]),
        _ => String::new(),
    }
}

/// Folds letters the text recognition mixes up ("ShacIowns", "Shac1owns", "Shaclowns"),
/// for comparing names. Expects normalized text.
pub fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'i' | '1' | '|' | '!' | 'í' | 'ì' => 'l',
            '0' | 'ö' | 'ó' | 'ò' => 'o',
            'ü' | 'ú' => 'u',
            'ä' | 'á' | 'à' => 'a',
            c => c,
        })
        .collect()
}

/// Whether an OCR sender is the player themself. Reading errors are tolerated.
pub fn is_own_sender(sender: &str, own_name: &str) -> bool {
    let (s, o) = (fold(&sender_name(sender)), fold(&normalize(own_name)));
    if s.is_empty() || o.is_empty() {
        return false;
    }
    s == o || (s.chars().count() >= 4 && similarity(&s, &o) >= 0.75)
}

/// Replaces a misread or cut off sender by the known sender it stands for, so the line is
/// recognized as the same player: "ffer (Cassiopeia)", "atn] ScoobySniffer (Cassiopeia)",
/// "KingDeko (Malphice)", "öbySniffer (Cassiopeia)", "Shaclowli (Shaco)". The champion is
/// the strongest hint, as every champion is in a game only once. `None`: no clear match.
pub fn repair_sender(sender: &str, known: &[String]) -> Option<String> {
    if known.iter().any(|k| k == sender) {
        return None;
    }
    let (name, champ) = (fold(&sender_name(sender)), fold(&sender_champion(sender)));
    let fits = |k: &String| {
        let (kn, kc) = (fold(&sender_name(k)), fold(&sender_champion(k)));
        if kn.is_empty() {
            return false;
        }
        let name_fits = !name.is_empty() && (kn.contains(&name) || name.contains(&kn) || similarity(&name, &kn) >= 0.6);
        let champ_fits = champ.chars().count() >= 3 && !kc.is_empty() && similarity(&champ, &kc) >= 0.75;
        // Same champion and the name fits or is cut off to nearly nothing, or a long name that
        // is clearly the same (champion part garbled).
        (champ_fits && (name.chars().count() < 3 || name_fits))
            || (name.chars().count() >= 5 && (name.contains(&kn) || similarity(&name, &kn) >= 0.75))
    };
    // `known` is ordered by how often a spelling was read, so the first hit is the best one.
    let mut hits = known.iter().filter(|k| fits(k));
    let first = hits.next()?;
    // Two different players fit: better keep the reading than guess.
    let same_player = |a: &String, b: &String| {
        let (ca, cb) = (fold(&sender_champion(a)), fold(&sender_champion(b)));
        (!ca.is_empty() && !cb.is_empty() && similarity(&ca, &cb) >= 0.75)
            || similarity(&fold(&sender_name(a)), &fold(&sender_name(b))) >= 0.75
    };
    if hits.any(|k| !same_player(k, first)) {
        return None;
    }
    Some(first.clone())
}

/// Distinct senders of the stored messages, the most often read spelling first.
pub fn known_senders(stored: &[Line]) -> Vec<String> {
    let mut count: Vec<(String, usize)> = Vec::new();
    for l in stored {
        match count.iter_mut().find(|(s, _)| *s == l.sender) {
            Some((_, n)) => *n += 1,
            None => count.push((l.sender.clone(), 1)),
        }
    }
    count.sort_by(|a, b| b.1.cmp(&a.1));
    count.into_iter().map(|(s, _)| s).filter(|s| !s.is_empty()).collect()
}

/// Removes text that leaked in from the next line behind a gap: "gg [censored] COMMON",
/// "LEAVE HIM OMG [censored] Stizza90", "mb sry [censored] Sh" (start of a sender name).
/// A `[censored]` at the very end stays, it is usually a real filtered word.
pub fn strip_leaked_tail(text: &str, senders: &[String]) -> String {
    let mut t = text.trim().to_string();
    loop {
        let Some(i) = t.rfind(CENSORED) else { break };
        let tail = t[i + CENSORED.len()..].trim();
        let one_word = !tail.is_empty() && !tail.contains(char::is_whitespace);
        let key = normalize(tail);
        // Words that typically follow a filtered swear word are never taken for a name.
        const OBJECTS: &[&str] = &["u", "you", "ya", "me", "it", "off", "up", "him", "her", "them", "yourself", "urself", "ur", "this", "that", "dich", "du"];
        let leaked = one_word
            && (key == "common"
                || (key.chars().count() >= 2 && !OBJECTS.contains(&key.as_str()) && senders.iter().any(|s| s.len() >= 3 && (s.starts_with(&key) || key.starts_with(s.as_str())))));
        if !leaked || t[..i].trim().is_empty() {
            break;
        }
        t = t[..i].trim_end().trim_end_matches(['.', ',']).trim_end().to_string();
    }
    t
}

/// Text without censor placeholders, normalized.
/// The part of `new` behind the text of `old` (raw texts; `new` is a longer reading of `old`).
fn added_part<'a>(old: &str, new: &'a str) -> &'a str {
    let old = old.trim_end();
    if let Some(rest) = new.strip_prefix(old) {
        return rest;
    }
    let k = old.chars().count();
    new.char_indices().nth(k).map(|(i, _)| &new[i..]).unwrap_or("")
}

/// A longer reading of a stored line counts only if the added text looks like the rest of the
/// message and not like reading noise: no recognition gap ("[censored]" followed by whatever
/// leaked in), no stray symbols ("•"), and not just lone letters or digits ("lol V", "me P").
fn plausible_extension(old: &str, new: &str) -> bool {
    let added = added_part(old, new);
    if added.contains(CENSORED) {
        return false;
    }
    if added.chars().any(|c| !(c.is_alphanumeric() || c.is_whitespace() || ".,!?'\"-:;()%/+&#".contains(c))) {
        return false;
    }
    let words: Vec<&str> = added.split_whitespace().collect();
    // A new word after a space: lone single characters are noise ("9", "P"), a real word is not.
    if added.starts_with(char::is_whitespace) && words.iter().all(|w| w.chars().count() < 2) {
        return false;
    }
    true
}

fn core(text: &str) -> String {
    normalize(&text.replace(CENSORED, ""))
}

/// Same chat line despite reading errors. The sender is often read mangled, the text is
/// cut off while the chat fades in and out, and the rest behind a censored word is
/// sometimes missing. A line without readable text therefore matches any line of the
/// same sender.
pub fn same_line(a: &Line, b: &Line) -> bool {
    if similarity(&normalize(&a.sender), &normalize(&b.sender)) < 0.5 {
        return false;
    }
    let (ca, cb) = (core(&a.text), core(&b.text));
    if ca.is_empty() || cb.is_empty() {
        return true;
    }
    let shorter = ca.chars().count().min(cb.chars().count());
    if shorter >= 3 && (ca.starts_with(&cb) || cb.starts_with(&ca)) {
        return true;
    }
    similarity(&ca, &cb) >= 0.8
}

/// A second reading of an already stored line, for the safety net shortly after storing.
/// Short texts ("gg", "?", "ff") can really be repeated and are never treated as duplicates.
/// Longer texts also count as duplicates when the sender was misread ("ed)" for "Pyrybotm (Zed)").
pub fn duplicate(stored: &Line, new: &Line) -> bool {
    let (a, b) = (core(&stored.text), core(&new.text));
    let shorter = a.chars().count().min(b.chars().count());
    if shorter >= 6 && same_line(stored, new) {
        return true;
    }
    shorter >= 10 && similarity(&a, &b) >= 0.85
}

/// Which lines of the current image are new messages.
#[cfg(test)]
pub fn new_lines(stored: &[Line], now: &[Line]) -> Vec<Line> {
    match_lines(stored, now).new
}

/// Result of matching one image against the stored messages.
#[derive(Debug, Default)]
pub struct Matched {
    /// New messages at the bottom of the chat.
    pub new: Vec<Line>,
    /// Stored messages whose text is now more completely readable:
    /// (index in `stored`, better text).
    pub improved: Vec<(usize, String)>,
}

/// Aligns the image with the most recently stored messages (longest common subsequence,
/// reading errors allowed). New messages always appear at the bottom of the chat, so only
/// lines after the last matching line can be new. Lines there are compared one by one
/// with the stored messages after the anchor: matches are old, the rest is new.
///
/// Also returns corrections: if a message was stored only as `[censored]` or cut off and
/// the image now shows more text, that text is taken over.
pub fn match_lines(stored: &[Line], now: &[Line]) -> Matched {
    let offset = stored.len().saturating_sub(40);
    let s = &stored[offset..];
    let (n, m) = (s.len(), now.len());
    if m == 0 {
        return Matched::default();
    }
    let fits: Vec<Vec<bool>> = s.iter().map(|a| now.iter().map(|b| same_line(a, b)).collect()).collect();
    let mut dp = vec![vec![0u16; m + 1]; n + 1];
    for i in 1..=n {
        for j in 1..=m {
            let diagonal = if fits[i - 1][j - 1] { dp[i - 1][j - 1] + 1 } else { 0 };
            dp[i][j] = diagonal.max(dp[i - 1][j]).max(dp[i][j - 1]);
        }
    }
    // Find the last required match from the end. Image lines are skipped first, so the
    // newest stored message is anchored as early as possible in the image (two identical
    // "you" in a row are then counted correctly).
    let (mut i, mut j) = (n, m);
    let mut pairs = Vec::new();
    while i > 0 && j > 0 {
        if dp[i][j - 1] == dp[i][j] {
            j -= 1;
        } else if dp[i - 1][j] == dp[i][j] {
            i -= 1;
        } else {
            pairs.push((i - 1, j - 1));
            i -= 1;
            j -= 1;
        }
    }
    let new = match pairs.first() {
        // Nothing matches: the chat was hidden, everything in the image is new.
        None => now.to_vec(),
        // Misread lines that wrongly count as new here are caught by the confirmation
        // over two images.
        Some(&(si, cj)) => {
            let rest = &s[si + 1..];
            let mut p = 0;
            let mut new = Vec::new();
            for line in &now[cj + 1..] {
                match (p..rest.len()).find(|&k| same_line(&rest[k], line)) {
                    Some(k) => p = k + 1,
                    None => new.push(line.clone()),
                }
            }
            new
        }
    };
    let improved = pairs
        .iter()
        .filter_map(|&(si, cj)| {
            let (old, new) = (core(&s[si].text), core(&now[cj].text));
            // Do not replace an existing "[censored]" before real text with a reading without the gap.
            let censor_kept = old.is_empty() || now[cj].text.starts_with(CENSORED) == s[si].text.starts_with(CENSORED);
            let more_complete = !new.is_empty()
                && new.len() > old.len()
                && new.starts_with(&old)
                && censor_kept
                && (old.is_empty() || plausible_extension(&s[si].text, &now[cj].text));
            more_complete.then(|| (offset + si, now[cj].text.clone()))
        })
        .collect();
    Matched { new, improved }
}

/// New lines only count once they were already new in the previous image.
/// This filters out one-off reading errors, at the cost of one capture of delay.
pub fn confirmed(previous_candidates: &[Line], new: &[Line]) -> Vec<Line> {
    let mut free = vec![true; previous_candidates.len()];
    new.iter()
        .filter(|n| match (0..previous_candidates.len()).find(|&i| free[i] && same_line(&previous_candidates[i], n)) {
            Some(i) => {
                free[i] = false;
                true
            }
            None => false,
        })
        .cloned()
        .collect()
}

/// Window in which an equal line counts as a double reading instead of a new message.
/// Long enough for a line that stays readable while the chat fades in and out again
/// ("even ur bs is bronze" was read a second time after 37 s). Short texts ("gg", "ff")
/// are never treated as double readings, see `duplicate`.
pub const DUPLICATE_MS: i64 = 60_000;

/// A stored in-game message as the tracker sees it.
#[derive(Debug, Clone)]
pub struct Known {
    pub sender: String,
    pub text: String,
    pub time_ms: i64,
}

/// Changes from one chat image.
#[derive(Debug, Default)]
pub struct Update {
    /// (index in `known`, better text), only when the text really changed.
    pub improved: Vec<(usize, String)>,
    /// Confirmed new messages, leaked tails already removed, double readings dropped.
    pub new: Vec<Line>,
}

/// The whole path from one chat image to changes, shared by the live engine and
/// `--ocr-replay`: alignment with the stored messages, more complete readings,
/// confirmation over two images, leaked tails and the safety net against double readings.
#[derive(Default)]
pub struct Tracker {
    previous_candidates: Vec<Line>,
}

impl Tracker {
    pub fn reset(&mut self) {
        self.previous_candidates.clear();
    }

    pub fn step(&mut self, known: &[Known], image: &[Line], own_name: &str, now_ms: i64) -> Update {
        if image.is_empty() {
            return Update::default();
        }
        let stored: Vec<Line> =
            known.iter().map(|k| Line { sender: k.sender.clone(), text: k.text.clone(), ..Default::default() }).collect();
        // Misread senders are replaced by the known spelling first, so alignment, double
        // readings and own messages all see the same player.
        let senders_known = known_senders(&stored);
        let image: Vec<Line> = image
            .iter()
            .map(|l| match repair_sender(&l.sender, &senders_known) {
                Some(sender) => Line { sender, ..l.clone() },
                None => l.clone(),
            })
            .collect();
        let image = &image[..];
        let matched = match_lines(&stored, image);
        // Known player names: text of the next line leaking in behind a gap often starts with one.
        let mut senders: Vec<String> = stored.iter().chain(image.iter()).map(|l| sender_name(&l.sender)).collect();
        senders.push(normalize(own_name));
        senders.sort();
        senders.dedup();

        let mut out = Update::default();
        for (si, text) in matched.improved {
            let text = strip_leaked_tail(&text, &senders);
            if normalize(&text) != normalize(&stored[si].text) {
                out.improved.push((si, text));
            }
        }
        let new = confirmed(&self.previous_candidates, &matched.new);
        self.previous_candidates = matched.new;
        // Recent lines for the safety net, including those added in this step.
        let mut recent: Vec<Line> = known
            .iter()
            .zip(&stored)
            .filter(|(k, _)| k.time_ms > now_ms - DUPLICATE_MS)
            .map(|(_, l)| l.clone())
            .collect();
        for line in new {
            let candidate = Line { text: strip_leaked_tail(&line.text, &senders), ..line };
            if recent.iter().any(|r| duplicate(r, &candidate)) {
                continue;
            }
            recent.push(candidate.clone());
            out.new.push(candidate);
        }
        out
    }
}

/// Time of day of an `ocr_history.txt` block ("14:03:22.517") in milliseconds.
pub fn history_time_ms(time: &str) -> Option<i64> {
    let (hms, ms) = time.trim().split_once('.').unwrap_or((time.trim(), "0"));
    let mut parts = hms.split(':').map(|p| p.parse::<i64>().ok());
    let (h, m, s) = (parts.next()??, parts.next()??, parts.next()??);
    Some(((h * 60 + m) * 60 + s) * 1000 + ms.parse::<i64>().ok()?)
}

/// Comparison key: lowercase letters and digits only.
pub fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Similarity 0.0 to 1.0 (Levenshtein), to recognize OCR reading errors of the same line.
pub fn similarity(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    1.0 - prev[b.len()] as f32 / a.len().max(b.len()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_lines() {
        let l = history_line("  174   362  34  [Team] A (Lux): hi there").unwrap();
        assert_eq!((l.x, l.y, l.h, l.text.as_str()), (174.0, 362.0, 34.0, "[Team] A (Lux): hi there"));
    }

    #[test]
    fn corrections() {
        let s = vec![l("A (Lux)", "you bastard"), l("A (Lux)", "[censored]")];
        let image = vec![l("A (Lux)", "you bastard"), l("A (Lux)", "gj")];
        let m = match_lines(&s, &image);
        assert!(m.new.is_empty());
        assert_eq!(m.improved, [(1, "gj".to_string())]);
    }

    #[test]
    fn improvements_without_noise() {
        // From the games of 2026-12-16 and 17: real completions are taken over ...
        for (old, new) in [
            ("go alon", "go alone"),
            ("Infern", "Infernal Drake - Spawning in 0:46"),
            ("Baron Nashor - Spawning in 1", "Baron Nashor - Spawning in 1:00"),
            ("wait for me. If i find a good spot i can pick tali straight away I", "wait for me. If i find a good spot i can pick tali straight away I guess"),
        ] {
            let m = match_lines(&[l("A (Lux)", old)], &[l("A (Lux)", new)]);
            assert_eq!(m.improved, [(0, new.to_string())], "{old}");
        }
        // ... reading noise behind the line is not.
        for (old, new) in [
            ("all", "all [censored] CHANB"),
            ("bro", "bro [censored] N."),
            ("lol", "lol V EflrriJ \u{2022}"),
            ("lulu interrupt me perfect ahah", "lulu interrupt me perfect ahah 9"),
            ("again just protec me", "again just protec me P"),
            ("ggwp", "ggwp [censored] ywonwonka65"),
        ] {
            let m = match_lines(&[l("A (Lux)", old)], &[l("A (Lux)", new)]);
            assert!(m.improved.is_empty(), "{new}");
        }
    }

    #[test]
    fn count_only_in_second_image() {
        let a = l("Kevin (Ahri)", "gg");
        let junk = l("Kevin (Ahri)", "gq and partic");
        assert!(confirmed(&[], &[a.clone()]).is_empty());
        assert_eq!(confirmed(&[a.clone()], &[a.clone()]).len(), 1);
        assert!(confirmed(&[junk], &[a.clone()]).is_empty());
    }

    fn l(sender: &str, text: &str) -> Line {
        Line { sender: sender.into(), text: text.into(), ..Default::default() }
    }

    #[test]
    fn detect_new_lines() {
        let a = l("Shaclowns (Akshan)", "you");
        let a_misread = l("Shaclown kshan)", "you");
        let b = l("Shaclowns (Akshan)", "gg");
        let c = l("Kevin (Ahri)", "drag 1 min");
        let count = |s: &[Line], n: &[Line]| new_lines(s, n).len();
        // The second "you" is new, not a duplicate.
        assert_eq!(count(&[a.clone()], &[a.clone(), a_misread.clone()]), 1);
        // Normal scrolling.
        assert_eq!(new_lines(&[a.clone(), a.clone(), b.clone()], &[a.clone(), b.clone(), c.clone()]), [c.clone()]);
        // Nothing new, reading error in the sender.
        assert_eq!(count(&[a.clone(), b.clone()], &[a_misread.clone(), b.clone()]), 0);
        // Faded out at the top.
        assert_eq!(count(&[a.clone(), b.clone(), c.clone()], &[c.clone()]), 0);
        // Chat was gone entirely, new message alone.
        assert_eq!(count(&[a.clone(), b.clone()], &[c.clone()]), 1);
        // One line swallowed in the image, then back again: no duplicates.
        assert_eq!(count(&[a.clone(), b.clone(), c.clone()], &[a.clone(), c.clone()]), 0);
        assert_eq!(count(&[a.clone(), b.clone(), c.clone()], &[a.clone(), b.clone(), c.clone()]), 0);
        // Chat opened again, full history.
        assert_eq!(count(&[a.clone(), a.clone(), b.clone(), c.clone()], &[a.clone(), a.clone(), b.clone(), c.clone()]), 0);
    }

    #[test]
    fn leaked_tails() {
        let senders: Vec<String> = ["Shaclowns (Shaco)", "ListeNoire6 (Galio)", "Stizza90 (Vayne)", "you (Lux)"].iter().map(|s| sender_name(s)).collect();
        for (raw, clean) in [
            ("I tried to get enemy jungler [censored] COMMON", "I tried to get enemy jungler"),
            ("LEAVE HIM OMG [censored] Stizza90", "LEAVE HIM OMG"),
            ("mb sry [censored] Sh", "mb sry"),
            ("Chemtech Drake - Alive [censored] ListeNoire6", "Chemtech Drake - Alive"),
            ("focus adc [censored] . Vayne has a 700G bouncy", "focus adc [censored] . Vayne has a 700G bouncy"),
            ("go [censored] yourself", "go [censored] yourself"),
            ("[censored] you", "[censored] you"),
            ("shut up [censored]", "shut up [censored]"),
            ("[censored] COMMON", "[censored] COMMON"),
        ] {
            assert_eq!(strip_leaked_tail(raw, &senders), clean, "{raw}");
        }
    }

    #[test]
    fn duplicates() {
        assert!(duplicate(&l("ed)", "would have done with you in it"), &l("Pyrybotm (Zed)", "would have done with you in it")));
        assert!(duplicate(&l("ListeNoire6 (Galio)", "Vayne has a 700G bouncy"), &l("ListeNoire6 (Galio)", "Vayne has a 700G bounty")));
        assert!(!duplicate(&l("Tomy (Twitch)", "gg"), &l("Tomy (Twitch)", "gg")));
        assert!(!duplicate(&l("A (Lux)", "go mid now"), &l("B (Zed)", "go top now")));
    }

    #[test]
    fn own_sender() {
        assert!(is_own_sender("Shaclowns (Shaco)", "Shaclowns"));
        assert!(is_own_sender("Shaclovvns (Shaco)", "Shaclowns"));
        assert!(!is_own_sender("Stizza90 (Vayne)", "Shaclowns"));
        assert!(!is_own_sender("Sh", "Shaclowns"));
        assert!(!is_own_sender("Shaclowns (Shaco)", ""));
    }

    #[test]
    fn tracker_filters_like_the_engine() {
        let k = |s: &str, t: &str, time_ms: i64| Known { sender: s.into(), text: t.into(), time_ms };
        let mut tr = Tracker::default();
        let image = [l("Pyrybotm (Zed)", "would have done with you in it"), l("Stizza90 (Vayne)", "LEAVE HIM OMG [censored] Stizza90")];
        // First image: candidates only.
        assert!(tr.step(&[], &image, "Shaclowns", 0).new.is_empty());
        // Second image: confirmed, leaked tail removed.
        let u = tr.step(&[], &image, "Shaclowns", 1500);
        assert_eq!(u.new.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["would have done with you in it", "LEAVE HIM OMG"]);
        // A misread sender of a stored line shortly after is dropped as a double reading.
        let known = [k("Pyrybotm (Zed)", "would have done with you in it", 1500)];
        let misread = [l("xx", "unrelated line here"), l("ed)", "would have done with you in it")];
        let mut tr = Tracker::default();
        tr.step(&known, &misread, "", 2000);
        assert!(tr.step(&known, &misread, "", 3000).new.iter().all(|n| n.sender != "ed)"));
        // Outside the window it would count again.
        let mut tr = Tracker::default();
        tr.step(&known, &misread, "", 1500 + DUPLICATE_MS + 1000);
        assert!(tr.step(&known, &misread, "", 1500 + DUPLICATE_MS + 2000).new.iter().any(|n| n.sender == "ed)"));
        // Within the window a second reading 37 s later is still a double reading.
        let mut tr = Tracker::default();
        tr.step(&known, &misread, "", 38_000);
        assert!(tr.step(&known, &misread, "", 38_500).new.iter().all(|n| n.sender != "ed)"));
    }

    #[test]
    fn history_time() {
        assert_eq!(history_time_ms("14:03:22.517"), Some(((14 * 60 + 3) * 60 + 22) * 1000 + 517));
        assert_eq!(history_time_ms("x"), None);
    }

    #[test]
    fn senders_from_2026_12_14() {
        let known: Vec<String> = ["ScoobySniffer (Cassiopeia)", "KC NEXT ADKING (Smolder)", "KingDeko (Malphite)", "Shaclowns (Shaco)", "Matsesaurus (Aurelion Sol)", "3XcaL (Gnar)"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let fix = |s: &str| repair_sender(s, &known);
        assert_eq!(fix("ffer (Cassiopeia)").as_deref(), Some("ScoobySniffer (Cassiopeia)"));
        assert_eq!(fix("öbySniffer (Cassiopeia)").as_deref(), Some("ScoobySniffer (Cassiopeia)"));
        assert_eq!(fix("atn] ScoobySniffer (Cassiopeia)").as_deref(), Some("ScoobySniffer (Cassiopeia)"));
        assert_eq!(fix("ING (Smolder)").as_deref(), Some("KC NEXT ADKING (Smolder)"));
        assert_eq!(fix("KingDeko (Malphice)").as_deref(), Some("KingDeko (Malphite)"));
        assert_eq!(fix("XcaL (Gnar)").as_deref(), Some("3XcaL (Gnar)"));
        assert_eq!(fix("Shaclowli (yacö)").as_deref(), Some("Shaclowns (Shaco)"));
        assert_eq!(fix("ScoobySniffer (Cassiopeia)"), None, "already known");
        assert_eq!(fix("RiddlerPower (Heimerdinger)"), None, "new player");
        // Own messages with the Riot name "ShacIowns" (capital i) read as "Shaclowns".
        assert!(is_own_sender("Shaclowns (Shaco)", "ShacIowns"));
        assert!(is_own_sender("Shaclowli (yacö)", "ShacIowns"));
        assert!(!is_own_sender("ScoobySniffer (Cassiopeia)", "ShacIowns"));
    }

    #[test]
    fn misreads() {
        for (read, fixed) in [
            ("cy", "ty"),
            ("CY!", "TY!"),
            ("cy atrox", "ty atrox"),
            ("i donc play top", "i dont play top"),
            ("you miss 100% of the shots you donc take", "you miss 100% of the shots you dont take"),
            ("still winable bcw", "still winable btw"),
            ("blitz doesnc deserve a ff", "blitz doesnt deserve a ff"),
            // French, names and ordinary words stay.
            ("donc", "donc"),
            ("donc tu fais quoi", "donc tu fais quoi"),
            ("il est mort donc we lose", "il est mort donc we lose"),
            ("noc ult", "noc ult"),
            ("cya  nancy [censored]", "cya  nancy [censored]"),
        ] {
            assert_eq!(fix_misreads(read), fixed);
        }
    }

    #[test]
    fn history_is_kept_once() {
        let dir = std::env::temp_dir().join(format!("toxicount-rotate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, old) = (dir.join("h.txt"), dir.join("h.old.txt"));
        std::fs::write(&old, "older").unwrap();
        std::fs::write(&path, "12345").unwrap();
        rotate(&path, &old, 5);
        assert!(path.exists(), "not over the limit yet");
        rotate(&path, &old, 4);
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "12345");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn similar() {
        assert!(similarity("kevinahriggeznoobs", "kevlnahriggeznoobs") > 0.9);
        assert!(similarity("abc", "xyz") < 0.1);
    }
}
