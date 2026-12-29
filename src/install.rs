//! Sets up what the rating needs, from nothing: Ollama with the local model, or Claude (the
//! player's own API key, or Claude Code with the player's own sign-in). Started from the setup window (also on the installer's request),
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

pub fn hidden(cmd: &mut Command) -> &mut Command {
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

/// Installs Claude Code if needed, lets the player sign in to it themself (`claude auth login`
/// in its own window: the CLI keeps the sign-in, ToxiCount never sees it) and checks that a
/// rating call works.
pub fn setup_claude(p: &Shared, configured_cli: &str, model: &str) -> Result<String, String> {
    let cli = match claude::find(configured_cli).filter(|c| c.is_file()) {
        Some(c) => c,
        None => {
            step(p, "Installing Claude Code (official installer from claude.ai)...");
            install_claude_code(p)?;
            Installed::update(|i| i.claude_code = true);
            // A configured path that does not exist is ignored now.
            claude::find("").filter(|c| c.is_file()).ok_or("Claude Code was installed, but claude.exe was not found")?
        }
    };
    if !claude::cli_signed_in(&cli) {
        step(p, "Sign in to Claude Code in the window that opens...");
        login(p, &cli)?;
    }
    step(p, "Testing a rating with Claude...");
    let answer = claude::run(&cli, model, "Reply with only the word OK.").map_err(|e| format!("Claude does not answer yet: {e}"))?;
    if !answer.to_uppercase().contains("OK") {
        return Err(format!("unexpected answer from Claude: {}", answer.chars().take(80).collect::<String>()));
    }
    Ok("Claude Code is signed in".into())
}

/// Checks the player's own API key with a short call and stores it encrypted in config.json.
pub fn setup_api_key(p: &Shared, key: &str, model: &str) -> Result<String, String> {
    let key = key.trim();
    if !key.starts_with("sk-ant-") || key.starts_with("sk-ant-oat") {
        return Err("this is not an Anthropic API key (it starts with sk-ant-api...; create one at console.anthropic.com)".into());
    }
    step(p, "Checking the API key...");
    let answer = claude::run_api(key, model, "Reply with only the word OK.")?;
    if !answer.to_uppercase().contains("OK") {
        return Err(format!("unexpected answer from Claude: {}", answer.chars().take(80).collect::<String>()));
    }
    let stored = claude::protect_key(key)?;
    crate::config::update(|c| c.anthropic_api_key = stored);
    Ok("API key checked and saved (encrypted for your Windows user)".into())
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

/// Opens `claude auth login` in its own console window, where the player signs in themself,
/// and waits until the CLI reports a sign-in. Nothing of the sign-in passes through ToxiCount.
fn login(p: &Shared, cli: &Path) -> Result<(), String> {
    let line = format!("title ToxiCount: Claude Code sign-in & \"{}\" auth login", cli.display());
    let mut cmd = Command::new("cmd.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(NEW_CONSOLE).raw_arg(format!("/c \"{line}\""));
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start claude auth login: {e}"))?;
    set(p, |s| s.hint = "Sign in in the browser. If the page shows a code, paste it into the black \"ToxiCount: Claude Code sign-in\" window and press Enter.".into());
    let cli = cli.to_path_buf();
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(2));
        if claude::cli_signed_in(&cli) {
            return Ok(());
        }
        match child.try_wait() {
            Ok(Some(_)) => {
                return if claude::cli_signed_in(&cli) { Ok(()) } else { Err("the sign-in window was closed before the sign-in finished".into()) };
            }
            Ok(None) if start.elapsed() > Duration::from_secs(900) => {
                let _ = child.kill();
                return Err("the sign-in took longer than 15 minutes".into());
            }
            Ok(None) => {}
            Err(e) => return Err(format!("sign-in: {e}")),
        }
    }
}

/// Removes the long-lived token that ToxiCount 0.1.0-beta.10 and beta.11 stored themselves
/// (only that one, recognized by its fingerprint): Anthropic does not allow third-party apps to
/// store Claude sign-in tokens. A token the player set up on their own stays.
pub fn remove_legacy_token() {
    let i = Installed::load();
    let Some(fp) = &i.token else { return };
    if user_env("CLAUDE_CODE_OAUTH_TOKEN").map(|v| fingerprint(&v) == *fp).unwrap_or(false) {
        remove_user_env("CLAUDE_CODE_OAUTH_TOKEN");
        crate::config::log("Removed the Claude token stored by an earlier ToxiCount setup: sign in to Claude Code with the setup (Set up Claude) or use an API key");
    }
    Installed::update(|i| i.token = None);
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

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

/// Hides anything that looks like an Anthropic key or token in a log line.
fn mask_token(line: &str) -> String {
    match line.find("sk-ant-") {
        Some(at) => format!("{}sk-ant-... (hidden)", &line[..at]),
        // The wrapped rest of a key: one long "word" with digits or - and _.
        None if line.len() >= 12 && line.chars().all(token_char) && line.chars().any(|c| c.is_ascii_digit() || c == '-' || c == '_') => "...".into(),
        None => line.to_string(),
    }
}

#[cfg(test)]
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
            return Err(format!("cannot store the variable: error {}", r.0));
        }
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(key.as_ptr() as isize), SMTO_ABORTIFHUNG, 3000, None);
    }
    Ok(())
}

