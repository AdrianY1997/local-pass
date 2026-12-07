use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Extension, Path, Request, State},
    http::{header, uri::Authority, HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::{self, Cursor, Read, Write},
    path::{Component, Path as FsPath, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tower::ServiceExt;
use tower_http::services::ServeDir;
use uuid::Uuid;

const MAX_UPLOAD: usize = 32 * 1024 * 1024;
const MAX_UNPACKED: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const MAX_ADMIN_IN_FLIGHT: usize = 4;
type AdminPermit = Arc<OwnedSemaphorePermit>;
type ApiError = (StatusCode, String);
type ApiResult = Result<Json<Value>, ApiError>;

#[derive(Clone)]
struct AppState {
    root: PathBuf,
    token: Arc<str>,
    admission: Arc<Semaphore>,
    storage_lock: Arc<Mutex<()>>,
}

fn bad(message: impl Into<String>) -> ApiError {
    (StatusCode::BAD_REQUEST, message.into())
}
fn internal(err: impl std::fmt::Display) -> ApiError {
    eprintln!("storage error: {err}");
    (StatusCode::INTERNAL_SERVER_ERROR, "storage error".into())
}
fn missing() -> ApiError {
    (StatusCode::NOT_FOUND, "site or release not found".into())
}
fn valid_site(site: &str) -> bool {
    !site.is_empty()
        && site.len() <= 63
        && !site.starts_with('-')
        && !site.ends_with('-')
        && site
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn site_path(state: &AppState, site: &str) -> Result<PathBuf, ApiError> {
    if !valid_site(site) {
        return Err(bad("invalid site name"));
    }
    Ok(state.root.join(site))
}
fn valid_release(id: &str) -> bool {
    Uuid::parse_str(id)
        .map(|u| u.to_string() == id)
        .unwrap_or(false)
}
fn authorized(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let value = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    if value.and_then(|v| v.strip_prefix("Bearer ")) == Some(state.token.as_ref()) {
        Ok(())
    } else {
        Err((StatusCode::UNAUTHORIZED, "invalid token".into()))
    }
}
// Authenticate and admit requests before Axum extracts the potentially large body.
async fn admin_guard(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    if let Err(error) = authorized(&state, request.headers()) {
        return error.into_response();
    }
    let permit = match state.admission.clone().try_acquire_owned() {
        Ok(permit) => Arc::new(permit),
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "administrative capacity reached",
            )
                .into_response();
        }
    };
    request.extensions_mut().insert(permit);
    next.run(request).await
}

fn current(site: &FsPath) -> io::Result<String> {
    let id = fs::read_to_string(site.join("current"))?;
    if valid_release(&id) {
        Ok(id)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid release pointer",
        ))
    }
}
fn activate(site: &FsPath, id: &str) -> io::Result<()> {
    let temp = site.join(format!(".current-{}", Uuid::new_v4()));
    fs::write(&temp, id)?;
    if let Err(err) = fs::rename(&temp, site.join("current")) {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}
fn ensure_archive_dir(path: &FsPath) -> Result<(), ApiError> {
    match fs::create_dir_all(path) {
        Ok(()) => Ok(()),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::AlreadyExists | io::ErrorKind::NotADirectory
            ) =>
        {
            Err(bad("conflicting ZIP paths"))
        }
        Err(err) => Err(internal(err)),
    }
}

fn unpack(body: Bytes, target: &FsPath) -> Result<(), ApiError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(body)).map_err(|_| bad("invalid ZIP"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(bad("too many ZIP entries"));
    }
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|_| bad("invalid ZIP entry"))?;
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| bad("unsafe ZIP path"))?;
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(bad("unsafe ZIP path"));
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                return Err(bad("special files and symlinks are forbidden"));
            }
        }
        let path = target.join(relative);
        if entry.is_dir() {
            ensure_archive_dir(&path)?;
            continue;
        }
        let remaining = MAX_UNPACKED - total;
        if entry.size() > remaining {
            return Err(bad("unpacked ZIP exceeds limit"));
        }
        if let Some(parent) = path.parent() {
            ensure_archive_dir(parent)?;
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|err| {
                if err.kind() == io::ErrorKind::AlreadyExists {
                    bad("duplicate ZIP path")
                } else {
                    internal(err)
                }
            })?;

        // Read ZIP data separately from disk writes so corrupt entry data/CRC
        // is reported as a client error rather than a storage failure.
        let extraction = (|| -> Result<u64, ApiError> {
            let mut written = 0u64;
            let mut buffer = [0u8; 16 * 1024];
            loop {
                let count = entry
                    .read(&mut buffer)
                    .map_err(|_| bad("invalid ZIP entry data"))?;
                if count == 0 {
                    break;
                }
                let count = count as u64;
                if count > remaining.saturating_sub(written) {
                    return Err(bad("unpacked ZIP exceeds limit"));
                }
                out.write_all(&buffer[..count as usize]).map_err(internal)?;
                written += count;
            }
            Ok(written)
        })();
        match extraction {
            Ok(written) => total += written,
            Err(error) => {
                drop(out);
                let _ = fs::remove_file(&path);
                return Err(error);
            }
        }
    }
    if !target.join("index.html").is_file() {
        return Err(bad("index.html must be at the root of the ZIP"));
    }
    Ok(())
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

