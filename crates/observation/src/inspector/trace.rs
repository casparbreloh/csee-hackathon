use super::{
    Inspector,
    infra::{InspectorMode, encode, local_requests_only, observation_routes},
};
use async_stream::stream;
use axum::{
    Json, Router,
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
use std::{convert::Infallible, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};
use tower_http::services::ServeDir;

#[derive(Clone)]
pub enum TraceFeed {
    Live {
        trace: Subscription,
        inspector: Inspector,
    },
    Saved {
        recording: Arc<Recording>,
        filename: Option<String>,
    },
}

impl TraceFeed {
    pub fn router(self, address: SocketAddr, assets: PathBuf) -> Router {
        let observations = match &self {
            Self::Live { inspector, .. } => observation_routes(inspector.clone(), None),
            Self::Saved { .. } => Router::new(),
        };
        Router::new()
            .route("/api/carry-trace", get(events))
            .route("/api/inspector-mode", get(mode))
            .with_state(self)
            .merge(observations)
            .fallback_service(ServeDir::new(assets))
            .layer(middleware::from_fn_with_state(address, local_requests_only))
    }
}

async fn mode(State(feed): State<TraceFeed>) -> Json<InspectorMode> {
    Json(match feed {
        TraceFeed::Live { .. } => InspectorMode::LiveTrace,
        TraceFeed::Saved { filename, .. } => InspectorMode::SavedTrace { filename },
    })
}

async fn events(State(feed): State<TraceFeed>) -> Response {
    let events = stream! {
        match feed {
            TraceFeed::Live { mut trace, .. } => {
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
            TraceFeed::Saved { recording, .. } => {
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
