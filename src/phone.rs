//! Images on your phone: a second, small server in the local Wi-Fi that only serves
//! the exported PNGs. Every address contains a random key that is created anew on each
//! start; without it there is nothing to see.

use std::hash::{BuildHasher, Hasher};
use std::sync::OnceLock;

static KEY: OnceLock<String> = OnceLock::new();
static PORT: OnceLock<u16> = OnceLock::new();

fn key() -> &'static str {
    KEY.get_or_init(|| {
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

/// IP address of this PC in the local network (route to the internet, nothing is sent).
fn lan_ip() -> Option<std::net::IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// Only PNGs and GIFs (animated badge cards) in the image folder and its `badges` subfolder are allowed.
fn valid_file(file: &str) -> bool {
    let name = file.strip_prefix("badges/").unwrap_or(file);
    name.len() > 4 && (name.ends_with(".png") || name.ends_with(".gif")) && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) && !name.contains("..")
}

/// Address for the phone: of one file or (empty) of the gallery.
pub fn url(file: &str) -> Result<String, String> {
    let port = PORT.get().ok_or("phone sharing is off (phone_enabled in config.json)")?;
    let ip = lan_ip().ok_or("no local network found")?;
    if !file.is_empty() && !valid_file(file) {
        return Err("invalid file".into());
    }
    Ok(format!("http://{ip}:{port}/{}/{file}", key()))
}

/// QR code as SVG.
pub fn qr_svg(text: &str) -> Result<String, String> {
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .build()
        .replacen("<svg ", "<svg class=\"qr\" ", 1))
}

pub fn start(port: u16) {
    let server = match tiny_http::Server::http(("0.0.0.0", port)) {
        Ok(s) => s,
        Err(e) => {
            crate::config::log(&format!("Cannot start phone sharing (port {port}): {e}"));
            return;
        }
    };
    let _ = PORT.set(port);
    for request in server.incoming_requests() {
        std::thread::spawn(move || handle(request));
    }
}

fn handle(request: tiny_http::Request) {
    let url = request.url().split('?').next().unwrap_or("").to_string();
    let rest = url.strip_prefix('/').and_then(|u| u.strip_prefix(key())).and_then(|u| u.strip_prefix('/'));
    let header = |n: &str, v: &str| tiny_http::Header::from_bytes(n.as_bytes(), v.as_bytes()).unwrap();
    let response = match rest {
        Some("") => tiny_http::Response::from_data(gallery().into_bytes()).with_header(header("Content-Type", "text/html; charset=utf-8")),
        Some(file) if valid_file(file) => match std::fs::read(crate::image::dir().join(file)) {
            Ok(bytes) => tiny_http::Response::from_data(bytes).with_header(header("Content-Type", if file.ends_with(".gif") { "image/gif" } else { "image/png" })),
            Err(_) => not_found(),
        },
        _ => not_found(),
    };
    let _ = request.respond(response.with_header(header("Cache-Control", "no-store")));
}

fn not_found() -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    tiny_http::Response::from_data(b"not found".to_vec()).with_status_code(404)
}

/// Gallery for the phone: all images, newest first. Tapping opens the image for saving.
fn gallery() -> String {
    let dir = crate::image::dir();
    let mut images: Vec<(std::time::SystemTime, String)> = Vec::new();
    for (prefix, path) in [("", dir.clone()), ("badges/", dir.join("badges"))] {
        for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let file = format!("{prefix}{name}");
            if valid_file(&file) {
                images.push((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), file));
            }
        }
    }
    images.sort_by(|a, b| b.0.cmp(&a.0));
    let tiles: String = images
        .iter()
        .map(|(_, f)| format!("<a href=\"{f}\"><img src=\"{f}\" loading=\"lazy\" alt=\"\"></a>"))
        .collect();
    format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>ToxiCount</title><style>body{{margin:0;background:#0b0d10;color:#f4f5f2;font:15px system-ui,sans-serif;padding:16px}}\
h1{{font:italic 700 24px Bahnschrift,system-ui,sans-serif;color:#fff;margin:0 0 4px}}h1 b{{color:#7ef84b}}p{{color:#8b919c;margin:0 0 14px}}\
.g{{display:grid;grid-template-columns:repeat(auto-fill,minmax(140px,1fr));gap:10px}}img{{width:100%;border-radius:8px;display:block}}</style></head>\
<body><h1><b>Toxi</b>Count</h1><p>Tap an image, then long-press it to save it to your phone.</p><div class=\"g\">{}</div></body></html>",
        if tiles.is_empty() { "<p>No images yet.</p>".to_string() } else { tiles }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        assert!(valid_file("toxicount_all_games.png"));
        assert!(valid_file("badges/toxicount_badge_insults-50.png"));
        assert!(valid_file("badges/toxicount_badge_fun-zen-master.gif"));
        assert!(!valid_file("badges/x.exe"));
        assert!(!valid_file("../config.json"));
        assert!(!valid_file("badges/../../x.png"));
        assert!(!valid_file("log.txt"));
        assert!(!valid_file(".png"));
    }
}
