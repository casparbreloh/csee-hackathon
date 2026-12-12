use crate::talk::{Key, Press};
use carry_agent::{OfferExit, Target};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

pub type Point = (f64, f64);

pub const CURSOR: f64 = 24.;
pub const TAB_LABEL: &str = "⇥ Tab";
pub const TAB_INK: u32 = 0x5250d4;
pub const TIP: Point = (5. / 24., 4.4 / 24.);
pub const SINGLE_LINE: f64 = 36.;
pub const INSET: f64 = 6.;
const MIN_CURSOR: f64 = 11.;
const TEXT_GAP: f64 = 6.;
const KEY_GAP: f64 = 2.;
pub const COLOUR_KEY: &str = "CursorColour";
pub const STALE: u32 = 0xe08a00;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Slate,
    Coral,
    Iris,
    Tangerine,
    Sky,
    Ink,
}

impl Colour {
    pub const ALL: [Self; 6] = [
        Self::Slate,
        Self::Coral,
        Self::Iris,
        Self::Tangerine,
        Self::Sky,
        Self::Ink,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Slate => "Slate",
            Self::Coral => "Coral",
            Self::Iris => "Iris",
            Self::Tangerine => "Tangerine",
            Self::Sky => "Sky",
            Self::Ink => "Ink",
        }
    }

    pub fn hex(self) -> u32 {
        match self {
            Self::Slate => 0x8a90a6,
            Self::Coral => 0xff6b5e,
            Self::Iris => 0x8b7cf6,
            Self::Tangerine => 0xff9f1c,
            Self::Sky => 0x38bdf8,
            Self::Ink => 0x2b2d33,
        }
    }
}

pub trait Defaults {
    fn read(&self, key: &str) -> Option<String>;
    fn write(&mut self, key: &str, value: &str);
}

pub fn colour(defaults: &impl Defaults) -> Colour {
    let stored = defaults.read(COLOUR_KEY);
    Colour::ALL
        .into_iter()
        .find(|colour| stored.as_deref() == Some(colour.name()))
        .unwrap_or(Colour::Slate)
}

pub fn choose(defaults: &mut impl Defaults, colour: Colour) {
    defaults.write(COLOUR_KEY, colour.name());
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn flipped(self, main_height: f64) -> Self {
        Self {
            y: main_height - self.bottom(),
            ..self
        }
    }

    pub fn room(self, displays: &[Rect]) -> Option<Self> {
        if !self.width.is_finite() || !self.height.is_finite() {
            return None;
        }
        let x = self.x + INSET;
        let display = display_at(displays, (x, self.y + INSET))?;
        let limit = display.right() - x - TEXT_GAP - CURSOR * (1. - TIP.0);
        let width = (self.width - 2. * INSET).min(limit);
        let height = self.height.min(display.bottom() - self.y);
        (width > 0. && height > 0.).then_some(Self {
            x,
            width,
            height,
            ..self
        })
    }

    fn right(&self) -> f64 {
        self.x + self.width
    }

    fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Cell,
    Field,
    TextBox,
    File,
}