async fn deploy(
    State(state): State<AppState>,
    Path(site): Path<String>,
    Extension(permit): Extension<AdminPermit>,
    body: Bytes,
) -> ApiResult {
    let path = site_path(&state, &site)?;
    tokio::task::spawn_blocking(move || {
        // Retain admission even if the HTTP client disconnects during blocking work.
        let _permit = permit;
        let _guard = state.storage_lock.lock().map_err(internal)?;
        let id = Uuid::new_v4().to_string();
        let releases = path.join("releases");
        fs::create_dir_all(&releases).map_err(internal)?;
        let staging = path.join(format!(".staging-{id}"));
        fs::create_dir(&staging).map_err(internal)?;
        let result = (|| {
            unpack(body, &staging)?;
            let release = releases.join(&id);
            fs::rename(&staging, &release).map_err(internal)?;
            if let Err(err) = activate(&path, &id) {
                if let Err(cleanup) = fs::remove_dir_all(&release) {
                    eprintln!("failed to clean unpublished release {id}: {cleanup}");
                }
                return Err(internal(err));
            }
            Ok(Json(json!({"site": site, "release": id, "url": format!("http://{site}.localhost:8081/")})))
        })();
        if result.is_err() { let _ = fs::remove_dir_all(&staging); }
        result
    }).await.map_err(internal)?
}

async fn history(
    State(state): State<AppState>,
    Path(site): Path<String>,
    Extension(permit): Extension<AdminPermit>,
) -> ApiResult {
    let path = site_path(&state, &site)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _guard = state.storage_lock.lock().map_err(internal)?;
        let active = current(&path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                missing()
            } else {
                internal(err)
            }
        })?;
        let mut releases = Vec::new();
        for entry in fs::read_dir(path.join("releases")).map_err(internal)? {
            let entry = entry.map_err(internal)?;
            let id = entry.file_name().to_string_lossy().into_owned();
            if valid_release(&id) && entry.file_type().map_err(internal)?.is_dir() {
                releases.push(id);
            }
        }
        releases.sort();
        Ok(Json(
            json!({"site": site, "current": active, "releases": releases}),
        ))
    })
    .await
    .map_err(internal)?
}

async fn rollback(
    State(state): State<AppState>,
    Path((site, id)): Path<(String, String)>,
    Extension(permit): Extension<AdminPermit>,
) -> ApiResult {
    let path = site_path(&state, &site)?;
    if !valid_release(&id) {
        return Err(bad("invalid release id"));
    }
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _guard = state.storage_lock.lock().map_err(internal)?;
        if !path.join("releases").join(&id).join("index.html").is_file() {
            return Err(missing());
        }
        activate(&path, &id).map_err(internal)?;
        Ok(Json(json!({"site": site, "current": id})))
    })
    .await
    .map_err(internal)?
}

