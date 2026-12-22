// ToxiCount world leaderboard: Cloudflare Worker with a D1 database (binding DB).
//
// Stores numbers per game (positive, negative, toxic, result) and, with a separate consent,
// the most original insults a player collected. Never names of other players. Players join
// with a display name and a random id that stays on their PC; the id is never shown.
// "Leave" deletes everything of the player.
//
// POST /api/join     {id, name}              join or rename
// POST /api/games    {id, games: [...]}      upload or update finished games (max 50)
// POST /api/insults  {id, insults: [...]}    share most original insults (max 3 new per day)
// POST /api/insults/clear {id}               stop sharing: delete the player's insults
// POST /api/finds    {id, badges: [...]}     record when the player found secret badges, get the rank
// POST /api/leave    {id}                    delete the player, their games, insults and finds
// GET  /api/leaderboard                      public boards (JSON)

// Secret badges of the client (src/achievements.rs). Only these are recorded.
export const SECRET_BADGES = ["nice", "leet", "over-9000", "uno-reverse", "caps-lock", "novelist", "broken-record", "groundhog-day",
  "fourth-wall", "clown-fiesta", "lobby-unanimous", "midnight", "unlucky", "festive-flame", "konami", "april-fools",
  "skill-issue", "uninstall", "touch-grass", "yo-mama", "riddler", "never-surrender",
  "dont-panic", "make-a-wish", "trick-or-treat", "valentine", "pi-day", "leap-day"];

/// Rank of one player per badge among all finders (earliest first; ties by id, so the order is
/// fixed) and how many players found it. Rows: {badge, player_id, found_ms} of current players.
export function rankFinds(rows, playerId) {
  const out = {};
  for (const badge of new Set(rows.filter(r => r.player_id === playerId).map(r => r.badge))) {
    const all = rows.filter(r => r.badge === badge).sort((a, b) => a.found_ms - b.found_ms || (a.player_id < b.player_id ? -1 : 1));
    out[badge] = { rank: all.findIndex(r => r.player_id === playerId) + 1, total: all.length };
  }
  return out;
}

const MIN_GAMES_FOR_SHARE = 20;
// Counts above these are cut down (not rejected, so a real outlier game does not block uploads).
const MAX_POSITIVE = 100, MAX_NEGATIVE = 100, MAX_TOXIC = 30;
const MAX_GAMES_PER_DAY = 20;            // per player and calendar day (UTC, by start time)
const MAX_AGE_MS = 3 * 86400000;         // games are taken only within 3 days of their start
const JOIN_GRACE_MS = 2 * 3600000;       // a game may have started up to 2 h before joining
const MIN_GAP_MS = 5 * 60000;            // two games of one player start at least 5 min apart
const MAX_POSTS_PER_DAY = 300;           // per address
const MAX_POSTS_PER_ID = 200;            // per player and day
const TOP = 10;
const TOP_INSULTS = 5;
const MAX_INSULTS_PER_DAY = 3;           // new insults per player and day (UTC)
// An insult shows up only this long after it was first shared, so it cannot be tied to a game
// that just ended.
export const INSULT_DELAY_MS = 3 * 24 * 3600 * 1000;

// Insults are insults, so swearing is fine; hate against groups and links are not. Claude
// checks every text on the player's PC first, this list is the last line on the server.
const BLOCKED_INSULTS = [
  "nigger", "nigga", "neger", "faggot", "fagot", "retard", "tranny", "kike", "chink", "gook", "spic", "paki",
  "schwuchtel", "kanake", "kanacke", "zigeuner", "judensau", "spast", "mongo", "missgeburt",
  "maricon", "sudaca", "pédé", "negro", "bougnoule",
  "hitler", "nazi", "holocaust", "gaskammer", "gas chamber", "jew", "jude", "juden", "mossad", "israel", "palestin", "allah", "muslim", "islam",
  "killyourself", "kill yourself", "kys", "hang yourself", "neck yourself", "suicide",
];

// Display names may not contain these (after lowercasing, removing separators and undoing
// common letter swaps like 0 for o). Also reserved names that could pass as official.
// Only words that rarely occur inside harmless names (no "kys" as in skyscraper, "puta" as in reputation).
const BLOCKED_NAMES = [
  "admin", "moderator", "toxicount", "riotgames",
  "nigger", "nigga", "neger", "faggot", "retard", "hitler", "nazi", "killyourself",
  "whore", "cunt", "fuck", "bitch", "slut", "pussy", "penis",
  "hurensohn", "fotze", "schlampe", "wichser", "spast", "missgeburt", "behindert", "schwuchtel", "kanake",
  "maricon", "putain", "salope", "connard", "pédé", "cazzo",
];
const LEET = { 0: "o", 1: "i", 3: "e", 4: "a", 5: "s", 7: "t", 8: "b", "@": "a", "$": "s", "!": "i", "|": "i" };
export function blockedName(name) {
  const plain = [...name.toLowerCase()].map(c => LEET[c] || c).join("").replace(/[\s_.\-]+/g, "");
  const squeezed = plain.replace(/(.)\1+/g, "$1"); // "fuuuck" -> "fuck"
  return BLOCKED_NAMES.some(w => plain.includes(w) || squeezed.includes(w));
}

