//! Sets up what the rating needs, from nothing: Claude Code with its long-lived token, or
//! Ollama with the local model. Started from the setup window (also on the installer's request),
//! runs in a background thread and reports its progress.

use crate::claude;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What a running setup job is doing, for the setup window.
#[derive(Clone, Default)]
pub struct Progress {
    /// Current step in a few words.
    pub step: String,
    /// 0.0 to 1.0 when known (downloads).
    pub fraction: Option<f32>,
    /// Recent output lines (tokens masked).
    pub log: Vec<String>,
    /// Hint for the player, e.g. where to paste a code.
    pub hint: String,
    /// Sign-in page, in case the browser did not open.
    pub url: String,
    pub running: bool,
    /// Set when the job ended: Ok(summary) or Err(reason).
    pub result: Option<Result<String, String>>,
}

pub type Shared = Arc<Mutex<Progress>>;

const NO_WINDOW: u32 = 0x0800_0000;
const NEW_CONSOLE: u32 = 0x0000_0010;

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(NO_WINDOW);
    }
    cmd
}

fn set(p: &Shared, f: impl FnOnce(&mut Progress)) {
    f(&mut p.lock().unwrap());
}

fn step(p: &Shared, text: &str) {
    crate::config::log(&format!("Setup: {text}"));
    set(p, |s| {
        s.step = text.to_string();
        s.fraction = None;
        s.hint.clear();
    });
}

fn push_log(p: &Shared, line: &str) {
    let line = mask_token(line.trim());
    if line.is_empty() {
        return;
    }
    set(p, |s| {
        if s.log.last() != Some(&line) {
            s.log.push(line);
        }
        let n = s.log.len();
        if n > 8 {
            s.log.drain(..n - 8);
        }
    });
}

/// Starts a job in the background unless one is running. `job` returns the summary or an error.
pub fn start(p: &Shared, job: impl FnOnce(&Shared) -> Result<String, String> + Send + 'static) {
    {
        let mut s = p.lock().unwrap();
        if s.running {
            return;
        }
        *s = Progress { running: true, ..Default::default() };
    }
    let p = p.clone();
    std::thread::spawn(move || {
        let r = job(&p);
        match &r {
            Ok(m) => crate::config::log(&format!("Setup done: {m}")),
            Err(e) => crate::config::log(&format!("Setup failed: {e}")),
        }
        set(&p, |s| {
            s.running = false;
            s.fraction = None;
            s.hint.clear();
            s.result = Some(r);
        });
    });
}

// ---------------------------------------------------------------- Claude

/// Installs Claude Code if needed, signs in with `claude setup-token`, stores the token and
/// checks that a rating call works.
pub fn setup_claude(p: &Shared, configured_cli: &str, model: &str) -> Result<String, String> {
    let cli = match claude::find(configured_cli).filter(|c| c.is_file()) {
        Some(c) => c,
        None => {
            step(p, "Installing Claude Code (official installer from claude.ai)...");
            install_claude_code(p)?;
            // A configured path that does not exist is ignored now.
            claude::find("").filter(|c| c.is_file()).ok_or("Claude Code was installed, but claude.exe was not found")?
        }
    };
    if !claude::has_token() {
        step(p, "Signing in to Claude: log in in the browser window that opens...");
        let token = sign_in(p, &cli)?;
        save_token(&token)?;
    }
    step(p, "Testing a rating with Claude...");
    let answer = claude::run(&cli, model, "Reply with only the word OK.").map_err(|e| format!("Claude does not answer yet: {e}"))?;
    if !answer.to_uppercase().contains("OK") {
        return Err(format!("unexpected answer from Claude: {}", answer.chars().take(80).collect::<String>()));
    }
    Ok("Claude is set up".into())
}

/// Runs the official installer script (per user, no admin): `irm https://claude.ai/install.ps1 | iex`.
fn install_claude_code(p: &Shared) -> Result<(), String> {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "[Console]::OutputEncoding = [Text.Encoding]::UTF8; irm https://claude.ai/install.ps1 | iex"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = run_logged(p, hidden(&mut cmd), Duration::from_secs(600))?;
    if !out {
        return Err("the Claude Code installer failed (see the lines above)".into());
    }
    Ok(())
}

