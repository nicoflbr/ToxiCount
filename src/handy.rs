//! Bilder aufs Handy: ein zweiter, kleiner Server im lokalen WLAN, der nur die
//! exportierten PNGs ausliefert. Jede Adresse enthält einen zufälligen Schlüssel,
//! der bei jedem Start neu entsteht; ohne ihn gibt es nichts zu sehen.

use std::hash::{BuildHasher, Hasher};
use std::sync::OnceLock;

static SCHLUESSEL: OnceLock<String> = OnceLock::new();
static PORT: OnceLock<u16> = OnceLock::new();

fn schluessel() -> &'static str {
    SCHLUESSEL.get_or_init(|| {
        let mut s = String::new();
        for i in 0..2u64 {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
            h.write_u64(i ^ std::process::id() as u64);
            s += &format!("{:016x}", h.finish());
        }
        s
    })
}

/// IP-Adresse dieses PCs im lokalen Netz (Route ins Internet, es wird nichts gesendet).
fn lan_ip() -> Option<std::net::IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// Erlaubt sind nur PNGs im Bilderordner und im Unterordner `badges`.
fn gueltige_datei(datei: &str) -> bool {
    let name = datei.strip_prefix("badges/").unwrap_or(datei);
    name.ends_with(".png") && !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) && !name.contains("..")
}

/// Adresse fürs Handy: zu einer Datei oder (leer) zur Galerie.
pub fn url(datei: &str) -> Result<String, String> {
    let port = PORT.get().ok_or("phone sharing is off (handy_aktiv in config.json)")?;
    let ip = lan_ip().ok_or("no local network found")?;
    if !datei.is_empty() && !gueltige_datei(datei) {
        return Err("invalid file".into());
    }
    Ok(format!("http://{ip}:{port}/{}/{datei}", schluessel()))
}

/// QR-Code als SVG.
pub fn qr_svg(text: &str) -> Result<String, String> {
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .build()
        .replacen("<svg ", "<svg class=\"qr\" ", 1))
}

pub fn starten(port: u16) {
    let server = match tiny_http::Server::http(("0.0.0.0", port)) {
        Ok(s) => s,
        Err(e) => {
            crate::config::log(&format!("Cannot start phone sharing (port {port}): {e}"));
            return;
        }
    };
    let _ = PORT.set(port);
    for anfrage in server.incoming_requests() {
        std::thread::spawn(move || bearbeiten(anfrage));
    }
}

fn bearbeiten(anfrage: tiny_http::Request) {
    let url = anfrage.url().split('?').next().unwrap_or("").to_string();
    let rest = url.strip_prefix('/').and_then(|u| u.strip_prefix(schluessel())).and_then(|u| u.strip_prefix('/'));
    let kopf = |n: &str, w: &str| tiny_http::Header::from_bytes(n.as_bytes(), w.as_bytes()).unwrap();
    let antwort = match rest {
        Some("") => tiny_http::Response::from_data(galerie().into_bytes()).with_header(kopf("Content-Type", "text/html; charset=utf-8")),
        Some(datei) if gueltige_datei(datei) => match std::fs::read(crate::bild::ordner().join(datei)) {
            Ok(bytes) => tiny_http::Response::from_data(bytes).with_header(kopf("Content-Type", "image/png")),
            Err(_) => nicht_gefunden(),
        },
        _ => nicht_gefunden(),
    };
    let _ = anfrage.respond(antwort.with_header(kopf("Cache-Control", "no-store")));
}

fn nicht_gefunden() -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    tiny_http::Response::from_data(b"not found".to_vec()).with_status_code(404)
}

/// Galerie fürs Handy: alle Bilder, neueste zuerst. Antippen öffnet das Bild zum Speichern.
fn galerie() -> String {
    let ordner = crate::bild::ordner();
    let mut bilder: Vec<(std::time::SystemTime, String)> = Vec::new();
    for (unter, pfad) in [("", ordner.clone()), ("badges/", ordner.join("badges"))] {
        for e in std::fs::read_dir(pfad).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let datei = format!("{unter}{name}");
            if gueltige_datei(&datei) {
                bilder.push((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), datei));
            }
        }
    }
    bilder.sort_by(|a, b| b.0.cmp(&a.0));
    let kacheln: String = bilder
        .iter()
        .map(|(_, d)| format!("<a href=\"{d}\"><img src=\"{d}\" loading=\"lazy\" alt=\"\"></a>"))
        .collect();
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>ToxiCount</title><style>body{{margin:0;background:#0f1117;color:#e6e8ee;font:15px system-ui,sans-serif;padding:16px}}\
h1{{color:#c8aa6e;font-size:20px;margin:0 0 4px}}p{{color:#8a90a2;margin:0 0 14px}}\
.g{{display:grid;grid-template-columns:repeat(auto-fill,minmax(140px,1fr));gap:10px}}img{{width:100%;border-radius:8px;display:block}}</style></head>\
<body><h1>ToxiCount</h1><p>Tap an image, then long-press it to save it to your phone.</p><div class=\"g\">{}</div></body></html>",
        if kacheln.is_empty() { "<p>No images yet.</p>".to_string() } else { kacheln }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dateien() {
        assert!(gueltige_datei("toxicount_all_games.png"));
        assert!(gueltige_datei("badges/toxicount_badge_insults-50.png"));
        assert!(!gueltige_datei("../config.json"));
        assert!(!gueltige_datei("badges/../../x.png"));
        assert!(!gueltige_datei("log.txt"));
    }
}
