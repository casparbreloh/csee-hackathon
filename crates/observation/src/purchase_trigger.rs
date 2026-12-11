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

struct RequestSelection {
    id: String,
    event_id: String,
    at_ms: u64,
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
    granted: bool,
    app: Option<AppIdentity>,
    request: Option<RequestSelection>,
    finder_baseline: Option<Selection>,
}

impl PurchaseTrigger {
    pub fn ingest(&mut self, event: &Observation) -> Option<PurchaseDecision> {
        if event.schema_version != 1 {
            *self = Self::default();
            return None;
        }
        if self.session_id != event.session_id {
            *self = Self::default();
            self.session_id.clone_from(&event.session_id);
        }
        if event.sequence <= self.sequence {
            self.reset_context();
            return None;
        }
        if self.sequence.checked_add(1) != Some(event.sequence) {
            self.reset_context();
        }
        self.sequence = event.sequence;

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
                    let Selection::Selected(id) = selection else {
                        return None;
                    };
                    if title.strip_suffix(".csv").unwrap_or(title) == REQUEST_WINDOW
                        && id.strip_prefix("P-").is_some_and(|digits| {
                            digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit())
                        })
                    {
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
                        self.request = None;
                        return None;
                    };
                    if *selection == Selection::Unknown {
                        self.finder_baseline = None;
                        return None;
                    }
                    let previous = self.finder_baseline.replace(selection.clone())?;
                    if &previous == selection {
                        return None;
                    }
                    let Selection::Selected(filename) = selection else {
                        return None;
                    };
                    if filename.strip_suffix(".txt") == Some(request.id.as_str()) {
                        let request = self.request.take()?;
                        return Some(PurchaseDecision {
                            request_id: request.id,
                            filename: filename.clone(),
                            evidence_event_ids: [request.event_id, event.event_id.clone()],
                        });
                    }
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
