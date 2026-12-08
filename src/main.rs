use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Extension, FromRequest, Path, Request, State},
    http::{header, uri::Authority, HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Cursor, Read, Write},
    path::{Component, Path as FsPath, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::{OwnedSemaphorePermit, RwLock, Semaphore};
use tower::ServiceExt;
use tower_http::services::ServeDir;
use uuid::Uuid;

const MAX_UPLOAD: usize = 32 * 1024 * 1024;
const MAX_UNPACKED: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const MAX_ADMIN_IN_FLIGHT: usize = 4;
const MAX_ADMIN_REQUESTS_PER_MINUTE: usize = 120;
const UPLOAD_BODY_TIMEOUT: Duration = Duration::from_secs(60);
const GATEWAY_DISPATCH_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RETAINED_RELEASES: usize = 5;
const MAX_SITE_STORAGE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_HOST_STORAGE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
const MIN_FREE_DISK_BYTES: u64 = 1024 * 1024 * 1024;
type AdminPermit = Arc<OwnedSemaphorePermit>;
type ApiError = (StatusCode, String);
type ApiResult = Result<Json<Value>, ApiError>;

struct AdminRateLimit {
    window_started: Instant,
    requests: usize,
}

impl AdminRateLimit {
    fn new() -> Self {
        Self {
            window_started: Instant::now(),
            requests: 0,
        }
    }
}

#[derive(Clone)]
struct AppState {
    root: PathBuf,
    token: Arc<str>,
    admission: Arc<Semaphore>,
    rate_limit: Arc<Mutex<AdminRateLimit>>,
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
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    // Compare every byte up to the longer public input length; never return on
    // the first mismatching token byte. The length difference is folded in.
    let mut difference = left.len() ^ right.len();
    for index in 0..left.len().max(right.len()) {
        let left_byte = left.get(index).copied().unwrap_or_default();
        let right_byte = right.get(index).copied().unwrap_or_default();
        difference |= usize::from(left_byte ^ right_byte);
    }
    std::hint::black_box(difference) == 0
}

fn authorized(state: &AppState, headers: &HeaderMap) -> Result<(), ApiError> {
    let supplied = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if supplied
        .map(|candidate| constant_time_eq(candidate.as_bytes(), state.token.as_bytes()))
        .unwrap_or(false)
    {
        Ok(())
    } else {
        Err((StatusCode::UNAUTHORIZED, "invalid token".into()))
    }
}

fn take_admin_rate_limit(state: &AppState) -> Result<(), u64> {
    let now = Instant::now();
    let mut limit = state
        .rate_limit
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let elapsed = now.saturating_duration_since(limit.window_started);
    if elapsed >= Duration::from_secs(60) {
        limit.window_started = now;
        limit.requests = 0;
    }
    if limit.requests >= MAX_ADMIN_REQUESTS_PER_MINUTE {
        let remaining = Duration::from_secs(60).saturating_sub(elapsed);
        return Err(remaining.as_secs().max(1));
    }
    limit.requests += 1;
    Ok(())
}

// Authenticate and admit requests before Axum extracts the potentially large body.
async fn admin_guard(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    if let Err(retry_after) = take_admin_rate_limit(&state) {
        let mut response = (
            StatusCode::TOO_MANY_REQUESTS,
            "administrative rate limit exceeded",
        )
            .into_response();
        if let Ok(value) = header::HeaderValue::from_str(&retry_after.to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        return response;
    }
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

fn api_host(headers: &HeaderMap) -> Option<String> {
    let mut values = headers.get_all(header::HOST).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    let authority = value.to_str().ok()?.parse::<Authority>().ok()?;
    if authority.as_str().contains('@') || authority.port_u16() != Some(8080) {
        return None;
    }
    let host = authority.host().to_ascii_lowercase();
    matches!(host.as_str(), "localhost" | "127.0.0.1").then_some(host)
}

fn same_origin_or_no_origin(headers: &HeaderMap, host: &str) -> bool {
    let mut values = headers.get_all(header::ORIGIN).iter();
    let Some(value) = values.next() else {
        return true;
    };
    if values.next().is_some() {
        return false;
    }
    let Ok(origin) = value.to_str() else {
        return false;
    };
    origin == format!("http://{host}:8080")
}

async fn api_request_guard(request: Request, next: Next) -> Response {
    let Some(host) = api_host(request.headers()) else {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    };
    if !same_origin_or_no_origin(request.headers(), &host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response.headers_mut().insert(
        header::HeaderName::from_static("referrer-policy"),
        header::HeaderValue::from_static("no-referrer"),
    );
    response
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

fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn release_is_complete(site: &FsPath, id: &str) -> bool {
    if !valid_release(id) {
        return false;
    }
    let releases = site.join("releases");
    let Ok(releases_meta) = fs::symlink_metadata(&releases) else {
        return false;
    };
    if !releases_meta.file_type().is_dir() {
        return false;
    }
    let release = releases.join(id);
    let Ok(release_meta) = fs::symlink_metadata(&release) else {
        return false;
    };
    if !release_meta.file_type().is_dir() {
        return false;
    }
    fs::symlink_metadata(release.join("index.html"))
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
}

fn current(site: &FsPath) -> io::Result<String> {
    let pointer = site.join("current");
    let metadata = fs::symlink_metadata(&pointer)?;
    if !metadata.file_type().is_file() {
        return Err(invalid_data("release pointer is not a regular file"));
    }
    let id = fs::read_to_string(pointer)?;
    if release_is_complete(site, &id) {
        Ok(id)
    } else {
        Err(invalid_data("release pointer is invalid or incomplete"))
    }
}

struct ActivationError {
    source: io::Error,
    pointer_updated: bool,
}

fn activate(site: &FsPath, id: &str) -> Result<(), ActivationError> {
    let temp = site.join(format!(".current-{}", Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|source| ActivationError {
            source,
            pointer_updated: false,
        })?;

    if let Err(source) = file.write_all(id.as_bytes()) {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(ActivationError {
            source,
            pointer_updated: false,
        });
    }
    if let Err(source) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(ActivationError {
            source,
            pointer_updated: false,
        });
    }
    drop(file);

    if let Err(source) = fs::rename(&temp, site.join("current")) {
        let _ = fs::remove_file(&temp);
        return Err(ActivationError {
            source,
            pointer_updated: false,
        });
    }

    // Once rename succeeds, the new pointer is visible. If directory fsync
    // fails, retain the release: deleting it could leave current dangling.
    sync_dir(site).map_err(|source| ActivationError {
        source,
        pointer_updated: true,
    })
}

fn sync_dir(path: &FsPath) -> io::Result<()> {
    File::open(path)?.sync_all()
}

fn mark_release_created(path: &FsPath) -> io::Result<()> {
    File::open(path)?.set_times(std::fs::FileTimes::new().set_modified(SystemTime::now()))?;
    sync_dir(path)
}

fn create_dir_durable(path: &FsPath) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => {
            if let Some(parent) = path.parent() {
                sync_dir(parent)?;
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            let metadata = fs::symlink_metadata(path)?;
            if metadata.file_type().is_dir() {
                Ok(())
            } else {
                Err(invalid_data("expected a real directory"))
            }
        }
        Err(err) => Err(err),
    }
}

fn sync_tree_dirs(path: &FsPath) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            sync_tree_dirs(&entry.path())?;
        } else if !file_type.is_file() {
            return Err(invalid_data(
                "unexpected non-regular file in staging release",
            ));
        }
    }
    sync_dir(path)
}

#[cfg(unix)]
fn acquire_process_lock(root: &FsPath) -> io::Result<File> {
    use std::os::fd::AsRawFd;

    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".local-paas.lock"))?;
    // flock locks are released by the kernel when this file descriptor closes
    // or the process exits, including after an unclean termination.
    // SAFETY: the descriptor is valid for the duration of this call, and flock
    // does not retain the descriptor after returning.
    let result = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    sync_dir(root)?;
    Ok(lock)
}

