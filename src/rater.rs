//! Rating backends: the Claude Code CLI (Claude subscription, default) or a local model
//! through Ollama (no subscription needed, faster, less accurate; see README).
//! Both get the same prompt and return the same JSON list, parsed by `claude::parse_response`.

use crate::claude::{self, GameInfo, Input, Insult, Verdict};
use crate::config::Config;
use std::path::PathBuf;
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub enum Backend {
    Claude { cli: PathBuf, model: String },
    Ollama { url: String, model: String },
}

/// Output format for Ollama: forces a JSON list in the shape the prompt asks for.
fn schema() -> serde_json::Value {
    serde_json::json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "i": { "type": "integer" },
                "s": { "type": "string", "enum": ["pos", "neg", "neu", "ping"] },
                "t": { "type": "boolean" },
                "l": { "type": "string" },
                "e": { "type": "string" },
                "o": { "type": "integer", "minimum": 0, "maximum": 10 }
            },
            "required": ["i", "s", "t"]
        }
    })
}

/// Output format for Ollama when only the originality is asked.
fn originality_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "i": { "type": "integer" },
                "o": { "type": "integer", "minimum": 0, "maximum": 10 },
                "e": { "type": "string" }
            },
            "required": ["i", "o"]
        }
    })
}

impl Backend {
    /// The backend from `rating_backend` in config.json ("claude" or "ollama").
    pub fn from_config(cfg: &Config) -> Result<Backend, String> {
        match cfg.rating_backend.trim().to_ascii_lowercase().as_str() {
            "" | "claude" => match claude::find(&cfg.claude_path) {
                Some(cli) => Ok(Backend::Claude { cli, model: cfg.claude_model.clone() }),
                None => Err("Claude CLI not found (set claude_path in config.json)".into()),
            },
            "ollama" => Ok(Backend::Ollama {
                url: cfg.ollama_url.trim_end_matches('/').to_string(),
                model: cfg.ollama_model.clone(),
            }),
            other => Err(format!("Unknown rating_backend \"{other}\" in config.json (claude or ollama)")),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Backend::Claude { cli, model } => format!("Claude CLI ({model}): {}", cli.display()),
            Backend::Ollama { url, model } => format!("Ollama ({model}) at {url}"),
        }
    }

    /// Messages per request. Small local models stay more reliable with short lists.
    pub fn batch_size(&self) -> usize {
        match self {
            Backend::Claude { .. } => 25,
            Backend::Ollama { .. } => 8,
        }
    }

    pub fn rate(&self, game: &GameInfo, context: &[Input], messages: &[Input]) -> Result<Vec<Option<Verdict>>, String> {
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        let answer = self.run(&claude::prompt(game, context, messages), schema())?;
        claude::parse_response(&answer, messages.len())
    }

    /// Rates only the originality of negative and toxic messages, with a translation for taunts.
    pub fn rate_originality(&self, game: &GameInfo, insults: &[Insult]) -> Result<Vec<Option<(u8, Option<String>)>>, String> {
        if insults.is_empty() {
            return Ok(Vec::new());
        }
        let answer = self.run(&claude::originality_prompt(game, insults), originality_schema())?;
        claude::parse_originality(&answer, insults.len())
    }

    /// Which insults may be shown publicly (only asked of Claude, see leaderboard.rs).
    pub fn check_shareable(&self, game: &GameInfo, insults: &[Insult]) -> Result<Vec<bool>, String> {
        if insults.is_empty() {
            return Ok(Vec::new());
        }
        let format = serde_json::json!({ "type": "array", "items": { "type": "object",
            "properties": { "i": { "type": "integer" }, "ok": { "type": "boolean" } }, "required": ["i", "ok"] } });
        let answer = self.run(&claude::share_check_prompt(game, insults), format)?;
        claude::parse_share_check(&answer, insults.len())
    }

    /// Sends one prompt; Ollama is held to `format` (a JSON schema).
    fn run(&self, prompt: &str, format: serde_json::Value) -> Result<String, String> {
        match self {
            Backend::Claude { cli, model } => claude::run(cli, model, prompt),
            Backend::Ollama { url, model } => {
                let body = serde_json::json!({
                    "model": model,
                    "prompt": prompt,
                    "stream": false,
                    "format": format,
                    "think": false,
                    "keep_alive": "15m",
                    "options": { "temperature": 0, "num_ctx": 8192 }
                });
                let r = crate::http::request("POST", &format!("{url}/api/generate"), &[], Some(&body.to_string()), Duration::from_secs(180))
                    .map_err(|e| format!("Ollama not reachable ({e}), is it running?"))?;
                let json: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| format!("Ollama: unexpected answer (HTTP {})", r.status))?;
                if r.status != 200 {
                    let error = json["error"].as_str().unwrap_or("unknown error");
                    return Err(format!("Ollama error: {error}"));
                }
                Ok(json["response"].as_str().unwrap_or("").to_string())
            }
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(self, Backend::Ollama { .. })
    }

