# Changelog

All notable changes to ToxiCount. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.8.0] - 2026-12-30

### Changed
- **The statistics page has tabs** instead of one long page: *Overview*, *Games*, *Insults*, *Badges*, *Leaderboard* and *Settings*. The badges are split into milestones, fun and secret badges, and sets. In *Games* the list and the chat scroll separately.
- *Rating*, *Updates* and *Reset statistics* are now under *Settings*.

## [1.7.0] - 2026-12-29

### Added
- **Automatic updates, if you want them** (off by default): switch them on in the setup or under *Updates* on the statistics page. ToxiCount then looks for new versions on GitHub, loads them between games and installs them after you quit. Every download is checked against the SHA-256 published on GitHub, and nothing happens during a game.
- **Check for updates** and **Update now** on the statistics page, and a small notice in the overlay outside of games when a newer version was found. The portable version shows the notice with a link to the download.
- `toxicount.exe --update-check` writes to `check.txt` whether there is a newer version.

## [1.6.1] - 2026-12-22

### Fixed
- Image export no longer reports a failure when Edge exits shortly before the picture is written; it waits up to 10 seconds for the finished file.

## [1.6.0] - 2026-12-22

### Added
- **12 new fun badges** such as *Diff Checker*, *Jekyll and Hyde*, *First Blood*, *The Last Word* and *Redemption Arc*.
- **12 new secret badges**, each with its own riddle.
- New set *Small Talker* with a title and a pink frame for the story cards.

## [1.5.2] - 2026-12-19

### Added
- When a badge is unlocked, the whole overlay flashes softly in the badge colour (twice for ordinary badges, three times for special ones), without changing its size.

### Fixed
- League's notices "X has muted themselves and won't be able to type any messages in chat." and "X has unmuted." are no longer attached to the chat message above them, which could change its rating.
- Common words in which the text recognition reads "t" as "c" are corrected ("cy" to "ty", "donc" to "dont"), so a "ty" counts as positive again. French "donc" stays.
- After an error such as a reached usage limit, the originality rating waits 30 seconds instead of asking again every few seconds.

### Changed
- `ocr_debug` no longer saves the captured image during games (about 7 MB every 1.5 seconds), and the previous part of the text log is kept as `ocr_history.old.txt` instead of being deleted.

## [1.5.1] - 2026-12-19

### Fixed
- "Nice." and "Wholesome Lobby" are only decided after the game, once every message is rated, and then kept. Before, they could be announced during a game and disappear again with the next message.

## [1.5.0] - 2026-12-18

### Added
- **Animated story cards for games and overall stats:** the numbers light up one after another, a shine runs over the card and the logo glows. The export shows the still picture first and swaps in the GIF as soon as it is ready; the PNG stays available.

### Changed
- The export buttons are now called "Export story", since they create a PNG and a GIF.

## [1.4.3] - 2026-12-18

### Changed
- The drop-down menus on the statistics page (title in the level box, local model in the rating section) use the dark ToxiCount look: the closed field has a green arrow and focus frame, and the open list is dark with a green selection.

## [1.4.2] - 2026-12-18

### Fixed
- The overlay buttons (Statistics, Images, Quit and the reveal button) react when you click on them. Before, only a click right next to a button worked.

## [1.4.1] - 2026-12-18

### Fixed
- Text from an item tooltip next to the chat no longer ends up in a chat line, where a harmless ping could be counted as toxic. Pings with a cut-off champion name are recognized as pings.

## [1.4.0] - 2026-12-18

### Added
- **Reveal your new badges:** after the game the overlay shows "2 new badges: click to reveal" (also at the top of the statistics page). Every new badge, set and level up waits face down as a card glowing in its rarity color; a click turns it over with a flash, sparks and a chime, and shows the chat line that unlocked it. Share straight from the card.

## [1.3.0] - 2026-12-18

### Added
- **Badge moments in game:** a new badge pops in with a glow (violet for epic and legendary badges, high milestones and level ups), its name shows for 3 seconds next to the picture, and a short chime plays. Turn the sound off on the statistics page.
- **Sets:** six groups of fun badges such as *Tilt Survivor* and *Secret Detective*. A full set gives its title, a colored frame for your story cards and 300 XP.
- **Titles:** pick your title on the statistics page from your level titles, completed sets and *Pioneer*. It shows on the page and on your story cards.
- **Found #3 worldwide:** with the world leaderboard, secret badges show how early you found them. Among the first 10 players you earn the legendary *Pioneer* badge.
- **Animated story cards** for epic and legendary badges and milestones from Gold up: light rays, glow, shine and sparkles as a GIF, in the share dialog and on your phone.

## [1.2.1] - 2026-12-18

### Changed
- **Share dialog:** the exported image is shown much larger, so you can read your badge or story card; the QR code for the phone is small and sits next to the link.

## [1.2.0] - 2026-12-17

### Added
- **Badges in the overlay:** a newly unlocked badge shows up for 15 seconds as a small picture on the right, next to the counts (name on hover); a level up as a gold dot with the new level.

### Changed
- **Story cards in the ToxiCount look:** logo and wordmark at the top, poison green, gold and black from the logo, angled labels and a faint drop in the background. Toxic is now green, positive cyan.
- Badge colors follow the logo too: insults green, positive cyan, games gold.
- **Statistics page, overlay, setup and phone gallery in the same look:** logo and wordmark in the page header, the same colors everywhere (toxic green, positive cyan), angled result labels and section titles. README screenshots renewed with invented demo games.

## [1.1.0] - 2026-12-17