// Normalized like the client groups insults: case, spaces and trailing punctuation do not matter.
export const insultKey = text => text.toLowerCase().replace(/\s+/g, " ").replace(/[\s.!?,]+$/, "").trim();

/// The cleaned insult, or the reason it is refused.
export function checkInsult(i) {
  if (!i || typeof i !== "object" || typeof i.text !== "string") return { error: "text missing" };
  const text = i.text.trim().replace(/\s+/g, " ");
  if ([...text].length < 3 || [...text].length > 120) return { error: "text: 3 to 120 characters" };
  if (!Number.isInteger(i.originality) || i.originality < 1 || i.originality > 10) return { error: "originality: 1 to 10" };
  let translation = null;
  if (i.translation != null) {
    if (typeof i.translation !== "string") return { error: "bad translation" };
    translation = i.translation.trim().replace(/\s+/g, " ").slice(0, 160) || null;
  }
  const all = `${text} ${translation || ""}`;
  if (/https?:|www\.|\.(com|net|org|de|gg|io|tv|ru)\b|@|discord/i.test(all)) return { error: "no links or contacts" };
  if (/\d{5,}/.test(all)) return { error: "no long numbers" };
  const plain = [...all.toLowerCase()].map(c => LEET[c] || c).join("");
  const squeeze = t => t.replace(/[\s_.\-]+/g, "").replace(/(.)\1+/g, "$1"); // "k i l l  u r" -> "kilur"
  const squeezed = squeeze(plain);
  const words = plain.replace(/[^\p{L}\p{N}]+/gu, " ");
  // Short words only as whole words (with plural s), so "kys" does not hit "skyscraper"; long ones anywhere.
  const blocked = BLOCKED_INSULTS.some(w => w.length <= 4
    ? new RegExp(`(^| )${w}s?( |$)`).test(words)
    : words.includes(w) || squeezed.includes(squeeze(w)));
  if (blocked) return { error: "not shown publicly" };
  return { text, translation, originality: i.originality, key: insultKey(text) };
}

// Fixed order for ties that says nothing about who shared an insult or when.
const mix = key => [...key].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0, 2166136261);

/// Top insults over all players: the average originality and how many players shared it.
/// Public output has no collector, no time and nothing about the game; an insult appears only
/// INSULT_DELAY_MS after it was first shared.
export function topInsults(rows, players, now) {
  const groups = new Map();
  for (const r of rows) {
    if (!players.has(r.player_id)) continue;
    const g = groups.get(r.text_key) || { key: r.text_key, text: r.text, translation: r.translation, sum: 0, players: 0, first: Infinity };
    g.sum += r.originality; g.players++;
    if (r.created_ms < g.first) { g.first = r.created_ms; g.text = r.text; g.translation = r.translation || g.translation; }
    groups.set(r.text_key, g);
  }
  return [...groups.values()]
    .filter(g => now - g.first >= INSULT_DELAY_MS)
    .map(g => ({ text: g.text, translation: g.translation || null, originality: Math.round(10 * g.sum / g.players) / 10, players: g.players, mix: mix(g.key) }))
    .sort((a, b) => b.originality - a.originality || b.players - a.players || a.mix - b.mix)
    .slice(0, TOP_INSULTS)
    .map(({ mix: _, ...x }) => x);
}

