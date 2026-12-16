//! Rating messages with Claude, in one of two ways the player sets up themself:
//! - their own Anthropic API key (Claude Console, billed per use), stored encrypted with
//!   Windows DPAPI in config.json and sent only to api.anthropic.com;
//! - their own sign-in in the official Claude Code CLI (`claude auth login`), which the CLI
//!   keeps itself. ToxiCount never reads, stores or passes on Claude sign-in tokens: Anthropic
//!   does not allow third-party apps to handle subscription credentials.

use crate::store::Rating;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A message to rate (or shown as context).
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub source: String,
    /// Sender as read from the chat, e.g. "Pyrybotm (Zed)". Empty if unknown.
    pub sender: String,
    pub text: String,
    /// Written by the player themself.
    pub own: bool,
    /// "all" or "team" if the chat channel was read, else empty.
    pub channel: String,
    /// "ally" or "enemy" if the teams are known, else empty.
    pub team: String,
}

/// One chat line for the prompt: "[ingame, all chat] Pyrybotm (Zed) [ally]: text".
fn line(m: &Input) -> String {
    let text: String = m.text.replace(['\n', '\r'], " ").chars().take(300).collect();
    let sender: String = m.sender.replace(['\n', '\r', ':', '[', ']'], " ").chars().take(40).collect();
    let mut sender = match (sender.trim(), m.own) {
        ("", true) => "me".to_string(),
        ("", false) => "unknown".to_string(),
        (s, true) => format!("{s} [me]"),
        (s, false) => s.to_string(),
    };
    if !m.own && matches!(m.team.as_str(), "ally" | "enemy") {
        sender = format!("{sender} [{}]", m.team);
    }
    let source = match m.channel.as_str() {
        "all" => format!("{}, all chat", m.source),
        "team" => format!("{}, team chat", m.source),
        _ => m.source.clone(),
    };
    format!("[{source}] {sender}: {text}")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub rating: Rating,
    pub toxic: bool,
    /// English translation, only for toxic messages in another language.
    pub translation: Option<String>,
    /// Language of a toxic message (ISO 639-1).
    pub lang: Option<String>,
    /// Originality of an insult or taunt, 1 to 10 (see `ORIGINALITY`), for negative and toxic
    /// messages; 0 = no insult or jab (a complaint, sabotage).
    pub originality: Option<u8>,
}

/// How original an insult is: the same rules for the rating prompt and the catch-up prompt.
const ORIGINALITY: &str = "1 to 10. Rate only creativity and wit, not how harsh or offensive it is. \
1-2: standard insults and plain swearing (\"noob\", \"idiot\", \"trash\", \"kys\", \"[censored] you\", \"uninstall\"). \
3-4: common phrases or a small twist on them. \
5-7: aimed at the situation, the game or the player's character, a fitting comparison. \
8-10: really creative or witty: wordplay, vivid images, unexpected and funny. \
0: toxic but not an insult, e.g. an ally giving away our position or plans in all chat (sabotage) or cheering for the enemies.";

/// Finds the CLI: configuration, then PATH, then the copy inside the Claude desktop app.
pub fn find(configured: &str) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        return Some(PathBuf::from(configured.trim()));
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join("claude.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // Native install from claude.ai/install.ps1 (also used by the setup).
    if let Ok(home) = std::env::var("USERPROFILE") {
        let p = PathBuf::from(home).join(".local").join("bin").join("claude.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    let base = PathBuf::from(std::env::var("APPDATA").ok()?).join("Claude").join("claude-code");
    let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for version in std::fs::read_dir(base).ok()?.flatten() {
        for sub in std::fs::read_dir(version.path()).into_iter().flatten().flatten() {
            let p = sub.path().join("claude.exe");
            if let Ok(m) = std::fs::metadata(&p) {
                candidates.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), p));
            }
        }
    }
    candidates.sort();
    candidates.pop().map(|(_, p)| p)
}

