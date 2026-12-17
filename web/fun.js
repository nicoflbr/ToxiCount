// Fun and secret badges and the level (computed in src/achievements.rs, sent with the data).
const FUN_RARITY = {
  common: ["Common", "#aab3c5", "#4a5160"],
  rare: ["Rare", "#5fb4ff", "#1f4f7a"],
  epic: ["Epic", "#b98cff", "#4f2f86"],
  legendary: ["Legendary", "#ffb347", "#8a4b0f"],
};
const funDef = (data, id) => (data.fun || []).find(d => d.id === id);
const funUnlocked = (data, id) => Object.prototype.hasOwnProperty.call(data.unlocked || {}, id);

// Medal with the emoji. state: "on", "locked" (grey), "secret" (question mark).
function funSvg(def, size, state = "on") {
  const [, light, dark] = state === "on" ? FUN_RARITY[def.rarity] : ["", "#3a3f4c", "#262a36"];
  const label = state === "secret" ? "SECRET" : FUN_RARITY[def.rarity][0].toUpperCase();
  const center = state === "secret"
    ? `<text x="100" y="124" text-anchor="middle" font-family="Segoe UI, sans-serif" style="font-size:76px;fill:#5d636d" font-weight="800">?</text>`
    : `<text x="100" y="122" text-anchor="middle" font-family="Segoe UI Emoji, Apple Color Emoji, sans-serif" style="font-size:68px;fill:#fff" ${state === "locked" ? 'opacity=".25" filter="url(#gray)"' : ""}>${def.icon}</text>`;
  return `<svg viewBox="0 0 200 240" width="${size}" height="${size * 1.2}" xmlns="http://www.w3.org/2000/svg">
    <defs><filter id="gray"><feColorMatrix type="saturate" values="0"/></filter></defs>
    <path d="M62 150 L36 236 L72 214 L92 240 L104 160Z" fill="${dark}"/><path d="M138 150 L164 236 L128 214 L108 240 L96 160Z" fill="${dark}"/>
    <polygon points="100,6 180,52 180,144 100,190 20,144 20,52" fill="${light}"/>
    <polygon points="100,18 170,58 170,138 100,178 30,138 30,58" fill="${dark}"/>
    <polygon points="100,28 161,63 161,133 100,168 39,133 39,63" fill="#14171f"/>
    ${center}
    <text x="100" y="156" text-anchor="middle" font-family="Segoe UI, sans-serif" font-weight="700" letter-spacing="2" style="font-size:12px;fill:${state === "on" ? light : "#5d636d"}">${label}</text>
  </svg>`;
}

// Fun badges first reached in this game.
const funInGame = (data, gameId) => (data.fun || []).filter(d => (data.unlocked || {})[d.id] === gameId);
