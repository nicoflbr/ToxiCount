<h1 align="center"><img src="assets/wordmark.png" alt="ToxiCount" width="460"></h1>

<p align="center"><b>Know how your League of Legends chat really went.</b><br>
ToxiCount reads the chat, rates every message and counts the positive, negative and toxic ones: live in game, after every game and across all your games.</p>

<p align="center">
  <a href="https://github.com/nicoflbr/ToxiCount/releases/latest"><img src="https://img.shields.io/github/v/release/nicoflbr/ToxiCount?label=download&color=2ea043&cacheSeconds=3600" alt="Latest release"></a>
  <a href="https://github.com/nicoflbr/ToxiCount/releases"><img src="https://img.shields.io/github/downloads/nicoflbr/ToxiCount/total?color=blue" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6" alt="Windows 10 and 11">
  <a href="https://github.com/nicoflbr/ToxiCount/actions/workflows/ci.yml"><img src="https://github.com/nicoflbr/ToxiCount/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/nicoflbr/ToxiCount" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#features">Features</a> ·
  <a href="#how-the-rating-works">Rating</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="#privacy">Privacy</a> ·
  <a href="#documentation">Documentation</a>
</p>

![Statistics page: totals, trend per game, wins vs losses](docs/images/statistics-3.png)

## Features

- **Live overlay.** A small window in the corner counts positive, negative and toxic messages while you play and shows the latest insult, translated if it was not in English. In game it lets clicks through.
- **Every message, rated in context.** Each message is rated with its sender, the chat channel, the teams and the messages before it, so sarcasm, banter and a teammate calling your position in all chat (sabotage) are told apart.
- **Statistics across all games.** Trend per game, wins vs losses, your top 10 insults (most frequent and most original) and every game with all its messages. Wrong rating? Fix it with one click.
- **Most original insults.** Every insult gets a creativity score from 1 ("noob") to 10 (genuinely witty), so the best ones rise to the top.
- **Levels, badges and secrets.** Level up your collection, earn milestones from bronze to diamond, 37 fun badges like *Punching Bag* or *It's Always the Jungler*, and hunt 28 secret ones.
- **Story cards.** Shareable images in phone story format after every game and for every badge, also sent to your phone by QR code.
- **World leaderboard (opt-in).** Compare counts with other players under a display name. No chat text, no Riot ID, no names of other players.
- **Your choice of rating.** A free local model that keeps everything on your PC, or Claude for the best accuracy. Either can stand in for the other.
- **One installer.** Sets up everything you pick, starts with League if you like, and removes everything it installed when you uninstall.

<p align="center"><img src="docs/images/story-cards.png" alt="Story cards: game card, all games, badge" width="760"></p>

## Quick start

