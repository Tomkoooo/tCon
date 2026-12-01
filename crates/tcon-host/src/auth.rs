//! The `/api` guard: failed-login rate limit, `Origin` check, bearer token (the host token, or a
//! paired device's session token, see [`crate::remote`]). The guard puts the [`Caller`] into
//! the request for the handlers' scope checks.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use parking_lot::Mutex;

use crate::AppState;
use crate::devices::{AuthError, PairRequest};
use crate::error::ApiError;
use crate::remote::{Caller, PendingInfo, SessionGrant, SessionRequest};
use crate::token;

pub const MAX_FAILURES: u32 = 10;
pub const WINDOW: Duration = Duration::from_secs(60);

/// Failed logins per client IP: (count, start of the window).
#[derive(Default)]
pub struct Limiter(Mutex<HashMap<IpAddr, (u32, Instant)>>);

impl Limiter {
    fn blocked(&self, ip: IpAddr) -> bool {
        let mut m = self.0.lock();
        match m.get(&ip) {
            Some((_, start)) if start.elapsed() >= WINDOW => {
                m.remove(&ip);
                false
            }
            Some((n, _)) => *n >= MAX_FAILURES,
            None => false,
        }
    }
    fn fail(&self, ip: IpAddr) {
        let mut m = self.0.lock();
        // Forget stale entries so the map can't grow without bound.
        m.retain(|_, (_, start)| start.elapsed() < WINDOW);
        m.entry(ip).or_insert((0, Instant::now())).0 += 1;
    }
}

/// `Origin` is fine when absent (curl, native clients), equal to the origin this host was
/// reached at, or explicitly allowed (`--allow-origin`).
fn origin_ok(headers: &HeaderMap, allowed: &[String]) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    let origin = origin.trim_end_matches('/');
    if allowed.iter().any(|a| a.trim_end_matches('/') == origin) {
        return true;
    }
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    !host.is_empty() && (origin == format!("http://{host}") || origin == format!("https://{host}"))
}

fn given_token(req: &Request) -> Option<String> {
    if let Some(v) = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        return v.strip_prefix("Bearer ").map(|t| t.trim().to_string());
    }
    // EventSource and WebSocket can't set headers: the events stream and the terminal sockets
    // may pass `?token=`.
    let path = req.uri().path();
    if path.ends_with("/events") || path.ends_with("/term") || path.ends_with("/term/ws") {
        return req
            .uri()
            .query()?
            .split('&')
            .find_map(|kv| kv.strip_prefix("token="))
            .map(str::to_string);
    }
    None
}

fn client_ip(req: &Request) -> IpAddr {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// The caller a token stands for: the host token is the owner, else a device session.
fn caller_for(st: &AppState, given: &str) -> Option<Caller> {
    if token::matches(&st.token, given) {
        return Some(Caller::owner());
    }
    st.remote.as_ref()?.session(given)
}

pub async fn guard(State(st): State<Arc<AppState>>, mut req: Request, next: Next) -> Response {
    let ip = client_ip(&req);
    if st.limiter.blocked(ip) {
        return ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many failed logins, try again in a minute",
        )
        .into_response();
    }
    if !origin_ok(req.headers(), &st.allow_origins) {
        return ApiError::forbidden("origin not allowed").into_response();
    }
    match given_token(&req).and_then(|t| caller_for(&st, &t)) {
        Some(caller) => {
            req.extensions_mut().insert(caller);
            next.run(req).await
        }
        None => {
            st.limiter.fail(ip);
            ApiError::new(StatusCode::UNAUTHORIZED, "missing or wrong token").into_response()
        }
    }
}

/// Guard of the pairing endpoints: rate limit and `Origin`, no token; 404 without pairing.
pub async fn open_guard(State(st): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if st.remote.is_none() {
        return ApiError::not_found("pairing is off on this host").into_response();
    }
    if st.limiter.blocked(client_ip(&req)) {
        return ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many failed attempts, try again in a minute",
        )
        .into_response();
    }
    if !origin_ok(req.headers(), &st.allow_origins) {
        return ApiError::forbidden("origin not allowed").into_response();
    }
    next.run(req).await
}

fn auth_error(e: AuthError) -> ApiError {
    let status = match e {
        AuthError::Locked => StatusCode::TOO_MANY_REQUESTS,
        AuthError::Malformed(_) => StatusCode::BAD_REQUEST,
        AuthError::UnknownDevice => StatusCode::FORBIDDEN,
        AuthError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::UNAUTHORIZED,
    };
    let msg = match e {
        // Paired but not approved yet looks the same as unknown: keep asking.
        AuthError::UnknownDevice => "not paired, or not approved on the host yet".to_string(),
        e => e.to_string(),
    };
    ApiError::new(status, msg)
}

/// `POST /api/pair`: a new device answers the pairing link. The host user approves it on screen.
pub async fn pair(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<PairRequest>,
) -> Result<Json<PendingInfo>, ApiError> {
    let remote = st
        .remote
        .as_ref()
        .ok_or_else(|| ApiError::not_found("pairing is off"))?;
    match remote.pair_request(&req) {
        Ok(mut p) => {
            // The device doesn't need to see the code it must not know.
            p.terminal_code.clear();
            Ok(Json(p))
        }
        Err(e) => {
            if !matches!(e, AuthError::NoOffer | AuthError::OfferExpired) {
                st.limiter.fail(addr.ip());
            }
            Err(auth_error(e))
        }
    }
}

/// `POST /api/session`: a paired device signs in with its key and gets a session token.
pub async fn session(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<SessionRequest>,
) -> Result<Json<SessionGrant>, ApiError> {
    let remote = st
        .remote
        .as_ref()
        .ok_or_else(|| ApiError::not_found("pairing is off"))?;
    remote.open_session(&req).map(Json).map_err(|e| {
        if !matches!(e, AuthError::UnknownDevice) {
            st.limiter.fail(addr.ip());
        }
        auth_error(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn origin_rules() {
        let mut h = HeaderMap::new();
        assert!(origin_ok(&h, &[]));
        h.insert(header::HOST, HeaderValue::from_static("box:8787"));
        h.insert(header::ORIGIN, HeaderValue::from_static("http://box:8787"));
        assert!(origin_ok(&h, &[]));
        h.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        assert!(!origin_ok(&h, &[]));
        assert!(origin_ok(&h, &["https://evil.example/".into()]));
    }

    #[test]
    fn limiter_blocks_after_max_failures() {
        let l = Limiter::default();
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        for _ in 0..MAX_FAILURES {
            assert!(!l.blocked(ip));
            l.fail(ip);
        }
        assert!(l.blocked(ip));
        assert!(!l.blocked(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
    }
}
