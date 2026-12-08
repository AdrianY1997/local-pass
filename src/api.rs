use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Extension, FromRequest, Path, Query, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{fs, io};
use uuid::Uuid;

use super::catalog::ProjectRecord;
use super::security::AdminPermit;
use super::{
    archive, bad, internal, missing, security, site_path, storage, valid_release, ApiError,
    AppState,
};

pub(super) const MAX_UPLOAD: usize = 32 * 1024 * 1024;
const UPLOAD_BODY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

type ApiResult = Result<Json<Value>, ApiError>;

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
        tracing::info!(
            event = "storage.gc.completed",
            removed_releases = report.removed_releases,
            freed_bytes = report.freed_bytes,
            host_over_quota = report.host_over_quota,
            over_quota_sites = report.over_quota_sites.len(),
        );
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
    let catalog = state.catalog.clone();
    let catalog_site = site.clone();
    let result = tokio::task::spawn_blocking(move || {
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
            let free_after_extract =
                storage::available_disk_bytes(&state.root).map_err(internal)?;
            if free_after_extract < storage::MIN_FREE_DISK_BYTES {
                fs::remove_dir_all(&release).map_err(internal)?;
                storage::sync_dir(&releases).map_err(internal)?;
                return Err(storage_full());
            }

            if let Err(err) = storage::activate(&path, &id) {
                if !err.pointer_updated {
                    if let Err(cleanup) = fs::remove_dir_all(&release) {
                        tracing::error!(
                            event = "deployment.cleanup.failed",
                            release = %id,
                            error = %cleanup,
                        );
                    } else if let Err(sync_error) = storage::sync_dir(&releases) {
                        tracing::error!(
                            event = "deployment.cleanup_sync.failed",
                            release = %id,
                            error = %sync_error,
                        );
                    }
                } else {
                    tracing::warn!(
                        event = "deployment.activation_not_confirmed_durable",
                        release = %id,
                    );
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
                    tracing::warn!(
                        event = "storage.post_deploy_gc.failed",
                        error = %error,
                    );
                }
            }

            tracing::info!(
                event = "deployment.completed",
                site = %site,
                release = %id,
                unpacked_bytes = unpacked,
                gc_removed_releases = removed_releases,
                gc_freed_bytes = freed_bytes,
            );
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
                tracing::error!(
                    event = "deployment.staging_cleanup.failed",
                    staging = %staging.display(),
                    error = %cleanup,
                );
            } else if let Err(sync_error) = storage::sync_dir(&path) {
                tracing::error!(
                    event = "deployment.staging_cleanup_sync.failed",
                    staging = %staging.display(),
                    error = %sync_error,
                );
            }
        }
        result
    })
    .await
    .map_err(internal)?;

    if result.is_ok() {
        if let Err(error) = catalog.touch_site(&catalog_site).await {
            tracing::error!(
                event = "catalog.site_sync.failed",
                site = %catalog_site,
                error = %error,
            );
        }
    }
    result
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
    let catalog = state.catalog.clone();
    let catalog_site = site.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _guard = state.storage_lock.lock().map_err(internal)?;
        if !storage::release_is_complete(&path, &id) {
            return Err(missing());
        }
        let _release_guard = state.release_lock.blocking_write();
        storage::activate(&path, &id).map_err(|err| internal(err.source))?;
        tracing::info!(
            event = "deployment.rollback.completed",
            site = %site,
            release = %id,
        );
        Ok(Json(json!({"site": site, "current": id})))
    })
    .await
    .map_err(internal)?;

    if result.is_ok() {
        if let Err(error) = catalog.touch_site(&catalog_site).await {
            tracing::error!(
                event = "catalog.site_sync.failed",
                site = %catalog_site,
                error = %error,
            );
        }
    }
    result
}

