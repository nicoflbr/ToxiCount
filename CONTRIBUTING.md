# Contributing to ToxiCount

Thanks for helping! Bug reports, OCR samples from unusual setups (resolutions, scaling, chat sizes, game languages) and new game adapters help the most.

## Reporting a problem

Use the [issue forms](https://github.com/nicoflbr/ToxiCount/issues/new/choose). For wrongly read chat, `ocr_history.txt` is the most useful attachment: set `"ocr_debug": true` in `Documents\ToxiCount\config.json`, play a game and attach the file (remove what you do not want to share). Want to test a whole release on your PC? [TESTING.md](TESTING.md) has a checklist.

Security problems: see [SECURITY.md](SECURITY.md), not public issues.

## Building

Windows, Rust with the GNU toolchain, and MinGW for `dlltool`:

```powershell
rustup default stable-x86_64-pc-windows-gnu
winget install BrechtSanders.WinLibs.POSIX.UCRT
cargo build --release
cargo test --release
```

The leaderboard worker has its own tests: `node --test leaderboard/src/worker.test.mjs`.

**Installer:** install [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`), then run `installer\build.ps1`. It builds the exe, the setup and the portable zip in `target\dist\v<version>\`.

## Project layout

| Path | What |
|---|---|
| `src/adapters/` | Everything game-specific; `league/` is the League adapter, `template.rs` the start for a new game ([guide](docs/adapters.md)) |
| `src/ocr.rs` | Matching OCR frames to stored messages: alignment, confirmation, duplicates, leaked text |
| `src/rater.rs`, `src/claude.rs` | Rating prompt and the Ollama and Claude backends |
| `src/engine.rs` | Game loop: phases, messages, counting |
| `src/setup.rs`, `src/install.rs` | Setup window and installation of Claude Code, Ollama and the model |
| `src/update.rs` | New versions from the GitHub releases: check, download, starting the installer |
| `web/` | Statistics page |
| `installer/` | Inno Setup script and build script |
| `leaderboard/` | Cloudflare Worker of the world leaderboard |

## Changing the chat reading

OCR changes are easy to get subtly wrong. Before a pull request:

1. Add a test with the real OCR lines in `src/ocr.rs` or the adapter.
2. Replay real games: `toxicount.exe --ocr-replay <ocr_history.txt> [game.json]` with `TOXICOUNT_OWN_NAME` set, and compare which messages are counted before and after your change.

## Pull requests

- Keep them focused; one topic per pull request.
- `cargo test --release` must pass (CI runs it on Windows).
- Note user-facing changes in [CHANGELOG.md](CHANGELOG.md) under *Unreleased*.
- Code, comments and texts are in English.

By contributing you agree that your contribution is licensed under the [MIT license](LICENSE).
