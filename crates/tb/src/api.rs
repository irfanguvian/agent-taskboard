use std::convert::Infallible;
use std::time::Duration;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use futures_util::stream::Stream;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::core::{Fail, NewJob, NewSession, SessionList};
use crate::notes::NextItem;

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Fail::NotFound => (StatusCode::NOT_FOUND, "not found".to_string()),
            Fail::Bad(text) => (StatusCode::BAD_REQUEST, text),
            Fail::Forbidden(text) => (StatusCode::FORBIDDEN, text),
            Fail::Closed => (StatusCode::GONE, "session is closed".to_string()),
            Fail::Internal(error) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{error:#}")),
        };
        (status, Json(json!({"error": message}))).into_response()
    }
}

type Reply = Result<Json<Value>, Fail>;

const MISSED_EVENTS_TOPIC: &str = "everything";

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
    headers
        .entry(header::X_FRAME_OPTIONS)
        .or_insert("DENY".parse().unwrap());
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
        .route("/api/sessions/{id}/stop", post(stop))
        .route("/api/sessions/{id}/resume", post(resume))
        .route("/api/sessions/{id}/reopen", post(reopen))
        .route("/api/sessions/{id}/pause", post(pause))
        .route("/api/pause", post(pause_pane))
        .route("/api/sessions/{id}/stop-workers", post(stop_workers))
        .route("/api/sessions/{id}/resume-workers", post(resume_workers))
        .route("/api/sessions/{id}/updates", get(session_updates))
        .route("/api/sessions/{id}/timeline", get(timeline))
        .route("/api/sessions/{id}/priority", post(session_priority))
        .route("/api/groups/{id}/priority", post(group_priority))
        .route("/api/stop-all", post(stop_all))
        .route("/api/resume-all", post(resume_all))
        .route("/api/eta", post(eta))
        .route("/api/reminders", get(reminders).post(add_reminder))
        .route("/api/reminders/{id}/clear", post(clear_reminder))
        .route("/api/firstmate", get(first_mate_view).post(first_mate))
        .route("/api/firstmate/message", post(first_mate_message))
        .route("/api/updates", post(add_update))
        .route("/api/next", post(up_next))
        .route("/api/history", get(history))
        .route("/api/history/delete", post(delete_history))
        .route("/api/herdr", get(herdr_panes))
        .route("/api/skills", get(skills))
        .route("/api/folders", get(folders))
        .route("/api/herdr/send", post(send_to_herdr_pane))
        .route("/api/herdr/terminal", get(herdr_pane_terminal))
        .route("/api/phase", post(phase))
        .route("/api/title", post(title))
        .route("/api/waiting", post(waiting))
        .route("/api/hook", post(hook))
        .route("/api/groups", get(groups))
        .route("/api/groups/{id}", patch(rename_group).delete(delete_group))
        .route("/api/groups/{id}/merge", post(merge_groups))
        .route("/api/jobs", get(jobs).post(create_job))
        .route("/api/jobs/{id}", get(job))
        .route("/api/pages", get(pages))
        .route("/api/pages/{id}", get(page))
        .route("/api/pages/{id}/open", get(open_page))
        .route("/api/lavish/{key}", get(outside_page))
        .route("/api/events", get(events))
        .route("/api/{*rest}", axum::routing::any(api_missing))
        .fallback(get(board_file))
        .layer(axum::middleware::from_fn(only_this_computer))
        .with_state(app)
}

#[derive(rust_embed::RustEmbed)]
#[folder = "web/dist"]
struct BoardFiles;

#[derive(Deserialize)]
struct SkillsQuery {
    repo: Option<String>,
}

async fn skills(State(app): State<App>, Query(query): Query<SkillsQuery>) -> Reply {
    let worker = app.clone();
    let list = tokio::task::spawn_blocking(move || worker.skills(query.repo.as_deref()))
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
    Ok(Json(list))
}

#[derive(Deserialize)]
struct FoldersQuery {
    #[serde(default)]
    q: String,
}

const FOLDER_SEARCH_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

async fn folders(State(app): State<App>, Query(query): Query<FoldersQuery>) -> Reply {
    let worker = app.clone();
    let text = query.q.clone();
    let search = tokio::task::spawn_blocking(move || worker.search_folders(&text));
    match tokio::time::timeout(FOLDER_SEARCH_WAIT, search).await {
        Ok(joined) => Ok(Json(joined.map_err(|error| Fail::Internal(error.into()))??)),
        Err(_) => Ok(Json(app.search_known_folders(&query.q)?)),
    }
}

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

