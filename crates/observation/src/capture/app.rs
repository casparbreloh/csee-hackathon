use super::{
    domain::{Change, Context, NativeEvent, Observation, Source},
    infra::{CaptureOptions, MacosSource},
};
use std::{
    io,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// Live normalized stream. Dropping it kills and reaps the native source.
/// Pull-based consumption provides pipe backpressure without an unbounded queue.
pub struct MacosCapture {
    source: MacosSource,
    session: CaptureSession,
}

impl MacosCapture {
    pub fn start(options: CaptureOptions) -> io::Result<Self> {
        let source = MacosSource::start(options)?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let session = CaptureSession::new(format!(
            "macos-{}-{nonce}-{}",
            std::process::id(),
            NEXT_SESSION.fetch_add(1, Ordering::Relaxed)
        ));
        Ok(Self { source, session })
    }

    pub fn context(&self) -> &Context {
        self.session.context()
    }
}

impl Iterator for MacosCapture {
    type Item = io::Result<Observation>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let native = match self.source.next()? {
                Ok(event) => event,
                Err(error) => return Some(Err(error)),
            };
            let captured_at_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            if let Some(event) = self.session.ingest(native, captured_at_ms) {
                return Some(Ok(event));
            }
        }
    }
}

/// Processing boundary shared by native capture and synthetic-source tests.
/// Owns only the current context, not an unbounded event history.
pub struct CaptureSession {
    session_id: String,
    sequence: u64,
    context: Context,
}

impl CaptureSession {
    pub fn new(session_id: impl Into<String>) -> Self {
        let session_id = session_id.into();
        assert!(!session_id.is_empty(), "session ID must not be empty");
        Self {
            session_id,
            sequence: 0,
            context: Context::default(),
        }
    }

    pub fn context(&self) -> &Context {
        &self.context
    }

    /// Drops stale/background focus notifications and focus without permission.
    /// Sequence numbers, not wall-clock timestamps, define delivery order.
    pub fn ingest(&mut self, event: NativeEvent, captured_at_ms: u64) -> Option<Observation> {
        match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.context.accessibility_granted = Some(*granted);
                self.context.accessibility_error = None;
                if !granted {
                    self.clear_focus();
                }
            }
            Change::AppActivated { app } => {
                self.context.app = Some(app.clone());
                self.context.accessibility_error = None;
                self.clear_focus();
            }
            Change::WindowFocused { app, title } => {
                if !self.can_observe(app) {
                    return None;
                }
                self.context.window_title = title.clone();
                self.context.element = None;
                self.context.accessibility_error = None;
            }
            Change::ElementFocused { app, element } => {
                if !self.can_observe(app) {
                    return None;
                }
                self.context.element = element.clone();
            }
            Change::SelectionChanged { app, .. } => {
                if !self.can_observe(app) {
                    return None;
                }
            }
            Change::AccessibilityUnavailable { app, reason } => {
                if self.context.app.as_ref() != Some(app) {
                    return None;
                }
                self.clear_focus();
                self.context.accessibility_error = Some(reason.clone());
            }
        }
        self.context.updated_at_ms = Some(event.observed_at_ms);
        self.sequence += 1;
        Some(Observation {
            schema_version: 1,
            session_id: self.session_id.clone(),
            event_id: format!("{}:{}", self.session_id, self.sequence),
            sequence: self.sequence,
            observed_at_ms: event.observed_at_ms,
            captured_at_ms,
            source: Source::LiveMacos,
            change: event.change,
        })
    }

    fn can_observe(&self, app: &super::domain::AppIdentity) -> bool {
        self.context.accessibility_granted == Some(true) && self.context.app.as_ref() == Some(app)
    }

    fn clear_focus(&mut self) {
        self.context.window_title = None;
        self.context.element = None;
    }
}