/// Removes a user environment variable and tells Windows about it.
fn remove_user_env(name: &str) {
    let _ = hidden(Command::new("reg").args(["delete", r"HKCU\Environment", "/v", name, "/f"])).output();
    #[cfg(windows)]
    unsafe {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
        let env = HSTRING::from("Environment");
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(env.as_ptr() as isize), SMTO_ABORTIFHUNG, 3000, None);
    }
}

fn user_env(name: &str) -> Option<String> {
    let out = hidden(Command::new("reg").args(["query", r"HKCU\Environment", "/v", name])).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find(|l| l.contains(name)).and_then(|l| l.split_whitespace().last()).map(str::to_string)
}

/// Stable, non-reversible fingerprint (FNV-1a), to recognize the token without storing it.
fn fingerprint(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

// ---------------------------------------------------------------- What the setup installed

/// What ToxiCount's setup installed itself (`installed.json` in the data folder). Only this is
/// offered for removal when ToxiCount is uninstalled; what was there before stays.
#[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
pub struct Installed {
    #[serde(default)]
    pub claude_code: bool,
    /// Fingerprint of the token the setup stored.
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub ollama: bool,
    #[serde(default)]
    pub models: Vec<String>,
}

impl Installed {
    fn path() -> PathBuf {
        crate::config::data_dir().join("installed.json")
    }

    pub fn load() -> Installed {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn update(f: impl FnOnce(&mut Installed)) {
        let mut i = Self::load();
        f(&mut i);
        if let Ok(text) = serde_json::to_string_pretty(&i) {
            let _ = std::fs::create_dir_all(crate::config::data_dir());
            let _ = std::fs::write(Self::path(), text);
        }
    }
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default())
}

/// Folder in which Claude Code kept transcripts of ToxiCount's rating calls (before
/// `--no-session-persistence`): the working folder with every other character as "-".
fn transcripts_dir() -> PathBuf {
    let name: String = claude::workdir().to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    home().join(".claude").join("projects").join(name)
}

/// What `remove_extras` would remove, one line each (for the uninstaller).
pub fn extras_summary() -> Vec<String> {
    let i = Installed::load();
    let mut out = Vec::new();
    if !i.models.is_empty() && !i.ollama {
        out.push(format!("Local model {}", i.models.join(", ")));
    }
    if i.ollama && ollama_exe().is_some() {
        out.push("Ollama, with all its models".to_string());
    }
    if i.claude_code && home().join(".local").join("bin").join("claude.exe").is_file() {
        out.push("Claude Code, with its settings".to_string());
    }
    if let Some(fp) = &i.token {
        if user_env("CLAUDE_CODE_OAUTH_TOKEN").map(|v| fingerprint(&v) == *fp).unwrap_or(false) {
            out.push("Claude sign-in token (CLAUDE_CODE_OAUTH_TOKEN)".to_string());
        }
    }
    if !i.claude_code && transcripts_dir().is_dir() {
        out.push("Old Claude transcripts of ToxiCount ratings".to_string());
    }
    out
}

/// Removes what the setup installed (see `Installed`) and the old transcripts. Returns what was
/// done, one line each; failures are reported, the rest goes on.
pub fn remove_extras(ollama_url: &str) -> Vec<String> {
    let i = Installed::load();
    let mut done = Vec::new();
    let mut note = |r: Result<String, String>| done.push(match r {
        Ok(m) => m,
        Err(e) => format!("FAILED: {e}"),
    });
    if !i.models.is_empty() && !i.ollama {
        // Ollama stays: remove only the model (needs the server).
        if let Some(exe) = ollama_exe() {
            if !server_up(ollama_url) {
                start_ollama(&exe);
                let start = Instant::now();
                while !server_up(ollama_url) && start.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            for m in &i.models {
                let ok = hidden(Command::new(&exe).args(["rm", m])).output().map(|o| o.status.success()).unwrap_or(false);
                note(if ok { Ok(format!("Removed model {m}")) } else { Err(format!("could not remove model {m}")) });
            }
        }
    }
    if i.ollama {
        note(remove_ollama());
    }
    if i.claude_code {
        note(remove_claude_code());
    } else if transcripts_dir().is_dir() {
        note(std::fs::remove_dir_all(transcripts_dir()).map(|_| "Removed old Claude transcripts".to_string()).map_err(|e| format!("transcripts: {e}")));
    }
    if let Some(fp) = &i.token {
        if user_env("CLAUDE_CODE_OAUTH_TOKEN").map(|v| fingerprint(&v) == *fp).unwrap_or(false) {
            remove_user_env("CLAUDE_CODE_OAUTH_TOKEN");
            note(Ok("Removed the Claude token".into()));
        }
    }
    let _ = std::fs::remove_file(Installed::path());
    for l in &done {
        crate::config::log(&format!("Uninstall: {l}"));
    }
    done
}

fn remove_ollama() -> Result<String, String> {
    let exe = ollama_exe().ok_or("Ollama is already gone")?;
    let dir = exe.parent().ok_or("no folder")?.to_path_buf();
    // Only processes started from this Ollama folder.
    let script = "Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($env:TC_DIR + '\\', 'OrdinalIgnoreCase') } | Stop-Process -Force";
    let _ = hidden(Command::new("powershell.exe").args(["-NoProfile", "-Command", script]).env("TC_DIR", &dir)).output();
    std::thread::sleep(Duration::from_secs(1));
    let uninstaller = dir.join("unins000.exe");
    if !uninstaller.is_file() {
        return Err(format!("Ollama uninstaller not found in {}", dir.display()));
    }
    let ok = hidden(Command::new(&uninstaller).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]))
        .status()
        .map(|s| s.success())
        .map_err(|e| format!("cannot start the Ollama uninstaller: {e}"))?;
    if !ok {
        return Err("the Ollama uninstaller failed".into());
    }
    // Models and keys; installed by ToxiCount, so nobody else's.
    let _ = std::fs::remove_dir_all(home().join(".ollama"));
    Ok("Removed Ollama and its models".into())
}