    /// Short reason for the overlay when rating fails.
    pub fn short_error(&self, e: &str) -> String {
        match self {
            Backend::Claude { .. } if e.contains("authenticate") || e.contains("login") => "Claude is not signed in: open the ToxiCount setup (Set up Claude)".into(),
            Backend::Ollama { model, .. } if e.contains("not found") => format!("Ollama model {model} missing: ollama pull {model}"),
            _ => e.to_string(),
        }
    }
}

/// Local models in order of preference: our fine-tuned model first (published on ollama.com,
/// see README), then the best untuned ones from our measurement.
pub const PREFERRED_MODELS: &[&str] = &["nicoflbr/toxicount-qwen4b", "toxicount-qwen4b", "qwen3.5:9b", "qwen3.5:4b"];

/// What the player chose: who rates, and whether the local model steps in when Claude fails.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    /// "claude" or "ollama".
    pub backend: String,
    pub fallback: bool,
    pub ollama_model: String,
}

impl Choice {
    pub fn from_config(cfg: &Config) -> Choice {
        Choice { backend: cfg.rating_backend.clone(), fallback: cfg.rating_fallback, ollama_model: cfg.ollama_model.clone() }
    }

    /// Saves the choice to config.json; the rating loop picks it up within a few seconds.
    pub fn save(&self) -> Config {
        crate::config::update(|c| {
            c.rating_backend = self.backend.clone();
            c.rating_fallback = self.fallback;
            c.ollama_model = self.ollama_model.clone();
        })
    }
}

/// What is available on this PC, and what we recommend.
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub claude_cli: bool,
    pub claude_token: bool,
    pub ollama_running: bool,
    pub ollama_models: Vec<String>,
    pub recommended: Choice,
    pub reason: String,
}

/// Installed Ollama models, or `None` if Ollama is not running.
pub fn ollama_models(url: &str) -> Option<Vec<String>> {
    let r = crate::http::request("GET", &format!("{}/api/tags", url.trim_end_matches('/')), &[], None, Duration::from_secs(3)).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&r.body).ok()?;
    Some(v["models"].as_array()?.iter().filter_map(|m| m["name"].as_str()).map(|n| n.trim_end_matches(":latest").to_string()).collect())
}

pub fn detect(cfg: &Config) -> Status {
    let claude_cli = claude::find(&cfg.claude_path).map(|p| p.is_file()).unwrap_or(false);
    let claude_token = claude::has_token();
    let models = ollama_models(&cfg.ollama_url);
    let ollama_running = models.is_some();
    let ollama_models = models.unwrap_or_default();
    let best_local = PREFERRED_MODELS.iter().find(|m| ollama_models.iter().any(|x| x == *m)).map(|m| m.to_string());
    let claude_ok = claude_cli && claude_token;
    let model = best_local.clone().unwrap_or_else(|| cfg.ollama_model.clone());
    let (backend, fallback, reason) = match (claude_ok, &best_local) {
        (true, Some(m)) => ("claude", true, format!("Claude rates best; {m} steps in when Claude is not available.")),
        (true, None) => ("claude", false, "Claude rates best. Install the local model too to keep rating when Claude is not available.".to_string()),
        (false, Some(m)) => ("ollama", false, format!("No Claude subscription set up: {m} rates locally.")),
        (false, None) => (
            "claude",
            false,
            if claude_cli {
                "Claude Code is installed but not signed in yet: use Set up Claude, or install the local model.".to_string()
            } else {
                "Nothing set up yet: use Set up Claude (needs a Claude subscription) or Install local model (needs a graphics card).".to_string()
            },
        ),
    };
    Status {
        claude_cli,
        claude_token,
        ollama_running,
        ollama_models,
        recommended: Choice { backend: backend.into(), fallback, ollama_model: model },
        reason,
    }
}

/// Primary backend plus the optional local fallback, built from the current choice.
pub struct Rater {
    pub primary: Result<Backend, String>,
    pub fallback: Option<Backend>,
}

impl Rater {
    pub fn new(cfg: &Config, choice: &Choice) -> Rater {
        let mut c = cfg.clone();
        c.rating_backend = choice.backend.clone();
        c.ollama_model = choice.ollama_model.clone();
        let primary = Backend::from_config(&c);
        let fallback = (choice.fallback && !primary.as_ref().map(Backend::is_local).unwrap_or(false))
            .then(|| Backend::Ollama { url: cfg.ollama_url.trim_end_matches('/').to_string(), model: choice.ollama_model.clone() });
        Rater { primary, fallback }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_only_for_claude() {
        let cfg = Config::default();
        let local = Rater::new(&cfg, &Choice { backend: "ollama".into(), fallback: true, ollama_model: "m".into() });
        assert!(local.primary.as_ref().unwrap().is_local() && local.fallback.is_none());
        let off = Rater::new(&cfg, &Choice { backend: "claude".into(), fallback: false, ollama_model: "m".into() });
        assert!(off.fallback.is_none());
        let on = Rater::new(&cfg, &Choice { backend: "claude".into(), fallback: true, ollama_model: "m".into() });
        assert!(on.fallback.is_some());
    }
}
