mod session;
mod sheet;

use carry_desktop::activity::{Feedback, Response};
use carry_observation::changes::NUMBERS_APPS;
use objc2_app_kit::NSWorkspace;

use super::{
    Result,
    text::{Caret, caret},
    ui::{self, Offer, Pick},
};
use carry_agent::{OfferExit, OpenAI, Trace, complete::after_pause, openai, receipt, text::Slot};
use core_graphics::{
    event::{
        CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions,
        CGEventTapPlacement, CGEventType, CallbackResult, EventField, KeyCode,
    },
    event_source::CGEventSourceStateID,
};
use objc2::{MainThreadMarker, rc::autoreleasepool};
use objc2_app_kit::NSEvent;
use session::{Prompt, Session};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{runtime::Builder, task::JoinSet};

const REFRESH: Duration = Duration::from_millis(150);

unsafe extern "C" {
    fn CGEventSourceCounterForEventType(state: CGEventSourceStateID, kind: CGEventType) -> u32;
}

fn count(kind: CGEventType) -> u32 {
    unsafe { CGEventSourceCounterForEventType(CGEventSourceStateID::CombinedSessionState, kind) }
}

#[derive(Clone, Copy, PartialEq)]
struct Motion {
    events: [u32; 8],
}

impl Motion {
    fn read() -> Option<Self> {
        use CGEventType::*;
        (NSEvent::pressedMouseButtons() == 0).then(|| Self {
            events: [
                LeftMouseDown,
                RightMouseDown,
                OtherMouseDown,
                LeftMouseDragged,
                RightMouseDragged,
                OtherMouseDragged,
                ScrollWheel,
                FlagsChanged,
            ]
            .map(count),
        })
    }
}

struct Watch<'a> {
    app: &'a str,
    client: Arc<OpenAI>,
    feedback: &'a RefCell<Feedback>,
    model: &'a str,
    runtime: &'a tokio::runtime::Runtime,
    mtm: MainThreadMarker,
}

fn probe(reason: &'static str) {
    if std::env::var_os("CARRY_ACTIVITY_TRACE").is_some() {
        println!("Activity probe {reason}");
    }
}

