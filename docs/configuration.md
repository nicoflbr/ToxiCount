# Configuration and troubleshooting

[Back to the README](../README.md)

Settings live in `Documents\ToxiCount\config.json`. Most of them are set in the setup window or on the statistics page; edit the file only for the options below, and quit ToxiCount (overlay, **Quit**) before you do: it reads the file on start.

## Reading the chat

The chat box is set per game under `ocr_regions` (adapter id, then fractions of the screen size):

```json
"ocr_regions": { "lol": { "x": 0.0, "y": 0.6, "width": 0.33, "height": 0.28 } }
```

Without an entry the adapter's default is used.

| Option | Meaning |
|---|---|
| `game` | Which adapter to use: `"auto"` (default, the first game that runs) or an id like `"lol"` |
| `ocr_threshold` | 0 to 255; turns bright text into black on white before recognition. 0 disables it |
| `ocr_debug` | `true` writes the recognized text and a log of all frames (`ocr_history.txt`, the previous part as `ocr_history.old.txt`) to the data folder. Useful for bug reports |

## Other options

| Option | Meaning |
|---|---|
| `rating_backend`, `rating_fallback`, `ollama_model`, `ollama_url`, `claude_model` | See [rating.md](rating.md) |
| `leaderboard_url` | Address of the leaderboard server; `off` turns the leaderboard off completely |
| `phone_enabled`, `phone_port` | Image gallery for your phone in the local network (default port 8772) |
| `port` | Port of the statistics page (default 8770) |
| `auto_update` | `true` looks for new versions on GitHub and installs them after you quit (default `false`), see [usage.md](usage.md#updates) |

## Check commands

Each command writes its result to `check.txt` in the data folder.

| Command | Checks |
|---|---|
| `toxicount.exe --setup` | Opens the setup again (rating, world leaderboard, autostart, updates) |
| `toxicount.exe --client-test` | Connection to the League client |
| `toxicount.exe --rating-test` | Rating through the configured backend (Claude or Ollama) |
| `toxicount.exe --ocr-test` | Text recognition in the configured chat region; saves `ocr_last.bmp` |
| `toxicount.exe --ocr-test-full` | Text recognition on the whole screen, to find the chat box |
| `toxicount.exe --setup-run claude` / `local` | Runs **Set up Claude** or **Install local model** in the console and prints each step |
| `toxicount.exe --ocr-replay [log] [game.json]` | Replays `ocr_history.txt` through the same steps as a live game and shows which messages would be counted. Set `TOXICOUNT_OWN_NAME` to your Riot name to filter your own messages |
| `toxicount.exe --prompt-dump <eval.json> <prompts.json>` | Writes the exact rating prompts for a set of test cases, to compare rating models |
| `toxicount.exe --level` | Your level, where the XP come from, and all unlocked fun and secret badges |
| `toxicount.exe --update-check` | Asks GitHub whether there is a newer version; loads and installs nothing |
| `toxicount.exe --leaderboard-leave` | Leaves the world leaderboard and deletes your data there (used by the uninstaller) |
| `toxicount.exe --install-autostart` / `--remove-autostart` | Turns the autostart with League on or off |

## Common problems

- **Nothing is counted in game:** League must run borderless or windowed. Run `--ocr-test` while the chat is open and check `check.txt` and `ocr_last.bmp`.
- **Messages stay pending:** run `--rating-test`. For Claude, sign in again (`claude auth login`) or check your API key credit; for the local model, check that Ollama runs.
- **The statistics page does not open:** another program may use port 8770. Close that program or set another `port`.
- **Wrong or cut-off texts:** turn on `ocr_debug`, play a game and attach `ocr_history.txt` to a [bug report](https://github.com/nicoflbr/ToxiCount/issues/new?template=bug-report.yml) (it contains the chat of your games; remove what you do not want to share).
