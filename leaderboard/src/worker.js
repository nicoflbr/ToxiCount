// ToxiCount world leaderboard: Cloudflare Worker with a D1 database (binding DB).
//
// Stores only numbers per game (positive, negative, toxic, result), never chat texts or
// names of other players. Players join with a display name and a random id that stays on
// their PC; the id is never shown. "Leave" deletes everything of the player.
//
// POST /api/join   {id, name}              join or rename
// POST /api/games  {id, games: [...]}      upload or update finished games (max 50)
// POST /api/leave  {id}                    delete the player and all their games
// GET  /api/leaderboard                    public boards (JSON)

const MIN_GAMES_FOR_SHARE = 20;
const MAX_COUNT = 150;          // more messages of one kind in one game is not plausible
const MAX_GAMES_PER_DAY = 40;   // per player and calendar day (UTC)
const MAX_POSTS_PER_DAY = 300;  // per address
const TOP = 10;

const json = (body, status = 200, extra = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json; charset=utf-8", ...extra } });
const fail = (message, status = 400) => json({ error: message }, status);

const validId = id => typeof id === "string" && /^[0-9a-f]{32}$/.test(id);
export function cleanName(name) {
  if (typeof name !== "string") return null;
  const n = name.trim().replace(/\s+/g, " ");
  return /^[\p{L}\p{N} _.-]{3,20}$/u.test(n) ? n : null;
}

export function checkGame(g, now) {
  if (!g || typeof g !== "object") return "game missing";
  if (typeof g.key !== "string" || !/^\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d$/.test(g.key)) return "bad game key";
  if (typeof g.game !== "string" || !/^[a-z0-9]{1,10}$/.test(g.game)) return "bad game type";
  if (!Number.isInteger(g.start_ms) || g.start_ms < Date.UTC(2026, 0, 1) || g.start_ms > now + 86400000) return "bad start time";
  for (const k of ["positive", "negative", "toxic"]) {
    if (!Number.isInteger(g[k]) || g[k] < 0 || g[k] > MAX_COUNT) return `bad ${k}`;
  }
  if (g.toxic > g.negative) return "more toxic than negative";
  if (g.result !== "win" && g.result !== "loss") return "bad result";
  return null;
}

async function limited(env, request) {
  const day = new Date().toISOString().slice(0, 10);
  const ip = request.headers.get("CF-Connecting-IP") || "local";
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(ip + day));
  const key = [...new Uint8Array(digest)].slice(0, 12).map(b => b.toString(16).padStart(2, "0")).join("");
  const row = await env.DB.prepare(
    "INSERT INTO limits (key, day, count) VALUES (?1, ?2, 1) ON CONFLICT(key) DO UPDATE SET count = count + 1 RETURNING count"
  ).bind(key, day).first();
  // Old counters are removed now and then.
  if (Math.random() < 0.01) await env.DB.prepare("DELETE FROM limits WHERE day < ?1").bind(day).run();
  return row.count > MAX_POSTS_PER_DAY;
}

// Longest run of clean games in a row per player (games in time order).
export function streaks(rows) {
  const best = new Map(), run = new Map();
  for (const r of rows) {
    const n = r.clean ? (run.get(r.player_id) || 0) + 1 : 0;
    run.set(r.player_id, n);
    best.set(r.player_id, Math.max(best.get(r.player_id) || 0, n));
  }
  return best;
}

function mondayUtc(now) {
  const d = new Date(now);
  const day = (d.getUTCDay() + 6) % 7;
  return Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate() - day);
}

