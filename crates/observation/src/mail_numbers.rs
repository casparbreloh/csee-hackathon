use crate::{
    capture::{AppIdentity, Change, Observation},
    request_profiles::{RequestApp, RequestProfiles},
};
const HANDOFF_MS: u64 = 30_000;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct MailNumbersCorrelation {
    pub request_id: String,
    pub evidence_event_ids: [String; 2],
}

struct MailRequest {
    id: String,
    event_id: String,
    at_ms: u64,
}

#[derive(Default)]
pub struct MailNumbersCorrelator {
    profiles: RequestProfiles,
    session_id: String,
    sequence: u64,
    granted: bool,
    foreground: Option<AppIdentity>,
    mail_request: Option<MailRequest>,
}

impl MailNumbersCorrelator {
    pub fn with_profiles(profiles: RequestProfiles) -> Self {
        Self {
            profiles,
            ..Self::default()
        }
    }

    pub fn ingest(&mut self, event: &Observation) -> Option<MailNumbersCorrelation> {
        if event.schema_version != 1 {
            *self = Self::with_profiles(self.profiles.clone());
            return None;
        }
        if self.session_id != event.session_id {
            *self = Self::with_profiles(self.profiles.clone());
            self.session_id.clone_from(&event.session_id);
        }
        if self.sequence.checked_add(1) != Some(event.sequence) {
            self.granted = false;
            self.foreground = None;
            self.mail_request = None;
            if event.sequence <= self.sequence {
                return None;
            }
        }
        self.sequence = event.sequence;

        match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.mail_request = None;
            }
            Change::AppActivated { app } => {
                if self
                    .foreground
                    .as_ref()
                    .and_then(|app| self.profiles.app(app))
                    != Some(RequestApp::Mail)
                    || self.profiles.app(app) != Some(RequestApp::Numbers)
                {
                    self.mail_request = None;
                }
                self.foreground = Some(app.clone());
            }
            Change::AccessibilityUnavailable { app, .. }
                if self.foreground.as_ref() == Some(app) =>
            {
                self.mail_request = None;
            }
            Change::WindowFocused { app, title }
                if self.granted
                    && self.foreground.as_ref() == Some(app)
                    && self.profiles.app(app) == Some(RequestApp::Mail) =>
            {
                self.mail_request = title
                    .as_deref()
                    .and_then(|title| self.profiles.mail_id(title))
                    .map(|id| MailRequest {
                        id: id.into(),
                        event_id: event.event_id.clone(),
                        at_ms: event.observed_at_ms,
                    });
            }
            Change::SelectionChanged {
                app,
                window_title,
                selection,
            } if self.granted
                && self.foreground.as_ref() == Some(app)
                && self.profiles.app(app) == Some(RequestApp::Numbers) =>
            {
                let request = self.mail_request.as_ref()?;
                if !matches!(
                    event.observed_at_ms.checked_sub(request.at_ms),
                    Some(0..=HANDOFF_MS)
                ) {
                    self.mail_request = None;
                    return None;
                }
                let title = window_title.as_deref()?;
                if self.profiles.numbers_window(title)
                    && self.profiles.numbers_id(selection) == Some(request.id.as_str())
                {
                    let request = self.mail_request.take()?;
                    return Some(MailNumbersCorrelation {
                        request_id: request.id,
                        evidence_event_ids: [request.event_id, event.event_id.clone()],
                    });
                }
            }
            _ => {}
        }
        None
    }
}