1. **Download** `toxicount-<version>-setup.exe` from the [latest release](https://github.com/nicoflbr/ToxiCount/releases/latest) and run it. No admin rights needed.<br>
   Windows may show *Windows protected your PC* because the installer is not code-signed: click **More info**, then **Run anyway**.
2. **Pick how messages are rated** (see [below](#how-the-rating-works)). The setup installs what you tick and walks you through the rest: the local model downloads by itself; for Claude you sign in or paste your own API key.
3. **Set League to borderless or windowed mode** and play. The overlay appears when the client starts; open **Statistics** from the overlay or the Start menu.

**Requirements:** Windows 10 or 11 (64 bit), Microsoft Edge (for the images), and either a graphics card with about 6 GB of video memory for the local model, or Claude.

**Update:** switch on automatic updates in the setup or on the statistics page (off by default), click **Check for updates** there, or run the setup of the new version yourself; settings and statistics stay. **Uninstall:** Windows Settings, *Apps*, *ToxiCount*. It offers to remove what the setup installed (Claude Code, Ollama, the model) and asks whether to keep your statistics.

Every release also has a portable zip without installer. It can tell you about new versions, but you replace the files yourself.

## How it works

```mermaid
flowchart LR
    A["League client<br>(local API, read only)"] -->|champ select and<br>post-game chat| C[ToxiCount]
    B["In-game chat<br>(screen text recognition)"] -->|chat lines| C
    C -->|"message + context<br>(names replaced)"| D{Rating}
    D -->|local| E[Ollama model]
    D -->|cloud| F[Claude]
    C --> G[Overlay]
    C --> H[Statistics page]
    C --> I[Story cards]
    C -.->|opt-in, counts only| J[World leaderboard]
```

- **Champ select and post-game chat** come from the League client's local API, read only.
- **In-game chat** is read with Windows' built-in text recognition from the chat area of the screen. ToxiCount never touches game memory or game files.
- Duplicate readings, kill feed lines, system messages and text leaking in from the next line are filtered out; cut-off or misread names are matched to the right player.
- **Your own messages** are shown but never rated or counted. Private chats with friends are not read.

## How the rating works

Every message ends up as **positive**, **negative** or **neutral**, plus a **toxic** flag. Toxic messages and witty jabs also get an originality score and their language.

| | Local model | Claude with your API key | Claude with your subscription |
|---|---|---|---|
| Cost | free | about 3 cents per game | included in Claude Pro or Max |
| Chat leaves your PC | no | yes, to Anthropic | yes, to Anthropic |
| Correct on 105 hard real messages | 98 | 100 | 100 |
| Needs | graphics card, about 6 GB video memory | an [API key](https://console.anthropic.com/settings/keys) | Claude Code, set up by the installer |

The local model is [`nicoflbr/toxicount-qwen4b`](https://ollama.com/nicoflbr/toxicount-qwen4b), Qwen3.5 4B fine-tuned for League chat. It runs in [Ollama](https://ollama.com) next to the game at about 0.3 seconds per message. Before anything goes to Claude, player names are replaced by placeholders such as "Player 1 (Zed)".

> [!NOTE]
> Anthropic does not let other apps handle subscription sign-ins, and its rules for using a subscription this way have changed before. ToxiCount only calls Claude Code, which keeps your sign-in to itself. If that ever stops working, an API key always works.

With **Use the local model when Claude is not available** (on by default) nothing stays unrated when Claude is down or out of credit. Details: [docs/rating.md](docs/rating.md).

<details>
<summary><b>More screenshots</b></summary>
<br>
<p align="center"><img src="docs/images/overlay-ingame.png" alt="Overlay after a real game" width="319"></p>

![Game list and details with every rated message](docs/images/game-details-3.png)

![Badges on the statistics page](docs/images/badges-3.png)

![World leaderboard](docs/images/leaderboard-2.png)

*The overlay is from a real game; the other screenshots use made-up demo data.*
</details>

## FAQ

<details>
<summary><b>Can I get banned for using it?</b></summary>
<br>
ToxiCount works like a screenshot tool: it reads pixels from the screen and uses the League client's local, read-only interfaces. It does not read or change game memory, inject anything or automate input, and it shows nothing a player could not read in the chat themselves. There are no known bans. It is not endorsed by Riot Games, so use it at your own judgement.
</details>

<details>
<summary><b>The overlay counts nothing in game.</b></summary>
<br>
Set League to <b>borderless</b> or <b>windowed</b>; exclusive fullscreen cannot be read. If your chat box is unusually large or placed elsewhere, adjust the chat region as described in <a href="docs/configuration.md#reading-the-chat">docs/configuration.md</a>.
</details>

<details>
<summary><b>Some words show up as [censored].</b></summary>
<br>
That is League's profanity filter. ToxiCount still rates "go [censored] yourself" as toxic, but turning the filter off in the League settings gives more accurate ratings.
</details>

<details>
<summary><b>A message was rated wrong.</b></summary>
<br>
Hover it in the game details on the statistics page and pick the right category. Counts and badges follow; the correction stays on your PC.
</details>

<details>
<summary><b>Does it work with other games?</b></summary>
<br>
League is the only one so far, but everything game-specific sits in one adapter. <a href="docs/adapters.md">docs/adapters.md</a> shows how to add a game.
</details>

<details>
<summary><b>An insult I wrote is on the world list. How do I get it removed?</b></summary>
<br>
<a href="https://github.com/nicoflbr/ToxiCount/issues/new?template=remove-insult.yml">Open a removal request</a>. The list never shows who wrote, shared or received an insult.
</details>

## Privacy

Everything stays on your PC, with two exceptions you choose yourself:

- **Claude rating:** each message, its sender's champion and the earlier messages of the game go to Anthropic under your own key or account, with player names replaced by placeholders. With the local model nothing leaves your PC.
- **World leaderboard (opt-in):** counts per game under your display name. Sharing your most original insults is a second, separate opt-in: text only, never who wrote it.

ToxiCount asks GitHub for new versions only if you switch on automatic updates or click **Check for updates**; nothing about you or your games is sent.

Full details, the server, and how to delete your data: [PRIVACY.md](PRIVACY.md).

## Documentation

| | |
|---|---|
| [Using ToxiCount](docs/usage.md) | Overlay, statistics page, autostart, updates, images, badges, phone, world leaderboard |
| [Rating](docs/rating.md) | Local model, Claude, fallback, originality |
| [Configuration and troubleshooting](docs/configuration.md) | `config.json`, chat region, check commands |
| [Writing a game adapter](docs/adapters.md) | Adding support for another game |
| [Leaderboard server](leaderboard/README.md) | The Cloudflare Worker behind the world leaderboard |
| [Changelog](CHANGELOG.md) | What changed in each version |

## Contributing

Bug reports, OCR samples from unusual setups and new game adapters are very welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md); problems go to [issues](https://github.com/nicoflbr/ToxiCount/issues/new/choose), security issues to [SECURITY.md](SECURITY.md). If ToxiCount is useful to you, a star helps others find it.

## Legal

ToxiCount isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.

## License

[MIT](LICENSE). Licenses of the included Rust crates and fonts: [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt). The local model is based on Qwen3.5-4B (Apache License 2.0).