### Added
- **Levels:** your collection earns experience (games, clean games, positive messages, insults, badges) and levels up from *Fresh Summoner* to *Chat Deity*. Shown on the statistics page, in the overlay and on the overall story card.
- **24 fun badges** such as *Punching Bag*, *Tilt-Proof*, *It's Always the Jungler*, *Loser's Queue* and *Zen Master*, in four rarities.
- **16 secret badges** shown as "???" with a riddle until you find them.
- Easter eggs on the statistics page. Some are documented, some are not.

### Fixed
- The numbers in the milestone medals on the statistics page were drawn tiny.

## [1.0.0] - 2026-12-17

First stable release.

### Added
- Ignored pings are listed per game and can be turned back into messages.
- Riot Games notice in the setup, on the statistics page and in the README.
- `THIRD_PARTY_LICENSES.txt` with the licenses of all included crates and fonts, installed and in the zip.
- Release files come with `SHA256SUMS.txt`.

### Changed
- World list of the most original insults: no longer shows who shared an insult or when; an insult appears only 3 days after it was first shared; removal requests through an issue form.
- Leaderboard server: IP addresses only as a keyed hash, no request logs.
- Privacy notice extended (Cloudflare as processor, retention, legal basis).
- New README and documentation in `docs/`.

### Fixed
- Reading noise is no longer appended when a stored chat line is read again in full (for example `all [censored] CHANB`).
- `--ocr-replay` handles histories over several days.

## [0.1.0-beta.12] - 2026-12-17
### Changed
- Claude only through your own API key or your own Claude Code sign-in; ToxiCount no longer stores a Claude token and removes the one stored by beta.10 and beta.11.
- Player names are replaced by placeholders before anything goes to Claude.
- New local model version (`nicoflbr/toxicount-qwen4b:v5`), trained on more Claude Sonnet labels.
### Fixed
- System messages appended to chat lines are split off.

## [0.1.0-beta.11] - 2026-12-16
### Added
- Privacy notice in the setup and `PRIVACY.md`.
- Logo for the exe, windows, installer and statistics page.

## [0.1.0-beta.10] - 2026-12-16
### Added
- The setup installs everything it needs: Claude Code with sign-in, or Ollama with the model.
- Uninstalling removes what the setup installed, on request.

## [0.1.0-beta.9] - 2026-12-16
### Added
- Witty jabs that are not toxic get an originality score.
### Fixed
- Recognition fixes from real games.

## [0.1.0-beta.8] - 2026-12-15
### Added
- Originality score for insults, top 10 most original, and the 5 most original insults in the world.

## [0.1.0-beta.7] - 2026-12-14
### Added
- Chat channel and teams are passed to the rating (sabotage in all chat is toxic).
### Fixed
- Recognition fixes from real games.

## [0.1.0-beta.6] - 2026-12-14
### Changed
- World leaderboard harder to cheat.

## [0.1.0-beta.5] - 2026-12-14
### Added
- Windows installer and uninstaller.

## [0.1.0-beta.4] - 2026-12-13
### Added
- Local rating with Ollama and the fine-tuned model, setup window, local fallback, correction buttons, world leaderboard.

## [0.1.0-beta.3] - 2026-12-12
### Added
- Game adapters (League as the first), languages badge.

## [0.1.0-beta.2] - 2026-12-12
### Changed
- Own messages are not counted; better duplicate and leaked-text filtering; rating with sender and context.

## [0.1.0-beta.1] - 2026-12-12
First public beta: overlay, statistics page, badges, story cards, autostart with League.

[Unreleased]: https://github.com/nicoflbr/ToxiCount/compare/v1.8.0...HEAD
[1.8.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.7.0...v1.8.0
[1.7.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.6.1...v1.7.0
[1.6.1]: https://github.com/nicoflbr/ToxiCount/compare/v1.6.0...v1.6.1
[1.6.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.5.2...v1.6.0
[1.5.2]: https://github.com/nicoflbr/ToxiCount/compare/v1.5.1...v1.5.2
[1.5.1]: https://github.com/nicoflbr/ToxiCount/compare/v1.5.0...v1.5.1
[1.5.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.4.3...v1.5.0
[1.4.3]: https://github.com/nicoflbr/ToxiCount/compare/v1.4.2...v1.4.3
[1.4.2]: https://github.com/nicoflbr/ToxiCount/compare/v1.4.1...v1.4.2
[1.4.1]: https://github.com/nicoflbr/ToxiCount/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.2.1...v1.3.0
[1.2.1]: https://github.com/nicoflbr/ToxiCount/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/nicoflbr/ToxiCount/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.12...v1.0.0
[0.1.0-beta.12]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.11...v0.1.0-beta.12
[0.1.0-beta.11]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.10...v0.1.0-beta.11
[0.1.0-beta.10]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.9...v0.1.0-beta.10
[0.1.0-beta.9]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.8...v0.1.0-beta.9
[0.1.0-beta.8]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.7...v0.1.0-beta.8
[0.1.0-beta.7]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.6...v0.1.0-beta.7
[0.1.0-beta.6]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.5...v0.1.0-beta.6
[0.1.0-beta.5]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.4...v0.1.0-beta.5
[0.1.0-beta.4]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.3...v0.1.0-beta.4
[0.1.0-beta.3]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.2...v0.1.0-beta.3
[0.1.0-beta.2]: https://github.com/nicoflbr/ToxiCount/compare/v0.1.0-beta.1...v0.1.0-beta.2
[0.1.0-beta.1]: https://github.com/nicoflbr/ToxiCount/releases/tag/v0.1.0-beta.1
