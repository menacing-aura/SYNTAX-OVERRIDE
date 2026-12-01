use crate::workspace;
use percent_encoding::percent_decode_str;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tiny_http::{Header, Method, Request, Response, Server};

pub struct StaticServer {
    pub port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl StaticServer {
    pub fn start(root: PathBuf) -> Result<Self, String> {
        let server = Server::http(("127.0.0.1", 0)).map_err(|err| err.to_string())?;
        let port = server
            .server_addr()
            .to_ip()
            .ok_or("Could not find a local port.")?
            .port();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("syntax-static-server".into())
            .spawn(move || {
                while !cancelled.load(Ordering::Acquire) {
                    match server.recv_timeout(Duration::from_millis(75)) {
                        Ok(Some(request)) => serve(request, &root, port),
                        Ok(None) => (),
                        Err(_) => break,
                    }
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Self {
            port,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for StaticServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn mime(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "html" | "htm" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" | "mjs" => "text/javascript; charset=utf-8",
            "json" => "application/json",
            "txt" => "text/plain; charset=utf-8",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "ico" => "image/x-icon",
            "avif" => "image/avif",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            "wasm" => "application/wasm",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            _ => return None,
        },
    )
}

fn file_for(root: &Path, url: &str) -> Option<(PathBuf, &'static str)> {
    let url = url.split('?').next()?;
    let decoded = percent_decode_str(url.strip_prefix('/')?)
        .decode_utf8()
        .ok()?;
    let file = workspace::resolve(root, &decoded).ok()?;
    let file = if file.is_dir() {
        let index = format!("{}/index.html", decoded.trim_end_matches('/'));
        workspace::resolve(root, index.trim_start_matches('/')).ok()?
    } else {
        file
    };
    let ty = mime(&file)?;
    let meta = fs::metadata(&file).ok()?;
    (meta.is_file() && meta.len() <= 24 * 1024 * 1024).then_some((file, ty))
}

fn serve(request: Request, root: &Path, port: u16) {
    let trusted_host = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let host = request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Host"));
    if !host.is_some_and(|header| {
        trusted_host
            .iter()
            .any(|name| header.value.as_str().eq_ignore_ascii_case(name))
    }) {
        let _ = request.respond(Response::empty(403));
        return;
    }
    if !matches!(request.method(), Method::Get | Method::Head) {
        let _ = request.respond(Response::empty(405));
        return;
    }
    let Some((path, content_type)) = file_for(root, request.url()) else {
        let _ = request.respond(Response::from_string("File not found").with_status_code(404));
        return;
    };
    let Ok(file) = fs::File::open(path) else {
        let _ = request.respond(Response::empty(404));
        return;
    };
    let mut response = Response::from_file(file);
    for (name, value) in [
        ("Content-Type", content_type),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
    ] {
        response.add_header(Header::from_bytes(name, value).expect("valid HTTP header"));
    }
    let _ = request.respond(response);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::{SocketAddr, TcpStream},
        time::Instant,
    };

    #[test]
    fn serves_only_the_local_project_and_releases_its_port() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::write(root.join("index.html"), "<h1>Fixture</h1>").unwrap();
        fs::write(root.join(".env"), "PRIVATE=fixture").unwrap();
        let server = StaticServer::start(root).unwrap();
        let port = server.port;
        let request = |target: &str, host: &str| {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            write!(
                stream,
                "GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        };
        assert!(request("/", &format!("127.0.0.1:{port}")).contains("<h1>Fixture</h1>"));
        assert!(request("/%2eenv", &format!("localhost:{port}")).starts_with("HTTP/1.1 404"));
        assert!(request("/", "bad.example").starts_with("HTTP/1.1 403"));
        drop(server);

        // tiny_http closes its listening socket on its accept thread.
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = Instant::now() + Duration::from_secs(1);
        while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            assert!(Instant::now() < deadline, "Preview kept port {port} open");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