/// The game the messages come from, for the prompt.
pub struct GameInfo<'a> {
    pub name: &'a str,
    /// Extra rules from the game adapter, "- ..." lines.
    pub hints: &'a str,
}

/// `context`: the messages just before, only to understand tone and sarcasm, not rated.
pub fn prompt(game: &GameInfo, context: &[Input], messages: &[Input]) -> String {
    let mut p = format!(
        "You rate chat messages from the video game {}. The texts may be in any language and may contain \
gaming slang or text recognition errors.\n\
For each message:\n\
- s = \"pos\": friendly, praising, encouraging, a sincere gg/wp, an apology, calming someone down or taking the blame (\"all good\", \"np\", \"my bad, i did the mistake\").\n\
- s = \"neg\": flaming, blaming, mocking, obvious sarcasm, pressure to surrender (ff, ff15), question mark spam, \"gg ez\", complaining about teammates, blaming a lane or player (\"top diff\", \"bot gap\", \"report mid\"), fake praise that brags or mocks (\"wp, i still have 40 cs more than you\").\n\
- Each line shows channel, sender (player name and character) and text. Use the earlier messages and who talks to whom to understand the tone.\n\
- \"all chat\" is read by both teams, \"team chat\" only by the own team. A sender marked [ally] is on my team, [enemy] on the other team; without a mark the team is unknown.\n\
- Sabotage, only when BOTH marks are there, \"all chat\" and [ally]: an ally who tells the enemies in all chat where my team is, what we plan or which spells are down (\"shaco on drake\", \"jungle is top\", \"no flash mid\") deliberately gives our team away: s = \"neg\", t = true. The same for an ally openly helping or cheering the enemies in all chat. The very same words in team chat are normal coordination (s = \"neu\", t = false), from an [enemy] or without marks normal banter or calls.\n\
- Only assume sarcasm when it is clearly recognizable: the previous messages show frustration or an argument, or there are clear signs like \"/s\", \"wow great job...\" after blaming someone, exaggerated praise with a mocking emote. Without such signs take messages literally: \"well that went really good\" is positive.\n\
- Gaming compliments are positive even if they sound like an accusation: \"are you smurfing\", \"smurf?\", \"how are you so good\", \"stop smurfing pls\", \"youre cracked\", \"insane\". Only negative if clearly meant as a put-down (\"smurf kid ruining games\").\n\
- s = \"neu\": plain information or coordination (\"drag 1 min\", \"mid mia\", \"ok\", pick coordination, timers), \
wanting to end the game quickly by winning (\"guys can we end plz\", \"how can we just end?\", \"lets end\"; surrender is \"ff\", \"15\", \"surrender\"), \
frustration about lag, ping, servers or bugs that blames nobody (\"lag again\", \"whats with riot servers ffs\"), laughing or filler (\"xd\", \"lol\", \"mhm\"), typos and fragments without clear meaning (\"F R\", \"cy\").\n\
{}- t = true only for toxic behavior aimed at a person: insults, racism, sexism, threats, wishing harm, deliberately tearing a person down. Otherwise false. Most negative messages are not toxic: blaming, sarcasm, ff, \"report x\" and complaints are s = \"neg\", t = false. Swearing about the game, the situation or oneself is not toxic. A rough nickname for an enemy character in banter (\"the fat one\") is not toxic. When unsure, t = false.\n\
- [censored] stands for a swear word hidden by the game's filter. Messages like \"go [censored] yourself\", \"[censored] you\", \"[censored] yourself\" are insults: s = \"neg\", t = true. Garbled characters in the middle of a sentence can also be a filtered swear word. But [censored] can also be a text recognition artifact (a gap in the line): if the words around it do not form an insult, ignore [censored] and rate the rest, e.g. \"Vayne [censored] r razor\" is a ping, \"mb sry [censored] ProVenT\" is an apology, \"[censored] n go with me\" is coordination. A [censored] next to garbled or meaningless words is an artifact, not toxic.\n\
- l: only if t = true: the language of the message as ISO 639-1 code (\"en\", \"de\", \"sv\" ...). Otherwise omit l.\n\
- e: only if t = true and the message is not in English: a short English translation of its meaning, without explanation. English messages containing [censored] count as English: no e. Otherwise omit e.\n\
- o: only if t = true: how original the insult is, {}\n\
Reply only with a JSON array, one entry per message, without any other text:\n\
[{{\"i\":0,\"s\":\"neu\",\"t\":false}},{{\"i\":1,\"s\":\"neg\",\"t\":true,\"l\":\"de\",\"e\":\"uninstall the game, idiot\",\"o\":2}}]\n",
        game.name.replace(['\n', '\r'], " "),
        game.hints,
        ORIGINALITY,
    );
    if !context.is_empty() {
        p.push_str("\nEarlier messages (context only, do not rate them):\n");
        for m in context {
            p.push_str(&format!("- {}\n", line(m)));
        }
    }
    p.push_str("\nMessages to rate:\n");
    for (i, m) in messages.iter().enumerate() {
        p.push_str(&format!("{i} {}\n", line(m)));
    }
    p
}

