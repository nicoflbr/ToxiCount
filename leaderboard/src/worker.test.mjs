// Tests for the plausibility rules: node --test leaderboard/src
import { test } from "node:test";
import assert from "node:assert/strict";
import { blockedName, checkGame, skipReason, clampGame, cleanName } from "./worker.js";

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
