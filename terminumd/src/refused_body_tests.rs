// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use std::io::{Read, Write};

use axum::extract::DefaultBodyLimit;
use axum::routing::put;
use axum::Router;

/// Sends `size` bytes to a route refusing bodies over 1 MiB; (whether all of it was taken, the answer).
fn send(router: Router, size: usize) -> (bool, String) {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(async move { axum::serve(listener, router).await });
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    write!(s, "PUT /f HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {size}\r\n\r\n").unwrap();
    let chunk = vec![b'x'; 64 << 10];
    let sent = (0..size / chunk.len()).all(|_| s.write_all(&chunk).is_ok());
    let mut answer = Vec::new();
    let _ = s.read_to_end(&mut answer);
    rt.shutdown_background();
    (sent, String::from_utf8_lossy(&answer).into_owned())
}

fn limited() -> Router {
    Router::new().route("/f", put(|_: axum::body::Bytes| async { "saved" }).layer(DefaultBodyLimit::max(1 << 20)))
}

#[test]
fn ac56_a_body_refused_for_its_size_is_read_on_so_its_413_reaches_the_client() {
    // 32 MiB is far more than the sockets' buffers: closed with it unread, the sender would get a reset
    let (sent, answer) = send(limited().layer(axum::middleware::from_fn(super::read_refused)), 32 << 20);
    assert!(sent, "the whole body was taken; answer: {answer:.200}");
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer:.200}");
}

#[test]
fn a_body_within_the_limit_reaches_its_handler_through_the_layer() {
    let (sent, answer) = send(limited().layer(axum::middleware::from_fn(super::read_refused)), 512 << 10);
    assert!(sent);
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("saved"), "{answer:.200}");
}

#[test]
fn ac56_after_a_refused_body_the_same_connection_takes_the_next_request() {
    // browsers keep connections alive: the body read on leaves the connection usable, not reset
    let router = limited().layer(axum::middleware::from_fn(super::read_refused));
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let addr = listener.local_addr().unwrap();
    rt.spawn(async move { axum::serve(listener, router).await });
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let size = 8 << 20;
    write!(s, "PUT /f HTTP/1.1\r\nHost: x\r\nContent-Length: {size}\r\n\r\n").unwrap();
    s.write_all(&vec![b'x'; size]).unwrap();
    write!(s, "PUT /f HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok").unwrap();
    let mut answer = Vec::new();
    let _ = s.read_to_end(&mut answer);
    rt.shutdown_background();
    let answer = String::from_utf8_lossy(&answer);
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer:.200}");
    assert!(answer.contains("HTTP/1.1 200") && answer.ends_with("saved"), "{answer:.400}");
}

#[test]
fn ac56_a_route_without_the_layer_starts_no_reading_of_a_refused_body() {
    // /auth/login, open to a client not signed in, answers 413 and 429 without the layer: its
    // refused body is not read on, so such a client cannot make terminumd read 256 MB
    let router = limited().route("/g", super::bounded(put(|| async { "kept" }), 1 << 20));
    let (sent, answer) = send(router, 32 << 20);
    assert!(!sent, "a body refused off the layer was read on; answer: {answer:.200}");
}

#[test]
fn ac56_bounded_refuses_over_its_limit_and_reads_the_body_on() {
    let router = Router::new().route("/f", super::bounded(put(|_: axum::body::Bytes| async { "saved" }), 1 << 20));
    let (sent, answer) = send(router, 32 << 20);
    assert!(sent, "the whole body was taken; answer: {answer:.200}");
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer:.200}");
}
