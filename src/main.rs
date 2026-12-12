//! ToxiCount: zählt positive, negative und toxische Chat-Nachrichten in
//! League of Legends. Live-Overlay, Auswertung nach jedem Spiel, Gesamtstatistik.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bild;
mod claude;
mod config;
mod engine;
mod handy;
mod lcu;
mod meilenstein;
mod ocr;
mod server;
mod store;

use eframe::egui;
use engine::{Geteilt, Zustand};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn main() -> eframe::Result<()> {
    unsafe {
        // Echte Pixel für die Bildschirmaufnahme, auch bei 125 % / 150 % Skalierung.
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let cfg = config::laden();
    if std::env::args().nth(1).as_deref() == Some("--watch") {
        waechter(&cfg);
        return Ok(());
    }
    if let Some(modus) = std::env::args().nth(1) {
        pruefmodus(&modus, &cfg);
        return Ok(());
    }
    config::log("Started");

    let geteilt: Geteilt = Arc::new(Mutex::new(Zustand::default()));
    {
        let (c, g) = (cfg.clone(), geteilt.clone());
        std::thread::spawn(move || engine::client_schleife(c, g));
        let (c, g) = (cfg.clone(), geteilt.clone());
        std::thread::spawn(move || engine::ocr_schleife(c, g));
        let (c, g) = (cfg.clone(), geteilt.clone());
        std::thread::spawn(move || engine::bewertung_schleife(c, g));
        let (p, g) = (cfg.port, geteilt.clone());
        std::thread::spawn(move || server::starten(p, g));
        let (p, g) = (cfg.port, geteilt.clone());
        std::thread::spawn(move || engine::meilenstein_schleife(p, g));
        if cfg.handy_aktiv {
            let p = cfg.handy_port;
            std::thread::spawn(move || handy::starten(p));
        }
    }

    let (sw, _) = bildschirm();
    let x = if cfg.overlay_x < 0.0 { sw + cfg.overlay_x } else { cfg.overlay_x };
    let optionen = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ToxiCount")
            .with_inner_size([300.0, 120.0])
            .with_position([x, cfg.overlay_y])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false),
        ..Default::default()
    };
    eframe::run_native(
        "ToxiCount",
        optionen,
        Box::new(move |_cc| Ok(Box::new(Overlay { geteilt, port: cfg.port, durchklickbar: false }))),
    )
}

