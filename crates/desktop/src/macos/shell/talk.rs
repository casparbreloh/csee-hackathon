use super::{
    super::{
        Result,
        talk::{self, Engine},
        ui::{Offer, tick},
    },
    wake,
};
use carry_agent::{
    Matcher, OpenAI,
    live::{Coordinator, Offered},
    openai,
    request::{Focus, Request},
};
use carry_desktop::{
    marker::{CURSOR, Placed},
    shell::Wake,
    talk::{KEY_SETTING, TalkKey, Transcript, listen},
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSEvent, NSScreen};
use objc2_foundation::{NSString, NSUserDefaults};
use std::{
    env,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LONGEST: Duration = Duration::from_secs(15);
const NUDGE: f64 = 14.;

pub(super) struct Talking {
    speech: Engine,
    model: Option<(OpenAI, String)>,
    session: String,
    heard: Option<(Offer, Instant)>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn woken() {
    wake::post(Wake::Talk);
}

fn near_pointer(mtm: MainThreadMarker) -> Offer {
    let point = NSEvent::mouseLocation();
    let height = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
    Offer::pointing(
        Placed {
            x: point.x + NUDGE,
            y: height - point.y + NUDGE,
            size: CURSOR,
        },
        mtm,
    )
}

impl Talking {
    pub(super) fn open() -> Result<Self> {
        let stored = NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str(KEY_SETTING))
            .map(|value| value.to_string());
        let key = TalkKey::setting(stored.as_deref());
        talk::watch(key, woken)?;
        let speech = Engine::new();
        let model = if env::var("CARRY_TALK_MODEL").is_ok_and(|value| value == "1") {
            let (client, name) = openai()?;
            println!("Talk model: {name}");
            Some((client, name))
        } else {
            println!("Talk model: none, grammar only");
            None
        };
        println!(
            "Talk: hold {} to ask, hold Tab to correct · {}",
            key.label(),
            speech.name()
        );
        Ok(Self {
            speech,
            model,
            session: format!("talk-{}", std::process::id()),
            heard: None,
        })
    }

    pub(super) fn model(&self) -> Option<Matcher<'_>> {
        self.model
            .as_ref()
            .map(|(client, model)| Matcher::Description {
                client,
                model,
                identity: &[],
            })
    }

    fn hear(
        &mut self,
        shown: &mut Offer,
        held: impl Fn() -> bool,
        mtm: MainThreadMarker,
    ) -> Option<String> {
        let began = Instant::now();
        shown.listening(mtm);
        wake::mark("talk · listening");
        let heard = listen(&mut self.speech, || {
            tick(0.02);
            held() && began.elapsed() < LONGEST
        });
        wake::mark(format_args!(
            "talk · released after {:.0} ms",
            began.elapsed().as_secs_f64() * 1000.
        ));
        match heard {
            Ok(Transcript::Heard(text)) => {
                wake::mark("talk · transcribed");
                println!("Heard: {text}");
                shown.heard(&text, mtm);
                Some(text)
            }
            Ok(Transcript::Silence) => {
                println!("Talk: nothing heard");
                None
            }
            Err(error) => {
                println!("Talk: {error}");
                None
            }
        }
    }

    pub(super) fn ask(&mut self, coordinator: &mut Coordinator) -> Result<bool> {
        if !talk::pressed() || !talk::talk_down() {
            return Ok(false);
        }
        let mtm = MainThreadMarker::new().ok_or("Talk runs on the main thread")?;
        let mut shown = near_pointer(mtm);
        let Some(transcript) = self.hear(&mut shown, talk::talk_down, mtm) else {
            shown.close();
            return Ok(false);
        };
        let released = Instant::now();
        let focus = wake::timed("talk · focus", talk::focus);
        let focus = match focus {
            Ok(Some(focus)) => focus,
            Ok(None) => {
                println!("Talk: nothing is selected");
                shown.close();
                return Ok(false);
            }
            Err(error) => {
                println!("Talk: {error}");
                shown.close();
                return Ok(false);
            }
        };
        println!("Talk: ask about {}", describe(&focus));
        let asked = coordinator.request(Request {
            transcript,
            focus,
            session_id: self.session.clone(),
            at_ms: now_ms(),
        });
        if asked {
            self.heard = Some((shown, released));
        } else {
            shown.close();
        }
        Ok(asked)
    }

    pub(super) fn correct(
        &mut self,
        shown: &mut Offer,
        offered: &Offered,
        coordinator: &mut Coordinator,
        mtm: MainThreadMarker,
    ) -> Option<Instant> {
        let ups = talk::tab_ups();
        let transcript = self.hear(shown, || talk::tab_ups() == ups, mtm)?;
        let released = Instant::now();
        self.heard = None;
        let asked = coordinator.request(Request {
            transcript,
            focus: Focus::Suggestion {
                changes: offered.changes().to_vec(),
            },
            session_id: self.session.clone(),
            at_ms: now_ms(),
        });
        asked.then(|| {
            println!("Talk: correct the suggestion");
            released
        })
    }

    pub(super) fn mark(&self, at: Instant) {
        wake::mark(format_args!(
            "talk · release → ghost · {:.0} ms",
            at.elapsed().as_secs_f64() * 1000.
        ));
    }

    pub(super) fn drawn(&mut self) {
        if let Some((shown, released)) = self.heard.take() {
            self.mark(released);
            shown.close();
        }
    }

    pub(super) fn quiet(&mut self) {
        if let Some((shown, _)) = self.heard.take() {
            shown.close();
        }
    }
}

fn describe(focus: &Focus) -> String {
    match focus {
        Focus::Table {
            app, rows, column, ..
        } => format!(
            "{app} · {} rows{}",
            rows.len(),
            column
                .as_ref()
                .map(|c| format!(" · {c}"))
                .unwrap_or_default()
        ),
        Focus::Form { app, labels, .. } => format!("{app} · {} fields", labels.len()),
        Focus::Suggestion { changes } => format!("the suggestion · {} changes", changes.len()),
    }
}
