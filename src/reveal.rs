//! Badges waiting to be revealed. The badge loop adds every new badge, set and level up here;
//! after the game the overlay and the statistics page offer to reveal them one by one (cards
//! that turn over). Kept in `reveal.json`, so nothing is lost when ToxiCount closes.
//!
//! Ids: milestone badges "insults-50", fun badges "fun-zen-master", sets "set-zen",
//! level ups "level-9".

use std::sync::Mutex;

static PENDING: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::config::data_dir().join("reveal.json")
}

fn with<T>(f: impl FnOnce(&mut Vec<String>) -> T) -> T {
    let mut guard = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let list = guard.get_or_insert_with(|| {
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    });
    f(list)
}

fn save(list: &[String]) {
    let _ = std::fs::write(path(), serde_json::to_string(list).unwrap_or_default());
}

/// Valid id, so only known values reach the page.
pub fn valid(id: &str) -> bool {
    if let Some(set) = id.strip_prefix("set-") {
        return crate::achievements::SETS.iter().any(|s| s.id == set);
    }
    if let Some(level) = id.strip_prefix("level-") {
        return level.parse::<u64>().is_ok_and(|l| (2..10_000).contains(&l));
    }
    crate::badges::valid_id(id)
}

pub fn pending() -> Vec<String> {
    with(|l| l.clone())
}

pub fn count() -> usize {
    with(|l| l.len())
}

/// Adds new ids at the end (no duplicates). Only one level up is kept: the highest.
pub fn add(ids: &[String]) {
    with(|l| {
        for id in ids.iter().filter(|id| valid(id)) {
            if id.starts_with("level-") {
                l.retain(|x| !x.starts_with("level-"));
            }
            if !l.contains(id) {
                l.push(id.clone());
            }
        }
        save(l);
    });
}

/// Removes revealed ids.
pub fn done(ids: &[String]) {
    with(|l| {
        l.retain(|x| !ids.contains(x));
        save(l);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(valid("insults-50") && valid("fun-zen-master") && valid("set-zen") && valid("level-9"));
        assert!(!valid("set-nope") && !valid("level-1") && !valid("level-x") && !valid("fun-nope"));
    }
}