async function leaderboard(env) {
  const now = Date.now();
  const names = new Map((await env.DB.prepare("SELECT id, name FROM players").all()).results.map(p => [p.id, p.name]));
  const rows = (await env.DB.prepare("SELECT player_id, positive, negative, toxic, clean, start_ms FROM games ORDER BY start_ms").all()).results;
  const per = new Map();
  const week = mondayUtc(now);
  for (const r of rows) {
    const p = per.get(r.player_id) || { games: 0, positive: 0, negative: 0, toxic: 0, weekPositive: 0 };
    p.games++; p.positive += r.positive; p.negative += r.negative; p.toxic += r.toxic;
    if (r.start_ms >= week) p.weekPositive += r.positive;
    per.set(r.player_id, p);
  }
  const best = streaks(rows);
  const board = (id, title, unit, value, filter = () => true) => ({
    id, title, unit,
    rows: [...per.entries()]
      .filter(([pid, p]) => names.has(pid) && filter(p))
      .map(([pid, p]) => ({ name: names.get(pid), value: value(pid, p), games: p.games }))
      .filter(r => r.value > 0)
      .sort((a, b) => b.value - a.value || b.games - a.games)
      .slice(0, TOP),
  });
  return {
    updated_ms: now,
    players: names.size,
    games: rows.length,
    boards: [
      board("insults", "Most insults collected", "insults", (_, p) => p.toxic),
      board("positive_share", `Highest positive share (from ${MIN_GAMES_FOR_SHARE} games)`, "%",
        (_, p) => p.positive + p.negative ? Math.round(1000 * p.positive / (p.positive + p.negative)) / 10 : 0,
        p => p.games >= MIN_GAMES_FOR_SHARE),
      board("clean_streak", "Longest streak of clean games", "games", pid => best.get(pid) || 0),
      board("week_positive", "This week: most positive messages", "positive", (_, p) => p.weekPositive),
    ],
  };
}

async function handle(request, env) {
  const url = new URL(request.url);
  if (request.method === "GET" && url.pathname === "/api/leaderboard") {
    return json(await leaderboard(env), 200, { "Cache-Control": "public, max-age=60" });
  }
  if (request.method !== "POST") return fail("not found", 404);
  if (await limited(env, request)) return fail("too many requests today", 429);
  let body;
  try {
    body = await request.json();
  } catch {
    return fail("body must be JSON");
  }
  if (!validId(body.id)) return fail("bad id");
  const now = Date.now();

  if (url.pathname === "/api/join") {
    const name = cleanName(body.name);
    if (!name) return fail("name: 3 to 20 letters, digits, space, _ . -");
    const taken = await env.DB.prepare("SELECT id FROM players WHERE name = ?1 COLLATE NOCASE AND id != ?2").bind(name, body.id).first();
    if (taken) return fail("name already taken", 409);
    await env.DB.prepare("INSERT INTO players (id, name, created_ms) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET name = ?2")
      .bind(body.id, name, now).run();
    return json({ ok: true, name });
  }

  if (url.pathname === "/api/leave") {
    await env.DB.batch([
      env.DB.prepare("DELETE FROM games WHERE player_id = ?1").bind(body.id),
      env.DB.prepare("DELETE FROM players WHERE id = ?1").bind(body.id),
    ]);
    return json({ ok: true });
  }

  if (url.pathname === "/api/games") {
    const player = await env.DB.prepare("SELECT id FROM players WHERE id = ?1").bind(body.id).first();
    if (!player) return fail("join first", 403);
    const games = Array.isArray(body.games) ? body.games : [];
    if (!games.length || games.length > 50) return fail("send 1 to 50 games");
    for (const g of games) {
      const error = checkGame(g, now);
      if (error) return fail(`${g && g.key}: ${error}`);
    }
    // Plausibility: not more games per day than a human can play.
    const days = new Map();
    for (const g of games) days.set(g.key.slice(0, 10), (days.get(g.key.slice(0, 10)) || 0) + 1);
    for (const [day, n] of days) {
      const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM games WHERE player_id = ?1 AND game_key LIKE ?2 AND game_key NOT IN (SELECT value FROM json_each(?3))")
        .bind(body.id, day + "%", JSON.stringify(games.map(g => g.key))).first();
      if (row.n + n > MAX_GAMES_PER_DAY) return fail(`too many games on ${day}`);
    }
    await env.DB.batch(games.map(g => env.DB.prepare(
      `INSERT INTO games (player_id, game_key, game, start_ms, positive, negative, toxic, result, clean)
       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
       ON CONFLICT(player_id, game_key) DO UPDATE SET positive = ?5, negative = ?6, toxic = ?7, result = ?8, clean = ?9`
    ).bind(body.id, g.key, g.game, g.start_ms, g.positive, g.negative, g.toxic, g.result, g.clean && g.toxic === 0 ? 1 : 0)));
    return json({ ok: true, stored: games.length });
  }
  return fail("not found", 404);
}

export default {
  async fetch(request, env) {
    try {
      return await handle(request, env);
    } catch (e) {
      return fail("server error", 500);
    }
  },
};
