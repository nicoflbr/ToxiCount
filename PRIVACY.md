# Privacy

ToxiCount is a free hobby project. This page explains which data it reads, where it goes and how to delete it. Short version: everything stays on your PC, except the messages sent to Claude for rating (only if you choose Claude) and what you share on the world leaderboard (only if you join). Looking for updates sends nothing about you and is off by default.

## On your PC
- **What is read:** the in-game chat through Windows text recognition (OCR) of the chat area on your screen, and champion select and post-game chat, your own name and the teams (champions only) through League's local client interfaces. No access to game memory. Private chats with friends are not read.
- **What is stored:** games with their chat messages, sender names, ratings and the images you create, in `Documents\ToxiCount`. Nothing there is uploaded unless described below.
- **Delete:** delete the folder, or answer *Yes* when the uninstaller asks whether to delete your statistics.

## Rating with Claude (if you choose Claude)
- Each chat message is sent with its sender's champion, the chat channel, the team and up to 8 earlier messages of the same game to **Anthropic** (USA), with your own API key or through Claude Code with your own Claude account. Player names are replaced by placeholders ("Player 1") before sending, also inside the messages. Anthropic's privacy policy applies: https://www.anthropic.com/legal/privacy
- With a Claude subscription, Anthropic may use the conversations for training if you allowed that in your Claude privacy settings; with an API key they are not used for training by default.
- ToxiCount never reads or stores your Claude sign-in. An API key you enter is stored encrypted for your Windows user in `Documents\ToxiCount\config.json`.
- ToxiCount does not keep Claude transcripts of the ratings on your PC.
- **With the local model** (Ollama) nothing leaves your PC for rating.

## Setup downloads
When you let the setup install Claude Code or the local model, it downloads the official installers from claude.ai and ollama.com (GitHub) and the model from ollama.com. Those services see your IP address like any download.

## Updates (only if you switch them on or click)
- With automatic updates on (off by default), ToxiCount asks GitHub (api.github.com) for the latest version shortly after it starts and then every 6 hours, never during a game, and loads a newer setup from GitHub. **Check for updates** and **Update now** do the same once.
- GitHub sees your IP address and the name and version of the program, like with any download. Nothing about you, your chat or your games is sent. GitHub's privacy statement applies: https://docs.github.com/site-policy/privacy-policies/github-privacy-statement
- The downloaded setup is kept in `%LOCALAPPDATA%\ToxiCount\updates` until it is installed, and the uninstaller removes that folder.

## World leaderboard (only if you join)
- **Shared:** a display name you choose, a random id created on your PC, and per finished game: positive, negative and toxic counts, win or loss, the game and its start time. No Riot ID, no names of other players, no chat texts.
- **Most original insults (separate choice):** up to 3 a day of the most original insults you received, as text with English translation and score, shown without your display name, without who wrote them, without time or game, and only 3 days after you shared them, ordered by score. Before upload Claude checks each text and keeps back names, personal data, links and hate against groups; the server has a block list on top.
- **Secret badges:** which secret badges you found and when they were first reported, so the statistics page can show "found #3 worldwide". Only the badge and the time, nothing from the chat; other players see no names, only how many found a badge.
- **Server:** Cloudflare Workers and D1, run by Cloudflare, Inc. as processor under its data processing addendum (https://www.cloudflare.com/cloudflare-customer-dpa/). Data may be processed in the USA; Cloudflare relies on the EU-US Data Privacy Framework and, as fallback, standard contractual clauses. Workers Logs are turned off, so the server keeps no request logs. Cloudflare itself may process technical connection data: https://www.cloudflare.com/privacypolicy/
- **Your IP address** is used only to limit the number of requests per day: the server stores a short keyed hash (with a secret key) of address and date, not the address, and regularly deletes the counters of past days.
- **How long:** your entry, games, insults and secret badge finds stay until you leave or stop sharing.
- **Legal basis:** your consent (GDPR Art. 6(1)(a)), given when you join or turn on insult sharing; for limiting requests, the legitimate interest in protecting the server from abuse (Art. 6(1)(f)).
- **Delete:** *Leave and delete my data* on the statistics page (or answer *Yes* when uninstalling) deletes your entry, games, insults and secret badge finds online at once. *Stop and delete them online* removes only your shared insults.

## If your message appears on the leaderboard
Shared insults never show who wrote them. If you still find a message of yours and want it removed, open an issue on GitHub; it will be deleted.

## Contact
GitHub issues: https://github.com/nicoflbr/ToxiCount/issues

Last change: 2026-12-29
