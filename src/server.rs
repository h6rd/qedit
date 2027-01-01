use std::{collections::HashMap, fs, path::{Path, PathBuf}, sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex}, thread};
use tiny_http::{Header, Response, Server};

#[derive(Default)]
pub struct Live {
    pub buffers: Mutex<HashMap<PathBuf, String>>,
    pub version: AtomicU64,
}

const SCRIPT: &str = "<script>(()=>{let v;setInterval(async()=>{try{const n=await(await fetch('/__v')).text();if(v!==undefined&&n!==v)location.reload();v=n}catch(e){}},400)})()</script>";

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(x) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

pub fn start(root: PathBuf, live: Arc<Live>) -> Option<(Arc<Server>, u16)> {
    let server = Arc::new(Server::http("127.0.0.1:0").ok()?);
    let port = server.server_addr().to_ip()?.port();
    let worker = server.clone();
    thread::spawn(move || {
        for req in worker.incoming_requests() {
            let url = decode(req.url().split(['?', '#']).next().unwrap_or("/"));
            if url == "/__v" {
                let _ = req.respond(Response::from_string(live.version.load(Ordering::Relaxed).to_string()));
                continue;
            }
            let mut path = root.join(url.trim_start_matches('/'));
            if path.is_dir() {
                if !url.ends_with('/') {
                    if let Ok(h) = Header::from_bytes("Location", format!("{}/", req.url())) {
                        let _ = req.respond(Response::empty(301).with_header(h));
                    }
                    continue;
                }
                path = path.join("index.html");
            }
            let safe = path.canonicalize().ok().filter(|p| p.starts_with(&root) && !p.starts_with(root.join(".git")));
            let data = safe.as_ref().and_then(|p| {
                let buffered = live.buffers.lock().ok().and_then(|b| b.get(p).map(|s| s.clone().into_bytes()));
                buffered.or_else(|| fs::read(p).ok())
            });
            let (Some(path), Some(mut data)) = (safe, data) else {
                let _ = req.respond(Response::from_string("404").with_status_code(404));
                continue;
            };
            let kind = mime(&path);
            if kind.starts_with("text/html") {
                data.extend_from_slice(SCRIPT.as_bytes());
            }
            let mut res = Response::from_data(data);
            for (k, v) in [("Content-Type", kind), ("Cache-Control", "no-store")] {
                if let Ok(h) = Header::from_bytes(k, v) {
                    res.add_header(h);
                }
            }
            let _ = req.respond(res);
        }
    });
    Some((server, port))
}
