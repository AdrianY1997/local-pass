mod api;
mod archive;
mod catalog;
mod config;
mod gateway;
mod observability;
mod security;
mod storage;

use config::Config;
use security::SecurityState;

use axum::http::StatusCode;
use std::{
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::RwLock;
use uuid::Uuid;

type ApiError = (StatusCode, String);

#[derive(Clone)]
struct AppState {
    root: PathBuf,
    catalog: catalog::Catalog,
    security: SecurityState,
    storage_lock: Arc<Mutex<()>>,
    release_lock: Arc<RwLock<()>>,
}

fn bad(message: impl Into<String>) -> ApiError {
    (StatusCode::BAD_REQUEST, message.into())
}
fn internal(err: impl std::fmt::Display) -> ApiError {
    tracing::error!(event = "storage.operation.failed", error = %err);
    (StatusCode::INTERNAL_SERVER_ERROR, "storage error".into())
}
fn missing() -> ApiError {
    (StatusCode::NOT_FOUND, "site, project or release not found".into())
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
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    observability::init();
    tracing::info!(event = "process.started");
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
    tracing::info!(
        event = "storage.recovery.completed",
        removed_staging = recovery.removed_staging,
        removed_pointer_temps = recovery.removed_pointer_temps,
        invalid_sites = recovery.invalid_sites,
    );
    let catalog = catalog::Catalog::open(root.join("catalog.sqlite3")).await?;
    let imported_sites = catalog.reconcile_filesystem(&root).await?;
    tracing::info!(
        event = "catalog.reconciliation.completed",
        imported_sites,
    );
    let state = AppState {
        root,
        catalog,
        security: SecurityState::new(token),
        storage_lock: Arc::new(Mutex::new(())),
        release_lock: Arc::new(RwLock::new(())),
    };
    let api = api::api_router(state.clone());
    let gateway = gateway::gateway_router(state.clone());
    let api_listener = tokio::net::TcpListener::bind("127.0.0.1:8080").await?;
    let gateway_listener = tokio::net::TcpListener::bind("127.0.0.1:8081").await?;
    tracing::info!(
        event = "server.listeners.bound",
        api = "127.0.0.1:8080",
        gateway = "127.0.0.1:8081"
    );
    tokio::try_join!(
        axum::serve(api_listener, api).with_graceful_shutdown(shutdown_signal()),
        axum::serve(gateway_listener, gateway).with_graceful_shutdown(shutdown_signal())
    )?;
    state.catalog.close().await;
    tracing::info!(event = "process.stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::api::{api_router, MAX_UPLOAD};
    use super::archive::{unpack, unpack_with_limit, MAX_ENTRIES, MAX_UNPACKED};
    use super::gateway::gateway_router;
    use super::storage::{
        acquire_process_lock, collect_garbage, collect_garbage_with_limits, current,
        directory_size, recover_data_dir,
    };
    use super::*;
    use axum::{
        body::{Body, Bytes},
        extract::Request,
        http::{header, Method},
    };
    use serde_json::Value;
    use std::fs::File;
    use std::{
        io::{Cursor, Write},
        path::Path as FsPath,
    };
    use tower::ServiceExt;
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
            catalog: catalog::Catalog::new(dir.0.join("catalog.sqlite3")).unwrap(),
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

    #[tokio::test]
    async fn project_catalog_api_tracks_deployments_and_updates_metadata() {
        let dir = TestDir::new();
        let state = test_state(&dir);
        state.catalog.touch_site("alpha").await.unwrap();
        state.catalog.touch_site("zeta").await.unwrap();
        let api = api_router(state);

        let unauthorized = api
            .clone()
            .oneshot(request(
                Method::GET,
                "/api/v1/projects",
                Body::empty(),
                false,
            ))
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        let deployed = api
            .clone()
            .oneshot(request(
                Method::POST,
                "/sites/demo/deployments",
                Body::from(archive(&[("index.html", "catalog-live")])),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(deployed.status(), StatusCode::OK);

        let first_page = api
            .clone()
            .oneshot(request(
                Method::GET,
                "/api/v1/projects?limit=2",
                Body::empty(),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(first_page.status(), StatusCode::OK);
        let body = axum::body::to_bytes(first_page.into_body(), 16 * 1024)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 2);
        assert_eq!(payload["items"][0]["slug"], "alpha");
        assert_eq!(payload["items"][1]["slug"], "demo");
        assert_eq!(payload["items"][1]["status"], "active");
        assert_eq!(payload["items"][1]["release_count"], 1);
        assert_eq!(payload["items"][1]["url"], "http://demo.localhost:8081/");
        assert_eq!(payload["pagination"]["next_cursor"], "demo");

        let second_page = api
            .clone()
            .oneshot(request(
                Method::GET,
                "/api/v1/projects?limit=2&cursor=demo",
                Body::empty(),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(second_page.status(), StatusCode::OK);
        let body = axum::body::to_bytes(second_page.into_body(), 16 * 1024)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["slug"], "zeta");
        assert_eq!(payload["pagination"]["next_cursor"], Value::Null);

        let patch = Request::builder()
            .method(Method::PATCH)
            .uri("/api/v1/projects/demo")
            .header(header::HOST, "127.0.0.1:8080")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                r#"{"display_name":"Demo application","description":"Managed by Local PaaS"}"#,
            ))
            .unwrap();
        let updated = api.clone().oneshot(patch).await.unwrap();
        assert_eq!(updated.status(), StatusCode::OK);
        let body = axum::body::to_bytes(updated.into_body(), 16 * 1024)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["project"]["display_name"], "Demo application");
        assert_eq!(payload["project"]["description"], "Managed by Local PaaS");

        let get = api
            .clone()
            .oneshot(request(
                Method::GET,
                "/api/v1/projects/demo",
                Body::empty(),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(get.status(), StatusCode::OK);
        let body = axum::body::to_bytes(get.into_body(), 16 * 1024)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["project"]["display_name"], "Demo application");

        let clear_name = Request::builder()
            .method(Method::PATCH)
            .uri("/api/v1/projects/demo")
            .header(header::HOST, "127.0.0.1:8080")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"display_name":""}"#))
            .unwrap();
        let cleared = api.oneshot(clear_name).await.unwrap();
        assert_eq!(cleared.status(), StatusCode::OK);
        let body = axum::body::to_bytes(cleared.into_body(), 16 * 1024)
            .await
            .unwrap();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["project"]["display_name"], Value::Null);
        assert_eq!(payload["project"]["description"], "Managed by Local PaaS");
    }

    #[tokio::test]
    async fn project_catalog_api_rejects_invalid_cursor_and_metadata() {
        let dir = TestDir::new();
        let state = test_state(&dir);
        state.catalog.touch_site("demo").await.unwrap();
        let api = api_router(state);

        let invalid_cursor = api
            .clone()
            .oneshot(request(
                Method::GET,
                "/api/v1/projects?cursor=../escape",
                Body::empty(),
                true,
            ))
            .await
            .unwrap();
        assert_eq!(invalid_cursor.status(), StatusCode::BAD_REQUEST);

        let invalid_patch = Request::builder()
            .method(Method::PATCH)
            .uri("/api/v1/projects/demo")
            .header(header::HOST, "127.0.0.1:8080")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(format!(
                r#"{{"display_name":"{}"}}"#,
                "x".repeat(81)
            )))
            .unwrap();
        let response = api.oneshot(invalid_patch).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

}
