mod view;

use carry_agent::{
    Draft, OfferExit, Receipt, Trace, openai,
    text::{Form, Slot},
};
use carry_desktop::{
    browser::{Browser, BrowserField},
    native::{Accessibility, Input, Window},
};
use rune::{
    App, AppHandle, AppSpec, CloseResponse, DisplayTarget, Key, KeyEvent, OverlayPlacement,
    QuitResponse, TextEdit, Tx, WindowOptions,
};
use std::{error::Error, time::Duration};

const SIZE: (f32, f32) = (424., 292.);
const EXAMPLE: &str = "The proofs look great. Let’s print the first 20 copies on Friday.";
const CHANGED: &str = "I couldn’t confirm an empty field. Check the target and try again.";

enum Surface {
    Example(String),
    Native(Box<Accessibility>),
    Web(BrowserField),
}

impl Form for Surface {
    type Error = Box<dyn Error>;

    fn slots(&mut self) -> Result<Vec<Slot>, Self::Error> {
        match self {
            Self::Example(value) => Ok(vec![Slot {
                label: "Reply".into(),
                value: value.clone(),
                secure: false,
            }]),
            Self::Native(form) => form.slots(),
            Self::Web(field) => field.slots(),
        }
    }

    fn write(&mut self, label: &str, value: &str) -> Result<(), Self::Error> {
        match self {
            Self::Example(slot) => {
                *slot = value.to_owned();
                Ok(())
            }
            Self::Native(form) => form.write(label, value),
            Self::Web(field) => field.write(label, value),
        }
    }
}

struct Review {
    draft: Draft<Surface>,
    title: String,
}

enum Stage {
    Compose,
    Windows(Vec<Window>),
    Fields(Window, Vec<Input>),
    Web(Vec<BrowserField>),
    Loading(&'static str),
    Review(Box<Review>),
    Applying,
    Finished(Receipt),
    Problem(&'static str),
}

struct State {
    ui: AppHandle<Self>,
    editor: TextEdit,
    stage: Stage,
    generation: u64,
    example: bool,
    headless: bool,
    ai: bool,
    browser: Option<Browser>,
}

impl State {
    fn transition(&mut self, next: Stage) {
        self.generation += 1;
        if let Stage::Review(review) = std::mem::replace(&mut self.stage, next) {
            review.draft.end(OfferExit::Dismissed);
        }
    }

    fn job(&mut self, stage: Stage, task: impl FnOnce() -> Stage + Send + 'static) {
        self.transition(stage);
        if self.example {
            self.stage = task();
            return;
        }
        let ui = self.ui.clone();
        let generation = self.generation;
        std::thread::spawn(move || {
            let result = task();
            ui.update(move |state, _| {
                if generation == state.generation {
                    state.stage = result;
                }
            });
        });
    }

    fn choose(&mut self, _: &mut Tx) {
        if !matches!(self.stage, Stage::Compose) || self.editor.text.trim().is_empty() {
            return;
        }
        if self.headless {
            self.transition(Stage::Problem("Use the example to try a draft offline."));
            return;
        }
        if let Some(browser) = self.browser.clone() {
            self.job(Stage::Loading("Reading the active tab…"), move || match browser.fields() {
                Ok(fields) if !fields.is_empty() => Stage::Web(fields),
                Ok(_) => Stage::Problem("No visible, empty text fields with unique labels on this page."),
                Err(_) => Stage::Problem("Check that Agent Browser is running in the named session on a secure page."),
            });
            return;
        }
        self.job(
            Stage::Loading("Finding windows…"),
            || match Window::list() {
                Ok(windows) if !windows.is_empty() => Stage::Windows(windows),
                _ => Stage::Problem(
                    "Open a window with an empty text field and check accessibility access.",
                ),
            },
        );
    }

    fn window(&mut self, index: usize) {
        let Stage::Windows(windows) = &self.stage else {
            return;
        };
        let Some(window) = windows.get(index).cloned() else {
            return;
        };
        if windows
            .iter()
            .filter(|w| w.app() == window.app() && w.title() == window.title())
            .count()
            > 1
        {
            self.transition(Stage::Problem(
                "Two windows have the same name. Close one or rename it.",
            ));
            return;
        }
        self.job(
            Stage::Loading("Reading this window…"),
            move || match window.fields() {
                Ok(fields) if !fields.is_empty() => Stage::Fields(window, fields),
                _ => Stage::Problem("No unique, editable fields found in this window."),
            },
        );
    }

    fn field(&mut self, index: usize) {
        if let Stage::Web(fields) = &mut self.stage {
            if index >= fields.len() {
                return;
            }
            let field = fields.swap_remove(index);
            let app = field.origin().into();
            let title = field.title().into();
            let label = field.label().into();
            self.prepare(
                Surface::Web(field),
                app,
                title,
                label,
                self.editor.text.clone(),
            );
            return;
        }
        let Stage::Fields(window, fields) = &self.stage else {
            return;
        };
        let Some(input) = fields.get(index) else {
            return;
        };
        self.prepare(
            Surface::Native(Box::new(Accessibility::selected(
                window.clone(),
                input.clone(),
            ))),
            window.app().into(),
            window.title().into(),
            input.label().into(),
            self.editor.text.clone(),
        );
    }

    fn example(&mut self, _: &mut Tx) {
        if !matches!(self.stage, Stage::Compose) {
            return;
        }
        self.example = true;
        self.prepare(
            Surface::Example(String::new()),
            "Practice".into(),
            "Print proofs".into(),
            "Reply".into(),
            EXAMPLE.into(),
        );
    }

    fn prepare(
        &mut self,
        form: Surface,
        app: String,
        title: String,
        label: String,
        request: String,
    ) {
        let ai = self.ai && !self.example;
        self.job(
            Stage::Loading(if ai {
                "Drafting a reply…"
            } else {
                "Checking the field…"
            }),
            move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return Stage::Problem("Couldn’t start a draft.");
                };
                runtime.block_on(async move {
                    let model = if ai {
                        let Ok(model) = openai() else {
                            return Stage::Problem("Check your model settings and try again.");
                        };
                        Some(model)
                    } else {
                        None
                    };
                    let draft = Trace::draft(
                        form,
                        &app,
                        &label,
                        &request,
                        model.as_ref().map(|(client, name)| (client, name.as_str())),
                    );
                    match tokio::time::timeout(Duration::from_secs(12), draft).await {
                        Ok((Ok(Some(draft)), _)) => {
                            Stage::Review(Box::new(Review { draft, title }))
                        }
                        Ok((Ok(None), trace)) if !ai || trace.superseded() => {
                            Stage::Problem(CHANGED)
                        }
                        Ok((Ok(None), _)) => Stage::Problem(
                            "No draft available. Check the field or add detail to your request.",
                        ),
                        Ok((Err(_), _)) => Stage::Problem("The model couldn’t return a draft."),
                        Err(_) => Stage::Problem("Drafting took too long. Nothing was written."),
                    }
                })
            },
        );
    }

