mod archive;
mod config;
mod security;
mod storage;

use config::Config;
use security::{AdminPermit, SecurityState};

use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Extension, FromRequest, Path, Request, State},
    http::{header, uri::Authority, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::RwLock;
use tower::ServiceExt;
use tower_http::services::ServeDir;
use uuid::Uuid;

const MAX_UPLOAD: usize = 32 * 1024 * 1024;
const UPLOAD_BODY_TIMEOUT: Duration = Duration::from_secs(60);
const GATEWAY_DISPATCH_TIMEOUT: Duration = Duration::from_secs(10);
type ApiError = (StatusCode, String);
type ApiResult = Result<Json<Value>, ApiError>;

#[derive(Clone)]
struct AppState {
    root: PathBuf,
    security: SecurityState,
    storage_lock: Arc<Mutex<()>>,
    release_lock: Arc<RwLock<()>>,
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
// Bound upload-body time independently of deploy execution: a timed-out body
// must not leave a detached blocking deployment running in the background.
struct TimedBytes(Bytes);

impl<S> FromRequest<S> for TimedBytes
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        match tokio::time::timeout(UPLOAD_BODY_TIMEOUT, Bytes::from_request(request, state)).await {
            Ok(Ok(bytes)) => Ok(Self(bytes)),
            Ok(Err(rejection)) => Err(rejection.into_response()),
            Err(_) => Err((StatusCode::REQUEST_TIMEOUT, "upload body timed out").into_response()),
        }
    }
}

async fn gateway_request_timeout(request: Request, next: Next) -> Response {
    match tokio::time::timeout(GATEWAY_DISPATCH_TIMEOUT, next.run(request)).await {
        Ok(response) => response,
        Err(_) => StatusCode::GATEWAY_TIMEOUT.into_response(),
    }
}

fn storage_full() -> ApiError {
    (
        StatusCode::INSUFFICIENT_STORAGE,
        "storage quota or free-space reserve exceeded".into(),
    )
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

async fn usage(
    State(state): State<AppState>,
    Extension(permit): Extension<AdminPermit>,
) -> ApiResult {
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _guard = state.storage_lock.lock().map_err(internal)?;
        let (host_used_bytes, sites) = storage::storage_usage(&state.root).map_err(internal)?;
        let free_bytes = storage::available_disk_bytes(&state.root).map_err(internal)?;
        Ok(Json(json!({
            "host_used_bytes": host_used_bytes,
            "host_quota_bytes": storage::MAX_HOST_STORAGE_BYTES,
            "free_bytes": free_bytes,
            "reserved_free_bytes": storage::MIN_FREE_DISK_BYTES,
            "max_site_storage_bytes": storage::MAX_SITE_STORAGE_BYTES,
            "max_retained_releases": storage::MAX_RETAINED_RELEASES,
            "sites": sites
        })))
    })
    .await
    .map_err(internal)?
}

async fn garbage_collect(
    State(state): State<AppState>,
    Extension(permit): Extension<AdminPermit>,
) -> ApiResult {
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _storage_guard = state.storage_lock.lock().map_err(internal)?;
        let _release_guard = state.release_lock.blocking_write();
        let report = storage::collect_garbage(&state.root, None).map_err(internal)?;
        Ok(Json(json!({
            "removed_releases": report.removed_releases,
            "freed_bytes": report.freed_bytes,
            "host_used_bytes": report.host_usage_bytes,
            "host_quota_bytes": storage::MAX_HOST_STORAGE_BYTES,
            "host_over_quota": report.host_over_quota,
            "over_quota_sites": report.over_quota_sites
        })))
    })
    .await
    .map_err(internal)?
}

