use crate::marks::{self, View};
use carry_agent::{
    Change,
    gate::{self, Run, Verdict},
    operator::{Act, Actuator, Expect, Failure, Handled, Hands, Key, Mark, Observation},
    text::same_text,
};
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub trait Asker {
    fn ask(&mut self, question: &str) -> bool;
}

impl<F: FnMut(&str) -> bool> Asker for F {
    fn ask(&mut self, question: &str) -> bool {
        self(question)
    }
}

pub trait Files {
    fn relocate(&self, from: &str, to: &str) -> std::io::Result<()>;
}

pub struct Guard {
    pub allowed: Option<Vec<String>>,
    pub asker: Box<dyn Asker>,
    pub halted: Arc<AtomicBool>,
}

const HALTED: &str = "the user stopped the run at the safety gate";
const SECURE: &str = "AXSecureTextField";

impl Guard {
    pub fn admit(&mut self, app: &str, act: &gate::Act<'_>) -> Result<(), String> {
        if self.halted.load(Ordering::SeqCst) {
            return Err(HALTED.to_owned());
        }
        let run = match &self.allowed {
            Some(allowed) => Run::Foreground { allowed },
            None => Run::Background,
        };
        match gate::check(app, act, &run) {
            Verdict::Allow => Ok(()),
            Verdict::Refuse { reason } => Err(reason),
            Verdict::Ask { question } => {
                if self.asker.ask(&question) {
                    Ok(())
                } else {
                    self.halted.store(true, Ordering::SeqCst);
                    Err(HALTED.to_owned())
                }
            }
        }
    }
}

enum Gated {
    Press(String, String),
    Type(String, String, bool),
    Keys(String),
    Pass,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Frame {
    pub fn contains(&self, point: Point) -> bool {
        (self.x..self.x + self.width).contains(&point.x)
            && (self.y..self.y + self.height).contains(&point.y)
    }
}

#[derive(Clone, Debug)]
pub struct Element<H> {
    pub handle: H,
    pub role: String,
    pub frame: Frame,
    pub actions: Vec<String>,
    pub focusable: bool,
    pub insertable: bool,
    pub label: String,
    pub value: Option<String>,
    pub enabled: bool,
}

impl<H> Element<H> {
    pub fn centre(&self) -> Point {
        Point {
            x: self.frame.x + self.frame.width / 2.,
            y: self.frame.y + self.frame.height / 2.,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Window<H> {
    pub pid: i32,
    pub app: String,
    pub title: String,
    pub frame: Frame,
    pub elements: Vec<Element<H>>,
}

#[derive(Clone, Debug, Default)]
pub struct Survey {
    pub app: String,
    pub title: String,
    pub view: Option<View>,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug)]
pub struct Spot<H> {
    pub pid: i32,
    pub element: Option<Element<H>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Means {
    Press,
    Focus,
    Insert,
    SetValue,
    Select,
    Raise,
    Activate,
    Scroll(i32),
    Click(i32),
    Type(i32),
    Key(i32),
    Hid,
}

impl Means {
    pub fn actuator(self) -> Actuator {
        match self {
            Means::Press
            | Means::Focus
            | Means::Insert
            | Means::SetValue
            | Means::Select
            | Means::Raise
            | Means::Activate => Actuator::Ax,
            Means::Click(_) | Means::Type(_) | Means::Key(_) | Means::Scroll(_) => Actuator::Pid,
            Means::Hid => Actuator::Hid,
        }
    }
}

impl fmt::Display for Means {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Means::Press => write!(f, "ax press"),
            Means::Focus => write!(f, "ax focus"),
            Means::Insert => write!(f, "ax insert"),
            Means::SetValue => write!(f, "ax set value"),
            Means::Select => write!(f, "ax select"),
            Means::Raise => write!(f, "ax raise"),
            Means::Activate => write!(f, "activate"),
            Means::Scroll(pid) => write!(f, "pid {pid} scroll"),
            Means::Click(pid) => write!(f, "pid {pid} click"),
            Means::Type(pid) => write!(f, "pid {pid} keys"),
            Means::Key(pid) => write!(f, "pid {pid} key"),
            Means::Hid => write!(f, "hid"),
        }
    }
}

pub trait Desk {
    type Handle;

