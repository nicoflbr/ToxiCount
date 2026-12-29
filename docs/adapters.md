# Writing a game adapter

[Back to the README](../README.md)

Everything that differs between games lives in `src/adapters/`; OCR capture and matching, rating, overlay, statistics, badges and images are shared. An adapter implements the `GameAdapter` trait (`src/adapters/mod.rs`):

| Method | What it does |
|---|---|
| `id`, `name` | Stable short id stored in every game file (`lol`), display name used in the overlay log and the rating prompt |
| `is_running` | Cheap check whether the game or its client runs (autostart, automatic selection) |
| `poll` | Every 1.5 s: phase (`Idle`, `PreGame`, `InGame`, `PostGame`), overlay label, chat messages from an API, result after the game, own player name |
| `chat_region` | Default chat box on screen |
| `parse_chat` | Turns the OCR lines of one capture into `Sender: text` messages, dropping kill feed and UI text |
| `match_running` | Optional: whether a match runs, without the API (for example by its process). Updates wait for it |
| `is_ping`, `rating_hints` | Optional: automated messages that need no rating, extra rules for the rating prompt |

Steps:
1. Copy `src/adapters/template.rs` to `src/adapters/<game>.rs`. The template is a complete adapter for a game without an API (running while its process exists, `Name: text` chat lines); fill in the parts marked `TODO`.
2. Register it in `src/adapters/mod.rs`: `pub mod <game>;`, the id in `IDS` and a line in `create`.
3. Find the chat box with `toxicount.exe --ocr-test-full`, check the parsing with `--ocr-test` and `--ocr-replay` (see [configuration.md](configuration.md#check-commands)), add tests with real OCR lines.
4. Open a pull request; [CONTRIBUTING.md](../CONTRIBUTING.md) has the checklist.

`src/adapters/league/` is the full example: phases, champ select and post game chat and the result through the League client API, its chat format, the profanity filter gaps and alt-click pings. Good next candidates are games with an official game state API (CS2 and Dota 2 have Game State Integration). Games with voice chat only cannot be read.

