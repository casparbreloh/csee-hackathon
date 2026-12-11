use crate::capture::{AppIdentity, Change, Observation, Selection};

const SUBJECT_PREFIX: &str = "Carry Purchase Request ";
const REQUEST_WINDOW: &str = "Carry Observation Requests";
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
    session_id: String,
    sequence: u64,
    granted: bool,
    foreground: Option<AppIdentity>,
    mail_request: Option<MailRequest>,
}

impl MailNumbersCorrelator {
    pub fn ingest(&mut self, event: &Observation) -> Option<MailNumbersCorrelation> {
        if event.schema_version != 1 {
            *self = Self::default();
            return None;
        }
        if self.session_id != event.session_id {
            *self = Self::default();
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
                if !self.foreground.as_ref().is_some_and(is_mail) || !is_numbers(app) {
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
                if self.granted && self.foreground.as_ref() == Some(app) && is_mail(app) =>
            {
                self.mail_request = title
                    .as_deref()
                    .and_then(|title| title.strip_prefix(SUBJECT_PREFIX))
                    .filter(|id| is_request_id(id))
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
            } if self.granted && self.foreground.as_ref() == Some(app) && is_numbers(app) => {
                let request = self.mail_request.as_ref()?;
                if !matches!(
                    event.observed_at_ms.checked_sub(request.at_ms),
                    Some(0..=HANDOFF_MS)
                ) {
                    self.mail_request = None;
                    return None;
                }
                let title = window_title.as_deref()?;
                if title.strip_suffix(".csv").unwrap_or(title) != REQUEST_WINDOW {
                    return None;
                }
                let Selection::Selected(id) = selection else {
                    return None;
                };
                if id == &request.id {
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

fn is_mail(app: &AppIdentity) -> bool {
    app.bundle_id.as_deref() == Some("com.apple.mail")
}

fn is_numbers(app: &AppIdentity) -> bool {
    matches!(
        app.bundle_id.as_deref(),
        Some("com.apple.Numbers" | "com.apple.iWork.Numbers")
    )
}

fn is_request_id(id: &str) -> bool {
    id.strip_prefix("P-")
        .is_some_and(|digits| digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit()))
}
