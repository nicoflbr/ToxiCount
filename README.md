# LoL-Chat-Auswertung

Zählt positive, negative und toxische Chat-Nachrichten in League of Legends: live als Overlay im Spiel, als Auswertung nach jedem Spiel und als Gesamtstatistik über alle Spiele.

## Was es liest
- **Champ Select und Post-Game-Chat** über die lokale Schnittstelle des League-Clients (nur lesend, `lockfile` im Installationsordner).
- **In-Game-Chat** per Windows-Texterkennung (OCR) aus einem Bildschirmausschnitt. Kein Zugriff auf den Spielspeicher, daher kein Konflikt mit Vanguard. Nur im Randlos- oder Fenstermodus.
- Private Chats mit Freunden werden nicht gelesen.

## Bewertung
Gebündelt über die Claude Code CLI (Modell `haiku`, läuft über das Claude-Abo). Kategorien: positiv, negativ, neutral (Infos wie "drag 1 min"), dazu die Markierung toxisch.

Einmalig nötig, weil die CLI ohne interaktive Anmeldung laufen muss:
```powershell
& (Get-ChildItem "$env:APPDATA\Claude\claude-code\*\*\claude.exe" | Sort-Object LastWriteTime | Select-Object -Last 1) setup-token
```
Den ausgegebenen Token als Benutzer-Umgebungsvariable `CLAUDE_CODE_OAUTH_TOKEN` setzen und das Tool neu starten. Schlägt die Bewertung fehl, bleiben die Nachrichten offen und werden später nachbewertet.

## Bedienung
- `target\release\lol-chat.exe` starten. Das Overlay sitzt oben rechts, außerhalb des Spiels verschiebbar, im Spiel klickt man durch.
- Knopf **Statistik**: Seite `http://127.0.0.1:8770/` mit Gesamtzahlen, Verlauf, Vergleich Sieg/Niederlage, Liste aller Spiele, toxische Nachrichten je Spiel.
- Daten und Einstellungen: `Dokumente\LoL-Chat-Auswertung` (`config.json`, `spiele\*.json`, `log.txt`).

## Prüfmodi (Ergebnis in `pruefung.txt` im Datenordner)
| Aufruf | Prüft |
|---|---|
| `lol-chat.exe --client-test` | Verbindung zum League-Client |
| `lol-chat.exe --claude-test` | Bewertung über die Claude CLI |
| `lol-chat.exe --ocr-test` | Texterkennung im eingestellten Chat-Bereich, speichert `ocr_letztes.bmp` |
| `lol-chat.exe --ocr-test-voll` | Texterkennung auf dem ganzen Bildschirm |

## OCR einstellen
`ocr_bereich` in `config.json` (Anteile der Bildschirmgröße) auf den Chat-Kasten legen. `ocr_schwelle` (0 bis 255) wandelt helle Schrift in schwarz auf weiß, 0 schaltet das ab. `ocr_debug: true` schreibt laufend das letzte Bild und den erkannten Text in den Datenordner.

## Bauen
Rust (GNU-Toolchain) plus MinGW für `dlltool`:
```powershell
cargo build --release
cargo test
```