#[derive(Deserialize)]
struct LiveFilter {
    group: Option<i64>,
    live: Option<String>,
}

#[derive(Deserialize)]
struct JobFilter {
    live: Option<String>,
}

fn live_wanted(live: Option<&str>) -> bool {
    matches!(live, Some("1" | "true"))
}

async fn status(State(app): State<App>) -> Reply {
    Ok(Json(app.status()?))
}

async fn list_sessions(State(app): State<App>, Query(filter): Query<LiveFilter>) -> Reply {
    let list = if live_wanted(filter.live.as_deref()) {
        SessionList::Live
    } else {
        SessionList::All
    };
    Ok(Json(app.sessions(filter.group, list)?))
}

async fn history(State(app): State<App>, Query(filter): Query<GroupFilter>) -> Reply {
    Ok(Json(app.sessions(filter.group, SessionList::Done)?))
}

#[derive(Deserialize)]
struct DeleteBody {
    ids: Vec<i64>,
}

async fn delete_history(State(app): State<App>, Json(body): Json<DeleteBody>) -> Reply {
    let deleted = tokio::task::spawn_blocking(move || app.delete_history(&body.ids))
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
    Ok(Json(deleted))
}

async fn herdr_panes(State(app): State<App>) -> Reply {
    Ok(Json(app.herdr_panes()?))
}

#[derive(Deserialize)]
struct PaneSendBody {
    pane: String,
    text: String,
}

async fn send_to_herdr_pane(State(app): State<App>, Json(body): Json<PaneSendBody>) -> Reply {
    app.send_to_herdr_pane(&body.pane, &body.text).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct PaneQuery {
    pane: String,
}

async fn herdr_pane_terminal(
    State(app): State<App>,
    Query(query): Query<PaneQuery>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Result<Response, Fail> {
    let argv = app.herdr_pane_attach_command(&query.pane)?;
    let upgrade = upgrade.map_err(|_| Fail::Bad("a terminal needs a WebSocket".into()))?;
    if argv.is_empty() {
        return Err(Fail::NotFound);
    }
    Ok(upgrade.on_upgrade(move |socket| crate::terminal::bridge(socket, argv)))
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
    Ok(Json(app.mark_done(id).await?))
}

async fn first_mate(State(app): State<App>) -> Reply {
    Ok(Json(app.first_mate()?))
}

async fn first_mate_view(State(app): State<App>) -> Reply {
    Ok(Json(app.first_mate_view()?))
}

async fn first_mate_message(State(app): State<App>, Json(body): Json<SendBody>) -> Reply {
    Ok(Json(app.message_first_mate(&body.text).await?))
}

#[derive(Deserialize)]
struct UpdateBody {
    pane: String,
    text: String,
}

async fn add_update(State(app): State<App>, Json(body): Json<UpdateBody>) -> Reply {
    app.add_update(&body.pane, &body.text)?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct UpNextBody {
    pane: String,
    items: Vec<NextItem>,
}

async fn up_next(State(app): State<App>, Json(body): Json<UpNextBody>) -> Reply {
    app.set_up_next(&body.pane, &body.items)?;
    Ok(Json(json!({"ok": true})))
}

async fn timeline(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.timeline(id)?))
}

async fn stop(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.stop_session(id).await?))
}

fn optional_body<T: serde::de::DeserializeOwned + Default>(bytes: &[u8]) -> Result<T, Fail> {
    if bytes.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_slice(bytes).map_err(|error| Fail::Bad(format!("bad body: {error}")))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ResumeBody {
    message: Option<String>,
    focus: bool,
}

async fn resume(State(app): State<App>, Path(id): Path<i64>, bytes: axum::body::Bytes) -> Reply {
    let body: ResumeBody = optional_body(&bytes)?;
    Ok(Json(app.resume_session_with(
        id,
        body.message.as_deref(),
        body.focus,
    )?))
}

async fn reopen(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.reopen_session(id)?))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PauseBody {
    note: Option<String>,
}

async fn pause(State(app): State<App>, Path(id): Path<i64>, bytes: axum::body::Bytes) -> Reply {
    let body: PauseBody = optional_body(&bytes)?;
    pause_to_the_end(app, id, body.note).await
}

#[derive(Deserialize)]
struct PausePaneBody {
    pane: String,
    note: Option<String>,
}

async fn pause_pane(State(app): State<App>, Json(body): Json<PausePaneBody>) -> Reply {
    let id = app.session_id_of_pane(&body.pane)?;
    pause_to_the_end(app, id, body.note).await
}

