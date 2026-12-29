//! Minimal HTTP/1.1 client for the few requests ToxiCount makes (local Ollama server,
//! leaderboard, updates). HTTPS uses the Windows certificate store through native-tls.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct Response {
    pub status: u16,
    /// Target of a redirect. Redirects are not followed here.
    pub location: Option<String>,
    pub body: Vec<u8>,
}

impl Response {
    #[cfg(test)]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Splits "http(s)://host[:port]/path" into (https, host, port, path).
pub fn split_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("unsupported address: {url}"));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().map_err(|_| format!("bad port in {url}"))?),
        None => (authority, if https { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(format!("no host in {url}"));
    }
    Ok((https, host.to_string(), port, path.to_string()))
}

/// Sends one request and reads the whole response. `body` is sent as JSON when given.
pub fn request(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>, timeout: Duration) -> Result<Response, String> {
    request_while(method, url, headers, body, timeout, usize::MAX, &|| true)
}

/// Like [`request`], but gives up on answers above `limit` bytes and as soon as `go_on` says no.
pub fn request_while(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    timeout: Duration,
    limit: usize,
    go_on: &dyn Fn() -> bool,
) -> Result<Response, String> {
    let (https, host, port, path) = split_url(url)?;
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("{host}: {e}"))?
        .next()
        .ok_or_else(|| format!("{host}: no address"))?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| format!("{host}:{port}: {e}"))?;
    tcp.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
    tcp.set_write_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept: application/json\r\nUser-Agent: ToxiCount/{}\r\n", env!("CARGO_PKG_VERSION"));
    for (k, v) in headers {
        req += &format!("{k}: {v}\r\n");
    }
    if let Some(b) = body {
        req += &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len());
    }
    req += "\r\n";
    let mut raw = Vec::new();
    let io = |e: std::io::Error| e.to_string();
    if https {
        let tls = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
        let mut s = tls.connect(&host, tcp).map_err(|e| e.to_string())?;
        s.write_all(req.as_bytes()).map_err(io)?;
        if let Some(b) = body {
            s.write_all(b.as_bytes()).map_err(io)?;
        }
        // Some servers close without the TLS goodbye: what arrived until then counts.
        read_all(&mut s, &mut raw, limit, go_on)?.ok();
    } else {
        let mut s = tcp;
        s.write_all(req.as_bytes()).map_err(io)?;
        if let Some(b) = body {
            s.write_all(b.as_bytes()).map_err(io)?;
        }
        read_all(&mut s, &mut raw, limit, go_on)?.map_err(io)?;
    }
    parse(&raw)
}

/// Reads to the end. The outer error means given up (too large or stopped), the inner one is
/// the connection's.
fn read_all(s: &mut impl Read, raw: &mut Vec<u8>, limit: usize, go_on: &dyn Fn() -> bool) -> Result<std::io::Result<()>, String> {
    let mut buf = vec![0; 64 * 1024];
    loop {
        if !go_on() {
            return Err("stopped".into());
        }
        match s.read(&mut buf) {
            Ok(0) => return Ok(Ok(())),
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Ok(Err(e)),
        }
        if raw.len() > limit {
            return Err("the answer is larger than expected".into());
        }
    }
}

fn parse(raw: &[u8]) -> Result<Response, String> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no HTTP header in the answer")?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let location = head.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case("location")).map(|(_, v)| v.trim().to_string());
    let head = head.to_lowercase();
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let body = &raw[end + 4..];
    let body = if head.contains("transfer-encoding: chunked") { dechunk(body) } else { body.to_vec() };
    Ok(Response { status, location, body })
}

/// Joins the chunks of a `Transfer-Encoding: chunked` body.
pub fn dechunk(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let Some(line_end) = data.windows(2).position(|w| w == b"\r\n") else { break };
        let size_text = String::from_utf8_lossy(&data[..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = line_end + 2;
        if start + size > data.len() {
            out.extend_from_slice(&data[start..]);
            break;
        }
        out.extend_from_slice(&data[start..start + size]);
        data = &data[(start + size + 2).min(data.len())..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(split_url("http://127.0.0.1:11434").unwrap(), (false, "127.0.0.1".into(), 11434, "/".into()));
        assert_eq!(split_url("https://x.workers.dev/api/top?n=1").unwrap(), (true, "x.workers.dev".into(), 443, "/api/top?n=1".into()));
        assert!(split_url("ftp://x").is_err());
    }

    #[test]
    fn responses() {
        let r = parse(b"HTTP/1.1 201 Created\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!((r.status, r.text().as_str()), (201, "abcde"));
        let r = parse(b"HTTP/1.1 302 Found\r\nLocation: https://x.y/A?sig=Ab%3D\r\n\r\n").unwrap();
        assert_eq!((r.status, r.location.as_deref()), (302, Some("https://x.y/A?sig=Ab%3D")));
    }

    #[test]
    fn large_and_stopped_answers_are_given_up() {
        let read = |limit, go_on: &dyn Fn() -> bool| read_all(&mut &[7u8; 1000][..], &mut Vec::new(), limit, go_on);
        assert!(read(1000, &|| true).unwrap().is_ok());
        assert!(read(999, &|| true).is_err());
        assert!(read(1000, &|| false).is_err());
    }
}
