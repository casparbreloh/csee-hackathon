use carry_agent::{
    Change,
    operator::{Act, Failure, Hands, Key, Observation, Pixel},
};
use carry_desktop::actuate::{Actuators, Asker, Desk, Element, Frame, Guard, Point, Pointer, Spot};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Office {
    role: &'static str,
    label: &'static str,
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
                label: self.label.into(),
                value: None,
                enabled: true,
            }),
        })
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

    fn press(&mut self, _: &&'static str) -> Result<bool, Failure> {
        Ok(true)
    }

    fn focus(&mut self, _: &&'static str) -> Result<bool, Failure> {
        Ok(true)
    }

    fn insert(&mut self, _: &&'static str, _: &str) -> Result<bool, Failure> {
        Ok(true)
    }

    fn click(&mut self, _: i32, _: Point) -> Result<bool, Failure> {
        Ok(true)
    }

    fn type_text(&mut self, _: i32, _: &str) -> Result<bool, Failure> {
        Ok(true)
    }

    fn key(&mut self, _: i32, _: Key) -> Result<bool, Failure> {
        Ok(true)
    }

    fn hid(&mut self, _: &Act, _: Option<Point>) -> Result<bool, Failure> {
        Ok(true)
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
        !self.replies.is_empty() && self.replies.remove(0)
    }
}

struct Run {
    hands: Actuators<Office, Still>,
    asked: Rc<RefCell<Vec<String>>>,
    halted: Arc<AtomicBool>,
}

fn run(
    (role, label): (&'static str, &'static str),
    replies: Vec<bool>,
    allowed: Option<Vec<String>>,
) -> Run {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let halted = Arc::new(AtomicBool::new(false));
    let hands =
        Actuators::new(Office { role, label }, Still, (1280., 720.), false).guarded(Guard {
            allowed,
            asker: Box::new(Answers {
                replies,
                asked: asked.clone(),
            }),
            halted: halted.clone(),
        });
    Run {
        hands,
        asked,
        halted,
    }
}

fn frame(app: &str) -> Observation {
    Observation {
        width: 1280,
        height: 720,
        app: app.into(),
        ..Observation::default()
    }
}

const CLICK: Act = Act::Click {
    click: Pixel { x: 100, y: 100 },
};

#[test]
fn a_send_button_under_the_click_fallback_waits_and_tab_continues() {
    let mut run = run(("AXButton", "Send"), vec![true], None);
    assert_eq!(run.hands.admit(&CLICK, &frame("Mail"), None), Ok(()));
    assert_eq!(*run.asked.borrow(), ["Send this email?"]);
    assert!(!run.halted.load(Ordering::SeqCst));
}

#[test]
fn esc_at_the_gate_refuses_and_halts_every_later_step() {
    let mut run = run(("AXButton", "Submit order"), vec![false], None);
    assert!(run.hands.admit(&CLICK, &frame("Requests"), None).is_err());
    assert!(run.halted.load(Ordering::SeqCst), "the operator stops");
    let later = Act::Key { key: Key::Tab };
    assert!(run.hands.admit(&later, &frame("Requests"), None).is_err());
    assert_eq!(
        run.asked.borrow().len(),
        1,
        "a halted run asks nothing more"
    );
}

#[test]
fn ordinary_steps_pass_without_a_question() {
    let mut run = run(("AXTextField", "Supplier"), Vec::new(), None);
    for act in [
        CLICK,
        Act::Type {
            r#type: "Heron Paper".into(),
        },
        Act::Key { key: Key::Tab },
        Act::Open {
            open: "Requests Form".into(),
        },
    ] {
        assert_eq!(
            run.hands.admit(&act, &frame("Requests"), None),
            Ok(()),
            "{act}"
        );
    }
    assert!(run.asked.borrow().is_empty());
}

#[test]
fn typing_into_a_secure_field_is_refused_without_asking() {
    let mut run = run(("AXSecureTextField", "PIN"), vec![true], None);
    let typed = Act::Type {
        r#type: "0000".into(),
    };
    assert!(run.hands.admit(&typed, &frame("Bank"), None).is_err());
    assert!(run.asked.borrow().is_empty());
    assert!(
        !run.halted.load(Ordering::SeqCst),
        "the model may try another way"
    );
}

#[test]
fn return_in_a_chat_app_and_an_unlabelled_button_ask() {
    let mut run = run(("AXTextArea", "Message"), vec![true], None);
    let send = Act::Key { key: Key::Return };
    assert_eq!(run.hands.admit(&send, &frame("Messages"), None), Ok(()));
    assert_eq!(*run.asked.borrow(), ["Send this message?"]);
    let mut run = self::run(("AXButton", ""), vec![true], None);
    assert_eq!(run.hands.admit(&CLICK, &frame("Requests"), None), Ok(()));
    assert_eq!(*run.asked.borrow(), ["Press this unlabelled control?"]);
}

#[test]
fn a_foreground_run_refuses_apps_outside_the_allowlist_for_open_and_write() {
    let mut run = run(("AXButton", "OK"), Vec::new(), Some(vec!["Numbers".into()]));
    let reason = run
        .hands
        .admit(&CLICK, &frame("Terminal"), None)
        .unwrap_err();
    assert!(reason.contains("Terminal"), "{reason}");
    let open = Act::Open {
        open: "Terminal".into(),
    };
    assert!(run.hands.admit(&open, &frame("Numbers"), None).is_err());
    let change: Change = serde_json::from_value(serde_json::json!({
        "app": "Mail", "summary": "Fill To",
        "target": {"kind": "text", "fields": [{"label": "To", "value": "x", "before": ""}]}
    }))
    .unwrap();
    let write = Act::Write { write: 0 };
    assert!(
        run.hands
            .admit(&write, &frame("Numbers"), Some(&change))
            .is_err()
    );
    assert_eq!(run.hands.admit(&CLICK, &frame("Numbers"), None), Ok(()));
}
