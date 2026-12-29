// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The routes of the page's listener (spec §9 "What each request may do"), for the Mac's
//! browser and, through `tailscale serve`, other devices; an agent's Unix socket; and the
//! guard in front of them (auth::checks decides, AC-09).

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;

use crate::refused_body::bounded;
use serde_json::json;

use crate::app::{Files, Shared};
use crate::auth::checks::{self, Listener};
use crate::http::{self, err};
use crate::page::ws::FromWeb;

/// The file operations common to the local panel and the SSH helper.
fn operations(files: &Files) -> Router<Files> {
    use crate::api_fs::*;
    Router::new()
        .route("/api/ls", get(ls))
        .route("/api/file", get(file).put(save_file).layer(DefaultBodyLimit::max(save_body_limit(files.text_max))))
        .route("/api/raw", get(raw))
        .route("/api/fs/mkdir", post(fs_mkdir))
        .route("/api/fs/touch", post(fs_touch))
        .route("/api/fs/upload", post(fs_upload).layer(DefaultBodyLimit::max(crate::page::upload::MAX_BYTES)))
        .route("/api/fs/rename", post(fs_rename))
        .route("/api/fs/trash", post(fs_trash))
}

/// The browser's Files API under /fb.
fn files_api(app: &Shared) -> Router<Shared> {
    use crate::panel_api as p;
    operations(&app.files).with_state(app.files.clone())
        .route("/api/state", get(p::get_state))
        .route("/api/ws", get(crate::panel_ws::socket))
        .route("/api/os/open", post(crate::api_fs::os_open))
        .route("/api/os/reveal", post(crate::api_fs::os_reveal))
        .route("/api/terminal/{action}", post(p::terminal))
        .route("/api/workspace", get(p::get_workspace).put(p::put_workspace))
        .route("/api/prefs", get(p::get_prefs).put(p::put_prefs))
        .route("/api/remote/{action}", post(p::remote_action))
        .route("/api/health", get(p::health))
        .layer(middleware::from_fn_with_state(app.clone(), crate::remote::route))
        // a save's or an upload's 413 or 429, the relay's to a remote agent too (remote::route), reads the body on
        .layer(middleware::from_fn(crate::refused_body::read_refused))
}

