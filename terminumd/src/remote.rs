// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Remote hosts (AC-82): file requests that name a host (`X-TM-Host`, or `host=` for the
//! GETs an <img> makes) go to that host's agent through the Unix socket ssh forwards for
//! it, unchanged; nothing of such a request touches a local file. The agent's file-change
//! events come back tagged with the host. Agents are not trusted: bodies are capped.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use http_body_util::{BodyExt, Limited};
use hyper_util::rt::TokioIo;
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::events::{Event, Moved, Stamp};
use crate::watch_web::RemoteWatch;
use tokio::sync::watch;
use crate::http::err;
use crate::app::Shared;
use crate::transcript::ask as transcript;

const BODY_MAX: usize = 64 << 20;
const RESPONSE_WAIT: Duration = Duration::from_secs(30);
const BODY_WAIT: Duration = Duration::from_secs(120);
/// An answer from a host's transcripts, at most: its turns and rows are cut there.
const TRANSCRIPT_MAX: usize = 16 << 20;
/// Endpoints a remote host serves; everything else stays on the Mac.
const FORWARDED: [&str; 8] = ["/api/ls", "/api/file", "/api/raw", "/api/fs/mkdir", "/api/fs/touch", "/api/fs/upload", "/api/fs/rename", "/api/fs/trash"];

#[derive(Clone)]
struct Agent {
    socket: PathBuf,
    token: String,
    generation: u64,
}

#[derive(Default)]
pub struct Remotes {
    agents: Mutex<HashMap<String, (Agent, watch::Sender<RemoteWatch>)>>,
    generation: Mutex<u64>,
}

impl Remotes {
    fn get(&self, host: &str) -> Option<Agent> {
        self.agents.lock().get(host).map(|(agent, _)| agent.clone())
    }

}

/// The host a request names (`Ok(None)`: none). A header or parameter that is present but
/// unreadable is an error, never "no host": that would fall through to local files.
fn host_of(req: &Request) -> Result<Option<String>, ()> {
    if let Some(v) = req.headers().get("x-tm-host") {
        return v.to_str().map(|h| Some(h.to_string()).filter(|h| !h.is_empty())).map_err(|_| ());
    }
    let Some(raw) = req.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("host="))) else { return Ok(None) };
    let raw = raw.replace('+', " ");
    let host = percent_encoding::percent_decode_str(&raw).decode_utf8().map_err(|_| ())?.into_owned();
    Ok(Some(host).filter(|h| !h.is_empty()))
}

/// Middleware: a request for a remote host never reaches a local handler.
pub async fn route(State(app): State<Shared>, req: Request, next: Next) -> Response {
    let host = match host_of(&req) {
        Ok(Some(h)) => h,
        Ok(None) => return next.run(req).await,
        Err(()) => return err(StatusCode::BAD_REQUEST, "bad_host", "The remote host name is not readable"),
    };
    let path = req.uri().path();
    if path.starts_with("/api/os/") {
        return err(StatusCode::BAD_REQUEST, "remote", "Not available for remote files");
    }
    if !FORWARDED.contains(&path) {
        return next.run(req).await; // workspace, prefs, terminal …: the Mac's own
    }
    let Some(agent) = app.remotes.get(&host) else {
        return err(StatusCode::NOT_FOUND, "no_agent", format!("{host} is not connected"));
    };
    // an upload holds its body in memory: one of the few slots first (page::upload::Slot)
    let _slot = match path {
        "/api/fs/upload" => match crate::page::upload::Slot::take() {
            Some(s) => Some(s),
            None => return err(StatusCode::TOO_MANY_REQUESTS, "busy", "Two uploads are running already"),
        },
        _ => None,
    };
    forward(&host, &agent, req).await.unwrap_or_else(|e| {
        tracing::warn!(event = "remote.error", host, error = %e);
        err(StatusCode::BAD_GATEWAY, "unreachable", format!("{host} not reachable — try again"))
    })
}

struct Connection(tokio::task::JoinHandle<Result<(), hyper::Error>>);

impl Drop for Connection {
    fn drop(&mut self) { self.0.abort(); }
}

