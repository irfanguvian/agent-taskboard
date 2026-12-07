use std::convert::Infallible;
use std::time::Duration;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use futures_util::stream::Stream;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, NewJob, NewSession};

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Fail::NotFound => (StatusCode::NOT_FOUND, "not found".to_string()),
            Fail::Bad(text) => (StatusCode::BAD_REQUEST, text),
            Fail::Internal(error) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{error:#}")),
        };
        (status, Json(json!({"error": message}))).into_response()
    }
}

type Reply = Result<Json<Value>, Fail>;

const BOARD_POLICY: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

fn is_local_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((inside, _)) => format!("[{inside}]"),
            None => return false,
        },
        None => host.split(':').next().unwrap_or("").to_string(),
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]"
    )
}

pub fn is_local_request(
    peer: Option<std::net::IpAddr>,
    host: Option<&str>,
    origin: Option<&str>,
) -> bool {
    if let Some(peer) = peer
        && !peer.to_canonical().is_loopback()
    {
        return false;
    }
    if let Some(host) = host
        && !is_local_host(host)
    {
        return false;
    }
    match origin {
        None => true,
        Some(origin) => match origin.strip_prefix("http://") {
            Some(origin_host) => match host {
                Some(host) => origin_host.eq_ignore_ascii_case(host),
                None => is_local_host(origin_host),
            },
            None => false,
        },
    }
}

fn header_text(
    headers: &axum::http::HeaderMap,
    name: header::HeaderName,
) -> Result<Option<&str>, ()> {
    match headers.get(name) {
        None => Ok(None),
        Some(value) => value.to_str().map(Some).map_err(|_| ()),
    }
}

async fn only_this_computer(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|info| info.0.ip());
    let host = header_text(request.headers(), header::HOST);
    let origin = header_text(request.headers(), header::ORIGIN);
    let allowed = match (host, origin) {
        (Ok(host), Ok(origin)) => is_local_request(peer, host, origin),
        _ => false,
    };
    if !allowed {
        return (
            StatusCode::FORBIDDEN,
            [(header::CACHE_CONTROL, "no-store")],
            Json(json!({"error": "tb only answers its own board on this computer"})),
        )
            .into_response();
    }
    let is_api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    if is_api {
        headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    }
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(BOARD_POLICY.parse().unwrap());
    headers.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    headers.insert(header::X_FRAME_OPTIONS, "DENY".parse().unwrap());
    response
}

pub fn router(app: App) -> Router {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/sessions", get(list_sessions).post(create_session))
        .route("/api/sessions/{id}", get(get_session))
        .route("/api/sessions/{id}/done", post(done))
        .route("/api/sessions/{id}/retry", post(retry))
        .route("/api/sessions/{id}/send", post(send))
        .route("/api/sessions/{id}/terminal", get(terminal))
        .route("/api/sessions/{id}/screen", get(screen))
        .route("/api/firstmate", post(first_mate))
        .route("/api/history", get(history))
        .route("/api/phase", post(phase))
        .route("/api/waiting", post(waiting))
        .route("/api/hook", post(hook))
        .route("/api/groups", get(groups))
        .route("/api/groups/{id}", patch(rename_group))
        .route("/api/groups/{id}/merge", post(merge_groups))
        .route("/api/jobs", get(jobs).post(create_job))
        .route("/api/jobs/{id}", get(job))
        .route("/api/pages/{id}", get(page))
        .route("/api/events", get(events))
        .route("/api/{*rest}", axum::routing::any(api_missing))
        .fallback(get(board_file))
        .layer(axum::middleware::from_fn(only_this_computer))
        .with_state(app)
}

#[derive(rust_embed::RustEmbed)]
#[folder = "web/dist"]
struct BoardFiles;

async fn api_missing() -> Fail {
    Fail::NotFound
}

async fn board_file(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (name, file) = match BoardFiles::get(path).filter(|_| !path.is_empty()) {
        Some(file) => (path.to_string(), file),
        None => match BoardFiles::get("index.html") {
            Some(file) => ("index.html".to_string(), file),
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    "board not built: run npm run build in crates/tb/web",
                )
                    .into_response();
            }
        },
    };
    let mime = mime_guess::from_path(&name).first_or_octet_stream();
    let cache = if name.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    };
    (
        [
            (header::CONTENT_TYPE, mime.as_ref().to_string()),
            (header::CACHE_CONTROL, cache.to_string()),
        ],
        file.data.into_owned(),
    )
        .into_response()
}

#[derive(Deserialize)]
struct GroupFilter {
    group: Option<i64>,
}

async fn status(State(app): State<App>) -> Reply {
    Ok(Json(app.status()?))
}