/// Starts `claude setup-token` in its own console window (it needs one for typing a code if the
/// browser asks for it) and reads its output from a file. Returns the token.
fn sign_in(p: &Shared, cli: &Path) -> Result<String, String> {
    let file = std::env::temp_dir().join(format!("toxicount-signin-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&file);
    // The console window shows only this note: the sign-in output goes to the file.
    let line = format!(
        "title ToxiCount: Claude sign-in & echo Sign in to Claude in the browser. & echo If the page shows a code, paste it here and press Enter. & \"{}\" setup-token > \"{}\" 2>&1",
        cli.display(),
        file.display()
    );
    let mut cmd = Command::new("cmd.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(NEW_CONSOLE).raw_arg(format!("/c \"{line}\""));
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start claude setup-token: {e}"))?;
    set(p, |s| s.hint = "Log in in the browser. If the page shows a code, paste it into the black \"ToxiCount: Claude sign-in\" window and press Enter.".into());
    let start = Instant::now();
    let read = || std::fs::read(&file).map(|b| strip_ansi(&String::from_utf8_lossy(&b))).unwrap_or_default();
    let result = loop {
        std::thread::sleep(Duration::from_millis(500));
        let text = read();
        for l in text.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev() {
            push_log(p, l);
        }
        if let Some(url) = find_sign_in_url(&text) {
            set(p, |s| s.url = url);
        }
        match child.try_wait() {
            // Only the complete output counts: a token may still be written while it runs.
            Ok(Some(_)) => break find_token(&read()).ok_or_else(|| "the sign-in ended without a token (cancelled or failed)".to_string()),
            Ok(None) if start.elapsed() > Duration::from_secs(900) => {
                let _ = child.kill();
                break Err("the sign-in took longer than 15 minutes".into());
            }
            Ok(None) => {}
            Err(e) => break Err(format!("sign-in: {e}")),
        }
    };
    // The file holds the token: never leave it behind.
    let _ = std::fs::remove_file(&file);
    result
}

/// Removes terminal color and cursor codes.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    while let Some(&n) = chars.peek() {
                        chars.next();
                        if ('@'..='~').contains(&n) {
                            // Cursor to line start or up: the following text replaces the line.
                            if matches!(n, 'G' | 'A' | 'F') {
                                out.push('\n');
                            }
                            break;
                        }
                    }
                }
                Some(']') => {
                    // OSC up to BEL or ESC \
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' || (n == '\u{1b}' && chars.peek() == Some(&'\\')) {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
        } else if c == '\r' {
            // Windows line ends are one break; a lone \r redraws the line.
            if chars.peek() != Some(&'\n') {
                out.push('\n');
            }
        } else if ('\u{2800}'..='\u{28ff}').contains(&c) {
            // Spinner characters.
        } else {
            out.push(c);
        }
    }
    out
}

const TOKEN_PREFIX: &str = "sk-ant-oat01-";

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// The long-lived token in the output of `claude setup-token`. Without a terminal the output
/// may be wrapped: a following line made only of token characters belongs to the token.
pub fn find_token(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        let Some(at) = l.find(TOKEN_PREFIX) else { continue };
        let mut token: String = l[at..].chars().take_while(|c| token_char(*c)).collect();
        let ends_at_line_end = l[at..].trim_end().len() == token.len();
        if ends_at_line_end {
            for next in &lines[i + 1..] {
                let n = next.trim();
                if !n.is_empty() && n.chars().all(token_char) && n.len() < 200 {
                    token.push_str(n);
                    // Only a full line can be followed by more of the token.
                    if n.len() < 40 {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        if token.len() >= TOKEN_PREFIX.len() + 40 {
            return Some(token);
        }
    }
    None
}

/// The sign-in address in the output (written twice in a row as a terminal link).
pub fn find_sign_in_url(text: &str) -> Option<String> {
    let at = text.find("https://claude.ai/oauth/authorize")?;
    let rest = &text[at..];
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let url = &rest[..end];
    let url = match url[8..].find("https://") {
        Some(i) => &url[..i + 8],
        None => url,
    };
    Some(url.to_string())
}

/// Hides a token in a log line.
fn mask_token(line: &str) -> String {
    if line.contains("https://claude.ai/oauth/") {
        return "Sign-in page opened in the browser".into();
    }
    match line.find(TOKEN_PREFIX) {
        Some(at) => format!("{}{}... (token received)", &line[..at], TOKEN_PREFIX),
        // The wrapped rest of a token: one long "word" with digits or - and _.
        None if line.len() >= 12 && line.chars().all(token_char) && line.chars().any(|c| c.is_ascii_digit() || c == '-' || c == '_') => "...".into(),
        None => line.to_string(),
    }
}

/// Stores the token as user environment variable CLAUDE_CODE_OAUTH_TOKEN (HKCU\Environment),
/// tells Windows about it and uses it in this process right away.
fn save_token(token: &str) -> Result<(), String> {
    set_user_env("CLAUDE_CODE_OAUTH_TOKEN", token)?;
    // SAFETY: only the setup thread changes the environment, before the rating reads it.
    unsafe { std::env::set_var("CLAUDE_CODE_OAUTH_TOKEN", token) };
    claude::forget_token();
    Ok(())
}

/// Sets a user environment variable like the Windows settings do, so new programs see it.
fn set_user_env(name: &str, value: &str) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
        let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let (key, name) = (HSTRING::from("Environment"), HSTRING::from(name));
        let r = RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), REG_SZ.0, Some(data.as_ptr() as *const _), (data.len() * 2) as u32);
        if r.is_err() {
            return Err(format!("cannot store the token: error {}", r.0));
        }
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(key.as_ptr() as isize), SMTO_ABORTIFHUNG, 3000, None);
    }
    Ok(())
}

