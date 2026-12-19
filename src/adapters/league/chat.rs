//! League of Legends in-game chat: turning OCR lines into chat messages, and alt-click pings.

use crate::ocr::{fix_misreads, Line, OcrLine, CENSORED};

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
        let mut row_end = text_end(head);
        let mut j = i + 1;
        while j < raw.len() && is_continuation(&raw[j].text) {
            let f = &raw[j];
            let same_row = (f.y - last_y).abs() < 0.6 * h && f.x > head.x;
            let wrap = f.y - last_y >= 0.6 * h && f.y - last_y <= 1.9 * h && f.x <= head.x + 1.5 * h;
            if !same_row && !wrap {
                break;
            }
            // Text far to the right of the line so far belongs to the game UI (an item tooltip
            // next to the chat: "Lucian B" + "UNCOMMON"), not to a gap left by a hidden word.
            if same_row && f.x - row_end > MAX_GAP * h {
                j += 1;
                continue;
            }
            row_end = text_end(f);
            // A new image row is judged as a whole: the recognition splits system messages
            // into pieces ("Enemy c" + "has scoced an ace!") that look harmless on their own.
            if wrap && is_system(&row_text(raw, j)) {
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
        line.text = fix_misreads(&line.text);
        out.push(line);
        i = j;
    }
    out
}

/// Widest gap within one chat line, in line heights: room for a long hidden word.
const MAX_GAP: f32 = 18.0;

/// Estimated right end of a piece of text (a character is about 0.6 line heights wide).
fn text_end(l: &OcrLine) -> f32 {
    l.x + l.text.chars().count() as f32 * 0.6 * l.h.max(1.0)
}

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
    // Read without "has" ("Shaclowns slain the Cloud Drake!", "Seagü/a'slain Baron Nashor!"), team announcements
    "slain", "the enemy", "enemy team", "your team", "an ace", "scored an", "baron nashor", "nashor",
    // Objectives, surrender votes and other announcements from the game (2026-12-16)
    "inhibitor", "respawning", "surrender", "been started", "vote failed", "bounty", "bounties", "drake!",
    "soul!", "quest complete", "for a list of commands", "is on the way", "signals to", "signals that",
    "has targeted", "shut down", "is on a ",
    // "We've filtered a message from X containing zero-tolerance language. They are muted for
    // the rest of the game and will no longer see any chat messages." (wraps over two lines)
    "filtered a message", "zero-tolerance", "zero tolerance", "are muted", "no longer see any chat",
    // "X has muted themselves and won't be able to type any messages in chat.", "X has unmuted."
    "muted themselves", "has muted", "has unmuted", "be able to type", "any messages in",
];

/// The player named in League's notice "We've filtered a message from X containing
/// zero-tolerance language": the message itself is hidden, but the game confirms it was toxic.
/// Partial readings ("We've filtered a message fco") give nothing.
pub fn filtered_sender(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let start = lower.find("filtered a message from ")? + "filtered a message from ".len();
    let end = start + lower[start..].find(" containing")?;
    let name = text.get(start..end)?.trim();
    (2..=30).contains(&name.chars().count()).then(|| name.to_string())
}

/// Text of the image row that starts with line `j` (all pieces in the same row).
fn row_text(raw: &[OcrLine], j: usize) -> String {
    let first = &raw[j];
    let h = first.h.max(1.0);
    raw[j..].iter().take_while(|l| (l.y - first.y).abs() < 0.6 * h).map(|l| l.text.trim()).collect::<Vec<_>>().join(" ")
}

/// Starts of announcements by the game. Typed chat that wraps continues mid-sentence
/// and rarely begins with these capitalized words.
const SYSTEM_STARTS: &[&str] = &["Enemy ", "Ally ", "The enemy", "An enemy", "A surrender", "Surrender ", "Objective ", "Type "];

/// System message of the game, also when the recognition garbled parts of it.
fn is_system(text: &str) -> bool {
    let t = text.trim();
    let lower = t.to_lowercase();
    SYSTEM_STARTS.iter().any(|s| t.starts_with(s)) || SYSTEM_TEXTS.iter().any(|s| lower.contains(s))
}

