// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Message Hub (AC-307 … AC-313). Private service socket and signed-in page, one transaction per call.
mod model;
mod owner;
mod service;
#[cfg(test)]
mod tests;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path as Param, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rusqlite::{Connection, TransactionBehavior};
use std::path::Path;

use crate::{app::Shared, auth::crypto};
use model::Event;
use serde_json::{Value, json};

const MAX_BODY: usize = 65536;
const SCHEMA: &str = "
PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS sources(
 id TEXT PRIMARY KEY, label TEXT UNIQUE NOT NULL, kind TEXT NOT NULL, verifier TEXT UNIQUE, ceiling INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS bindings(source TEXT PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE, fingerprint TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS threads(
 id TEXT PRIMARY KEY, source TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
 topic TEXT NOT NULL, archived INTEGER DEFAULT 0, UNIQUE(source,topic)
);
CREATE TABLE IF NOT EXISTS messages(
 seq INTEGER PRIMARY KEY, id TEXT UNIQUE NOT NULL, source TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
 thread TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE, event TEXT NOT NULL, received INTEGER NOT NULL,
 payload TEXT NOT NULL, state TEXT NOT NULL, expires INTEGER, seen INTEGER DEFAULT 0, priority INTEGER,
 intent TEXT, answer TEXT, delivery TEXT, UNIQUE(source,event)
);
CREATE INDEX IF NOT EXISTS conversation ON messages(thread,seq);
CREATE INDEX IF NOT EXISTS waiting_delivery ON messages(source,seq) WHERE state='answered' AND delivery IS NULL;
CREATE INDEX IF NOT EXISTS pending ON messages(state,expires);
";

#[derive(Debug)]
struct Fault(StatusCode, &'static str);
type Result<T> = std::result::Result<T, Fault>;
type Reply = Result<(StatusCode, Value)>;

impl From<rusqlite::Error> for Fault {
    fn from(_: rusqlite::Error) -> Self {
        Self(StatusCode::SERVICE_UNAVAILABLE, "Hub storage unavailable.")
    }
}
impl IntoResponse for Fault {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

const MISSING: Fault = Fault(StatusCode::NOT_FOUND, "Hub item not found.");
const DENIED: Fault = Fault(StatusCode::UNAUTHORIZED, "Connection unavailable.");
const STALE: Fault = Fault(
    StatusCode::CONFLICT,
    "Request changed or closed. Refresh and check its status.",
);
const BAD: Fault = Fault(StatusCode::BAD_REQUEST, "Invalid Hub request.");

fn ok(data: Value) -> Reply {
    Ok((StatusCode::OK, data))
}
fn new_id() -> String {
    crypto::random_hex::<16>()
}
fn ensure(pass: bool) -> Result<()> {
    if pass { Ok(()) } else { Err(BAD) }
}
fn parse<T: serde::de::DeserializeOwned>(data: Value) -> Result<T> {
    serde_json::from_value(data).map_err(|_| BAD)
}

fn transact(dir: &Path, op: impl FnOnce(&Connection, i64) -> Reply) -> Reply {
    let mut db = Connection::open(dir.join("hub.sqlite"))?;
    // under the socket's request time (links::REQUEST_MOST), so a held lock answers 503, never a bare timeout
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    db.execute_batch(SCHEMA)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = crate::tasks::ops::now();
    tx.execute(
        "UPDATE messages SET state='expired' WHERE state='pending' AND expires<=?",
        [now],
    )?;
    let result = op(&tx, now)?;
    tx.commit()?;
    Ok(result)
}

async fn run(app: Shared, op: impl FnOnce(&Connection, i64) -> Reply + Send + 'static) -> Response {
    match crate::http::blocking(move || transact(&app.cfg.dir, op)).await {
        Ok(Ok((status, v))) => (status, Json(v)).into_response(),
        Ok(Err(f)) => f.into_response(),
        Err(e) => e,
    }
}

pub fn pages() -> Router<Shared> {
    Router::new()
        .route("/hub", get(|| async { axum::response::Redirect::permanent("/hub/") }))
        .route(
            "/hub/",
            get(|h: HeaderMap| async move { crate::http::page_named("hub.html", &h) }),
        )
        .route("/api/hub", post(owner_api))
        .route("/api/hub/theme", get(theme))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

async fn theme(State(app): State<Shared>) -> Json<Value> {
    let theme = app.looks.theme(None, "").1;
    Json(json!({"theme":theme, "scheme":app.looks.settings.read().page.color_scheme}))
}

async fn owner_api(State(app): State<Shared>, Json(action): Json<owner::Action>) -> Response {
    run(app, move |db, now| owner::apply(db, now, action)).await
}

pub fn socket(dir: &Path) -> std::path::PathBuf {
    dir.join("hub.sock")
}

/// Called only after the CLI socket secured single-instance ownership of this state folder.
pub fn start(app: Shared) {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let sock = socket(&app.cfg.dir);
    let bind = || -> std::io::Result<_> {
        if std::fs::symlink_metadata(&sock).is_ok_and(|m| m.file_type().is_socket()) {
            std::fs::remove_file(&sock)?;
        }
        let listener = tokio::net::UnixListener::bind(&sock)?;
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    };
    let listener = match bind() {
        Ok(l) => l,
        Err(e) => {
            tracing::error!(event="hub.socket",error=%e);
            return;
        }
    };
    let router = Router::new()
        .route("/v1/messages", post(ingest))
        .route("/v1/messages/{id}/response", get(response))
        .route("/v1/messages/{id}/{action}", post(change))
        .route("/v1/probe", get(probe))
        .route("/v1/bind", post(bind_adapter))
        .route("/v1/answers", get(answers))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(app);
    // bounded as the hosts' links are: its connections, and each request's time (none waits here)
    tokio::spawn(crate::links::serve(listener, router, crate::links::CONNS_MOST, crate::links::REQUEST_MOST));
}

async fn authenticated(
    app: Shared,
    h: HeaderMap,
    op: impl FnOnce(&Connection, i64, &str) -> Reply + Send + 'static,
) -> Response {
    let Some(token) = h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    else {
        return DENIED.into_response();
    };
    let verifier = crypto::sha256_hex(token.as_bytes());
    run(app, move |db, now| {
        let source = service::identify(db, &verifier)?;
        op(db, now, &source)
    })
    .await
}
async fn probe(State(app): State<Shared>, h: HeaderMap) -> Response {
    authenticated(app, h, |db, _, source| {
        let kind: String = db.query_row("SELECT kind FROM sources WHERE id=?", [source], |r| r.get(0))?;
        ok(json!({"id":source,"kind":kind}))
    })
    .await
}
async fn bind_adapter(State(app): State<Shared>, h: HeaderMap, Json(data): Json<Value>) -> Response {
    authenticated(app, h, move |db, _, source| {
        let fingerprint = data["fingerprint"].as_str().ok_or(BAD)?;
        ensure(fingerprint.len() == 64 && fingerprint.bytes().all(|c| c.is_ascii_hexdigit()))?;
        db.execute("INSERT OR IGNORE INTO bindings VALUES(?,?)", [source, fingerprint])?;
        let matches: bool = db.query_row(
            "SELECT fingerprint=? FROM bindings WHERE source=?",
            [fingerprint, source],
            |r| r.get(0),
        )?;
        if !matches {
            return Err(Fault(StatusCode::CONFLICT, "Adapter configuration changed."));
        }
        ok(json!({}))
    })
    .await
}
async fn answers(State(app): State<Shared>, h: HeaderMap) -> Response {
    authenticated(app, h, |db, _, source| {
        let ids = db
            .prepare(
                "SELECT id FROM messages WHERE source=? AND state='answered' AND delivery IS NULL ORDER BY seq LIMIT 100",
            )?
            .query_map([source], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ok(json!({"ids":ids}))
    })
    .await
}
async fn ingest(State(app): State<Shared>, h: HeaderMap, Json(data): Json<Value>) -> Response {
    authenticated(app, h, move |db, now, source| {
        service::insert(db, now, source, parse::<Event>(data)?)
    })
    .await
}
async fn response(State(app): State<Shared>, h: HeaderMap, Param(id): Param<String>) -> Response {
    authenticated(app, h, move |db, _, source| service::read(db, source, &id)).await
}
async fn change(
    State(app): State<Shared>,
    h: HeaderMap,
    Param((id, action)): Param<(String, String)>,
    Json(data): Json<Value>,
) -> Response {
    authenticated(app, h, move |db, _, source| service::change(db, source, &id, &action, data)).await
}
