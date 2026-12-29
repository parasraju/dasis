use std::{
    fmt::Write,
    fs,
    io::{self, ErrorKind},
    net::{Ipv4Addr, TcpListener},
    path::{Path as FsPath, PathBuf},
    sync::{Arc, atomic::{AtomicUsize, AtomicU64, Ordering}},
    time::Duration,
    thread::{self, JoinHandle},
};

use axum::{
    Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use http_body_util::BodyExt;
use tokio::{runtime::Builder, sync::{oneshot, Semaphore}};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Priority {
    High,
    #[default]
    Medium,
    Low,
}

impl Priority {
    pub fn label(self) -> &'static str {
        match self { Self::High => "High", Self::Medium => "Medium", Self::Low => "Low" }
    }
    pub fn rank(self) -> u8 {
        match self { Self::High => 0, Self::Medium => 1, Self::Low => 2 }
    }
    pub fn cycle(self) -> Self {
        match self { Self::Medium => Self::High, Self::High => Self::Low, Self::Low => Self::Medium }
    }
}

#[derive(Clone)]
pub struct SharedFile {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub priority: Priority,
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
            priority: Priority::default(),
        })
    }
}

pub struct Session {
    pub url: String,
    inbox: Option<Arc<Inbox>>,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl Session {
    pub fn start(ip: Ipv4Addr, files: Vec<SharedFile>, receive_root: Option<PathBuf>) -> io::Result<Self> {
        Self::start_with_limits(ip, files, receive_root, Limits::DEFAULT)
    }

    pub fn receive_dir(&self) -> Option<&FsPath> {
        self.inbox.as_ref().map(|inbox| inbox.dir.as_path())
    }
    pub fn received_count(&self) -> usize {
        self.inbox.as_ref().map_or(0, |inbox| inbox.count.load(Ordering::Acquire))
    }
    fn start_with_limits(ip: Ipv4Addr, files: Vec<SharedFile>, receive_root: Option<PathBuf>, limits: Limits) -> io::Result<Self> {
        let socket = TcpListener::bind((ip, 0))?;
        socket.set_nonblocking(true)?;
        let address = socket.local_addr()?;
        let token = Uuid::new_v4().simple().to_string();
        let route = format!("/s/{token}");
        let inbox = receive_root.map(|root| Inbox::create(&root, limits)).transpose()?.map(Arc::new);
        let mut app = Router::new()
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
            );
        if inbox.is_some() {
            app = app.route(&format!("{route}/upload/{{name}}"), post(upload));
        }
        let app = app.with_state(Arc::new(Files {
                inbox: inbox.clone(), origin: format!("http://{address}"),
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
            inbox,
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
    inbox: Option<Arc<Inbox>>,
    origin: String,
    route: String,
    entries: Vec<SharedFile>,
}

#[derive(Clone, Copy)]
struct Limits {
    file_bytes: u64,
    session_bytes: u64,
    session_files: usize,
}

impl Limits {
    const DEFAULT: Self = Self {
        file_bytes: 512 * 1024 * 1024,
        session_bytes: 2 * 1024 * 1024 * 1024,
        session_files: 100,
    };
}

struct Inbox {
    dir: PathBuf,
    slot: Semaphore,
    count: AtomicUsize,
    bytes: AtomicU64,
    limits: Limits,
}

impl Inbox {
    fn create(root: &FsPath, limits: Limits) -> io::Result<Self> {
        // Only the desktop chooses this path. Keep sessions and incomplete transfers isolated.
        fs::create_dir_all(root)?;
        let dir = root.canonicalize()?.join(format!("Dasis-{}", Uuid::new_v4().simple()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)] {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        Ok(Self { dir, slot: Semaphore::new(1), count: AtomicUsize::new(0),
                  bytes: AtomicU64::new(0), limits })
    }
}

fn valid_basename(name: &str) -> bool {
    if name.is_empty() || name.len() > 200 || name.ends_with([' ', '.'])
        || name.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || name.to_ascii_lowercase().starts_with(".dasis-") {
        return false;
    }
    // Windows device names stay special even with an extension. Also reject alternate
    // streams and shell metadata files, regardless of the platform hosting the tests.
    let base = name.split('.').next().unwrap().trim_end_matches(' ').to_ascii_uppercase();
    if matches!(base.as_str(), "CON"|"NUL"|"AUX"|"PRN"|"CONIN$"|"CONOUT$"|"CLOCK$") ||
        ["COM", "LPT"].iter().any(|p| base.strip_prefix(*p).is_some_and(|s|
            matches!(s, "1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³"))) {
        return false;
    }
    !["desktop.ini", "autorun.inf"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

struct PartialFile {
    // Keep ownership of the handle and its cleanup together, even if a blocking write
    // finishes after the client disconnects or the session is stopped.
    file: Option<fs::File>,
    path: PathBuf,
}

impl PartialFile {
    fn new(dir: &FsPath) -> io::Result<Self> {
        let path = dir.join(format!(".dasis-{}.part", Uuid::new_v4().simple()));
        let mut open = fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)] {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600);
        }
        let file = open.open(&path)?;
        Ok(Self {file: Some(file), path})
    }
    fn publish(mut self, dir: &FsPath, name: &str) -> io::Result<()> {
        drop(self.file.take());
        let plain = FsPath::new(name);
        let stem = plain.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
        let ext = plain.extension().and_then(|s| s.to_str());
        for n in 1..=1024 {
            let candidate = if n == 1 { dir.join(name) } else {
                let suffix = ext.map(|e| format!(".{e}")).unwrap_or_default();
                dir.join(format!("{stem} ({n}){suffix}"))
            };
            match commit_without_replacement(&self.path, &candidate) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

// Both operations are same-directory and atomic with respect to claiming the new name;
// never implement this as "if !exists() { rename(...) }", which can overwrite files.
#[cfg(not(windows))]
fn commit_without_replacement(src: &FsPath, dst: &FsPath) -> io::Result<()> {
    fs::hard_link(src, dst)
}

#[cfg(windows)]
fn commit_without_replacement(src: &FsPath, dst: &FsPath) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use winapi::um::winbase::MoveFileExW;
    let src: Vec<_> = src.as_os_str().encode_wide().chain(Some(0)).collect();
    let dst: Vec<_> = dst.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: The NUL-terminated input buffers are live for the call. No REPLACE_EXISTING.
    if unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), 0) } == 0 {
        Err(io::Error::last_os_error())
    } else { Ok(()) }
}

async fn upload(
    State(files): State<Arc<Files>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    mut body: Body,
) -> Result<StatusCode, StatusCode> {
    let inbox = files.inbox.as_ref().ok_or(StatusCode::NOT_FOUND)?;
    if !valid_basename(&name) { return Err(StatusCode::BAD_REQUEST); }
    // The required non-simple header prevents unrelated websites from posting a form
    // to a LAN session. No CORS opt-in. Refuse an explicitly foreign Origin as well.
    if headers.get(header::ORIGIN).is_some_and(|s| s.as_bytes() != files.origin.as_bytes()) {
        return Err(StatusCode::FORBIDDEN);
    }
    if !matches!(headers.get("x-dasis-priority").and_then(|s| s.to_str().ok()),
                 Some("high" | "medium" | "low")) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let _slot = inbox.slot.try_acquire().map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    if inbox.count.load(Ordering::Relaxed) >= inbox.limits.session_files {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let allowance = inbox.limits.file_bytes.min(inbox.limits.session_bytes.saturating_sub(
        inbox.bytes.load(Ordering::Relaxed)));
    let declared = headers.get(header::CONTENT_LENGTH).map(|header|
        header.to_str().ok().and_then(|n| n.parse::<u64>().ok())
            .ok_or(StatusCode::BAD_REQUEST)).transpose()?;
    if declared.is_some_and(|length| length > allowance) {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let mut pending = PartialFile::new(&inbox.dir).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut written = 0u64;
    // Bound both inactivity and trickle uploads, so a single sender cannot occupy
    // the exclusive write slot indefinitely.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30 * 60);
    while let Some(frame) = tokio::time::timeout_at(
        deadline.min(tokio::time::Instant::now() + Duration::from_secs(30)), body.frame()
    ).await.map_err(|_| StatusCode::REQUEST_TIMEOUT)? {
        let frame = frame.map_err(|_| StatusCode::BAD_REQUEST)?;
        let Ok(data) = frame.into_data() else {continue};
        written = written.checked_add(data.len() as u64)
            .filter(|n| *n <= allowance).ok_or(StatusCode::PAYLOAD_TOO_LARGE)?;
        if data.is_empty() {continue}
        pending = tokio::task::spawn_blocking(move || -> io::Result<_> {
            use std::io::Write;
            pending.file.as_mut().unwrap().write_all(&data)?;
            Ok(pending)
        }).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                 .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    if declared.is_some_and(|length| length != written) {
        return Err(StatusCode::BAD_REQUEST);
    }
    pending.publish(&inbox.dir, &name).map_err(|e| if e.kind() == ErrorKind::AlreadyExists {
        StatusCode::CONFLICT
    } else { StatusCode::INTERNAL_SERVER_ERROR })?;
    inbox.bytes.fetch_add(written, Ordering::Release);
    inbox.count.fetch_add(1, Ordering::Release);
    Ok(StatusCode::CREATED)
}

async fn png(bytes: &'static [u8]) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/png")], bytes)
}

async fn index(State(files): State<Arc<Files>>) -> impl IntoResponse {
    let mut rows = String::new();
    let mut ordered: Vec<_> = files.entries.iter().enumerate().collect();
    // Stable ties retain selection order, and the original indices remain the download IDs.
    ordered.sort_by_key(|(_, file)| file.priority.rank());
    for (id, file) in ordered {
        let priority = file.priority.label();
        let name = escape_html(&file.name);
        let size = format_size(file.size);
        let href = format!("{}/file/{id}", files.route);
        let _ = write!(
            rows,
            "<li><div><strong>{name}</strong><small>{size} · {priority} priority</small></div><a href=\"{href}\" aria-label=\"Download {name}\">Download</a></li>"
        );
    }
    let count = files.entries.len();
    let count = format!("{count} {}", if count == 1 { "file" } else { "files" });
    let page = include_str!("receive.html")
        .replace("<!--COUNT-->", &count)
        .replace("<!--UPLOAD-->", if files.inbox.is_some() { include_str!("upload.html") } else { "" })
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
        let session = Session::start(Ipv4Addr::LOCALHOST, vec![SharedFile::new(path)?], None)?;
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

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> io::Result<Self> {
            let path = std::env::temp_dir().join(format!("dasis-test-{}", Uuid::new_v4()));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }
        fn session(&self, limits: Limits) -> io::Result<Session> {
            Session::start_with_limits(Ipv4Addr::LOCALHOST, vec![], Some(self.0.clone()), limits)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn endpoint(session: &Session) -> (SocketAddr, String) {
        let (host,path) = session.url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        (host.parse().unwrap(),format!("/{path}"))
    }
    fn open_client(address: SocketAddr) -> io::Result<TcpStream> {
        let socket=TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        socket.set_write_timeout(Some(Duration::from_secs(3)))?;
        Ok(socket)
    }
    fn push(address: SocketAddr, path: &str, extra_headers: &str, data: &[u8]) -> io::Result<u16> {
        let mut socket=open_client(address)?;
        write!(socket, "POST {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n{extra_headers}\r\n")?;
        socket.write_all(data)?;
        let mut response=String::new();
        use std::io::BufRead;
        std::io::BufReader::new(socket).read_line(&mut response)?;
        response.split_ascii_whitespace().nth(1).and_then(|v| v.parse::<u16>().ok())
            .ok_or_else(||io::Error::other(format!("missing HTTP status: {response}")))
    }
    fn upload_to(address: SocketAddr, route: &str, name: &str, data: &[u8]) -> io::Result<u16> {
        push(address, &format!("{route}/upload/{name}"),
            &format!("X-Dasis-Priority: medium\r\nContent-Length: {}\r\n", data.len()), data)
    }
    fn until(mut condition: impl FnMut()->bool) {
        let start=std::time::Instant::now();
        while !condition() {
            assert!(start.elapsed() < Duration::from_secs(4), "condition timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }
    #[test]
    fn receives_binary_and_empty_files_in_its_own_folder_without_overwriting() -> io::Result<()> {
        let parent = TestDir::new()?;
        let session = parent.session(Limits::DEFAULT)?;
        let (addr, route) = endpoint(&session);
        let inbox = session.receive_dir().unwrap().to_path_buf();
        assert_eq!(inbox.parent(), Some(parent.0.canonicalize()?.as_path()));
        let page = String::from_utf8(request(addr, &route)?.1).unwrap();
        assert!(page.contains("Send to PC"));
        assert!(page.contains("0 files"));
        let payload: Vec<_> = (0u8..=255).cycle().take(200_000).collect();
        assert_eq!(upload_to(addr, &route, "caf%C3%A9%20%26%20photo.bin", &payload)?,201);
        assert_eq!(upload_to(addr, &route, "caf%C3%A9%20%26%20photo.bin", b"second")?,201);
        assert_eq!(upload_to(addr, &route, "empty.txt", b"")?,201);
        assert_eq!(fs::read(inbox.join("café & photo.bin"))?,payload);
        assert_eq!(fs::read(inbox.join("café & photo (2).bin"))?,b"second");
        assert!(fs::read(inbox.join("empty.txt"))?.is_empty());
        assert_eq!(session.received_count(),3);
        assert_eq!(fs::read_dir(&inbox)?.count(),3);
        assert!(request(addr, &format!("{route}/file/0"))?.0.starts_with("HTTP/1.1 404"));
        drop(session);
        assert!(TcpStream::connect_timeout(&addr,Duration::from_secs(1)).is_err());
        assert!(inbox.join("empty.txt").is_file());
        Ok(())
    }
    #[test]
    fn requires_enabled_session_and_safe_names_and_intentional_upload_headers() -> io::Result<()> {
        let disabled=Session::start(Ipv4Addr::LOCALHOST,vec![],None)?;
        let (addr,route)=endpoint(&disabled);
        assert!(disabled.receive_dir().is_none());
        assert!(!String::from_utf8(request(addr,&route)?.1).unwrap().contains("id=\"upload-picker\""));
        assert_eq!(upload_to(addr,&route,"x.txt",b"")?,404);
        let dir=TestDir::new()?;
        let session=dir.session(Limits::DEFAULT)?;
        let (addr,route)=endpoint(&session);
        assert_eq!(upload_to(addr,"/s/not-the-session","x.txt",b"")?,404);
        for name in ["..", "..%2Fx", "..%5Cx", "a%3Ad", "%00xx", "CON.txt", "NUL", "com%C2%B2.xyz",
            "dot.", "space%20", "DESKTOP.INI", "autorun.inf", ".dasis-forged.part"] {
            let status=upload_to(addr,&route,name,b"")?;
            assert!((400..500).contains(&status), "{name}: {status}");
        }
        let path=format!("{route}/upload/file.txt");
        assert_eq!(push(addr,&path,"Content-Length: 0\r\n",b"")?,400);
        assert_eq!(push(addr,&path,"Content-Length: 0\r\nX-Dasis-Priority: urgent\r\n",b"")?,400);
        assert_eq!(push(addr,&path,"Content-Length: 0\r\nX-Dasis-Priority: high\r\nOrigin: http://elsewhere.invalid\r\n",b"")?,403);
        assert_eq!(session.received_count(),0);
        assert_eq!(fs::read_dir(session.receive_dir().unwrap())?.count(),0);
        Ok(())
    }
    #[test]
    fn caps_declared_and_chunked_sizes_and_per_session_quota() -> io::Result<()> {
        let dir=TestDir::new()?;
        let session=dir.session(Limits{file_bytes:4,session_bytes:6,session_files:3})?;
        let (addr,route)=endpoint(&session);
        let path=format!("{route}/upload/too-big.txt");
        assert_eq!(push(addr,&path,"Content-Length: 20\r\nX-Dasis-Priority: medium\r\n",b"")?,413);
        assert_eq!(push(addr,&path,"Transfer-Encoding: chunked\r\nX-Dasis-Priority: low\r\n",b"2\r\n12\r\n3\r\n345\r\n0\r\n\r\n")?,413);
        assert_eq!(fs::read_dir(session.receive_dir().unwrap())?.count(),0);
        assert_eq!(upload_to(addr,&route,"one",b"1234")?,201);
        assert_eq!(upload_to(addr,&route,"two",b"123")?,413);
        assert_eq!(upload_to(addr,&route,"two",b"12")?,201);
        assert_eq!(upload_to(addr,&route,"three",b"")?,201);
        assert_eq!(upload_to(addr,&route,"four",b"")?,413);
        assert_eq!(session.received_count(),3);
        Ok(())
    }
    #[test]
    fn interrupted_bodies_leave_no_file_and_do_not_hold_a_session_slot() -> io::Result<()> {
        let dir=TestDir::new()?;
        let session=dir.session(Limits::DEFAULT)?;
        let inbox=session.receive_dir().unwrap().to_path_buf();
        let (addr,route)=endpoint(&session);
        let start_partial = || -> io::Result<TcpStream> {
            let mut socket=open_client(addr)?;
            write!(socket,"POST {route}/upload/incomplete.bin HTTP/1.1\r\nHost: {addr}\r\nX-Dasis-Priority: high\r\nContent-Length: 100000\r\n\r\npartial")?;
            until(|| fs::read_dir(&inbox).unwrap().count() == 1);
            assert!(!inbox.join("incomplete.bin").exists());
            Ok(socket)
        };
        let client=start_partial()?;
        assert_eq!(upload_to(addr,&route,"competing",b"")?,429);
        drop(client);
        until(|| fs::read_dir(&inbox).unwrap().count()==0);
        assert_eq!(session.received_count(),0);
        let client=start_partial()?;
        drop(session);
        drop(client);
        until(|| fs::read_dir(&inbox).unwrap().count()==0);
        assert!(TcpStream::connect_timeout(&addr,Duration::from_secs(1)).is_err());
        Ok(())
    }
    #[test]
    fn advertised_priorities_sort_stably_without_changing_download_identity() -> io::Result<()> {
        let dir = TestDir::new()?;
        let mut files=Vec::new();
        for (i,priority) in [Priority::Low,Priority::High,Priority::Medium,Priority::High].into_iter().enumerate() {
            let path=dir.0.join(format!("item-{i}.txt"));
            fs::write(&path,format!("payload-{i}"))?;
            let mut file=SharedFile::new(path)?;
            assert_eq!(file.priority,Priority::Medium);
            file.priority=priority;
            files.push(file);
        }
        let session=Session::start(Ipv4Addr::LOCALHOST,files,None)?;
        let (addr,route)=endpoint(&session);
        let page=String::from_utf8(request(addr,&route)?.1).unwrap();
        let offsets:Vec<_>=[1,3,2,0].map(|i|page.find(&format!("item-{i}.txt")).unwrap()).into();
        assert!(offsets.windows(2).all(|pair|pair[0]<pair[1]));
        for i in 0..4 {
            assert_eq!(request(addr,&format!("{route}/file/{i}"))?.1,format!("payload-{i}").into_bytes());
        }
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
