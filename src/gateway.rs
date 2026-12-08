use axum::{
    body::Body,
    extract::{Request, State},
    http::{header, uri::Authority, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};
use std::time::Duration;
use tower::ServiceExt;
use tower_http::services::ServeDir;

use super::{storage, valid_site, AppState};

const GATEWAY_DISPATCH_TIMEOUT: Duration = Duration::from_secs(10);

async fn gateway_request_timeout(request: Request, next: Next) -> Response {
    match tokio::time::timeout(GATEWAY_DISPATCH_TIMEOUT, next.run(request)).await {
        Ok(response) => response,
        Err(_) => StatusCode::GATEWAY_TIMEOUT.into_response(),
    }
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

pub(super) fn gateway_router(state: AppState) -> Router {
    Router::new()
        .fallback(serve_site)
        .layer(middleware::from_fn(gateway_request_timeout))
        .with_state(state)
}
