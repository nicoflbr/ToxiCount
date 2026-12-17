# Testing ToxiCount (for testers)

Thanks for helping. This takes about an hour plus a few games. Please test on your own PC as it is (your resolution, language and chat size), that is the point.

## 1. Install from zero
1. Download the newest `toxicount-...-setup.exe` from [Releases](https://github.com/nicoflbr/ToxiCount/releases). Windows SmartScreen may warn because the file is not signed: *More info*, *Run anyway*.
2. In the setup pick one rating:
   - **Local model** (needs a graphics card with about 6 GB video memory): let the setup install Ollama and the model.
   - **Claude**: let the setup install Claude Code and sign in with your own Claude account, or paste your own Anthropic API key.
3. Decide on the world leaderboard and autostart as you like.

Note: did the setup finish without errors? Did the sign-in window or download hang anywhere?

## 2. Play 3 to 5 games
Normal games, any mode. Chat as you normally would.

During the game check:
- The small overlay at the top right shows counts and goes up when people write.
- It does not cover anything important, and the game runs as smooth as without it.

After each game open **Statistics** (button on the overlay or Start menu) and look at the game:
- Are messages missing, cut off, or mixed up (text from two lines in one message, wrong sender)?
- Are ratings clearly wrong? Hover a message and pick the right rating; this is saved and helps.

## 3. Uninstall
Uninstall through Windows *Apps*. Answer the questions (delete statistics, remove Claude Code or Ollama) as you like and check that it did what it said.

## How to report
Open an [issue](https://github.com/nicoflbr/ToxiCount/issues/new) with:
- Windows version, screen resolution and scaling, game language, chat size if changed.
- What you expected and what happened.
- If text recognition was wrong: `Documents\ToxiCount\log.txt` and `Documents\ToxiCount\ocr_history.txt` (the last one contains the chat of your games, remove anything you do not want to share).

Never post your API key or anything from `config.json`.