const json = (body, status = 200, extra = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json; charset=utf-8", ...extra } });
const fail = (message, status = 400) => json({ error: message }, status);

const validId = id => typeof id === "string" && /^[0-9a-f]{32}$/.test(id);
export function cleanName(name) {
  if (typeof name !== "string") return null;
  const n = name.trim().replace(/\s+/g, " ");
  return /^[\p{L}\p{N} _.-]{3,20}$/u.test(n) ? n : null;
}

/// Malformed games are an error for the whole upload (no real client sends them).
export function checkGame(g) {
  if (!g || typeof g !== "object") return "game missing";
  if (typeof g.key !== "string" || !/^\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d$/.test(g.key)) return "bad game key";
  if (typeof g.game !== "string" || !/^[a-z0-9]{1,10}$/.test(g.game)) return "bad game type";
  if (!Number.isInteger(g.start_ms)) return "bad start time";
  for (const k of ["positive", "negative", "toxic"]) {
    if (!Number.isInteger(g[k]) || g[k] < 0) return `bad ${k}`;
  }
  if (g.result !== "win" && g.result !== "loss") return "bad result";
  return null;
}

/// Well-formed games that are not plausible are skipped quietly (the client counts them as
/// done and does not send them again). Returns the reason, or null to keep the game.
export function skipReason(g, now, joinedMs) {
  if (g.start_ms > now + 3600000) return "start in the future";
  if (g.start_ms < now - MAX_AGE_MS) return "too old";
  if (g.start_ms < joinedMs - JOIN_GRACE_MS) return "before joining";
  // The key is the local start time; it may differ from start_ms only by the time zone.
  const [d, t] = g.key.split("_");
  const keyMs = Date.parse(`${d}T${t.replace(/-/g, ":")}Z`);
  if (!(Math.abs(keyMs - g.start_ms) <= 15 * 3600000)) return "key does not match start time";
  return null;
}

/// Counts cut down to the limits; toxic never above negative.
export function clampGame(g) {
  const negative = Math.min(g.negative, MAX_NEGATIVE);
  const toxic = Math.min(g.toxic, MAX_TOXIC, negative);
  return { ...g, positive: Math.min(g.positive, MAX_POSITIVE), negative, toxic, clean: g.clean && toxic === 0 };
}

const utcDay = ms => new Date(ms).toISOString().slice(0, 10);

/// Counts a request for `source` (address or player id) today; true when over `max`.
/// Only a short keyed hash (HMAC with the secret IP_PEPPER) of source and date is stored, so the
/// address cannot be recovered by trying all addresses.
async function limited(env, source, max) {
  const day = new Date().toISOString().slice(0, 10);
  const data = new TextEncoder().encode(source + day);
  const digest = env.IP_PEPPER
    ? await crypto.subtle.sign("HMAC", await crypto.subtle.importKey("raw", new TextEncoder().encode(env.IP_PEPPER),
        { name: "HMAC", hash: "SHA-256" }, false, ["sign"]), data)
    : await crypto.subtle.digest("SHA-256", data);
  const key = [...new Uint8Array(digest)].slice(0, 12).map(b => b.toString(16).padStart(2, "0")).join("");
  const row = await env.DB.prepare(
    "INSERT INTO limits (key, day, count) VALUES (?1, ?2, 1) ON CONFLICT(key) DO UPDATE SET count = count + 1 RETURNING count"
  ).bind(key, day).first();
  // Old counters are removed now and then.
  if (Math.random() < 0.01) await env.DB.prepare("DELETE FROM limits WHERE day < ?1").bind(day).run();
  return row.count > max;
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
  const insultRows = (await env.DB.prepare("SELECT player_id, text_key, text, translation, originality, created_ms FROM insults").all()).results;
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
    insults: topInsults(insultRows, names, now),
  };
}

