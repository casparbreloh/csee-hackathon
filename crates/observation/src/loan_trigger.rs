//! Observation-only trigger for the fictional TextEdit → Reminders demo.
use crate::capture::{AppIdentity, Change, Observation};

const TEXTEDIT: &str = "com.apple.TextEdit";
const REMINDERS: &str = "com.apple.reminders";
const HANDOFF_MS: u64 = 30_000;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct LoanReminderDecision {
    pub loan_id: String,
    pub proposed_title: String,
    /// TextEdit window and body observations, followed by Reminders field focus.
    pub evidence_event_ids: [String; 3],
}

struct LoanWindow {
    id: String,
    event_id: String,
}

struct LoanDraft {
    body_event_id: String,
    observed_at_ms: u64,
}

/// Feed all normalized observations in delivery order, not a filtered stream.
/// Missing evidence, permission or continuity yields no decision.
#[derive(Default)]
pub struct LoanReminderTrigger {
    session_id: String,
    last_sequence: u64,
    granted: bool,
    app: Option<AppIdentity>,
    loan: Option<LoanWindow>,
    draft: Option<LoanDraft>,
}

impl LoanReminderTrigger {
    /// `None` means hold. A matching handoff consumes the source evidence once.
    pub fn ingest(&mut self, event: &Observation) -> Option<LoanReminderDecision> {
        if event.schema_version != 1 {
            *self = Self::default();
            return None;
        }
        if self.session_id != event.session_id {
            *self = Self::default();
            self.session_id.clone_from(&event.session_id);
        }
        if event.sequence <= self.last_sequence {
            self.clear_handoff();
            return None;
        }
        if self.last_sequence.checked_add(1) != Some(event.sequence) {
            self.clear_handoff();
            self.granted = false;
            self.app = None;
        }
        self.last_sequence = event.sequence;

        match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.clear_handoff();
            }
            Change::AppActivated { app } => {
                if self.bundle_id() != Some(TEXTEDIT) || app.bundle_id.as_deref() != Some(REMINDERS)
                {
                    self.clear_handoff();
                }
                self.app = Some(app.clone());
            }
            Change::AccessibilityUnavailable { app, .. } if self.app.as_ref() == Some(app) => {
                self.clear_handoff();
            }
            Change::WindowFocused { app, title }
                if self.granted
                    && self.app.as_ref() == Some(app)
                    && self.bundle_id() == Some(TEXTEDIT) =>
            {
                self.clear_handoff();
                let id = title.as_deref()?.strip_prefix("Loan ")?;
                if id.len() == 3 && id.bytes().all(|byte| byte.is_ascii_digit()) {
                    self.loan = Some(LoanWindow {
                        id: id.into(),
                        event_id: event.event_id.clone(),
                    });
                }
            }
            Change::ElementFocused { app, element }
                if self.granted && self.app.as_ref() == Some(app) =>
            {
                match self.bundle_id() {
                    Some(TEXTEDIT) => {
                        self.draft = None;
                        let element = element.as_ref()?;
                        if self.loan.is_some()
                            && element.role.as_deref() == Some("AXTextArea")
                            && element.value.as_deref().map(str::trim)
                                == Some("Return the demo projector on 12 June.")
                        {
                            self.draft = Some(LoanDraft {
                                body_event_id: event.event_id.clone(),
                                observed_at_ms: event.observed_at_ms,
                            });
                        }
                    }
                    Some(REMINDERS) => {
                        let age = event
                            .observed_at_ms
                            .checked_sub(self.draft.as_ref()?.observed_at_ms);
                        if !age.is_some_and(|age| age <= HANDOFF_MS) {
                            self.clear_handoff();
                            return None;
                        }
                        let element = element.as_ref()?;
                        if element.role.as_deref() != Some("AXTextField")
                            || element.label.as_deref() != Some("New Reminder")
                            || element.value.as_deref() != Some("")
                        {
                            return None;
                        }
                        let loan = self.loan.take()?;
                        let draft = self.draft.take()?;
                        return Some(LoanReminderDecision {
                            loan_id: loan.id,
                            proposed_title: "Return the demo projector".into(),
                            evidence_event_ids: [
                                loan.event_id,
                                draft.body_event_id,
                                event.event_id.clone(),
                            ],
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }

    fn bundle_id(&self) -> Option<&str> {
        self.app.as_ref()?.bundle_id.as_deref()
    }

    fn clear_handoff(&mut self) {
        self.loan = None;
        self.draft = None;
    }
}
