use crate::actuate::{Element, Frame, Point, Window};
use carry_agent::operator::{Bounds, Mark};

pub const LIMIT: usize = 120;
pub const MAX_PIXELS: (u32, u32) = (1280, 960);
const LABEL: usize = 48;
const VALUE: usize = 80;

pub const ROLES: &[&str] = &[
    "AXButton",
    "AXCheckBox",
    "AXRadioButton",
    "AXPopUpButton",
    "AXMenuButton",
    "AXMenuItem",
    "AXDisclosureTriangle",
    "AXLink",
    "AXTextField",
    "AXTextArea",
    "AXComboBox",
    "AXSearchField",
    "AXSlider",
    "AXIncrementor",
    "AXColorWell",
    "AXDateField",
    "AXSegmentedControl",
    "AXTab",
    "AXRow",
    "AXCell",
    "AXWindow",
];

const NEVER: &[&str] = &[
    "AXSecureTextField",
    "AXScrollArea",
    "AXScrollBar",
    "AXSplitGroup",
    "AXSplitter",
    "AXApplication",
];

const VALUED: &[&str] = &[
    "AXTextField",
    "AXTextArea",
    "AXComboBox",
    "AXSearchField",
    "AXCheckBox",
    "AXRadioButton",
    "AXPopUpButton",
    "AXSlider",
    "AXDateField",
    "AXCell",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub crop: Frame,
    pub pixels: (u32, u32),
}

impl View {
    pub fn fit(window: Frame, screen: (f64, f64), max: (u32, u32)) -> Option<Self> {
        let x = window.x.max(0.);
        let y = window.y.max(0.);
        let right = (window.x + window.width).min(screen.0);
        let bottom = (window.y + window.height).min(screen.1);
        if right - x < 8. || bottom - y < 8. {
            return None;
        }
        let crop = Frame {
            x,
            y,
            width: right - x,
            height: bottom - y,
        };
        let scale = (f64::from(max.0) / crop.width)
            .min(f64::from(max.1) / crop.height)
            .min(1.);
        Some(Self {
            crop,
            pixels: (
                (crop.width * scale).round() as u32,
                (crop.height * scale).round() as u32,
            ),
        })
    }

    pub fn screen(screen: (f64, f64), max: (u32, u32)) -> Self {
        let whole = Frame {
            x: 0.,
            y: 0.,
            width: screen.0,
            height: screen.1,
        };
        Self::fit(whole, screen, max).unwrap_or(Self {
            crop: whole,
            pixels: max,
        })
    }

    fn scale(&self) -> f64 {
        f64::from(self.pixels.0.max(1)) / self.crop.width
    }