#[derive(Deserialize)]
struct ProjectListParams {
    limit: Option<usize>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct UpdateProjectRequest {
    display_name: Option<String>,
    description: Option<String>,
}

const DEFAULT_PROJECT_PAGE_SIZE: usize = 25;
const MAX_PROJECT_PAGE_SIZE: usize = 100;
const MAX_PROJECT_METADATA_BODY: usize = 16 * 1024;

fn project_value(record: ProjectRecord, summary: storage::SiteSummary) -> Value {
    let url = summary
        .current_release
        .as_ref()
        .map(|_| format!("http://{}.localhost:8081/", record.slug));
    json!({
        "slug": record.slug,
        "display_name": record.display_name,
        "description": record.description,
        "created_at_unix_ms": record.created_at_unix_ms,
        "updated_at_unix_ms": record.updated_at_unix_ms,
        "status": if summary.current_release.is_some() { "active" } else { "offline" },
        "current_release": summary.current_release,
        "release_count": summary.release_count,
        "used_bytes": summary.used_bytes,
        "url": url
    })
}

fn normalize_project_field(
    value: String,
    max_chars: usize,
    allow_newlines: bool,
    field_name: &str,
) -> Result<Option<String>, ApiError> {
    let value = value.trim();
    if value.chars().count() > max_chars {
        return Err(bad(format!("{field_name} exceeds {max_chars} characters")));
    }
    if value.chars().any(|character| {
        character.is_control()
            && character != '\t'
            && (!allow_newlines || character != '\n')
    }) {
        return Err(bad(format!("{field_name} contains unsupported control characters")));
    }
    if value.is_empty() {
        Ok(None)
    } else {
        Ok(Some(value.to_owned()))
    }
}

async fn list_projects(
    State(state): State<AppState>,
    Extension(permit): Extension<AdminPermit>,
    Query(params): Query<ProjectListParams>,
) -> ApiResult {
    let _permit = permit;
    let limit = params
        .limit
        .unwrap_or(DEFAULT_PROJECT_PAGE_SIZE)
        .clamp(1, MAX_PROJECT_PAGE_SIZE);
    if params
        .cursor
        .as_deref()
        .is_some_and(|cursor| !super::valid_site(cursor))
    {
        return Err(bad("invalid project cursor"));
    }

    let mut records = state
        .catalog
        .list_projects(params.cursor.as_deref(), (limit + 1) as i64)
        .await
        .map_err(internal)?;
    let has_more = records.len() > limit;
    if has_more {
        let _ = records.pop();
    }

    let root = state.root.clone();
    let storage_lock = state.storage_lock.clone();
    let slugs: Vec<String> = records.iter().map(|record| record.slug.clone()).collect();
    let summaries = tokio::task::spawn_blocking(move || {
        let _guard = storage_lock.lock().map_err(internal)?;
        slugs
            .iter()
            .map(|slug| storage::site_summary(&root, slug).map_err(internal))
            .collect::<Result<Vec<_>, ApiError>>()
    })
    .await
    .map_err(internal)??;

    let items: Vec<Value> = records
        .into_iter()
        .zip(summaries)
        .map(|(record, summary)| project_value(record, summary))
        .collect();
    let next_cursor = if has_more {
        items
            .last()
            .and_then(|item| item.get("slug"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    } else {
        None
    };

    Ok(Json(json!({
        "items": items,
        "pagination": {
            "limit": limit,
            "next_cursor": next_cursor
        }
    })))
}

async fn get_project(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Extension(permit): Extension<AdminPermit>,
) -> ApiResult {
    let _permit = permit;
    let _ = site_path(&state, &slug)?;
    let record = state
        .catalog
        .get_project(&slug)
        .await
        .map_err(internal)?
        .ok_or_else(missing)?;

    let root = state.root.clone();
    let storage_lock = state.storage_lock.clone();
    let summary_slug = slug.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let _guard = storage_lock.lock().map_err(internal)?;
        storage::site_summary(&root, &summary_slug).map_err(internal)
    })
    .await
    .map_err(internal)??;

    Ok(Json(json!({ "project": project_value(record, summary) })))
}

async fn update_project(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Extension(permit): Extension<AdminPermit>,
    Json(payload): Json<UpdateProjectRequest>,
) -> ApiResult {
    let _permit = permit;
    let _ = site_path(&state, &slug)?;
    if payload.display_name.is_none() && payload.description.is_none() {
        return Err(bad("provide display_name or description"));
    }

    let display_name = payload
        .display_name
        .map(|value| normalize_project_field(value, 80, false, "display_name"))
        .transpose()?;
    let description = payload
        .description
        .map(|value| normalize_project_field(value, 500, true, "description"))
        .transpose()?;

    let record = state
        .catalog
        .update_project(&slug, display_name, description)
        .await
        .map_err(internal)?
        .ok_or_else(missing)?;

    let root = state.root.clone();
    let storage_lock = state.storage_lock.clone();
    let summary_slug = slug.clone();
    let summary = tokio::task::spawn_blocking(move || {
        let _guard = storage_lock.lock().map_err(internal)?;
        storage::site_summary(&root, &summary_slug).map_err(internal)
    })
    .await
    .map_err(internal)??;

    Ok(Json(json!({ "project": project_value(record, summary) })))
}

pub(super) fn api_router(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/projects", get(list_projects))
        .route(
            "/api/v1/projects/{slug}",
            get(get_project)
                .patch(update_project)
                .layer(DefaultBodyLimit::max(MAX_PROJECT_METADATA_BODY)),
        )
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
