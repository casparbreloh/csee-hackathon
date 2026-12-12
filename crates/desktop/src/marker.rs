use carry_agent::OfferExit;
use std::time::Duration;

pub const CURSOR: f64 = 18.;
pub const TIP: (f64, f64) = (5. / 24., 4.4 / 24.);
pub const SINGLE_LINE: f64 = 36.;
pub const INSET: f64 = 6.;
const MIN_CURSOR: f64 = 11.;
const GAP: f64 = 2.;
const FIELD_TIP: f64 = 0.7;
const MARGIN: f64 = 4.;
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

pub fn place(spot: Spot, area: Rect, end: f64, screen: Rect) -> Placed {
    let after = |size: f64| end + GAP - TIP.0 * size;
    let placed = match spot {
        Spot::Cell | Spot::File => {
            let size = CURSOR.min(area.height - 2.).max(MIN_CURSOR);
            Placed {
                x: after(size),
                y: area.y + (area.height - size) / 2.,
                size,
            }
        }
        Spot::Field => Placed {
            x: after(CURSOR),
            y: area.y + area.height * FIELD_TIP - TIP.1 * CURSOR,
            size: CURSOR,
        },
        Spot::TextBox => Placed {
            x: area.x + INSET - TIP.0 * CURSOR,
            y: area.bottom().min(screen.bottom()) - CURSOR - MARGIN,
            size: CURSOR,
        },
    };
    Placed {
        x: placed.x.max(screen.x),
        y: placed.y.min(screen.bottom() - placed.size).max(screen.y),
        ..placed
    }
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

pub struct Keys<F> {
    retire: F,
    response: Option<Pick>,
}

impl<F: FnMut() -> Option<OfferExit>> Keys<F> {
    pub fn new(retire: F) -> Self {
        Self {
            retire,
            response: None,
        }
    }

    pub fn poll(&mut self, elapsed: Duration) -> Option<Pick> {
        if self.response.is_none() {
            self.response = match (self.retire)() {
                Some(OfferExit::TimedOut) => Some(Pick::TimedOut),
                Some(_) => Some(Pick::Interrupted),
                None if elapsed >= Duration::from_secs(15) => Some(Pick::TimedOut),
                None => None,
            };
        }
        self.response
    }

    pub fn intercept(&mut self, pick: Pick, elapsed: Duration) -> bool {
        if self.poll(elapsed).is_some() {
            return false;
        }
        self.response = Some(pick);
        matches!(pick, Pick::Primary | Pick::All)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Next(usize),
    Finish,
}

#[derive(Debug)]
pub struct Steps {
    stops: usize,
    at: usize,
}

impl Steps {
    pub fn new(stops: usize) -> Self {
        Self { stops, at: 0 }
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn tab(&mut self) -> Tab {
        if self.at + 1 < self.stops {
            self.at += 1;
            Tab::Next(self.at)
        } else {
            Tab::Finish
        }
    }
}