async fn list_sessions(State(app): State<App>, Query(filter): Query<GroupFilter>) -> Reply {
    Ok(Json(app.sessions(filter.group, false)?))
}

async fn history(State(app): State<App>, Query(filter): Query<GroupFilter>) -> Reply {
    Ok(Json(app.sessions(filter.group, true)?))
}

async fn create_session(
    State(app): State<App>,
    Json(new): Json<NewSession>,
) -> Result<(StatusCode, Json<Value>), Fail> {
    Ok((StatusCode::CREATED, Json(app.create_session(new)?)))
}

async fn get_session(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.session(id)?))
}

async fn done(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.mark_done(id)?))
}

async fn first_mate(State(app): State<App>) -> Reply {
    Ok(Json(app.first_mate()?))
}

#[derive(Deserialize)]
struct ScreenQuery {
    lines: Option<u32>,
}

async fn screen(
    State(app): State<App>,
    Path(id): Path<i64>,
    Query(query): Query<ScreenQuery>,
) -> Reply {
    Ok(Json(app.screen(id, query.lines.unwrap_or(60)).await?))
}

async fn retry(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.retry(id)?))
}

#[derive(Deserialize)]
struct SendBody {
    text: String,
}

async fn send(State(app): State<App>, Path(id): Path<i64>, Json(body): Json<SendBody>) -> Reply {
    if body.text.trim().is_empty() {
        return Err(Fail::Bad("text is empty".into()));
    }
    let worker = app.clone();
    tokio::task::spawn_blocking(move || worker.send_message(id, &body.text))
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct PhaseBody {
    pane: String,
    phase: String,
    page: Option<String>,
}

async fn phase(State(app): State<App>, Json(body): Json<PhaseBody>) -> Reply {
    Ok(Json(app.set_phase(
        &body.pane,
        &body.phase,
        body.page.as_deref(),
    )?))
}

#[derive(Deserialize)]
struct WaitingBody {
    pane: String,
    on: bool,
    page: Option<String>,
}

async fn waiting(State(app): State<App>, Json(body): Json<WaitingBody>) -> Reply {
    Ok(Json(app.waiting(
        &body.pane,
        body.on,
        body.page.as_deref(),
    )?))
}

#[derive(Deserialize)]
struct HookBody {
    pane: String,
    event: Value,
}

async fn hook(State(app): State<App>, Json(body): Json<HookBody>) -> Reply {
    app.hook(&body.pane, &body.event)?;
    Ok(Json(json!({"ok": true})))
}

async fn groups(State(app): State<App>) -> Reply {
    Ok(Json(app.groups()?))
}

#[derive(Deserialize)]
struct RenameBody {
    name: String,
}

async fn rename_group(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(body): Json<RenameBody>,
) -> Reply {
    Ok(Json(app.rename_group(id, &body.name)?))
}

#[derive(Deserialize)]
struct MergeBody {
    from: i64,
}

async fn merge_groups(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(body): Json<MergeBody>,
) -> Reply {
    Ok(Json(app.merge_groups(id, body.from)?))
}

async fn jobs(State(app): State<App>) -> Reply {
    Ok(Json(app.jobs()?))
}

async fn create_job(
    State(app): State<App>,
    Json(new): Json<NewJob>,
) -> Result<(StatusCode, Json<Value>), Fail> {
    Ok((StatusCode::CREATED, Json(app.create_job(new)?)))
}

async fn job(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.job(id)?))
}

async fn page(State(app): State<App>, Path(id): Path<i64>) -> Result<Response, Fail> {
    let file = app.page_file(id)?;
    let bytes = tokio::fs::read(&file).await.map_err(|_| Fail::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, "sandbox allow-scripts"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

async fn terminal(
    State(app): State<App>,
    Path(id): Path<i64>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Fail> {
    let name = app.agent_name(id)?;
    let argv = app.attach_command(&name);
    if argv.is_empty() {
        return Err(Fail::NotFound);
    }
    Ok(upgrade.on_upgrade(move |socket| crate::terminal::bridge(socket, argv)))
}

async fn events(State(app): State<App>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut changes = app.subscribe();
    let stream = async_stream(move |sender| async move {
        loop {
            match changes.recv().await {
                Ok(what) => {
                    if sender
                        .send(Event::default().event("changed").data(what))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(20)))
}

fn async_stream<F, Fut>(work: F) -> impl Stream<Item = Result<Event, Infallible>>
where
    F: FnOnce(tokio::sync::mpsc::Sender<Event>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (sender, receiver) = tokio::sync::mpsc::channel(16);
    tokio::spawn(work(sender));
    futures_util::stream::unfold(receiver, |mut receiver| async move {
        receiver.recv().await.map(|event| (Ok(event), receiver))
    })
}
