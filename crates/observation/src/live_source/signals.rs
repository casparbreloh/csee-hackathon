use crate::{
    capture::{AppIdentity, Change, Observation, Selection},
    event_workflow::{EventStamp, NamedSignal, SignalFrame, SignalValue},
    purchase_trigger::RecordedCapture,
    request_profiles::{RequestApp, RequestProfiles},
};

pub(crate) const MAIL_REQUEST: &str = "mail.request_id";
pub(crate) const NUMBERS_REQUEST: &str = "numbers.request_id";
pub(crate) const FINDER_REQUEST: &str = "finder.request_id";

pub(crate) enum Focus {
    Kept,
    Lost,
    Activated(AppIdentity),
}

pub(crate) struct Extracted {
    pub frame: SignalFrame,
    pub focus: Focus,
    pub accepted: bool,
    pub discontinuity: bool,
}

pub(crate) struct ObservationSignals {
    profiles: RequestProfiles,
    session_id: String,
    sequence: u64,
    granted: bool,
    foreground: Option<AppIdentity>,
    finder_baseline: Option<Selection>,
}

impl ObservationSignals {
    pub fn new(profiles: RequestProfiles) -> Self {
        Self {
            profiles,
            session_id: String::new(),
            sequence: 0,
            granted: false,
            foreground: None,
            finder_baseline: None,
        }
    }

    pub fn restore(&mut self, recorded: RecordedCapture) {
        self.session_id = recorded.session_id;
        self.sequence = recorded.sequence;
        self.granted = recorded.granted;
        self.foreground = recorded.foreground;
        self.finder_baseline = recorded.finder_baseline;
    }

    pub fn produces(&self, app: &AppIdentity, signal: &str) -> bool {
        Self::signal_of(self.profiles.app(app)) == Some(signal)
    }

    pub fn captures(signal: &str) -> bool {
        [MAIL_REQUEST, NUMBERS_REQUEST, FINDER_REQUEST].contains(&signal)
    }

    fn signal_of(app: Option<RequestApp>) -> Option<&'static str> {
        match app? {
            RequestApp::Mail => Some(MAIL_REQUEST),
            RequestApp::Numbers => Some(NUMBERS_REQUEST),
            RequestApp::Finder => Some(FINDER_REQUEST),
        }
    }

    pub fn extract(&mut self, event: &Observation) -> Extracted {
        let mut extracted = Extracted {
            frame: SignalFrame {
                event: EventStamp::from(event),
                signals: vec![],
            },
            focus: Focus::Kept,
            accepted: false,
            discontinuity: false,
        };
        if event.schema_version != 1 {
            self.reset(String::new());
            extracted.discontinuity = true;
            return extracted;
        }
        let same_session = self.session_id == event.session_id;
        if same_session && event.sequence <= self.sequence {
            return extracted;
        }
        if !same_session || self.sequence + 1 != event.sequence {
            self.reset(event.session_id.clone());
            extracted.discontinuity = true;
        }
        extracted.accepted = true;
        self.sequence = event.sequence;
        let signal = match &event.change {
            Change::AccessibilityPermission { granted } => {
                self.granted = *granted;
                self.finder_baseline = None;
                extracted.focus = Focus::Lost;
                None
            }
            Change::AppActivated { app } => {
                self.foreground = Some(app.clone());
                self.finder_baseline = None;
                extracted.focus = Focus::Activated(app.clone());
                None
            }
            Change::AccessibilityUnavailable { app, .. } if self.is_foreground(app) => {
                self.finder_baseline = None;
                extracted.focus = Focus::Lost;
                None
            }
            Change::WindowFocused { app, title } if self.observes(app) => {
                match self.profiles.app(app) {
                    Some(RequestApp::Mail) => Some((
                        app,
                        MAIL_REQUEST,
                        title
                            .as_deref()
                            .and_then(|title| self.profiles.mail_id(title))
                            .map(|id| SignalValue::Text(id.into())),
                    )),
                    _ => None,
                }
            }
            Change::SelectionChanged {
                app,
                window_title,
                selection,
            } if self.observes(app) => match self.profiles.app(app) {
                Some(RequestApp::Numbers) => Some((
                    app,
                    NUMBERS_REQUEST,
                    window_title
                        .as_deref()
                        .filter(|title| self.profiles.numbers_window(title))
                        .and_then(|_| self.profiles.numbers_id(selection))
                        .map(|id| SignalValue::Text(id.into())),
                )),
                Some(RequestApp::Finder) => self
                    .finder_selection(window_title.as_deref(), selection)
                    .map(|value| (app, FINDER_REQUEST, value)),
                _ => None,
            },
            _ => None,
        };
        if let Some((app, name, value)) = signal {
            extracted.frame.signals.push(NamedSignal {
                name: name.into(),
                value,
                source_app: app.clone(),
                observation_id: event.event_id.clone(),
                observed_at_ms: event.observed_at_ms,
            });
        }
        extracted
    }

    fn finder_selection(
        &mut self,
        title: Option<&str>,
        selection: &Selection,
    ) -> Option<Option<SignalValue>> {
        if !title.is_some_and(|title| self.profiles.finder_window(title))
            || *selection == Selection::Unknown
        {
            self.finder_baseline = None;
            return None;
        }
        let previous = self.finder_baseline.replace(selection.clone())?;
        let Selection::Selected(filename) = selection else {
            return None;
        };
        (previous != *selection).then(|| {
            self.profiles
                .finder_id(filename)
                .map(|id| SignalValue::Text(id.into()))
        })
    }

    fn is_foreground(&self, app: &AppIdentity) -> bool {
        self.foreground.as_ref() == Some(app)
    }

    fn observes(&self, app: &AppIdentity) -> bool {
        self.granted && self.is_foreground(app)
    }

    fn reset(&mut self, session_id: String) {
        self.session_id = session_id;
        self.sequence = 0;
        self.granted = false;
        self.foreground = None;
        self.finder_baseline = None;
    }
}
