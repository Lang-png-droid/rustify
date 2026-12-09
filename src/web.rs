//! Local HTTP player: one HTML page, a JSON state endpoint and a seek
//! endpoint. The page polls the state once per second.
//!
//! The token is generated per process and is part of every URL. A wrong token
//! is indistinguishable from an unknown path.

use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, LazyLock, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{Method, Request, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tracing::{error, info};

use crate::audio::{Shared, Snapshot};

const PORT: u16 = 64720;

static BASE_URL: OnceLock<String> = OnceLock::new();

/// 128 bits of hex, seeded by `RandomState`'s per-process keys.
static TOKEN: LazyLock<String> = LazyLock::new(|| {
    let state = RandomState::new();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut first = state.build_hasher();
    first.write_u128(nanos);
    first.write_u32(std::process::id());
    let mut second = state.build_hasher();
    second.write_u64(first.finish());
    format!("{:016x}{:016x}", first.finish(), second.finish())
});

/// The address for Discord panel buttons. `None` until the listener is bound.
pub fn player_url(guild_id: u64) -> Option<String> {
    BASE_URL
        .get()
        .map(|base| format!("{base}/{guild_id}/"))
}

pub async fn spawn(state: Arc<Shared>) -> Result<(), String> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| format!("Gagal membuka port {PORT}: {error}"))?;
    let base = format!("http://{address}/{}", TOKEN.as_str());
    let _ = BASE_URL.set(base.clone());
    info!("Player lokal: {base}/<guild_id>/");

    let app = Router::new().fallback(handle).with_state(state);
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            error!("Server player berhenti: {error}");
        }
    });
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Route {
    Page,
    State,
    Seek,
}

/// Parses `/{token}/{guild_id}/[state|seek]`. A wrong token and an unknown
/// path are both rejected without saying which one was wrong.
fn parse_player_path(path: &str, token: &str) -> Option<(u64, Route)> {
    let mut parts = path.trim_start_matches('/').split('/');
    if parts.next()? != token {
        return None;
    }
    let guild = parts.next()?.parse::<u64>().ok()?;
    let route = match parts.next() {
        None | Some("") => Route::Page,
        Some("state") if parts.next().is_none() => Route::State,
        Some("seek") if parts.next().is_none() => Route::Seek,
        _ => return None,
    };
    Some((guild, route))
}

/// Clamps a seek to the track's bounds. Rewinding is allowed: songbird
/// rebuilds an unseekable HTTP stream from its retained composer, which
/// re-resolves the same track with yt-dlp.
fn seek_target(target_ms: u64, duration_ms: Option<u64>) -> u64 {
    match duration_ms {
        Some(duration) => target_ms.min(duration),
        None => target_ms,
    }
}

/// Accepts a signed millisecond offset and clamps negative values to the
/// start of the track.
fn position_ms(value: &Value) -> Option<u64> {
    Some(value.get("position_ms")?.as_i64()?.max(0) as u64)
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The JSON state payload, kept identical to the former SSE `data:` object.
fn state_json(guild_id: u64, snapshot: &Snapshot) -> Value {
    json!({
        "guild_id": guild_id,
        "title": snapshot.title.as_deref().unwrap_or(""),
        "position_ms": millis(snapshot.position),
        "duration_ms": snapshot.duration.map(millis),
        "paused": snapshot.paused,
        "playing": snapshot.playing,
        "queue_len": snapshot.queue_len,
    })
}

async fn handle(State(state): State<Arc<Shared>>, request: Request<Body>) -> Response {
    let path = request.uri().path().to_string();
    let method = request.method().clone();
    let Some((guild, route)) = parse_player_path(&path, TOKEN.as_str()) else {
        return not_found();
    };

    match (route, method) {
        (Route::Page, Method::GET) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
            include_str!("../assets/player/index.html"),
        )
            .into_response(),
        (Route::State, Method::GET) => state_json_response(state, guild).await,
        (Route::Seek, Method::POST) => seek(state, guild, request).await,
        _ => not_found(),
    }
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

fn ok() -> Response {
    Json(json!({ "ok": true })).into_response()
}

fn bad_request(error: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "ok": false, "error": error })),
    )
        .into_response()
}

async fn state_json_response(shared: Arc<Shared>, guild: u64) -> Response {
    Json(state_json(guild, &shared.snapshot(guild).await)).into_response()
}

async fn seek(state: Arc<Shared>, guild: u64, request: Request<Body>) -> Response {
    let Ok(body) = to_bytes(request.into_body(), 64 * 1024).await else {
        return bad_request("Tubuh permintaan tidak dapat dibaca.");
    };
    let Ok(value) = serde_json::from_slice::<Value>(&body) else {
        return bad_request("JSON tidak valid.");
    };
    let Some(target_ms) = position_ms(&value) else {
        return bad_request("position_ms diperlukan.");
    };
    let snapshot = state.snapshot(guild).await;
    let target_ms = seek_target(target_ms, snapshot.duration.map(millis));
    match state.seek(guild, Duration::from_millis(target_ms)).await {
        Ok(()) => ok(),
        Err(error) => bad_request(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_accepts_its_token_and_guild() {
        let token = "abc123";
        assert_eq!(
            parse_player_path(&format!("/{token}/42/"), token),
            Some((42, Route::Page))
        );
        assert_eq!(
            parse_player_path(&format!("/{token}/42/state"), token),
            Some((42, Route::State))
        );
        assert_eq!(
            parse_player_path(&format!("/{token}/42/seek"), token),
            Some((42, Route::Seek))
        );
    }

    #[test]
    fn path_rejects_wrong_token_and_unknown_routes() {
        let token = "abc123";
        for path in [
            "/wrong/42/",
            "/wrong/42/state",
            "/abc123/not-a-guild/",
            "/abc123/42/other",
            "/abc123/42/state/extra",
            "/abc123",
            "/",
        ] {
            assert_eq!(parse_player_path(path, token), None, "{path}");
        }
    }

    #[test]
    fn seek_clamps_to_the_track_bounds() {
        assert_eq!(seek_target(300_000, Some(250_000)), 250_000);
        assert_eq!(seek_target(90_000, None), 90_000);
        assert_eq!(seek_target(9_000, Some(250_000)), 9_000);
        assert_eq!(seek_target(0, Some(250_000)), 0);
    }

    #[test]
    fn negative_position_clamps_to_zero() {
        let value = json!({ "position_ms": -5_000 });
        assert_eq!(position_ms(&value), Some(0));
        assert_eq!(position_ms(&json!({})), None);
    }

    #[test]
    fn state_payload_keeps_null_duration() {
        let snapshot = Snapshot {
            title: None,
            position: Duration::from_secs(154),
            duration: None,
            paused: false,
            playing: true,
            queue_len: 3,
        };
        let value = state_json(123, &snapshot);
        assert_eq!(value["guild_id"], 123);
        assert_eq!(value["title"], "");
        assert_eq!(value["position_ms"], 154_000);
        assert!(value["duration_ms"].is_null());
        assert_eq!(value["paused"], false);
        assert_eq!(value["playing"], true);
        assert_eq!(value["queue_len"], 3);
    }
}
