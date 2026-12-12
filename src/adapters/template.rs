//! Template for a new game adapter. Copy this file to `src/adapters/<game>.rs`, rename
//! `Template`, and fill in the parts marked TODO. Then register it in `adapters/mod.rs`
//! (`pub mod <game>;`, an entry in `IDS` and in `create`).
//!
//! This template is a complete adapter for a game without any API: the game counts as
//! running while its process exists, and the whole time counts as "in game". Chat lines
//! are expected as `Name: text`. Real adapters can do better (see `league/`), e.g. with
//! Game State Integration (CS2, Dota 2) for phases and results.
//!
//! The file is compiled only for the tests, so it never goes stale.

use super::{GameAdapter, Phase, Status};
use crate::config::{Config, Region};
use crate::ocr::{Line, OcrLine};

#[derive(Default)]
pub struct Template;

impl GameAdapter for Template {
    fn id(&self) -> &'static str {
        "template" // TODO: short stable id, e.g. "cs2"
    }

    fn name(&self) -> &'static str {
        "Template Game" // TODO: display name
    }

    fn is_running(&self, _cfg: &Config) -> bool {
        super::process_running("templategame.exe") // TODO: the game's process name
    }

    fn poll(&mut self, cfg: &Config, _want_result: bool) -> Option<Status> {
        // TODO: without an API, the process is the only signal. With an API, report
        // PreGame / InGame / PostGame and the result here.
        self.is_running(cfg).then(|| Status { phase: Phase::InGame, label: "In game".into(), ..Default::default() })
    }

    fn chat_region(&self) -> Region {
        // TODO: where the chat is, as fractions of the screen (check with --ocr-test-full).
        Region { x: 0.0, y: 0.5, width: 0.35, height: 0.3 }
    }

    fn parse_chat(&self, raw: &[OcrLine]) -> Vec<Line> {
        // TODO: adapt to the game's chat format. Drop everything that is not a chat line.
        raw.iter()
            .filter_map(|l| {
                let (sender, text) = l.text.split_once(':')?;
                let (sender, text) = (sender.trim(), text.trim());
                (!sender.is_empty() && sender.chars().count() <= 32 && !text.is_empty())
                    .then(|| Line { timestamp: String::new(), sender: sender.into(), text: text.into() })
            })
            .collect()
    }

    // Optional: fn is_ping(&self, text: &str) -> bool, fn rating_hints(&self) -> &'static str.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_chat_lines() {
        let o = |t: &str| OcrLine { text: t.into(), x: 0.0, y: 0.0, h: 20.0 };
        let lines = Template.parse_chat(&[o("Bob: nice shot"), o("Round 3 started"), o("Alice:")]);
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].sender.as_str(), lines[0].text.as_str()), ("Bob", "nice shot"));
    }
}