fn remove_claude_code() -> Result<String, String> {
    let h = home();
    let bin = h.join(".local").join("bin").join("claude.exe");
    // No taskkill: other claude.exe (the desktop app, a terminal session) must keep running.
    let mut failed = Vec::new();
    if bin.exists() {
        if let Err(e) = std::fs::remove_file(&bin) {
            failed.push(format!("{}: {e}", bin.display()));
        }
    }
    for d in [h.join(".local").join("share").join("claude"), h.join(".local").join("state").join("claude"), h.join(".cache").join("claude"), h.join(".claude")] {
        if d.exists() {
            if let Err(e) = std::fs::remove_dir_all(&d) {
                failed.push(format!("{}: {e}", d.display()));
            }
        }
    }
    let _ = std::fs::remove_file(h.join(".claude.json"));
    // Empty folders the installer created (remove_dir only removes empty ones).
    for d in [h.join(".local").join("bin"), h.join(".local").join("share"), h.join(".local").join("state"), h.join(".local"), h.join(".cache")] {
        let _ = std::fs::remove_dir(d);
    }
    if failed.is_empty() {
        Ok("Removed Claude Code".into())
    } else {
        Err(format!("Claude Code partly removed: {}", failed.join("; ")))
    }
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
                Installed::update(|i| i.ollama = true);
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
    let had_model = crate::rater::ollama_models(ollama_url).unwrap_or_default().iter().any(|m| m == model.trim_end_matches(":latest"));
    step(p, &format!("Downloading the model {model}{}...", if model == crate::rater::PREFERRED_MODELS[0] { " (about 5 GB)" } else { "" }));
    pull(p, &exe, model)?;
    if !had_model {
        Installed::update(|i| {
            if !i.models.iter().any(|m| m == model) {
                i.models.push(model.to_string());
            }
        });
    }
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
    fn keys_masked() {
        assert!(!mask_token("key: sk-ant-api03-abcdef123").contains("abcdef"));
        assert_eq!(mask_token("Installing Claude Code"), "Installing Claude Code");
    }

    #[test]
    fn user_env_roundtrip() {
        let name = format!("TOXICOUNT_TEST_{}", std::process::id());
        set_user_env(&name, "value1").unwrap();
        let read = user_env(&name);
        remove_user_env(&name);
        assert_eq!(read.as_deref(), Some("value1"));
        assert_eq!(user_env(&name), None);
        assert_eq!(fingerprint("abc"), fingerprint("abc"));
        assert_ne!(fingerprint("abc"), fingerprint("abd"));
        assert_eq!(fingerprint(""), "cbf29ce484222325");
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