#[cfg(not(unix))]
fn acquire_process_lock(_root: &FsPath) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "process locking and durable directory sync require a Unix filesystem",
    ))
}

#[derive(Default)]
struct RecoveryReport {
    removed_staging: usize,
    removed_pointer_temps: usize,
    invalid_sites: usize,
}

fn recover_data_dir(root: &FsPath) -> io::Result<RecoveryReport> {
    let mut report = RecoveryReport::default();

    for site_entry in fs::read_dir(root)? {
        let site_entry = site_entry?;
        if !site_entry.file_type()?.is_dir() {
            continue;
        }
        let site = site_entry.path();
        let mut changed = false;

        for entry in fs::read_dir(&site)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file_type = entry.file_type()?;

            if let Some(id) = name.strip_prefix(".staging-") {
                if valid_release(id) && file_type.is_dir() {
                    fs::remove_dir_all(entry.path())?;
                    report.removed_staging += 1;
                    changed = true;
                }
            } else if let Some(id) = name.strip_prefix(".current-") {
                if valid_release(id) && file_type.is_file() {
                    fs::remove_file(entry.path())?;
                    report.removed_pointer_temps += 1;
                    changed = true;
                }
            }
        }

        if changed {
            sync_dir(&site)?;
        }

        match fs::symlink_metadata(site.join("current")) {
            Ok(_) => {
                if let Err(err) = current(&site) {
                    report.invalid_sites += 1;
                    eprintln!(
                        "recovery: site {} has an invalid active release; leaving it offline: {err}",
                        site.display()
                    );
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                // A site without a committed pointer stays offline. Never
                // guess an active release from directory ordering or timestamps.
            }
            Err(err) => return Err(err),
        }
    }

    Ok(report)
}