// ---------------------------------------------------------------- Ollama

const OLLAMA_SETUP_URL: &str = "https://ollama.com/download/OllamaSetup.exe";

/// Installs Ollama if needed (official installer, per user), starts it and downloads the model.
pub fn setup_local(p: &Shared, ollama_url: &str, model: &str) -> Result<String, String> {
    if let Some(gb) = video_memory_gb() {
        push_log(p, &format!("Graphics card memory: {gb:.0} GB"));
        if gb < 5.5 {
            push_log(p, "Less than 6 GB video memory: the local model will run slowly (on the processor).");
        }
    }
    if !server_up(ollama_url) {
        let exe = match ollama_exe() {
            Some(e) => e,
            None => {
                install_ollama(p)?;
                ollama_exe().ok_or("Ollama was installed, but ollama.exe was not found")?
            }
        };
        step(p, "Starting Ollama...");
        start_ollama(&exe);
        let start = Instant::now();
        while !server_up(ollama_url) {
            if start.elapsed() > Duration::from_secs(90) {
                return Err("Ollama does not start (no answer on port 11434)".into());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    let exe = ollama_exe().ok_or("ollama.exe not found")?;
    step(p, &format!("Downloading the model {model}{}...", if model == crate::rater::PREFERRED_MODELS[0] { " (about 5 GB)" } else { "" }));
    pull(p, &exe, model)?;
    Ok(format!("Local model {model} is ready"))
}

fn server_up(url: &str) -> bool {
    crate::http::request("GET", &format!("{}/api/version", url.trim_end_matches('/')), &[], None, Duration::from_secs(2)).map(|r| r.status == 200).unwrap_or(false)
}

/// ollama.exe in the default per-user folder or on PATH.
fn ollama_exe() -> Option<PathBuf> {
    let local = std::env::var("LOCALAPPDATA").ok().map(|d| PathBuf::from(d).join("Programs").join("Ollama").join("ollama.exe"));
    if let Some(p) = local.filter(|p| p.is_file()) {
        return Some(p);
    }
    std::env::var("PATH").ok().and_then(|path| std::env::split_paths(&path).map(|d| d.join("ollama.exe")).find(|p| p.is_file()))
}

fn install_ollama(p: &Shared) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("toxicount-ollama-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let setup = dir.join("OllamaSetup.exe");
    step(p, "Downloading Ollama (official installer from ollama.com, about 2 GB)...");
    download(p, OLLAMA_SETUP_URL, &setup)?;
    step(p, "Checking the signature of the Ollama installer...");
    check_signature(&setup, "Ollama")?;
    step(p, "Installing Ollama...");
    let ok = hidden(Command::new(&setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]))
        .status()
        .map(|s| s.success())
        .map_err(|e| format!("cannot start the Ollama installer: {e}"))?;
    let _ = std::fs::remove_dir_all(&dir);
    if !ok {
        return Err("the Ollama installer failed".into());
    }
    Ok(())
}

/// Checks the Authenticode signature of a downloaded program: valid and from `publisher`.
fn check_signature(file: &Path, publisher: &str) -> Result<(), String> {
    let script = "$s = Get-AuthenticodeSignature -LiteralPath $env:TC_FILE; \"$($s.Status)|$($s.SignerCertificate.Subject)\"";
    let out = hidden(Command::new("powershell.exe").args(["-NoProfile", "-Command", script]).env("TC_FILE", file))
        .output()
        .map_err(|e| format!("cannot check the signature: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (status, subject) = text.split_once('|').unwrap_or((&text, ""));
    if status == "Valid" && subject.contains(publisher) {
        Ok(())
    } else {
        Err(format!("the downloaded installer is not signed by {publisher} ({status} {subject}), it was not started"))
    }
}

/// Downloads with curl.exe (part of Windows 10 and 11), the progress from the file size.
fn download(p: &Shared, url: &str, to: &Path) -> Result<(), String> {
    let total = hidden(Command::new("curl.exe").args(["-sIL", url]))
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<u64>().ok()))
                .last()
        })
        .filter(|t| *t > 0);
    let mut child = hidden(Command::new("curl.exe").args(["-sSL", "--fail", "-o"]).arg(to).arg(url))
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start curl.exe: {e}"))?;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                let mut err = String::new();
                if let Some(mut s) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut s, &mut err);
                }
                return Err(format!("download failed: {}", err.trim()));
            }
            return Ok(());
        }
        let have = std::fs::metadata(to).map(|m| m.len()).unwrap_or(0);
        set(p, |s| {
            s.fraction = total.map(|t| (have as f32 / t as f32).min(1.0));
            s.hint = format!("{:.0} MB{}", have as f64 / 1e6, total.map(|t| format!(" of {:.0} MB", t as f64 / 1e6)).unwrap_or_default());
        });
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Starts the Ollama tray app (it runs the server), or the server alone.
fn start_ollama(exe: &Path) {
    let app = exe.with_file_name("ollama app.exe");
    let _ = if app.is_file() { hidden(&mut Command::new(app)).spawn() } else { hidden(Command::new(exe).arg("serve")).spawn() };
}

