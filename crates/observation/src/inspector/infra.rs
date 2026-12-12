use std::{
    convert::Infallible,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Once},
    time::Duration,
};

use async_stream::stream;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::get,
};
use tokio::sync::broadcast;
use tower_http::services::ServeDir;

use super::{
    app::{CaptureStatus, Inspector},
    workflow::Progress,
};
use crate::{capture::CaptureOptions, purchase_trigger::ReplayContext};

#[derive(serde::Serialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
pub(super) enum InspectorMode {
    Events,
    LiveTrace,
    SavedTrace {
        #[serde(skip_serializing_if = "Option::is_none")]
        filename: Option<String>,
    },
}

#[derive(serde::Serialize)]
struct InitialStatus {
    #[serde(flatten)]
    status: CaptureStatus,
    purchase_mode: bool,
    signal_replay: bool,
    replay_context: Option<ReplayContext>,
    workflow_progress: Option<Progress>,
    replay_profiles: Option<serde_json::Value>,
}

#[derive(Clone)]
struct StreamState {
    inspector: Inspector,
    capture: Option<CaptureOptions>,
    start: Arc<Once>,
}

pub(super) fn router(
    inspector: Inspector,
    address: SocketAddr,
    assets: PathBuf,
    capture: Option<CaptureOptions>,
) -> Router {
    observation_routes(inspector, capture)
        .route(
            "/api/inspector-mode",
            get(async || Json(InspectorMode::Events)),
        )
        .fallback_service(ServeDir::new(assets))
        .layer(middleware::from_fn_with_state(address, local_requests_only))
}

pub(super) fn observation_routes(inspector: Inspector, capture: Option<CaptureOptions>) -> Router {
    Router::new()
        .route("/api/events", get(events))
        .with_state(StreamState {
            inspector,
            capture,
            start: Arc::new(Once::new()),
        })
}

pub(super) async fn local_requests_only(
    State(address): State<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let embedding_page = matches!(request.uri().path(), "/" | "/index.html")
        && headers
            .get("sec-fetch-dest")
            .is_some_and(|dest| dest == "iframe");
    if headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        != Some(address.to_string().as_str())
        || (!embedding_page && !same_origin(headers, address))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; style-src 'self' 'unsafe-inline'; base-uri 'none'",
        ),
    );
    response
}

fn same_origin(headers: &HeaderMap, address: SocketAddr) -> bool {
    headers
        .get(header::ORIGIN)
        .is_none_or(|origin| origin == format!("http://{address}").as_str())
        && headers
            .get("sec-fetch-site")
            .is_none_or(|site| site == "same-origin" || site == "none")
}

pub(super) fn encode(name: &'static str, data: impl serde::Serialize) -> Event {
    Event::default()
        .event(name)
        .json_data(data)
        .expect("inspector payload is JSON serializable")
}

async fn events(State(state): State<StreamState>) -> Response {
    let (mut observations, mut status, purchase_snapshot) = state.inspector.subscribe();
    let (replay_context, workflow_progress) = purchase_snapshot.unzip();
    let purchase_mode = state.inspector.purchase_mode();
    let (workflow_snapshot, mut workflow) = state.inspector.workflow.subscribe();
    let workflow_feed = state.inspector.workflow.clone();
    let initial = InitialStatus {
        status: status.borrow_and_update().clone(),
        purchase_mode,
        signal_replay: state.inspector.signal_replay,
        replay_context,
        workflow_progress,
        replay_profiles: state.inspector.replay_profiles(),
    };
    if let Some(options) = state.capture {
        state
            .start
            .call_once(|| state.inspector.start_capture(options));
    }
    let body = stream! {
        yield Ok::<_, Infallible>(encode("capture_status", initial));
        if let Some(snapshot) = workflow_snapshot {
            yield Ok(encode("workflow_progress", snapshot));
        }
        loop {
            tokio::select! {
                changed = status.changed() => {
                    if changed.is_err() { break; }
                    let current = status.borrow_and_update().clone();
                    yield Ok(encode("capture_status", current));
                }
                update = workflow.recv() => match update {
                    Ok(progress) => yield Ok(encode("workflow_progress", progress)),
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        let (snapshot, next) = workflow_feed.subscribe();
                        workflow = next;
                        yield Ok(encode("gap", serde_json::json!({"missed": missed})));
                        if let Some(snapshot) = snapshot {
                            yield Ok(encode("workflow_progress", snapshot));
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                event = observations.recv() => match event {
                    Ok(event) if purchase_mode => yield Ok(encode("purchase_observation", event)),
                    Ok(event) => yield Ok(encode("observation", event.observation)),
                    Err(broadcast::error::RecvError::Lagged(missed)) => yield Ok(encode("gap", serde_json::json!({"missed": missed}))),
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    };
    let mut response = Sse::new(body)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
