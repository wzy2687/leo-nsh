use crate::config::Peers;
use crate::store::{Error, Result, Store};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{Next, from_fn_with_state},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, post},
};
use futures_util::stream;
use leo_sync_protocol::{Commit, Identity, ServerInfo, chunks, hash};
use serde_json::json;
use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;
use uuid::Uuid;

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        use StatusCode as S;
        let (status, message, rev) = match self {
            Error::Invalid(s) => (S::BAD_REQUEST, s, None),
            Error::Unauthorized => (S::UNAUTHORIZED, "unauthorized", None),
            Error::NotFound => (S::NOT_FOUND, "not_found", None),
            Error::Unavailable => (S::SERVICE_UNAVAILABLE, "storage_unavailable", None),
            Error::Conflict(message, rev) => (S::CONFLICT, message, Some(rev)),
            Error::Database(e) => {
                eprintln!("SQLite error: {e}");
                (S::INTERNAL_SERVER_ERROR, "storage_error", None)
            }
        };
        (status, Json(json!({"error":message,"current":rev}))).into_response()
    }
}

#[derive(Clone)]
struct App {
    store: Arc<Mutex<Store>>,
    wake: watch::Sender<()>,
}

fn credential(headers: &HeaderMap) -> Result<String> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(Error::Unauthorized)?;
    Ok(hash(token.as_bytes()))
}

impl App {
    async fn call<T: Send + 'static>(
        &self,
        token: String,
        f: impl FnOnce(&mut Store, Identity) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.store.clone();
        tokio::task::spawn_blocking(move || {
            let mut store = db.lock().map_err(|_| Error::Unavailable)?;
            let identity = store.authenticate(&token)?;
            f(&mut store, identity)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
}

// Reject an invalid device before buffering a potentially large JSON body.
async fn authorize_upload(State(app): State<App>, request: Request, next: Next) -> Result<Response> {
    app.call(credential(request.headers())?, |_, _| Ok(())).await?;
    // The write itself authenticates again in case the token was revoked in transit.
    Ok(next.run(request).await)
}

// Always use the actual TCP peer, never a client-supplied forwarding header.
async fn restrict_source(
    State(peers): State<Arc<Peers>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if !peers.allows(peer.ip()) {
        return (StatusCode::FORBIDDEN, Json(json!({"error":"ip_not_allowed"}))).into_response();
    }
    next.run(request).await
}

pub fn router(db: Store, peers: Peers) -> Router {
    let limits = db.limits;
    let state = App { store: Arc::new(Mutex::new(db)), wake: watch::channel(()).0 };
    Router::new()
        .route("/v1/commit", post(commit).layer(DefaultBodyLimit::max(limits.request_bytes(false))))
        .route("/v1/batch", post(batch).layer(DefaultBodyLimit::max(limits.request_bytes(true))))
        .route("/v1/chunks/missing", post(missing).layer(DefaultBodyLimit::max(chunks::QUERY * 72)))
        .route("/v1/chunks/upload", post(upload).layer(DefaultBodyLimit::max(chunks::MAX_PACKET)))
        .route("/v1/chunks/fetch", post(fetch).layer(DefaultBodyLimit::max(chunks::PACK * 72)))
        .route_layer(from_fn_with_state(state.clone(), authorize_upload))
        .route("/v1/revisions/{revision}/chunks", get(layout))
        .route("/v1/identity", get(identity))
        .route("/v1/manifest", get(manifest))
        .route("/v1/history/{file}", get(history))
        .route("/v1/revisions/{revision}", get(download))
        .route("/v1/groups/{revision}", get(group))
        .route("/v1/events", get(events))
        .layer(from_fn_with_state(Arc::new(peers), restrict_source))
        .layer(axum::middleware::map_response(|mut r: Response| async move {
            r.headers_mut().insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
            r
        }))
        .with_state(state)
}

async fn identity(State(app): State<App>, headers: HeaderMap) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, |s, id| Ok(Json(ServerInfo { identity: id, limits: s.limits }))).await
}
async fn manifest(State(app): State<App>, headers: HeaderMap) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, |s, id| s.manifest(id).map(Json)).await
}
async fn history(State(app): State<App>, headers: HeaderMap, Path(file): Path<Uuid>) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, move |s, id| s.history(id, file).map(Json)).await
}
async fn download(State(app): State<App>, headers: HeaderMap, Path(revision): Path<i64>) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, move |s, id| s.download(id, revision)).await
}
async fn layout(State(app): State<App>, headers: HeaderMap, Path(rev): Path<i64>) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, move |s, id| s.layout(id, rev).map(Json)).await
}

async fn missing(
    State(app): State<App>,
    headers: HeaderMap,
    Json(query): Json<chunks::Query>,
) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, move |s, id| s.missing(id, &query.ids, &query.bases).map(Json)).await
}

async fn upload(State(app): State<App>, headers: HeaderMap, data: Bytes) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, move |s, id| s.stage(id, &data)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn fetch(State(app): State<App>, headers: HeaderMap, Json(ids): Json<Vec<String>>) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, move |s, id| s.fetch(id, &ids)).await
}

async fn commit(State(app): State<App>, headers: HeaderMap, Json(c): Json<Commit>) -> Result<impl IntoResponse> {
    let rev = app.call(credential(&headers)?, move |s, id| s.commit(id, c)).await?;
    app.wake.send_replace(());
    Ok(Json(rev))
}

async fn group(State(app): State<App>, headers: HeaderMap, Path(rev): Path<i64>) -> Result<impl IntoResponse> {
    app.call(credential(&headers)?, move |s, id| s.group(id, rev).map(Json)).await
}

async fn batch(
    State(app): State<App>,
    headers: HeaderMap,
    Json(items): Json<Vec<Commit>>,
) -> Result<impl IntoResponse> {
    let revisions = app.call(credential(&headers)?, move |s, id| s.batch(id, items)).await?;
    app.wake.send_replace(());
    Ok(Json(revisions))
}

/// Notifications are hints, not a durable change log. Subscribe before the
/// first read, send the current cursor on reconnect, and recheck revocation.
async fn events(State(app): State<App>, headers: HeaderMap) -> Result<impl IntoResponse> {
    let token = credential(&headers)?;
    let rx = app.wake.subscribe();
    app.call(token.clone(), |_, _| Ok(())).await?;
    let events = stream::unfold((app, token, rx, None), |(app, token, mut rx, prev)| async move {
        loop {
            if prev.is_some() {
                let _ = tokio::time::timeout(Duration::from_secs(15), rx.changed()).await;
            }
            let current = app.call(token.clone(), |s, id| s.latest(id)).await.ok()?;
            if Some(current) != prev {
                let event = Event::default().event("revision").data(current.to_string());
                return Some((Ok::<_, Infallible>(event), (app, token, rx, Some(current))));
            }
        }
    });
    Ok(Sse::new(events).keep_alive(KeepAlive::new().interval(Duration::from_secs(5))))
}
