//! New versions from the project's releases on GitHub.
//!
//! Nothing is asked or loaded unless the player clicked the button or switched automatic updates
//! on. Only the name and version of the program go out. The setup is checked against the SHA-256
//! that GitHub publishes, and runs after ToxiCount ended, never while a match is running. Copies
//! that were not installed with the setup (portable zip) only show the notice.

use crate::config::{self, log};
use crate::engine::Shared;
use crate::{adapters, http, setup};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PAGE: &str = "https://github.com/nicoflbr/ToxiCount/releases/latest";
const LATEST: &str = "https://api.github.com/repos/nicoflbr/ToxiCount/releases/latest";

/// Until the first automatic check, between two of them, and after one that did not work.
const FIRST: Duration = Duration::from_secs(20);
const AGAIN: Duration = Duration::from_secs(6 * 3600);
const RETRY: Duration = Duration::from_secs(30 * 60);
const MAX_ANSWER: usize = 2 * 1024 * 1024;
const MAX_SETUP: usize = 100 * 1024 * 1024;
/// An automatic update that did not work is not tried forever.
const MAX_TRIES: u64 = 2;

const DURING_GAME: &str = "Not possible during a game. Try again when you are back in the lobby.";

type Number = (u32, u32, u32);

/// "v1.10.2" -> (1, 10, 2). Anything else, such as a beta, is no version to offer.
fn number(version: &str) -> Option<Number> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.').map(|p| {
        p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok()).flatten()
    });
    let n = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(n)
}

fn text((a, b, c): Number) -> String {
    format!("{a}.{b}.{c}")
}

/// Only GitHub, only encrypted. Also asked for every redirect.
fn allowed(url: &str) -> bool {
    let Ok((true, host, 443, path)) = http::split_url(url) else { return false };
    host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && path.bytes().all(|b| b.is_ascii_graphic())
        && (host == "github.com" || host == "api.github.com" || host.ends_with(".githubusercontent.com"))
}

/// Loads a file from GitHub, for at most 10 minutes and as long as `go_on` agrees.
fn fetch(url: &str, limit: usize, go_on: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    let start = Instant::now();
    let go_on = || start.elapsed() < Duration::from_secs(600) && go_on();
    let mut url = url.to_string();
    for _ in 0..5 {
        if !allowed(&url) {
            return Err("The download address is not on GitHub, nothing was loaded.".into());
        }
        let r = http::request_while("GET", &url, &[], None, Duration::from_secs(30), limit, &go_on);
        let r = r.map_err(|_| if go_on() { "GitHub cannot be reached. Please check your internet connection." } else { "The download was stopped." })?;
        match (r.status, r.location) {
            (200, _) => return Ok(r.body),
            (301 | 302 | 303 | 307 | 308, Some(to)) => url = to,
            (status, _) => return Err(format!("GitHub does not answer as expected (error {status}). Please try again later.")),
        }
    }
    Err("GitHub does not answer as expected. Please try again later.".into())
}

/// SHA-256 as lowercase hex, from Windows.
fn sha256(data: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) }.is_ok().then(|| hash.iter().map(|b| format!("{b:02x}")).collect())
}

/// A newer version. `setup` (address and SHA-256) is missing if the release has no setup file
/// that can be checked: then there is only the notice.
#[derive(Clone, PartialEq, Debug)]
struct Release {
    version: Number,
    setup: Option<(String, String)>,
}

fn read_release(json: &[u8]) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let version = number(v["tag_name"].as_str()?)?;
    let name = format!("toxicount-{}-setup.exe", text(version));
    let asset = v["assets"].as_array().and_then(|a| a.iter().find(|a| a["name"] == name.as_str()));
    let setup = asset.and_then(|a| {
        let hash = a["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
        let url = a["browser_download_url"].as_str().filter(|u| allowed(u))?;
        (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| (url.to_string(), hash))
    });
    Some(Release { version, setup })
}

type Fetch = Box<dyn Fn(&str, usize, &dyn Fn() -> bool) -> Result<Vec<u8>, String> + Send + Sync>;

pub struct Updater {
    folder: PathBuf,
    current: Number,
    /// Made by the setup. Other copies are updated by hand.
    pub installed: bool,
    fetch: Fetch,
    /// One check or download at a time.
    work: Mutex<()>,
    found: Mutex<Option<Release>>,
    /// The checked setup file of `found`.
    ready: Mutex<Option<PathBuf>>,
}

