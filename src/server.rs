//! Statistics page at http://127.0.0.1:<port>/ (local only).

use crate::engine::Shared;
use crate::image;
use std::io::Read as _;

const PAGE: &str = include_str!("../web/index.html");
const CARD: &str = include_str!("../web/card.html");
const BADGES_JS: &str = include_str!("../web/badges.js");
const INSULTS_JS: &str = include_str!("../web/insults.js");
const FUN_JS: &str = include_str!("../web/fun.js");
const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
const WORDMARK_PNG: &[u8] = include_bytes!("../assets/wordmark-clear.png");

pub fn start(port: u16, shared: Shared) {
    let server = match tiny_http::Server::http(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => {
            crate::config::log(&format!("Cannot start statistics page (port {port}): {e}"));
            return;
        }
    };
    // Each request in its own thread: the export starts Edge, which loads the card from here.
    for request in server.incoming_requests() {
        let s = shared.clone();
        std::thread::spawn(move || handle(request, &s, port));
    }
}

fn header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|p| p.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
}

fn handle(request: tiny_http::Request, shared: &Shared, port: u16) {
    // Only answer requests to our own address (protection against DNS rebinding by other websites).
    let host = request.headers().iter().find(|h| h.field.equiv("Host")).map(|h| h.value.as_str().to_ascii_lowercase());
    let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.map(|h| allowed.contains(&h)).unwrap_or(false) {
        let _ = request.respond(tiny_http::Response::from_string("forbidden").with_status_code(403));
        return;
    }
    let url = request.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let game = param(query, "game").filter(|id| image::valid_id(id)).map(str::to_string);
    let badge = param(query, "badge").filter(|id| crate::badges::valid_id(id)).map(str::to_string);

    // Story card as PNG, or animated as GIF with `anim` (badges: only special ones).
    if path == "/api/export" {
        let animated = param(query, "anim").is_some();
        if animated && badge.as_deref().is_some_and(|b| !crate::badges::special(b)) {
            let _ = request.respond(tiny_http::Response::from_string("only for special badges").with_status_code(400));
            return;
        }
        let (q, name, dir) = match (&game, &badge) {
            (_, Some(b)) => (format!("badge={b}"), format!("toxicount_badge_{b}"), image::dir().join("badges")),
            (Some(id), _) => (format!("game={id}"), format!("toxicount_{id}"), image::dir()),
            _ => ("all=1".to_string(), "toxicount_all_games".to_string(), image::dir()),
        };
        let (name, kind) = if animated { (name + ".gif", "image/gif") } else { (name + ".png", "image/png") };
        let _ = std::fs::create_dir_all(&dir);
        let target = dir.join(&name);
        let relative = if badge.is_some() { format!("badges/{name}") } else { name.clone() };
        let rendered = if animated { image::render_animated(port, &q, &target) } else { image::render(port, &q, &target) };
        let response = match rendered.and_then(|_| std::fs::read(&target).map_err(|e| e.to_string())) {
            Ok(bytes) => tiny_http::Response::from_data(bytes)
                .with_header(header("Content-Type", kind))
                .with_header(header("X-File", &relative))
                .with_header(header("Content-Disposition", &format!("attachment; filename=\"{name}\""))),
            Err(e) => {
                crate::config::log(&format!("Image export failed ({name}): {e}"));
                tiny_http::Response::from_data(format!("Export failed: {e}").into_bytes())
                    .with_status_code(500)
                    .with_header(header("Content-Type", "text/plain; charset=utf-8"))
            }
        };
        let _ = request.respond(response.with_header(header("Cache-Control", "no-store")));
        return;
    }

    // Reset: POST with a custom header only. Other websites cannot send that header
    // without a CORS preflight, which this server does not allow.
    if path == "/api/reset" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "reset");
        let (body, status) = if *request.method() != tiny_http::Method::Post || !own {
            ("forbidden".to_string(), 403)
        } else {
            match crate::engine::reset_stats(shared) {
                Ok(n) => (format!("{n} games archived"), 200),
                Err(e) => (e, 409),
            }
        };
        let _ = request.respond(tiny_http::Response::from_string(body).with_status_code(status).with_header(header("Content-Type", "text/plain; charset=utf-8")));
        return;
    }

    // A secret found on the page (Konami code, April 1): POST with the custom header (see reset).
    if path == "/api/secret" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "secret");
        let ok = *request.method() == tiny_http::Method::Post && own && param(query, "id").is_some_and(crate::achievements::add_extra);
        let _ = request.respond(tiny_http::Response::from_string(if ok { "ok" } else { "forbidden" }).with_status_code(if ok { 200 } else { 403 }));
        return;
    }

    // Badges revealed on the page: POST {"ids": [...]} removes them from the waiting list.
    if path == "/api/reveal/done" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "reveal");
        let mut request = request;
        let mut text = String::new();
        let _ = std::io::Read::take(request.as_reader(), 8192).read_to_string(&mut text);
        let ids: Vec<String> = serde_json::from_str::<serde_json::Value>(&text).ok()
            .and_then(|v| serde_json::from_value(v["ids"].clone()).ok()).unwrap_or_default();
        let ok = own && *request.method() == tiny_http::Method::Post;
        if ok {
            crate::reveal::done(&ids);
        }
        let _ = request.respond(tiny_http::Response::from_string(if ok { "ok" } else { "forbidden" }).with_status_code(if ok { 200 } else { 403 }));
        return;
    }

    // Choose a title (POST {"title"}, empty: follow the level) or turn the badge sound on and off
    // (POST {"badge_sound"}), with the custom header (see reset).
    if path == "/api/title" || path == "/api/sound" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "profile");
        let mut request = request;
        let mut text = String::new();
        let _ = std::io::Read::take(request.as_reader(), 512).read_to_string(&mut text);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let ok = own && *request.method() == tiny_http::Method::Post && if path == "/api/sound" {
            let on = v["badge_sound"].as_bool().unwrap_or(true);
            crate::config::update(|c| c.badge_sound = on);
            if on {
                crate::sound::chime(false);
            }
            true
        } else {
            let games = crate::engine::all_games_live(shared);
            let unlocked = crate::achievements::unlocked(&games, &crate::achievements::load_extras());
            let level = crate::achievements::level(&games, &unlocked).level;
            crate::achievements::choose_title(v["title"].as_str().unwrap_or(""), level, &unlocked)
        };
        let _ = request.respond(tiny_http::Response::from_string(if ok { "ok" } else { "forbidden" }).with_status_code(if ok { 200 } else { 403 }));
        return;
    }

    // Correct a rating: POST {"game", "uid", "rating", "toxic"} with the custom header (see reset).
    if path == "/api/correct" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "correct");
        let mut request = request;
        let (body, status) = if *request.method() != tiny_http::Method::Post || !own {
            ("forbidden".to_string(), 403)
        } else {
            let mut text = String::new();
            let _ = std::io::Read::take(request.as_reader(), 4096).read_to_string(&mut text);
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            let game = v["game"].as_str().filter(|id| image::valid_id(id));
            let rating = serde_json::from_value::<crate::store::Rating>(v["rating"].clone()).ok();
            match (game, v["uid"].as_u64(), rating) {
                (Some(g), Some(uid), Some(r)) => match crate::engine::correct(shared, g, uid, r, v["toxic"].as_bool().unwrap_or(false)) {
                    Ok(()) => ("ok".to_string(), 200),
                    Err(e) => (e, 404),
                },
                _ => ("bad request".to_string(), 400),
            }
        };
        let _ = request.respond(tiny_http::Response::from_string(body).with_status_code(status).with_header(header("Content-Type", "text/plain; charset=utf-8")));
        return;
    }

    // Rating backend: what is available, the recommendation and the current choice.
    if path == "/api/rating" && *request.method() == tiny_http::Method::Get {
        let cfg = crate::config::read();
        let body = serde_json::json!({ "choice": crate::rater::Choice::from_config(&cfg), "status": crate::rater::detect(&cfg) });
        let _ = request.respond(tiny_http::Response::from_string(body.to_string()).with_header(header("Content-Type", "application/json; charset=utf-8")));
        return;
    }
    if path == "/api/rating" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "rating");
        let mut request = request;
        let mut text = String::new();
        let _ = std::io::Read::take(request.as_reader(), 1024).read_to_string(&mut text);
        let choice = serde_json::from_str::<crate::rater::Choice>(&text)
            .ok()
            .filter(|c| (c.backend == "claude" || c.backend == "ollama") && !c.ollama_model.trim().is_empty() && c.ollama_model.len() < 100);
        let (body, status) = match (own, choice) {
            (false, _) => ("forbidden", 403),
            (true, None) => ("bad request", 400),
            (true, Some(c)) => {
                c.save();
                crate::config::log(&format!("Rating choice changed: {c:?}"));
                ("ok", 200)
            }
        };
        let _ = request.respond(tiny_http::Response::from_string(body).with_status_code(status));
        return;
    }

    // Updates: state, and with the custom header (see reset) POST {"action"}: "check", "install"
    // or "auto" with {"on"}. After "install" the program quits, the setup starts it again.
    if path == "/api/update" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "update");
        let mut request = request;
        let (mut quit, mut error) = (false, None);
        if *request.method() != tiny_http::Method::Get {
            if *request.method() != tiny_http::Method::Post || !own {
                let _ = request.respond(tiny_http::Response::from_string("forbidden").with_status_code(403));
                return;
            }
            let mut text = String::new();
            let _ = std::io::Read::take(request.as_reader(), 256).read_to_string(&mut text);
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            match v["action"].as_str().unwrap_or("") {
                "check" => error = crate::update::check_now(shared).err(),
                "install" => match crate::update::install_now(shared) {
                    Ok(()) => quit = true,
                    Err(e) => error = Some(e),
                },
                "auto" => {
                    let on = v["on"].as_bool().unwrap_or(false);
                    crate::config::update(|c| c.auto_update = on);
                }
                _ => error = Some("bad request".into()),
            }
        }
        let u = crate::update::updater();
        let body = serde_json::json!({ "version": crate::update::VERSION, "newer": u.newer(), "installed": u.installed, "can_install": u.can_install(),
            "loaded": u.loaded(), "auto": crate::config::read().auto_update, "page": crate::update::PAGE, "quitting": quit, "error": error });
        let _ = request.respond(tiny_http::Response::from_string(body.to_string()).with_header(header("Content-Type", "application/json; charset=utf-8")).with_header(header("Cache-Control", "no-store")));
        if quit {
            // The answer has to reach the page first; the setup waits for this program to end.
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::process::exit(0);
        }
        return;
    }

    // World leaderboard: status and boards; join and leave with the custom header (see reset).
    if path == "/api/world" {
        let st = crate::leaderboard::settings();
        let (board, error) = match crate::leaderboard::board() {
            Ok(b) => (b, None),
            Err(e) => (serde_json::Value::Null, Some(e)),
        };
        let shared_insults = st.insults_done.values().filter(|v| *v == "sent").count();
        let body = serde_json::json!({ "joined": st.enabled, "registered": st.registered, "name": st.name, "server_error": st.last_error, "board": board, "error": error,
            "share_insults": st.share_insults, "shared_insults": shared_insults });
        let _ = request.respond(tiny_http::Response::from_string(body.to_string()).with_header(header("Content-Type", "application/json; charset=utf-8")));
        return;
    }
    if path == "/api/world/join" || path == "/api/world/leave" || path == "/api/world/insults" {
        let own = request.headers().iter().any(|h| h.field.equiv("X-ToxiCount") && h.value.as_str() == "world");
        let mut request = request;
        let (body, status) = if *request.method() != tiny_http::Method::Post || !own {
            ("forbidden".to_string(), 403)
        } else if path.ends_with("insults") {
            let mut text = String::new();
            let _ = std::io::Read::take(request.as_reader(), 256).read_to_string(&mut text);
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            match crate::leaderboard::set_share_insults(v["on"].as_bool().unwrap_or(false)) {
                Ok(()) => ("ok".to_string(), 200),
                Err(e) => (e, 502),
            }
        } else if path.ends_with("leave") {
            match crate::leaderboard::leave() {
                Ok(()) => ("left".to_string(), 200),
                Err(e) => (e, 502),
            }
        } else {
            let mut text = String::new();
            let _ = std::io::Read::take(request.as_reader(), 1024).read_to_string(&mut text);
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            match crate::leaderboard::opt_in(v["name"].as_str().unwrap_or("")) {
                Ok(name) => (name, 200),
                Err(e) => (e, 400),
            }
        };
        let _ = request.respond(tiny_http::Response::from_string(body).with_status_code(status).with_header(header("Content-Type", "text/plain; charset=utf-8")));
        return;
    }

    // QR code for the phone: of one file or (without file) of the gallery.
    if path == "/api/qr" {
        let file = param(query, "file").unwrap_or("").replace("%2F", "/").replace("%2f", "/");
        let (body, kind, status) = match crate::phone::url(&file).and_then(|u| crate::phone::qr_svg(&u).map(|s| (u, s))) {
            Ok((url, svg)) => (serde_json::json!({ "url": url, "svg": svg }).to_string(), "application/json; charset=utf-8", 200),
            Err(e) => (format!("Phone sharing not available: {e}"), "text/plain; charset=utf-8", 503),
        };
        let _ = request.respond(tiny_http::Response::from_string(body).with_status_code(status).with_header(header("Content-Type", kind)));
        return;
    }

    // Logo for the cards (images, so not in the text match below).
    if let Some(png) = match path { "/logo.png" => Some(LOGO_PNG), "/wordmark.png" => Some(WORDMARK_PNG), _ => None } {
        let response = tiny_http::Response::from_data(png).with_header(header("Content-Type", "image/png"));
        let _ = request.respond(response);
        return;
    }

    let (body, kind, status) = match path {
        "/" => (PAGE.to_string(), "text/html; charset=utf-8", 200),
        "/badges.js" => (BADGES_JS.to_string(), "text/javascript; charset=utf-8", 200),
        "/insults.js" => (INSULTS_JS.to_string(), "text/javascript; charset=utf-8", 200),
        "/fun.js" => (FUN_JS.to_string(), "text/javascript; charset=utf-8", 200),
        "/api/data" => (data(shared, None, None), "application/json; charset=utf-8", 200),
        // Embed the data directly, so Edge does not have to wait for requests for the screenshot.
        "/card" => {
            let json = data(shared, game.as_deref(), badge.as_deref()).replace('<', "\\u003c");
            (CARD.replace("/*DATA*/null", &json), "text/html; charset=utf-8", 200)
        }
        _ => ("not found".to_string(), "text/plain; charset=utf-8", 404),
    };
    let response = tiny_http::Response::from_string(body)
        .with_status_code(status)
        .with_header(header("Content-Type", kind))
        .with_header(header("Cache-Control", "no-store"));
    let _ = request.respond(response);
}