    fn at(&mut self, point: Point) -> Option<Spot<Self::Handle>>;
    fn focused(&mut self) -> Option<Spot<Self::Handle>>;
    fn press(&mut self, element: &Self::Handle) -> Result<bool, Failure>;
    fn focus(&mut self, element: &Self::Handle) -> Result<bool, Failure>;
    fn insert(&mut self, element: &Self::Handle, text: &str) -> Result<bool, Failure>;
    fn click(&mut self, pid: i32, point: Point) -> Result<bool, Failure>;
    fn type_text(&mut self, pid: i32, text: &str) -> Result<bool, Failure>;
    fn key(&mut self, pid: i32, key: Key) -> Result<bool, Failure>;
    fn hid(&mut self, act: &Act, point: Option<Point>) -> Result<bool, Failure>;

    fn cursor(&mut self) -> Option<Point> {
        None
    }

    fn window(&mut self) -> Option<Window<Self::Handle>> {
        None
    }

    fn set_value(&mut self, _element: &Self::Handle, _text: &str) -> Result<bool, Failure> {
        Ok(false)
    }

    fn select(&mut self, _element: &Self::Handle) -> Result<bool, Failure> {
        Ok(false)
    }

    fn raise(&mut self, _element: &Self::Handle) -> Result<bool, Failure> {
        Ok(false)
    }

    fn read(&mut self, _element: &Self::Handle) -> Option<String> {
        None
    }

    fn title(&mut self) -> Option<String> {
        None
    }

    fn app(&mut self) -> Option<String> {
        None
    }

    fn activate(&mut self, _app: &str) -> Result<bool, Failure> {
        Ok(false)
    }

    fn scroll(&mut self, _pid: i32, _point: Point, _lines: i32) -> Result<bool, Failure> {
        Ok(false)
    }
}

pub trait Pointer {
    fn glide(&mut self, to: Point);
    fn click(&mut self, at: Point);
    fn typing(&mut self, text: &str, near: Option<Point>);
}

const PRESSABLE: &[&str] = &[
    "AXButton",
    "AXCheckBox",
    "AXRadioButton",
    "AXPopUpButton",
    "AXMenuButton",
    "AXMenuItem",
    "AXMenuBarItem",
    "AXDisclosureTriangle",
    "AXLink",
    "AXDockItem",
];

const TEXT: &[&str] = &["AXTextField", "AXTextArea", "AXComboBox"];

fn text_role(role: &str) -> bool {
    TEXT.contains(&role)
}

fn pressable<H>(element: &Element<H>) -> bool {
    element.actions.iter().any(|action| action == "AXPress")
        && (PRESSABLE.contains(&element.role.as_str()) || !text_role(&element.role))
}

pub fn ladder<H>(
    act: &Act,
    point: Option<Point>,
    spot: Option<&Spot<H>>,
    real_mouse: bool,
) -> Vec<Means> {
    let mut means = Vec::new();
    let element = spot.and_then(|spot| spot.element.as_ref());
    let text = element.is_some_and(|element| text_role(&element.role));
    match (act, spot) {
        (Act::Click { .. }, Some(spot)) => {
            if let (Some(element), Some(point)) = (element, point)
                && element.frame.contains(point)
            {
                if PRESSABLE.contains(&element.role.as_str())
                    && element.actions.iter().any(|action| action == "AXPress")
                {
                    means.push(Means::Press);
                } else if text && element.focusable {
                    means.push(Means::Focus);
                }
            }
            means.push(Means::Click(spot.pid));
        }
        (Act::Type { .. }, Some(spot)) => {
            if text && element.is_some_and(|element| element.insertable) {
                means.push(Means::Insert);
            }
            means.push(Means::Type(spot.pid));
        }
        (Act::Key { .. }, Some(spot)) => means.push(Means::Key(spot.pid)),
        _ => {}
    }
    if real_mouse {
        means.push(Means::Hid);
    }
    means
}

pub fn marked<H>(act: &Act, element: &Element<H>, pid: i32, real_mouse: bool) -> Vec<Means> {
    let mut means = Vec::new();
    let text = text_role(&element.role);
    match act {
        Act::Set { .. } => {
            means.push(Means::SetValue);
            if element.focusable {
                means.push(Means::Type(pid));
            }
        }
        Act::Focus { .. } => {
            if element.focusable {
                means.push(Means::Focus);
            }
            means.push(Means::Click(pid));
        }
        Act::Scroll { .. } => means.push(Means::Scroll(pid)),
        Act::SelectRow { .. } => {
            means.push(Means::Select);
            if pressable(element) {
                means.push(Means::Press);
            }
            means.push(Means::Click(pid));
        }
        _ if element.role == "AXWindow" => means.push(Means::Raise),
        _ => {
            if pressable(element) {
                means.push(Means::Press);
            } else if text && element.focusable {
                means.push(Means::Focus);
            }
            means.push(Means::Click(pid));
        }
    }
    if real_mouse && element.role != "AXWindow" && !matches!(act, Act::Scroll { .. }) {
        means.push(Means::Hid);
    }
    means
}

#[derive(Clone, Debug)]
pub struct Record {
    pub act: String,
    pub means: Option<Means>,
    pub tried: Vec<String>,
    pub cursor_moved: Option<bool>,
}

pub struct Actuators<D: Desk, P> {
    pub desk: D,
    pub pointer: P,
    pub screen: (f64, f64),
    pub real_mouse: bool,
    pub steps: Vec<Record>,
    marked: Vec<Element<D::Handle>>,
    pid: Option<i32>,
    view: Option<View>,
    guard: Option<Guard>,
    filing: Option<Box<dyn Files>>,
}

enum Aim {
    Mark(usize),
    Pixel(Point),
    Focused,
    App,
}

impl<D: Desk, P: Pointer> Actuators<D, P> {
    pub fn new(desk: D, pointer: P, screen: (f64, f64), real_mouse: bool) -> Self {
        Self {
            desk,
            pointer,
            screen,
            real_mouse,
            steps: Vec::new(),
            marked: Vec::new(),
            pid: None,
            view: None,
            guard: None,
            filing: None,
        }
    }

