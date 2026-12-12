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
    region: Region,
    threshold: u8,
    debug: bool,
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
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub timestamp: String,
    pub sender: String,
    pub text: String,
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
        Ok(Reader { engine, region: cfg.ocr_region.clone(), threshold: cfg.ocr_threshold, debug: cfg.ocr_debug })
    }

    /// Captures the chat region and returns the recognized chat lines.
    pub fn read(&self) -> Result<Vec<Line>, String> {
        let raw = self.read_raw(&self.region)?;
        Ok(parse_lines(&raw))
    }

    /// Recognized text of a region, line by line with position, without chat parsing.
    pub fn read_raw(&self, region: &Region) -> Result<Vec<OcrLine>, String> {
        let (w, h, pixels) = capture(region)?;
        let (w2, h2, image) = prepare(w, h, &pixels, self.threshold);
        if self.debug {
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
                if std::fs::metadata(&path).map(|m| m.len() > 2_000_000).unwrap_or(false) {
                    let _ = std::fs::remove_file(&path);
                }
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                    let _ = writeln!(f, "=== {}\n{}", chrono::Local::now().format("%H:%M:%S%.3f"), content.join("\n"));
                }
            }
        }
        Ok(lines)
    }

    pub fn with_debug(mut self) -> Self {
        self.debug = true;
        self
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

/// Parses a single OCR line with text, e.g. `[12:34] [All] Name (Ahri): text`.
#[cfg(test)]
pub fn parse_line(raw: &str) -> Option<Line> {
    parse_head(raw).filter(|l| !l.text.is_empty())
}

/// Assembles the OCR lines of one image into chat messages.
/// The text recognition often reads sender and message as two lines
/// (`[Team] Name (Ahri):` and below it `gg`), and long messages wrap.
/// Continuation lines without their own sender are appended to the message before,
/// but only if they also fit spatially: in the same image row to the right of the
/// sender, or in the next image row at the left edge (wrap). If a sender is missing
/// because the recognition swallowed it, the orphaned text is dropped instead of appended.
pub fn parse_lines(raw: &[OcrLine]) -> Vec<Line> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let Some(mut line) = parse_head(&raw[i].text) else {
            i += 1;
            continue;
        };
        let head = &raw[i];
        let h = head.h.max(1.0);
        let mut last_y = head.y;
        let mut j = i + 1;
        while j < raw.len() && is_continuation(&raw[j].text) {
            let f = &raw[j];
            let same_row = (f.y - last_y).abs() < 0.6 * h && f.x > head.x;
            let wrap = f.y - last_y >= 0.6 * h && f.y - last_y <= 1.9 * h && f.x <= head.x + 1.5 * h;
            if !same_row && !wrap {
                break;
            }
            last_y = f.y;
            let t = f.text.trim();
            if !line.text.is_empty() {
                line.text.push(' ');
            }
            // A break within the same image row comes from a gap: League's profanity
            // filter hides the word ("go ____ yourself").
            if same_row {
                line.text.push_str(CENSORED);
                line.text.push(' ');
            }
            line.text.push_str(t);
            j += 1;
        }
        // Head without text: completely hidden message or swallowed rest.
        if line.text.is_empty() {
            line.text = CENSORED.to_string();
        }
        out.push(line);
        i = j;
    }
    out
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
fn reading_order(mut lines: Vec<OcrLine>) -> Vec<OcrLine> {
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

/// Typical parts of system messages in the chat (kills, objectives, hints),
/// in English and German, as the client language may be either.
const SYSTEM_TEXTS: &[&str] = &[
    "has slain", "has been slain", "has crushed", "destroyed", "first blood", "executed", "shutdown",
    "participate in the game", "afk", "has left", "reconnected", "hat getötet", "zerstört", "ausgeführt",
    // Team and streak announcements
    "scored an ace", "team has", "killing spree", "rampage", "unstoppable", "dominating", "godlike",
    "legendary", "double kill", "triple kill", "quadra kill", "penta kill", "has taken", "turret plating",
    "minions have spawned", "welcome to summoner", "voted to surrender", "surrender vote", "has disconnected",
    "is respawning", "has been killed", "bounties", "are available", "will spawn", "has spawned",
];

/// A continuation has no sender of its own and does not look like a system message
/// (kills contain "(Champion)", hints like "AFK Warning:" a colon).
fn is_continuation(line: &str) -> bool {
    let t = line.trim();
    let lower = t.to_lowercase();
    // Pure numbers come from the game UI (gold, damage), not from the chat.
    // "o", "O", "l", "I" are often misread digits ("1 ooo" = "1 000").
    let chat_text = t.chars().any(|c| c.is_alphabetic() && !"oOlI".contains(c)) || t.chars().all(|c| c == '?' || c == '!');
    !t.is_empty()
        && chat_text
        && parse_head(t).is_none()
        && !t.starts_with('[')
        && !t.contains(['(', ')', ':'])
        && !SYSTEM_TEXTS.iter().any(|s| lower.contains(s))
}

/// Recognizes the head of a chat line (timestamp, channel, sender). The text may be empty.
/// Lines without a sender (kills, system messages) return `None`.
fn parse_head(raw: &str) -> Option<Line> {
    let mut rest = raw.trim();
    let mut timestamp = String::new();
    // Timestamp "[12:34]" (OCR sometimes reads brackets as "(" or "l").
    if let Some(r) = rest.strip_prefix(['[', '(']) {
        if let Some(end) = r.find([']', ')']) {
            let inner = &r[..end];
            if inner.len() <= 6 && inner.contains(':') && inner.chars().all(|c| c.is_ascii_digit() || c == ':' || c == ' ') {
                timestamp = inner.replace(' ', "");
                rest = r[end + 1..].trim_start();
            }
        }
    }
    // Channel "[All]", "[Alle]", "[Team]", "[Party]".
    let mut has_channel = false;
    for channel in ["[All]", "[Alle]", "[Team]", "[Party]", "(All)", "(Alle)", "(Team)"] {
        if rest.get(..channel.len()).map(|c| c.eq_ignore_ascii_case(channel)).unwrap_or(false) {
            rest = rest[channel.len()..].trim_start();
            has_channel = true;
            break;
        }
    }
    let colon = rest.find(':')?;
    let sender = rest[..colon].trim();
    let text = rest[colon + 1..].trim();
    if sender.is_empty() || sender.chars().count() > 40 {
        return None;
    }
    // Only accept lines with "(Champion)" before the colon, a timestamp or a channel,
    // so system texts with a colon ("AFK Warning: ...") do not count as chat.
    if timestamp.is_empty() && !has_channel && !sender.ends_with(')') {
        return None;
    }
    Some(Line { timestamp, sender: sender.to_string(), text: text.to_string() })
}

/// Summoner spells, as they appear in pings like "Sona Flash".
const SUMMONER_SPELLS: &[&str] = &["flash", "heal", "teleport", "ignite", "exhaust", "barrier", "cleanse", "ghost", "smite", "clarity"];
/// Status texts of alt-click pings.
const PING_TEXTS: &[&str] = &[
    "- ready", "-ready", "- can purchase", "- need ", "- not learned", "- alive", "- dead", "- on cooldown",
    "cooldown", "towards level", "in range:", "wait for ", " used ", "- purchased",
];

/// Automated alt-click ping (spell, item, cooldown or status) instead of a typed message.
/// Catches the obvious cases; Claude marks the rest ("Vayne Sheen") as "ping".
pub fn is_ping(text: &str) -> bool {
    let t = text.replace(CENSORED, " ").to_lowercase();
    let t = t.trim();
    if PING_TEXTS.iter().any(|p| t.contains(p)) {
        return true;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    // "Mana 12%", "Health 40%", "1329 Gold"
    if words.len() == 2 && ((words[1].ends_with('%') && matches!(words[0], "mana" | "health" | "energy")) || (words[1] == "gold" && words[0].chars().all(|c| c.is_ascii_digit()))) {
        return true;
    }
    // "Sona Flash", "Vayne R"
    if (2..=3).contains(&words.len()) {
        let last = words[words.len() - 1].trim_matches(|c: char| !c.is_alphanumeric());
        if SUMMONER_SPELLS.contains(&last) || matches!(last, "q" | "w" | "e" | "r") {
            return true;
        }
    }
    false
}

/// Player name of a sender like "Shaclowns (Shaco)", normalized.
pub fn sender_name(sender: &str) -> String {
    let name = match sender.rfind('(') {
        Some(i) if i > 0 => &sender[..i],
        _ => sender,
    };
    normalize(name)
}

/// Whether an OCR sender is the player themself. Reading errors are tolerated.
pub fn is_own_sender(sender: &str, own_name: &str) -> bool {
    let (s, o) = (sender_name(sender), normalize(own_name));
    if s.is_empty() || o.is_empty() {
        return false;
    }
    s == o || (s.chars().count() >= 4 && similarity(&s, &o) >= 0.75)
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
            let more_complete = !new.is_empty() && new.len() > old.len() && new.starts_with(&old) && censor_kept;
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
    fn lines() {
        assert_eq!(
            parse_line("[12:34] [All] Kevin (Ahri): gg ez noobs"),
            Some(Line { timestamp: "12:34".into(), sender: "Kevin (Ahri)".into(), text: "gg ez noobs".into() })
        );
        assert_eq!(parse_line("Kevin (Ahri): drag 1 min").map(|l| l.text), Some("drag 1 min".into()));
        assert_eq!(parse_line("Kevin has slain Tom for first blood!"), None);
        assert_eq!(parse_line("Dragon: 1:20"), None);
        assert_eq!(parse_line("[03:10] Tom (Lux): sry").map(|l| l.timestamp), Some("03:10".into()));
    }

    #[test]
    fn history_lines() {
        let l = history_line("  174   362  34  [Team] A (Lux): hi there").unwrap();
        assert_eq!((l.x, l.y, l.h, l.text.as_str()), (174.0, 362.0, 34.0, "[Team] A (Lux): hi there"));
    }

    /// Real OCR output from a custom game on 2026-12-12.
    #[test]
    fn two_lines_from_the_game() {
        // (text, x, row). Line height 20 px.
        let o = |t: &str, x: f32, row: f32| OcrLine { text: t.into(), x, y: row * 24.0, h: 20.0 };
        let raw = vec![
            o("Type {help for a list of commands", 0.0, 0.0),
            o("AFK Warning: You must become active and participate in the game or you will be marked", 0.0, 1.0),
            o("[Team] Shaclowns (Akshan):", 0.0, 2.0),
            o("you", 330.0, 2.0),
            o("[Team] Shaclown kshan):", 0.0, 3.0),
            o("you", 330.0, 3.0),
            o("[Team] Shaclowns (Akshan): gg", 0.0, 4.0),
            o("Kevin (Ahri): this is a long message that", 0.0, 5.0),
            o("wraps", 2.0, 6.0),
        ];
        let lines = parse_lines(&raw);
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["[censored] you", "[censored] you", "gg", "this is a long message that wraps"]);
    }

    /// "go fuck yourself" with the profanity filter, real positions from the game.
    #[test]
    fn censored_word() {
        let o = |t: &str, x: f32, y: f32| OcrLine { text: t.into(), x, y, h: 34.0 };
        let raw = vec![
            o("[Team] Shaclowns (Akshan): go", 174.0, 186.0),
            o("yoursefl", 724.0, 186.0),
            o("[Team] Shaclowns (Akshan):", 174.0, 362.0),
            o("yourself", 678.0, 362.0),
        ];
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["go [censored] yoursefl", "[censored] yourself"]);
    }

    /// Wrong order and system texts from the game on 2026-12-12.
    #[test]
    fn system_texts_not_appended() {
        let o = |t: &str, x: f32, row: f32| OcrLine { text: t.into(), x, y: row * 24.0, h: 20.0 };
        let raw = reading_order(vec![
            o("[Team] Shaclowns (Akshan): gg", 0.0, 2.0),
            o("AFK Warning: You must become active", 0.0, 0.0),
            o("and participate in the game or you will be marked", 0.0, 1.0),
            o("ShaclowßAk5han) has crushed the Eye of the", 0.0, 3.0),
            o("Herald", 0.0, 4.0),
        ]);
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["gg"]);
    }

    #[test]
    fn ace_message_not_appended() {
        // Capture from the game: sender swallowed, the ace announcement below.
        let o = |t: &str, x: f32, y: f32, h: f32| OcrLine { text: t.into(), x, y, h };
        let raw = reading_order(vec![
            o("[Team] Shaclowns (Akshan): are you smurfing?", 172.0, 316.0, 34.0),
            o("Ally team has scored an ace!", 172.0, 360.0, 36.0),
            o("[Team] Shaclowns (Akshan): gg", 172.0, 404.0, 34.0),
            o("Shaclowns (Akshan): smurf?", 172.0, 448.0, 34.0),
            o("Ally team has scored an ace!", 172.0, 480.0, 26.0),
        ]);
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["are you smurfing?", "gg", "smurf?"]);
    }

    #[test]
    fn corrections() {
        let s = vec![l("A (Lux)", "you bastard"), l("A (Lux)", "[censored]")];
        let image = vec![l("A (Lux)", "you bastard"), l("A (Lux)", "gj")];
        let m = match_lines(&s, &image);
        assert!(m.new.is_empty());
        assert_eq!(m.improved, [(1, "gj".to_string())]);
        // Numbers from the UI are not appended.
        let o = |t: &str, x: f32| OcrLine { text: t.into(), x, y: 0.0, h: 34.0 };
        let raw = vec![o("[Team] A (Lux): you bastard", 174.0), o("1100", 900.0), o("1 ooo", 1000.0)];
        assert_eq!(parse_lines(&raw)[0].text, "you bastard");
    }

    #[test]
    fn count_only_in_second_image() {
        let a = l("Kevin (Ahri)", "gg");
        let junk = l("Kevin (Ahri)", "gq and partic");
        assert!(confirmed(&[], &[a.clone()]).is_empty());
        assert_eq!(confirmed(&[a.clone()], &[a.clone()]).len(), 1);
        assert!(confirmed(&[junk], &[a.clone()]).is_empty());
    }

    /// Swallowed head line: the orphaned "you" must not be attached to the message before.
    #[test]
    fn swallowed_sender() {
        let o = |t: &str, x: f32, row: f32| OcrLine { text: t.into(), x, y: row * 24.0, h: 20.0 };
        let raw = vec![o("[Team] Shaclowns (Akshan):", 0.0, 2.0), o("you", 330.0, 2.0), o("you", 330.0, 3.0)];
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["[censored] you"]);
    }

    fn l(sender: &str, text: &str) -> Line {
        Line { timestamp: String::new(), sender: sender.into(), text: text.into() }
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

    /// Pings from a real game on 2026-12-12.
    #[test]
    fn pings() {
        for t in [
            "Exhaust - Ready [censored] COMMON", "Sona used Heal", "E -Ready", "82% towards Level 2", "Mana 12%",
            "R - Not learned yet", "1329 Gold", "B. F. Sword - Can purchase", "Ambessa Teleport", "Sona Flash",
            "Mikael's Blessing - Need 358 gold", "Vayne R", "Warwick - Alive", "Wait For R - 0s",
            "R - Ready (In range: Shaco, Caren)", "Vayne used Barrier [censored] Sh",
        ] {
            assert!(is_ping(t), "{t}");
        }
        for t in ["early gank bot if possible", "gj", "xd", "garen dont play without shaco ?", "mb sry", "flash", "go [censored] yourself", "used to be good"] {
            assert!(!is_ping(t), "{t}");
        }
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
    fn similar() {
        assert!(similarity("kevinahriggeznoobs", "kevlnahriggeznoobs") > 0.9);
        assert!(similarity("abc", "xyz") < 0.1);
    }
}
