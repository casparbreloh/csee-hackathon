use crate::{
    capture::{AppIdentity, Change, Observation},
    event_workflow::{Check, EventStamp, SignalValue, Workflow, WorkflowEngine},
    request_profiles::{RequestApp, RequestProfiles},
};

const MAIL_REQUEST: &str = "mail.request_id";
const NUMBERS_REQUEST: &str = "numbers.request_id";

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct MailNumbersCorrelation {
    pub request_id: String,
    pub evidence_event_ids: [String; 2],
}

pub struct MailNumbersCorrelator {
    profiles: RequestProfiles,
    engine: WorkflowEngine,
    granted: bool,
    foreground: Option<AppIdentity>,
}

impl Default for MailNumbersCorrelator {
    fn default() -> Self {
        Self::with_profiles(RequestProfiles::default())
    }
}

impl MailNumbersCorrelator {
    pub fn with_profiles(profiles: RequestProfiles) -> Self {
        let workflow = Workflow::from_json(include_str!("../workflows/mail-numbers.json"))
            .expect("built-in Mail to Numbers workflow");
        workflow
            .require_signals(MAIL_REQUEST, NUMBERS_REQUEST)
            .expect("built-in Mail to Numbers signals");
        Self {
            profiles,
            engine: WorkflowEngine::new(workflow),
            granted: false,
            foreground: None,
        }
    }

    pub fn ingest(&mut self, event: &Observation) -> Option<MailNumbersCorrelation> {
        let stamp = EventStamp::from(event);
        let advance = self.engine.advance(&stamp);
        if advance.reset {
            self.granted = false;
            self.foreground = None;
        }
        if !advance.accept {
            return None;
        }

        match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.engine.clear_binding();
            }
            Change::AppActivated { app } => {
                if self
                    .foreground
                    .as_ref()
                    .and_then(|app| self.profiles.app(app))
                    != Some(RequestApp::Mail)
                    || self.profiles.app(app) != Some(RequestApp::Numbers)
                {
                    self.engine.clear_binding();
                }
                self.foreground = Some(app.clone());
            }
            Change::AccessibilityUnavailable { app, .. }
                if self.foreground.as_ref() == Some(app) =>
            {
                self.engine.clear_binding();
            }
            Change::WindowFocused { app, title }
                if self.granted
                    && self.foreground.as_ref() == Some(app)
                    && self.profiles.app(app) == Some(RequestApp::Mail) =>
            {
                let value = title
                    .as_deref()
                    .and_then(|title| self.profiles.mail_id(title))
                    .map_or(SignalValue::Unknown(()), |id| SignalValue::Text(id.into()));
                self.engine.push(&stamp, MAIL_REQUEST, &value);
            }
            Change::SelectionChanged {
                app,
                window_title,
                selection,
            } if self.granted
                && self.foreground.as_ref() == Some(app)
                && self.profiles.app(app) == Some(RequestApp::Numbers) =>
            {
                self.engine.expire_at(stamp.observed_at_ms);
                let title = window_title.as_deref()?;
                if !self.profiles.numbers_window(title) {
                    return None;
                }
                let id = self.profiles.numbers_id(selection)?;
                if let Check::Triggered(candidate) =
                    self.engine
                        .push(&stamp, NUMBERS_REQUEST, &SignalValue::Text(id.into()))
                {
                    return Some(MailNumbersCorrelation {
                        request_id: candidate.request_id,
                        evidence_event_ids: candidate.evidence_event_ids,
                    });
                }
            }
            _ => {}
        }
        None
    }
}
