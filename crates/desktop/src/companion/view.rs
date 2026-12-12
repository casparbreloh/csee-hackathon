use super::{Stage, State};
use carry_agent::text::fields;
use rune::{Color, Cx, El, ScrollSpec, TextStyle, Tx, col, el, row, spacer, text, text_input};

fn ink() -> Color {
    Color::srgb(0x231e35)
}
fn muted() -> Color {
    Color::srgb(0x68637a)
}
fn violet() -> Color {
    Color::srgb(0x6144d9)
}
fn lilac() -> Color {
    Color::srgb(0xf0edff)
}
fn line() -> Color {
    Color::srgb(0xe4e1ed)
}

fn copy(value: &str, size: f32, weight: f32, color: Color) -> El {
    text(value.to_owned())
        .font(TextStyle::new(size, weight).lh(size + 6.))
        .color(color)
}

fn button(
    key: &'static str,
    title: &'static str,
    primary: bool,
    press: fn(&mut State, &mut Tx),
) -> El {
    row()
        .key(key)
        .role("button")
        .label(title)
        .focusable(true)
        .center()
        .h(37.)
        .px(15.)
        .radius(12.)
        .fill(if primary {
            violet()
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if primary {
            Color::srgb(0x5234c7)
        } else {
            lilac()
        })
        .press_fill(if primary {
            Color::srgb(0x4227b0)
        } else {
            line()
        })
        .child(copy(
            title,
            13.,
            600.,
            if primary { Color::WHITE } else { ink() },
        ))
        .on_press(press)
}

fn header(s: &State) -> El {
    let eye = || el().size(3.2, 8.).radius(2.).fill(Color::WHITE);
    let mark = row()
        .size(30., 28.)
        .fill(violet())
        .radius(11.)
        .center()
        .gap(4.)
        .child(eye())
        .child(eye())
        .child(
            el().absolute(3., 20.)
                .size(8., 10.)
                .radius(3.)
                .fill(violet()),
        );
    let mode = if s.example {
        "Practice"
    } else if s.ai {
        "AI draft"
    } else {
        "Local"
    };
    row()
        .w_full()
        .h(36.)
        .gap(10.)
        .center_y()
        .child(
            row()
                .window_drag()
                .center_y()
                .grow(1.)
                .gap(10.)
                .child(mark)
                .child(copy("Carry", 17., 700., ink()))
                .child(
                    row()
                        .px(9.)
                        .h(23.)
                        .center()
                        .radius(12.)
                        .fill(lilac())
                        .child(copy(mode, 11., 600., violet())),
                ),
        )
        .child(
            row()
                .key("close")
                .role("button")
                .label("Close")
                .focusable(true)
                .size(28., 28.)
                .center()
                .radius(14.)
                .hover_fill(lilac())
                .child(copy("×", 20., 450., muted()))
                .on_press(State::close),
        )
}

fn compose(s: &State) -> El {
    let (heading, hint, privacy) = if s.ai {
        (
            "What should I draft?",
            "Ask Mira to confirm the new print date",
            "Only your request goes to the model.",
        )
    } else {
        (
            "What would you like to write?",
            "Type or paste text to fill an empty field…",
            "You’ll review the text before anything changes.",
        )
    };
    let editor = text_input(&s.editor, TextStyle::new(14., 450.).lh(21.))
        .key("goal")
        .label(heading)
        .color(ink())
        .w_full()
        .h(60.)
        .placeholder(hint, muted())
        .on_edit(|s: &mut State| &mut s.editor)
        .on_submit(State::choose);
    col()
        .key("compose")
        .w_full()
        .grow(1.)
        .gap(10.)
        .child(copy(heading, 20., 620., ink()))
        .child(
            col()
                .w_full()
                .h(82.)
                .px(14.)
                .py(10.)
                .radius(14.)
                .fill(Color::WHITE)
                .border(1., if s.editor.focused { violet() } else { line() })
                .child(editor),
        )
        .child(copy(privacy, 12., 440., muted()))
        .child(spacer())
        .child(
            row()
                .w_full()
                .center_y()
                .child(button("example", "Try an example", false, State::example))
                .child(spacer())
                .child(button(
                    "choose",
                    if s.browser.is_some() {
                        "Choose a web field"
                    } else {
                        "Choose a window"
                    },
                    true,
                    State::choose,
                )),
        )
}

fn choice(index: usize, title: &str, detail: &str, select: fn(&mut State, usize)) -> El {
    let mut entry = col()
        .key(format!("choice-{index}"))
        .role("button")
        .focusable(true)
        .label(format!("{title} {detail}"))
        .w_full()
        .px(12.)
        .py(8.)
        .radius(10.)
        .fill(Color::WHITE)
        .hover_fill(lilac())
        .child(copy(title, 14., 580., ink()).w_full().wrap_anywhere());
    if !detail.is_empty() {
        entry = entry.child(copy(detail, 12., 440., muted()).w_full().wrap_anywhere());
    }
    entry.on_press(move |s: &mut State| select(s, index))
}

fn content(title: &str, list: impl IntoIterator<Item = El>, action: El) -> El {
    let mut body = col()
        .key("details")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .gap(5.);
    for entry in list {
        body = body.child(entry);
    }
    col()
        .key("page")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(10.)
        .child(copy(title, 18., 620., ink()).w_full().wrap_anywhere())
        .child(body)
        .child(action)
}

fn body(s: &State) -> El {
    let back = || button("back", "Back", false, State::back);
    match &s.stage {
        Stage::Compose => compose(s),
        Stage::Windows(windows) => content(
            "Choose a window",
            windows
                .iter()
                .enumerate()
                .map(|(i, w)| choice(i, w.app(), w.title(), State::window)),
            back(),
        ),
        Stage::Fields(window, fields) => content(
            "Choose an empty field",
            fields
                .iter()
                .enumerate()
                .map(|(i, f)| choice(i, f.label(), window.app(), State::field)),
            back(),
        ),
        Stage::Web(fields) => content(
            "Choose a web field",
            fields
                .iter()
                .enumerate()
                .map(|(i, f)| choice(i, f.label(), f.origin(), State::field)),
            back(),
        ),
        Stage::Review(review) => {
            let change = review.draft.change();
            let field = &fields(change)[0];
            let mut destination = change.app.clone();
            if !review.title.is_empty() {
                destination.push_str("  /  ");
                destination.push_str(&review.title);
            }
            destination.push_str("  /  ");
            destination.push_str(&field.label);
            content(
                if field.guessed {
                    "Review the AI draft"
                } else {
                    "Review before inserting"
                },
                [
                    copy(&destination, 12., 550., violet())
                        .w_full()
                        .wrap_anywhere(),
                    col()
                        .w_full()
                        .px(13.)
                        .py(11.)
                        .radius(12.)
                        .border(1., line())
                        .fill(Color::WHITE)
                        .child(
                            copy(&field.value, 15., 450., ink())
                                .w_full()
                                .wrap_anywhere(),
                        ),
                ],
                row()
                    .w_full()
                    .center_y()
                    .gap(10.)
                    .child(button("dismiss", "Dismiss", false, State::back))
                    .child(spacer())
                    .child(copy("Tab", 12., 500., muted()))
                    .child(button("insert", "Insert text", true, State::insert)),
            )
        }
        Stage::Loading(message) => {
            content(message, [], button("cancel", "Cancel", false, State::back))
        }
        Stage::Applying => content("Checking the result…", [], spacer()),
        Stage::Finished(receipt) => content(
            &receipt.title,
            receipt
                .lines
                .iter()
                .map(|line| copy(line, 14., 450., ink()).w_full().wrap_anywhere()),
            row()
                .w_full()
                .child(spacer())
                .child(button("done", "Done", true, State::back)),
        ),
        Stage::Problem(message) => content(
            "Couldn’t prepare a draft",
            [copy(message, 14., 450., muted()).w_full().wrap_anywhere()],
            back(),
        ),
    }
}

pub(super) fn companion(s: &State, _: &mut Cx<State>) -> El {
    col()
        .w_full()
        .h_full()
        .px(19.)
        .py(16.)
        .gap(16.)
        .radius(23.)
        .clip_rounded(23.)
        .border(1., line())
        .fill(Color::srgb(0xfaf9fe))
        .child(header(s))
        .child(body(s))
}