async fn serve_site(State(state): State<AppState>, request: Request) -> Response {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let authority = match host.parse::<Authority>() {
        Ok(authority) => authority,
        Err(_) => return (StatusCode::NOT_FOUND, "unknown site").into_response(),
    };
    if authority.as_str().contains('@') {
        return (StatusCode::NOT_FOUND, "unknown site").into_response();
    }
    if let Some((_, raw_port)) = authority.as_str().rsplit_once(':') {
        if raw_port.parse::<u16>().ok() != Some(8081) {
            return (StatusCode::NOT_FOUND, "unknown site").into_response();
        }
    }
    let name = authority.host().to_ascii_lowercase();
    let Some(site) = name.strip_suffix(".localhost").filter(|s| valid_site(s)) else {
        return (StatusCode::NOT_FOUND, "use http://<site>.localhost:8081/").into_response();
    };
    let path = state.root.join(site);
    let id = match tokio::task::spawn_blocking({
        let path = path.clone();
        move || current(&path)
    })
    .await
    {
        Ok(Ok(id)) => id,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let service = ServeDir::new(path.join("releases").join(id));
    match service.oneshot(request).await {
        Ok(response) => {
            let mut response = response.map(Body::new);
            response.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                header::HeaderValue::from_static("nosniff"),
            );
            response.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-cache"),
            );
            response
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn api_router(state: AppState) -> Router {
    Router::new()
        .route("/sites/{site}/deployments", post(deploy).get(history))
        .route("/sites/{site}/rollback/{id}", post(rollback))
        .route_layer(middleware::from_fn_with_state(state.clone(), admin_guard))
        .route("/health", get(health))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .with_state(state)
}

fn gateway_router(state: AppState) -> Router {
    Router::new().fallback(serve_site).with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let token = std::env::var("PAAS_TOKEN").unwrap_or_default();
    if token.len() < 32 || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("set PAAS_TOKEN to at least 32 alphanumeric characters".into());
    }
    let root = PathBuf::from(std::env::var("PAAS_DATA_DIR").unwrap_or_else(|_| "data".into()));
    fs::create_dir_all(&root)?;
    let state = AppState {
        root: fs::canonicalize(root)?,
        token: Arc::from(token),
        admission: Arc::new(Semaphore::new(MAX_ADMIN_IN_FLIGHT)),
        storage_lock: Arc::new(Mutex::new(())),
    };
    let api = api_router(state.clone());
    let gateway = gateway_router(state);
    let api_listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
    let gateway_listener = tokio::net::TcpListener::bind("127.0.0.1:8081").await?;
    println!("API: http://localhost:8080 | sites: http://<site>.localhost:8081");
    tokio::try_join!(
        axum::serve(api_listener, api),
        axum::serve(gateway_listener, gateway)
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn site_validation() {
        for value in ["demo", "app-1", "a"] {
            assert!(valid_site(value));
        }
        for value in ["", "../app", "-foo", "foo-", "Foo", "foo.bar", "foo/bar"] {
            assert!(!valid_site(value));
        }
    }
    #[test]
    fn release_validation() {
        assert!(valid_release(&Uuid::new_v4().to_string()));
        assert!(!valid_release("../current"));
    }

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("local-paas-test-{}", Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const TOKEN: &str = "test0123456789test0123456789test0";

    fn test_state(dir: &TestDir) -> AppState {
        AppState {
            root: dir.0.clone(),
            token: Arc::from(TOKEN),
            admission: Arc::new(Semaphore::new(MAX_ADMIN_IN_FLIGHT)),
            storage_lock: Arc::new(Mutex::new(())),
        }
    }

    fn archive_bytes(files: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn archive(files: &[(&str, &str)]) -> Bytes {
        Bytes::from(archive_bytes(files))
    }

    fn many_entry_archive(count: usize) -> Bytes {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..count {
            writer
                .start_file(
                    format!("asset-{index}.txt"),
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
        }
        Bytes::from(writer.finish().unwrap().into_inner())
    }

    fn central_entry_offset(bytes: &[u8], name: &str) -> usize {
        let mut offset = 0;
        while offset + 46 <= bytes.len() {
            if &bytes[offset..offset + 4] == b"PK\x01\x02" {
                let name_len =
                    u16::from_le_bytes([bytes[offset + 28], bytes[offset + 29]]) as usize;
                let extra_len =
                    u16::from_le_bytes([bytes[offset + 30], bytes[offset + 31]]) as usize;
                let comment_len =
                    u16::from_le_bytes([bytes[offset + 32], bytes[offset + 33]]) as usize;
                let end = offset + 46 + name_len + extra_len + comment_len;
                if end > bytes.len() {
                    break;
                }
                if &bytes[offset + 46..offset + 46 + name_len] == name.as_bytes() {
                    return offset;
                }
                offset = end;
            } else {
                offset += 1;
            }
        }
        panic!("central directory entry not found: {name}");
    }

    fn patch_entry_as_unix_type(bytes: &mut [u8], name: &str, mode: u32) {
        let offset = central_entry_offset(bytes, name);
        // Host OS = Unix; external attributes store st_mode in the high word.
        bytes[offset + 5] = 3;
        bytes[offset + 38..offset + 42].copy_from_slice(&(mode << 16).to_le_bytes());
    }

    fn patch_entry_name(bytes: &mut [u8], from: &str, to: &str) {
        assert_eq!(
            from.len(),
            to.len(),
            "test fixture names must have equal length"
        );
        let offset = central_entry_offset(bytes, from);
        let local_offset =
            u32::from_le_bytes(bytes[offset + 42..offset + 46].try_into().unwrap()) as usize;
        let local_name_len =
            u16::from_le_bytes([bytes[local_offset + 26], bytes[local_offset + 27]]) as usize;
        assert_eq!(local_name_len, from.len());
        bytes[offset + 46..offset + 46 + from.len()].copy_from_slice(to.as_bytes());
        bytes[local_offset + 30..local_offset + 30 + from.len()].copy_from_slice(to.as_bytes());
    }

    fn patch_entry_crc(bytes: &mut [u8], name: &str, crc: u32) {
        let offset = central_entry_offset(bytes, name);
        bytes[offset + 16..offset + 20].copy_from_slice(&crc.to_le_bytes());
    }

    fn patch_entry_unpacked_size(bytes: &mut [u8], name: &str, size: u32) {
        let offset = central_entry_offset(bytes, name);
        bytes[offset + 24..offset + 28].copy_from_slice(&size.to_le_bytes());
    }

    fn extracted_target(dir: &TestDir) -> PathBuf {
        let target = dir.0.join("extract");
        fs::create_dir(&target).unwrap();
        target
    }

    fn prepare_gateway_site(dir: &TestDir) {
        let site = dir.0.join("demo");
        let release = Uuid::new_v4().to_string();
        let release_dir = site.join("releases").join(&release);
        fs::create_dir_all(&release_dir).unwrap();
        fs::write(release_dir.join("index.html"), "gateway-ok").unwrap();
        fs::write(site.join("current"), release).unwrap();
    }

    fn gateway_request(host: &str) -> Request {
        Request::builder()
            .method(Method::GET)
            .uri("/")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap()
    }

    fn request(method: Method, uri: &str, body: Body, auth: bool) -> Request {
        let mut builder = axum::http::Request::builder().method(method).uri(uri);
        if auth {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
        }
        builder.body(body).unwrap()
    }

    #[tokio::test]
    async fn unauthorized_body_is_rejected_before_extraction() {
        let dir = TestDir::new();
        let api = api_router(test_state(&dir));
        let response = api
            .oneshot(request(
                Method::POST,
                "/sites/demo/deployments",
                Body::from(vec![0; MAX_UPLOAD + 1]),
                false,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(!dir.0.join("demo").exists());
    }

    #[tokio::test]
    async fn admission_limit_preserves_public_health() {
        let dir = TestDir::new();
        let state = test_state(&dir);
        let _held = state
            .admission
            .clone()
            .acquire_many_owned(MAX_ADMIN_IN_FLIGHT as u32)
            .await
            .unwrap();
        let api = api_router(state);
        let response = api
            .clone()
            .oneshot(request(
                Method::GET,
                "/sites/demo/deployments",
                Body::empty(),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let response = api
            .oneshot(request(Method::GET, "/health", Body::empty(), false))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn rejected_archive_preserves_active_release() {
        let dir = TestDir::new();
        let state = test_state(&dir);
        let api = api_router(state);
        let uri = "/sites/demo/deployments";
        let good = api
            .clone()
            .oneshot(request(
                Method::POST,
                uri,
                Body::from(archive(&[("index.html", "good")])),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(good.status(), StatusCode::OK);
        let site = dir.0.join("demo");
        let first = current(&site).unwrap();
        let bad = api
            .oneshot(request(
                Method::POST,
                uri,
                Body::from(archive(&[("index.html", "bad"), ("../escape", "bad")])),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        assert_eq!(current(&site).unwrap(), first);
        assert_eq!(fs::read_dir(site.join("releases")).unwrap().count(), 1);
        assert!(!fs::read_dir(&site).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".staging-")));
    }

    #[tokio::test]
    async fn concurrent_deployments_leave_complete_releases() {
        let dir = TestDir::new();
        let api = api_router(test_state(&dir));
        let uri = "/sites/demo/deployments";
        let first = api.clone().oneshot(request(
            Method::POST,
            uri,
            Body::from(archive(&[("index.html", "first")])),
            true,
        ));
        let second = api.oneshot(request(
            Method::POST,
            uri,
            Body::from(archive(&[("index.html", "second")])),
            true,
        ));
        let (first, second) = tokio::join!(first, second);
        assert_eq!(first.unwrap().status(), StatusCode::OK);
        assert_eq!(second.unwrap().status(), StatusCode::OK);
        let site = dir.0.join("demo");
        let releases = site.join("releases");
        assert_eq!(fs::read_dir(&releases).unwrap().count(), 2);
        let active =
            fs::read_to_string(releases.join(current(&site).unwrap()).join("index.html")).unwrap();
        assert!(active == "first" || active == "second");
    }

    #[tokio::test]
    async fn failed_activation_cleans_unpublished_release() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        // A directory at the pointer path makes atomic replacement fail on Linux.
        fs::create_dir_all(site.join("current")).unwrap();
        let response = api_router(test_state(&dir))
            .oneshot(request(
                Method::POST,
                "/sites/demo/deployments",
                Body::from(archive(&[("index.html", "new")])),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(fs::read_dir(site.join("releases")).unwrap().count(), 0);
        assert!(site.join("current").is_dir());
    }
    #[test]
    fn unpack_rejects_malformed_zip() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let error = unpack(Bytes::from_static(b"not a ZIP archive"), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn unpack_requires_index_at_archive_root() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let error = unpack(archive(&[("nested/index.html", "nested")]), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn unpack_rejects_duplicate_file_entries() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let mut bytes = archive_bytes(&[("index.html", "first"), ("other.html", "second")]);
        // zip 2.x rejects duplicate names while parsing the central directory.
        patch_entry_name(&mut bytes, "other.html", "index.html");
        let error = unpack(Bytes::from(bytes), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn unpack_rejects_symlink_entries() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let mut bytes = archive_bytes(&[("index.html", "target")]);
        patch_entry_as_unix_type(&mut bytes, "index.html", 0o120777);
        let error = unpack(Bytes::from(bytes), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert!(!target.join("index.html").exists());
    }

    #[test]
    fn unpack_rejects_special_file_entries() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let mut bytes = archive_bytes(&[("index.html", "fifo")]);
        patch_entry_as_unix_type(&mut bytes, "index.html", 0o010644);
        let error = unpack(Bytes::from(bytes), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert!(!target.join("index.html").exists());
    }

    #[test]
    fn unpack_rejects_corrupt_entry_crc_as_client_error() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let mut bytes = archive_bytes(&[("index.html", "valid-content")]);
        patch_entry_crc(&mut bytes, "index.html", 0);
        let error = unpack(Bytes::from(bytes), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert!(!target.join("index.html").exists());
    }

    #[test]
    fn unpack_rejects_declared_unpacked_size_over_limit() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let mut bytes = archive_bytes(&[("index.html", "small")]);
        patch_entry_unpacked_size(&mut bytes, "index.html", (MAX_UNPACKED + 1) as u32);
        let error = unpack(Bytes::from(bytes), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert!(!target.join("index.html").exists());
    }

    #[test]
    fn unpack_rejects_too_many_entries_before_extraction() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let error = unpack(many_entry_archive(MAX_ENTRIES + 1), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn gateway_serves_exact_local_authority() {
        let dir = TestDir::new();
        prepare_gateway_site(&dir);
        let response = gateway_router(test_state(&dir))
            .oneshot(gateway_request("demo.localhost:8081"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(&body[..], b"gateway-ok");
    }

    #[tokio::test]
    async fn gateway_rejects_host_confusion_and_unexpected_ports() {
        let dir = TestDir::new();
        prepare_gateway_site(&dir);
        let gateway = gateway_router(test_state(&dir));
        for host in [
            "demo.localhost:8081.attacker",
            "demo.localhost:8080",
            "demo.localhost.evil:8081",
            "user@demo.localhost:8081",
            "demo.localhost:invalid",
        ] {
            let response = gateway
                .clone()
                .oneshot(gateway_request(host))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "host: {host}");
        }
    }
}
