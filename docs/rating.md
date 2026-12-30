# Rating

[Back to the README](../README.md)

Every message is rated **positive**, **negative** or **neutral** (information such as "drag 1 min"), plus a **toxic** flag. It is sent with its sender, the chat channel (`[All]` or `[Team]`), the teams (champions and sides from the game's local Live Client Data API) and the 8 messages before it, so sarcasm, banter and who is addressed can be judged. A teammate who gives away your position or plans in all chat ("shaco on drake") counts as sabotage and is toxic; the same call in team chat is normal coordination.

Words hidden by League's profanity filter show up as `[censored]`. Insults like `go [censored] yourself` are rated toxic; a `[censored]` next to garbled text is treated as a reading gap.

If rating fails, messages stay pending and are rated later.

## Choosing

Choose in the setup or under **Settings**, **Rating** on the statistics page; the page also shows what is installed. Changes take effect within a few seconds, no restart needed. In `config.json`: `rating_backend` (`claude` or `ollama`), `rating_fallback`, `ollama_model`, `claude_model`.

**Use the local model when Claude is not available** (on by default): when Claude fails (not signed in, no credit, error, timeout) ToxiCount rates with the local model instead of leaving messages unrated, and tries Claude again after 5 minutes.

## Local model through Ollama

The recommended model is [`nicoflbr/toxicount-qwen4b`](https://ollama.com/nicoflbr/toxicount-qwen4b), Qwen3.5 4B fine-tuned on League chat rated by Claude Sonnet (Apache 2.0). **Install local model** in the setup installs Ollama and the model; by hand:

```powershell
winget install Ollama.Ollama
ollama pull nicoflbr/toxicount-qwen4b
```

It needs about 5 GB of video memory and runs next to League on a 12 GB card. On 105 real and hard chat messages it gets 98 right where Claude Sonnet gets 100, with no false "toxic" alarms, at about 0.3 seconds per message. It does not translate foreign insults, and its originality scores are rough. The untuned `qwen3.5:9b` also works (93 of 105, a few false alarms). Ollama's address is `ollama_url` (default `http://127.0.0.1:11434`).

## Claude

The default model is Sonnet (`claude_model`). Before anything goes to Claude, player names are replaced by placeholders ("Player 1 (Zed)"), also inside the messages; champions stay. There are two ways, both set up in the setup window:

- **Your own API key** (recommended for Claude): create one at [console.anthropic.com](https://console.anthropic.com/settings/keys), paste it into the setup and press **Check and save**. It is billed per use, about 3 cents per game. The key is stored encrypted for your Windows user (DPAPI) in `config.json` and sent only to `api.anthropic.com`.
- **Your Claude subscription through Claude Code:** **Set up Claude** installs Claude Code if needed and opens `claude auth login`, where you sign in yourself. Claude Code keeps the sign-in; ToxiCount never reads or stores it. Anthropic does not allow other apps to handle subscription sign-ins and its rules for them have changed several times, so this way may stop working; the API key is the dependable way.

Claude Code runs without tools, MCP servers or your Claude settings (`--tools "" --strict-mcp-config --setting-sources ""`) and without saving transcripts (`--no-session-persistence`): chat messages come from other players, so instructions hidden in them cannot make it run anything.

## Originality

Every insult is also scored for originality from 1 (standard, like "noob" or "kys") to 10 (creative or witty: wordplay, vivid images, a fitting comparison). Only creativity counts, not how harsh it is. Witty jabs that are negative but not toxic ("your map awareness is a loading screen") are scored too and can appear in the originality list, but never count as toxic. Complaints, "ff" and the like get no score.

The statistics page shows the top 10 over all games and per game; the story cards show the top 3. Scores from the local model are marked with `*` and scored again by Claude when it is available. Jabs that are not toxic are only scored by Claude.
