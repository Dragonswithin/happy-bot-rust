//! Reads what a handler left of a request, so that its answer arrives.
//!
//! A request can be refused before it was read to the end: a wrong token, or a
//! message above the size limit. Closing the connection with unread data makes
//! the system reset it. The client then fails while it is still sending, and
//! Windows even discards an answer that already arrived. `finish` wraps every
//! route: it lends the body to the handler, takes back what is left when the
//! handler drops it, and discards that before the answer goes out. It keeps
//! nothing in memory and gives up after `PATIENCE`.
use axum::{
    body::{Body, BodyDataStream, Bytes},
    extract::Request,
    middleware::Next,
    response::Response,
};
use futures_util::{Stream, StreamExt};
use std::{
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, ready},
    time::Duration,
};

const PATIENCE: Duration = Duration::from_secs(5);

type Rest = Arc<Mutex<Option<BodyDataStream>>>;

/// A request body that returns to `rest` when it is dropped before its end.
struct Lent {
    body: Option<BodyDataStream>,
    rest: Rest,
}
impl Stream for Lent {
    type Item = Result<Bytes, axum::Error>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(body) = &mut self.body else {
            return Poll::Ready(None);
        };
        let next = ready!(body.poll_next_unpin(cx));
        if !matches!(next, Some(Ok(_))) {
            self.body = None;
        }
        Poll::Ready(next)
    }
}
impl Drop for Lent {
    fn drop(&mut self) {
        if let Ok(mut rest) = self.rest.lock() {
            *rest = self.body.take();
        }
    }
}

pub(super) async fn finish(req: Request, next: Next) -> Response {
    let rest = Rest::default();
    let req = req.map(|body| {
        Body::from_stream(Lent {
            body: Some(body.into_data_stream()),
            rest: rest.clone(),
        })
    });
    let response = next.run(req).await;
    let left = rest.lock().ok().and_then(|mut rest| rest.take());
    if let Some(mut body) = left {
        let read = async { while let Some(Ok(_)) = body.next().await {} };
        let _ = tokio::time::timeout(PATIENCE, read).await;
    }
    response
}
