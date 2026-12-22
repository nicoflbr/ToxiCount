// Tests for the plausibility rules: node --test leaderboard/src
import { test } from "node:test";
import assert from "node:assert/strict";
import { blockedName, checkGame, skipReason, clampGame, cleanName, checkInsult, topInsults, insultKey, INSULT_DELAY_MS, rankFinds, SECRET_BADGES } from "./worker.js";

const now = Date.UTC(2026, 11, 14, 12, 0, 0);
const keyOf = ms => new Date(ms).toISOString().slice(0, 19).replace("T", "_").replace(/:/g, "-");
const game = (startMs, extra = {}) => ({
  key: keyOf(startMs), game: "lol", start_ms: startMs, positive: 5, negative: 4, toxic: 1, result: "win", clean: false, ...extra,
});

test("names", () => {
  assert.equal(cleanName("  Shac  Iowns "), "Shac Iowns");
  for (const n of ["SupportMain", "Krümelmonster", "Nordlys", "ShacIowns", "baguette", "Skyscraper", "Reputation", "Pedersen"]) {
    assert.equal(blockedName(n), false, n);
  }
  for (const n of ["admin", "Hurens0hn", "f.u.u.c.k", "N1gg3r", "kill your self", "ToxiCount Team"]) assert.equal(blockedName(n), true, n);
});

test("malformed games are errors", () => {
  assert.equal(checkGame(game(now)), null);
  assert.equal(checkGame(game(now, { key: "x" })), "bad game key");
  assert.equal(checkGame(game(now, { positive: -1 })), "bad positive");
  assert.equal(checkGame(game(now, { result: "cancelled" })), "bad result");
});

test("implausible games are skipped", () => {
  const joined = now - 86400000;
  assert.equal(skipReason(game(now - 3600000), now, joined), null);
  assert.equal(skipReason(game(now - 4 * 86400000), now, 0), "too old");
  assert.equal(skipReason(game(now + 2 * 3600000), now, joined), "start in the future");
  assert.equal(skipReason(game(joined - 3 * 3600000), now, joined), "before joining");
  assert.equal(skipReason(game(joined - 3600000), now, joined), null, "started shortly before joining");
  // Local key one hour ahead of UTC (Germany) is fine, a key from another day is not.
  assert.equal(skipReason(game(now - 3600000, { key: keyOf(now) }), now, joined), null);
  assert.equal(skipReason(game(now - 3600000, { key: keyOf(now - 86400000) }), now, joined), "key does not match start time");
});

test("counts are cut down, not rejected", () => {
  const g = clampGame(game(now, { positive: 500, negative: 20, toxic: 90, clean: true }));
  assert.deepEqual([g.positive, g.negative, g.toxic, g.clean], [100, 20, 20, false]);
  const c = clampGame(game(now, { toxic: 0, clean: true }));
  assert.equal(c.clean, true);
});

test("insults: swearing is fine, hate, links and harm are not", () => {
  const ok = text => !checkInsult({ text, originality: 5 }).error;
  for (const t of ["even ur bs is bronze", "your map awareness is a loading screen", "go fuck yourself", "du hurensohn", "Pakistan main?"]) assert.equal(ok(t), true, t);
  for (const t of ["kys", "Kill your self noob", "go back to israel", "n1gg3r", "add me on discord", "visit www.x.com", "call 0151234567", "nazis everywhere", "hi"]) assert.equal(ok(t), false, t);
  assert.equal(checkInsult({ text: "x".repeat(121), originality: 5 }).error, "text: 3 to 120 characters");
  assert.equal(checkInsult({ text: "noob team", originality: 11 }).error, "originality: 1 to 10");
  assert.equal(checkInsult({ text: "du idiot", translation: "visit discord", originality: 2 }).error, "no links or contacts");
  assert.deepEqual(checkInsult({ text: "  Noob   team!! ", originality: 3 }), { text: "Noob team!!", translation: null, originality: 3, key: "noob team" });
  assert.equal(insultKey("Bronzie. "), "bronzie");
});

test("top insults: average, no collector or time, only after the delay, only players still there", () => {
  const names = new Map([["a", "Alice"], ["b", "Bob"]]);
  const day = 24 * 3600 * 1000, now = 10 * day;
  const rows = [
    { player_id: "b", text_key: "x", text: "X!", translation: null, originality: 8, created_ms: now - 1 },
    { player_id: "a", text_key: "x", text: "x", translation: null, originality: 6, created_ms: now - 4 * day },
    { player_id: "a", text_key: "y", text: "y", translation: "why", originality: 9, created_ms: now - 5 * day },
    { player_id: "a", text_key: "new", text: "new", translation: null, originality: 10, created_ms: now - 1 },
    { player_id: "gone", text_key: "z", text: "z", translation: null, originality: 10, created_ms: 0 },
  ];
  const top = topInsults(rows, names, now);
  assert.deepEqual(top.map(t => [t.text, t.originality, t.players]), [["y", 9, 1], ["x", 7, 2]]);
  assert.deepEqual(Object.keys(top[0]).sort(), ["originality", "players", "text", "translation"]);
  assert.equal(topInsults(rows, names, now - 4 * day + INSULT_DELAY_MS - 1).length, 1);
});

test("secret finds", () => {
  const rows = [
    { badge: "nice", player_id: "b", found_ms: 5 }, { badge: "nice", player_id: "a", found_ms: 5 },
    { badge: "nice", player_id: "c", found_ms: 1 }, { badge: "konami", player_id: "a", found_ms: 9 },
  ];
  assert.deepEqual(rankFinds(rows, "a"), { nice: { rank: 2, total: 3 }, konami: { rank: 1, total: 1 } });
  assert.deepEqual(rankFinds(rows, "b"), { nice: { rank: 3, total: 3 } });
  assert.deepEqual(rankFinds(rows, "x"), {});
  assert.equal(new Set(SECRET_BADGES).size, 28);
});