async function handle(request, env) {
  const url = new URL(request.url);
  if (request.method === "GET" && url.pathname === "/api/leaderboard") {
    return json(await leaderboard(env), 200, { "Cache-Control": "public, max-age=60" });
  }
  if (request.method !== "POST") return fail("not found", 404);
  if (await limited(env, "ip:" + (request.headers.get("CF-Connecting-IP") || "local"), MAX_POSTS_PER_DAY)) {
    return fail("too many requests today", 429);
  }
  let body;
  try {
    body = await request.json();
  } catch {
    return fail("body must be JSON");
  }
  if (!validId(body.id)) return fail("bad id");
  if (await limited(env, "id:" + body.id, MAX_POSTS_PER_ID)) return fail("too many requests today", 429);
  const now = Date.now();

  if (url.pathname === "/api/join") {
    const name = cleanName(body.name);
    if (!name) return fail("name: 3 to 20 letters, digits, space, _ . -");
    if (blockedName(name)) return fail("please choose another name");
    const taken = await env.DB.prepare("SELECT id FROM players WHERE name = ?1 COLLATE NOCASE AND id != ?2").bind(name, body.id).first();
    if (taken) return fail("name already taken", 409);
    await env.DB.prepare("INSERT INTO players (id, name, created_ms) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET name = ?2")
      .bind(body.id, name, now).run();
    return json({ ok: true, name });
  }

  if (url.pathname === "/api/leave") {
    await env.DB.batch([
      env.DB.prepare("DELETE FROM games WHERE player_id = ?1").bind(body.id),
      env.DB.prepare("DELETE FROM insults WHERE player_id = ?1").bind(body.id),
      env.DB.prepare("DELETE FROM finds WHERE player_id = ?1").bind(body.id),
      env.DB.prepare("DELETE FROM players WHERE id = ?1").bind(body.id),
    ]);
    return json({ ok: true });
  }

  if (url.pathname === "/api/finds") {
    const player = await env.DB.prepare("SELECT id FROM players WHERE id = ?1").bind(body.id).first();
    if (!player) return fail("join first", 403);
    const badges = Array.isArray(body.badges) ? [...new Set(body.badges)] : [];
    if (badges.length > SECRET_BADGES.length || badges.some(b => !SECRET_BADGES.includes(b))) return fail("unknown badge");
    // The first report counts: later ones do not move the time.
    if (badges.length) {
      await env.DB.batch(badges.map(b => env.DB.prepare("INSERT OR IGNORE INTO finds (player_id, badge, found_ms) VALUES (?1, ?2, ?3)").bind(body.id, b, now)));
    }
    const rows = (await env.DB.prepare(
      "SELECT f.badge, f.player_id, f.found_ms FROM finds f JOIN players p ON p.id = f.player_id WHERE f.badge IN (SELECT badge FROM finds WHERE player_id = ?1)"
    ).bind(body.id).all()).results;
    return json({ ok: true, finds: rankFinds(rows, body.id) });
  }

  if (url.pathname === "/api/games") {
    const player = await env.DB.prepare("SELECT id, created_ms FROM players WHERE id = ?1").bind(body.id).first();
    if (!player) return fail("join first", 403);
    const games = Array.isArray(body.games) ? body.games : [];
    if (!games.length || games.length > 50) return fail("send 1 to 50 games");
    for (const g of games) {
      const error = checkGame(g);
      if (error) return fail(`${g && g.key}: ${error}`);
    }
    // The player's games around the uploaded ones: for the per-day limit and the time gap.
    const from = Math.min(...games.map(g => g.start_ms)) - 86400000;
    const known = (await env.DB.prepare("SELECT game_key, start_ms FROM games WHERE player_id = ?1 AND start_ms >= ?2")
      .bind(body.id, from).all()).results;
    const keep = [], skipped = [];
    for (const g of games.sort((a, b) => a.start_ms - b.start_ms)) {
      let reason = skipReason(g, now, player.created_ms);
      const others = known.filter(k => k.game_key !== g.key);
      if (!reason && others.some(k => Math.abs(k.start_ms - g.start_ms) < MIN_GAP_MS)) reason = "too close to another game";
      if (!reason && others.filter(k => utcDay(k.start_ms) === utcDay(g.start_ms)).length >= MAX_GAMES_PER_DAY) reason = "too many games that day";
      if (reason) {
        skipped.push({ key: g.key, reason });
        continue;
      }
      keep.push(clampGame(g));
      if (!known.some(k => k.game_key === g.key)) known.push({ game_key: g.key, start_ms: g.start_ms });
    }
    if (keep.length) {
      await env.DB.batch(keep.map(g => env.DB.prepare(
        `INSERT INTO games (player_id, game_key, game, start_ms, positive, negative, toxic, result, clean)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(player_id, game_key) DO UPDATE SET positive = ?5, negative = ?6, toxic = ?7, result = ?8, clean = ?9`
      ).bind(body.id, g.key, g.game, g.start_ms, g.positive, g.negative, g.toxic, g.result, g.clean ? 1 : 0)));
    }
    return json({ ok: true, stored: keep.length, skipped });
  }

  if (url.pathname === "/api/insults/clear") {
    await env.DB.prepare("DELETE FROM insults WHERE player_id = ?1").bind(body.id).run();
    return json({ ok: true });
  }

  if (url.pathname === "/api/insults") {
    const player = await env.DB.prepare("SELECT id FROM players WHERE id = ?1").bind(body.id).first();
    if (!player) return fail("join first", 403);
    const list = Array.isArray(body.insults) ? body.insults : [];
    if (!list.length || list.length > MAX_INSULTS_PER_DAY) return fail(`send 1 to ${MAX_INSULTS_PER_DAY} insults`);
    const today = Date.parse(utcDay(now));
    const sent = (await env.DB.prepare("SELECT COUNT(*) AS n FROM insults WHERE player_id = ?1 AND created_ms >= ?2").bind(body.id, today).first()).n;
    const results = [];
    let room = MAX_INSULTS_PER_DAY - sent;
    const stmts = [];
    for (const i of list) {
      const c = checkInsult(i);
      if (c.error) { results.push({ ok: false, reason: c.error }); continue; }
      if (room <= 0) { results.push({ ok: false, reason: "too many today" }); continue; }
      room--;
      results.push({ ok: true });
      stmts.push(env.DB.prepare(
        `INSERT INTO insults (player_id, text_key, text, translation, originality, created_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(player_id, text_key) DO UPDATE SET originality = ?5, translation = ?4`
      ).bind(body.id, c.key, c.text, c.translation, c.originality, now));
    }
    if (stmts.length) await env.DB.batch(stmts);
    return json({ ok: true, results });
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
