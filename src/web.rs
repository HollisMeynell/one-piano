use crate::{
    app::App,
    playback,
    state::{ClientMessage, State},
};
use axum::{
    body::Bytes,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        DefaultBodyLimit, State as AxumState,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, get, post},
    Json, Router,
};
use serde::Serialize;
use std::{path::Path, time::Duration};
use tokio::time::{interval_at, sleep_until, timeout, Instant, MissedTickBehavior};
use tower_http::services::ServeDir;
use tracing::{debug, info, warn};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MESSAGE_SIZE: usize = 1024;

pub fn router(app: App) -> Router {
    let dist = Path::new("frontend/dist");
    if !dist.is_dir() {
        warn!("frontend/dist 不存在, 请先构建前端");
    }
    Router::new()
        .route("/api/state", get(http_state))
        .route(
            "/api/playback",
            post(upload_playback).layer(DefaultBodyLimit::max(playback::MAX_FILE_BYTES)),
        )
        .route("/api/recording/{action}", post(recording))
        .route("/ws", any(upgrade))
        .with_state(app)
        .fallback_service(ServeDir::new(dist))
}

async fn http_state(AxumState(app): AxumState<App>) -> Json<State> {
    Json(app.state())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlaybackInfo {
    title: String,
    duration_ms: u64,
}

#[derive(Serialize)]
struct ErrorResponse {
    error: String,
}

async fn recording(
    AxumState(app): AxumState<App>,
    axum::extract::Path(action): axum::extract::Path<String>,
    headers: HeaderMap,
) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "不允许跨源录制").into_response();
    }
    let start = match action.as_str() {
        "start" => true,
        "stop" => false,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match app.recording(start).await {
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Ok(Some(file)) => (
            [(
                header::CONTENT_DISPOSITION,
                "attachment; filename=recording.json",
            )],
            Json(file),
        )
            .into_response(),
        Err(error) => (StatusCode::CONFLICT, error).into_response(),
    }
}

async fn upload_playback(
    AxumState(app): AxumState<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "不允许跨源回放上传").into_response();
    }
    let score = match playback::parse(&body) {
        Ok(score) => score,
        Err(error) => {
            return (StatusCode::BAD_REQUEST, Json(ErrorResponse { error })).into_response();
        }
    };
    match app.load_playback(score).await {
        Ok((title, duration_ms)) => {
            (StatusCode::OK, Json(PlaybackInfo { title, duration_ms })).into_response()
        }
        Err(error) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorResponse { error }),
        )
            .into_response(),
    }
}

async fn upgrade(
    websocket: WebSocketUpgrade,
    headers: HeaderMap,
    AxumState(app): AxumState<App>,
) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "不允许跨源 WebSocket 连接").into_response();
    }
    websocket
        .read_buffer_size(8 * 1024)
        .write_buffer_size(8 * 1024)
        .max_message_size(MAX_MESSAGE_SIZE)
        .max_frame_size(MAX_MESSAGE_SIZE)
        .max_write_buffer_size(64 * 1024)
        .on_upgrade(move |socket| handle_socket(socket, app))
        .into_response()
}

fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    if headers.get_all(header::ORIGIN).iter().count() != 1
        || headers.get_all(header::HOST).iter().count() != 1
    {
        return false;
    }
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    let Some(authority) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    authority.eq_ignore_ascii_case(host)
}

async fn handle_socket(mut socket: WebSocket, app: App) {
    let Some(mut connection) = app.connect().await else {
        return;
    };
    let mut shutdown = connection.shutdown.clone();
    if *shutdown.borrow() {
        return;
    }

    let initial = state_message(&connection.snapshot());
    if !send_message(&mut socket, initial).await {
        return;
    }
    info!(client_id = connection.id, "网页已连接");

    let mut heartbeat = interval_at(Instant::now() + HEARTBEAT_INTERVAL, HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut last_seen = Instant::now();

    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            _ = sleep_until(last_seen + IDLE_TIMEOUT) => {
                debug!(client_id = connection.id, "网页心跳超时");
                break;
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        last_seen = Instant::now();
                        match serde_json::from_str::<ClientMessage>(&text) {
                            Ok(input) => {
                                if !connection.apply(input) {
                                    break;
                                }
                            }
                            Err(error) => {
                                debug!(client_id = connection.id, %error, "忽略无效网页消息");
                            }
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {
                        last_seen = Instant::now();
                    }
                    Some(Ok(Message::Binary(_))) => {
                        last_seen = Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                        break;
                    }
                }
            }
            changed = connection.states.changed() => {
                if changed.is_err() {
                    break;
                }
                let message = state_message(&connection.snapshot());
                if !send_message(&mut socket, message).await {
                    break;
                }
            }
            _ = heartbeat.tick() => {
                let ping = Message::Ping(vec![].into());
                if !send_message(&mut socket, ping).await {
                    break;
                }
            }
        }
    }

    let close = Message::Close(None);
    let _ = timeout(WRITE_TIMEOUT, socket.send(close)).await;
    info!(client_id = connection.id, "网页已断开");
}

fn state_message(state: &State) -> Message {
    let json = serde_json::to_string(state).expect("状态序列化不会失败");
    Message::Text(json.into())
}

async fn send_message(socket: &mut WebSocket, message: Message) -> bool {
    match timeout(WRITE_TIMEOUT, socket.send(message)).await {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            debug!(%error, "网页发送失败");
            false
        }
        Err(_) => {
            warn!("网页发送超时, 关闭慢连接");
            false
        }
    }
}
