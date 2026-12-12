use crate::{
    island::{Display, Hint, Island, Pane, Turn, View, job_options, waiting_line, working_line},
    marker::{Colour, Rect},
};

pub const TEXT: u32 = 0xf2f2f4;
pub const MUTED: u32 = 0x9a9ca4;
pub const SOFT: u32 = 0xb9bbc2;
pub const PILL: u32 = 0x1c1d21;
pub const BUBBLE: u32 = 0x1f2026;
pub const WARN: u32 = 0xe08a00;
pub const EAR: f64 = 15.;
pub const DOT: f64 = 8.;
pub const GLYPH: f64 = 14.;
pub const INSET: f64 = 10.;
pub const SIDE: f64 = 16.;
pub const WIDEST: f64 = 520.;
pub const NARROWEST: f64 = 320.;
pub const CHAT: (f64, f64) = (460., 300.);
pub const MORPH_MS: u64 = 320;
pub const TITLE: f64 = 19.;
pub const BODY: f64 = 16.;
pub const PILL_HEIGHT: f64 = 24.;
pub const PILL_GAP: f64 = 6.;
pub const TAB: f64 = 58.;
pub const SKIP: &str = "esc · skip";
const LINE: f64 = 26.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cutout {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub height: f64,
}

impl Cutout {
    pub fn of(display: &Display) -> Self {
        let frame = display.frame;
        let scale = if display.scale > 0. {
            display.scale
        } else {
            1.
        };
        match display.notch {
            Some((left, right)) if display.top_inset > 0. && right > left => Self {
                left: (left * scale).floor() / scale,
                right: (right * scale).ceil() / scale,
                top: frame.y,
                height: (display.top_inset * scale).ceil() / scale,
            },
            _ => {
                let centre = frame.x + frame.width / 2.;
                Self {
                    left: centre,
                    right: centre,
                    top: frame.y,
                    height: display.menu_bar,
                }
            }
        }
    }

