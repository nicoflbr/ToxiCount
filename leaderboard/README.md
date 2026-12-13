# ToxiCount world leaderboard (server)

A Cloudflare Worker with a D1 database. Free plan is enough (100,000 requests per day).
It stores only numbers per game and the display names players chose; see `schema.sql`.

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
| `POST /api/leave` | `{id}` | Deletes the player and all their games. |
| `GET /api/leaderboard` | | Boards as JSON, cached 60 s. |

## Cheating and abuse
The ToxiCount code is open and chat counts cannot be proven, so the board works on trust with limits:
at most 150 of each count per game, toxic not above negative, win or loss only, at most 40 games per
player and day, at most 300 uploads per address and day (the address is stored only as a short hash
with the date). Names are unique, so nobody can post under an existing name.
