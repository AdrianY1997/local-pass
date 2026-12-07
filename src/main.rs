use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::{self, Cursor, Read},
    path::{Component, Path as FsPath, PathBuf},
    sync::Arc,
};
use tower::ServiceExt;
use tower_http::services::ServeDir;
use uuid::Uuid;

const MAX_UPLOAD: usize = 32 * 1024 * 1024;
const MAX_UNPACKED: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
type ApiError = (StatusCode, String);
type ApiResult = Result<Json<Value>, ApiError>;

#[derive(Clone)]
struct AppState {
    root: PathBuf,
    token: Arc<str>,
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
            fs::create_dir_all(path).map_err(internal)?;
            continue;
        }
        let remaining = MAX_UNPACKED - total;
        if entry.size() > remaining {
            return Err(bad("unpacked ZIP exceeds limit"));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(internal)?;
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|_| bad("duplicate or invalid ZIP path"))?;
        let count = io::copy(&mut (&mut entry).take(remaining + 1), &mut out).map_err(internal)?;
        if count > remaining {
            return Err(bad("unpacked ZIP exceeds limit"));
        }
        total += count;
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
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    authorized(&state, &headers)?;
    let path = site_path(&state, &site)?;
    tokio::task::spawn_blocking(move || {
        let id = Uuid::new_v4().to_string();
        let releases = path.join("releases");
        fs::create_dir_all(&releases).map_err(internal)?;
        let staging = path.join(format!(".staging-{id}"));
        fs::create_dir(&staging).map_err(internal)?;
        let result = (|| {
            unpack(body, &staging)?;
            fs::rename(&staging, releases.join(&id)).map_err(internal)?;
            activate(&path, &id).map_err(internal)?;
            Ok(Json(json!({"site": site, "release": id, "url": format!("http://{site}.localhost:8081/")})))
        })();
        if result.is_err() { let _ = fs::remove_dir_all(&staging); }
        result
    }).await.map_err(internal)?
}

async fn history(
    State(state): State<AppState>,
    Path(site): Path<String>,
    headers: HeaderMap,
) -> ApiResult {
    authorized(&state, &headers)?;
    let path = site_path(&state, &site)?;
    tokio::task::spawn_blocking(move || {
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
    headers: HeaderMap,
) -> ApiResult {
    authorized(&state, &headers)?;
    let path = site_path(&state, &site)?;
    if !valid_release(&id) {
        return Err(bad("invalid release id"));
    }
    tokio::task::spawn_blocking(move || {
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
    let name = host.split(':').next().unwrap_or("").to_ascii_lowercase();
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
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-cache"),
            );
            response
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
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
    };
    let api = Router::new()
        .route("/health", get(health))
        .route("/sites/{site}/deployments", post(deploy).get(history))
        .route("/sites/{site}/rollback/{id}", post(rollback))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .with_state(state.clone());
    let gateway = Router::new().fallback(serve_site).with_state(state);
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
}
