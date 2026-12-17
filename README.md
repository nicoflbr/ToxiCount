<h1 align="center"><img src="assets/wordmark.png" alt="ToxiCount" width="460"></h1>

Counts positive, negative and toxic chat messages in League of Legends: live as an overlay in game, as a summary after every game and as overall statistics across all games. Other games can be added through game adapters (see *Writing a game adapter*).

![Statistics page: totals, trend per game, wins vs losses](docs/images/statistics-2.png)

<p align="center"><img src="docs/images/story-cards.png" alt="Story images: game card, all games, badge" width="760"></p>

<p align="center"><img src="docs/images/overlay-ingame.png" alt="Overlay: status, last game and its positive, negative and toxic messages" width="319"></p>

*The overlay is from a real game (after the game, with the buttons shown); the other screenshots use made-up demo data.*

## Download and install (beta)
1. Download `toxicount-<version>-setup.exe` from [Releases](https://github.com/nicoflbr/ToxiCount/releases) and run it. No admin rights needed; it installs to your user folder and adds ToxiCount to the Start menu (and, if you like, the desktop).
2. Windows may show *Windows protected your PC*, because the beta is not signed. Click **More info**, then **Run anyway**.
3. The installer asks what to prepare for rating the messages: the **local model** (free, everything stays on your PC, needs a graphics card with about 6 GB video memory, up to 7 GB download) and/or **Claude** through your Claude subscription (most accurate). Only what you tick is installed. Claude with your own API key is set up in the setup window.
4. At the end of the installation ToxiCount starts with a short setup. It sets up what you ticked, with progress: for Claude it installs Claude Code if needed (official installer, no admin) and opens its sign-in (`claude auth login`), where you sign in yourself; or you paste your own API key. For the local model it installs [Ollama](https://ollama.com) if needed (official installer, signature checked) and downloads the ToxiCount model. Then it asks whether you want to join the world leaderboard (with a display name) and whether ToxiCount should start automatically with League. Open it again any time from the Start menu (*ToxiCount setup*); the buttons **Set up Claude** and **Install local model** are there too.
5. Set League to borderless or windowed mode so the in-game chat can be read.

Requirements: Windows 10/11 (64 bit), Microsoft Edge (for the image export), and either a graphics card for the local model, or Claude (API key or subscription). Everything else is installed by the setup.

**Update:** run the setup of the new version; settings and statistics stay. **Uninstall:** Windows Settings, *Apps*, *ToxiCount*, *Uninstall*. It also removes the autostart, offers to delete your world leaderboard entry and asks whether to keep your statistics and settings (`Documents\ToxiCount`). If the ToxiCount setup installed Claude Code, Ollama or the local model, it lists them and offers to remove them too; what was there before ToxiCount stays (the setup records what it installed in `Documents\ToxiCount\installed.json`). Ratings no longer leave Claude transcripts on disk (`--no-session-persistence`); transcripts from older versions are offered for removal as well.

Without installer: the zip `toxicount-<version>-windows-x64.zip` contains just `toxicount.exe`; unzip it anywhere and start it.

This is a beta: expect rough edges, especially with OCR on unusual resolutions or chat sizes. Please report problems as GitHub issues.

## What it reads
- **Champ select and post game chat** through the League client's local API (read only, `lockfile` in the install folder).
- **In-game chat** through Windows text recognition (OCR) of a screen region. No access to game memory, so no conflict with Vanguard. Borderless or windowed mode only.
- Private chats with friends are not read.
- Your own messages are shown in the game details but never rated or counted. In game they are recognized by your Riot ID name.
- Double readings of the same line (also a minute later, or with a misread sender), text leaking in from the next line (e.g. `[censored] COMMON`) and kill feed lines are filtered out. Misread or cut off sender names are matched to the known player, mostly by the champion.
- The same player repeating the same text gets the same rating.
- Chat channel (`[All]` / `[Team]`) and the teams (from the game's local Live Client Data API, champions and sides only) are passed to the rating. A teammate who gives away your position or plans in all chat (`shaco on drake`) counts as sabotage and is rated as toxic; the same call in team chat is normal coordination.
- Words hidden by League's profanity filter show up as `[censored]`. Insults like `go [censored] yourself` are rated as toxic; a `[censored]` next to garbled text is treated as a reading gap. Turning the filter off gives more accurate ratings.

## Rating
Messages are rated by a local model through Ollama (see below) or by Claude, and either can stand in for the other. Categories: positive, negative, neutral (info such as "drag 1 min"), plus a toxic flag. Each message is sent with its sender and the 8 messages before it, so sarcasm and who is addressed can be judged. Before anything goes to Claude, player names are replaced by placeholders ("Player 1 (Zed)"), also inside the messages; champions stay.

Claude can be used in two ways, both set up by you in the setup window:
- **Your own API key** (recommended for Claude): create one at [console.anthropic.com](https://console.anthropic.com/settings/keys), paste it into the setup and press **Check and save**. It is billed per use, about 3 cents per game with Sonnet. The key is stored encrypted for your Windows user (DPAPI) in `config.json` and sent only to `api.anthropic.com`.
- **Your Claude subscription through Claude Code**: **Set up Claude** installs Claude Code if needed and opens `claude auth login`, where you sign in yourself; Claude Code keeps the sign-in, ToxiCount never reads or stores it. By hand: `claude auth login`. Anthropic does not allow other apps to handle subscription sign-ins and its rules for them have changed several times, so this way may stop working; the API key is the safe way.

ToxiCount 0.1.0-beta.10 and beta.11 stored a long-lived token (`claude setup-token`) themselves. From beta.12 on, that token is removed on the next start (only the one ToxiCount stored, recognized by its fingerprint); sign in to Claude Code again or use an API key. The model is `sonnet` (`claude_model` in `config.json`). If rating fails, messages stay pending and are rated later.

The CLI runs without tools, MCP servers or your Claude settings (`--tools "" --strict-mcp-config --setting-sources ""`): chat messages come from other players, so instructions hidden in them cannot make it run anything.

### Local model through Ollama (default)
ToxiCount can also rate with a local model through [Ollama](https://ollama.com) (`ollama_url`, default `http://127.0.0.1:11434`). Recommended is the model fine-tuned for ToxiCount, [`nicoflbr/toxicount-qwen4b`](https://ollama.com/nicoflbr/toxicount-qwen4b) (based on Qwen3.5 4B, Apache 2.0). The setup (**Install local model**) installs both; by hand:
```powershell
winget install Ollama.Ollama
ollama pull nicoflbr/toxicount-qwen4b
```
It needs about 5 GB of video memory and runs next to League on a 12 GB card. In our measurement on 105 real and hard chat messages it got 95 right where Claude Sonnet got 100, with no false "toxic" alarms, at about 0.3 seconds per message. It does not translate foreign insults, and its originality scores are rough (see below). The untuned `qwen3.5:9b` also works (93 of 105, a few false alarms).

### Choosing, and the local fallback
Choose in the setup or in the **Rating** section of the statistics page; the page also shows what is installed and the recommendation. Changes take effect within a few seconds, no restart needed. With **Use the local model when Claude is not available** (on by default), ToxiCount rates with the local model whenever Claude fails (not signed in, no credit, error, timeout) instead of leaving messages unrated, and tries Claude again after 5 minutes. In `config.json`: `rating_backend` (`claude` or `ollama`), `rating_fallback`, `ollama_model`.

## Usage
Start ToxiCount from the Start menu or the desktop icon, or let it start with League (see *Autostart*).

**Overlay.** A small window, top right by default; drag it anywhere outside of games, in game it lets clicks through. It shows:
- the dot (green: connected to the League client, grey: client not running) and the phase (*Client open*, *In queue*, *In game*, *Post game* ...),
- positive, negative and toxic messages of the running game, the latest insult, or after a game the counts of the last game with win or loss,
- new badges, and the rating state (*Rating ready*, messages still pending, or a warning when rating is paused),
- outside of games the buttons **Statistics**, **Images** and **Quit**.

**Statistics page** (`http://127.0.0.1:8770/`, button *Statistics*, also in the Start menu): totals, trend per game, wins vs losses, top 10 insults (most frequent and most original), badges, the rating choice, the world leaderboard and every game with all its rated messages.
- **Wrong rating?** In the game details, hover a message and pick the right category (+, =, &minus;, tox, or ping for an automated alt-click ping). Counts and badges follow the correction; the model's rating stays visible. Every correction is also written to `Documents\ToxiCount\corrections.jsonl` (message, context, model and your rating), a local test and training set that is never uploaded.
- **Reset statistics** moves all games to `Documents\ToxiCount\games-archive` (nothing is deleted) and starts the counters from zero. Not possible while a game is running.

Data and settings: `Documents\ToxiCount` (`config.json`, `games\*.json`, `images\`, `log.txt`).

![Game list and details with every rated message](docs/images/game-details-2.png)

## Autostart with League
Switch it on in the setup, or run once: `toxicount.exe --install-autostart`. This adds a watcher to Windows autostart (the zip version first copies the program to `Documents\ToxiCount\app`). The watcher starts ToxiCount as soon as the League client is running; ToxiCount quits again 3 minutes after the client is closed. Turn it off in the setup or with `--remove-autostart`; uninstalling removes it too. With the zip version, run `--install-autostart` again after an update to refresh the copy (quit the watcher first).

## Images
**Hidden messages:** when League hides a message and shows "We've filtered a message from X containing zero-tolerance language", ToxiCount counts one toxic message for that player (once per game, the player is muted afterwards). There is no text, so it is left out of the insult lists.

**Most original insults:** the rating also scores every insult for originality from 1 (standard like "noob" or "kys") to 10 (creative or witty: wordplay, vivid images, a fitting comparison). Only creativity counts, not how harsh it is. Witty jabs that are negative but not toxic ("your map awareness is a loading screen") are scored too and can show up in the originality list, but they never count as toxic. Complaints, "ff" and the like get no score. The statistics page shows the top 10 over all games and per game in the game details, the story cards the top 3. Insults from before this feature are scored once in the background. Scores from the local model are marked with `*` and scored again by Claude when it is available. Jabs that are not toxic are only scored by Claude.

After every game ToxiCount saves a game card and an overall card as PNG in Instagram story format (1080 x 1920) to `Documents\ToxiCount\images`. The **Images** button in the overlay opens that folder; the statistics page has **Export PNG** buttons for any game and for all games. Requires Microsoft Edge (renders the card headless).

## Badges
Milestones for insults collected and positive messages (10, 20, 30, 50, 100, 200, 500, 1000 ... 100000) and for games tracked and clean games without toxic messages (1, 5, 10, 25 ... 1000). A languages badge counts how many different languages the collected insults came in (2, 3, 4, 5, 6, 8, 10, 15, 20, 30); the rating returns the language of every toxic message. Each tier is a badge (bronze, silver, gold, platinum, diamond). The overlay announces new badges, a story-format badge image is saved to `images\badges`, and the statistics page shows all badges; click one to export it.

![Badges on the statistics page](docs/images/badges-2.png)

## Images on your phone
ToxiCount serves the exported images in your local Wi-Fi (port 8772, `phone_enabled` / `phone_port` in `config.json`). Every export shows a QR code; **Images on phone** on the statistics page shows a QR code for a gallery of all images. The address contains a random key that changes on every start. Windows may ask once whether to allow ToxiCount in the firewall: allow it for private networks.

## World leaderboard (opt-in)
The statistics page has a **World leaderboard** section: most insults collected, highest positive share (from 20 games), longest streak of clean games and most positive messages this week. Taking part is off until you agree and choose a display name, in the setup or on the statistics page. Then, per finished game, only numbers are uploaded: positive, negative and toxic counts, win or loss and the start time. No chat texts, never names of other players, no Riot ID. A random id stays on your PC (`leaderboard.json`) and is the key for your data; **Leave and delete my data** removes everything online. There is no ranking of single other players. The counts are the model's ratings: your manual corrections stay on your PC and do not change the board. The server only takes games from the last 3 days, after you joined, and at most 20 a day, and cuts counts down to plausible limits (details in [`leaderboard/README.md`](leaderboard/README.md)).

**Most original insults in the world:** the leaderboard also shows the 5 most original insults all players shared, with how many players shared each one, but without who shared it, when, or anything about the game; an insult appears only 3 days after it was first shared. Wrote one of them and want it gone? [Open an issue](https://github.com/nicoflbr/ToxiCount/issues/new?title=Remove%20insult%20from%20world%20list), it will be deleted. Sharing texts is a second, separate choice (**Share my most original insults** on the statistics page, off by default). Then ToxiCount offers up to 3 of your best insults a day (originality 5 or more, scored by Claude, not the local model): only the text, its English translation and the score, never who wrote it. Claude checks every text first and keeps back hate against groups, names, personal data, links and "kill yourself"; the server refuses texts on its block list. **Stop and delete them online** removes your shared insults; leaving the leaderboard removes them too.

![World leaderboard on the statistics page](docs/images/leaderboard.png)

The server is a small Cloudflare Worker in [`leaderboard/`](leaderboard/README.md) and runs at `https://toxicount-leaderboard.toxicount.workers.dev`; to use your own server, put its address into `leaderboard_url` in `config.json` (`off` turns the leaderboard off completely).

Want to help test? See [TESTING.md](TESTING.md).

## Check modes (result in `check.txt` in the data folder)
| Command | Checks |
|---|---|
| `toxicount.exe --setup` | Opens the setup again (rating, world leaderboard, autostart) |
| `toxicount.exe --leaderboard-leave` | Leaves the world leaderboard and deletes your data there (used by the uninstaller) |
| `toxicount.exe --client-test` | Connection to the League client |
| `toxicount.exe --rating-test` | Rating through the configured backend (Claude CLI or Ollama); `--claude-test` still works |
| `toxicount.exe --ocr-test` | Text recognition in the configured chat region, saves `ocr_last.bmp` |
| `toxicount.exe --ocr-test-full` | Text recognition on the whole screen |
| `toxicount.exe --setup-run claude` / `local` | Runs the setup's **Set up Claude** or **Install local model** in the console and prints each step, for troubleshooting |
| `toxicount.exe --ocr-replay [log] [game.json]` | Replays `ocr_history.txt` through the same steps as a live game (alignment, confirmation, leaked line tails, double readings) and shows which messages would be counted; alt-click pings are marked. Set `TOXICOUNT_OWN_NAME` to your Riot name to filter your own leaked name too |
| `toxicount.exe --prompt-dump <eval.json> <prompts.json>` | Writes the exact rating prompts for a set of test cases, to compare rating models |

## Tuning OCR
Set the chat box per game in `config.json` under `ocr_regions` (adapter id, then fractions of the screen size), e.g. `"ocr_regions": { "lol": { "x": 0.0, "y": 0.6, "width": 0.33, "height": 0.28 } }`. Without an entry the adapter's default is used; an old `ocr_region` value is moved to `lol` automatically. `game` selects the adapter: `"auto"` (default, the first game that runs) or an id like `"lol"`. `ocr_threshold` (0 to 255) turns bright text into black on white, 0 disables it. `ocr_debug: true` writes the last image, the recognized text and a log of all frames (`ocr_history.txt`) to the data folder.

## Writing a game adapter
Everything that differs between games lives in `src/adapters/`; OCR capture and matching, rating, overlay, statistics, badges and images are shared. An adapter implements the `GameAdapter` trait (`src/adapters/mod.rs`):

| Method | What it does |
|---|---|
| `id`, `name` | Stable short id stored in every game file (`lol`), display name used in the overlay log and the rating prompt |
| `is_running` | Cheap check whether the game or its client runs (autostart, automatic selection) |
| `poll` | Every 1.5 s: phase (`Idle`, `PreGame`, `InGame`, `PostGame`), overlay label, chat messages from an API, result after the game, own player name |
| `chat_region` | Default chat box on screen |
| `parse_chat` | Turns the OCR lines of one capture into `Sender: text` messages, dropping kill feed and UI text |
| `is_ping`, `rating_hints` | Optional: automated messages that need no rating, extra rules for the rating prompt |

Steps:
1. Copy `src/adapters/template.rs` to `src/adapters/<game>.rs`. The template is a complete adapter for a game without an API (running while its process exists, `Name: text` chat lines); fill in the parts marked `TODO`.
2. Register it in `src/adapters/mod.rs`: `pub mod <game>;`, the id in `IDS` and a line in `create`.
3. Find the chat box with `toxicount.exe --ocr-test-full`, check the parsing with `--ocr-test` and `--ocr-replay`, add tests with real OCR lines.

`src/adapters/league/` is the full example: phases, champ select and post game chat and the result through the League client API, its chat format, the profanity filter gaps and alt-click pings. Good next candidates are games with an official game state API (CS2 and Dota 2 have Game State Integration). Games with voice chat only cannot be read.

## Privacy
Everything stays on your PC, except: with Claude as the rating, each message goes with its sender's champion and the earlier messages of the game to Anthropic (USA) with your own API key or Claude account, player names replaced by placeholders; with the local model nothing leaves your PC. The world leaderboard is opt-in and shares counts per game under a display name, and only with a second consent your most original insults (without who wrote them). Details, server and deletion: [PRIVACY.md](PRIVACY.md).

## Security
- The statistics page only listens on `127.0.0.1` and only answers requests addressed to `127.0.0.1` or `localhost` (protection against DNS rebinding).
- The phone server only serves PNG files from the image folder, and only with the random key in the address.
- Data from older versions (German folder and field names) is migrated automatically on start.

## Building
Rust (GNU toolchain) plus MinGW for `dlltool`:
```powershell
cargo build --release
cargo test
```
Installer: install [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`), then `installer\build.ps1` builds the exe and `target\installer\toxicount-<version>-setup.exe` (script: `installer\toxicount.iss`).

## Legal
ToxiCount isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.

## License
MIT, see [LICENSE](LICENSE). Licenses of the included Rust crates and fonts: [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt) (generated with `cargo about generate about.hbs -o THIRD_PARTY_LICENSES.txt`). The local model is based on Qwen3.5-4B (Apache License 2.0).
