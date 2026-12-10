//! The live preview: serves the project on 127.0.0.1 only, and tells open pages to reload
//! after a save.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const RELOAD: &str = "<script>/* Fleece live preview */(function(){var v=null;setInterval(function(){\
fetch('/__fleece/version',{cache:'no-store'}).then(function(r){return r.text()}).then(function(t){\
if(v!==null&&t!==v){location.reload()}v=t}).catch(function(){})},600)})();</script>";

pub struct PreviewServer {
    pub root: PathBuf,
    port: u16,
    version: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl PreviewServer {
    pub fn start(root: &Path) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let version = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (r, v, s) = (root.clone(), version.clone(), stop.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(conn) = conn {
                    let (r, v) = (r.clone(), v.clone());
                    std::thread::spawn(move || {
                        let _ = serve(conn, &r, &v);
                    });
                }
            }
        });
        Ok(Self { root, port, version, stop })
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// The address of a page, given relative to the project.
    pub fn url(&self, page: &str) -> String {
        let parts: Vec<String> = page.replace('\\', "/").split('/').map(encode).collect();
        format!("{}{}", self.base(), parts.join("/"))
    }

    /// Tells open pages to reload.
    pub fn bump(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for PreviewServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn encode(part: &str) -> String {
    part.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into()
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("wasm") => "application/wasm",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

fn respond(conn: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(conn, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    conn.write_all(body)
}

fn serve(mut conn: TcpStream, root: &Path, version: &AtomicU64) -> std::io::Result<()> {
    let mut reader = BufReader::new(conn.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
    }
    let mut parts = first.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    if method != "GET" && method != "HEAD" {
        return respond(&mut conn, "405 Method Not Allowed", "text/plain", b"");
    }
    let path = decode(target.split(['?', '#']).next().unwrap_or("/"));
    if path.starts_with("/__fleece/version") {
        return respond(&mut conn, "200 OK", "text/plain", version.load(Ordering::Relaxed).to_string().as_bytes());
    }
    let mut file = root.to_path_buf();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains('\\') || part.contains(':') {
            return respond(&mut conn, "404 Not Found", "text/plain", b"Not found");
        }
        file.push(part);
    }
    if file.is_dir() {
        file.push("index.html");
    }
    // Stay inside the project, even through links.
    let Ok(real) = file.canonicalize() else { return respond(&mut conn, "404 Not Found", "text/plain", b"Not found") };
    if !real.starts_with(root) || !real.is_file() {
        return respond(&mut conn, "404 Not Found", "text/plain", b"Not found");
    }
    let mut body = std::fs::read(&real)?;
    let kind = content_type(&real);
    if kind.starts_with("text/html") {
        let low = String::from_utf8_lossy(&body).to_lowercase();
        match low.rfind("</body>") {
            Some(at) if low.len() == body.len() => {
                body.splice(at..at, RELOAD.bytes());
            }
            _ => body.extend_from_slice(RELOAD.as_bytes()),
        }
    }
    respond(&mut conn, "200 OK", kind, if method == "HEAD" { b"" } else { &body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(url: &str) -> String {
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut s = TcpStream::connect(host).unwrap();
        write!(s, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn serves_and_reloads() {
        let dir = std::env::temp_dir().join(format!("fleece-prev-{}", crate::new_id()));
        std::fs::create_dir_all(dir.join("sub dir")).unwrap();
        std::fs::write(dir.join("index.html"), "<html><body><p>Hi</p></body></html>").unwrap();
        std::fs::write(dir.join("sub dir/a.css"), "p{}").unwrap();
        let server = PreviewServer::start(&dir).unwrap();
        let page = get(&server.url("index.html"));
        assert!(page.contains("Fleece live preview</") || page.contains("Fleece live preview"));
        assert!(page.find("live preview").unwrap() < page.find("</body>").unwrap());
        assert!(get(&server.url("sub dir/a.css")).contains("text/css"));
        assert!(get(&server.base()).contains("<p>Hi</p>"));
        assert!(get(&format!("{}../etc/passwd", server.base())).starts_with("HTTP/1.1 404"));
        assert!(get(&format!("{}__fleece/version", server.base())).ends_with("\r\n\r\n0"));
        server.bump();
        assert!(get(&format!("{}__fleece/version", server.base())).ends_with("\r\n\r\n1"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
