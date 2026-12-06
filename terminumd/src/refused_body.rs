// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A body refused for its size (413) is read to its end, within bounds, before the connection
//! closes: closed with the rest unread, the kernel answers the sender with a reset, which can
//! discard the 413 before the client reads it (AC-56: "answers 413 as JSON").

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use http_body_util::BodyExt;
use hyper::body::{Body as HttpBody, Frame, SizeHint};
use parking_lot::Mutex;

/// The most of a refused body read before its connection is dropped anyway.
pub const DRAIN_MOST: usize = 256 << 20;
/// How long a refused body is read at most.
pub const DRAIN_WAIT: Duration = Duration::from_secs(30);

/// The request's body, held where this layer finds it again once the handler dropped it.
struct Held(Arc<Mutex<Option<Body>>>);

impl HttpBody for Held {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        match self.0.lock().as_mut() {
            Some(body) => Pin::new(body).poll_frame(cx),
            None => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.0.lock().as_ref().is_none_or(HttpBody::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.0.lock().as_ref().map_or_else(|| SizeHint::with_exact(0), HttpBody::size_hint)
    }
}

/// Middleware: an answer of 413 reads the rest of its request's body in the background while it
/// is sent; every other answer leaves the body as its handler did.
pub async fn read_refused(req: Request, next: Next) -> Response {
    let slot = Arc::new(Mutex::new(None));
    let req = req.map(|body| {
        *slot.lock() = Some(body);
        Body::new(Held(slot.clone()))
    });
    let answer = next.run(req).await;
    if answer.status() == StatusCode::PAYLOAD_TOO_LARGE
        && let Some(rest) = slot.lock().take()
    {
        tokio::spawn(drain(rest));
    }
    answer
}

async fn drain(mut rest: Body) {
    let _ = tokio::time::timeout(DRAIN_WAIT, async {
        let mut read = 0;
        while let Some(Ok(frame)) = rest.frame().await {
            read += frame.data_ref().map_or(0, Bytes::len);
            if read > DRAIN_MOST {
                break;
            }
        }
    })
    .await;
}

#[cfg(test)]
#[path = "refused_body_tests.rs"]
mod tests;
