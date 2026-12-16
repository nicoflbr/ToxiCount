// Top insults, shared by the statistics page and the story cards.
// Identical insults are grouped: case, spaces and trailing punctuation do not matter.
// `taunts`: also negative messages that are not toxic but a jab with an originality score
// (only the originality list; the frequency list counts toxic messages only).

function insultGroups(games, taunts = false) {
  const groups = new Map();
  for (const g of games) for (const m of g.messages) {
    // Messages the game hid (zero-tolerance) count as toxic, but have no text for these lists.
    if (m.own || m.rating === "ping" || m.text.startsWith("[message hidden by the game")) continue;
    if (!m.toxic && !(taunts && m.rating === "negative" && m.originality)) continue;
    const key = m.text.toLowerCase().replace(/\s+/g, " ").replace(/[\s.!?,]+$/, "").trim();
    if (!key) continue;
    const e = groups.get(key) || { text: m.text.trim(), translation: m.translation, count: 0, games: new Set(), last: 0, claude: [], local: [] };
    e.count++; e.games.add(g.id); e.last = Math.max(e.last, m.time_ms);
    if (!e.translation && m.translation) e.translation = m.translation;
    if (m.originality) (m.originality_local ? e.local : e.claude).push(m.originality);
    groups.set(key, e);
  }
  // Originality: the average, from Claude when there is a Claude rating, otherwise from the local model.
  for (const e of groups.values()) {
    const scores = e.claude.length ? e.claude : e.local;
    e.originality = scores.length ? Math.round(10 * scores.reduce((a, b) => a + b, 0) / scores.length) / 10 : null;
    e.originalityLocal = !e.claude.length && e.local.length > 0;
  }
  return [...groups.values()];
}

function mostFrequentInsults(games, max) {
  return insultGroups(games).sort((a, b) => b.count - a.count || b.last - a.last).slice(0, max);
}

// Insults and taunts with an originality rating (0 = no insult, e.g. sabotage, left out); ties: more often, then more recent.
function mostOriginalInsults(games, max) {
  return insultGroups(games, true).filter(e => e.originality)
    .sort((a, b) => b.originality - a.originality || b.count - a.count || b.last - a.last).slice(0, max);
}

// "7.5/10", with a hint when only the local model rated it.
function originalityText(e) {
  const v = Number.isInteger(e.originality) ? e.originality : e.originality.toFixed(1);
  return `${v}/10${e.originalityLocal ? "*" : ""}`;
}