    fn insert(&mut self, _: &mut Tx) {
        if !matches!(self.stage, Stage::Review(_)) {
            return;
        }
        if let Stage::Review(review) = std::mem::replace(&mut self.stage, Stage::Applying) {
            self.job(Stage::Applying, move || {
                Stage::Finished(review.draft.accept().receipt())
            });
        }
    }

    fn back(&mut self, _: &mut Tx) {
        if matches!(self.stage, Stage::Applying) {
            return;
        }
        if matches!(&self.stage, Stage::Finished(receipt) if receipt.verified) && !self.example {
            self.editor = TextEdit::new("");
        }
        self.example = false;
        self.transition(Stage::Compose);
    }

    fn close(&mut self, tx: &mut Tx) {
        if !matches!(self.stage, Stage::Applying) {
            self.back(tx);
            tx.close_window();
        }
    }

    fn key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if event.mods != Default::default() {
            return false;
        }
        match event.key {
            Key::Escape if matches!(self.stage, Stage::Compose) => self.close(tx),
            Key::Escape => self.back(tx),
            Key::Tab if matches!(self.stage, Stage::Review(_)) => self.insert(tx),
            _ => return false,
        }
        true
    }
}

pub(super) fn run(mut args: impl Iterator<Item = String>) -> Result<(), Box<dyn Error>> {
    let mut ai = false;
    let mut browser = None;
    let mut flags = Vec::new();
    let mut headless = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--ai" if !ai => ai = true,
            "--browser" if browser.is_none() => {
                let name = args.next().ok_or("Missing Agent Browser session name")?;
                browser = Some(Browser::new("agent-browser", &name)?);
            }
            "--tree" | "--snap" | "--scale" | "--script" | "--at" => {
                headless |= matches!(arg.as_str(), "--tree" | "--snap");
                let value = args
                    .next()
                    .filter(|arg| !arg.starts_with('-'))
                    .ok_or("Missing flag value")?;
                flags.extend([arg, value]);
            }
            "--settle" => flags.push(arg),
            _ => {
                return Err("Invalid arguments. Run carry-desktop --help for usage.".into());
            }
        }
    }
    if !headless && !flags.is_empty() {
        return Err("Headless options require --tree or --snap".into());
    }
    #[cfg(target_os = "macos")]
    if !headless && browser.is_none() {
        objc2::rc::autoreleasepool(|_| agent_desktop_macos::ensure_cocoa_multithreaded())?;
    }
    let app = App::new(AppSpec {
        min_size: Some(SIZE),
        ..AppSpec::without_init("Carry", SIZE, view::companion)
    })
    .on_key_capture(State::key)
    .window_options(
        WindowOptions::default()
            .borderless(true)
            .transparent(true)
            .always_on_top(true)
            .resizable(false)
            .inspect_deny_input(true),
    )
    .on_close_request(|state, tx| {
        if matches!(state.stage, Stage::Applying) {
            return CloseResponse::Defer;
        }
        state.back(tx);
        CloseResponse::Close
    })
    .on_quit_request(|state, tx| {
        if matches!(state.stage, Stage::Applying) {
            return QuitResponse::Defer;
        }
        state.back(tx);
        QuitResponse::Quit
    });
    let ui = app.handle();
    if !headless {
        ui.place(
            DisplayTarget::UnderPointer,
            OverlayPlacement::AtPointer { offset: (16., 18.) },
        );
    }
    let mut editor = TextEdit::new("");
    editor.focused = true;
    app.with_state(State {
        ui,
        editor,
        stage: Stage::Compose,
        generation: 0,
        example: false,
        headless,
        ai,
        browser,
    })
    .args(flags)
    .run();
    Ok(())
}
