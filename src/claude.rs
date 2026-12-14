//! Rating messages with the Claude Code CLI (runs on the Claude subscription).
//!
//! To run without an interactive login, the CLI needs a long-lived token: run
//! `claude setup-token` once and store the token as the user environment variable
//! `CLAUDE_CODE_OAUTH_TOKEN`.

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
}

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
- s = \"neu\": plain information or coordination (\"drag 1 min\", \"mid mia\", \"ok\", pick coordination, timers), laughing or filler (\"xd\", \"lol\", \"mhm\"), typos and fragments without clear meaning (\"F R\", \"cy\").\n\
{}- t = true only for toxic behavior aimed at a person: insults, racism, sexism, threats, wishing harm, deliberately tearing a person down. Otherwise false. Most negative messages are not toxic: blaming, sarcasm, ff, \"report x\" and complaints are s = \"neg\", t = false. Swearing about the game, the situation or oneself is not toxic. A rough nickname for an enemy character in banter (\"the fat one\") is not toxic. When unsure, t = false.\n\
- [censored] stands for a swear word hidden by the game's filter. Messages like \"go [censored] yourself\", \"[censored] you\", \"[censored] yourself\" are insults: s = \"neg\", t = true. Garbled characters in the middle of a sentence can also be a filtered swear word. But [censored] can also be a text recognition artifact (a gap in the line): if the words around it do not form an insult, ignore [censored] and rate the rest, e.g. \"Vayne [censored] r razor\" is a ping, \"mb sry [censored] ProVenT\" is an apology, \"[censored] n go with me\" is coordination. A [censored] next to garbled or meaningless words is an artifact, not toxic.\n\
- l: only if t = true: the language of the message as ISO 639-1 code (\"en\", \"de\", \"sv\" ...). Otherwise omit l.\n\
- e: only if t = true and the message is not in English: a short English translation of its meaning, without explanation. English messages containing [censored] count as English: no e. Otherwise omit e.\n\
Reply only with a JSON array, one entry per message, without any other text:\n\
[{{\"i\":0,\"s\":\"neu\",\"t\":false}},{{\"i\":1,\"s\":\"neg\",\"t\":true,\"l\":\"de\",\"e\":\"uninstall the game, idiot\"}}]\n",
        game.name.replace(['\n', '\r'], " "),
        game.hints,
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

/// Parses the CLI response. Missing entries stay `None`.
pub fn parse_response(text: &str, count: usize) -> Result<Vec<Option<Verdict>>, String> {
    let end = text.rfind(']').ok_or("no JSON list in the response")?;
    // The model sometimes corrects itself ("[...] Wait, ... Corrected: [...]"): the last
    // complete list counts, so try the opening brackets from the back.
    let list: serde_json::Value = text[..end]
        .match_indices('[')
        .map(|(i, _)| i)
        .rev()
        .find_map(|start| serde_json::from_str::<serde_json::Value>(&text[start..=end]).ok().filter(|v| v.is_array()))
        .ok_or("no valid JSON list in the response")?;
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
        let translation = e
            .get("e")
            .and_then(|x| x.as_str())
            .map(|x| x.trim().to_string())
            .filter(|x| toxic && !x.is_empty());
        let lang = e
            .get("l")
            .and_then(|x| x.as_str())
            .map(|x| x.trim().to_lowercase())
            .filter(|x| toxic && (2..=3).contains(&x.len()) && x.chars().all(|c| c.is_ascii_lowercase()));
        out[i] = Some(Verdict { rating, toxic, translation, lang });
    }
    Ok(out)
}

/// The long-lived token. Processes started from another program (a terminal, the watcher)
/// may not have the user environment variable, so it is also read from `HKCU\Environment`.
fn oauth_token() -> Option<String> {
    static TOKEN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    TOKEN
        .get_or_init(|| {
            if let Ok(t) = std::env::var("CLAUDE_CODE_OAUTH_TOKEN") {
                if !t.trim().is_empty() {
                    return Some(t.trim().to_string());
                }
            }
            let mut cmd = Command::new("reg");
            cmd.args(["query", r"HKCU\Environment", "/v", "CLAUDE_CODE_OAUTH_TOKEN"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let out = cmd.output().ok()?;
            let text = String::from_utf8_lossy(&out.stdout);
            text.lines()
                .find(|l| l.contains("CLAUDE_CODE_OAUTH_TOKEN"))
                .and_then(|l| l.split_whitespace().last())
                .map(str::to_string)
                .filter(|t| t.len() > 20)
        })
        .clone()
}

/// Whether the long-lived token for the CLI is set up.
pub fn has_token() -> bool {
    oauth_token().is_some()
}

/// Calls the CLI. Usually takes a few seconds.
pub fn rate(cli: &PathBuf, model: &str, game: &GameInfo, context: &[Input], messages: &[Input]) -> Result<Vec<Option<Verdict>>, String> {
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    // Own empty working folder, so no project files (CLAUDE.md) are loaded.
    let workdir = std::env::temp_dir().join("toxicount");
    let _ = std::fs::create_dir_all(&workdir);

    let mut cmd = Command::new(cli);
    // Chat texts come from strangers: the CLI gets no tools, no MCP servers and no user
    // settings (hooks, permissions), so injected instructions cannot run anything.
    cmd.args(["-p", "--model", model, "--output-format", "text", "--max-turns", "1"])
        .args(["--tools", "", "--strict-mcp-config", "--setting-sources", ""])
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
    match oauth_token() {
        Some(t) => {
            cmd.env("CLAUDE_CODE_OAUTH_TOKEN", t);
        }
        None => return Err("Claude token missing: run `claude setup-token` and set CLAUDE_CODE_OAUTH_TOKEN (see README)".into()),
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start CLI: {e}"))?;
    {
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        stdin.write_all(prompt(game, context, messages).as_bytes()).map_err(|e| format!("writing to CLI: {e}"))?;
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
        return Err(format!("CLI error: {reason}"));
    }
    parse_response(&out, messages.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_with_surrounding_text() {
        let r = parse_response("Here: [{\"i\":1,\"s\":\"neg\",\"t\":true,\"l\":\"DE\",\"e\":\"you idiot\"},{\"i\":0,\"s\":\"pos\",\"t\":false,\"l\":\"en\",\"e\":\"x\"}] done", 3).unwrap();
        assert_eq!(r[0], Some(Verdict { rating: Rating::Positive, toxic: false, translation: None, lang: None }));
        assert_eq!(r[1], Some(Verdict { rating: Rating::Negative, toxic: true, translation: Some("you idiot".into()), lang: Some("de".into()) }));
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
        assert_eq!(r[0], Some(Verdict { rating: Rating::Negative, toxic: false, translation: None, lang: None }));
    }

    #[test]
    fn broken_response() {
        assert!(parse_response("Failed to authenticate", 1).is_err());
    }
}