/// The last complete JSON list in a response. The model sometimes corrects itself
/// ("[...] Wait, ... Corrected: [...]"), so try the opening brackets from the back.
fn last_list(text: &str) -> Result<serde_json::Value, String> {
    let end = text.rfind(']').ok_or("no JSON list in the response")?;
    text[..end]
        .match_indices('[')
        .map(|(i, _)| i)
        .rev()
        .find_map(|start| serde_json::from_str::<serde_json::Value>(&text[start..=end]).ok().filter(|v| v.is_array()))
        .ok_or_else(|| "no valid JSON list in the response".to_string())
}

/// Parses the CLI response. Missing entries stay `None`.
pub fn parse_response(text: &str, count: usize) -> Result<Vec<Option<Verdict>>, String> {
    let list = last_list(text)?;
    let mut out = vec![None; count];
    for e in list.as_array().ok_or("not a list")? {
        let Some(i) = e.get("i").and_then(|x| x.as_u64()).map(|x| x as usize) else { continue };
        if i >= count {
            continue;
        }
        let rating = match e.get("s").and_then(|x| x.as_str()).unwrap_or("") {
            "pos" => Rating::Positive,
            "neg" => Rating::Negative,
            "neu" => Rating::Neutral,
            "ping" => Rating::Ping,
            _ => continue,
        };
        let toxic = rating != Rating::Ping && e.get("t").and_then(|x| x.as_bool()).unwrap_or(false);
        // Insults and taunts: toxic messages, and negative ones that are a jab at a person.
        let originality = (toxic || rating == Rating::Negative).then(|| score(e)).flatten();
        let taunt = toxic || originality.is_some_and(|o| o >= 1);
        let translation = translation(e).filter(|_| taunt);
        let lang = e
            .get("l")
            .and_then(|x| x.as_str())
            .map(|x| x.trim().to_lowercase())
            .filter(|x| taunt && (2..=3).contains(&x.len()) && x.chars().all(|c| c.is_ascii_lowercase()));
        out[i] = Some(Verdict { rating, toxic, translation, lang, originality });
    }
    Ok(out)
}

/// The English translation "e" of an entry, if there is one.
fn translation(e: &serde_json::Value) -> Option<String> {
    e.get("e").and_then(|x| x.as_str()).map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

/// The originality "o" of an entry, if it is a whole number from 0 to 10.
fn score(e: &serde_json::Value) -> Option<u8> {
    let o = e.get("o")?;
    let v = o.as_i64().or_else(|| o.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))?;
    (0..=10).contains(&v).then_some(v as u8)
}

/// An insult or negative message to rate for originality only (rated before the feature
/// existed, or first rated by the local model).
#[derive(Clone, Debug, Default)]
pub struct Insult {
    pub text: String,
    /// Written by an ally in all chat (the enemies read it): may be sabotage, not an insult.
    pub ally_all_chat: bool,
    /// English translation, if the insult is in another language.
    pub translation: Option<String>,
}

