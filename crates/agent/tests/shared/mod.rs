use axum::{Json, Router, http::StatusCode, routing::post};
use carry_agent::{Adapter, Change, Langfuse, Trace};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

pub struct Spoken<A>(pub A);

impl<A: Adapter> Adapter for Spoken<A>
where
    A::Error: ToString,
{
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        self.0.current(change).map_err(|e| e.to_string())
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        self.0.apply(change).map_err(|e| e.to_string())
    }

    fn holds(&mut self, change: &Change) -> Result<bool, String> {
        self.0.holds(change).map_err(|e| e.to_string())
    }
}

pub async fn langfuse_body(trace: &Trace) -> String {
    let bodies = Arc::new(Mutex::new(String::new()));
    let spans = Arc::clone(&bodies);
    let scores = Arc::clone(&bodies);
    let router = Router::new()
        .route(
            "/api/public/otel/v1/traces",
            post(move |Json(body): Json<Value>| async move {
                spans.lock().unwrap().push_str(&body.to_string());
                Json(json!({}))
            }),
        )
        .route(
            "/api/public/scores",
            post(move |Json(body): Json<Value>| async move {
                scores.lock().unwrap().push_str(&body.to_string());
                StatusCode::ACCEPTED
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    Langfuse::new(&url, "pk".into(), "sk".into())
        .unwrap()
        .export(trace, None, &[])
        .await
        .unwrap();
    bodies.lock().unwrap().clone()
}
