//! Statistikseite unter http://127.0.0.1:<port>/ (nur lokal erreichbar).

use crate::engine::Geteilt;
use crate::store;

const SEITE: &str = include_str!("../web/index.html");

pub fn starten(port: u16, geteilt: Geteilt) {
    let server = match tiny_http::Server::http(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            crate::config::log(&format!("Statistikseite nicht startbar (Port {port}): {e}"));
            return;
        }
    };
    for anfrage in server.incoming_requests() {
        let url = anfrage.url().split('?').next().unwrap_or("/").to_string();
        let (inhalt, typ, status) = match url.as_str() {
            "/" => (SEITE.to_string(), "text/html; charset=utf-8", 200),
            "/api/daten" => (daten(&geteilt), "application/json; charset=utf-8", 200),
            _ => ("nicht gefunden".to_string(), "text/plain; charset=utf-8", 404),
        };
        let antwort = tiny_http::Response::from_string(inhalt)
            .with_status_code(status)
            .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], typ.as_bytes()).unwrap())
            .with_header(tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"no-store"[..]).unwrap());
        let _ = anfrage.respond(antwort);
    }
}

fn daten(geteilt: &Geteilt) -> String {
    let (laufend, aktuell) = {
        let z = geteilt.lock().unwrap();
        (z.aktuell.as_ref().map(|s| s.id.clone()), z.aktuell.clone())
    };
    let mut spiele = store::alle_spiele();
    // Laufendes Spiel aus dem Speicher nehmen (aktueller als die Datei).
    if let Some(a) = aktuell {
        spiele.retain(|s| s.id != a.id);
        spiele.push(a);
    }
    serde_json::json!({ "laufend": laufend, "spiele": spiele }).to_string()
}

/// Öffnet die Statistikseite als eigenes Fenster (Edge-App-Modus), sonst im Standardbrowser.
pub fn oeffnen(port: u16) {
    let url = format!("http://127.0.0.1:{port}/");
    let edge = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    for pfad in edge {
        if std::path::Path::new(pfad).is_file()
            && std::process::Command::new(pfad).arg(format!("--app={url}")).spawn().is_ok()
        {
            return;
        }
    }
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", &url]).spawn();
}