impl Watch<'_> {
    fn predict(
        &self,
        snap: &Caret,
        input: Prompt,
        motion: Motion,
        forwarded: &Cell<bool>,
    ) -> Option<(String, Vec<Slot>)> {
        let keys = count(CGEventType::KeyDown);
        let client = self.client.clone();
        let model = self.model.to_owned();
        let signals = self
            .feedback
            .borrow()
            .signals((self.app, snap.label(), &[]));
        let mut pending = JoinSet::new();
        pending.spawn_on(
            async move {
                let suffix =
                    after_pause(&client, &model, &input.current, &input.examples, signals).await?;
                Some((suffix, input.examples))
            },
            self.runtime.handle(),
        );
        let mut refresh = Instant::now() + REFRESH;
        loop {
            ui::tick(0.03);
            if forwarded.get()
                || Motion::read() != Some(motion)
                || count(CGEventType::KeyDown) != keys
                || !ui::frontmost(self.app)
            {
                return None;
            }
            if let Some(result) = pending.try_join_next() {
                return result.ok().flatten();
            }
            if Instant::now() >= refresh {
                if !snap.current() {
                    return None;
                }
                refresh = Instant::now() + REFRESH;
            }
        }
    }

    fn offer(
        &self,
        snap: &Caret,
        input: Prompt,
        motion: Motion,
        forwarded: &Cell<bool>,
        reset: impl FnOnce(),
    ) -> Result<()> {
        let scope = (self.app, snap.label(), &[] as &[String]);
        let before = count(CGEventType::KeyDown);
        let started = Instant::now();
        probe("eligible");
        let Some((suffix, examples)) = self.predict(snap, input, motion, forwarded) else {
            probe("silent or superseded");
            return Ok(());
        };
        let Some(change) = session::change(self.app, snap, &suffix, &examples) else {
            return Ok(());
        };
        let Some(mut adapter) = snap.adapter(&change) else {
            probe("suffix refused");
            return Ok(());
        };
        let Some(ghost) = ui::suffix(&snap.ghost(), &suffix, snap.typeface(), self.mtm) else {
            probe("layout refused");
            return Ok(());
        };
        if forwarded.get()
            || !snap.current()
            || Motion::read() != Some(motion)
            || count(CGEventType::KeyDown) != before
        {
            return Ok(());
        }
        let Some(mut shown) = Offer::new(vec![ghost], 0, self.mtm) else {
            return Ok(());
        };
        println!(
            "Completion shown in {} ms after debounce",
            started.elapsed().as_millis()
        );
        let changes = std::slice::from_ref(&change);
        let (_trace, approval) = Trace::scenario(changes);
        let mut refresh = Instant::now() + REFRESH;
        let pick = shown.hold_while(self.app, false, self.mtm, || {
            if forwarded.get() || Motion::read() != Some(motion) {
                return Some(OfferExit::ContextChanged);
            }
            if Instant::now() >= refresh {
                refresh = Instant::now() + REFRESH;
                if !snap.current() {
                    return Some(OfferExit::ContextChanged);
                }
            }
            None
        });
        let pick = match pick {
            Ok(pick) => pick,
            Err(error) => {
                shown.close();
                approval.end(OfferExit::RefreshError);
                return Err(error);
            }
        };
        let keys = count(CGEventType::KeyDown);
        if pick != Pick::Primary
            || forwarded.get()
            || keys.wrapping_sub(before) > 1
            || Motion::read() != Some(motion)
        {
            shown.close();
            approval.end(match pick {
                Pick::Dismissed => {
                    self.feedback
                        .borrow_mut()
                        .record(scope, Response::Dismissed);
                    println!("Completion dismissed");
                    OfferExit::Dismissed
                }
                Pick::TimedOut => OfferExit::TimedOut,
                _ => OfferExit::ContextChanged,
            });
            return Ok(());
        }
        shown.close();
        reset();
        adapter
            .guard(move || Motion::read() == Some(motion) && count(CGEventType::KeyDown) == keys);
        let results = approval.accept_changes(&mut [(&change, &mut adapter)]);
        let result = receipt(changes, &results);
        if result.verified {
            self.feedback.borrow_mut().record(scope, Response::Verified);
            println!("Completion verified");
        } else {
            println!("Completion not verified");
        }
        Ok(())
    }

    fn watch(&self) -> Result<()> {
        let session = RefCell::new(Session::new());
        let forwarded = Cell::new(false);
        CGEventTap::with_enabled(
            CGEventTapLocation::Session,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::ListenOnly,
            vec![
                CGEventType::KeyDown,
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
                CGEventType::RightMouseDown,
                CGEventType::OtherMouseDown,
                CGEventType::ScrollWheel,
            ],
            |_, kind, event| {
                forwarded.set(true);
                let now = Instant::now();
                if let Ok(mut state) = session.try_borrow_mut() {
                    match kind {
                        CGEventType::KeyDown if ui::frontmost(self.app) => {
                            key(&mut state, event, now)
                        }
                        CGEventType::LeftMouseUp => state.focus(),
                        _ => state.reset(),
                    }
                }
                CallbackResult::Keep
            },
            || -> Result<()> {
                while autoreleasepool(|_| ui::frontmost(self.app)) {
                    autoreleasepool(|_| -> Result<()> {
                        ui::tick(0.03);
                        let now = Instant::now();
                        if !session.borrow_mut().take_read(now) {
                            return Ok(());
                        }
                        let Some(motion) = Motion::read() else {
                            session.borrow_mut().reset();
                            return Ok(());
                        };
                        let keys = count(CGEventType::KeyDown);
                        let mut hidden = None;
                        let snap = Caret::read(self.app, &mut hidden);
                        if snap.is_none() {
                            let recovery = session.borrow_mut().recover(now, hidden.is_some());
                            if recovery != session::Recovery::Stop {
                                if recovery == session::Recovery::Activate
                                    && let Some(process) = hidden
                                {
                                    probe("requesting editor");
                                    self.runtime.spawn_blocking(move || Caret::expose(process));
                                }
                                return Ok(());
                            }
                            probe("no eligible editor");
                        }
                        let input = session.borrow_mut().observe(now, snap.clone());
                        if let (Some(snap), Some(input)) = (snap, input)
                            && Motion::read() == Some(motion)
                            && count(CGEventType::KeyDown) == keys
                        {
                            forwarded.set(false);
                            self.offer(&snap, input, motion, &forwarded, || {
                                session.borrow_mut().reset()
                            })?;
                        }
                        Ok(())
                    })?;
                }
                Ok(())
            },
        )
        .map_err(|_| "Allow Accessibility for Carry to handle Tab")?
    }
}