/// The one of this program.
pub fn updater() -> &'static Updater {
    static ONE: OnceLock<Updater> = OnceLock::new();
    ONE.get_or_init(|| {
        // Not in Documents: a program file does not belong between the player's files.
        let folder = match (std::env::var("TOXICOUNT_DATA"), std::env::var("LOCALAPPDATA")) {
            (Err(_), Ok(local)) => PathBuf::from(local).join("ToxiCount"),
            _ => config::data_dir(),
        };
        Updater::new(folder.join("updates"), number(VERSION).unwrap_or_default(), crate::installed_by_installer(), Box::new(fetch))
    })
}

impl Updater {
    fn new(folder: PathBuf, current: Number, installed: bool, fetch: Fetch) -> Updater {
        Updater { folder, current, installed, fetch, work: Mutex::new(()), found: Mutex::new(None), ready: Mutex::new(None) }
    }

    /// The newer version, if one was found.
    pub fn newer(&self) -> Option<String> {
        self.found.lock().unwrap().as_ref().map(|r| text(r.version))
    }

    pub fn can_install(&self) -> bool {
        self.installed && self.found.lock().unwrap().as_ref().is_some_and(|r| r.setup.is_some())
    }

    pub fn loaded(&self) -> bool {
        self.ready.lock().unwrap().is_some()
    }

    /// Asks GitHub for the latest version and returns it if it is newer.
    pub fn check(&self) -> Result<Option<String>, String> {
        let _work = self.work.lock().unwrap();
        let json = (self.fetch)(LATEST, MAX_ANSWER, &|| true)?;
        let release = read_release(&json).ok_or("The answer from GitHub could not be read. Please try again later.")?;
        let release = Some(release).filter(|r| r.version > self.current);
        let mut found = self.found.lock().unwrap();
        if *found != release {
            *self.ready.lock().unwrap() = None;
            *found = release;
        }
        Ok(found.as_ref().map(|r| text(r.version)))
    }

    /// Loads the setup of the newer version and checks it.
    fn prepare(&self, go_on: &dyn Fn() -> bool) -> Result<(), String> {
        let _work = self.work.lock().unwrap();
        let found = self.found.lock().unwrap().clone().ok_or("You already have the latest version.")?;
        let (url, hash) = found.setup.ok_or("This version cannot be installed from here. Please use the download page.")?;
        let target = self.folder.join(format!("toxicount-{}-setup.exe", text(found.version)));
        if open_checked(&target, &hash).is_none() {
            let data = (self.fetch)(&url, MAX_SETUP, go_on)?;
            if sha256(&data).as_ref() != Some(&hash) {
                let _ = self.count_try(found.version);
                return Err("The download is damaged and was not used. Please try again.".into());
            }
            self.remove_setups(|_| true);
            let part = target.with_extension("part");
            std::fs::create_dir_all(&self.folder)
                .and_then(|_| std::fs::write(&part, data))
                .and_then(|_| std::fs::rename(&part, &target))
                .map_err(|e| format!("The new version could not be saved: {e}"))?;
        }
        *self.ready.lock().unwrap() = Some(target);
        Ok(())
    }

    /// The automatic check: finds and loads a newer version, unless it already failed before.
    fn auto_step(&self, go_on: &dyn Fn() -> bool) -> Result<(), String> {
        self.check()?;
        let version = self.found.lock().unwrap().as_ref().map(|r| r.version);
        if self.can_install() && version.is_some_and(|v| self.tries(v) < MAX_TRIES) {
            self.prepare(go_on)?;
        }
        Ok(())
    }

