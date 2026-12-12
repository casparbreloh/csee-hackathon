use carry_agent::operator::{Act, Failure, Handled, Hands, Key, Observation};
use carry_desktop::actuate::{Actuators, Asker, Desk, Element, Frame, Guard, Point, Pointer, Spot};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

type Done = Rc<RefCell<Vec<String>>>;

struct Office {
    app: &'static str,
    role: &'static str,
    label: &'static str,
    secure: bool,
    done: Done,
}

impl Office {
    fn spot(&self) -> Option<Spot<&'static str>> {
        Some(Spot {
            pid: 77,
            element: Some(Element {
                handle: self.label,
                role: self.role.into(),
                frame: Frame {
                    x: 0.,
                    y: 0.,
                    width: 4000.,
                    height: 4000.,
                },
                actions: vec!["AXPress".into()],
                focusable: true,
                insertable: true,
            }),
        })
    }

    fn did(&self, what: String) -> Result<bool, Failure> {
        self.done.borrow_mut().push(what);
        Ok(true)
    }
}

impl Desk for Office {
    type Handle = &'static str;

    fn at(&mut self, _: Point) -> Option<Spot<&'static str>> {
        self.spot()
    }

    fn focused(&mut self) -> Option<Spot<&'static str>> {
        self.spot()
    }

    fn press(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.did(format!("press {element}"))
    }

    fn focus(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.did(format!("focus {element}"))
    }

    fn insert(&mut self, element: &&'static str, text: &str) -> Result<bool, Failure> {
        self.did(format!("insert {text} into {element}"))
    }

    fn click(&mut self, pid: i32, _: Point) -> Result<bool, Failure> {
        self.did(format!("click {pid}"))
    }

    fn type_text(&mut self, pid: i32, text: &str) -> Result<bool, Failure> {
        self.did(format!("type {text} to {pid}"))
    }

    fn key(&mut self, pid: i32, key: Key) -> Result<bool, Failure> {
        self.did(format!("key {key:?} to {pid}"))
    }

    fn hid(&mut self, act: &Act, _: Option<Point>) -> Result<bool, Failure> {
        self.did(format!("hid {act}"))
    }

    fn label(&mut self, element: &&'static str) -> String {
        (*element).to_owned()
    }

    fn secure(&mut self, _: &&'static str) -> bool {
        self.secure
    }

    fn app(&mut self, _: i32) -> String {
        self.app.to_owned()
    }
}

struct Still;

impl Pointer for Still {
    fn glide(&mut self, _: Point) {}
    fn click(&mut self, _: Point) {}
    fn typing(&mut self, _: &str, _: Option<Point>) {}
}

struct Answers {
    replies: Vec<bool>,
    asked: Rc<RefCell<Vec<String>>>,
}

impl Asker for Answers {
    fn ask(&mut self, question: &str) -> bool {
        self.asked.borrow_mut().push(question.to_owned());
        if self.replies.is_empty() {
            false
        } else {
            self.replies.remove(0)
        }
    }
}

struct Run {
    hands: Actuators<Office, Still>,
    done: Done,
    asked: Rc<RefCell<Vec<String>>>,
    halted: Arc<AtomicBool>,
}

fn run(
    app: &'static str,
    (role, label, secure): (&'static str, &'static str, bool),
    replies: Vec<bool>,
    allowed: Option<Vec<String>>,
) -> Run {
    let done = Done::default();
    let asked = Rc::new(RefCell::new(Vec::new()));
    let halted = Arc::new(AtomicBool::new(false));
    let office = Office {
        app,
        role,
        label,
        secure,
        done: done.clone(),
    };
    let hands = Actuators::new(office, Still, (1280., 720.), false).guarded(Guard {
        allowed,
        asker: Box::new(Answers {
            replies,
            asked: asked.clone(),
        }),
        halted: halted.clone(),
    });
    Run {
        hands,
        done,
        asked,
        halted,
    }
}

fn frame() -> Observation {
    Observation {
        width: 1280,
        height: 720,
        ..Observation::default()
    }
}

const CLICK: Act = Act::Click { x: 100, y: 100 };

#[test]
fn a_send_button_waits_for_the_answer_and_tab_continues() {
    let mut run = run("Mail", ("AXButton", "Send", false), vec![true], None);
    let handled = run.hands.perform(&CLICK, &frame()).unwrap();
    assert!(matches!(handled, Handled::By(_)), "{handled:?}");
    assert_eq!(*run.asked.borrow(), ["Send this email?"]);
    assert_eq!(*run.done.borrow(), ["press Send"]);
    assert!(!run.halted.load(Ordering::SeqCst));
}

#[test]
fn esc_at_the_gate_performs_nothing_and_halts_the_run() {
    let mut run = run(
        "Requests",
        ("AXButton", "Submit order", false),
        vec![false],
        None,
    );
    let handled = run.hands.perform(&CLICK, &frame()).unwrap();
    assert!(matches!(handled, Handled::Refused(_)), "{handled:?}");
    assert!(run.done.borrow().is_empty());
    assert!(run.halted.load(Ordering::SeqCst), "the operator stops");
    let again = run.hands.perform(&CLICK, &frame()).unwrap();
    assert!(matches!(again, Handled::Refused(_)));
    assert_eq!(
        run.asked.borrow().len(),
        1,
        "a halted run asks nothing more"
    );
    assert!(run.done.borrow().is_empty());
}

#[test]
fn ordinary_steps_pass_without_a_question() {
    let mut run = run("Requests", ("AXButton", "Save", false), Vec::new(), None);
    run.hands.perform(&CLICK, &frame()).unwrap();
    run.hands
        .perform(
            &Act::Type {
                text: "Heron Paper".into(),
            },
            &frame(),
        )
        .unwrap();
    assert!(run.asked.borrow().is_empty());
    assert_eq!(*run.done.borrow(), ["press Save", "type Heron Paper to 77"]);
}

#[test]
fn a_secure_field_is_refused_without_asking() {
    let mut run = run("Bank", ("AXTextField", "PIN", true), vec![true], None);
    let handled = run
        .hands
        .perform(
            &Act::Type {
                text: "0000".into(),
            },
            &frame(),
        )
        .unwrap();
    assert!(matches!(handled, Handled::Refused(_)));
    assert!(run.asked.borrow().is_empty());
    assert!(run.done.borrow().is_empty());
    assert!(
        !run.halted.load(Ordering::SeqCst),
        "the model may try another way"
    );
}

#[test]
fn return_in_a_chat_app_and_an_unlabelled_button_ask() {
    let mut run = run(
        "Messages",
        ("AXTextArea", "Message", false),
        vec![true],
        None,
    );
    run.hands
        .perform(&Act::Key { name: Key::Return }, &frame())
        .unwrap();
    assert_eq!(*run.asked.borrow(), ["Send this message?"]);
    let mut run = self::run("Requests", ("AXButton", "", false), vec![true], None);
    run.hands.perform(&CLICK, &frame()).unwrap();
    assert_eq!(*run.asked.borrow(), ["Press this unlabelled control?"]);
}

#[test]
fn a_foreground_run_refuses_apps_outside_the_allowlist() {
    let mut run = run(
        "Terminal",
        ("AXButton", "OK", false),
        Vec::new(),
        Some(vec!["Numbers".into()]),
    );
    let handled = run.hands.perform(&CLICK, &frame()).unwrap();
    let Handled::Refused(reason) = handled else {
        panic!("Terminal is not allowed");
    };
    assert!(reason.contains("Terminal"), "{reason}");
    assert!(run.done.borrow().is_empty());
}