/// The routes of the page's listener.
pub fn pages(app: Shared) -> Router {
    Router::new()
        .route("/", get(to_sessions))
        .route("/sessions", get(|| async { axum::response::Redirect::permanent("/sessions/") }))
        .route("/sessions/", get(index))
        .route("/kanban", get(|| async { axum::response::Redirect::permanent("/kanban/") }))
        .route("/kanban/", get(board))
        .route("/kanban/{id}", get(board))
        .route("/history", get(|| async { axum::response::Redirect::permanent("/history/") }))
        .route("/history/", get(|headers: HeaderMap| async move { http::page_named("history.html", &headers) }))
        .route("/scheduled", get(|| async { axum::response::Redirect::permanent("/scheduled/") }))
        .route("/scheduled/", get(|headers: HeaderMap| async move { http::page_named("scheduled.html", &headers) }))
        .route("/dashboard", get(|| async { axum::response::Redirect::permanent("/dashboard/") }))
        .route("/dashboard/", get(|headers: HeaderMap| async move { http::page_named("dashboard.html", &headers) }))
        .route("/supervisor/", get(|headers: HeaderMap| async move { http::page_named("supervisor.html", &headers) }))
        .route("/boss/", get(|headers: HeaderMap| async move { http::page_named("boss.html", &headers) }))
        .route("/ws", get(crate::page::ws::socket))
        .route("/api/hello", get(hello))
        .route("/api/settings", get(settings))
        .route("/custom.css", get(custom_css))
        .route("/auth/check", get(check))
        .route("/auth/login", post(crate::webaccess::login).layer(DefaultBodyLimit::max(crate::auth::web::SMALL_BODY)))
        .route("/auth/logout", post(crate::webaccess::logout))
        .route("/paste", bounded(post(crate::page::upload::paste), crate::page::upload::MAX_BYTES))
        .route("/upload", bounded(post(crate::page::upload::upload), crate::page::upload::MAX_BYTES))
        .route("/api/os/dropped", post(crate::dragged::os_dropped))   // this Mac's browser only (auth/checks.rs)
        .route("/api/midi", bounded(post(crate::midi::post), crate::midi::MAX_BYTES))
        .route("/fb", get(|| async { axum::response::Redirect::permanent("/fb/") }))
        .route("/view", get(view))
        .route("/fb/", get(panel))
        .route("/fb/{*path}", get(panel_asset))
        .nest("/fb", files_api(&app))
        .merge(crate::tasks::api::routes())
        .merge(crate::reports::api::routes())
        .merge(crate::hub::pages())
        .merge(crate::messages::api::routes())
        .merge(crate::dashboard::routes())
        .merge(crate::interact::routes())
        .fallback(static_file)
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// An agent's routes on its Unix socket: the Files API at the root, the token decides.
pub fn agent(files: Files, token: String) -> Router {
    operations(&files)
        .route("/api/watch", put(crate::panel_api::watch))
        .route("/api/health", get(crate::panel_api::agent_health))
        .layer(middleware::from_fn(crate::refused_body::read_refused))
        // the agent's events for the Mac's relay: never on the page's listener, where a stream
        // would outlive the sign-in it was opened with (AC-09)
        .route("/api/events", get(crate::panel_api::events))
        .route("/api/paste", bounded(post(crate::remote::agent_paste), crate::page::upload::MAX_BYTES))
        // the project's sessions there, for its Boss (terminum-boss.md AC-330): never on the page's listener
        .route("/api/transcript", post(crate::remote::agent_transcript))
        .layer(middleware::from_fn_with_state(Arc::<str>::from(token), agent_guard))
        .with_state(files)
}

/// Whether a request carries a valid sign-in.
fn signed_in(app: &Shared, req: &Request) -> bool {
    // a browser sends Sec-Fetch-Site (Node's fetch sends only Sec-Fetch-Mode): it may present
    // only a credential, never the secret (AC-09)
    let browser = req.headers().contains_key("sec-fetch-site");
    checks::credential_of(req.headers()).is_some_and(|c| app.signins.check(&c, browser))
}

async fn guard(State(app): State<Shared>, mut req: Request, next: Next) -> Response {
    let ok = signed_in(&app, &req);
    let allow = crate::webaccess::allow_hosts(&app);
    let listener = Listener { port: app.cfg.port, allow: &allow };
    let h = req.headers().clone();
    let header = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
    let forwarded = checks::is_forwarded(h.keys().map(|k| k.as_str()));
    let local = match checks::decide(&listener, req.method().as_str(), req.uri().path(), header, forwarded, ok) {
        Ok(local) => local,
        Err(d) => {
            app.denied.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tracing::warn!(event = "auth.denied", reason = d.code, path = %req.uri().path());
            return hardened(d.into_response());
        }
    };
    req.extensions_mut().insert(FromWeb(!local));
    hardened(next.run(req).await)
}

/// Every answer's headers, a refusal's too: no sniffing, no referrer, not kept (unless the
/// answer says how), no camera, microphone or the like, no window of another site holding
/// this one, no other site embedding its answers (AC-09).
fn hardened(mut res: Response) -> Response {
    let hs = res.headers_mut();
    hs.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    hs.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    hs.insert("permissions-policy", HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"));
    hs.insert("cross-origin-opener-policy", HeaderValue::from_static("same-origin"));
    hs.insert("cross-origin-resource-policy", HeaderValue::from_static("same-origin"));
    hs.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    res
}

/// An agent answers only the Mac's terminumd: its Host and the token it got on stdin.
async fn agent_guard(State(token): State<Arc<str>>, req: Request, next: Next) -> Response {
    let h = req.headers();
    let host_ok = h.get(header::HOST).and_then(|v| v.to_str().ok()) == Some(crate::agent::HOST);
    let token_ok = h.get("x-tm-token").and_then(|v| v.to_str().ok()).is_some_and(|t| crate::auth::crypto::same(t, &token));
    if !host_ok || !token_ok {
        return err(StatusCode::UNAUTHORIZED, "bad_token", "Missing or wrong token");
    }
    next.run(req).await
}

async fn index(headers: HeaderMap) -> Response {
    http::page_index(&headers)
}

/// "/" leads to the session list, its query kept (`?trace=1`, AC-38).
async fn to_sessions(uri: axum::http::Uri) -> Response {
    let to = uri.query().map_or_else(|| "/sessions/".to_string(), |q| format!("/sessions/?{q}"));
    axum::response::Redirect::temporary(&to).into_response()
}

async fn board(headers: HeaderMap) -> Response {
    http::page_named("kanban.html", &headers)
}

async fn static_file(req: Request) -> Response {
    http::page_file(req.uri().path(), req.headers()).unwrap_or_else(|| err(StatusCode::NOT_FOUND, "not_found", "Not found"))
}

#[derive(Deserialize)]
struct ViewQuery {
    #[serde(default)]
    path: String,
    host: Option<String>,
}

/// `/view?path=&host=`: View alone in a second browser tab (AC-70), signed in by the page's
/// own storage (same origin), so no secret is in the address.
async fn view(Query(q): Query<ViewQuery>) -> Response {
    let enc = |s: &str| percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string();
    let mut to = format!("/fb/?view={}", enc(&q.path));
    if let Some(h) = q.host.filter(|h| !h.is_empty()) {
        to.push_str(&format!("&host={}", enc(&h)));
    }
    axum::response::Redirect::to(&to).into_response()
}

async fn panel(headers: HeaderMap) -> Response {
    http::panel_file("", &headers)
}

async fn panel_asset(UrlPath(path): UrlPath<String>, headers: HeaderMap) -> Response {
    http::panel_file(&path, &headers)
}

#[derive(Deserialize)]
struct Hello {
    #[serde(default)]
    n: String,
    #[serde(default)]
    id: String,
}

/// `GET /api/hello?n=&id=` (no sign-in): the server proves it holds the page's sign-in, and
/// says its boot, which the page's credential is made with (auth/signin.rs).
async fn hello(State(app): State<Shared>, Query(q): Query<Hello>) -> Response {
    match app.signins.hello(&q.id, &q.n) {
        // `apps`: Finder and default apps exist here (macOS), told to a known sign-in only
        Ok((proof, boot)) => Json(json!({"proof": proof, "boot": boot, "apps": cfg!(target_os = "macos")})).into_response(),
        Err(d) => d.into_response(),
    }
}

async fn settings(State(app): State<Shared>) -> Json<serde_json::Value> {
    Json(app.looks.message(false))
}

/// The user's stylesheet (AC-19), loaded after the page's own; empty when there is none.
async fn custom_css(State(app): State<Shared>) -> Response {
    let path = app.cfg.home.join("custom.css");
    let css = match std::fs::metadata(&path) {
        Ok(m) if m.len() <= 64 << 10 => std::fs::read(&path).unwrap_or_default(),
        Ok(_) => b"/* custom.css is larger than 64 KB: not loaded */".to_vec(),
        Err(_) => Vec::new(),
    };
    let mut res = css.into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/css; charset=utf-8"));
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

/// `GET /auth/check`: 204 when signed in; else 401 with what the page shows: the password
/// form, or how to set a password when there is none.
async fn check(State(app): State<Shared>, req: Request) -> Response {
    if signed_in(&app, &req) {
        return StatusCode::NO_CONTENT.into_response();
    }
    let web = crate::webaccess::status(&app);
    let body = if web["set"] == true {
        json!({"error": "bad_session", "login": "password", "message": "Signed out: sign in again"})
    } else {
        let message = web["error"].as_str().unwrap_or(crate::webaccess::NO_PASSWORD).to_string();
        json!({"error": "bad_session", "login": "none", "message": message})
    };
    (StatusCode::UNAUTHORIZED, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    #[tokio::test]
    async fn ac86_helper_accepts_only_authenticated_remote_operations() {
        let (root, app) = crate::testutil::app("agent-routes");
        let routes = agent(app.files.clone(), "test".into());
        for (host, key, path, status) in [
            ("other", "test", "/api/health", 401),
            (crate::agent::HOST, "wrong", "/api/health", 401),
            (crate::agent::HOST, "test", "/api/health", 200),
            (crate::agent::HOST, "test", "/api/ws", 404),
            (crate::agent::HOST, "test", "/api/workspace", 404),
            (crate::agent::HOST, "test", "/sessions/", 404),
        ] {
            let req = Request::builder().uri(path).header(header::HOST, host).header("x-tm-token", key)
                .body(axum::body::Body::empty()).unwrap();
            assert_eq!(routes.clone().oneshot(req).await.unwrap().status(), status, "{path}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// terminum-boss.md AC-330: a host's Agent reads its transcripts for terminumd; the page's listener has no such route.
    #[tokio::test]
    async fn ac330_only_a_hosts_agent_answers_what_its_transcripts_say() {
        use crate::transcript::{ask::{Ask, Request as Asked}, turns::Source};
        let (root, app) = crate::testutil::app("agent-transcript");
        let gone = Source { agent: "claude".into(), session: "11111111-1111-4111-8111-111111111111".into(), path: root.join("none.jsonl").display().to_string(), ..Source::default() };
        let asked = |key: &str| Request::builder().method("POST").uri("/api/transcript").header(header::HOST, crate::agent::HOST).header("x-tm-token", key)
            .header(header::CONTENT_TYPE, "application/json").body(axum::body::Body::from(serde_json::to_vec(&Asked::new(Ask::Rows(gone.clone(), Default::default(), 1))).unwrap())).unwrap();
        let there = agent(app.files.clone(), "test".into());
        assert_eq!(there.clone().oneshot(asked("wrong")).await.unwrap().status(), 401);
        let answer = there.oneshot(asked("test")).await.unwrap();
        assert_eq!(answer.status(), 200);
        let said = axum::body::to_bytes(answer.into_body(), 1 << 16).await.unwrap();
        assert_eq!(&said[..], br#"{"Rows":{"Err":"Gone"}}"#);
        // the page's, for a file here or by a host's name
        let page = files_api(&app).with_state(app.clone());
        for host in ["", "devbox"] {
            let mut asked = asked("test");
            asked.headers_mut().insert("x-tm-host", host.parse().unwrap());
            assert_eq!(page.clone().oneshot(asked).await.unwrap().status(), 404, "{host}");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
