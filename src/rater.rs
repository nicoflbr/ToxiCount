//! Rating backends: the Claude Code CLI (Claude subscription, default) or a local model
//! through Ollama (no subscription needed, faster, less accurate; see README).
//! Both get the same prompt and return the same JSON list, parsed by `claude::parse_response`.

use crate::claude::{self, GameInfo, Input, Verdict};
use crate::config::Config;
use std::path::PathBuf;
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
                "e": { "type": "string" }
            },
            "required": ["i", "s", "t"]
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
        match self {
            Backend::Claude { cli, model } => claude::rate(cli, model, game, context, messages),
            Backend::Ollama { url, model } => {
                if messages.is_empty() {
                    return Ok(Vec::new());
                }
                let body = serde_json::json!({
                    "model": model,
                    "prompt": claude::prompt(game, context, messages),
                    "stream": false,
                    "format": schema(),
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
                claude::parse_response(json["response"].as_str().unwrap_or(""), messages.len())
            }
        }
    }

    /// Short reason for the overlay when rating fails.
    pub fn short_error(&self, e: &str) -> String {
        match self {
            Backend::Claude { .. } if e.contains("authenticate") || e.contains("login") => "Claude token missing, see README (setup-token)".into(),
            Backend::Ollama { model, .. } if e.contains("not found") => format!("Ollama model {model} missing: ollama pull {model}"),
            _ => e.to_string(),
        }
    }
}