async fn send(agent: &Agent, req: hyper::Request<Body>) -> Result<(hyper::Response<hyper::body::Incoming>, Connection), String> {
    send_with_deadline(agent, req, RESPONSE_WAIT).await
}

async fn send_with_deadline(agent: &Agent, req: hyper::Request<Body>, wait: Duration) -> Result<(hyper::Response<hyper::body::Incoming>, Connection), String> {
    tokio::time::timeout(wait, async {
        let stream = tokio::net::UnixStream::connect(&agent.socket).await.map_err(|e| e.to_string())?;
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.map_err(|e| e.to_string())?;
        let connection = Connection(tokio::spawn(conn));
        let response = sender.send_request(req).await.map_err(|e| e.to_string())?;
        Ok((response, connection))
    }).await.map_err(|_| "agent response timed out".to_string())?
}

/// Keep the connection owned by the response and close it on cancellation or a stalled body.
fn finite_body(incoming: hyper::body::Incoming, connection: Connection, wait: Duration) -> Body {
    let deadline = tokio::time::Instant::now() + wait;
    let stream = futures_util::stream::try_unfold((incoming, connection), move |(mut body, connection)| async move {
        loop {
            let frame_deadline = deadline.min(tokio::time::Instant::now() + RESPONSE_WAIT);
            let frame = tokio::time::timeout_at(frame_deadline, body.frame()).await
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "agent body timed out"))?;
            let Some(frame) = frame else { return Ok::<_, std::io::Error>(None) };
            let frame = frame.map_err(std::io::Error::other)?;
            if let Ok(bytes) = frame.into_data() { return Ok(Some((bytes, (body, connection)))) }
        }
    });
    Body::from_stream(stream)
}

