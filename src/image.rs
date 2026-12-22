//! PNG export: renders the card page of the statistics server with Edge in headless mode.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Folder for the exported images.
pub fn dir() -> PathBuf {
    let d = crate::config::data_dir().join("images");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Only allow game ids like "2026-12-12_10-51-17".
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_')
}

/// Edge may only run once at a time with the same profile folder; otherwise the
/// second instance hands over to the first one and creates no image.
static RENDERING: Mutex<()> = Mutex::new(());

/// Creates a PNG in story format 1080 x 1920 (Instagram).
/// `query` is "game=<id>", "all=1" or "badge=<id>".
pub fn render(port: u16, query: &str, target: &Path) -> Result<(), String> {
    render_sized(port, query, target, (1080, 1920), false)
}

/// Small picture of one badge on a transparent background, for the overlay notice.
pub fn render_icon(port: u16, id: &str, target: &Path) -> Result<(), String> {
    render_sized(port, &format!("badge={id}&icon=1"), target, (192, 192), true)
}

/// Frames of an animated card (one loop of 2.4 s) and their size (half the story size).
const ANIM_FRAMES: u32 = 16;
const ANIM_SIZE: (u32, u32) = (540, 960);

/// Animated story card as GIF (`query` as in `render`): Edge draws all frames in one picture, one
/// under the other (`card?anim=16`), which is cut apart here.
pub fn render_animated(port: u16, query: &str, target: &Path) -> Result<(), String> {
    let (w, h) = ANIM_SIZE;
    let strip = std::env::temp_dir().join(format!("toxicount-anim-{}.png", std::process::id()));
    render_sized(port, &format!("{query}&anim={ANIM_FRAMES}"), &strip, (w, h * ANIM_FRAMES), false)?;
    let result = encode_gif(&strip, target, w, h);
    let _ = std::fs::remove_file(&strip);
    result
}

/// Reads a PNG as RGBA (8 bit).
fn read_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let file = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("image too big")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        other => return Err(format!("unexpected PNG colors {other:?}")),
    };
    Ok((info.width, info.height, rgba))
}

fn encode_gif(strip: &Path, target: &Path, w: u32, h: u32) -> Result<(), String> {
    let (sw, sh, rgba) = read_rgba(strip)?;
    if sw != w || sh < h * ANIM_FRAMES {
        return Err(format!("animation strip has the wrong size {sw} x {sh}"));
    }
    let tmp = target.with_extension("gif.part");
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(|e| e.to_string())?);
        let mut encoder = gif::Encoder::new(file, w as u16, h as u16, &[]).map_err(|e| e.to_string())?;
        encoder.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
        let frame_bytes = (w * h * 4) as usize;
        for i in 0..ANIM_FRAMES as usize {
            let mut pixels = rgba[i * frame_bytes..(i + 1) * frame_bytes].to_vec();
            let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut pixels, 10);
            frame.delay = (240 / ANIM_FRAMES) as u16; // in 1/100 s: one loop lasts 2.4 s
            encoder.write_frame(&frame).map_err(|e| e.to_string())?;
        }
    }
    std::fs::rename(&tmp, target).map_err(|e| e.to_string())
}

fn render_sized(port: u16, query: &str, target: &Path, size: (u32, u32), transparent: bool) -> Result<(), String> {
    let _lock = RENDERING.lock().unwrap_or_else(|e| e.into_inner());
    let edge = crate::server::edge_path().ok_or("Microsoft Edge not found")?;
    let shared = std::env::temp_dir().join("toxicount-edge");
    match render_with(&edge, &shared, port, query, target, size, transparent) {
        Ok(()) => Ok(()),
        Err(first) => {
            // The shared profile folder can be blocked (left over lock, another Edge with it).
            // A fresh folder for this one picture usually works; it is removed afterwards.
            crate::config::log(&format!("Image export: first try failed ({first}), retrying with a fresh Edge profile"));
            let fresh = std::env::temp_dir().join(format!("toxicount-edge-{}", std::process::id()));
            let result = render_with(&edge, &fresh, port, query, target, size, transparent);
            let _ = std::fs::remove_dir_all(&fresh);
            result.map_err(|e| format!("{e} (first try: {first})"))
        }
    }
}

/// How long to wait for the picture after Edge exited without an error.
const WRITE_WAIT: Duration = Duration::from_secs(10);

/// Whether the file is a completely written PNG (it ends with the IEND chunk).
fn complete_png(path: &Path) -> bool {
    std::fs::read(path).is_ok_and(|b| b.starts_with(b"\x89PNG\r\n\x1a\n") && b.ends_with(b"IEND\xaeB`\x82"))
}

/// Waits until the PNG is completely written, at most `max`.
fn wait_for_png(path: &Path, max: Duration) -> bool {
    let start = Instant::now();
    loop {
        if complete_png(path) {
            return true;
        }
        if start.elapsed() >= max {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn render_with(edge: &str, profile: &Path, port: u16, query: &str, target: &Path, size: (u32, u32), transparent: bool) -> Result<(), String> {
    let _ = std::fs::remove_file(target);
    let mut cmd = Command::new(edge);
    cmd.args([
        "--headless=new",
        "--disable-gpu",
        "--hide-scrollbars",
        "--no-first-run",
        "--force-device-scale-factor=1",
        "--virtual-time-budget=3000",
    ])
    .arg(format!("--window-size={},{}", size.0, size.1))
    .args(transparent.then_some("--default-background-color=00000000"))
    .arg(format!("--user-data-dir={}", profile.display()))
    .arg(format!("--screenshot={}", target.display()))
    .arg(format!("http://127.0.0.1:{port}/card?{query}"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    // Edge's messages go to a file, so a failure can be explained in the log.
    let err_file = profile.with_extension("log");
    if let Ok(f) = std::fs::File::create(&err_file) {
        cmd.stderr(f).stdout(std::process::Stdio::null());
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot start Edge: {e}"))?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(45) {
            let _ = child.kill();
            return Err("Edge did not finish within 45 s".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    // Edge sometimes hands over to a background process and exits before the picture is written.
    let wait = if status.success() { WRITE_WAIT } else { Duration::ZERO };
    if wait_for_png(target, wait) {
        return Ok(());
    }
    // Last lines from Edge, without the harmless noise about pipes and GPU.
    let detail: Vec<String> = std::fs::read_to_string(&err_file)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.contains("plugin_browser_pipe") && !l.contains("gpu"))
        .map(|l| l.chars().take(200).collect())
        .collect();
    let detail = detail[detail.len().saturating_sub(3)..].join(" | ");
    Err(format!("no image created (Edge exit {:?}){}", status.code(), if detail.is_empty() { String::new() } else { format!(": {detail}") }))
}

/// Opens the image folder in Explorer.
pub fn open_dir() {
    let _ = Command::new("explorer").arg(dir()).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_a_late_picture() {
        let file = std::env::temp_dir().join(format!("toxicount-test-late-{}.png", std::process::id()));
        let _ = std::fs::remove_file(&file);
        assert!(!wait_for_png(&file, Duration::ZERO));
        let mut png = Vec::new();
        png::Encoder::new(&mut png, 1, 1).write_header().unwrap().write_image_data(&[0]).unwrap();
        // Half written does not count.
        std::fs::write(&file, &png[..png.len() - 4]).unwrap();
        assert!(!wait_for_png(&file, Duration::ZERO));
        let late = file.clone();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(late, png).unwrap();
        });
        assert!(wait_for_png(&file, Duration::from_secs(10)));
        writer.join().unwrap();
        let _ = std::fs::remove_file(&file);
    }
}