#[derive(Default)]
struct GcReport {
    removed_releases: usize,
    freed_bytes: u64,
    host_usage_bytes: u64,
    host_over_quota: bool,
    over_quota_sites: Vec<String>,
}

struct ReleaseRecord {
    site_name: String,
    id: String,
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
    active: bool,
    pending: bool,
    protected_site: bool,
    deleted: bool,
}

fn directory_size(root: &FsPath) -> io::Result<u64> {
    let metadata = fs::symlink_metadata(root)?;
    if !metadata.file_type().is_dir() {
        return Err(invalid_data("release path is not a real directory"));
    }

    let mut pending = vec![root.to_path_buf()];
    let mut total = 0u64;
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.file_type().is_dir() {
                pending.push(entry.path());
            } else if metadata.file_type().is_file() {
                total = total
                    .checked_add(metadata.len())
                    .ok_or_else(|| invalid_data("release size overflow"))?;
            } else {
                return Err(invalid_data("unexpected special file in release"));
            }
        }
    }
    Ok(total)
}

fn scan_release_records(
    root: &FsPath,
    pending_release: Option<(&str, &str)>,
) -> io::Result<Vec<ReleaseRecord>> {
    let mut records = Vec::new();
    for site_entry in fs::read_dir(root)? {
        let site_entry = site_entry?;
        if !site_entry.file_type()?.is_dir() {
            continue;
        }
        let site_name = site_entry
            .file_name()
            .into_string()
            .map_err(|_| invalid_data("site directory name is not UTF-8"))?;
        if !valid_site(&site_name) {
            continue;
        }
        let site_path = site_entry.path();
        let releases_path = site_path.join("releases");
        let releases_metadata = match fs::symlink_metadata(&releases_path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !releases_metadata.file_type().is_dir() {
            return Err(invalid_data("releases path is not a real directory"));
        }

        // A missing or corrupt current pointer is ambiguous. Preserve every
        // release for that site rather than guessing which one is disposable.
        let active = current(&site_path).ok();
        let protect_all = active.is_none();

        for release_entry in fs::read_dir(&releases_path)? {
            let release_entry = release_entry?;
            if !release_entry.file_type()?.is_dir() {
                return Err(invalid_data("unexpected non-directory in releases"));
            }
            let id = release_entry
                .file_name()
                .into_string()
                .map_err(|_| invalid_data("release id is not UTF-8"))?;
            if !valid_release(&id) {
                return Err(invalid_data("unexpected entry in releases directory"));
            }
            let path = release_entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            let bytes = directory_size(&path)?;
            let modified = metadata.modified()?;
            let pending = pending_release
                .map(|(pending_site, pending_id)| pending_site == site_name && pending_id == id)
                .unwrap_or(false);
            records.push(ReleaseRecord {
                site_name: site_name.clone(),
                id: id.clone(),
                path,
                bytes,
                modified,
                active: active.as_deref() == Some(id.as_str()),
                pending,
                protected_site: protect_all,
                deleted: false,
            });
        }
    }
    Ok(records)
}

fn usage_by_site(records: &[ReleaseRecord]) -> BTreeMap<String, u64> {
    let mut usage = BTreeMap::new();
    for record in records.iter().filter(|record| !record.deleted) {
        usage
            .entry(record.site_name.clone())
            .and_modify(|bytes: &mut u64| *bytes = bytes.saturating_add(record.bytes))
            .or_insert(record.bytes);
    }
    usage
}

fn host_usage(records: &[ReleaseRecord]) -> u64 {
    records
        .iter()
        .filter(|record| !record.deleted)
        .fold(0u64, |total, record| total.saturating_add(record.bytes))
}

fn remove_release_record(
    records: &mut [ReleaseRecord],
    index: usize,
    report: &mut GcReport,
) -> io::Result<()> {
    let path = records[index].path.clone();
    let bytes = records[index].bytes;
    let releases_path = path
        .parent()
        .ok_or_else(|| invalid_data("release has no parent directory"))?;
    fs::remove_dir_all(&path)?;
    sync_dir(releases_path)?;
    records[index].deleted = true;
    report.removed_releases += 1;
    report.freed_bytes = report.freed_bytes.saturating_add(bytes);
    Ok(())
}

fn collect_garbage_with_limits(
    root: &FsPath,
    pending_release: Option<(&str, &str)>,
    retain_releases: usize,
    site_quota_bytes: u64,
    host_quota_bytes: u64,
) -> io::Result<GcReport> {
    let mut records = scan_release_records(root, pending_release)?;
    let mut report = GcReport::default();

    let mut by_site: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, record) in records.iter().enumerate() {
        by_site
            .entry(record.site_name.clone())
            .or_default()
            .push(index);
    }

    // First apply count-based retention. Always preserve the active release,
    // the release currently being published, and every release in an
    // ambiguous/offline site.
    let mut retention_candidates = Vec::new();
    for indices in by_site.values_mut() {
        indices.sort_by(|left, right| {
            records[*right]
                .modified
                .cmp(&records[*left].modified)
                .then_with(|| records[*right].id.cmp(&records[*left].id))
        });
        for (position, index) in indices.iter().copied().enumerate() {
            let record = &records[index];
            if position >= retain_releases
                && !record.active
                && !record.pending
                && !record.protected_site
            {
                retention_candidates.push(index);
            }
        }
    }
    for index in retention_candidates {
        remove_release_record(&mut records, index, &mut report)?;
    }

    // Then enforce each site's byte quota by removing its oldest disposable
    // releases. The active and pending releases are never candidates.
    let site_usage = usage_by_site(&records);
    for (site_name, mut used) in site_usage {
        if used <= site_quota_bytes {
            continue;
        }
        let mut candidates: Vec<usize> = records
            .iter()
            .enumerate()
            .filter(|(_, record)| {
                record.site_name == site_name
                    && !record.deleted
                    && !record.active
                    && !record.pending
                    && !record.protected_site
            })
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by(|left, right| {
            records[*left]
                .modified
                .cmp(&records[*right].modified)
                .then_with(|| records[*left].id.cmp(&records[*right].id))
        });
        for index in candidates {
            if used <= site_quota_bytes {
                break;
            }
            let bytes = records[index].bytes;
            remove_release_record(&mut records, index, &mut report)?;
            used = used.saturating_sub(bytes);
        }
    }

    // Finally enforce the host-wide quota across all sites, oldest first.
    let mut used = host_usage(&records);
    if used > host_quota_bytes {
        let mut candidates: Vec<usize> = records
            .iter()
            .enumerate()
            .filter(|(_, record)| {
                !record.deleted && !record.active && !record.pending && !record.protected_site
            })
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by(|left, right| {
            records[*left]
                .modified
                .cmp(&records[*right].modified)
                .then_with(|| records[*left].site_name.cmp(&records[*right].site_name))
                .then_with(|| records[*left].id.cmp(&records[*right].id))
        });
        for index in candidates {
            if used <= host_quota_bytes {
                break;
            }
            let bytes = records[index].bytes;
            remove_release_record(&mut records, index, &mut report)?;
            used = used.saturating_sub(bytes);
        }
    }

    let final_site_usage = usage_by_site(&records);
    report.host_usage_bytes = host_usage(&records);
    report.host_over_quota = report.host_usage_bytes > host_quota_bytes;
    report.over_quota_sites = final_site_usage
        .into_iter()
        .filter(|(_, bytes)| *bytes > site_quota_bytes)
        .map(|(site, _)| site)
        .collect();
    Ok(report)
}