/// The same request to the agent: its token and Host, no Origin, no local token in the
/// query, the body capped; the answer streams back capped. Its type and policy are terminumd's,
/// never the host's: a raw file's by its name with RAW_CSP, everything else (an error too) JSON.
async fn forward(host: &str, agent: &Agent, req: Request) -> Result<Response, String> {
    let (parts, body) = req.into_parts();
    let raw_of = (parts.uri.path() == "/api/raw").then(|| {
        axum::extract::Query::<crate::api_fs::PathQuery>::try_from_uri(&parts.uri).map(|q| q.0.path).unwrap_or_default()
    });
    let query: Vec<&str> = parts.uri.query().unwrap_or("").split('&').filter(|kv| !kv.is_empty() && !kv.starts_with("t=") && !kv.starts_with("host=")).collect();
    let uri = if query.is_empty() { parts.uri.path().to_string() } else { format!("{}?{}", parts.uri.path(), query.join("&")) };
    // a file dropped on the tree (AC-95) may be as large as an upload (its slot taken in `route`) and takes its time over ssh
    let upload = parts.uri.path() == "/api/fs/upload";
    let limit = if upload { crate::page::upload::MAX_BYTES } else { BODY_MAX };
    let body = match Limited::new(body, limit).collect().await {
        Ok(b) => b.to_bytes(),
        Err(_) if upload => return Ok(err(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "Larger than the 100 MB an upload may be")),
        Err(e) => return Err(e.to_string()),
    };
    let wait = RESPONSE_WAIT + Duration::from_secs(body.len() as u64 / (256 << 10));
    let mut out = hyper::Request::builder().method(parts.method.clone()).uri(uri);
    for name in [header::CONTENT_TYPE, header::IF_MATCH, header::IF_NONE_MATCH, header::RANGE] {
        if let Some(v) = parts.headers.get(&name) {
            out = out.header(name, v);
        }
    }
    let out = out
        .header(header::HOST, crate::agent::HOST)
        .header("x-tm-token", &agent.token)
        .body(Body::from(body))
        .map_err(|e| e.to_string())?;
    let (res, connection) = send_with_deadline(agent, out, wait).await?;
    tracing::debug!(event = "remote.forward", host, status = res.status().as_u16());
    let (parts, incoming) = res.into_parts();
    let mut response = Response::new(Body::new(Limited::new(finite_body(incoming, connection, BODY_WAIT), BODY_MAX).map_err(axum::Error::new)));
    *response.status_mut() = parts.status;
    for name in [header::ETAG, header::ACCEPT_RANGES, header::CONTENT_RANGE, header::CONTENT_LENGTH] {
        if let Some(v) = parts.headers.get(&name) {
            response.headers_mut().insert(name, v.clone());
        }
    }
    let h = response.headers_mut();
    match raw_of.filter(|_| parts.status.is_success()) {
        Some(path) => {
            h.insert(header::CONTENT_TYPE, crate::api_fs::raw_type(&path));
            h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(crate::api_fs::RAW_CSP));
        }
        None => { h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json")); }
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(uri: &str, header: Option<&[u8]>) -> Request {
        let mut r = axum::http::Request::builder().uri(uri);
        if let Some(h) = header {
            r = r.header("x-tm-host", HeaderValue::from_bytes(h).unwrap());
        }
        r.body(Body::empty()).unwrap()
    }

    #[test]
    fn hosts_are_read_exactly_or_refused() {
        assert_eq!(host_of(&req("/api/ls?path=/a", None)), Ok(None));
        assert_eq!(host_of(&req("/api/ls", Some(b"-p 2222 alex@vm"))), Ok(Some("-p 2222 alex@vm".into())));
        assert_eq!(host_of(&req("/api/raw?path=/a&host=-p%202222%20alex%40vm", None)), Ok(Some("-p 2222 alex@vm".into())));
        assert_eq!(host_of(&req("/api/raw?host=devbox.example&t=x", None)), Ok(Some("devbox.example".into())));
        assert_eq!(host_of(&req("/api/ls", Some(b"caf\xe9"))), Err(()), "unreadable: refused, not local");
    }

    /// terminum-boss.md AC-330: a call of the Boss's waits for a host no longer than it said, however that host spreads its answer.
    #[tokio::test]
    async fn an_answer_of_an_agents_is_waited_for_once() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = crate::testutil::fresh_dir("remote-slow");
        let socket = dir.join("a");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let slow = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let _ = s.read(&mut [0; 4096]).await;
            tokio::time::sleep(Duration::from_millis(600)).await;
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n").await;
            tokio::time::sleep(Duration::from_millis(600)).await;
            let _ = s.write_all(b"{}").await;
        });
        let agent = Agent { socket, token: "t".into(), generation: 1 };
        let ask = |wait| post(&agent, "/api/transcript", "application/json", Body::from("{}"), wait, 100);
        assert_eq!(ask(Duration::from_secs(1)).await.unwrap_err(), "agent response timed out");
        slow.abort();
    }
}

/// A host's agent is reachable through `socket` with `token` (the tunnel connected), or no
/// more (`None`: the host's files went, whichever connection held them); the registration's
/// generation, which `unregister` takes.
pub fn register(app: &Shared, host: &str, agent: Option<(PathBuf, String)>) -> Option<u64> {
    match agent {
        Some((socket, token)) => {
            let generation = {
                let mut g = app.remotes.generation.lock();
                *g += 1;
                *g
            };
            let agent = Agent { socket, token, generation };
            let (plans, next) = watch::channel(RemoteWatch::default());
            app.remotes.agents.lock().insert(host.to_string(), (agent.clone(), plans));
            tokio::spawn(send_watches(agent, next));
            tracing::info!(event = "remote.up", host);
            tokio::spawn(relay_events(app.clone(), host.to_string(), generation));
            app.refresh_watch();
            Some(generation)
        }
        None => {
            app.remotes.agents.lock().remove(host);
            tracing::info!(event = "remote.down", host);
            None
        }
    }
}

/// The tunnel of registration `generation` ended: its agent goes, unless a newer connection
/// registered meanwhile (S09); nothing for a connection that registered none.
pub fn unregister(app: &Shared, host: &str, generation: Option<u64>) {
    let Some(g) = generation else { return };
    let mut agents = app.remotes.agents.lock();
    if agents.get(host).is_some_and(|(a, _)| a.generation == g) {
        agents.remove(host);
        tracing::info!(event = "remote.down", host);
    }
}

