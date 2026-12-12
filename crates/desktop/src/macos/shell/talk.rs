use super::{
    super::{
        Result,
        island::Shared,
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
    island::ask,
    shell::Wake,
    talk::{HOLD_MS, KEY_SETTING, Key, TalkKey, Transcript, listen},
};
use objc2::MainThreadMarker;
use objc2_foundation::{NSString, NSUserDefaults};
use std::{
    env,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LONGEST: Duration = Duration::from_secs(15);

pub(super) struct Talking {
    speech: Engine,
    model: Option<(OpenAI, String)>,
    session: String,
    heard: Option<Instant>,
    front: Shared,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn woken() {
    wake::post(Wake::Talk);
}

impl Talking {
    pub(super) fn open(front: Shared) -> Result<Self> {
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
            "Talk: tap {} for the island, hold it to ask, hold Tab to correct · {}",
            key.label(),
            speech.name()
        );
        Ok(Self {
            speech,
            model,
            session: format!("talk-{}", std::process::id()),
            heard: None,
            front,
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

    pub(super) fn press(&self) -> Option<Key> {
        if !talk::pressed() {
            return None;
        }
        let began = Instant::now();
        while talk::talk_down() && began.elapsed() < Duration::from_millis(HOLD_MS) {
            tick(0.01);
        }
        Some(if talk::talk_down() {
            Key::Hold
        } else {
            Key::Tap
        })
    }

    pub(super) fn listen(&mut self, mtm: MainThreadMarker) -> Option<String> {
        let began = Instant::now();
        {
            let mut front = self.front.borrow_mut();
            front.island.listen();
            front.show(mtm);
        }
        wake::mark("talk · listening");
        let front = self.front.clone();
        let heard = listen(&mut self.speech, || {
            tick(0.02);
            front.borrow().panel.pulse();
            talk::talk_down() && began.elapsed() < LONGEST
        });
        wake::mark(format_args!(
            "talk · released after {:.0} ms",
            began.elapsed().as_secs_f64() * 1000.
        ));
        let mut front = self.front.borrow_mut();
        let text = match heard {
            Ok(Transcript::Heard(text)) => {
                wake::mark("talk · transcribed");
                println!("Heard: {text}");
                front.island.partial(&text);
                front.show(mtm);
                tick(0.15);
                front.island.heard(&text);
                Some(text)
            }
            Ok(Transcript::Silence) => {
                println!("Talk: nothing heard");
                front.island.unclear(now_ms());
                None
            }
            Err(error) => {
                println!("Talk: {error}");
                front.island.unclear(now_ms());
                None
            }
        };
        front.show(mtm);
        if text.is_some() {
            self.heard = Some(Instant::now());
        }
        text
    }

    pub(super) fn request(
        &mut self,
        coordinator: &mut Coordinator,
        text: &str,
        focus: Focus,
        mtm: MainThreadMarker,
    ) -> bool {
        println!("Talk: ask about {}", describe(&focus));
        let asked = coordinator.request(ask(text, focus, &self.session, now_ms()));
        if asked {
            self.heard.get_or_insert_with(Instant::now);
            wake::post(Wake::Talk);
        } else {
            println!("Carry stays quiet");
            self.unclear(mtm);
        }
        asked
    }

    pub(super) fn unclear(&mut self, mtm: MainThreadMarker) {
        self.heard = None;
        let mut front = self.front.borrow_mut();
        front.island.unclear(now_ms());
        front.show(mtm);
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
        if let Some(released) = self.heard.take() {
            self.mark(released);
        }
    }

    pub(super) fn quiet(&mut self) {
        self.heard = None;
    }
}

pub(super) fn describe(focus: &Focus) -> String {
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
        Focus::Files { app, names, .. } => format!("{app} · {} files", names.len()),
        Focus::Suggestion { changes } => format!("the suggestion · {} changes", changes.len()),
    }
}
