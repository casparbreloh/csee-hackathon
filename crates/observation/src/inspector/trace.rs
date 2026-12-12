use super::infra::{encode, local_requests_only};
use async_stream::stream;
use axum::{
    Router,
    extract::State,
    middleware,
    response::{
        IntoResponse, Response,
        sse::{KeepAlive, Sse},
    },
    routing::get,
};
use carry_trace::{
    Subscription,
    recording::{Record, Recording},
};
use std::{convert::Infallible, net::SocketAddr, sync::Arc, time::Duration};

#[derive(Clone)]
pub enum TraceFeed {
    Live(Subscription),
    Saved(Arc<Recording>),
}

impl TraceFeed {
    pub fn router(self, address: SocketAddr) -> Router {
        Router::new()
            .route("/api/carry-trace", get(events))
            .with_state(self)
            .layer(middleware::from_fn_with_state(address, local_requests_only))
    }
}

async fn events(State(feed): State<TraceFeed>) -> Response {
    let events = stream! {
        match feed {
            TraceFeed::Live(mut trace) => {
                yield Ok::<_, Infallible>(encode("header", trace.header()));
                let mut tick = tokio::time::interval(Duration::from_millis(100));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tick.tick().await;
                    for event in trace.read() {
                        yield Ok(encode("trace", Record::Event { event }));
                    }
                }
            }
            TraceFeed::Saved(recording) => {
                yield Ok(encode("header", &recording.header));
                for event in &recording.events {
                    yield Ok(encode("trace", Record::Event { event: event.clone() }));
                }
                yield Ok(encode("end", serde_json::json!({
                    "complete": recording.complete,
                    "lossless": recording.is_lossless(),
                })));
            }
        }
    };
    Sse::new(events)
        .keep_alive(KeepAlive::default())
        .into_response()
}