fn collect_garbage(root: &FsPath, pending_release: Option<(&str, &str)>) -> io::Result<GcReport> {
    collect_garbage_with_limits(
        root,
        pending_release,
        MAX_RETAINED_RELEASES,
        MAX_SITE_STORAGE_BYTES,
        MAX_HOST_STORAGE_BYTES,
    )
}

fn storage_usage(root: &FsPath) -> io::Result<(u64, Vec<Value>)> {
    let records = scan_release_records(root, None)?;
    let mut sites: BTreeMap<String, (u64, usize)> = BTreeMap::new();
    for record in records.iter() {
        let entry = sites.entry(record.site_name.clone()).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(record.bytes);
        entry.1 = entry.1.saturating_add(1);
    }
    let host_bytes = host_usage(&records);
    let site_values = sites
        .into_iter()
        .map(|(site, (used_bytes, release_count))| {
            json!({
                "site": site,
                "used_bytes": used_bytes,
                "quota_bytes": MAX_SITE_STORAGE_BYTES,
                "release_count": release_count
            })
        })
        .collect();
    Ok((host_bytes, site_values))
}

#[cfg(unix)]
fn available_disk_bytes(path: &FsPath) -> io::Result<u64> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| invalid_data("invalid data directory path"))?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is a valid NUL-terminated C string and stats points to
    // writable storage for the statvfs result.
    let result = unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: statvfs initialized stats after returning success.
    let stats = unsafe { stats.assume_init() };
    Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
}