/// Prompt that only rates originality.
pub fn originality_prompt(game: &GameInfo, insults: &[Insult]) -> String {
    let mut p = format!(
        "Below are negative or toxic messages from the chat of the video game {}. The texts may contain \
gaming slang or text recognition errors; [censored] stands for a swear word hidden by the game's filter.\n\
For each entry give o: if the message insults, mocks or taunts a person (a witty jab counts too): how original it is, {} \
Also 0: a negative message that is no insult, taunt or jab at a person, e.g. complaints about the game or the situation, ff.\n\
If o is 1 or more, the message is not in English and no English translation is shown, also give e: a short English \
translation of its meaning, without explanation.\n\
Reply only with a JSON array, one entry per message, without any other text:\n\
[{{\"i\":0,\"o\":2}},{{\"i\":1,\"o\":7,\"e\":\"your aim is a weather forecast\"}},{{\"i\":2,\"o\":0}}]\n\nMessages:\n",
        game.name.replace(['\n', '\r'], " "),
        ORIGINALITY,
    );
    for (i, m) in insults.iter().enumerate() {
        let text: String = m.text.replace(['\n', '\r'], " ").chars().take(300).collect();
        p.push_str(&format!("{i} {}{text}", if m.ally_all_chat { "[ally in all chat] " } else { "" }));
        if let Some(t) = &m.translation {
            let t: String = t.replace(['\n', '\r'], " ").chars().take(200).collect();
            p.push_str(&format!(" (English: {t})"));
        }
        p.push('\n');
    }
    p
}

/// Prompt that checks whether insults may be shown on the public world leaderboard.
pub fn share_check_prompt(game: &GameInfo, insults: &[Insult]) -> String {
    let mut p = format!(
        "These insults were collected in the chat of the video game {}. They may be shown on a public leaderboard \
of the most original insults. Swearing and rude insults are fine there. For each entry answer ok = false if it contains any of: \
hate or slurs against a group (race, ethnicity, nationality, religion, gender, sexuality, disability), \
telling someone to kill or harm themselves, threats of real violence, sexual content about minors, \
a real person's name or a player name or Riot ID (names of game characters are fine), personal data, links, contacts or advertising. \
Otherwise ok = true. When unsure, ok = false.\n\
Reply only with a JSON array, one entry per insult, without any other text:\n\
[{{\"i\":0,\"ok\":true}},{{\"i\":1,\"ok\":false}}]\n\nInsults:\n",
        game.name.replace(['\n', '\r'], " "),
    );
    for (i, m) in insults.iter().enumerate() {
        let text: String = m.text.replace(['\n', '\r'], " ").chars().take(300).collect();
        p.push_str(&format!("{i} {text}"));
        if let Some(t) = &m.translation {
            let t: String = t.replace(['\n', '\r'], " ").chars().take(200).collect();
            p.push_str(&format!(" (English: {t})"));
        }
        p.push('\n');
    }
    p
}

/// Parses the answer to `share_check_prompt`. Anything unclear counts as not shareable.
pub fn parse_share_check(text: &str, count: usize) -> Result<Vec<bool>, String> {
    let mut out = vec![false; count];
    for e in last_list(text)?.as_array().ok_or("not a list")? {
        if let Some(i) = e.get("i").and_then(|x| x.as_u64()).map(|x| x as usize).filter(|i| *i < count) {
            out[i] = e.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
        }
    }
    Ok(out)
}

/// Parses the answer to `originality_prompt`: score and, for taunts, an English translation.
/// Missing entries stay `None`.
pub fn parse_originality(text: &str, count: usize) -> Result<Vec<Option<(u8, Option<String>)>>, String> {
    let mut out = vec![None; count];
    for e in last_list(text)?.as_array().ok_or("not a list")? {
        if let Some(i) = e.get("i").and_then(|x| x.as_u64()).map(|x| x as usize).filter(|i| *i < count) {
            out[i] = score(e).map(|o| (o, translation(e).filter(|_| o >= 1)));
        }
    }
    Ok(out)
}

