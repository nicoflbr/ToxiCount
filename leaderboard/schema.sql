-- ToxiCount world leaderboard (Cloudflare D1). Only numbers, never chat texts or other players.
CREATE TABLE IF NOT EXISTS players (
  id         TEXT PRIMARY KEY,   -- random id kept secret on the player's PC, works as the key
  name       TEXT NOT NULL,      -- display name chosen by the player
  created_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS games (
  player_id TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
  game_key  TEXT NOT NULL,       -- id of the game on the player's PC (start time), unique per player
  game      TEXT NOT NULL,       -- adapter id, e.g. "lol"
  start_ms  INTEGER NOT NULL,
  positive  INTEGER NOT NULL,
  negative  INTEGER NOT NULL,
  toxic     INTEGER NOT NULL,
  result    TEXT NOT NULL,       -- "win" or "loss"
  clean     INTEGER NOT NULL,    -- 1: at least one message and nothing toxic
  PRIMARY KEY (player_id, game_key)
);
CREATE INDEX IF NOT EXISTS games_start ON games(start_ms);

-- Rate limit: requests per hashed address and day.
CREATE TABLE IF NOT EXISTS limits (
  key   TEXT PRIMARY KEY,
  day   TEXT NOT NULL,
  count INTEGER NOT NULL
);