    pub fn notched(&self) -> bool {
        self.right > self.left
    }

    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn centre(&self) -> f64 {
        (self.left + self.right) / 2.
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    Dot,
    Ring,
    Cursor,
    Wave,
    Dots,
    Check,
    Cross,
    Progress(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Glyph(Glyph),
    Words(String),
    Both(Glyph, String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Below {
    Nothing,
    Line {
        words: String,
        live: bool,
    },
    Answer {
        title: String,
        detail: Option<String>,
        tab: bool,
        settings: Option<Pane>,
    },
    Question {
        question: String,
        options: Vec<String>,
    },
    Chat {
        turns: Vec<Turn>,
        hint: Hint,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub left: Option<Mark>,
    pub right: Option<Mark>,
    pub below: Below,
}

pub fn accent(colour: Colour) -> u32 {
    match colour {
        Colour::Ink => MUTED,
        other => other.hex(),
    }
}

pub fn clock(ms: u64) -> String {
    let seconds = ms / 1_000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn count(line: &str) -> Option<String> {
    let words = line.split_whitespace().collect::<Vec<_>>();
    words.windows(2).find_map(|pair| {
        pair[0]
            .parse::<u32>()
            .ok()
            .map(|_| format!("{} {}", pair[0], pair[1].trim_end_matches([',', '.'])))
    })
}

fn split(line: &str) -> (String, Option<String>) {
    match line.split_once(" — ") {
        Some((title, detail)) => (title.trim().to_owned(), Some(detail.trim().to_owned())),
        None => (line.trim().to_owned(), None),
    }
}

fn progress(step: usize, of: usize) -> Mark {
    let (done, words) = match of {
        0 => (0., "…".to_owned()),
        of => (
            (step as f64 / of as f64).clamp(0., 1.),
            format!("{step}/{of}"),
        ),
    };
    Mark::Both(Glyph::Progress(done), words)
}

fn idle(island: &Island) -> Face {
    if island.hovering() {
        let words = match island.hint() {
            Hint::Talk(_) => "⌥ talk · tap to chat",
            Hint::Allow(_) => "tap to chat",
        };
        return Face {
            left: Some(Mark::Glyph(Glyph::Cursor)),
            right: Some(Mark::Words(words.into())),
            below: Below::Nothing,
        };
    }
    if let Some((step, of)) = island.progress() {
        return Face {
            left: Some(Mark::Words("VM".into())),
            right: Some(progress(step, of)),
            below: Below::Nothing,
        };
    }
    let glyph = if island.active() {
        Glyph::Dot
    } else {
        Glyph::Ring
    };
    Face {
        left: None,
        right: Some(Mark::Glyph(glyph)),
        below: Below::Nothing,
    }
}

pub fn face(island: &Island, listened_ms: u64) -> Face {
    let cursor = Some(Mark::Glyph(Glyph::Cursor));
    if island.chatting() {
        return Face {
            left: cursor,
            right: None,
            below: Below::Chat {
                turns: island
                    .history()
                    .turns()
                    .cloned()
                    .chain(matches!(island.view(), View::Thinking { .. }).then_some(Turn::Pending))
                    .collect(),
                hint: island.hint(),
            },
        };
    }
    let dropped = |below| Face {
        left: Some(Mark::Glyph(Glyph::Cursor)),
        right: None,
        below,
    };
    match island.view() {
        View::Compact => idle(island),
        View::Listening { partial } => Face {
            left: Some(Mark::Glyph(Glyph::Wave)),
            right: Some(Mark::Words(clock(listened_ms))),
            below: Below::Line {
                words: if partial.trim().is_empty() {
                    "Listening…".into()
                } else {
                    partial.clone()
                },
                live: !partial.trim().is_empty(),
            },
        },
        View::Thinking { .. } => Face {
            left: cursor,
            right: Some(Mark::Glyph(Glyph::Dots)),
            below: Below::Nothing,
        },
        View::Working { step, action } => Face {
            left: Some(Mark::Words(if *step == 0 {
                "VM".into()
            } else {
                format!("Step {step}")
            })),
            right: Some(progress(*step, island.progress().map_or(0, |(_, of)| of))),
            below: Below::Question {
                question: working_line(0, action),
                options: job_options(island.view()),
            },
        },
        View::Waiting { question } => dropped(Below::Question {
            question: waiting_line(question),
            options: job_options(island.view()),
        }),
        View::Answer { lines } => {
            let detail = lines.iter().skip(1).cloned().collect::<Vec<_>>();
            dropped(Below::Answer {
                title: lines.first().cloned().unwrap_or_default(),
                detail: (!detail.is_empty()).then(|| detail.join(" · ")),
                tab: true,
                settings: None,
            })
        }
        View::Question { question, options } => dropped(Below::Question {
            question: question.clone(),
            options: options.clone(),
        }),
        View::Replied(text) => {
            let (title, detail) = split(text);
            dropped(Below::Answer {
                title,
                detail,
                tab: false,
                settings: None,
            })
        }
        View::Missed(miss) => {
            let (title, detail) = split(&miss.line());
            dropped(Below::Answer {
                title,
                detail,
                tab: false,
                settings: miss.pane(),
            })
        }
        View::Done { line, verified } => Face {
            left: Some(Mark::Words(count(line).unwrap_or_else(|| {
                if *verified { "done" } else { "not done" }.into()
            }))),
            right: Some(Mark::Glyph(if *verified {
                Glyph::Check
            } else {
                Glyph::Cross
            })),
            below: Below::Nothing,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Ear,
    Title,
    Body,
    Small,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub frame: Rect,
    pub top: f64,
    pub ear: f64,
    pub camera: f64,
    pub below: f64,
    pub radius: f64,
}

impl Layout {
    pub fn centre(&self) -> f64 {
        self.frame.width / 2.
    }

    pub fn left_ear(&self) -> (f64, f64) {
        let edge = self.centre() - self.camera / 2.;
        (edge - self.ear, edge)
    }

    pub fn right_ear(&self) -> (f64, f64) {
        let edge = self.centre() + self.camera / 2.;
        (edge, edge + self.ear)
    }

    pub fn joined(&self) -> bool {
        self.camera <= 0.
    }
}

pub fn need(mark: &Mark, measure: &impl Fn(&str, Font) -> f64) -> f64 {
    match mark {
        Mark::Glyph(Glyph::Dot | Glyph::Ring) => EAR,
        Mark::Glyph(_) => GLYPH + 2. * INSET,
        Mark::Words(words) => measure(words, Font::Ear).ceil() + 2. * INSET,
        Mark::Both(_, words) => GLYPH + 6. + measure(words, Font::Ear).ceil() + 2. * INSET,
    }
}

pub fn rows(width: f64, room: f64, most: f64) -> f64 {
    (width / room).ceil().clamp(1., most)
}

pub fn pills(options: &[String], width: f64, measure: &impl Fn(&str, Font) -> f64) -> Vec<Rect> {
    let room = width - 2. * SIDE;
    let mut placed = Vec::new();
    let (mut x, mut y) = (0., 0.);
    let labels = options
        .iter()
        .enumerate()
        .map(|(at, option)| format!("{} {option}", at + 1))
        .chain([SKIP.to_owned()]);
    for label in labels {
        let wide = (measure(&label, Font::Small).ceil() + 20.).min(room);
        if x > 0. && x + wide > room {
            x = 0.;
            y += PILL_HEIGHT + PILL_GAP;
        }
        placed.push(Rect {
            x: SIDE + x,
            y,
            width: wide,
            height: PILL_HEIGHT,
        });
        x += wide + PILL_GAP;
    }
    placed
}

fn below(face: &Face, top: f64, measure: &impl Fn(&str, Font) -> f64) -> (f64, f64) {
    match &face.below {
        Below::Nothing => (0., 0.),
        Below::Line { words, .. } => (
            (measure(words, Font::Body).ceil() + 2. * SIDE).min(WIDEST),
            LINE,
        ),
        Below::Answer {
            title,
            detail,
            tab,
            settings,
        } => {
            let side = if *tab { TAB + 12. } else { 0. };
            let room = WIDEST - 2. * SIDE - side;
            let title_w = measure(title, Font::Title);
            let detail_w = detail.as_deref().map_or(0., |d| measure(d, Font::Body));
            let wide = (title_w.max(detail_w).ceil() + 2. * SIDE + side).clamp(NARROWEST, WIDEST);
            let mut tall = 10. + TITLE * rows(title_w, room, 2.);
            if detail.is_some() {
                tall += 3. + BODY * rows(detail_w, room, 2.);
            }
            if settings.is_some() {
                tall += 4. + BODY;
            }
            (wide, tall + 14.)
        }
        Below::Question { question, options } => {
            let natural = options
                .iter()
                .enumerate()
                .map(|(at, o)| {
                    measure(&format!("{} {o}", at + 1), Font::Small).ceil() + 20. + PILL_GAP
                })
                .sum::<f64>()
                + measure(SKIP, Font::Small).ceil()
                + 20.;
            let wide = (measure(question, Font::Title).ceil().max(natural) + 2. * SIDE)
                .clamp(NARROWEST, WIDEST);
            let rows = pills(options, wide, measure)
                .last()
                .map_or(0., |last| last.y + last.height);
            (wide, 10. + TITLE + 10. + rows + 14.)
        }
        Below::Chat { .. } => (CHAT.0, (CHAT.1 - top).max(0.)),
    }
}

pub fn layout(
    face: &Face,
    cutout: Cutout,
    screen: Rect,
    measure: impl Fn(&str, Font) -> f64,
) -> Layout {
    let needs = [&face.left, &face.right].map(|mark| mark.as_ref().map(|m| need(m, &measure)));
    let (ear, row) = if cutout.notched() {
        let ear = needs
            .iter()
            .flatten()
            .fold(EAR, |most, n| most.max(*n))
            .ceil();
        (ear, cutout.width() + 2. * ear)
    } else {
        let row = needs.iter().flatten().sum::<f64>().max(2. * EAR);
        (row / 2., row)
    };
    let (wide, under) = below(face, cutout.height, &measure);
    let width = row.max(wide).min(screen.width);
    let x = (cutout.centre() - width / 2.)
        .max(screen.x)
        .min(screen.x + screen.width - width);
    let height = cutout.height + under;
    Layout {
        frame: Rect {
            x,
            y: cutout.top,
            width,
            height,
        },
        top: cutout.height,
        ear,
        camera: cutout.width(),
        below: under,
        radius: if under > 0. {
            18.
        } else {
            (cutout.height / 3.).min(10.)
        },
    }
}