/// Prüfmodi für die Einrichtung. Ausgabe in `pruefung.txt` im Datenordner,
/// weil die Release-Version kein Konsolenfenster hat.
fn pruefmodus(modus: &str, cfg: &config::Config) {
    let mut aus = String::new();
    match modus {
        // Liest den eingestellten Chat-Bereich (oder mit --ocr-test-voll den ganzen Bildschirm).
        "--ocr-test" | "--ocr-test-full" => {
            let bereich = if modus == "--ocr-test-full" {
                config::Bereich { x: 0.0, y: 0.0, breite: 1.0, hoehe: 1.0 }
            } else {
                cfg.ocr_bereich.clone()
            };
            match ocr::Leser::neu(cfg) {
                Ok(l) => match l.mit_debug().lesen_roh(&bereich) {
                    Ok(zeilen) => {
                        aus += &format!("{} lines recognized (image: ocr_letztes.bmp)\n", zeilen.len());
                        for z in &zeilen {
                            aus += &format!("{:>5.0} {:>5.0} {:>3.0}  {}\n", z.x, z.y, z.h, z.text);
                        }
                        aus += "\nRecognized chat messages:\n";
                        for c in ocr::zeilen_lesen(&zeilen) {
                            aus += &format!("  [{}] {} : {}\n", c.zeitstempel, c.absender, c.text);
                        }
                    }
                    Err(e) => aus += &format!("Error: {e}\n"),
                },
                Err(e) => aus += &format!("Error: {e}\n"),
            }
        }
        // Spielt ocr_verlauf.txt durch die Erkennung und zeigt, welche Nachrichten gezählt würden.
        "--ocr-replay" => {
            let pfad = std::env::args().nth(2).map(std::path::PathBuf::from).unwrap_or_else(|| config::datenordner().join("ocr_verlauf.txt"));
            match std::fs::read_to_string(&pfad) {
                Err(e) => aus += &format!("Cannot read {}: {e}\n", pfad.display()),
                Ok(inhalt) => {
                    // Optional: Startstand aus einer Spieldatei (dritter Parameter).
                    let mut gespeichert: Vec<ocr::Zeile> = std::env::args()
                        .nth(3)
                        .and_then(|p| std::fs::read_to_string(p).ok())
                        .and_then(|s| serde_json::from_str::<store::Spiel>(&s).ok())
                        .map(|s| {
                            s.nachrichten
                                .into_iter()
                                .filter(|n| n.quelle == "ingame")
                                .map(|n| ocr::Zeile { zeitstempel: String::new(), absender: n.absender, text: n.text })
                                .collect()
                        })
                        .unwrap_or_default();
                    let start = gespeichert.len();
                    let mut kandidaten_vorher: Vec<ocr::Zeile> = Vec::new();
                    for block in inhalt.split("=== ").filter(|b| !b.trim().is_empty()) {
                        let mut zeilen = block.lines();
                        let zeit = zeilen.next().unwrap_or("").trim().to_string();
                        let roh: Vec<ocr::OcrZeile> = zeilen.filter_map(ocr::verlauf_zeile).collect();
                        let bild = ocr::zeilen_lesen(&roh);
                        if bild.is_empty() {
                            continue;
                        }
                        let abgleich = ocr::abgleichen(&gespeichert, &bild);
                        for (gi, text) in abgleich.besser {
                            aus += &format!("{zeit}  improved: {} -> {text}\n", gespeichert[gi].text);
                            gespeichert[gi].text = text;
                        }
                        let neue = ocr::bestaetigte(&kandidaten_vorher, &abgleich.neue);
                        kandidaten_vorher = abgleich.neue;
                        for n in neue {
                            aus += &format!("{zeit}  new: {} : {}\n", n.absender, n.text);
                            gespeichert.push(n);
                        }
                    }
                    aus += &format!("\n{} messages counted ({} from the starting state):\n", gespeichert.len(), start);
                    for n in &gespeichert[start..] {
                        aus += &format!("  {}\n", n.text);
                    }
                }
            }
        }
        // Autostart: kopiert das Programm in den Datenordner und trägt den Wächter
        // unter HKCU\...\Run ein. Der Wächter startet ToxiCount, sobald der League-Client läuft.
        "--install-autostart" => {
            let ziel_ordner = config::datenordner().join("programm");
            let _ = std::fs::create_dir_all(&ziel_ordner);
            let ziel = ziel_ordner.join("toxicount.exe");
            let quelle = std::env::current_exe().unwrap_or_default();
            if quelle != ziel {
                if let Err(e) = std::fs::copy(&quelle, &ziel) {
                    aus += &format!("Cannot copy program (is ToxiCount running from there?): {e}\n");
                }
            }
            let wert = format!("\"{}\" --watch", ziel.display());
            let ok = std::process::Command::new("reg")
                .args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "ToxiCount", "/t", "REG_SZ", "/d", &wert, "/f"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            aus += &format!("Autostart entry: {}\nProgram: {}\n", if ok { "ok" } else { "FAILED" }, ziel.display());
            if ok && std::process::Command::new(&ziel).arg("--watch").spawn().is_ok() {
                aus += "Watcher started.\n";
            }
        }
        "--remove-autostart" => {
            let ok = std::process::Command::new("reg")
                .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "ToxiCount", "/f"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            aus += &format!("Autostart entry removed: {}\n", if ok { "ok" } else { "not found" });
        }
        // Bewertet Beispielnachrichten über die Claude CLI.
        "--claude-test" => {
            let beispiele = ["gg wp, gut gespielt", "well that went really good", "ff15 jungle diff", "drag 1 min", "uninstall du hurensohn", "?", "nice gank!", "go [censored] yourself", "wow great job jungle, 0 ganks", "are you smurfing", "smurf kid ruining games", "du bist so ein spast", "putain de merde t'es nul"];
            let eingaben: Vec<claude::Eingabe> =
                beispiele.iter().map(|t| claude::Eingabe { quelle: "ingame".into(), text: t.to_string() }).collect();
            match claude::finden(&cfg.claude_pfad) {
                None => aus += "Claude CLI not found\n",
                Some(cli) => {
                    aus += &format!("CLI: {}\n", cli.display());
                    let start = std::time::Instant::now();
                    match claude::bewerten(&cli, &cfg.claude_modell, &eingaben) {
                        Ok(erg) => {
                            for (t, e) in beispiele.iter().zip(erg) {
                                aus += &format!("{t:35} => {e:?}\n");
                            }
                        }
                        Err(e) => aus += &format!("Error: {e}\n"),
                    }
                    aus += &format!("Duration: {:.1} s\n", start.elapsed().as_secs_f32());
                }
            }
        }
        // Prüft die Verbindung zum League-Client.
        "--client-test" => match lcu::league_ordner(&cfg.league_ordner) {
            None => aus += "League folder not found\n",
            Some(o) => {
                aus += &format!("League folder: {}\n", o.display());
                match lcu::Lcu::verbinden(&o) {
                    None => aus += "Client not running (no lockfile)\n",
                    Some(l) => {
                        aus += &format!("Phase: {:?}\n", l.phase());
                        aus += &format!("Own chat ID: {:?}\n", l.eigene_id());
                        let n = l.spiel_nachrichten(&l.eigene_id().unwrap_or_default());
                        aus += &format!("{} messages in champ select / post game chats\n", n.len());
                    }
                }
            }
        },
        _ => aus += "Unknown mode. Available: --ocr-test, --ocr-test-full, --ocr-replay, --claude-test, --client-test, --install-autostart, --remove-autostart, --watch\n",
    }
    print!("{aus}");
    let _ = std::fs::write(config::datenordner().join("pruefung.txt"), aus);
}