/// `ollama pull` with its progress ("pulling 39896a2c775f:  45% ▕██  ▏ 2.1 GB/4.6 GB").
fn pull(p: &Shared, exe: &Path, model: &str) -> Result<(), String> {
    let mut child = hidden(Command::new(exe).args(["pull", model]))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start ollama pull: {e}"))?;
    let mut err = child.stderr.take().ok_or("no output")?;
    let mut buf = [0u8; 4096];
    let (mut raw, mut text) = (Vec::<u8>::new(), String::new());
    let mut last = String::new();
    loop {
        let n = std::io::Read::read(&mut err, &mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        // Keep an escape code or a character cut by the read for the next round.
        let keep = raw.iter().rposition(|b| *b == 0x1b).filter(|i| raw.len() - i < 12 && !raw[i + 1..].iter().skip(1).any(|b| b.is_ascii_alphabetic())).unwrap_or(raw.len());
        let keep = (keep.saturating_sub(3)..=keep).rev().find(|i| *i == raw.len() || std::str::from_utf8(&raw[..*i]).is_ok()).unwrap_or(keep);
        text.push_str(&strip_ansi(&String::from_utf8_lossy(&raw[..keep])));
        raw.drain(..keep);
        let complete = match text.rfind('\n') {
            Some(i) => text.drain(..=i).collect::<String>(),
            None => continue,
        };
        for l in complete.lines().map(str::trim).filter(|l| !l.is_empty()) {
            last = l.to_string();
            if let Some(f) = pull_fraction(l) {
                set(p, |s| {
                    s.fraction = Some(f);
                    s.hint = l.split('▕').next().unwrap_or(l).trim().to_string() + l.rsplit('▏').next().map(|r| format!("  {}", r.trim())).unwrap_or_default().as_str();
                });
            } else {
                push_log(p, l);
            }
        }
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err(format!("ollama pull failed: {last}"))
    }
}

/// The percentage of a pull progress line, if it has one.
pub fn pull_fraction(line: &str) -> Option<f32> {
    let i = line.find('%')?;
    let digits: String = line[..i].chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
    digits.parse::<f32>().ok().filter(|v| *v <= 100.0).map(|v| v / 100.0)
}

/// Largest video memory of the graphics cards in GB, from the driver entries in the registry.
fn video_memory_gb() -> Option<f64> {
    let out = hidden(Command::new("reg").args([
        "query",
        r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}",
        "/s",
        "/v",
        "HardwareInformation.qwMemorySize",
    ]))
    .output()
    .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains("qwMemorySize"))
        .filter_map(|l| l.split_whitespace().last())
        .filter_map(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        .max()
        .map(|b| b as f64 / (1u64 << 30) as f64)
}