    pub fn pixels_of(&self, frame: Frame) -> Bounds {
        let scale = self.scale();
        let left = ((frame.x - self.crop.x) * scale).round() as i64;
        let top = ((frame.y - self.crop.y) * scale).round() as i64;
        let right = ((frame.x + frame.width - self.crop.x) * scale).round() as i64;
        let bottom = ((frame.y + frame.height - self.crop.y) * scale).round() as i64;
        Bounds {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }

    pub fn point(&self, x: i64, y: i64) -> Point {
        let scale = self.scale();
        Point {
            x: self.crop.x + (x as f64 + 0.5) / scale,
            y: self.crop.y + (y as f64 + 0.5) / scale,
        }
    }

    fn shows(&self, frame: Frame) -> bool {
        frame.width >= 2.
            && frame.height >= 2.
            && frame.x < self.crop.x + self.crop.width
            && frame.y < self.crop.y + self.crop.height
            && frame.x + frame.width > self.crop.x
            && frame.y + frame.height > self.crop.y
    }
}

fn clip(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= limit {
        return flat;
    }
    let mut cut: String = flat.chars().take(limit - 1).collect();
    cut.push('…');
    cut
}

pub fn markable<H>(element: &Element<H>) -> bool {
    let role = element.role.as_str();
    element.enabled
        && !NEVER.contains(&role)
        && (ROLES.contains(&role) || element.actions.iter().any(|action| action == "AXPress"))
}

pub fn pick<H>(window: &Window<H>, view: &View, limit: usize) -> (Vec<Mark>, Vec<usize>) {
    let mut marks = Vec::new();
    let mut picked = Vec::new();
    for (index, element) in window.elements.iter().enumerate() {
        if marks.len() >= limit {
            break;
        }
        let other_window = element.role == "AXWindow";
        if !markable(element) || (!other_window && !view.shows(element.frame)) {
            continue;
        }
        let id = marks.len() as u32 + 1;
        let value = VALUED
            .contains(&element.role.as_str())
            .then(|| clip(element.value.as_deref().unwrap_or_default(), VALUE));
        let frame = if other_window {
            Bounds::default()
        } else {
            view.pixels_of(element.frame)
        };
        marks.push(Mark::new(
            id,
            element.role.clone(),
            clip(&element.label, LABEL),
            value,
            frame,
        ));
        picked.push(index);
    }
    (marks, picked)
}

const COLOUR: [u8; 3] = [0xE0, 0x1E, 0x84];
const INK: [u8; 3] = [0xFF, 0xFF, 0xFF];
const GLYPH: (i64, i64) = (3, 5);
const DOT: i64 = 2;

const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

pub struct Canvas<'a> {
    pub rgba: &'a mut [u8],
    pub width: u32,
    pub height: u32,
}

impl Canvas<'_> {
    fn dot(&mut self, x: i64, y: i64, colour: [u8; 3]) {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return;
        }
        let at = ((y * i64::from(self.width) + x) * 4) as usize;
        if let Some(pixel) = self.rgba.get_mut(at..at + 4) {
            pixel.copy_from_slice(&[colour[0], colour[1], colour[2], 0xFF]);
        }
    }

    fn fill(&mut self, x: i64, y: i64, width: i64, height: i64, colour: [u8; 3]) {
        for row in y..y + height {
            for column in x..x + width {
                self.dot(column, row, colour);
            }
        }
    }

    fn outline(&mut self, frame: Bounds) {
        let Bounds {
            x,
            y,
            width,
            height,
        } = frame;
        self.fill(x, y, width, 2, COLOUR);
        self.fill(x, y + height - 2, width, 2, COLOUR);
        self.fill(x, y, 2, height, COLOUR);
        self.fill(x + width - 2, y, 2, height, COLOUR);
    }

    fn tag(&mut self, id: u32, frame: Bounds) {
        let digits: Vec<usize> = id
            .to_string()
            .bytes()
            .map(|digit| usize::from(digit - b'0'))
            .collect();
        let advance = (GLYPH.0 + 1) * DOT;
        let width = digits.len() as i64 * advance + DOT * 2;
        let height = GLYPH.1 * DOT + DOT * 2;
        let top = if frame.y >= height {
            frame.y - height
        } else {
            frame.y
        };
        self.fill(frame.x, top, width, height, COLOUR);
        for (place, digit) in digits.into_iter().enumerate() {
            let left = frame.x + DOT * 2 + place as i64 * advance;
            for (row, bits) in DIGITS[digit].iter().enumerate() {
                for column in 0..GLYPH.0 {
                    if bits & (0b100 >> column) != 0 {
                        self.fill(
                            left + column * DOT,
                            top + DOT + row as i64 * DOT,
                            DOT,
                            DOT,
                            INK,
                        );
                    }
                }
            }
        }
    }

    pub fn paint(&mut self, marks: &[Mark]) {
        for mark in marks.iter().filter(|mark| mark.frame.width > 0) {
            self.outline(mark.frame);
        }
        for mark in marks.iter().filter(|mark| mark.frame.width > 0) {
            self.tag(mark.id, mark.frame);
        }
    }
}
