# ToxiCount world leaderboard (server)

A Cloudflare Worker with a D1 database. Free plan is enough (100,000 requests per day).
It stores numbers per game, the display names players chose and, with a separate consent, the texts of their most original insults; see `schema.sql`.

After an update that adds tables, run the schema again (it only creates what is missing):
`npx wrangler d1 execute toxicount --remote --file schema.sql`, then `npx wrangler deploy`.

## Deploy (once)
Needs a free Cloudflare account and Node.js (`winget install OpenJS.NodeJS.LTS`).

```powershell
cd leaderboard
npx wrangler login
npx wrangler d1 create toxicount
```
Copy the printed `database_id` into `wrangler.toml`, then:
```powershell
npx wrangler d1 execute toxicount --remote --file schema.sql
npx wrangler deploy
```
`deploy` prints the address, e.g. `https://toxicount-leaderboard.<your-subdomain>.workers.dev` (the public one: `https://toxicount-leaderboard.toxicount.workers.dev`).
Put it into `leaderboard_url` in `Documents\ToxiCount\config.json` and restart ToxiCount.

## Try it locally
```powershell
npx wrangler d1 execute toxicount --local --file schema.sql
npx wrangler dev
```
Then set `leaderboard_url` to `http://127.0.0.1:8787` (plain http is only accepted for 127.0.0.1 and localhost).

## API
| Request | Body | Effect |
|---|---|---|
| `POST /api/join` | `{id, name}` | Join or rename. `id`: 32 hex digits, random, secret. Name 3 to 20 characters, unique. |
| `POST /api/games` | `{id, games: [{key, game, start_ms, positive, negative, toxic, result, clean}]}` | Upload or update up to 50 finished games. |
| `POST /api/insults` | `{id, insults: [{text, translation, originality}]}` | Share up to 3 new insults a day (text 3 to 120 characters, originality 1 to 10). Texts with links, long numbers or words from the block list are refused. |
| `POST /api/insults/clear` | `{id}` | Deletes the player's shared insults. |
| `POST /api/leave` | `{id}` | Deletes the player, their games and insults. |
| `GET /api/leaderboard` | | Boards as JSON, cached 60 s. |

## Cheating and abuse
The ToxiCount code is open and chat counts cannot be proven, so the board works on trust with limits.
Cheating is not impossible, but it takes daily effort instead of one request.

- Malformed games (bad key, negative counts, result other than win or loss) reject the whole upload.
- Implausible games are skipped quietly and listed in the answer (`skipped`), so a real client is never stuck:
  start more than 3 days ago or more than 1 hour in the future, start more than 2 hours before the player
  joined, game key (local start time) more than 15 hours away from `start_ms`, start less than 5 minutes
  from another game of the player, more than 20 games of the player on that day (UTC).
- Counts are cut down to 100 positive, 100 negative, 30 toxic per game; toxic never above negative.
- At most 300 requests per address and 200 per player id a day (stored only as a short hash with the date).
- Names are unique and checked against a short block list (insults, slurs, names that look official),
  also with separators and swapped letters like `0` for `o`.
- ToxiCount uploads the model's ratings, not the player's manual corrections.

Tests: `node --test leaderboard/src`.

## Removing a reported insult
The public list shows no collector, no time and nothing about the game, and an insult appears only 3 days after it was first shared (`INSULT_DELAY_MS`). If someone reports an insult they wrote, delete it for all players:

```
npx wrangler d1 execute toxicount --remote --command "DELETE FROM insults WHERE text_key = '<normalized text>'"
```

and add a matching word to `BLOCKED_INSULTS` if it should never come back.