#[cfg(not(unix))]
fn available_disk_bytes(_path: &FsPath) -> io::Result<u64> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "disk reserve checks require a Unix filesystem",
    ))
}

fn archive_declared_size(body: &Bytes) -> Result<u64, ApiError> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(body.clone())).map_err(|_| bad("invalid ZIP"))?;
    archive
        .validate_header_consistency()
        .map_err(|_| bad("inconsistent or duplicate ZIP entry metadata"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(bad("too many ZIP entries"));
    }
    let mut total = 0u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|_| bad("invalid ZIP entry"))?;
        total = total
            .checked_add(entry.size())
            .ok_or_else(|| bad("unpacked ZIP size overflow"))?;
        if total > MAX_UNPACKED {
            return Err(bad("unpacked ZIP exceeds limit"));
        }
    }
    Ok(total)
}

fn storage_full() -> ApiError {
    (
        StatusCode::INSUFFICIENT_STORAGE,
        "storage quota or free-space reserve exceeded".into(),
    )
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

fn unpack(body: Bytes, target: &FsPath) -> Result<u64, ApiError> {
    unpack_with_limit(body, target, MAX_UNPACKED)
}

fn unpack_with_limit(body: Bytes, target: &FsPath, max_unpacked: u64) -> Result<u64, ApiError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(body)).map_err(|_| bad("invalid ZIP"))?;
    // This validates local/central header agreement, overlapping entries,
    // and rejects duplicate names in the central directory.
    archive
        .validate_header_consistency()
        .map_err(|_| bad("inconsistent or duplicate ZIP entry metadata"))?;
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
        let remaining = max_unpacked - total;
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
            out.sync_all().map_err(internal)?;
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
    Ok(total)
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
        let (host_used_bytes, sites) = storage_usage(&state.root).map_err(internal)?;
        let free_bytes = available_disk_bytes(&state.root).map_err(internal)?;
        Ok(Json(json!({
            "host_used_bytes": host_used_bytes,
            "host_quota_bytes": MAX_HOST_STORAGE_BYTES,
            "free_bytes": free_bytes,
            "reserved_free_bytes": MIN_FREE_DISK_BYTES,
            "max_site_storage_bytes": MAX_SITE_STORAGE_BYTES,
            "max_retained_releases": MAX_RETAINED_RELEASES,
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
        let report = collect_garbage(&state.root, None).map_err(internal)?;
        Ok(Json(json!({
            "removed_releases": report.removed_releases,
            "freed_bytes": report.freed_bytes,
            "host_used_bytes": report.host_usage_bytes,
            "host_quota_bytes": MAX_HOST_STORAGE_BYTES,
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
        let declared_size = archive_declared_size(&body)?;
        let free_before = available_disk_bytes(&state.root).map_err(internal)?;
        if free_before.saturating_sub(MIN_FREE_DISK_BYTES) < declared_size {
            return Err(storage_full());
        }

        let id = Uuid::new_v4().to_string();
        create_dir_durable(&path).map_err(internal)?;
        let releases = path.join("releases");
        create_dir_durable(&releases).map_err(internal)?;
        let staging = path.join(format!(".staging-{id}"));
        fs::create_dir(&staging).map_err(internal)?;
        sync_dir(&path).map_err(internal)?;
        let result = (|| {
            let unpacked = unpack(body, &staging)?;
            sync_tree_dirs(&staging).map_err(internal)?;
            // Retention order is based on release directory mtime, so stamp it
            // at completion rather than inheriting the ZIP's entry order.
            mark_release_created(&staging).map_err(internal)?;
            let release = releases.join(&id);
            fs::rename(&staging, &release).map_err(internal)?;
            // Persist both sides of the rename before quota collection/publication.
            sync_dir(&path).map_err(internal)?;
            sync_dir(&releases).map_err(internal)?;

            // Gateway requests hold a read lease until ServeDir has opened the
            // requested file. GC and pointer changes take the exclusive lease.
            let _release_guard = state.release_lock.blocking_write();
            let gc = collect_garbage(&state.root, Some((site.as_str(), id.as_str())))
                .map_err(internal)?;
            if gc.host_over_quota || gc.over_quota_sites.iter().any(|name| name == &site) {
                fs::remove_dir_all(&release).map_err(internal)?;
                sync_dir(&releases).map_err(internal)?;
                return Err(storage_full());
            }
            let free_after_extract = available_disk_bytes(&state.root).map_err(internal)?;
            if free_after_extract < MIN_FREE_DISK_BYTES {
                fs::remove_dir_all(&release).map_err(internal)?;
                sync_dir(&releases).map_err(internal)?;
                return Err(storage_full());
            }

            if let Err(err) = activate(&path, &id) {
                if !err.pointer_updated {
                    if let Err(cleanup) = fs::remove_dir_all(&release) {
                        eprintln!("failed to clean unpublished release {id}: {cleanup}");
                    } else if let Err(sync_error) = sync_dir(&releases) {
                        eprintln!("failed to sync release cleanup for {id}: {sync_error}");
                    }
                } else {
                    eprintln!("activation of release {id} is visible but not confirmed durable; retaining release");
                }
                return Err(internal(err.source));
            }

            let mut removed_releases = gc.removed_releases;
            let mut freed_bytes = gc.freed_bytes;
            match collect_garbage(&state.root, None) {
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
            } else if let Err(sync_error) = sync_dir(&path) {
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
        if !release_is_complete(&path, &id) {
            return Err(missing());
        }
        let _release_guard = state.release_lock.blocking_write();
        activate(&path, &id).map_err(|err| internal(err.source))?;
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
    let id = match current(&path) {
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
        .route_layer(middleware::from_fn_with_state(state.clone(), admin_guard))
        .route("/health", get(health))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .layer(middleware::from_fn(api_request_guard))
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
    // systemd supplies the secret through a private credential directory.
    // Keep PAAS_TOKEN as a convenient development fallback.
    let token = if let Some(directory) = std::env::var_os("CREDENTIALS_DIRECTORY") {
        fs::read_to_string(PathBuf::from(directory).join("api-token"))?
    } else {
        std::env::var("PAAS_TOKEN").unwrap_or_default()
    };
    let token = token.trim().to_owned();
    if !(32..=128).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(
            "set PAAS_TOKEN or provide a valid systemd api-token credential (32–128 alphanumeric characters)"
                .into(),
        );
    }
    let root = PathBuf::from(std::env::var("PAAS_DATA_DIR").unwrap_or_else(|_| "data".into()));
    fs::create_dir_all(&root)?;
    let root = fs::canonicalize(root)?;
    let _process_lock = acquire_process_lock(&root).map_err(|err| {
        if err.kind() == io::ErrorKind::WouldBlock {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                "another local-paas process already owns PAAS_DATA_DIR",
            )
        } else {
            err
        }
    })?;
    let recovery = recover_data_dir(&root)?;
    eprintln!(
        "recovery: removed {} abandoned staging dirs and {} temporary pointers; {} sites left offline",
        recovery.removed_staging, recovery.removed_pointer_temps, recovery.invalid_sites
    );
    let state = AppState {
        root,
        token: Arc::from(token),
        admission: Arc::new(Semaphore::new(MAX_ADMIN_IN_FLIGHT)),
        rate_limit: Arc::new(Mutex::new(AdminRateLimit::new())),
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
            rate_limit: Arc::new(Mutex::new(AdminRateLimit::new())),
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
        assert!(constant_time_eq(TOKEN.as_bytes(), TOKEN.as_bytes()));
        let mut wrong = TOKEN.as_bytes().to_vec();
        let last = wrong.len() - 1;
        wrong[last] ^= 1;
        assert!(!constant_time_eq(TOKEN.as_bytes(), &wrong));
        assert!(!constant_time_eq(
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
            let mut limit = state.rate_limit.lock().unwrap();
            limit.requests = MAX_ADMIN_REQUESTS_PER_MINUTE;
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
        assert_eq!(payload["host_quota_bytes"], MAX_HOST_STORAGE_BYTES);
        assert!(payload["free_bytes"].as_u64().unwrap() > 0);
        assert_eq!(payload["reserved_free_bytes"], MIN_FREE_DISK_BYTES);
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