/// Whether `host`'s files are on: its agent there takes files.
pub fn files_on(app: &Shared, host: &str) -> bool {
    app.remotes.agents.lock().contains_key(host)
}

/// One request of terminumd's own to a host's agent: its status and its answer, at most `most` bytes, within `wait`.
async fn post(agent: &Agent, uri: &str, kind: &'static str, body: Body, wait: Duration, most: usize) -> Result<(StatusCode, axum::body::Bytes), String> {
    let req = hyper::Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::HOST, crate::agent::HOST)
        .header(header::CONTENT_TYPE, HeaderValue::from_static(kind))
        .header("x-tm-token", &agent.token)
        .body(body)
        .map_err(|e| e.to_string())?;
    tokio::time::timeout(wait, async {
        let (res, connection) = send_with_deadline(agent, req, wait).await?;
        let status = res.status();
        Ok((status, Limited::new(finite_body(res.into_body(), connection, wait), most).collect().await.map_err(|e| e.to_string())?.to_bytes()))
    }).await.map_err(|_| "agent response timed out".to_string())?
}

/// A pasted image or uploaded file saved on `host` through its agent (AC-85): its path there.
pub async fn paste(app: &Shared, host: &str, name: &str, data: axum::body::Bytes) -> Result<String, String> {
    let Some(agent) = app.remotes.get(host) else {
        return Err(format!("Enable the files of {host} in Files to paste there"));
    };
    let wait = RESPONSE_WAIT + Duration::from_secs(data.len() as u64 / (256 << 10));
    let uri = format!("/api/paste?name={}", percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC));
    let (status, bytes) = post(&agent, &uri, "application/octet-stream", Body::from(data), wait, 1 << 16).await?;
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    match v["path"].as_str() {
        Some(p) if status.is_success() && p.starts_with('/') && p.ends_with(&format!("/{name}")) => Ok(p.to_string()),
        _ => Err(v["message"].as_str().or(v["error"].as_str()).map_or_else(|| format!("{host} did not take the file ({status})"), str::to_string)),
    }
}

#[derive(Deserialize)]
pub struct PasteName {
    name: String,
}

/// On an agent: `POST /api/paste?name=` saves the body in ~/.terminum/tmp (AC-85).
pub async fn agent_paste(axum::extract::Query(q): axum::extract::Query<PasteName>, body: Body) -> Response {
    let dir = crate::config::home().join(crate::page::upload::REMOTE_DIR);
    // read once a slot is free: the slots bound the bodies held in memory
    let Some(_slot) = crate::page::upload::Slot::take() else {
        return err(StatusCode::TOO_MANY_REQUESTS, "busy", "Two uploads are running already");
    };
    let Ok(body) = axum::body::to_bytes(body, crate::page::upload::MAX_BYTES).await else {
        return err(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "Larger than 100 MB");
    };
    let name = q.name.clone();
    match crate::http::blocking(move || crate::page::upload::save_in(&dir, &name, &body)).await {
        Ok(Ok(p)) => Json(json!({"path": p.display().to_string()})).into_response(),
        Ok(Err(e)) => err(StatusCode::BAD_REQUEST, "not_saved", e),
        Err(r) => r,
    }
}

