use carry_agent::{
    gate::{self, Run, Verdict},
    operator::{Act, Actuator, Failure, Handled, Hands, Key, Observation},
};
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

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
    Click(i32),
    Type(i32),
    Key(i32),
    Hid,
}

impl Means {
    pub fn actuator(self) -> Actuator {
        match self {
            Means::Press | Means::Focus | Means::Insert => Actuator::Ax,
            Means::Click(_) | Means::Type(_) | Means::Key(_) => Actuator::Pid,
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

    fn label(&mut self, _element: &Self::Handle) -> String {
        String::new()
    }

    fn secure(&mut self, _element: &Self::Handle) -> bool {
        false
    }

    fn app(&mut self, _pid: i32) -> String {
        String::new()
    }
}

pub trait Asker {
    fn ask(&mut self, question: &str) -> bool;
}

impl<F: FnMut(&str) -> bool> Asker for F {
    fn ask(&mut self, question: &str) -> bool {
        self(question)
    }
}

pub struct Guard {
    pub allowed: Option<Vec<String>>,
    pub asker: Box<dyn Asker>,
    pub halted: Arc<AtomicBool>,
}

const HALTED: &str = "the user stopped the run at the safety gate";

impl Guard {
    fn admit(&mut self, app: &str, act: &gate::Act<'_>) -> Result<(), String> {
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

pub fn ladder<H>(
    act: &Act,
    point: Option<Point>,
    spot: Option<&Spot<H>>,
    real_mouse: bool,
) -> Vec<Means> {
    let mut means = Vec::new();
    let element = spot.and_then(|spot| spot.element.as_ref());
    let text = element.is_some_and(|element| TEXT.contains(&element.role.as_str()));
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
    if real_mouse && !matches!(act, Act::Done) {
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

pub struct Actuators<D, P> {
    pub desk: D,
    pub pointer: P,
    pub screen: (f64, f64),
    pub real_mouse: bool,
    pub steps: Vec<Record>,
    pub guard: Option<Guard>,
}

impl<D: Desk, P: Pointer> Actuators<D, P> {
    pub fn new(desk: D, pointer: P, screen: (f64, f64), real_mouse: bool) -> Self {
        Self {
            desk,
            pointer,
            screen,
            real_mouse,
            steps: Vec::new(),
            guard: None,
        }
    }

    pub fn guarded(mut self, guard: Guard) -> Self {
        self.guard = Some(guard);
        self
    }

    fn admit(&mut self, act: &Act, spot: Option<&Spot<D::Handle>>) -> Result<(), String> {
        let Some(guard) = self.guard.as_mut() else {
            return Ok(());
        };
        let Some(spot) = spot else {
            return Ok(());
        };
        let app = self.desk.app(spot.pid);
        let (role, label, secure) = match &spot.element {
            Some(element) => (
                element.role.clone(),
                self.desk.label(&element.handle),
                self.desk.secure(&element.handle),
            ),
            None => (String::new(), String::new(), false),
        };
        let name = match act {
            Act::Key { name } => format!("{name:?}").to_lowercase(),
            _ => String::new(),
        };
        let checked = match act {
            Act::Click { .. } => gate::Act::Press {
                role: &role,
                label: &label,
            },
            Act::Type { .. } => gate::Act::Type {
                role: &role,
                label: &label,
                secure,
            },
            Act::Key { .. } => gate::Act::Keys { combo: &name },
            Act::Done => return Ok(()),
        };
        guard.admit(&app, &checked)
    }

    pub fn point(&self, x: i64, y: i64, frame: &Observation) -> Point {
        let scale = self.screen.0 / f64::from(frame.width.max(1));
        Point {
            x: (x as f64 + 0.5) * scale,
            y: (y as f64 + 0.5) * scale,
        }
    }

    fn attempt(
        &mut self,
        means: Means,
        act: &Act,
        point: Option<Point>,
        element: Option<&D::Handle>,
    ) -> Result<bool, Failure> {
        match (means, act, element) {
            (Means::Press, _, Some(element)) => self.desk.press(element),
            (Means::Focus, _, Some(element)) => self.desk.focus(element),
            (Means::Insert, Act::Type { text }, Some(element)) => self.desk.insert(element, text),
            (Means::Click(pid), _, _) => match point {
                Some(point) => self.desk.click(pid, point),
                None => Ok(false),
            },
            (Means::Type(pid), Act::Type { text }, _) => self.desk.type_text(pid, text),
            (Means::Key(pid), Act::Key { name }, _) => self.desk.key(pid, *name),
            (Means::Hid, act, _) => self.desk.hid(act, point),
            _ => Ok(false),
        }
    }
}

impl<D: Desk, P: Pointer> Hands for Actuators<D, P> {
    fn perform(&mut self, act: &Act, frame: &Observation) -> Result<Handled, Failure> {
        let point = match act {
            Act::Click { x, y } => Some(self.point(*x, *y, frame)),
            _ => None,
        };
        let spot = match (act, point) {
            (Act::Click { .. }, Some(point)) => self.desk.at(point),
            (Act::Type { .. } | Act::Key { .. }, _) => self.desk.focused(),
            _ => None,
        };
        if let Err(reason) = self.admit(act, spot.as_ref()) {
            self.steps.push(Record {
                act: act.to_string(),
                means: None,
                tried: vec![reason.clone()],
                cursor_moved: None,
            });
            return Ok(Handled::Refused(reason));
        }
        let means = ladder(act, point, spot.as_ref(), self.real_mouse);
        match (act, point) {
            (Act::Click { .. }, Some(point)) => self.pointer.glide(point),
            (Act::Type { text }, _) => {
                let near = spot
                    .as_ref()
                    .and_then(|spot| spot.element.as_ref())
                    .map(|element| Point {
                        x: element.frame.x + (element.frame.width / 2.).min(40.),
                        y: element.frame.y + (element.frame.height / 2.).min(24.),
                    });
                self.pointer.typing(text, near);
            }
            _ => {}
        }
        let before = self.desk.cursor();
        let element = spot
            .as_ref()
            .and_then(|spot| spot.element.as_ref())
            .map(|element| &element.handle);
        let mut tried = Vec::new();
        let mut used = None;
        for step in means {
            match self.attempt(step, act, point, element) {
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
            (Some(means), Some(point)) => {
                self.pointer.click(point);
                Handled::By(means.actuator())
            }
            (Some(means), None) => Handled::By(means.actuator()),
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
}