    /// Starts the checked setup. It waits until this program has ended.
    fn start_setup(&self, by_hand: bool, run: impl FnOnce(&Path, &[String]) -> std::io::Result<()>) -> Result<(), String> {
        // Never wait here: quitting must not hang on a slow check.
        let Ok(_work) = self.work.try_lock() else {
            return Err("ToxiCount is just looking for updates. Please try again in a moment.".into());
        };
        let found = self.found.lock().unwrap().clone();
        let ready = self.ready.lock().unwrap().clone();
        let (true, Some(Release { version, setup: Some((_, hash)) }), Some(file)) = (self.installed, found, ready) else {
            return Err("There is no new version to install.".into());
        };
        if !by_hand && self.tries(version) >= MAX_TRIES {
            return Err(format!("Version {} could not be installed automatically, please update by hand.", text(version)));
        }
        // Nobody can change the file from this check until the setup has started.
        let Some(_open) = open_checked(&file, &hash) else {
            *self.ready.lock().unwrap() = None;
            return Err("The downloaded file was changed and was not used. Please try again.".into());
        };
        // Without this note a failing setup would start again after every game.
        self.count_try(version).map_err(|e| format!("The update could not be started: {e}"))?;
        let mut args: Vec<String> = ["/SP-", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCANCEL"].map(String::from).into();
        args.push(format!("/WAITPID={}", std::process::id()));
        args.push(if by_hand { "/SILENT" } else { "/VERYSILENT" }.into());
        if by_hand {
            args.push("/RELAUNCH=1".into());
        }
        run(&file, &args).map_err(|e| format!("The update could not be started: {e}"))
    }

    /// How often the setup of this version was started or its download was damaged.
    fn tries(&self, version: Number) -> u64 {
        let stored: Option<serde_json::Value> = std::fs::read(self.folder.join("tried.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        stored.filter(|v| v["version"] == text(version).as_str()).and_then(|v| v["count"].as_u64()).unwrap_or(0)
    }

    fn count_try(&self, version: Number) -> std::io::Result<()> {
        let note = serde_json::json!({ "version": text(version), "count": self.tries(version) + 1 });
        std::fs::create_dir_all(&self.folder)?;
        std::fs::write(self.folder.join("tried.json"), note.to_string())
    }

    fn remove_setups(&self, which: impl Fn(Number) -> bool) {
        for file in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let version = name.strip_prefix("toxicount-").and_then(|n| n.strip_suffix("-setup.exe").or(n.strip_suffix("-setup.part"))).and_then(number);
            if version.is_some_and(&which) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// Opens the file if it has this SHA-256. While it is open, no program can write to it.
fn open_checked(path: &Path, hash: &str) -> Option<std::fs::File> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let mut file = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).ok()?;
    let mut data = Vec::new();
    file.read_to_end(&mut data).ok()?;
    (sha256(&data)? == hash).then_some(file)
}

// ---------------------------------------------------------------- In the running program

/// A game is being recorded (champ select to post game).
pub fn recording(shared: &Shared) -> bool {
    let s = shared.lock().unwrap();
    s.in_game || s.current.is_some()
}

/// The match itself runs, also if ToxiCount has no connection to the client.
fn match_running() -> bool {
    adapters::candidates(&config::read()).iter().any(|a| a.match_running())
}

/// The setup window is a process of its own, and the installer would end it in the middle of its work.
fn setup_window_open() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe { FindWindowW(None, &windows::core::HSTRING::from(setup::TITLE)) }.is_ok_and(|w| !w.is_invalid())
}

fn shutting_down() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

fn run(file: &Path, args: &[String]) -> std::io::Result<()> {
    std::process::Command::new(file).args(args).spawn().map(|_| ())
}

/// Checks and loads in the background as long as the player wants that, never during a game.
/// Problems only go to the log: no connection is no reason for a message.
pub fn auto_loop(shared: Shared) {
    let u = updater();
    let mut next = Instant::now() + FIRST;
    loop {
        std::thread::sleep(Duration::from_secs(10));
        // Left over from the last update. Not only once: right after an update that setup still runs.
        u.remove_setups(|v| v <= u.current);
        if Instant::now() < next || !config::read().auto_update || recording(&shared) || match_running() {
            continue;
        }
        let before = (u.newer(), u.loaded());
        let result = u.auto_step(&|| !recording(&shared));
        next = Instant::now() + if result.is_ok() { AGAIN } else { RETRY };
        if let Err(e) = result {
            log(&format!("Automatic update: {e}"));
        } else if let (Some(v), true) = (u.newer(), before != (u.newer(), u.loaded())) {
            log(&format!("Version {v} is available{}", if u.loaded() { ", it is installed after quitting" } else { "" }));
        }
    }
}

/// "Check for updates" on the statistics page.
pub fn check_now(shared: &Shared) -> Result<(), String> {
    if recording(shared) || match_running() {
        return Err(DURING_GAME.into());
    }
    updater().check().map(|_| ())
}

/// "Update now": loads the new version if needed and starts its setup. The caller quits then.
pub fn install_now(shared: &Shared) -> Result<(), String> {
    let blocked = || {
        if recording(shared) || match_running() {
            Err(DURING_GAME.to_string())
        } else if setup_window_open() {
            Err("Please finish and close the ToxiCount setup window first.".to_string())
        } else {
            Ok(())
        }
    };
    let u = updater();
    let result = blocked().and_then(|_| u.prepare(&|| !recording(shared))).and_then(|_| blocked()).and_then(|_| u.start_setup(true, run));
    log(&match &result {
        Ok(()) => format!("Installing version {}", u.newer().unwrap_or_default()),
        Err(e) => format!("Update: {e}"),
    });
    result
}

/// ToxiCount is about to quit and no game is being recorded: installs a loaded version if
/// automatic updates are on.
pub fn on_quit() {
    let u = updater();
    if !u.loaded() || !config::read().auto_update || shutting_down() || setup_window_open() || match_running() {
        return;
    }
    match u.start_setup(false, run) {
        Ok(()) => log(&format!("Installing version {}", u.newer().unwrap_or_default())),
        Err(e) => log(&format!("Automatic update: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const SETUP: &[u8] = b"the new setup";

    fn release(tag: &str, hash: Option<&str>) -> Vec<u8> {
        let version = tag.trim_start_matches('v');
        serde_json::json!({ "tag_name": tag, "assets": [
            { "name": format!("toxicount-{version}-windows-x64.zip"), "digest": "sha256:00", "browser_download_url": "https://github.com/x.zip" },
            { "name": format!("toxicount-{version}-setup.exe"), "digest": hash.map(|h| format!("sha256:{h}")),
              "browser_download_url": format!("https://github.com/nicoflbr/ToxiCount/releases/download/{tag}/toxicount-{version}-setup.exe") },
        ]})
        .to_string()
        .into_bytes()
    }

    /// An updater of version 1.6.1 with its own folder, a made-up GitHub and a counter of downloads.
    fn updater(name: &str, tag: &str, installed: bool, data: &'static [u8]) -> (Updater, Arc<AtomicUsize>) {
        let folder = std::env::temp_dir().join(format!("toxicount-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let downloads = Arc::new(AtomicUsize::new(0));
        let (json, counter) = (release(tag, sha256(SETUP).as_deref()), downloads.clone());
        let fetch: Fetch = Box::new(move |url, _, go_on| {
            if url == LATEST {
                return Ok(json.clone());
            }
            if !go_on() {
                return Err("stopped".into());
            }
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(data.to_vec())
        });
        (Updater::new(folder, (1, 6, 1), installed, fetch), downloads)
    }

    fn not_started(_: &Path, _: &[String]) -> std::io::Result<()> {
        panic!("the setup must not start")
    }

    #[test]
    fn versions() {
        assert_eq!(number("v1.10.2"), Some((1, 10, 2)));
        assert!(number("1.10.0") > number("v1.9.9"));
        for bad in ["", "v1.2", "1.2.3.4", "v1.2.3-beta", "1.+2.3", "1..3", "vv1.2.3", "1.2.99999999999"] {
            assert_eq!(number(bad), None, "{bad}");
        }
        assert!(number(VERSION).is_some());
    }

    #[test]
    fn only_github_over_https() {
        for good in ["https://github.com/a/b", "https://api.github.com/", "https://release-assets.githubusercontent.com/x?sig=a%2Fb&c=d"] {
            assert!(allowed(good), "{good}");
        }
        for bad in [
            "http://github.com/a", "https://github.com.evil.com/a", "https://evilgithub.com/", "https://github.com@evil.com/", "https://evil.com/github.com",
            "https://evil.com#.githubusercontent.com/", "https://evilgithubusercontent.com/", "https://github.com:444/", "https://github.com/a\r\nX: y", "file:///c:/x",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
    }

    #[test]
    fn hash_from_windows() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn only_newer_versions_are_offered() {
        for (tag, newer) in [("v1.6.0", None), ("v1.6.1", None), ("v1.6.2", Some("1.6.2")), ("v1.10.0", Some("1.10.0"))] {
            let (u, _) = updater("newer", tag, true, SETUP);
            assert_eq!(u.check().unwrap().as_deref(), newer);
            assert_eq!(u.can_install(), newer.is_some());
        }
        assert!(updater("beta", "v2.0.0-beta.1", true, SETUP).0.check().is_err());
    }

    #[test]
    fn without_a_hash_there_is_only_the_notice() {
        for hash in [None, Some("abc"), Some("zz7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")] {
            let r = read_release(&release("v1.7.0", hash)).unwrap();
            assert_eq!(r, Release { version: (1, 7, 0), setup: None });
        }
    }

    #[test]
    fn automatic_update_loads_once_and_starts_the_setup() {
        let (u, downloads) = updater("auto", "v1.7.0", true, SETUP);
        u.auto_step(&|| true).unwrap();
        u.auto_step(&|| true).unwrap();
        assert!(u.loaded());
        assert_eq!(downloads.load(Ordering::SeqCst), 1);
        let mut started = Vec::new();
        u.start_setup(false, |file, args| {
            assert_eq!(std::fs::read(file).unwrap(), SETUP);
            assert!(std::fs::write(file, "other").is_err(), "locked until the setup has started");
            started = args.to_vec();
            Ok(())
        })
        .unwrap();
        assert!(started.contains(&"/VERYSILENT".to_string()) && started.contains(&format!("/WAITPID={}", std::process::id())));
        assert!(!started.iter().any(|a| a.starts_with("/RELAUNCH")));
        // It failed twice: not again by itself, but still by hand (and then it starts again).
        u.start_setup(false, |_, _| Ok(())).unwrap();
        assert!(u.start_setup(false, not_started).is_err());
        u.start_setup(true, |_, args| {
            assert!(args.contains(&"/RELAUNCH=1".to_string()));
            Ok(())
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&u.folder);
    }

    #[test]
    fn damaged_or_changed_files_never_start() {
        let (u, downloads) = updater("damaged", "v1.7.0", true, b"something else");
        for _ in 0..4 {
            let _ = u.auto_step(&|| true);
        }
        assert_eq!(downloads.load(Ordering::SeqCst), MAX_TRIES as usize, "not loaded forever");
        assert!(!u.loaded() && u.start_setup(true, not_started).is_err());

        let (u, _) = updater("changed", "v1.7.0", true, SETUP);
        u.auto_step(&|| true).unwrap();
        std::fs::write(u.ready.lock().unwrap().as_ref().unwrap(), "changed").unwrap();
        assert!(u.start_setup(true, not_started).is_err());
        assert!(!u.loaded());
        // Loaded again on the next click.
        u.prepare(&|| true).unwrap();
        assert!(u.loaded());
        let _ = std::fs::remove_dir_all(&u.folder);
    }

    #[test]
    fn a_checked_program_can_start_while_it_is_locked() {
        let file = std::env::temp_dir().join(format!("toxicount-update-run-{}.exe", std::process::id()));
        std::fs::copy(r"C:\Windows\System32\hostname.exe", &file).unwrap();
        let hash = sha256(&std::fs::read(&file).unwrap()).unwrap();
        assert!(open_checked(&file, &hash.replace(&hash[..1], "x")).is_none());
        let open = open_checked(&file, &hash).unwrap();
        assert!(std::process::Command::new(&file).output().unwrap().status.success());
        drop(open);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn portable_copy_only_gets_the_notice() {
        let (u, downloads) = updater("portable", "v1.7.0", false, SETUP);
        u.auto_step(&|| true).unwrap();
        assert_eq!(u.newer().as_deref(), Some("1.7.0"));
        assert!(!u.can_install() && !u.loaded() && u.start_setup(true, not_started).is_err());
        assert_eq!(downloads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_starting_game_stops_the_download() {
        let (u, downloads) = updater("game", "v1.7.0", true, SETUP);
        assert!(u.auto_step(&|| false).is_err());
        assert!(!u.loaded());
        assert_eq!(downloads.load(Ordering::SeqCst), 0);
        assert_eq!(u.tries((1, 7, 0)), 0, "no failed try");

        let shared = Shared::default();
        assert!(!recording(&shared));
        shared.lock().unwrap().in_game = true;
        assert!(recording(&shared));
        assert_eq!(check_now(&shared), Err(DURING_GAME.into()));
    }

    #[test]
    fn old_setups_are_removed() {
        let (u, _) = updater("old", "v1.7.0", true, SETUP);
        std::fs::create_dir_all(&u.folder).unwrap();
        for f in ["toxicount-1.6.1-setup.exe", "toxicount-1.7.0-setup.exe", "other.exe"] {
            std::fs::write(u.folder.join(f), "").unwrap();
        }
        u.remove_setups(|v| v <= u.current);
        assert!(!u.folder.join("toxicount-1.6.1-setup.exe").exists());
        assert!(u.folder.join("toxicount-1.7.0-setup.exe").exists() && u.folder.join("other.exe").exists());
        let _ = std::fs::remove_dir_all(&u.folder);
    }

    /// Asks the real GitHub: cargo test live_github -- --ignored
    #[test]
    #[ignore]
    fn live_github() {
        let json = fetch(LATEST, MAX_ANSWER, &|| true).unwrap();
        assert!(read_release(&json).unwrap().setup.is_some());
        // A small file of the release, through the same redirect as the setup.
        let v: serde_json::Value = serde_json::from_slice(&json).unwrap();
        let sums = v["assets"].as_array().unwrap().iter().find(|a| a["name"] == "SHA256SUMS.txt").unwrap();
        let data = fetch(sums["browser_download_url"].as_str().unwrap(), MAX_ANSWER, &|| true).unwrap();
        assert_eq!(format!("sha256:{}", sha256(&data).unwrap()), sums["digest"].as_str().unwrap());
        assert!(fetch("https://github.com/nicoflbr/ToxiCount/releases/download/v0.0.0/missing", MAX_ANSWER, &|| true).is_err());
    }
}
