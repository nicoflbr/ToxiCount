// Badges (Meilensteine): gleiche Stufen wie src/meilenstein.rs.
const BADGE_STUFEN = [10, 20, 30, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000, 50000, 100000];
const BADGE_SPIEL_STUFEN = [1, 5, 10, 25, 50, 100, 250, 500, 1000];
const BADGE_ARTEN = [
  { art: "insults", name: "Insults collected", kurz: "INSULTS", stufen: BADGE_STUFEN, farbe: "#c13cff", wert: s => s.beleidigungen },
  { art: "positive", name: "Positive messages", kurz: "POSITIVE", stufen: BADGE_STUFEN, farbe: "#3fb37f", wert: s => s.positiv },
  { art: "games", name: "Games tracked", kurz: "GAMES", stufen: BADGE_SPIEL_STUFEN, farbe: "#c8aa6e", wert: s => s.spiele },
  { art: "clean", name: "Clean games", kurz: "CLEAN", stufen: BADGE_SPIEL_STUFEN, farbe: "#5fb4ff", wert: s => s.saubere },
];
const BADGE_TIERS = [["Bronze", "#cd7f32", "#6b3f17"], ["Silver", "#c9ced6", "#5d636d"], ["Gold", "#e6c160", "#7a5d1c"], ["Platinum", "#7fd6e0", "#2f6970"], ["Diamond", "#b98cff", "#4f2f86"]];

function badgeStand(spiele) {
  const st = { beleidigungen: 0, positiv: 0, spiele: 0, saubere: 0 };
  for (const s of spiele) {
    let tox = 0, pos = 0, offen = 0, bewertet = 0;
    for (const n of s.nachrichten) { if (n.toxisch) tox++; if (n.bewertung === "positiv") pos++; if (!n.bewertung) offen++; else bewertet++; }
    st.beleidigungen += tox; st.positiv += pos;
    if (s.ergebnis === "abgebrochen") continue;
    st.spiele++;
    if (s.ende_ms && tox === 0 && offen === 0 && bewertet > 0) st.saubere++;
  }
  return st;
}
const badgeArt = art => BADGE_ARTEN.find(a => a.art === art);
function badgeTier(art, stufe) { const i = badgeArt(art).stufen.indexOf(stufe); return BADGE_TIERS[Math.min(4, Math.floor(Math.max(0, i) / 3))]; }
function badgeText(art, n) {
  const t = { insults: ["insult collected", "insults collected"], positive: ["positive message", "positive messages"], games: ["game tracked", "games tracked"], clean: ["clean game", "clean games"] }[art];
  return `${n} ${n === 1 ? t[0] : t[1]}`;
}
const badgeZahl = n => n >= 1000 ? (n / 1000) + "K" : String(n);

// Spiel (chronologisch), in dem die Stufe erreicht wurde.
function badgeErreichtIn(spiele, art, stufe) {
  const a = badgeArt(art), bisher = [];
  for (const s of spiele) { bisher.push(s); if (a.wert(badgeStand(bisher)) >= stufe) return s; }
  return null;
}

// Badges, die genau in diesem Spiel erreicht wurden.
function badgesInSpiel(spiele, id) {
  const i = spiele.findIndex(s => s.id === id);
  if (i < 0) return [];
  const vorher = badgeStand(spiele.slice(0, i)), nachher = badgeStand(spiele.slice(0, i + 1)), aus = [];
  for (const a of BADGE_ARTEN) for (const x of a.stufen) if (a.wert(vorher) < x && a.wert(nachher) >= x) aus.push({ art: a.art, stufe: x });
  return aus;
}

// Medaille als SVG. gesperrt = grau.
function badgeSvg(art, stufe, groesse, gesperrt = false) {
  const a = badgeArt(art), [, hell, dunkel] = gesperrt ? ["", "#3a3f4c", "#262a36"] : badgeTier(art, stufe);
  const zahl = badgeZahl(stufe), fs = zahl.length <= 2 ? 64 : zahl.length === 3 ? 54 : 44;
  return `<svg viewBox="0 0 200 240" width="${groesse}" height="${groesse * 1.2}" xmlns="http://www.w3.org/2000/svg">
    <path d="M62 150 L36 236 L72 214 L92 240 L104 160Z" fill="${dunkel}"/><path d="M138 150 L164 236 L128 214 L108 240 L96 160Z" fill="${dunkel}"/>
    <circle cx="100" cy="98" r="92" fill="${hell}"/><circle cx="100" cy="98" r="80" fill="${dunkel}"/>
    <circle cx="100" cy="98" r="72" fill="#14171f"/><circle cx="100" cy="98" r="64" fill="none" stroke="${hell}" stroke-width="2" stroke-dasharray="3 7"/>
    <text x="100" y="${98 + fs * 0.32}" text-anchor="middle" font-family="Segoe UI, sans-serif" font-weight="800" font-size="${fs}" fill="${gesperrt ? "#5d636d" : a.farbe}">${zahl}</text>
    <text x="100" y="146" text-anchor="middle" font-family="Segoe UI, sans-serif" font-weight="700" font-size="13" letter-spacing="2" fill="${gesperrt ? "#5d636d" : hell}">${a.kurz}</text>
  </svg>`;
}