impl Spot {
    pub fn text(area: &Rect) -> Self {
        if area.height < SINGLE_LINE {
            Self::Field
        } else {
            Self::TextBox
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub size: f64,
}

pub fn display_at(displays: &[Rect], (x, y): Point) -> Option<Rect> {
    displays
        .iter()
        .copied()
        .find(|r| (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y))
}

impl Placed {
    pub fn tip(self) -> Point {
        (self.x + TIP.0 * self.size, self.y + TIP.1 * self.size)
    }

    pub fn pill(self, screen: Rect, width: f64, height: f64) -> Rect {
        let right = self.x + self.size + KEY_GAP;
        let (x, y) = if right + width <= screen.right() {
            (right, self.y + (self.size - height) / 2.)
        } else {
            let below = self.y + self.size + 6.;
            let y = if below + height <= screen.bottom() {
                below
            } else {
                self.y - KEY_GAP - height
            };
            ((self.x + self.size - width).max(screen.x), y)
        };
        Rect {
            x,
            y,
            width,
            height,
        }
    }
}

pub fn place(spot: Spot, line: Rect, displays: &[Rect]) -> Option<Placed> {
    let end = line.right();
    let size = match spot {
        Spot::Cell | Spot::File => (line.height - 2.).clamp(MIN_CURSOR, CURSOR),
        Spot::Field | Spot::TextBox => line.height.clamp(18., CURSOR),
    };
    let y = line.y + (line.height - size) / 2.;
    let screen = display_at(displays, (end, y + TIP.1 * size))?;
    if screen.width < size || screen.height < size || line.height <= 0. || line.width < 0. {
        return None;
    }
    let x = end + TEXT_GAP - TIP.0 * size;
    if x < screen.x || x + size > screen.right() {
        return None;
    }
    Some(Placed {
        x,
        y: y.clamp(screen.y, screen.bottom() - size),
        size,
    })
}

pub fn lines(text: &str, room: f64, rows: usize, measure: impl Fn(&str) -> f64) -> Vec<String> {
    let mut result = Vec::new();
    let text = text.replace("\r\n", "\n");
    let mut paragraphs = text.split(['\r', '\n', '\u{2028}', '\u{2029}']).peekable();
    while let Some(mut rest) = paragraphs.next() {
        loop {
            if result.len() >= rows {
                return result;
            }
            let last = result.len() + 1 == rows;
            if (!last || paragraphs.peek().is_none()) && measure(rest) <= room {
                result.push(rest.to_owned());
                break;
            }
            let suffix = if last { "…" } else { "" };
            let ends = rest
                .grapheme_indices(true)
                .map(|(i, g)| i + g.len())
                .collect::<Vec<_>>();
            let count =
                ends.partition_point(|&end| measure(&format!("{}{suffix}", &rest[..end])) <= room);
            let end = count.checked_sub(1).map_or(0, |i| ends[i]);
            if last || end == 0 {
                if measure("…") <= room {
                    result.push(format!("{}…", rest[..end].trim_end()));
                }
                return result;
            }
            let cut = if rest[end..].starts_with(char::is_whitespace) {
                end
            } else {
                rest[..end]
                    .rfind(char::is_whitespace)
                    .filter(|&i| i > 0)
                    .unwrap_or(end)
            };
            result.push(rest[..cut].trim_end().to_owned());
            rest = rest[cut..].trim_start();
            if rest.is_empty() {
                break;
            }
        }
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Primary,
    Talk,
    All,
    Dismissed,
    TimedOut,
    Interrupted,
}

pub fn last_marker(areas: impl IntoIterator<Item = Rect>) -> Option<usize> {
    areas
        .into_iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.y.total_cmp(&b.y).then_with(|| a.x.total_cmp(&b.x)))
        .map(|(index, _)| index)
}

pub fn active_marker(target: &Target, areas: &[Option<Rect>]) -> Option<usize> {
    let count = match target {
        Target::Text { fields } => fields.len(),
        Target::Cells { values, .. } => values.len(),
        Target::File { .. } => 1,
    };
    if areas.len() != count || areas.iter().any(Option::is_none) {
        return None;
    }
    last_marker(areas.iter().flatten().copied())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Input {
    TabDown,
    TabUp,
    All,
    Dismiss,
    Interrupt,
}

pub struct Keys<F> {
    retire: F,
    response: Option<Pick>,
    press: Option<Press>,
}

impl<F: FnMut() -> Option<OfferExit>> Keys<F> {
    pub fn new(talk: bool, retire: F) -> Self {
        Self {
            retire,
            response: None,
            press: talk.then(Press::default),
        }
    }

    pub fn pressed(&self) -> bool {
        self.press.as_ref().is_some_and(Press::pressed)
    }

    fn pending(&mut self, elapsed: Duration) -> bool {
        if self.response.is_none() {
            self.response = match (self.retire)() {
                Some(OfferExit::TimedOut) => Some(Pick::TimedOut),
                Some(_) => Some(Pick::Interrupted),
                None if elapsed >= Duration::from_secs(15) => Some(Pick::TimedOut),
                None => None,
            };
        }
        self.response.is_none()
    }

    pub fn poll(&mut self, elapsed: Duration) -> Option<Pick> {
        if self.pending(elapsed)
            && let Some(press) = &mut self.press
            && press.held(elapsed.as_millis() as u64)
        {
            self.response = Some(Pick::Talk);
        }
        self.response
    }

    pub fn intercept(&mut self, input: Input, elapsed: Duration) -> bool {
        if !self.pending(elapsed) {
            return false;
        }
        let now = elapsed.as_millis() as u64;
        let pick = match input {
            Input::TabDown if let Some(press) = &mut self.press => {
                if press.down(now) {
                    return true;
                }
                Pick::Interrupted
            }
            Input::TabDown => Pick::Primary,
            Input::TabUp => match self.press.as_mut().and_then(|press| press.up(now)) {
                Some(Key::Tap) => Pick::Primary,
                Some(Key::Hold) => return true,
                None => return false,
            },
            Input::All => Pick::All,
            Input::Dismiss => Pick::Dismissed,
            Input::Interrupt => Pick::Interrupted,
        };
        self.response = Some(pick);
        matches!(pick, Pick::Primary | Pick::All | Pick::Dismissed)
    }
}

pub fn fits_inline(text: &str, measured: f64, room: f64) -> bool {
    !text.trim().is_empty()
        && !text.contains(['\n', '\r'])
        && measured.is_finite()
        && room.is_finite()
        && measured > 0.
        && measured <= room
}
