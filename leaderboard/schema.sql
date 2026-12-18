-- ToxiCount world leaderboard (Cloudflare D1). Numbers per game; chat texts only in `insults`,
-- with a separate consent, never names of other players.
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

-- Most original insults a player collected (separate consent "share my top insults").
-- The text is checked on the player's PC by Claude (no hate speech, names, links) and here
-- against a block list. Deleted with the player.
CREATE TABLE IF NOT EXISTS insults (
  player_id   TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
  text_key    TEXT NOT NULL,     -- normalized text, to group the same insult from several players
  text        TEXT NOT NULL,
  translation TEXT,              -- English, if the insult is in another language
  originality INTEGER NOT NULL,  -- 1 to 10, rated by Claude
  created_ms  INTEGER NOT NULL,
  PRIMARY KEY (player_id, text_key)
);

-- When a player first reported a secret badge, to show "found as #3 worldwide". Only the
-- badge id and the time of the report, deleted with the player.
CREATE TABLE IF NOT EXISTS finds (
  player_id TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
  badge     TEXT NOT NULL,       -- id of a secret badge, e.g. "uno-reverse"
  found_ms  INTEGER NOT NULL,    -- time of the first report to the server
  PRIMARY KEY (player_id, badge)
);
CREATE INDEX IF NOT EXISTS finds_badge ON finds(badge);

-- Rate limit: requests per hashed address and day.
CREATE TABLE IF NOT EXISTS limits (
  key   TEXT PRIMARY KEY,
  day   TEXT NOT NULL,
  count INTEGER NOT NULL
);
