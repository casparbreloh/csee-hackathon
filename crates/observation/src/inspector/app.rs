use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

use axum::Router;
use tokio::{
    net::TcpListener,
    sync::{broadcast, watch},
};

use crate::capture::{CaptureOptions, MacosCapture, Observation};

#[derive(Clone)]
pub struct Inspector {
    events: broadcast::Sender<Observation>,
    status: watch::Sender<CaptureStatus>,
}

#[derive(Clone, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum CaptureStatus {
    Running,
    Failed { reason: String },
}

impl Default for Inspector {
    fn default() -> Self {
        Self::new()
    }
}

impl Inspector {
    pub fn new() -> Self {
        Self {
            events: broadcast::channel(128).0,
            status: watch::channel(CaptureStatus::Running).0,
        }
    }

    pub async fn listen(port: u16) -> io::Result<TcpListener> {
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await
    }

    pub fn router(
        &self,
        address: SocketAddr,
        assets: PathBuf,
        capture: Option<CaptureOptions>,
    ) -> Router {
        super::infra::router(self.clone(), address, assets, capture)
    }

    pub fn publish(&self, event: Observation) {
        let _ = self.events.send(event);
    }

    pub fn capture_failed(&self, reason: String) {
        self.status.send_replace(CaptureStatus::Failed { reason });
    }

    pub(super) fn subscribe(
        &self,
    ) -> (
        broadcast::Receiver<Observation>,
        watch::Receiver<CaptureStatus>,
    ) {
        (self.events.subscribe(), self.status.subscribe())
    }

    pub(super) fn start_capture(&self, options: CaptureOptions) {
        let publisher = self.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("carry-inspector-capture".into())
            .spawn(move || {
                let result = (|| -> io::Result<()> {
                    for event in MacosCapture::start(options)? {
                        publisher.publish(event?);
                    }
                    Err(io::Error::other("Native capture ended"))
                })();
                if let Err(error) = result {
                    publisher.capture_failed(error.to_string());
                }
            })
        {
            self.capture_failed(error.to_string());
        }
    }
}