    pub fn filing(mut self, files: impl Files + 'static) -> Self {
        self.filing = Some(Box::new(files));
        self
    }

    pub fn guarded(mut self, guard: Guard) -> Self {
        self.guard = Some(guard);
        self
    }

    fn gated(&mut self, act: &Act, frame: &Observation) -> Gated {
        let element = |element: &Element<D::Handle>| (element.role.clone(), element.label.clone());
        let spot = |spot: Option<Spot<D::Handle>>| {
            spot.and_then(|spot| spot.element)
                .map_or((String::new(), String::new()), |found| {
                    (found.role.clone(), found.label.clone())
                })
        };
        match act {
            Act::Press { .. } | Act::Click { .. } | Act::Set { .. } => {
                let (role, label) = match self.aim(act, frame) {
                    Ok(Aim::Mark(index)) => element(&self.marked[index]),
                    Ok(Aim::Pixel(point)) => spot(self.desk.at(point)),
                    _ => (String::new(), String::new()),
                };
                if matches!(act, Act::Set { .. }) {
                    let secure = role == SECURE;
                    Gated::Type(role, label, secure)
                } else {
                    Gated::Press(role, label)
                }
            }
            Act::Type { .. } => {
                let (role, label) = spot(self.desk.focused());
                let secure = role == SECURE;
                Gated::Type(role, label, secure)
            }
            Act::Key { key } => Gated::Keys(format!("{key:?}").to_lowercase()),
            Act::Open { .. } | Act::Write { .. } => Gated::Keys(String::new()),
            _ => Gated::Pass,
        }
    }

    pub fn survey(&mut self, max: (u32, u32)) -> Survey {
        self.marked.clear();
        self.pid = None;
        let whole = View::screen(self.screen, max);
        let Some(window) = self.desk.window() else {
            self.view = Some(whole);
            return Survey {
                view: Some(whole),
                ..Survey::default()
            };
        };
        let view = View::fit(window.frame, self.screen, max).unwrap_or(whole);
        let (marks, picked) = marks::pick(&window, &view, marks::LIMIT);
        let Window {
            pid,
            app,
            title,
            elements,
            ..
        } = window;
        let mut elements: Vec<Option<Element<D::Handle>>> =
            elements.into_iter().map(Some).collect();
        self.marked = picked
            .into_iter()
            .filter_map(|index| elements.get_mut(index).and_then(Option::take))
            .collect();
        self.pid = Some(pid);
        self.view = Some(view);
        Survey {
            app,
            title,
            view: Some(view),
            marks,
        }
    }

    pub fn point(&self, x: i64, y: i64, frame: &Observation) -> Point {
        if let Some(view) = &self.view {
            return view.point(x, y);
        }
        let scale = self.screen.0 / f64::from(frame.width.max(1));
        Point {
            x: (x as f64 + 0.5) * scale,
            y: (y as f64 + 0.5) * scale,
        }
    }