/// Whether the player is signed in to the Claude Code CLI (`claude auth status`).
/// The CLI answers from its own credentials; ToxiCount does not look at them.
pub fn cli_signed_in(cli: &PathBuf) -> bool {
    let mut cmd = Command::new(cli);
    cmd.args(["auth", "status", "--json"]).env_remove("ANTHROPIC_API_KEY").stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.output()
        .ok()
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
        .and_then(|v| v["loggedIn"].as_bool())
        .unwrap_or(false)
}

// ---------------------------------------------------------------- API key

/// Model id for the API from the short names used in config.json ("sonnet", "haiku", "opus");
/// anything else is passed on as it is.
pub fn api_model(name: &str) -> String {
    match name.trim() {
        "sonnet" | "" => "claude-sonnet-5-5".into(),
        "haiku" => "claude-haiku-5-5".into(),
        "opus" => "claude-opus-5-5".into(),
        other => other.into(),
    }
}

const DPAPI_PREFIX: &str = "dpapi:";

/// Encrypts the API key for the current Windows user (DPAPI), so config.json (often synced to
/// OneDrive) does not hold it readable.
pub fn protect_key(key: &str) -> Result<String, String> {
    use base64::Engine;
    let data = dpapi(key.trim().as_bytes(), true)?;
    Ok(format!("{DPAPI_PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(data)))
}

/// The API key from config.json, decrypted. `None` if none is set or it cannot be decrypted
/// (config.json copied from another PC or user).
pub fn api_key(stored: &str) -> Option<String> {
    use base64::Engine;
    let b64 = stored.trim().strip_prefix(DPAPI_PREFIX)?;
    let data = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    String::from_utf8(dpapi(&data, false).ok()?).ok().filter(|k| !k.is_empty())
}

fn dpapi(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{LocalFree, HLOCAL};
        use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
        let blob_in = CRYPT_INTEGER_BLOB { cbData: input.len() as u32, pbData: input.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        let r = if protect {
            CryptProtectData(&blob_in, windows::core::w!("ToxiCount API key"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&blob_in, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        r.map_err(|e| e.to_string())?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Ok(bytes)
    }
    #[cfg(not(windows))]
    {
        let _ = (input, protect);
        Err("only on Windows".into())
    }
}

/// Sends one prompt to the Claude API with the player's own key. Low effort: the rating is a
/// short classification, and the answer is a JSON list.
pub fn run_api(key: &str, model: &str, prompt: &str) -> Result<String, String> {
    let body = serde_json::json!({
        "model": api_model(model),
        "max_tokens": 8000,
        "output_config": { "effort": "low" },
        "messages": [{ "role": "user", "content": prompt }],
    });
    let r = crate::http::request(
        "POST",
        "https://api.anthropic.com/v1/messages",
        &[("x-api-key", key), ("anthropic-version", "2026-10-21")],
        Some(&body.to_string()),
        Duration::from_secs(120),
    )
    .map_err(|e| format!("Claude API not reachable: {e}"))?;
    let json: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| format!("Claude API: unexpected answer (HTTP {})", r.status))?;
    if r.status != 200 {
        let msg = json["error"]["message"].as_str().unwrap_or("unknown error");
        return Err(match r.status {
            401 => "Claude API key is not valid: enter it again in the ToxiCount setup".into(),
            402 | 403 if msg.contains("credit") => "Claude API: no credit left on the Anthropic account".into(),
            _ => format!("Claude API error {}: {msg}", r.status),
        });
    }
    if json["stop_reason"] == "refusal" {
        return Err("Claude declined to rate these messages".into());
    }
    let text: String = json["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
    Ok(text)
}

/// Sends one prompt to the CLI and returns its answer. Usually takes a few seconds.
/// Own empty working folder of the CLI calls, so no project files (CLAUDE.md) are loaded.
pub fn workdir() -> PathBuf {
    std::env::temp_dir().join("toxicount")
}

pub fn run(cli: &PathBuf, model: &str, prompt: &str) -> Result<String, String> {
    let workdir = workdir();
    let _ = std::fs::create_dir_all(&workdir);

    let mut cmd = Command::new(cli);
    // Chat texts come from strangers: the CLI gets no tools, no MCP servers and no user
    // settings (hooks, permissions), so injected instructions cannot run anything.
    cmd.args(["-p", "--model", model, "--output-format", "text", "--max-turns", "1"])
        .args(["--tools", "", "--strict-mcp-config", "--setting-sources", ""])
        // No transcripts of other players' chat messages on disk.
        .arg("--no-session-persistence")
        .current_dir(&workdir)
        // Variables of a parent Claude session must not change how the CLI signs in.
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .env_remove("ANTHROPIC_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start CLI: {e}"))?;
    {
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        stdin.write_all(prompt.as_bytes()).map_err(|e| format!("writing to CLI: {e}"))?;
    }
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let read_out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let read_err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if start.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            return Err("CLI did not answer within 120 s".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let out = read_out.join().unwrap_or_default();
    let err = read_err.join().unwrap_or_default();
    if !status.success() {
        let reason = if out.trim().is_empty() { err.trim() } else { out.trim() };
        let reason: String = reason.chars().take(300).collect();
        let lower = reason.to_lowercase();
        if lower.contains("log in") || lower.contains("login") || lower.contains("authenticat") || lower.contains("/login") {
            return Err("Claude Code is not signed in: open the ToxiCount setup and use Set up Claude".into());
        }
        return Err(format!("CLI error: {reason}"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_with_surrounding_text() {
        let r = parse_response("Here: [{\"i\":1,\"s\":\"neg\",\"t\":true,\"l\":\"DE\",\"e\":\"you idiot\"},{\"i\":0,\"s\":\"pos\",\"t\":false,\"l\":\"en\",\"e\":\"x\"}] done", 3).unwrap();
        assert_eq!(r[0], Some(Verdict { rating: Rating::Positive, toxic: false, translation: None, lang: None, originality: None }));
        assert_eq!(r[1], Some(Verdict { rating: Rating::Negative, toxic: true, translation: Some("you idiot".into()), lang: Some("de".into()), originality: None }));
        assert_eq!(r[2], None);
    }

    #[test]
    fn prompt_lines() {
        let c = [Input { source: "ingame".into(), sender: "Stizza90 (Vayne)".into(), text: "mid top huge gap".into(), ..Default::default() }];
        let m = [Input { source: "ingame".into(), sender: "Shaclowns (Shaco)".into(), text: "gg".into(), own: true, ..Default::default() }];
        let p = prompt(&GameInfo { name: "League of Legends", hints: "- HINT\n" }, &c, &m);
        assert!(p.starts_with("You rate chat messages from the video game League of Legends."));
        assert!(p.contains("- HINT\n- t = true only"));
        assert!(p.contains("- [ingame] Stizza90 (Vayne): mid top huge gap\n"));
        assert!(p.ends_with("0 [ingame] Shaclowns (Shaco) [me]: gg\n"));
        // Channel and team when known.
        let m = Input {
            source: "ingame".into(),
            sender: "ScoobySniffer (Cassiopeia)".into(),
            text: "shaco on drake".into(),
            channel: "all".into(),
            team: "ally".into(),
            ..Default::default()
        };
        assert_eq!(line(&m), "[ingame, all chat] ScoobySniffer (Cassiopeia) [ally]: shaco on drake");
    }

    #[test]
    fn self_corrected_response() {
        let r = parse_response("[{\"i\":0,\"s\":\"neg\",\"t\":true,\"e\":\"x\"}]\n\nWait, it is English. Corrected:\n\n[{\"i\":0,\"s\":\"neg\",\"t\":false}]\n", 1).unwrap();
        assert_eq!(r[0], Some(Verdict { rating: Rating::Negative, toxic: false, translation: None, lang: None, originality: None }));
    }

    #[test]
    fn originality() {
        // Only for negative and toxic messages, only whole numbers from 0 to 10.
        let r = parse_response("[{\"i\":0,\"s\":\"neg\",\"t\":true,\"o\":7},{\"i\":1,\"s\":\"neg\",\"t\":false,\"o\":5},{\"i\":2,\"s\":\"neg\",\"t\":true,\"o\":0},{\"i\":3,\"s\":\"neg\",\"t\":true,\"o\":3.0},{\"i\":4,\"s\":\"neg\",\"t\":true,\"o\":\"8\"},{\"i\":5,\"s\":\"pos\",\"t\":false,\"o\":6}]", 6).unwrap();
        let o: Vec<Option<u8>> = r.iter().map(|v| v.as_ref().unwrap().originality).collect();
        assert_eq!(o, [Some(7), Some(5), Some(0), Some(3), None, None]);
        // Language and translation for taunts too, not for negative messages without a jab.
        let r = parse_response("[{\"i\":0,\"s\":\"neg\",\"t\":false,\"o\":6,\"l\":\"de\",\"e\":\"your map is a screensaver\"},{\"i\":1,\"s\":\"neg\",\"t\":false,\"o\":0,\"l\":\"de\",\"e\":\"ff\"}]", 2).unwrap();
        let v0 = r[0].as_ref().unwrap();
        assert_eq!((v0.toxic, v0.lang.as_deref(), v0.translation.as_deref()), (false, Some("de"), Some("your map is a screensaver")));
        assert_eq!(r[1], Some(Verdict { rating: Rating::Negative, toxic: false, translation: None, lang: None, originality: Some(0) }));
        assert_eq!(parse_originality("[{\"i\":0,\"o\":11}]", 1).unwrap(), [None]);
        assert_eq!(
            parse_originality("ok: [{\"i\":1,\"o\":9,\"e\":\"x\"},{\"i\":0,\"o\":-1},{\"i\":5,\"o\":4},{\"i\":2,\"o\":0,\"e\":\"y\"}]", 3).unwrap(),
            [None, Some((9, Some("x".into()))), Some((0, None))]
        );
        let p = originality_prompt(
            &GameInfo { name: "League of Legends", hints: "" },
            &[Insult { text: "noob".into(), ..Default::default() }, Insult { text: "du idiot".into(), translation: Some("you idiot".into()), ally_all_chat: true }],
        );
        assert!(p.ends_with("0 noob\n1 [ally in all chat] du idiot (English: you idiot)\n"));
        // The rating prompt asks o only for toxic messages: asking it for all negative ones made
        // Sonnet rate far fewer insults as toxic (measured 2026-12-15). Taunts get their score from
        // the originality prompt.
        assert!(prompt(&GameInfo { name: "x", hints: "" }, &[], &[]).contains("- o: only if t = true: how original the insult is, 1 to 10."));
    }

    #[test]
    fn share_check() {
        assert_eq!(parse_share_check("[{\"i\":0,\"ok\":true},{\"i\":2,\"ok\":\"yes\"}]", 3).unwrap(), [true, false, false]);
        let p = share_check_prompt(&GameInfo { name: "League of Legends", hints: "" }, &[Insult { text: "noob".into(), ..Default::default() }]);
        assert!(p.contains("public leaderboard") && p.ends_with("Insults:\n0 noob\n"));
    }

    #[test]
    fn api_key_roundtrip() {
        let stored = protect_key(" sk-ant-api03-test ").unwrap();
        assert!(stored.starts_with("dpapi:") && !stored.contains("sk-ant"));
        assert_eq!(api_key(&stored).as_deref(), Some("sk-ant-api03-test"));
        assert_eq!(api_key(""), None);
        assert_eq!(api_key("sk-ant-plain"), None);
        assert_eq!(api_model("sonnet"), "claude-sonnet-5-5");
    }

    #[test]
    fn broken_response() {
        assert!(parse_response("Failed to authenticate", 1).is_err());
    }
}
