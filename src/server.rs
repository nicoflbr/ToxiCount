//! Statistikseite unter http://127.0.0.1:<port>/ (nur lokal erreichbar).

use crate::bild;
use crate::engine::Geteilt;
use crate::store;

const SEITE: &str = include_str!("../web/index.html");
const KARTE: &str = include_str!("../web/karte.html");

pub fn starten(port: u16, geteilt: Geteilt) {
    let server = match tiny_http::Server::http(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            crate::config::log(&format!("Cannot start statistics page (port {port}): {e}"));
            return;
        }
    };
    // Jede Anfrage im eigenen Thread: der Export ruft Edge auf, das wiederum die Karte hier lädt.
    for anfrage in server.incoming_requests() {
        let g = geteilt.clone();
        std::thread::spawn(move || bearbeiten(anfrage, &g, port));
    }
}

fn kopf(name: &str, wert: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), wert.as_bytes()).unwrap()
}

fn parameter<'a>(abfrage: &'a str, name: &str) -> Option<&'a str> {
    abfrage.split('&').find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

fn bearbeiten(anfrage: tiny_http::Request, geteilt: &Geteilt, port: u16) {
    let url = anfrage.url().to_string();
    let (pfad, abfrage) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let spiel = parameter(abfrage, "spiel").filter(|id| bild::gueltige_id(id)).map(str::to_string);

    if pfad == "/api/export" {
        let (q, name) = match &spiel {
            Some(id) => (format!("spiel={id}"), format!("toxicount_{id}.png")),
            None => ("gesamt=1".to_string(), "toxicount_all_games.png".to_string()),
        };
        let ziel = bild::ordner().join(&name);
        let antwort = match bild::erzeugen(port, &q, &ziel).and_then(|_| std::fs::read(&ziel).map_err(|e| e.to_string())) {
            Ok(bytes) => tiny_http::Response::from_data(bytes)
                .with_header(kopf("Content-Type", "image/png"))
                .with_header(kopf("Content-Disposition", &format!("attachment; filename=\"{name}\""))),
            Err(e) => {
                crate::config::log(&format!("PNG export failed: {e}"));
                tiny_http::Response::from_data(format!("Export failed: {e}").into_bytes())
                    .with_status_code(500)
                    .with_header(kopf("Content-Type", "text/plain; charset=utf-8"))
            }
        };
        let _ = anfrage.respond(antwort.with_header(kopf("Cache-Control", "no-store")));
        return;
    }

    let (inhalt, typ, status) = match pfad {
        "/" => (SEITE.to_string(), "text/html; charset=utf-8", 200),
        "/api/daten" => (daten(geteilt, None), "application/json; charset=utf-8", 200),
        // Daten direkt einbetten, damit Edge beim Screenshot nicht auf Anfragen warten muss.
        "/karte" => {
            let json = daten(geteilt, spiel.as_deref()).replace('<', "\\u003c");
            (KARTE.replace("/*DATEN*/null", &json), "text/html; charset=utf-8", 200)
        }
        _ => ("not found".to_string(), "text/plain; charset=utf-8", 404),
    };
    let antwort = tiny_http::Response::from_string(inhalt)
        .with_status_code(status)
        .with_header(kopf("Content-Type", typ))
        .with_header(kopf("Cache-Control", "no-store"));
    let _ = anfrage.respond(antwort);
}

fn daten(geteilt: &Geteilt, auswahl: Option<&str>) -> String {
    let (laufend, aktuell, letztes) = {
        let z = geteilt.lock().unwrap();
        (z.aktuell.as_ref().map(|s| s.id.clone()), z.aktuell.clone(), z.letztes.clone())
    };
    let mut spiele = store::alle_spiele();
    // Spiele im Speicher sind aktueller als die Dateien (z. B. frische Bewertungen).
    for s in [letztes, aktuell].into_iter().flatten() {
        spiele.retain(|x| x.id != s.id);
        spiele.push(s);
    }
    spiele.sort_by_key(|s| s.start_ms);
    serde_json::json!({ "laufend": laufend, "spiele": spiele, "auswahl": auswahl }).to_string()
}

/// Pfad zu Microsoft Edge, falls installiert.
pub fn edge_pfad() -> Option<&'static str> {
    [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).is_file())
}

/// Öffnet die Statistikseite als eigenes Fenster (Edge-App-Modus), sonst im Standardbrowser.
pub fn oeffnen(port: u16) {
    let url = format!("http://127.0.0.1:{port}/");
    if let Some(edge) = edge_pfad() {
        if std::process::Command::new(edge).arg(format!("--app={url}")).spawn().is_ok() {
            return;
        }
    }
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", &url]).spawn();
}
