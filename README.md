# ToxiCount

Counts positive, negative and toxic chat messages in League of Legends: live as an overlay in game, as a summary after every game and as overall statistics across all games.

## What it reads
- **Champ select and post game chat** through the League client's local API (read only, `lockfile` in the install folder).
- **In-game chat** through Windows text recognition (OCR) of a screen region. No access to game memory, so no conflict with Vanguard. Borderless or windowed mode only.
- Private chats with friends are not read.
- Words hidden by League's profanity filter show up as `[censored]` and are rated as toxic. Turning the filter off gives more accurate ratings.

## Rating
Batched through the Claude Code CLI (model `sonnet`, configurable via `claude_modell` in `config.json`, runs on the Claude subscription). Categories: positive, negative, neutral (info such as "drag 1 min"), plus a toxic flag.

One-time setup, because the CLI has to run without an interactive login:
```powershell
& (Get-ChildItem "$env:APPDATA\Claude\claude-code\*\*\claude.exe" | Sort-Object LastWriteTime | Select-Object -Last 1) setup-token
```
Store the token as user environment variable `CLAUDE_CODE_OAUTH_TOKEN`:
```powershell
$t = Read-Host "Paste token"; [Environment]::SetEnvironmentVariable('CLAUDE_CODE_OAUTH_TOKEN', $t.Trim(), 'User')
```
Then restart the tool. If rating fails, messages stay pending and are rated later.

## Usage
- Start `target\release\toxicount.exe`. The overlay sits top right, can be dragged outside of games and lets clicks through in game.
- **Statistics** button: page `http://127.0.0.1:8770/` with totals, trend, win vs loss comparison, list of all games and toxic messages per game.
- Data and settings: `Documents\LoL-Chat-Auswertung` (`config.json`, `spiele\*.json`, `log.txt`).

## Autostart with League
Run once: `toxicount.exe --install-autostart`. This copies the program to `Documents\LoL-Chat-Auswertung\programm` and adds a watcher to Windows autostart. The watcher starts ToxiCount as soon as the League client is running; ToxiCount quits again 3 minutes after the client is closed. After rebuilding, run the command again to update the copy (quit the watcher first). Remove with `--remove-autostart`.

## Images
After every game ToxiCount saves a game card and an overall card as PNG in Instagram story format (1080 x 1920) to `Documents\LoL-Chat-Auswertung\bilder`. The **Images** button in the overlay opens that folder; the statistics page has **Export PNG** buttons for any game and for all games. Requires Microsoft Edge (renders the card headless).

## Check modes (result in `pruefung.txt` in the data folder)
| Command | Checks |
|---|---|
| `toxicount.exe --client-test` | Connection to the League client |
| `toxicount.exe --claude-test` | Rating through the Claude CLI |
| `toxicount.exe --ocr-test` | Text recognition in the configured chat region, saves `ocr_letztes.bmp` |
| `toxicount.exe --ocr-test-full` | Text recognition on the whole screen |
| `toxicount.exe --ocr-replay [log] [game.json]` | Replays `ocr_verlauf.txt` and shows which messages would be counted |

## Tuning OCR
Set `ocr_bereich` in `config.json` (fractions of the screen size) to the chat box. `ocr_schwelle` (0 to 255) turns bright text into black on white, 0 disables it. `ocr_debug: true` writes the last image, the recognized text and a log of all frames (`ocr_verlauf.txt`) to the data folder.

## Building
Rust (GNU toolchain) plus MinGW for `dlltool`:
```powershell
cargo build --release
cargo test
```