async fn pause_to_the_end(app: App, id: i64, note: Option<String>) -> Reply {
    let pausing = tokio::spawn(async move { app.pause_session(id, note.as_deref()).await });
    Ok(Json(
        pausing
            .await
            .map_err(|error| Fail::Internal(error.into()))??,
    ))
}

#[derive(Deserialize)]
struct CallerBody {
    pane: Option<String>,
}

fn caller_pane(body: &Option<Json<CallerBody>>) -> Option<&str> {
    body.as_ref().and_then(|Json(body)| body.pane.as_deref())
}

async fn stop_all(State(app): State<App>, body: Option<Json<CallerBody>>) -> Reply {
    Ok(Json(app.stop_all(caller_pane(&body)).await?))
}

async fn resume_all(State(app): State<App>, body: Option<Json<CallerBody>>) -> Reply {
    Ok(Json(app.resume_all(caller_pane(&body))?))
}

async fn stop_workers(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.stop_workers(id).await?))
}

async fn resume_workers(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.resume_workers(id)?))
}

async fn session_updates(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.session_updates(id)?))
}

#[derive(Deserialize)]
struct PriorityBody {
    to: String,
}

async fn session_priority(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(body): Json<PriorityBody>,
) -> Reply {
    Ok(Json(app.set_priority(id, &body.to)?))
}

async fn group_priority(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(body): Json<PriorityBody>,
) -> Reply {
    Ok(Json(app.set_group_priority(id, &body.to)?))
}

#[derive(Deserialize)]
struct EtaBody {
    pane: String,
    at: i64,
}

async fn eta(State(app): State<App>, Json(body): Json<EtaBody>) -> Reply {
    Ok(Json(app.set_eta(&body.pane, body.at)?))
}

#[derive(Deserialize)]
struct ReminderBody {
    text: String,
    due: Option<String>,
    pane: Option<String>,
}

async fn add_reminder(State(app): State<App>, Json(body): Json<ReminderBody>) -> Reply {
    Ok(Json(app.add_reminder(
        &body.text,
        body.due.as_deref(),
        body.pane.as_deref(),
    )?))
}

async fn reminders(State(app): State<App>) -> Reply {
    Ok(Json(app.reminders()?))
}

async fn clear_reminder(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    app.clear_reminder(id)?;
    Ok(Json(json!({"ok": true})))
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
struct TitleBody {
    pane: String,
    title: String,
}

async fn title(State(app): State<App>, Json(body): Json<TitleBody>) -> Reply {
    Ok(Json(app.set_title(&body.pane, &body.title).await?))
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

async fn delete_group(State(app): State<App>, Path(id): Path<i64>) -> Reply {
    Ok(Json(app.delete_group(id)?))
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

async fn jobs(State(app): State<App>, Query(filter): Query<JobFilter>) -> Reply {
    if live_wanted(filter.live.as_deref()) {
        Ok(Json(app.live_jobs()?))
    } else {
        Ok(Json(app.jobs()?))
    }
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

async fn pages(State(app): State<App>) -> Reply {
    let list = tokio::task::spawn_blocking(move || app.page_list())
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
    Ok(Json(list))
}

async fn first_readable_page(files: Vec<std::path::PathBuf>) -> Result<Response, Fail> {
    for file in files {
        if let Ok(bytes) = tokio::fs::read(&file).await {
            return Ok((
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                    (header::CACHE_CONTROL, "no-store"),
                    (header::CONTENT_SECURITY_POLICY, "sandbox allow-scripts"),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                    (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
                ],
                bytes,
            )
                .into_response());
        }
    }
    Err(Fail::NotFound)
}

async fn page(State(app): State<App>, Path(id): Path<i64>) -> Result<Response, Fail> {
    first_readable_page(app.page_files(id)?).await
}

async fn outside_page(State(app): State<App>, Path(key): Path<String>) -> Result<Response, Fail> {
    first_readable_page(vec![app.outside_page_file(&key)?]).await
}

async fn open_page(State(app): State<App>, Path(id): Path<i64>) -> Result<Redirect, Fail> {
    let url = tokio::task::spawn_blocking(move || app.page_open_url(id))
        .await
        .map_err(|error| Fail::Internal(error.into()))??;
    Ok(Redirect::to(&url))
}

async fn terminal(
    State(app): State<App>,
    Path(id): Path<i64>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Fail> {
    let argv = app.session_attach_command(id)?;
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
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    if sender
                        .send(Event::default().event("changed").data(MISSED_EVENTS_TOPIC))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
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