/// What `host`'s transcripts say, read there by its agent (terminum-boss.md AC-330).
pub async fn transcript(app: &Shared, host: &str, ask: &transcript::Request) -> Result<transcript::Answer, String> {
    let agent = app.remotes.get(host).ok_or("its files are not enabled in Files")?;
    let body = serde_json::to_vec(ask).map_err(|e| e.to_string())?;
    let (status, bytes) = post(&agent, "/api/transcript", "application/json", Body::from(body), ask.time + Duration::from_secs(5), TRANSCRIPT_MAX).await?;
    if !status.is_success() {
        return Err(format!("its agent answered {status}"));
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// On an agent: `POST /api/transcript` (terminum-boss.md AC-330), read by its own clock and its own folders.
pub async fn agent_transcript(Json(ask): Json<transcript::Request>) -> Response {
    match crate::http::blocking(move || ask.received().answer()).await {
        Ok(answer) => Json(answer).into_response(),
        Err(r) => r,
    }
}

/// Republish the agent's file changes with the host, while this registration lasts.
async fn relay_events(app: Shared, host: String, generation: u64) {
    loop {
        let Some(agent) = app.remotes.get(&host).filter(|a| a.generation == generation) else { return };
        let req = hyper::Request::builder()
            .uri("/api/events")
            .header(header::HOST, crate::agent::HOST)
            .header("x-tm-token", &agent.token)
            .body(Body::empty())
            .expect("static request");
        let connected = send(&agent, req).await.ok().filter(|(res, _)| res.status() == StatusCode::OK);
        if let Some((res, _connection)) = connected {
            app.files.bus.send(Event::Rescan { host: Some(host.clone()) });
            let mut body = res.into_body();
            let (mut buf, mut event) = (Vec::new(), String::new());
            // SSE stays open; its heartbeat must still produce bytes while the host is alive.
            while let Ok(Some(Ok(frame))) = tokio::time::timeout(RESPONSE_WAIT, body.frame()).await {
                let Some(data) = frame.data_ref() else { continue };
                buf.extend_from_slice(data);
                if buf.len() > 1 << 20 {
                    break; // an agent that never ends a line is not trusted further: reconnect
                }
                while let Some(line) = take_line(&mut buf) {
                    let line = line.trim_end();
                    if let Some(e) = line.strip_prefix("event:") {
                        event = e.trim().to_string();
                    } else if let (Some(d), "fs-change") = (line.strip_prefix("data:"), event.as_str())
                        && let Some(e) = fs_change(&host, d) {
                            app.files.bus.send(e);
                        }
                }
                if app.remotes.get(&host).is_none_or(|a| a.generation != generation) {
                    return;
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

fn take_line(buf: &mut Vec<u8>) -> Option<String> {
    let i = buf.iter().position(|b| *b == b'\n')?;
    Some(String::from_utf8_lossy(&buf.drain(..=i).collect::<Vec<_>>()).into_owned())
}

fn fs_change(host: &str, data: &str) -> Option<Event> {
    let v: Value = serde_json::from_str(data).ok()?;
    let strings = |k: &str| crate::config::strings(&v[k]);
    let files: Vec<Stamp> = serde_json::from_value(v["files"].clone()).unwrap_or_default();
    let moved: Vec<Moved> = serde_json::from_value(v["moved"].clone()).unwrap_or_default();
    Some(Event::FsChange { dirs: strings("dirs"), files, moved, host: Some(host.to_string()) })
}

/// Replace, including the empty plan when the last View on a host closes.
pub fn watch(remotes: &Remotes, mut plans: HashMap<String, RemoteWatch>) {
    for (host, (_, sender)) in remotes.agents.lock().iter() {
        // Repeat a wanted folder on refresh so the Agent retries failed native watches.
        if let Some(next) = plans.remove(host) {
            sender.send_replace(next);
        } else if *sender.borrow() != RemoteWatch::default() {
            sender.send_replace(RemoteWatch::default());
        }
    }
}

/// One PUT at a time per connection. A slow answer cannot undo a more recent close.
async fn send_watches(agent: Agent, mut plans: watch::Receiver<RemoteWatch>) {
    while plans.changed().await.is_ok() {
        let body = serde_json::to_string(&*plans.borrow_and_update()).expect("paths");
        let req = hyper::Request::builder()
            .method(Method::PUT)
            .uri("/api/watch")
            .header(header::HOST, crate::agent::HOST)
            .header(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))
            .header("x-tm-token", &agent.token)
            .body(Body::from(body))
            .expect("static request");
        if !matches!(send(&agent, req).await, Ok((r, _)) if r.status().is_success()) {
            tracing::warn!(event = "remote.watch_failed");
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                result = plans.changed() => if result.is_err() { return; }
            }
            plans.mark_changed();
        }
    }
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod regression;
