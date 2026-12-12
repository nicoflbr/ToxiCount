//! Statistikseite unter http://127.0.0.1:<port>/ (nur lokal erreichbar).

use crate::bild;
use crate::engine::Geteilt;

const SEITE: &str = include_str!("../web/index.html");
const KARTE: &str = include_str!("../web/karte.html");
const BADGES_JS: &str = include_str!("../web/badges.js");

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
    // Nur Anfragen an die eigene Adresse beantworten (Schutz vor DNS-Rebinding fremder Webseiten).
    let host = anfrage.headers().iter().find(|h| h.field.equiv("Host")).map(|h| h.value.as_str().to_ascii_lowercase());
    let erlaubt = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.map(|h| erlaubt.contains(&h)).unwrap_or(false) {
        let _ = anfrage.respond(tiny_http::Response::from_string("forbidden").with_status_code(403));
        return;
    }
    let url = anfrage.url().to_string();
    let (pfad, abfrage) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let spiel = parameter(abfrage, "spiel").filter(|id| bild::gueltige_id(id)).map(str::to_string);
    let badge = parameter(abfrage, "badge").filter(|k| crate::meilenstein::gueltige_kennung(k)).map(str::to_string);

    if pfad == "/api/export" {
        let (q, name, ordner) = match (&spiel, &badge) {
            (_, Some(k)) => (format!("badge={k}"), format!("toxicount_badge_{k}.png"), bild::ordner().join("badges")),
            (Some(id), _) => (format!("spiel={id}"), format!("toxicount_{id}.png"), bild::ordner()),
            _ => ("gesamt=1".to_string(), "toxicount_all_games.png".to_string(), bild::ordner()),
        };
        let _ = std::fs::create_dir_all(&ordner);
        let ziel = ordner.join(&name);
        let relativ = if badge.is_some() { format!("badges/{name}") } else { name.clone() };
        let antwort = match bild::erzeugen(port, &q, &ziel).and_then(|_| std::fs::read(&ziel).map_err(|e| e.to_string())) {
            Ok(bytes) => tiny_http::Response::from_data(bytes)
                .with_header(kopf("Content-Type", "image/png"))
                .with_header(kopf("X-Datei", &relativ))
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

    // QR-Code fürs Handy: zu einer Datei oder (ohne datei) zur Galerie.
    if pfad == "/api/qr" {
        let datei = parameter(abfrage, "datei").unwrap_or("").replace("%2F", "/").replace("%2f", "/");
        let (inhalt, typ, status) = match crate::handy::url(&datei).and_then(|u| crate::handy::qr_svg(&u).map(|s| (u, s))) {
            Ok((url, svg)) => (serde_json::json!({ "url": url, "svg": svg }).to_string(), "application/json; charset=utf-8", 200),
            Err(e) => (format!("Phone sharing not available: {e}"), "text/plain; charset=utf-8", 503),
        };
        let _ = anfrage.respond(tiny_http::Response::from_string(inhalt).with_status_code(status).with_header(kopf("Content-Type", typ)));
        return;
    }

    let (inhalt, typ, status) = match pfad {
        "/" => (SEITE.to_string(), "text/html; charset=utf-8", 200),
        "/badges.js" => (BADGES_JS.to_string(), "text/javascript; charset=utf-8", 200),
        "/api/daten" => (daten(geteilt, None, None), "application/json; charset=utf-8", 200),
        // Daten direkt einbetten, damit Edge beim Screenshot nicht auf Anfragen warten muss.
        "/karte" => {
            let json = daten(geteilt, spiel.as_deref(), badge.as_deref()).replace('<', "\\u003c");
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

fn daten(geteilt: &Geteilt, auswahl: Option<&str>, badge: Option<&str>) -> String {
    let laufend = geteilt.lock().unwrap().aktuell.as_ref().map(|s| s.id.clone());
    let spiele = crate::engine::alle_spiele_aktuell(geteilt);
    serde_json::json!({ "laufend": laufend, "spiele": spiele, "auswahl": auswahl, "badge": badge }).to_string()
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
