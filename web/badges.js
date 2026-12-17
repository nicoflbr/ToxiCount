// Badges (milestones): same tiers as src/badges.rs.
const BADGE_TIERS = [10, 20, 30, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000, 50000, 100000];
const BADGE_GAME_TIERS = [1, 5, 10, 25, 50, 100, 250, 500, 1000];
const BADGE_LANGUAGE_TIERS = [2, 3, 4, 5, 6, 8, 10, 15, 20, 30];
const BADGE_KINDS = [
  { kind: "insults", name: "Insults collected", short: "INSULTS", tiers: BADGE_TIERS, color: "#7ef84b", value: p => p.insults },
  { kind: "positive", name: "Positive messages", short: "POSITIVE", tiers: BADGE_TIERS, color: "#45d6e6", value: p => p.positive },
  { kind: "games", name: "Games tracked", short: "GAMES", tiers: BADGE_GAME_TIERS, color: "#d1ad36", value: p => p.games },
  { kind: "clean", name: "Clean games", short: "CLEAN", tiers: BADGE_GAME_TIERS, color: "#5fb4ff", value: p => p.clean },
  { kind: "languages", name: "Insult languages", short: "LANGUAGES", tiers: BADGE_LANGUAGE_TIERS, color: "#ff8a3d", value: p => p.languages },
];

// Language of an insult from another player (same rule as Message::insult_language in Rust).
function insultLanguage(m) {
  if (!m.toxic || m.own || m.rating === "ping") return null;
  if (m.lang) return m.lang;
  return m.translation ? null : "en";
}
const languageName = code => { try { return new Intl.DisplayNames(["en"], { type: "language" }).of(code) || code; } catch { return code; } };
const BADGE_RANKS = [["Bronze", "#cd7f32", "#6b3f17"], ["Silver", "#c9ced6", "#5d636d"], ["Gold", "#e6c160", "#7a5d1c"], ["Platinum", "#7fd6e0", "#2f6970"], ["Diamond", "#b98cff", "#4f2f86"]];

function badgeProgress(games) {
  const p = { insults: 0, positive: 0, games: 0, clean: 0, languages: 0, languageList: [] };
  const langs = new Set();
  for (const g of games) {
    for (const m of g.messages) { const l = insultLanguage(m); if (l) langs.add(l); }
    let tox = 0, pos = 0, pending = 0, rated = 0;
    for (const m of g.messages) { if (m.rating === "ping" || m.own) continue; if (m.toxic) tox++; if (m.rating === "positive") pos++; if (!m.rating) pending++; else rated++; }
    p.insults += tox; p.positive += pos;
    if (g.result === "cancelled") continue;
    p.games++;
    if (g.end_ms && tox === 0 && pending === 0 && rated > 0) p.clean++;
  }
  p.languageList = [...langs].sort().map(languageName);
  p.languages = langs.size;
  return p;
}
const badgeKind = kind => BADGE_KINDS.find(k => k.kind === kind);
function badgeRank(kind, tier) { const i = badgeKind(kind).tiers.indexOf(tier); return BADGE_RANKS[Math.min(4, Math.floor(Math.max(0, i) / 3))]; }
function badgeText(kind, n) {
  if (kind === "languages") return `Insults in ${n} languages`;
  const t = { insults: ["insult collected", "insults collected"], positive: ["positive message", "positive messages"], games: ["game tracked", "games tracked"], clean: ["clean game", "clean games"] }[kind];
  return `${n} ${n === 1 ? t[0] : t[1]}`;
}
const badgeNumber = n => n >= 1000 ? (n / 1000) + "K" : String(n);

// Game (chronological) in which the tier was reached.
function badgeUnlockedIn(games, kind, tier) {
  const k = badgeKind(kind), sofar = [];
  for (const g of games) { sofar.push(g); if (k.value(badgeProgress(sofar)) >= tier) return g; }
  return null;
}

// Badges unlocked in exactly this game.
function badgesInGame(games, id) {
  const i = games.findIndex(g => g.id === id);
  if (i < 0) return [];
  const before = badgeProgress(games.slice(0, i)), after = badgeProgress(games.slice(0, i + 1)), out = [];
  for (const k of BADGE_KINDS) for (const t of k.tiers) if (k.value(before) < t && k.value(after) >= t) out.push({ kind: k.kind, tier: t });
  return out;
}

// Medal as SVG. locked = grey.
function badgeSvg(kind, tier, size, locked = false) {
  const k = badgeKind(kind), [, light, dark] = locked ? ["", "#3a3f4c", "#262a36"] : badgeRank(kind, tier);
  const num = badgeNumber(tier), fs = num.length <= 2 ? 64 : num.length === 3 ? 54 : 44;
  return `<svg viewBox="0 0 200 240" width="${size}" height="${size * 1.2}" xmlns="http://www.w3.org/2000/svg">
    <path d="M62 150 L36 236 L72 214 L92 240 L104 160Z" fill="${dark}"/><path d="M138 150 L164 236 L128 214 L108 240 L96 160Z" fill="${dark}"/>
    <circle cx="100" cy="98" r="92" fill="${light}"/><circle cx="100" cy="98" r="80" fill="${dark}"/>
    <circle cx="100" cy="98" r="72" fill="#14171f"/><circle cx="100" cy="98" r="64" fill="none" stroke="${light}" stroke-width="2" stroke-dasharray="3 7"/>
    <text x="100" y="${98 + fs * 0.32}" text-anchor="middle" font-family="Segoe UI, sans-serif" font-weight="800" style="font-size:${fs}px;fill:${locked ? "#5d636d" : k.color}">${num}</text>
    <text x="100" y="146" text-anchor="middle" font-family="Segoe UI, sans-serif" font-weight="700" letter-spacing="${k.short.length > 8 ? 1.5 : 2}" style="font-size:${k.short.length > 8 ? 11 : 13}px;fill:${locked ? "#5d636d" : light}">${k.short}</text>
  </svg>`;
}