/// Bildschirmgröße in logischen Punkten (für die Overlay-Position).
fn bildschirm() -> (f32, f32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0;
    (w as f32 / dpi.max(1.0), h as f32 / dpi.max(1.0))
}

struct Overlay {
    geteilt: Geteilt,
    port: u16,
    /// Im Spiel gehen Mausklicks durch das Overlay hindurch ins Spiel.
    durchklickbar: bool,
}

const GRUEN: egui::Color32 = egui::Color32::from_rgb(63, 179, 127);
const ROT: egui::Color32 = egui::Color32::from_rgb(229, 83, 75);
const LILA: egui::Color32 = egui::Color32::from_rgb(193, 60, 255);
const GRAU: egui::Color32 = egui::Color32::from_rgb(150, 156, 172);
const GOLD: egui::Color32 = egui::Color32::from_rgb(200, 170, 110);

impl eframe::App for Overlay {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(Duration::from_millis(500));

        let (phase, verbunden, ocr_status, bew_status, aktuell, letztes, badge) = {
            let z = self.geteilt.lock().unwrap();
            (
                z.phase.clone(),
                z.client_verbunden,
                z.ocr_status.clone(),
                z.bewertung_status.clone(),
                z.aktuell.as_ref().map(|s| (s.zaehler(), letzte_toxische(s))),
                z.letztes.as_ref().map(|s| (s.zaehler(), s.ergebnis.clone())),
                z.meilenstein.as_ref().filter(|(_, t)| t.elapsed() < Duration::from_secs(15)).map(|(m, _)| m.clone()),
            )
        };
        let im_spiel = matches!(phase.as_str(), "GameStart" | "InProgress" | "Reconnect");
        if im_spiel != self.durchklickbar {
            self.durchklickbar = im_spiel;
            ctx.send_viewport_cmd(egui::ViewportCommand::MousePassthrough(im_spiel));
        }

