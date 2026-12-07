// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A body refused unread (413: too large; 429: two uploads running already) is read to its end,
//! within bounds, before the connection closes: closed with the rest unread, the kernel answers
//! the sender with a reset, which can discard the answer before the client reads it (AC-56:
//! "answers 413 as JSON").

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Request};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::MethodRouter;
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
            None => Poll::Ready(Some(Err(axum::Error::new("the body was taken to be read on")))),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.0.lock().as_ref().is_some_and(HttpBody::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.0.lock().as_ref().map_or_else(|| SizeHint::with_exact(0), HttpBody::size_hint)
    }
}

/// A route taking large bodies: refuses one over `most` bytes, and its 413 or 429 reads the body on.
/// Only such routes carry the layer, all behind the sign-in guard: a request not signed in, or one
/// to another route (`/auth/login` among them), starts no reading.
pub fn bounded<S: Clone + Send + Sync + 'static>(route: MethodRouter<S>, most: usize) -> MethodRouter<S> {
    route.layer(DefaultBodyLimit::max(most)).layer(axum::middleware::from_fn(read_refused))
}

/// Middleware: an answer of 413 or 429 reads the rest of its request's body in the background while
/// it is sent; every other answer leaves the body as its handler did.
pub async fn read_refused(req: Request, next: Next) -> Response {
    let slot = Arc::new(Mutex::new(None));
    let req = req.map(|body| {
        *slot.lock() = Some(body);
        Body::new(Held(slot.clone()))
    });
    let answer = next.run(req).await;
    if matches!(answer.status(), StatusCode::PAYLOAD_TOO_LARGE | StatusCode::TOO_MANY_REQUESTS)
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