/// A continuation has no sender of its own and does not look like a system message
/// (kills contain "(Champion)", hints like "AFK Warning:" a colon).
fn is_continuation(line: &str) -> bool {
    let t = line.trim();
    // Pure numbers come from the game UI (gold, damage), not from the chat.
    // "o", "O", "l", "I" are often misread digits ("1 ooo" = "1 000").
    let chat_text = t.chars().any(|c| c.is_alphabetic() && !"oOlI".contains(c)) || t.chars().all(|c| c == '?' || c == '!');
    !t.is_empty()
        && chat_text
        && parse_head(t).is_none()
        && !t.starts_with('[')
        && !t.contains(['(', ')', ':'])
        && !is_system(t)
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
    let mut channel_name = "";
    for channel in ["[All]", "[Alle]", "[Team]", "[Party]", "(All)", "(Alle)", "(Team)"] {
        if rest.get(..channel.len()).map(|c| c.eq_ignore_ascii_case(channel)).unwrap_or(false) {
            rest = rest[channel.len()..].trim_start();
            has_channel = true;
            channel_name = if channel.to_lowercase().contains("all") { "all" } else { "team" };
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
    // Without channel and timestamp the left part of the line was cut off. If even the "("
    // of the champion is missing ("r): good guesz", "Cer Y i): jry rnb"), the sender is
    // unknown; the full reading of the line follows in a later image.
    if timestamp.is_empty() && !has_channel && !sender.contains('(') {
        return None;
    }
    Some(Line { timestamp, sender: sender.to_string(), text: text.to_string(), channel: channel_name.to_string() })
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
    // Text after a gap is often a leftover from the line next to it ("Aurelion Sol Teleport
    // [censored] tryhardss"): a ping before the first gap makes the whole line a ping.
    if let Some(i) = text.find(CENSORED) {
        let head = text[..i].trim();
        if !head.is_empty() && is_ping_text(head) {
            return true;
        }
    }
    is_ping_text(text)
}

fn is_ping_text(text: &str) -> bool {
    let t = text.replace(CENSORED, " ").to_lowercase();
    let t = t.trim();
    if PING_TEXTS.iter().any(|p| t.contains(p)) {
        return true;
    }
    // The ping ping: "Ping is 101 ms".
    if t.starts_with("ping is ") && t.ends_with("ms") && t.len() <= 16 {
        return true;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    // "Mana 12%", "Health 40%", "1329 Gold"
    if words.len() == 2 && ((words[1].ends_with('%') && matches!(words[0], "mana" | "health" | "energy")) || (words[1] == "gold" && words[0].chars().all(|c| c.is_ascii_digit()))) {
        return true;
    }
    // "Sona Flash", "Vayne R", but not typed chat about a spell ("nice flash", "no flash").
    const CHAT_WORDS: &[&str] = &["nice", "no", "my", "ur", "your", "his", "her", "wp", "gj", "ty", "thx", "without", "waste", "wasted"];
    if (2..=3).contains(&words.len()) && !CHAT_WORDS.contains(&words[0]) {
        let last = words[words.len() - 1].trim_matches(|c: char| !c.is_alphanumeric());
        if SUMMONER_SPELLS.contains(&last) || matches!(last, "q" | "w" | "e" | "r") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::reading_order;

    #[test]
    fn lines() {
        assert_eq!(
            parse_line("[12:34] [All] Kevin (Ahri): gg ez noobs"),
            Some(Line { timestamp: "12:34".into(), sender: "Kevin (Ahri)".into(), text: "gg ez noobs".into(), channel: "all".into() })
        );
        assert_eq!(parse_line("[Team] Kevin (Ahri): drag").map(|l| l.channel), Some("team".into()));
        assert_eq!(parse_line("Kevin (Ahri): drag").map(|l| l.channel), Some(String::new()));
        assert_eq!(parse_line("Kevin (Ahri): drag 1 min").map(|l| l.text), Some("drag 1 min".into()));
        assert_eq!(parse_line("Kevin has slain Tom for first blood!"), None);
        assert_eq!(parse_line("Dragon: 1:20"), None);
        assert_eq!(parse_line("[03:10] Tom (Lux): sry").map(|l| l.timestamp), Some("03:10".into()));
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

    /// Swallowed head line: the orphaned "you" must not be attached to the message before.
    #[test]
    fn swallowed_sender() {
        let o = |t: &str, x: f32, row: f32| OcrLine { text: t.into(), x, y: row * 24.0, h: 20.0 };
        let raw = vec![o("[Team] Shaclowns (Akshan):", 0.0, 2.0), o("you", 330.0, 2.0), o("you", 330.0, 3.0)];
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["[censored] you"]);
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

    /// Lines from a real game on 2026-12-15.
    #[test]
    fn game_2026_12_15() {
        assert!(is_ping("Ping is 101 ms"));
        assert!(!is_ping("my ping is 200 ms wtf"));
        // The notice about a filtered message is not part of the message before it.
        let o = |t: &str, y: f32| OcrLine { text: t.into(), x: 172.0, y, h: 26.0 };
        let raw = vec![
            OcrLine { text: "[Team] iczfaceroll (VelKoz): generational throw".into(), x: 174.0, y: 362.0, h: 34.0 },
            o("We've filtered a message from iczfaceroll containing zero-tolerance language. They are", 390.0),
            o("muted for the rest of the game and will no longer see any chat messages.", 416.0),
        ];
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["generational throw"]);
        assert_eq!(filtered_sender(&raw[1].text).as_deref(), Some("iczfaceroll"));
        assert_eq!(filtered_sender("We've filtered a message from Scavenger 1995 containing zero-tolerance").as_deref(), Some("Scavenger 1995"));
        assert_eq!(filtered_sender("We've filtered a message fco"), None);
    }

    /// Mute notices from the games of 2026-12-18 and 19 are not part of the message above.
    #[test]
    fn mute_notices_not_appended() {
        let o = |t: &str, y: f32, h: f32| OcrLine { text: t.into(), x: 172.0, y, h };
        for notice in [
            "Lex00 has muted themselves and won't be able to cype any messages in chat.",
            "LexOO has muted themselves and w n't be able to type a",
            "Bumsebiene 1989 has unmuted.",
        ] {
            let raw = vec![o("[Team] Johtaja (Jax): gtfo", 316.0, 34.0), o(notice, 360.0, 26.0)];
            assert_eq!(parse_lines(&raw)[0].text, "gtfo", "{notice}");
        }
        let raw = vec![o("[Team] Johtaja (Jax): cy", 316.0, 34.0)];
        assert_eq!(parse_lines(&raw)[0].text, "ty");
    }

    /// Lines from a real game on 2026-12-14.
    #[test]
    fn game_2026_12_14() {
        // A ping with a leftover from the next line behind a gap stays a ping.
        assert!(is_ping("Aurelion Sol Teleport [censored] tryhardss"));
        assert!(is_ping("Miss Fortune used R [censored] - Bullet Time Scooby"));
        // Typed chat about a spell is not a ping.
        assert!(!is_ping("nice flash"));
        assert!(!is_ping("no flash"));
        // Cut off senders without "(": dropped, the full line comes in a later image.
        assert_eq!(parse_line("r): good guesz"), None);
        assert_eq!(parse_line("\"Cer Y i): jry rnb"), None);
        // Cut off but with champion: kept, the tracker repairs the sender.
        assert_eq!(parse_line("ffer (Cassiopeia): starting from min 4").map(|l| l.sender), Some("ffer (Cassiopeia)".into()));
        // Kill feed read without "has" is not appended to the message before.
        let o = |t: &str, x: f32, row: f32| OcrLine { text: t.into(), x, y: row * 24.0, h: 20.0 };
        let raw = vec![o("ScoobySniffer (Cassiopeia): shaco on drake", 0.0, 0.0), o("Shaclowns slain the Cloud Drake!", 0.0, 1.0)];
        assert_eq!(parse_lines(&raw)[0].text, "shaco on drake");
        let raw = vec![o("KC NEXT ADKING (Smolder): did u see the early", 0.0, 0.0), o("The enemy has slain your Herald", 0.0, 1.0)];
        assert_eq!(parse_lines(&raw)[0].text, "did u see the early");
    }

    /// Real OCR output from a game on 2026-12-16: announcements read in pieces or garbled.
    #[test]
    fn game_2026_12_16() {
        let o = |t: &str, x: f32, y: f32, h: f32| OcrLine { text: t.into(), x, y, h };
        let raw = reading_order(vec![
            o("[Team] Sha owns (Shaco): probably over", 174.0, 186.0, 34.0),
            o("Enemy c", 172.0, 230.0, 36.0),
            o("has scoced an ace!", 366.0, 230.0, 26.0),
            o("The en y Seagü/a'slain Baron Nashor!", 172.0, 274.0, 26.0),
            o("A 'ender To.t9 •bas been started! Type /surrender or /nosurrender.", 172.0, 318.0, 26.0),
        ]);
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["probably over"]);
        let raw = reading_order(vec![
            o("[All] Turms Nethuns (Master Yi): gg", 174.0, 230.0, 34.0),
            o("Enemy inhibitor respawning soon", 172.0, 274.0, 36.0),
            o("[All] N s E (Jinx): ggwp", 174.0, 318.0, 34.0),
            o("Enemy inhib' r respawning soon", 172.0, 362.0, 36.0),
        ]);
        let texts: Vec<String> = parse_lines(&raw).into_iter().map(|l| l.text).collect();
        assert_eq!(texts, ["gg", "ggwp"]);
        // Typed text that wraps is still appended.
        let raw = vec![o("Kevin (Ahri): the enemy jungler is on bot so we", 172.0, 0.0, 34.0), o("can take drake now", 172.0, 44.0, 34.0)];
        assert_eq!(parse_lines(&raw)[0].text, "the enemy jungler is on bot so we can take drake now");
    }

    #[test]
    fn ui_numbers_not_appended() {
        let o = |t: &str, x: f32| OcrLine { text: t.into(), x, y: 0.0, h: 34.0 };
        let raw = vec![o("[Team] A (Lux): you bastard", 174.0), o("1100", 900.0), o("1 ooo", 1000.0)];
        assert_eq!(parse_lines(&raw)[0].text, "you bastard");
    }

    #[test]
    fn item_tooltip_not_appended() {
        // 2026-12-18: the tooltip of an item next to the chat, read in the same image row.
        let o = |t: &str, x: f32, y: f32, h: f32| OcrLine { text: t.into(), x, y, h };
        let raw = reading_order(vec![
            o("deadman (Ezreal): Luci", 174.0, 230.0, 26.0),
            o("COMMON", 2084.0, 224.0, 32.0),
            o("n +arrler", 532.0, 238.0, 20.0),
        ]);
        assert_eq!(parse_lines(&raw)[0].text, "Luci [censored] n +arrler");
        // A hidden word in the middle of a line stays a gap.
        let raw = vec![o("[Team] A (Lux): go", 174.0, 0.0, 34.0), o("yourself", 700.0, 0.0, 34.0)];
        assert_eq!(parse_lines(&raw)[0].text, "go [censored] yourself");
    }
}