        let rahmen = egui::Frame::new()
            .fill(egui::Color32::from_rgba_unmultiplied(12, 14, 20, if im_spiel { 170 } else { 225 }))
            .corner_radius(8.0)
            .inner_margin(10.0)
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(200, 170, 110, 90)));

        {
            let antwort = rahmen.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("ToxiCount").strong().color(GOLD));
                    let farbe = if verbunden { GRUEN } else { GRAU };
                    ui.label(egui::RichText::new("●").color(farbe));
                    ui.label(egui::RichText::new(engine::phase_text(&phase)).color(GRAU).small());
                });

                if let Some((z, toxisch)) = &aktuell {
                    zaehler_zeile(ui, z.positiv, z.negativ, z.toxisch, z.offen);
                    if let Some(t) = toxisch {
                        let kurz: String = t.chars().take(42).collect();
                        ui.label(egui::RichText::new(format!("Toxic: {kurz}")).color(LILA).small());
                    }
                } else if let Some((z, ergebnis)) = &letztes {
                    let e = match ergebnis.as_deref() {
                        Some("sieg") => "Last game: win",
                        Some("niederlage") => "Last game: loss",
                        Some("abgebrochen") => "Last game: cancelled",
                        _ => "Last game",
                    };
                    ui.label(egui::RichText::new(e).color(GRAU).small());
                    zaehler_zeile(ui, z.positiv, z.negativ, z.toxisch, z.offen);
                } else {
                    ui.label(egui::RichText::new("Waiting for the next game").color(GRAU).small());
                }

                if let Some(b) = &badge {
                    ui.label(egui::RichText::new(format!("Badge unlocked: {b}")).color(GOLD).strong());
                }

                let hinweis = if bew_status.contains("paused") || bew_status.contains("not found") {
                    Some((bew_status.as_str(), ROT))
                } else if ocr_status.contains("error") || ocr_status.contains("not available") {
                    Some((ocr_status.as_str(), ROT))
                } else if bew_status.starts_with("Rating ") {
                    Some((bew_status.as_str(), GRAU))
                } else {
                    None
                };
                if let Some((t, farbe)) = hinweis {
                    let kurz: String = t.chars().take(60).collect();
                    ui.label(egui::RichText::new(kurz).color(farbe).small());
                }

                if !im_spiel {
                    ui.horizontal(|ui| {
                        if ui.small_button("Statistics").clicked() {
                            server::oeffnen(self.port);
                        }
                        if ui.small_button("Images").clicked() {
                            bild::ordner_oeffnen();
                        }
                        if ui.small_button("Quit").clicked() {
                            if let Some(s) = &self.geteilt.lock().unwrap().aktuell {
                                s.speichern();
                            }
                            std::process::exit(0);
                        }
                    });
                }
            });

            // Außerhalb des Spiels lässt sich das Overlay mit der Maus verschieben.
            let flaeche = ui.interact(antwort.response.rect, ui.scope_id().with("ziehen"), egui::Sense::drag());
            if flaeche.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            let hoehe = antwort.response.rect.height() + 2.0;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(300.0, hoehe)));
        }
    }
}

fn zaehler_zeile(ui: &mut egui::Ui, pos: u32, neg: u32, tox: u32, offen: u32) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("+{pos}")).color(GRUEN).size(20.0).strong());
        ui.label(egui::RichText::new(format!("-{neg}")).color(ROT).size(20.0).strong());
        ui.label(egui::RichText::new(format!("Tox {tox}")).color(LILA).size(20.0).strong());
        if offen > 0 {
            ui.label(egui::RichText::new(format!("{offen} pending")).color(GRAU).small());
        }
    });
}

/// Wächter für den Autostart: läuft unsichtbar ab der Anmeldung und startet ToxiCount,
/// sobald der League-Client läuft (lockfile vorhanden) und ToxiCount noch nicht läuft.
fn waechter(cfg: &config::Config) {
    // Nur ein Wächter gleichzeitig: der zweite bekommt den Port nicht und beendet sich.
    let Ok(_sperre) = std::net::TcpListener::bind(("127.0.0.1", cfg.port + 1)) else { return };
    config::log("Watcher started");
    let exe = std::env::current_exe().unwrap_or_default();
    let adresse = std::net::SocketAddr::from(([127, 0, 0, 1], cfg.port));
    loop {
        std::thread::sleep(Duration::from_secs(5));
        // Ein lockfile allein reicht nicht (bleibt nach einem Absturz liegen): der Port darin muss antworten.
        let league = lcu::league_ordner(&cfg.league_ordner)
            .and_then(|o| std::fs::read_to_string(o.join("lockfile")).ok())
            .and_then(|s| s.split(':').nth(2).and_then(|p| p.trim().parse::<u16>().ok()))
            .map(|p| std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], p)), Duration::from_millis(500)).is_ok())
            .unwrap_or(false);
        if !league {
            continue;
        }
        if std::net::TcpStream::connect_timeout(&adresse, Duration::from_millis(500)).is_ok() {
            continue;
        }
        config::log("League client detected, starting ToxiCount");
        let _ = std::process::Command::new(&exe).env("TOXICOUNT_AUTO", "1").spawn();
        std::thread::sleep(Duration::from_secs(30));
    }
}

fn letzte_toxische(s: &store::Spiel) -> Option<String> {
    // Fremdsprachige Beleidigungen auf Englisch zeigen.
    s.nachrichten.iter().rev().find(|n| n.toxisch).map(|n| n.uebersetzung.clone().unwrap_or_else(|| n.text.clone()))
}