async fn deploy(
    State(state): State<AppState>,
    Path(site): Path<String>,
    Extension(permit): Extension<AdminPermit>,
    body: TimedBytes,
) -> ApiResult {
    let body = body.0;
    let path = site_path(&state, &site)?;
    tokio::task::spawn_blocking(move || {
        // Retain admission even if the HTTP client disconnects during blocking work.
        let _permit = permit;
        let _guard = state.storage_lock.lock().map_err(internal)?;
        let declared_size = archive::archive_declared_size(&body)?;
        let free_before = storage::available_disk_bytes(&state.root).map_err(internal)?;
        if free_before.saturating_sub(storage::MIN_FREE_DISK_BYTES) < declared_size {
            return Err(storage_full());
        }

        let id = Uuid::new_v4().to_string();
        storage::create_dir_durable(&path).map_err(internal)?;
        let releases = path.join("releases");
        storage::create_dir_durable(&releases).map_err(internal)?;
        let staging = path.join(format!(".staging-{id}"));
        fs::create_dir(&staging).map_err(internal)?;
        storage::sync_dir(&path).map_err(internal)?;
        let result = (|| {
            let unpacked = archive::unpack(body, &staging)?;
            storage::sync_tree_dirs(&staging).map_err(internal)?;
            // Retention order is based on release directory mtime, so stamp it
            // at completion rather than inheriting the ZIP's entry order.
            storage::mark_release_created(&staging).map_err(internal)?;
            let release = releases.join(&id);
            fs::rename(&staging, &release).map_err(internal)?;
            // Persist both sides of the rename before quota collection/publication.
            storage::sync_dir(&path).map_err(internal)?;
            storage::sync_dir(&releases).map_err(internal)?;

            // Gateway requests hold a read lease until ServeDir has opened the
            // requested file. GC and pointer changes take the exclusive lease.
            let _release_guard = state.release_lock.blocking_write();
            let gc = storage::collect_garbage(&state.root, Some((site.as_str(), id.as_str())))
                .map_err(internal)?;
            if gc.host_over_quota || gc.over_quota_sites.iter().any(|name| name == &site) {
                fs::remove_dir_all(&release).map_err(internal)?;
                storage::sync_dir(&releases).map_err(internal)?;
                return Err(storage_full());
            }
            let free_after_extract = storage::available_disk_bytes(&state.root).map_err(internal)?;
            if free_after_extract < storage::MIN_FREE_DISK_BYTES {
                fs::remove_dir_all(&release).map_err(internal)?;
                storage::sync_dir(&releases).map_err(internal)?;
                return Err(storage_full());
            }

            if let Err(err) = storage::activate(&path, &id) {
                if !err.pointer_updated {
                    if let Err(cleanup) = fs::remove_dir_all(&release) {
                        eprintln!("failed to clean unpublished release {id}: {cleanup}");
                    } else if let Err(sync_error) = storage::sync_dir(&releases) {
                        eprintln!("failed to sync release cleanup for {id}: {sync_error}");
                    }
                } else {
                    eprintln!("activation of release {id} is visible but not confirmed durable; retaining release");
                }
                return Err(internal(err.source));
            }

            let mut removed_releases = gc.removed_releases;
            let mut freed_bytes = gc.freed_bytes;
            match storage::collect_garbage(&state.root, None) {
                Ok(final_gc) => {
                    removed_releases += final_gc.removed_releases;
                    freed_bytes = freed_bytes.saturating_add(final_gc.freed_bytes);
                }
                Err(error) => {
                    // Publication succeeded. Keep the deployment successful and
                    // report the cleanup failure in the server log for retry.
                    eprintln!("post-deploy garbage collection failed: {error}");
                }
            }

            Ok(Json(json!({
                "site": site,
                "release": id,
                "url": format!("http://{site}.localhost:8081/"),
                "unpacked_bytes": unpacked,
                "gc_removed_releases": removed_releases,
                "gc_freed_bytes": freed_bytes
            })))
        })();
        if result.is_err() && staging.exists() {
            if let Err(cleanup) = fs::remove_dir_all(&staging) {
                eprintln!("failed to clean staging directory {}: {cleanup}", staging.display());
            } else if let Err(sync_error) = storage::sync_dir(&path) {
                eprintln!("failed to sync staging cleanup for {}: {sync_error}", staging.display());
            }
        }
        result
    })
    .await
    .map_err(internal)?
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
        let active = storage::current(&path).map_err(|err| {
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
        if !storage::release_is_complete(&path, &id) {
            return Err(missing());
        }
        let _release_guard = state.release_lock.blocking_write();
        storage::activate(&path, &id).map_err(|err| internal(err.source))?;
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
    if authority.port_u16() != Some(8081) {
        return (StatusCode::NOT_FOUND, "unknown site").into_response();
    }
    let name = authority.host().to_ascii_lowercase();
    let Some(site) = name.strip_suffix(".localhost").filter(|s| valid_site(s)) else {
        return (StatusCode::NOT_FOUND, "use http://<site>.localhost:8081/").into_response();
    };
    let path = state.root.join(site);
    // Hold a read lease until ServeDir has opened the requested file. A GC
    // writer cannot unlink this release in the current-read/open-file window.
    let _release_guard = state.release_lock.read().await;
    let id = match storage::current(&path) {
        Ok(id) => id,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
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
        .route("/usage", get(usage))
        .route("/gc", post(garbage_collect))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            security::admin_guard,
        ))
        .route("/health", get(health))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .layer(middleware::from_fn(security::api_request_guard))
        .with_state(state)
}

fn gateway_router(state: AppState) -> Router {
    Router::new()
        .fallback(serve_site)
        .layer(middleware::from_fn(gateway_request_timeout))
        .with_state(state)
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("failed to install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
    }

    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load()?;
    let token = config.token;
    let root = config.data_dir;
    fs::create_dir_all(&root)?;
    let root = fs::canonicalize(root)?;
    let _process_lock = storage::acquire_process_lock(&root).map_err(|err| {
        if err.kind() == io::ErrorKind::WouldBlock {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                "another local-paas process already owns PAAS_DATA_DIR",
            )
        } else {
            err
        }
    })?;
    let recovery = storage::recover_data_dir(&root)?;
    eprintln!(
        "recovery: removed {} abandoned staging dirs and {} temporary pointers; {} sites left offline",
        recovery.removed_staging, recovery.removed_pointer_temps, recovery.invalid_sites
    );
    let state = AppState {
        root,
        security: SecurityState::new(token),
        storage_lock: Arc::new(Mutex::new(())),
        release_lock: Arc::new(RwLock::new(())),
    };
    let api = api_router(state.clone());
    let gateway = gateway_router(state);
    let api_listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
    let gateway_listener = tokio::net::TcpListener::bind("127.0.0.1:8081").await?;
    println!("API: http://localhost:8080 | sites: http://<site>.localhost:8081");
    tokio::try_join!(
        axum::serve(api_listener, api).with_graceful_shutdown(shutdown_signal()),
        axum::serve(gateway_listener, gateway).with_graceful_shutdown(shutdown_signal())
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::archive::{unpack, unpack_with_limit, MAX_ENTRIES, MAX_UNPACKED};
    use super::storage::{
        acquire_process_lock, collect_garbage, collect_garbage_with_limits, current,
        directory_size, recover_data_dir,
    };
    use super::*;
    use std::fs::File;
    use std::{
        io::{Cursor, Write},
        path::Path as FsPath,
    };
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
            security: SecurityState::new(TOKEN.to_owned()),
            storage_lock: Arc::new(Mutex::new(())),
            release_lock: Arc::new(RwLock::new(())),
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

    fn patch_entry_crc(bytes: &mut [u8], name: &str, crc: u32) {
        let offset = central_entry_offset(bytes, name);
        bytes[offset + 16..offset + 20].copy_from_slice(&crc.to_le_bytes());
    }

    fn patch_entry_unpacked_size(bytes: &mut [u8], name: &str, size: u32) {
        let offset = central_entry_offset(bytes, name);
        bytes[offset + 24..offset + 28].copy_from_slice(&size.to_le_bytes());
    }

    fn patch_entry_name(bytes: &mut [u8], old: &str, new: &str) {
        assert_eq!(old.len(), new.len());
        let central = central_entry_offset(bytes, old);
        let local = u32::from_le_bytes([
            bytes[central + 42],
            bytes[central + 43],
            bytes[central + 44],
            bytes[central + 45],
        ]) as usize;
        assert_eq!(&bytes[local..local + 4], b"PK\x03\x04");
        let local_name_len = u16::from_le_bytes([bytes[local + 26], bytes[local + 27]]) as usize;
        assert_eq!(local_name_len, old.len());
        assert_eq!(
            &bytes[local + 30..local + 30 + local_name_len],
            old.as_bytes(),
            "local ZIP header name must match the central directory entry"
        );
        bytes[local + 30..local + 30 + local_name_len].copy_from_slice(new.as_bytes());
        bytes[central + 46..central + 46 + old.len()].copy_from_slice(new.as_bytes());
    }

    fn patch_central_entry_name(bytes: &mut [u8], old: &str, new: &str) {
        assert_eq!(old.len(), new.len());
        let central = central_entry_offset(bytes, old);
        bytes[central + 46..central + 46 + old.len()].copy_from_slice(new.as_bytes());
    }

    fn inconsistent_header_archive() -> Vec<u8> {
        let mut bytes = archive_bytes(&[("index.html", "content")]);
        patch_central_entry_name(&mut bytes, "index.html", "other.html");
        bytes
    }

    fn duplicate_path_archive() -> Vec<u8> {
        let mut bytes = archive_bytes(&[("index.html", "first"), ("other.html", "second")]);
        patch_entry_name(&mut bytes, "other.html", "index.html");
        bytes
    }

    fn extracted_target(dir: &TestDir) -> PathBuf {
        let target = dir.0.join("extract");
        fs::create_dir(&target).unwrap();
        target
    }

    fn create_test_release(site: &FsPath, content: &str, modified_secs: u64) -> String {
        let id = Uuid::new_v4().to_string();
        let release = site.join("releases").join(&id);
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join("index.html"), content).unwrap();
        File::open(&release)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified_secs),
            ))
            .unwrap();
        id
    }

    fn set_test_current(site: &FsPath, id: &str) {
        fs::create_dir_all(site).unwrap();
        fs::write(site.join("current"), id).unwrap();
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
        let mut builder = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "127.0.0.1:8080");
        if auth {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
        }
        builder.body(body).unwrap()
    }

    #[test]
    fn process_lock_rejects_a_second_instance() {
        let dir = TestDir::new();
        let first = acquire_process_lock(&dir.0).unwrap();
        let second = acquire_process_lock(&dir.0).unwrap_err();
        assert_eq!(second.kind(), io::ErrorKind::WouldBlock);
        drop(first);
        let third = acquire_process_lock(&dir.0).unwrap();
        drop(third);
    }

    #[test]
    fn recovery_removes_abandoned_staging_and_pointer_temps() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let releases = site.join("releases");
        fs::create_dir_all(&releases).unwrap();
        let active = Uuid::new_v4().to_string();
        let active_dir = releases.join(&active);
        fs::create_dir(&active_dir).unwrap();
        fs::write(active_dir.join("index.html"), "active").unwrap();
        fs::write(site.join("current"), &active).unwrap();

        let staging = site.join(format!(".staging-{}", Uuid::new_v4()));
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join("partial"), "incomplete").unwrap();
        let pointer_temp = site.join(format!(".current-{}", Uuid::new_v4()));
        fs::write(&pointer_temp, Uuid::new_v4().to_string()).unwrap();
        let orphan = releases.join(Uuid::new_v4().to_string());
        fs::create_dir(&orphan).unwrap();
        fs::write(orphan.join("index.html"), "uncommitted").unwrap();

        let report = recover_data_dir(&dir.0).unwrap();
        assert_eq!(report.removed_staging, 1);
        assert_eq!(report.removed_pointer_temps, 1);
        assert_eq!(report.invalid_sites, 0);
        assert!(!staging.exists());
        assert!(!pointer_temp.exists());
        assert!(orphan.join("index.html").exists());
        assert_eq!(current(&site).unwrap(), active);
    }

    #[test]
    fn recovery_never_guesses_an_active_release() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let releases = site.join("releases");
        fs::create_dir_all(&releases).unwrap();
        for contents in ["first", "second"] {
            let release = releases.join(Uuid::new_v4().to_string());
            fs::create_dir(&release).unwrap();
            fs::write(release.join("index.html"), contents).unwrap();
        }

        let report = recover_data_dir(&dir.0).unwrap();
        assert_eq!(report.invalid_sites, 0);
        assert!(!site.join("current").exists());
        assert_eq!(current(&site).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(fs::read_dir(&releases).unwrap().count(), 2);
    }

    #[test]
    fn recovery_keeps_corrupt_pointer_offline_without_rollback_guess() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let releases = site.join("releases");
        fs::create_dir_all(&releases).unwrap();
        let release = releases.join(Uuid::new_v4().to_string());
        fs::create_dir(&release).unwrap();
        fs::write(release.join("index.html"), "valid-but-not-selected").unwrap();
        fs::write(site.join("current"), "not-a-release-id").unwrap();

        let report = recover_data_dir(&dir.0).unwrap();
        assert_eq!(report.invalid_sites, 1);
        assert_eq!(
            fs::read_to_string(site.join("current")).unwrap(),
            "not-a-release-id"
        );
        assert_eq!(
            current(&site).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn current_rejects_a_pointer_to_an_incomplete_release() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let release = Uuid::new_v4().to_string();
        fs::create_dir_all(site.join("releases").join(&release)).unwrap();
        fs::write(site.join("current"), &release).unwrap();

        assert_eq!(
            current(&site).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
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
            .security
            .admission
            .clone()
            .acquire_many_owned(security::MAX_ADMIN_IN_FLIGHT as u32)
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
    fn unpack_rejects_file_directory_path_collisions() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let error = unpack(
            archive(&[("index.html", "file"), ("index.html/child.txt", "child")]),
            &target,
        )
        .unwrap_err();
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

    #[test]
    fn unpack_streams_multi_megabyte_entry_to_disk() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let mut state = 0x1234_5678u32;
        let mut payload = String::with_capacity(3 * 1024 * 1024);
        for _ in 0..(3 * 1024 * 1024) {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            payload.push((b'a' + (state % 26) as u8) as char);
        }
        let bytes = archive_bytes(&[("index.html", &payload)]);
        assert!(payload.len() > 16 * 1024);
        assert!(bytes.len() > 16 * 1024);

        unpack(Bytes::from(bytes), &target).unwrap();

        let extracted = fs::read(target.join("index.html")).unwrap();
        assert_eq!(extracted, payload.as_bytes());
    }

    #[test]
    fn unpack_enforces_total_unpacked_limit_across_entries() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let bytes = archive(&[("index.html", "123456"), ("asset.bin", "abcdef")]);
        let error = unpack_with_limit(bytes, &target, 10).unwrap_err();

        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert_eq!(fs::read(target.join("index.html")).unwrap(), b"123456");
        assert!(!target.join("asset.bin").exists());
    }

    #[test]
    fn unpack_rejects_duplicate_file_entries_without_overwriting() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let bytes = duplicate_path_archive();
        let mut parsed = zip::ZipArchive::new(Cursor::new(bytes.clone())).unwrap();
        assert!(
            parsed.validate_header_consistency().is_err(),
            "fixture must contain duplicate names"
        );

        let error = unpack(Bytes::from(bytes), &target).unwrap_err();
        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    #[test]
    fn unpack_rejects_mismatched_local_and_central_names() {
        let dir = TestDir::new();
        let target = extracted_target(&dir);
        let error = unpack(Bytes::from(inconsistent_header_archive()), &target).unwrap_err();

        assert_eq!(error.0, StatusCode::BAD_REQUEST);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn duplicate_archive_rejection_preserves_release_and_cleans_staging() {
        let dir = TestDir::new();
        let api = api_router(test_state(&dir));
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
        let active = current(&site).unwrap();
        let rejected = api
            .oneshot(request(
                Method::POST,
                uri,
                Body::from(duplicate_path_archive()),
                true,
            ))
            .await
            .unwrap();

        assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);
        assert_eq!(current(&site).unwrap(), active);
        assert_eq!(fs::read_dir(site.join("releases")).unwrap().count(), 1);
        assert!(!fs::read_dir(&site).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".staging-")));
    }

    #[test]
    fn directory_size_counts_files_and_rejects_symlinks() {
        let dir = TestDir::new();
        let release = dir.0.join("release");
        fs::create_dir_all(release.join("assets")).unwrap();
        fs::write(release.join("index.html"), "home").unwrap();
        fs::write(release.join("assets/app.js"), "12345").unwrap();
        assert_eq!(directory_size(&release).unwrap(), 9);

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(dir.0.join("outside"), release.join("assets/link")).unwrap();
            assert_eq!(
                directory_size(&release).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn garbage_collection_retains_five_newest_releases_and_current() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let mut releases = Vec::new();
        for second in 1..=6 {
            releases.push(create_test_release(&site, "data", second));
        }
        set_test_current(&site, releases.last().unwrap());

        let report = collect_garbage_with_limits(&dir.0, None, 5, u64::MAX, u64::MAX).unwrap();

        assert_eq!(report.removed_releases, 1);
        assert!(!site.join("releases").join(&releases[0]).exists());
        assert!(site
            .join("releases")
            .join(releases.last().unwrap())
            .exists());
        assert_eq!(fs::read_dir(site.join("releases")).unwrap().count(), 5);
        assert_eq!(current(&site).unwrap(), *releases.last().unwrap());
    }

    #[test]
    fn garbage_collection_preserves_active_release_outside_retention_window() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let mut releases = Vec::new();
        for second in 1..=6 {
            releases.push(create_test_release(&site, "data", second));
        }
        set_test_current(&site, &releases[0]);

        let report = collect_garbage_with_limits(&dir.0, None, 5, u64::MAX, u64::MAX).unwrap();

        assert_eq!(report.removed_releases, 0);
        assert!(site.join("releases").join(&releases[0]).exists());
        assert_eq!(fs::read_dir(site.join("releases")).unwrap().count(), 6);
    }

    #[test]
    fn garbage_collection_enforces_site_quota_without_removing_current() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let first = create_test_release(&site, "1234", 1);
        let second = create_test_release(&site, "5678", 2);
        let active = create_test_release(&site, "abcd", 3);
        set_test_current(&site, &active);

        let report = collect_garbage_with_limits(&dir.0, None, 5, 8, 100).unwrap();

        assert_eq!(report.removed_releases, 1);
        assert!(!site.join("releases").join(first).exists());
        assert!(site.join("releases").join(second).exists());
        assert!(site.join("releases").join(&active).exists());
        assert!(!report.over_quota_sites.iter().any(|name| name == "demo"));
        assert_eq!(current(&site).unwrap(), active);
    }

    #[test]
    fn garbage_collection_enforces_host_quota_across_sites() {
        let dir = TestDir::new();
        let site_a = dir.0.join("alpha");
        let site_b = dir.0.join("bravo");
        let old_a = create_test_release(&site_a, "1111", 1);
        let active_a = create_test_release(&site_a, "2222", 2);
        let old_b = create_test_release(&site_b, "3333", 3);
        let active_b = create_test_release(&site_b, "4444", 4);
        set_test_current(&site_a, &active_a);
        set_test_current(&site_b, &active_b);

        let report = collect_garbage_with_limits(&dir.0, None, 5, 100, 12).unwrap();

        assert_eq!(report.removed_releases, 1);
        assert_eq!(report.host_usage_bytes, 12);
        assert!(!report.host_over_quota);
        assert!(!site_a.join("releases").join(old_a).exists());
        assert!(site_a.join("releases").join(&active_a).exists());
        assert!(site_b.join("releases").join(old_b).exists());
        assert!(site_b.join("releases").join(&active_b).exists());
    }

    #[test]
    fn garbage_collection_preserves_all_releases_when_current_is_invalid() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let first = create_test_release(&site, "first", 1);
        let second = create_test_release(&site, "second", 2);
        fs::write(site.join("current"), "not-a-release-id").unwrap();

        let report = collect_garbage_with_limits(&dir.0, None, 1, 1, 1).unwrap();

        assert_eq!(report.removed_releases, 0);
        assert!(report.host_over_quota);
        assert!(report.over_quota_sites.iter().any(|name| name == "demo"));
        assert!(site.join("releases").join(first).exists());
        assert!(site.join("releases").join(second).exists());
    }

    #[tokio::test]
    async fn garbage_collection_keeps_an_already_open_gateway_file_readable() {
        let dir = TestDir::new();
        let state = test_state(&dir);
        let site = dir.0.join("demo");
        let old = create_test_release(&site, "old-response-body", 1);
        set_test_current(&site, &old);

        let response = gateway_router(state.clone())
            .oneshot(gateway_request("demo.localhost:8081"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let mut newer = Vec::new();
        for second in 2..=6 {
            newer.push(create_test_release(&site, "new-response-body", second));
        }
        set_test_current(&site, newer.last().unwrap());

        let root = state.root.clone();
        let release_lock = state.release_lock.clone();
        tokio::task::spawn_blocking(move || {
            let _guard = release_lock.blocking_write();
            collect_garbage(&root, None).unwrap()
        })
        .await
        .unwrap();

        assert!(!site.join("releases").join(&old).exists());
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(&body[..], b"old-response-body");
    }

    #[tokio::test]
    async fn garbage_collection_waits_for_gateway_release_lease() {
        let lock = Arc::new(RwLock::new(()));
        let lease = lock.read().await;
        let writer_lock = lock.clone();
        let mut writer = tokio::spawn(async move {
            let _guard = writer_lock.write().await;
        });

        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(25), &mut writer)
                .await
                .is_err(),
            "GC writer must wait while a gateway request holds its read lease"
        );
        drop(lease);
        tokio::time::timeout(std::time::Duration::from_secs(1), writer)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn bearer_token_comparison_checks_all_bytes_and_exact_length() {
        assert!(security::constant_time_eq(
            TOKEN.as_bytes(),
            TOKEN.as_bytes()
        ));
        let mut wrong = TOKEN.as_bytes().to_vec();
        let last = wrong.len() - 1;
        wrong[last] ^= 1;
        assert!(!security::constant_time_eq(TOKEN.as_bytes(), &wrong));
        assert!(!security::constant_time_eq(
            &TOKEN.as_bytes()[..TOKEN.len() - 1],
            TOKEN.as_bytes()
        ));
    }

    #[tokio::test]
    async fn api_rejects_dns_rebinding_and_cross_origin_requests() {
        let dir = TestDir::new();
        let api = api_router(test_state(&dir));

        let mut wrong_host = request(Method::GET, "/health", Body::empty(), false);
        wrong_host.headers_mut().insert(
            header::HOST,
            header::HeaderValue::from_static("attacker.example:8080"),
        );
        let response = api.clone().oneshot(wrong_host).await.unwrap();
        assert_eq!(response.status(), StatusCode::MISDIRECTED_REQUEST);

        let mut wrong_origin = request(Method::GET, "/health", Body::empty(), false);
        wrong_origin.headers_mut().insert(
            header::ORIGIN,
            header::HeaderValue::from_static("http://attacker.example"),
        );
        let response = api.clone().oneshot(wrong_origin).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let mut same_origin = request(Method::GET, "/health", Body::empty(), false);
        same_origin.headers_mut().insert(
            header::ORIGIN,
            header::HeaderValue::from_static("http://127.0.0.1:8080"),
        );
        let response = api.oneshot(same_origin).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        assert_eq!(
            response
                .headers()
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .unwrap(),
            "nosniff"
        );
    }

    #[tokio::test]
    async fn admin_rate_limit_returns_retry_after() {
        let dir = TestDir::new();
        let state = test_state(&dir);
        {
            let mut limit = state.security.rate_limit.lock().unwrap();
            limit.requests = security::MAX_ADMIN_REQUESTS_PER_MINUTE;
        }
        let response = api_router(state)
            .oneshot(request(Method::GET, "/usage", Body::empty(), true))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(response.headers().contains_key(header::RETRY_AFTER));
    }

    #[tokio::test]
    async fn usage_and_gc_endpoints_require_authentication() {
        let dir = TestDir::new();
        let site = dir.0.join("demo");
        let active = create_test_release(&site, "active", 1);
        set_test_current(&site, &active);
        let api = api_router(test_state(&dir));

        let unauthorized = api
            .clone()
            .oneshot(request(Method::GET, "/usage", Body::empty(), false))
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        let usage_response = api
            .clone()
            .oneshot(request(Method::GET, "/usage", Body::empty(), true))
            .await
            .unwrap();
        assert_eq!(usage_response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(usage_response.into_body(), 16 * 1024)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["host_used_bytes"], 6);
        assert_eq!(payload["host_quota_bytes"], storage::MAX_HOST_STORAGE_BYTES);
        assert!(payload["free_bytes"].as_u64().unwrap() > 0);
        assert_eq!(payload["reserved_free_bytes"], storage::MIN_FREE_DISK_BYTES);
        assert_eq!(payload["sites"][0]["site"], "demo");

        let unauthorized_gc = api
            .clone()
            .oneshot(request(Method::POST, "/gc", Body::empty(), false))
            .await
            .unwrap();
        assert_eq!(unauthorized_gc.status(), StatusCode::UNAUTHORIZED);

        let gc_response = api
            .oneshot(request(Method::POST, "/gc", Body::empty(), true))
            .await
            .unwrap();
        assert_eq!(gc_response.status(), StatusCode::OK);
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
            "demo.localhost",
            "demo.localhost:8082",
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