fn key<E: caret::Editor>(session: &mut Session<E>, event: &CGEvent, now: Instant) {
    let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagSecondaryFn;
    let flags = event.get_flags();
    if flags.intersects(modifiers) || code == i64::from(KeyCode::ESCAPE) {
        session.reset();
    } else if [KeyCode::RETURN, KeyCode::ANSI_KEYPAD_ENTER, KeyCode::TAB]
        .into_iter()
        .any(|key| code == i64::from(key))
    {
        if flags.contains(CGEventFlags::CGEventFlagShift)
            || event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0
        {
            session.reset();
        } else {
            session.commit(now);
        }
    } else {
        session.edited(now);
    }
}

fn supports(app: &str) -> bool {
    NUMBERS_APPS.contains(&app)
        || (session::target(app) && !app.eq_ignore_ascii_case("com.microsoft.Excel"))
}

fn follow(
    scope: &str,
    client: Arc<OpenAI>,
    model: &str,
    runtime: &tokio::runtime::Runtime,
    mtm: MainThreadMarker,
) -> Result<()> {
    let mut sheets = sheet::Memory::default();
    let feedback = RefCell::new(Feedback::default());
    loop {
        let front = autoreleasepool(|_| {
            ui::tick(0.08);
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .and_then(|app| app.bundleIdentifier())
                .map(|id| id.to_string())
        });
        let Some(app) = front.filter(|a| (scope.is_empty() || scope == a) && supports(a)) else {
            continue;
        };
        let watch = Watch {
            app: &app,
            client: client.clone(),
            feedback: &feedback,
            model,
            runtime,
            mtm,
        };
        if NUMBERS_APPS.contains(&app.as_str()) {
            sheets.watch(&watch)?;
        } else {
            watch.watch()?;
        }
    }
}

pub(super) fn run(app: &str) -> Result<()> {
    if !app.is_empty() && !supports(app) {
        return Err("Supply an allowed application bundle ID for --activity".into());
    }
    if !unsafe { accessibility_sys::AXIsProcessTrusted() } {
        return Err(
            "Allow Accessibility for Carry to read the focused field and handle Tab".into(),
        );
    }
    let mtm = MainThreadMarker::new().ok_or("Completion needs the main thread")?;
    let (client, model) = openai()?;
    let runtime = Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let scope = if app.is_empty() {
        "the active app"
    } else {
        app
    };
    println!(
        "Luna completion enabled for {scope}. Tab applies a visible suggestion. Escape dismisses it."
    );
    let client = Arc::new(client);
    if model == "gpt-6-luna" && std::env::var_os("OPENAI_BASE_URL").is_none() {
        let pool = client.clone();
        runtime.spawn(async move {
            let _ = pool.verify().await;
        });
    }
    let result = follow(app, client, &model, &runtime, mtm);
    runtime.shutdown_background();
    result
}
