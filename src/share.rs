use std::{
    fmt::Write,
    fs,
    io::{self, ErrorKind},
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    sync::Arc,
    thread::{self, JoinHandle},
};

use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use tokio::{runtime::Builder, sync::oneshot};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

#[derive(Clone)]
pub struct SharedFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
}

impl SharedFile {
    pub fn new(path: PathBuf) -> io::Result<Self> {
        let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() {
            return Err(ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            name: name.to_string_lossy().into_owned(),
            path: path.canonicalize()?,
            size: metadata.len(),
        })
    }
}

pub struct Session {
    pub url: String,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl Session {
    pub fn start(ip: Ipv4Addr, files: Vec<SharedFile>) -> io::Result<Self> {
        let socket = TcpListener::bind((ip, 0))?;
        socket.set_nonblocking(true)?;
        let address = socket.local_addr()?;
        let token = Uuid::new_v4().simple().to_string();
        let route = format!("/s/{token}");
        let app = Router::new()
            .route(&route, get(index))
            .route(&format!("{route}/file/{{id}}"), get(download))
            .route(
                "/logo.png",
                get(|| png(include_bytes!("../assets/logo.png"))),
            )
            .route(
                "/mascot.png",
                get(|| png(include_bytes!("../assets/mascot.png"))),
            )
            .route(
                "/background.jpg",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "image/jpeg")],
                        include_bytes!("../assets/background.jpg").as_slice(),
                    )
                }),
            )
            .with_state(Arc::new(Files {
                route: route.clone(),
                entries: files,
            }));

        let runtime = Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(socket)?
        };
        let (stop, stopped) = oneshot::channel();
        let worker = thread::Builder::new()
            .name("dasis-share".into())
            .spawn(move || {
                runtime.spawn(async move {
                    let _ = axum::serve(listener, app).await;
                });
                let _ = runtime.block_on(stopped);
                runtime.shutdown_background();
            })?;

        Ok(Self {
            url: format!("http://{address}{route}"),
            stop: Some(stop),
            worker: Some(worker),
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Files {
    route: String,
    entries: Vec<SharedFile>,
}

async fn png(bytes: &'static [u8]) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/png")], bytes)
}

async fn index(State(files): State<Arc<Files>>) -> impl IntoResponse {
    let mut rows = String::new();
    for (id, file) in files.entries.iter().enumerate() {
        let name = escape_html(&file.name);
        let size = format_size(file.size);
        let href = format!("{}/file/{id}", files.route);
        let _ = write!(
            rows,
            "<li><div><strong>{name}</strong><small>{size}</small></div><a href=\"{href}\" aria-label=\"Download {name}\">Download</a></li>"
        );
    }
    let count = files.entries.len();
    let count = format!("{count} {}", if count == 1 { "file" } else { "files" });
    let page = include_str!("receive.html")
        .replace("<!--COUNT-->", &count)
        .replace("<!--FILES-->", &rows);
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(page),
    )
}

async fn download(
    State(files): State<Arc<Files>>,
    Path(id): Path<usize>,
) -> Result<Response, StatusCode> {
    let entry = files.entries.get(id).ok_or(StatusCode::NOT_FOUND)?;
    let file = tokio::fs::File::open(&entry.path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let metadata = file.metadata().await.map_err(|_| StatusCode::NOT_FOUND)?;
    if !metadata.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let mime = mime_guess::from_path(&entry.path).first_or_octet_stream();
    Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CONTENT_LENGTH, metadata.len())
        .header(header::CONTENT_DISPOSITION, attachment(&entry.name))
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from_stream(ReaderStream::with_capacity(
            file,
            64 * 1024,
        )))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn attachment(name: &str) -> String {
    let mut fallback = String::new();
    let mut encoded = String::new();
    for character in name.chars() {
        fallback.push(
            if character.is_ascii_alphanumeric() || " .-_()".contains(character) {
                character
            } else {
                '_'
            },
        );
    }
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

fn escape_html(value: &str) -> String {
    let mut html = String::new();
    for character in value.chars() {
        match character {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            _ => html.push(character),
        }
    }
    html
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")];
    for (threshold, unit) in UNITS {
        if bytes >= threshold {
            return format!("{:.1} {unit}", bytes as f64 / threshold as f64);
        }
    }
    format!("{bytes} B")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    #[test]
    fn shares_selected_file_only_while_session_is_open() -> io::Result<()> {
        let folder = std::env::temp_dir().join(format!("dasis-test-{}", Uuid::new_v4()));
        fs::create_dir(&folder)?;
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(folder.clone());
        let path = folder.join("café & photo.bin");
        let payload = vec![0xa5; 2 * 1024 * 1024];
        fs::write(&path, &payload)?;
        let session = Session::start(Ipv4Addr::LOCALHOST, vec![SharedFile::new(path)?])?;
        let (host, route) = session.url["http://".len()..].split_once('/').unwrap();
        let address: SocketAddr = host.parse().unwrap();
        let route = format!("/{route}");

        let (headers, page) = request(address, &route)?;
        assert!(headers.starts_with("HTTP/1.1 200"));
        let page = String::from_utf8(page).unwrap();
        assert!(page.contains("café &amp; photo.bin"));
        assert!(page.contains("1 file"));
        assert!(page.contains("/mascot.png"));
        let (headers, image) = request(address, "/mascot.png")?;
        assert!(headers.contains("content-type: image/png"));
        assert!(image.starts_with(b"\x89PNG"));

        let (headers, body) = request(address, &format!("{route}/file/0"))?;
        assert!(headers.contains("filename*=UTF-8''caf%C3%A9%20%26%20photo.bin"));
        assert_eq!(body, payload);

        let (headers, image) = request(address, "/background.jpg")?;
        assert!(headers.contains("content-type: image/jpeg"));
        assert!(image.starts_with(&[0xff, 0xd8]));

        for invalid in [format!("{route}/file/1"), "/s/invalid/file/0".into()] {
            assert!(request(address, &invalid)?.0.starts_with("HTTP/1.1 404"));
        }

        drop(session);
        assert!(TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_err());
        Ok(())
    }

    fn request(address: SocketAddr, route: &str) -> io::Result<(String, Vec<u8>)> {
        let mut client = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
        client.set_read_timeout(Some(Duration::from_secs(3)))?;
        write!(
            client,
            "GET {route} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
        )?;
        let mut response = Vec::new();
        client.read_to_end(&mut response)?;
        let split = response
            .windows(4)
            .position(|part| part == b"\r\n\r\n")
            .unwrap();
        let headers = String::from_utf8(response[..split].to_vec()).unwrap();
        Ok((headers, response.split_off(split + 4)))
    }
}