    fn element(&self, id: u32) -> Option<usize> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        (index < self.marked.len()).then_some(index)
    }

    fn aim(&self, act: &Act, frame: &Observation) -> Result<Aim, String> {
        if let Some(id) = act.mark() {
            return self
                .element(id)
                .map(Aim::Mark)
                .ok_or_else(|| format!("no element [{id}] in this window"));
        }
        match act {
            Act::Click { click } => {
                let point = self.point(click.x, click.y, frame);
                let under = self
                    .marked
                    .iter()
                    .enumerate()
                    .filter(|(_, element)| {
                        element.role != "AXWindow" && element.frame.contains(point)
                    })
                    .min_by(|(_, a), (_, b)| {
                        (a.frame.width * a.frame.height)
                            .total_cmp(&(b.frame.width * b.frame.height))
                    })
                    .map(|(index, _)| index);
                Ok(under.map_or(Aim::Pixel(point), Aim::Mark))
            }
            Act::Type { .. } | Act::Key { .. } => Ok(Aim::Focused),
            Act::Open { .. } => Ok(Aim::App),
            other => Err(format!("{other} is not a desktop action")),
        }
    }

    fn attempt(
        desk: &mut D,
        means: Means,
        act: &Act,
        point: Option<Point>,
        element: Option<&D::Handle>,
    ) -> Result<bool, Failure> {
        match (means, act, element) {
            (Means::Press, _, Some(element)) => desk.press(element),
            (Means::Focus, _, Some(element)) => desk.focus(element),
            (Means::Insert, Act::Type { r#type }, Some(element)) => desk.insert(element, r#type),
            (Means::SetValue, Act::Set { text, .. }, Some(element)) => {
                desk.set_value(element, text)
            }
            (Means::Select, _, Some(element)) => desk.select(element),
            (Means::Raise, _, Some(element)) => desk.raise(element),
            (Means::Activate, Act::Open { open }, _) => desk.activate(open),
            (Means::Scroll(pid), Act::Scroll { down, .. }, _) => match point {
                Some(point) => desk.scroll(pid, point, *down),
                None => Ok(false),
            },
            (Means::Click(pid), _, _) => match point {
                Some(point) => desk.click(pid, point),
                None => Ok(false),
            },
            (Means::Type(pid), Act::Type { r#type }, _) => desk.type_text(pid, r#type),
            (Means::Type(pid), Act::Set { text, .. }, Some(element)) => {
                Ok(desk.focus(element)? && desk.type_text(pid, text)?)
            }
            (Means::Key(pid), Act::Key { key }, _) => desk.key(pid, *key),
            (Means::Hid, act, _) => desk.hid(act, point),
            _ => Ok(false),
        }
    }

    fn animate(&mut self, act: &Act, point: Option<Point>, near: Option<Point>) {
        match act {
            Act::Set { text, .. } | Act::Type { r#type: text } => self.pointer.typing(text, near),
            Act::Key { .. } | Act::Open { .. } => {}
            _ => {
                if let Some(point) = point {
                    self.pointer.glide(point);
                }
            }
        }
    }
}

impl<D: Desk, P: Pointer> Hands for Actuators<D, P> {
    fn perform(&mut self, act: &Act, frame: &Observation) -> Result<Handled, Failure> {
        if let Act::File { file } = act {
            let Some(root) = &self.filing else {
                return Ok(Handled::Refused(
                    "there is no folder of copies to file in".into(),
                ));
            };
            return Ok(match root.relocate(&file.from, &file.to) {
                Ok(()) => Handled::By(Actuator::Adapter),
                Err(error) => Handled::Refused(error.to_string()),
            });
        }
        let aim = match self.aim(act, frame) {
            Ok(aim) => aim,
            Err(why) => return Ok(Handled::Refused(why)),
        };
        let spot = match &aim {
            Aim::Pixel(point) => self.desk.at(*point),
            Aim::Focused => self.desk.focused(),
            Aim::Mark(_) | Aim::App => None,
        };
        let (means, point, near) = match &aim {
            Aim::Mark(index) => {
                let element = &self.marked[*index];
                let pid = self.pid.unwrap_or_default();
                let centre = element.centre();
                let near = Point {
                    x: element.frame.x + (element.frame.width / 2.).min(40.),
                    y: element.frame.y + (element.frame.height / 2.).min(24.),
                };
                (
                    marked(act, element, pid, self.real_mouse),
                    (element.role != "AXWindow").then_some(centre),
                    Some(near),
                )
            }
            Aim::Pixel(point) => (
                ladder(act, Some(*point), spot.as_ref(), self.real_mouse),
                Some(*point),
                None,
            ),
            Aim::App => (vec![Means::Activate], None, None),
            Aim::Focused => {
                let near = spot
                    .as_ref()
                    .and_then(|spot| spot.element.as_ref())
                    .map(|element| Point {
                        x: element.frame.x + (element.frame.width / 2.).min(40.),
                        y: element.frame.y + (element.frame.height / 2.).min(24.),
                    });
                (
                    ladder(act, None, spot.as_ref(), self.real_mouse),
                    None,
                    near,
                )
            }
        };
        self.animate(act, point, near);
        let before = self.desk.cursor();
        let mut tried = Vec::new();
        let mut used = None;
        for step in means {
            let element = match &aim {
                Aim::Mark(index) => Some(&self.marked[*index].handle),
                _ => spot
                    .as_ref()
                    .and_then(|spot| spot.element.as_ref())
                    .map(|element| &element.handle),
            };
            match Self::attempt(&mut self.desk, step, act, point, element) {
                Ok(true) => {
                    used = Some(step);
                    break;
                }
                Ok(false) => tried.push(format!("{step} did not take")),
                Err(error) => tried.push(format!("{step} failed: {error}")),
            }
        }
        let cursor_moved = match (before, self.desk.cursor()) {
            (Some(before), Some(after)) => Some(before != after),
            _ => None,
        };
        self.steps.push(Record {
            act: act.to_string(),
            means: used,
            tried: tried.clone(),
            cursor_moved,
        });
        Ok(match (used, point) {
            (Some(means), Some(point)) if !matches!(act, Act::Set { .. } | Act::Scroll { .. }) => {
                self.pointer.click(point);
                Handled::By(means.actuator())
            }
            (Some(means), _) => Handled::By(means.actuator()),
            (None, _) => {
                let attempts = if tried.is_empty() {
                    "nothing under it to act on".to_owned()
                } else {
                    tried.join("; ")
                };
                Handled::Refused(format!(
                    "no hands-off way to do this ({attempts}). Real mouse and keyboard need --real-mouse"
                ))
            }
        })
    }

    fn check(&mut self, expect: &Expect, _: &Observation) -> Result<Option<String>, Failure> {
        Ok(match expect {
            Expect::Value { id, value } => {
                let Some(index) = self.element(*id) else {
                    return Ok(Some(format!("no element [{id}] in this window")));
                };
                match self.desk.read(&self.marked[index].handle) {
                    Some(read) if same_text(read.trim_end(), value.trim_end()) => None,
                    Some(read) => Some(format!("[{id}] reads “{read}”, expected “{value}”")),
                    None => Some(format!("[{id}] has no readable value")),
                }
            }
            Expect::App { app } => {
                let front = self.desk.app().unwrap_or_default();
                (!front.eq_ignore_ascii_case(app))
                    .then(|| format!("“{front}” is in front, expected “{app}”"))
            }
            Expect::Window { window } => {
                let title = self.desk.title().unwrap_or_default();
                (!title.to_lowercase().contains(&window.to_lowercase()))
                    .then(|| format!("front window is “{title}”, expected “{window}”"))
            }
        })
    }

    fn admit(
        &mut self,
        act: &Act,
        frame: &Observation,
        change: Option<&Change>,
    ) -> Result<(), String> {
        if self.guard.is_none() {
            return Ok(());
        }
        let app = match act {
            Act::Open { open } => open.clone(),
            Act::Write { .. } => change.map(|change| change.app.clone()).unwrap_or_default(),
            Act::File { .. } => "Finder".to_owned(),
            _ if !frame.app.is_empty() => frame.app.clone(),
            _ => self.desk.app().unwrap_or_default(),
        };
        let gated = self.gated(act, frame);
        let Some(guard) = self.guard.as_mut() else {
            return Ok(());
        };
        let checked = match &gated {
            Gated::Press(role, label) => gate::Act::Press { role, label },
            Gated::Type(role, label, secure) => gate::Act::Type {
                role,
                label,
                secure: *secure,
            },
            Gated::Keys(combo) => gate::Act::Keys { combo },
            Gated::Pass => return guard.admit(&app, &gate::Act::Keys { combo: "" }),
        };
        guard.admit(&app, &checked)
    }
}
