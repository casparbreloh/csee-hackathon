use super::{
    super::{
        Result,
        island::Shared,
        talk::{self, Engine, Offline},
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
    island::{Miss, View, ask, language},
    shell::Wake,
    talk::{
        KEY_SETTING, Key, MODEL_SETTING, Shortcut, TalkKey, Transcript, form::FocusedField, listen,
        listen_shortcut, wants_model,
    },
};
use objc2::MainThreadMarker;
use objc2_foundation::{NSString, NSUserDefaults};
use std::{
    env,
    task::Poll,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const LONGEST: Duration = Duration::from_secs(15);

pub(super) struct Talking {
    key: TalkKey,
    hears: bool,
    offline: bool,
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

pub(super) fn key() -> TalkKey {
    let stored = NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str(KEY_SETTING))
        .map(|value| value.to_string());
    TalkKey::setting(stored.as_deref())
}

fn heard_key(key: TalkKey) -> bool {
    match talk::watch(key, super::island_woke) {
        Ok(()) => true,
        Err(error) => {
            println!("Talk: {error}");
            false
        }
    }
}

impl Talking {
    pub(super) fn open(front: Shared) -> Result<Self> {
        let key = key();
        let hears = heard_key(key);
        front.borrow_mut().island.hear_key(hears, key.label());
        let speech = Engine::new();
        let model = if wants_model(env::var(MODEL_SETTING).ok().as_deref()) {
            match openai() {
                Ok((client, name)) => {
                    println!("Talk model: {name}");
                    Some((client, name))
                }
                Err(_) => {
                    println!("Talk model: none, no key configured, grammar only");
                    None
                }
            }
        } else {
            println!("Talk model: none, {MODEL_SETTING}=0, grammar only");
            None
        };
        println!(
            "Talk: tap {} for the island, hold it to ask, hold Tab to correct · {}",
            key.label(),
            speech.name()
        );
        Ok(Self {
            key,
            hears,
            offline: false,
            speech,
            model,
            session: format!("talk-{}", std::process::id()),
            heard: None,
            front,
        })
    }

    pub(super) fn model_name(&self) -> &str {
        self.model
            .as_ref()
            .map_or("none", |(_, name)| name.as_str())
    }

    pub(super) fn client(&self) -> Option<(OpenAI, String)> {
        self.model.clone()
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
        loop {
            match talk::poll() {
                Poll::Pending => tick(0.01),
                Poll::Ready(key) => return key,
            }
        }
    }

    pub(super) fn listen(
        &mut self,
        mtm: MainThreadMarker,
    ) -> Option<(String, Option<FocusedField>)> {
        let began = Instant::now();
        {
            let mut front = self.front.borrow_mut();
            front.island.listen();
            front.show(mtm);
        }
        wake::mark("talk · listening");
        let front = self.front.clone();
        let heard = listen_shortcut(&mut self.speech, || {
            tick(0.02);
            front.borrow().panel.pulse();
            if began.elapsed() < LONGEST {
                talk::shortcut()
            } else {
                Shortcut::Idle
            }
        });
        wake::mark(format_args!(
            "talk · released after {:.0} ms",
            began.elapsed().as_secs_f64() * 1000.
        ));
        let mut front = self.front.borrow_mut();
        let text = match heard {
            Ok(None) => {
                front.island.dismissed();
                None
            }
            Ok(Some(Transcript::Heard(text))) => {
                wake::mark("talk · transcribed");
                println!("Heard: {text}");
                front.island.partial(&text);
                front.show(mtm);
                tick(0.15);
                front.island.heard(&text);
                Some(text)
            }
            Ok(Some(Transcript::Silence)) => {
                println!("Talk: nothing heard");
                front.island.miss(Miss::Silence, now_ms());
                None
            }
            Err(error) => {
                println!("Talk: {error}");
                let miss = match error.downcast_ref::<Offline>() {
                    Some(Offline(locale)) if !self.offline => {
                        self.offline = true;
                        Miss::Offline(language(locale))
                    }
                    _ => Miss::Failed(error.to_string()),
                };
                front.island.miss(miss, now_ms());
                None
            }
        };
        front.show(mtm);
        if text.is_some() {
            self.heard = Some(Instant::now());
        }
        text.map(|text| (text, self.speech.take_field()))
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
            self.miss(Miss::Unknown(text.trim().to_owned()), mtm);
        }
        asked
    }

    pub(super) fn question(&mut self, coordinator: &mut Coordinator, text: &str) -> bool {
        println!("Talk: question without a selection");
        let asked = coordinator.question(text, &self.session, now_ms());
        if asked {
            self.heard.get_or_insert_with(Instant::now);
            wake::post(Wake::Talk);
        }
        asked
    }

    pub(super) fn miss(&mut self, miss: Miss, mtm: MainThreadMarker) {
        self.heard = None;
        println!("Talk: missed · {}", miss.word());
        let mut front = self.front.borrow_mut();
        front.island.miss(miss, now_ms());
        front.show(mtm);
    }

    pub(super) fn quiet_reply(&mut self, reply: Option<String>, mtm: MainThreadMarker) {
        let asked = match self.front.borrow().island.view() {
            View::Thinking { asked } => Some(asked.clone()),
            _ => None,
        };
        match (reply, asked) {
            (Some(reply), _) => {
                self.heard = None;
                println!("Talk: reply");
                let mut front = self.front.borrow_mut();
                front.island.reply(&reply, now_ms());
                front.show(mtm);
            }
            (None, Some(asked)) => self.miss(Miss::Unknown(asked), mtm),
            (None, None) => {}
        }
    }

    pub(super) fn retry(&mut self) {
        if self.hears || !heard_key(self.key) {
            return;
        }
        self.hears = true;
        println!("Talk: hears {}", self.key.label());
        self.front
            .borrow_mut()
            .island
            .hear_key(true, self.key.label());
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