fn data(shared: &Shared, selected: Option<&str>, badge: Option<&str>) -> String {
    use crate::achievements as a;
    let running = shared.lock().unwrap().current.as_ref().map(|g| g.id.clone());
    let games = crate::engine::all_games_live(shared);
    let unlocked = a::unlocked(&games, &a::load_extras());
    let level = a::level(&games, &unlocked);
    let finds = crate::leaderboard::settings().finds;
    // Waiting to be revealed, with the chat line behind each fun badge.
    let reveal: Vec<serde_json::Value> = crate::reveal::pending()
        .into_iter()
        .map(|id| {
            let trigger = id.strip_prefix("fun-").and_then(|f| a::trigger(f, &games, &unlocked));
            serde_json::json!({ "id": id, "trigger": trigger })
        })
        .collect();
    serde_json::json!({
        "running": running, "games": games, "selected": selected, "badge": badge,
        "fun": a::DEFS, "unlocked": unlocked, "level": level,
        "sets": a::SETS, "completed_sets": a::completed_sets(&unlocked).iter().map(|s| s.id).collect::<Vec<_>>(),
        "title": a::chosen_title(level.level, &unlocked), "titles": a::titles(level.level, &unlocked),
        "finds": finds, "pioneer_rank": crate::leaderboard::PIONEER_RANK,
        "badge_sound": crate::config::read().badge_sound, "reveal": reveal,
    })
    .to_string()
}

/// Path to Microsoft Edge, if installed.
pub fn edge_path() -> Option<&'static str> {
    [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    .into_iter()
    .find(|p| std::path::Path::new(p).is_file())
}

/// Opens the statistics page in its own window (Edge app mode), otherwise in the default browser.
pub fn open(port: u16) {
    open_at(port, "");
}

/// Opens the statistics page at an anchor, e.g. "#reveal".
pub fn open_at(port: u16, anchor: &str) {
    let url = format!("http://127.0.0.1:{port}/{anchor}");
    if let Some(edge) = edge_path() {
        if std::process::Command::new(edge).arg(format!("--app={url}")).spawn().is_ok() {
            return;
        }
    }
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", &url]).spawn();
}
