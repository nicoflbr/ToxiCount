# Using ToxiCount

[Back to the README](../README.md)

Start ToxiCount from the Start menu or the desktop icon, or let it start with League (see [Autostart](#autostart-with-league)). The setup window opens again any time from the Start menu (*ToxiCount setup*) or with `toxicount.exe --setup`.

## Overlay

A small window, top right by default. Drag it anywhere outside of games; in game it lets clicks through. It shows:

- the status dot (green: connected to the League client, grey: client not running) and the phase (*Client open*, *In queue*, *In game*, *Post game* ...),
- positive, negative and toxic messages of the running game and the latest insult, or after a game the counts of the last game with win or loss,
- new badges, and the rating state (*Rating ready*, messages still pending, or a warning when rating is paused),
- outside of games the buttons **Statistics**, **Images** and **Quit**, and a notice when there is a [new version](#updates).

## Statistics page

`http://127.0.0.1:8770/`, opened with **Statistics** in the overlay or the Start menu. The tabs at the top:

| Tab | Shows |
|---|---|
| **Overview** | Your level, totals, the trend per game, wins vs losses |
| **Games** | Every game with all its rated messages |
| **Insults** | The top 10 insults, most frequent and most original |
| **Badges** | Milestones, fun and secret badges, sets |
| **Leaderboard** | The [world leaderboard](#world-leaderboard-opt-in) |
| **Settings** | Rating choice, updates, reset |

- **Wrong rating?** In the game details, hover a message and pick the right category (+, =, &minus;, tox, or ping for an automated alt-click ping). Counts and badges follow the correction; the model's rating stays visible. Every correction is also written to `Documents\ToxiCount\corrections.jsonl` (message, context, model and your rating), a local test set that is never uploaded.
- **Ignored pings** are listed under the game (*N pings ignored*); a ping marked by mistake can be turned back into a message there.
- **Reset statistics** (under **Settings**) moves all games to `Documents\ToxiCount\games-archive` (nothing is deleted) and starts the counters from zero. Not possible while a game is running.

## What gets read and counted

- **Champ select and post-game chat** through the League client's local API (read only, `lockfile` in the install folder).
- **In-game chat** through Windows text recognition (OCR) of the chat area. No access to game memory. Borderless or windowed mode only.
- Private chats with friends are not read.
- Your own messages are shown in the game details but never rated or counted. In game they are recognized by your Riot ID name.
- Double readings of the same line (also a minute later, or with a misread sender), text leaking in from the next line, reading noise and kill feed lines are filtered out. Misread or cut-off sender names are matched to the known player, mostly by the champion.
- The same player repeating the same text gets the same rating.
- **Hidden messages:** when League hides a message ("We've filtered a message from X containing zero-tolerance language"), ToxiCount counts one toxic message for that player (once per game, as the player is muted afterwards). There is no text, so it is left out of the insult lists.

## Autostart with League

Switch it on in the setup, or run `toxicount.exe --install-autostart` once. This adds a small watcher to Windows autostart (the zip version first copies the program to `Documents\ToxiCount\app`). The watcher starts ToxiCount as soon as the League client runs; ToxiCount quits again 3 minutes after the client is closed. Turn it off in the setup or with `--remove-autostart`; uninstalling removes it too. With the zip version, run `--install-autostart` again after an update to refresh the copy (quit the watcher first).

## Updates

Automatic updates are off until you switch them on, in the setup or under **Settings**, **Updates** on the statistics page. Then ToxiCount looks for a new version on GitHub shortly after it starts and every 6 hours, loads it between games and installs it after you quit (**Quit**, or by itself after League was closed). During a game, from champ select to the post-game lobby, it does nothing. Without internet it tries again later, without a message.

- **Check for updates** looks right now, also with automatic updates off.
- **Update now** loads the new version, closes ToxiCount, installs it and starts it again.
- When there is a newer version, the overlay shows **New version ...** outside of games; click it to get to the updates.
- Only strictly newer versions are offered. The setup only runs if its SHA-256 matches the one GitHub publishes for the release. If a version cannot be installed twice, ToxiCount stops trying by itself; **Update now** still works.
- The portable zip version only shows the notice and a link: download the new zip, quit ToxiCount and replace the files.

## Images

After every game ToxiCount saves a game card and an overall card as PNG in story format (1080 x 1920) to `Documents\ToxiCount\images`. **Images** in the overlay opens that folder; the statistics page has **Export story** buttons for any game and for all games; they also create an animated GIF (540 x 960). Rendering needs Microsoft Edge (it runs headless in the background).

### On your phone

ToxiCount serves the exported images in your local network (port 8772, `phone_enabled` / `phone_port` in `config.json`). Every export shows a QR code; **Images on phone** on the statistics page shows a QR code for a gallery of all images. The address contains a random key that changes on every start. Windows may ask once whether to allow ToxiCount through the firewall: allow it for private networks.

## Badges

- **Insults collected** and **positive messages:** 10, 20, 30, 50, 100, 200, 500, 1000 ... 100000.
- **Games tracked** and **clean games** without toxic messages: 1, 5, 10, 25 ... 1000.
- **Languages:** how many different languages the collected insults came in (2, 3, 4, 5, 6, 8, 10, 15, 20, 30).

Each tier is a badge (bronze, silver, gold, platinum, diamond). The overlay announces new badges, a badge image is saved to `images\badges`, and the statistics page shows all badges; click one to export it.

### Fun and secret badges

One-off badges for odd moments: a game with 5 toxic messages (*Punching Bag*), a win despite 3 toxic messages (*Tilt-Proof*), someone blaming the jungle (*It's Always the Jungler*), 3 losses in a row (*Loser's Queue*), 3 clean games in a row (*Zen Master*) and 32 more. Each has a rarity: common, rare, epic or legendary.

28 more are secret: the statistics page shows them as "???" with a riddle until you find one. Some happen in games, a few outside of them. No spoilers here.

## Level

Your collection earns experience and levels up:

| Source | XP |
|---|---|
| Game tracked | 20 |
| Clean game | 20 |
| Positive message | 2 |
| Insult collected | 3 |
| Milestone badge | 100 |
| Fun or secret badge | 50 (common), 100 (rare), 200 (epic), 400 (legendary) |

Level 2 needs 200 XP, and each level after that 100 XP more than the one before. Titles go from *Fresh Summoner* through *Salt Collector*, *Tilt Analyst* and *Toxicity Professor* up to *Chat Deity* at level 50. The level is shown at the top of the statistics page, in the overlay and on the overall story card; the overlay announces level ups. `toxicount.exe --level` writes your level and all unlocked fun badges to `check.txt`.

*Reset statistics* also resets the level and the badges found in games.

## World leaderboard (opt-in)

The statistics page has a **Leaderboard** tab: most insults collected, highest positive share (from 20 games), longest streak of clean games and most positive messages this week.

- Taking part is off until you agree and choose a display name, in the setup or on the statistics page.
- Per finished game only numbers are uploaded: positive, negative and toxic counts, win or loss and the start time. No chat texts, never names of other players, no Riot ID.
- A random id stays on your PC (`leaderboard.json`) and is the key for your data; **Leave and delete my data** removes everything online. There is no ranking of single other players.
- The counts are the model's ratings: your manual corrections stay on your PC.
- The server only takes games from the last 3 days, after you joined, at most 20 a day, and caps counts at plausible limits ([details](../leaderboard/README.md)).

### Most original insults in the world

The leaderboard also shows the 5 most original insults all players shared, with how many players shared each one, but without who shared it, when, or anything about the game. An insult appears only 3 days after it was first shared. Wrote one of them and want it gone? [Request removal](https://github.com/nicoflbr/ToxiCount/issues/new?template=remove-insult.yml), it will be deleted.

Sharing texts is a second, separate choice (**Share my most original insults** on the statistics page, off by default). ToxiCount then offers up to 3 of your best insults a day (originality 5 or more, scored by Claude): only the text, its English translation and the score, never who wrote it. Claude checks every text first and keeps back hate against groups, names, personal data, links and "kill yourself"; the server refuses texts on its block list. **Stop and delete them online** removes your shared insults; leaving the leaderboard removes them too.

The server is a small Cloudflare Worker in [`leaderboard/`](../leaderboard/README.md) at `https://toxicount-leaderboard.toxicount.workers.dev`. To use your own server, put its address into `leaderboard_url` in `config.json`; `off` turns the leaderboard off completely.

## Your data

Everything lives in `Documents\ToxiCount`: `config.json` (settings), `games\*.json` (one file per game), `images\`, `log.txt`. See [configuration.md](configuration.md) for the settings.
