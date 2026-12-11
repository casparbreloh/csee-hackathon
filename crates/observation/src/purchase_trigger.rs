use crate::capture::{AppIdentity, Change, Observation, Selection};

const REQUEST_WINDOW: &str = "Carry Observation Requests";
const INTAKE_WINDOW: &str = "Carry Observation Intake";
const HANDOFF_MS: u64 = 30_000;

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PurchaseDecision {
    pub request_id: String,
    pub filename: String,
    pub evidence_event_ids: [String; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PurchaseHoldReason {
    UnknownSelection,
    AlreadySelectedMatchingFile,
    IdMismatch,
    ExpiredRequest,
    StreamGap,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PurchaseHold {
    pub reason: PurchaseHoldReason,
    pub observation_event_id: String,
    pub evidence_event_ids: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PurchaseOutcome {
    Ignored,
    Triggered(PurchaseDecision),
    Held(PurchaseHold),
}

struct RequestSelection {
    id: String,
    event_id: String,
    at_ms: u64,
}

struct FinderSelection {
    selection: Selection,
    event_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum App {
    Numbers,
    Finder,
    Other,
}

fn app_kind(app: &AppIdentity) -> App {
    match app.bundle_id.as_deref() {
        Some("com.apple.Numbers" | "com.apple.iWork.Numbers") => App::Numbers,
        Some("com.apple.finder") => App::Finder,
        _ => App::Other,
    }
}

#[derive(Default)]
pub struct PurchaseTrigger {
    session_id: String,
    sequence: u64,
    last_event_id: String,
    granted: bool,
    app: Option<AppIdentity>,
    request: Option<RequestSelection>,
    finder_baseline: Option<FinderSelection>,
}

impl PurchaseTrigger {
    pub fn ingest(&mut self, event: &Observation) -> Option<PurchaseDecision> {
        self.observe(event, |_, _| {})
    }

    pub fn ingest_with_diagnostics(&mut self, event: &Observation) -> PurchaseOutcome {
        let mut outcome = PurchaseOutcome::Ignored;
        let decision = self.observe(event, |reason, evidence| {
            outcome = PurchaseOutcome::Held(PurchaseHold {
                reason,
                observation_event_id: event.event_id.clone(),
                evidence_event_ids: evidence.iter().map(|&id| id.to_owned()).collect(),
            });
        });
        decision.map_or(outcome, PurchaseOutcome::Triggered)
    }

    fn observe(
        &mut self,
        event: &Observation,
        mut hold: impl FnMut(PurchaseHoldReason, &[&str]),
    ) -> Option<PurchaseDecision> {
        use PurchaseHoldReason::*;

        if event.schema_version != 1 {
            *self = Self::default();
            return None;
        }
        if self.session_id != event.session_id {
            *self = Self::default();
            self.session_id.clone_from(&event.session_id);
        }
        if self.sequence.checked_add(1) != Some(event.sequence) {
            if self.sequence != 0 && self.last_event_id != event.event_id {
                hold(StreamGap, &[&self.last_event_id]);
            } else {
                hold(StreamGap, &[]);
            }
            self.reset_context();
            if event.sequence <= self.sequence {
                return None;
            }
        }
        self.sequence = event.sequence;
        self.last_event_id.clone_from(&event.event_id);

        match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.request = None;
                self.finder_baseline = None;
            }
            Change::AppActivated { app } => {
                if self.app.as_ref().map(app_kind) != Some(App::Numbers)
                    || app_kind(app) != App::Finder
                {
                    self.request = None;
                }
                self.finder_baseline = None;
                self.app = Some(app.clone());
            }
            Change::AccessibilityUnavailable { app, .. } if self.app.as_ref() == Some(app) => {
                self.request = None;
                self.finder_baseline = None;
            }
            Change::SelectionChanged {
                app,
                window_title,
                selection,
            } if self.granted && self.app.as_ref() == Some(app) => match app_kind(app) {
                App::Numbers => {
                    self.request = None;
                    let title = window_title.as_deref()?;
                    if title.strip_suffix(".csv").unwrap_or(title) != REQUEST_WINDOW {
                        return None;
                    }
                    if *selection == Selection::Unknown {
                        hold(UnknownSelection, &[]);
                    }
                    let Selection::Selected(id) = selection else {
                        return None;
                    };
                    if id.strip_prefix("P-").is_some_and(|digits| {
                        digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit())
                    }) {
                        self.request = Some(RequestSelection {
                            id: id.clone(),
                            event_id: event.event_id.clone(),
                            at_ms: event.observed_at_ms,
                        });
                    }
                }
                App::Finder => {
                    if window_title.as_deref() != Some(INTAKE_WINDOW) {
                        if self.finder_baseline.take().is_some() {
                            self.request = None;
                        }
                        return None;
                    }
                    let request = self.request.as_ref()?;
                    let Some(0..=HANDOFF_MS) = event.observed_at_ms.checked_sub(request.at_ms)
                    else {
                        hold(ExpiredRequest, &[&request.event_id]);
                        self.request = None;
                        return None;
                    };
                    if *selection == Selection::Unknown {
                        hold(UnknownSelection, &[&request.event_id]);
                        self.finder_baseline = None;
                        return None;
                    }
                    let previous = self.finder_baseline.replace(FinderSelection {
                        selection: selection.clone(),
                        event_id: event.event_id.clone(),
                    });
                    let Selection::Selected(filename) = selection else {
                        return None;
                    };
                    let matches_request =
                        filename.strip_suffix(".txt") == Some(request.id.as_str());
                    let Some(previous) = previous else {
                        if matches_request {
                            hold(AlreadySelectedMatchingFile, &[&request.event_id]);
                        }
                        return None;
                    };
                    let evidence = [request.event_id.as_str(), previous.event_id.as_str()];
                    if &previous.selection == selection {
                        if matches_request {
                            hold(AlreadySelectedMatchingFile, &evidence);
                        }
                        return None;
                    }
                    if !matches_request {
                        hold(IdMismatch, &evidence);
                        return None;
                    }
                    let request = self.request.take()?;
                    return Some(PurchaseDecision {
                        request_id: request.id,
                        filename: filename.clone(),
                        evidence_event_ids: [request.event_id, event.event_id.clone()],
                    });
                }
                App::Other => {}
            },
            _ => {}
        }
        None
    }

    fn reset_context(&mut self) {
        self.granted = false;
        self.app = None;
        self.request = None;
        self.finder_baseline = None;
    }
}