/// Runs a command, logs its output lines and waits. Returns whether it succeeded.
fn run_logged(p: &Shared, cmd: &mut Command, limit: Duration) -> Result<bool, String> {
    let mut child = cmd.spawn().map_err(|e| format!("cannot start {:?}: {e}", cmd.get_program()))?;
    let mut readers = Vec::new();
    for stream in [child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
        let p = p.clone();
        readers.push(std::thread::spawn(move || {
            let mut r = std::io::BufReader::new(stream);
            let mut line = String::new();
            while std::io::BufRead::read_line(&mut r, &mut line).unwrap_or(0) > 0 {
                push_log(&p, &strip_ansi(&line));
                line.clear();
            }
        }));
    }
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            return Err("took too long".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    for r in readers {
        let _ = r.join();
    }
    Ok(status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_from_output() {
        let t = format!("{TOKEN_PREFIX}{}", "a1B2_c3-".repeat(12));
        let plain = format!("\u{1b}[32m✓\u{1b}[0m Long-lived token created:\n\n{t}\n\nStore it as CLAUDE_CODE_OAUTH_TOKEN.\n");
        assert_eq!(find_token(&strip_ansi(&plain)).as_deref(), Some(t.as_str()));
        // Wrapped at 80 characters without a terminal.
        let (a, b) = t.split_at(80);
        let wrapped = format!("Your token:\n{a}\n{b}\nUse this token ...\n");
        assert_eq!(find_token(&wrapped).as_deref(), Some(t.as_str()));
        assert_eq!(find_token("Opening browser to sign in...\nPaste code here if prompted >"), None);
        assert_eq!(find_token(&format!("{TOKEN_PREFIX}short")), None);
        assert!(!mask_token(&format!("token: {t}")).contains("a1B2"));
        let out = strip_ansi("Use the URL below to sign in\n\n\u{1b}]8;id=x;https://claude.ai/oauth/authorize?code=true&state=abc\u{1b}\\https://claude.ai/oauth/authorize?code=true&state=abc\u{1b}]8;;\u{1b}\\\n");
        assert_eq!(find_sign_in_url(&out).as_deref(), Some("https://claude.ai/oauth/authorize?code=true&state=abc"));
    }

    /// Opens a console window, so only on request: cargo test -- --ignored fake_sign_in
    #[test]
    #[ignore]
    fn fake_sign_in() {
        let dir = std::env::temp_dir().join("toxicount-fake-cli");
        std::fs::create_dir_all(&dir).unwrap();
        let cli = dir.join("claude.cmd");
        let t = format!("{TOKEN_PREFIX}{}", "Zx9_y8-W".repeat(12));
        let (a, b) = t.split_at(80);
        std::fs::write(&cli, format!("@echo off\r\necho Welcome\r\nping -n 3 127.0.0.1 >nul\r\necho Your OAuth token:\r\necho {a}\r\necho {b}\r\necho Store this token securely.\r\n")).unwrap();
        let p: Shared = Default::default();
        assert_eq!(sign_in(&p, &cli).unwrap(), t);
        let log = p.lock().unwrap().log.join("\n");
        assert!(!log.contains("Zx9_y8"), "token in the log: {log}");
        let left = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("toxicount-signin-{}", std::process::id()))).count();
        assert_eq!(left, 0, "token file left behind");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn user_env() {
        let name = format!("TOXICOUNT_TEST_{}", std::process::id());
        set_user_env(&name, "value 1").unwrap();
        let out = Command::new("reg").args(["query", r"HKCU\Environment", "/v", &name]).output().unwrap();
        let _ = Command::new("reg").args(["delete", r"HKCU\Environment", "/v", &name, "/f"]).output();
        assert!(String::from_utf8_lossy(&out.stdout).contains("REG_SZ    value 1"));
    }

    #[test]
    fn pull_progress() {
        assert_eq!(pull_fraction("pulling 39896a2c775f:  45% ▕██      ▏ 2.1 GB/4.6 GB  50 MB/s  51s"), Some(0.45));
        assert_eq!(pull_fraction("pulling manifest"), None);
        assert_eq!(pull_fraction("verifying sha256 digest"), None);
        assert_eq!(strip_ansi("\u{1b}[?25lpulling\u{1b}[K 10%\r"), "pulling 10%\n");
        assert_eq!(strip_ansi("a\r\nb\r20%"), "a\nb\n20%");
        assert_eq!(strip_ansi("\u{1b}[?25l\u{1b}[2K\u{1b}[1Gpulling manifest ⠋\u{1b}[2K\u{1b}[1Gpulling manifest ⠙"), "\npulling manifest \npulling manifest ");
    }
}
