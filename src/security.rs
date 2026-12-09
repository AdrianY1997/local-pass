use axum::{
    extract::{Request, State},
    http::{header, uri::Authority, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::AppState;

pub(super) const MAX_ADMIN_IN_FLIGHT: usize = 4;
pub(super) const MAX_ADMIN_REQUESTS_PER_MINUTE: usize = 120;

pub(super) type AdminPermit = Arc<OwnedSemaphorePermit>;

pub(super) struct AdminRateLimit {
    window_started: Instant,
    pub(super) requests: usize,
}

impl AdminRateLimit {
    fn new() -> Self {
        Self {
            window_started: Instant::now(),
            requests: 0,
        }
    }
}

/// Authentication and admission controls shared by the administrative API.
#[derive(Clone)]
pub(super) struct SecurityState {
    token: Arc<str>,
    pub(super) admission: Arc<Semaphore>,
    pub(super) rate_limit: Arc<Mutex<AdminRateLimit>>,
}

impl SecurityState {
    pub(super) fn new(token: String) -> Self {
        Self {
            token: Arc::from(token),
            admission: Arc::new(Semaphore::new(MAX_ADMIN_IN_FLIGHT)),
            rate_limit: Arc::new(Mutex::new(AdminRateLimit::new())),
        }
    }
}

pub(super) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    use subtle::ConstantTimeEq;

    bool::from(left.ct_eq(right))
}

fn authorized(state: &SecurityState, headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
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

fn take_admin_rate_limit(state: &SecurityState) -> Result<(), u64> {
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
pub(super) async fn admin_guard(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    if let Err(retry_after) = take_admin_rate_limit(&state.security) {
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
    if let Err(error) = authorized(&state.security, request.headers()) {
        return error.into_response();
    }
    let permit = match state.security.admission.clone().try_acquire_owned() {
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

pub(super) async fn api_request_guard(request: Request, next: Next) -> Response {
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
