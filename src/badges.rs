//! Milestones and badges (gamification): thresholds for collected insults, positive
//! messages, games and clean games. The statistics page and the cards use the same
//! tiers (web/badges.js).

use crate::store::Game;

/// Tiers for messages (insults, positive messages).
pub const TIERS: &[u64] = &[10, 20, 30, 50, 100, 200, 500, 1000, 2000, 5000, 10_000, 20_000, 50_000, 100_000];
/// Tiers for games and clean games.
pub const GAME_TIERS: &[u64] = &[1, 5, 10, 25, 50, 100, 250, 500, 1000];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Progress {
    pub insults: u64,
    pub positive: u64,
    pub games: u64,
    /// Finished games without a toxic message.
    pub clean: u64,
}

/// An unlocked badge, e.g. kind "insults", tier 50.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    pub kind: &'static str,
    pub tier: u64,
}

impl Badge {
    /// Id for file names and the card page, e.g. "insults-50".
    pub fn id(&self) -> String {
        format!("{}-{}", self.kind, self.tier)
    }

    pub fn text(&self) -> String {
        let n = self.tier;
        match (self.kind, n) {
            ("insults", 1) => "1 insult collected".into(),
            ("insults", _) => format!("{n} insults collected"),
            ("positive", 1) => "1 positive message".into(),
            ("positive", _) => format!("{n} positive messages"),
            ("games", 1) => "1 game tracked".into(),
            ("games", _) => format!("{n} games tracked"),
            ("clean", 1) => "1 clean game".into(),
            _ => format!("{n} clean games"),
        }
    }
}

/// Valid badge id ("insults-50" etc.), so only known values end up in URLs.
pub fn valid_id(id: &str) -> bool {
    let Some((kind, tier)) = id.split_once('-') else { return false };
    let Ok(tier) = tier.parse::<u64>() else { return false };
    match kind {
        "insults" | "positive" => TIERS.contains(&tier),
        "games" | "clean" => GAME_TIERS.contains(&tier),
        _ => false,
    }
}

impl Progress {
    /// Field-wise maximum (high-water mark).
    pub fn max(&self, o: &Progress) -> Progress {
        Progress {
            insults: self.insults.max(o.insults),
            positive: self.positive.max(o.positive),
            games: self.games.max(o.games),
            clean: self.clean.max(o.clean),
        }
    }
}

pub fn progress(games: &[Game]) -> Progress {
    let mut p = Progress::default();
    for g in games {
        let c = g.counts();
        p.insults += c.toxic as u64;
        p.positive += c.positive as u64;
        if g.result.as_deref() == Some("cancelled") {
            continue;
        }
        p.games += 1;
        // Clean: finished, everything rated, at least one message read, nothing toxic.
        if g.end_ms.is_some() && c.toxic == 0 && c.pending == 0 && c.positive + c.negative + c.neutral > 0 {
            p.clean += 1;
        }
    }
    p
}

/// Badges unlocked between two progress values.
pub fn newly_unlocked(before: &Progress, now: &Progress) -> Vec<Badge> {
    let kinds: [(u64, u64, &[u64], &'static str); 4] = [
        (before.insults, now.insults, TIERS, "insults"),
        (before.positive, now.positive, TIERS, "positive"),
        (before.games, now.games, GAME_TIERS, "games"),
        (before.clean, now.clean, GAME_TIERS, "clean"),
    ];
    let mut out = Vec::new();
    for (old, new, tiers, kind) in kinds {
        for &tier in tiers {
            if old < tier && new >= tier {
                out.push(Badge { kind, tier });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds() {
        let a = Progress { insults: 9, positive: 19, games: 0, clean: 0 };
        let b = Progress { insults: 21, positive: 19, games: 1, clean: 0 };
        let texts: Vec<String> = newly_unlocked(&a, &b).iter().map(|b| b.text()).collect();
        assert_eq!(texts, ["10 insults collected", "20 insults collected", "1 game tracked"]);
        assert!(newly_unlocked(&b, &b).is_empty());
        // Short dip and recovery: with the high-water mark there is no second badge.
        let dip = Progress { insults: 19, ..b };
        let high = b.max(&dip);
        assert!(newly_unlocked(&high, &b).is_empty());
    }

    #[test]
    fn ids() {
        assert!(valid_id("insults-50"));
        assert!(valid_id("clean-25"));
        assert!(!valid_id("insults-51"));
        assert!(!valid_id("x-10"));
        assert!(!valid_id("insults-50&a=b"));
    }
}
