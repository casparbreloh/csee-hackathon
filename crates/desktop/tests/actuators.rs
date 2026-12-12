use carry_agent::operator::{Act, Actuator, Failure, Handled, Hands, Key, Observation, Pixel};
use carry_desktop::actuate::{Actuators, Desk, Element, Frame, Means, Point, Pointer, Spot};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Log {
    done: Vec<String>,
    pointer: Vec<String>,
}

type Shared = Rc<RefCell<Log>>;

#[derive(Default)]
struct FakeDesk {
    under: Option<Spot<&'static str>>,
    focused: Option<Spot<&'static str>>,
    declines: Vec<&'static str>,
    fails: Vec<&'static str>,
    log: Shared,
}

impl FakeDesk {
    fn attempt(&mut self, means: &'static str, detail: String) -> Result<bool, Failure> {
        if self.fails.contains(&means) {
            return Err(format!("{means} failed").into());
        }
        if self.declines.contains(&means) {
            return Ok(false);
        }
        self.log.borrow_mut().done.push(format!("{means} {detail}"));
        Ok(true)
    }
}

impl Desk for FakeDesk {
    type Handle = &'static str;

    fn at(&mut self, _: Point) -> Option<Spot<&'static str>> {
        self.under.clone()
    }

    fn focused(&mut self) -> Option<Spot<&'static str>> {
        self.focused.clone()
    }

    fn press(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.attempt("press", element.to_string())
    }

    fn focus(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.attempt("focus", element.to_string())
    }

    fn insert(&mut self, element: &&'static str, text: &str) -> Result<bool, Failure> {
        self.attempt("insert", format!("{element} {text}"))
    }

    fn click(&mut self, pid: i32, point: Point) -> Result<bool, Failure> {
        self.attempt("click", format!("{pid} {},{}", point.x, point.y))
    }

    fn type_text(&mut self, pid: i32, text: &str) -> Result<bool, Failure> {
        self.attempt("type", format!("{pid} {text}"))
    }

    fn key(&mut self, pid: i32, key: Key) -> Result<bool, Failure> {
        self.attempt("key", format!("{pid} {key:?}"))
    }

    fn hid(&mut self, act: &Act, point: Option<Point>) -> Result<bool, Failure> {
        self.attempt("hid", format!("{act} {point:?}"))
    }
}

struct FakePointer(Shared);

impl Pointer for FakePointer {
    fn glide(&mut self, to: Point) {
        self.0
            .borrow_mut()
            .pointer
            .push(format!("glide {},{}", to.x, to.y));
    }

    fn click(&mut self, at: Point) {
        self.0
            .borrow_mut()
            .pointer
            .push(format!("ripple {},{}", at.x, at.y));
    }

    fn typing(&mut self, text: &str, near: Option<Point>) {
        let near = near.map_or("nowhere".into(), |near| format!("{},{}", near.x, near.y));
        self.0
            .borrow_mut()
            .pointer
            .push(format!("typing {text} near {near}"));
    }
}

const NUMBERS: i32 = 104;

fn element(role: &str, actions: &[&str], frame: Frame) -> Element<&'static str> {
    Element {
        handle: "target",
        role: role.into(),
        frame,
        actions: actions.iter().map(|action| action.to_string()).collect(),
        focusable: true,
        insertable: true,
        label: String::new(),
        value: None,
        enabled: true,
    }
}

fn around_click() -> Frame {
    Frame {
        x: 1300.,
        y: 480.,
        width: 200.,
        height: 44.,
    }
}

fn spot(element: Option<Element<&'static str>>) -> Option<Spot<&'static str>> {
    Some(Spot {
        pid: NUMBERS,
        element,
    })
}

fn screenshot() -> Observation {
    Observation {
        width: 1280,
        height: 720,
        ..Observation::default()
    }
}

fn hands(desk: FakeDesk, real_mouse: bool) -> (Actuators<FakeDesk, FakePointer>, Shared) {
    let log = desk.log.clone();
    let hands = Actuators::new(desk, FakePointer(log.clone()), (2560., 1440.), real_mouse);
    (hands, log)
}

fn click() -> Act {
    Act::Click {
        click: Pixel { x: 700, y: 250 },
    }
}

#[test]
fn a_click_on_a_button_presses_it_through_accessibility_after_the_agent_cursor_glides_there() {
    let desk = FakeDesk {
        under: spot(Some(element("AXButton", &["AXPress"], around_click()))),
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, false);
    let handled = hands.perform(&click(), &screenshot()).unwrap();
    assert_eq!(handled, Handled::By(Actuator::Ax));
    assert_eq!(log.borrow().done, ["press target"]);
    assert_eq!(log.borrow().pointer, ["glide 1401,501", "ripple 1401,501"]);
    assert_eq!(hands.steps[0].means, Some(Means::Press));
}

#[test]
fn a_click_on_a_text_field_focuses_it_through_accessibility() {
    let desk = FakeDesk {
        under: spot(Some(element("AXTextArea", &[], around_click()))),
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, false);
    assert_eq!(
        hands.perform(&click(), &screenshot()).unwrap(),
        Handled::By(Actuator::Ax)
    );
    assert_eq!(log.borrow().done, ["focus target"]);
}

#[test]
fn a_click_on_a_container_goes_to_the_app_process_and_never_presses_the_container() {
    let desk = FakeDesk {
        under: spot(Some(element(
            "AXScrollArea",
            &["AXScrollUpByPage"],
            around_click(),
        ))),
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, false);
    assert_eq!(
        hands.perform(&click(), &screenshot()).unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(log.borrow().done, ["click 104 1401,501"]);
}

#[test]
fn an_element_that_does_not_contain_the_point_is_not_pressed() {
    let elsewhere = Frame {
        x: 10.,
        y: 10.,
        width: 40.,
        height: 20.,
    };
    let desk = FakeDesk {
        under: spot(Some(element("AXButton", &["AXPress"], elsewhere))),
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, false);
    assert_eq!(
        hands.perform(&click(), &screenshot()).unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(log.borrow().done, ["click 104 1401,501"]);
}

#[test]
fn a_failed_press_falls_back_to_a_click_posted_to_the_app_process() {
    let desk = FakeDesk {
        under: spot(Some(element("AXButton", &["AXPress"], around_click()))),
        fails: vec!["press"],
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, false);
    assert_eq!(
        hands.perform(&click(), &screenshot()).unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(log.borrow().done, ["click 104 1401,501"]);
    assert_eq!(hands.steps[0].means, Some(Means::Click(NUMBERS)));
}

#[test]
fn typing_inserts_into_a_focused_text_field_and_falls_back_to_process_keys_when_it_did_not_take() {
    let focused = spot(Some(element("AXTextField", &[], around_click())));
    let typed = Act::Type {
        r#type: "Vendor review".into(),
    };
    let (mut inserted, log) = hands(
        FakeDesk {
            focused: focused.clone(),
            ..FakeDesk::default()
        },
        false,
    );
    assert_eq!(
        inserted.perform(&typed, &screenshot()).unwrap(),
        Handled::By(Actuator::Ax)
    );
    assert_eq!(log.borrow().done, ["insert target Vendor review"]);
    assert_eq!(log.borrow().pointer, ["typing Vendor review near 1340,502"]);
    let (mut keyed, log) = hands(
        FakeDesk {
            focused,
            declines: vec!["insert"],
            ..FakeDesk::default()
        },
        false,
    );
    assert_eq!(
        keyed.perform(&typed, &screenshot()).unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(log.borrow().done, ["type 104 Vendor review"]);
}

#[test]
fn a_key_goes_to_the_focused_app_process() {
    let desk = FakeDesk {
        focused: spot(None),
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, false);
    let pressed = hands
        .perform(&Act::Key { key: Key::Return }, &screenshot())
        .unwrap();
    assert_eq!(pressed, Handled::By(Actuator::Pid));
    assert_eq!(log.borrow().done, ["key 104 Return"]);
}

#[test]
fn without_real_mouse_an_action_no_hands_off_means_can_do_is_refused_and_hid_never_runs() {
    let desk = FakeDesk {
        under: spot(None),
        declines: vec!["click"],
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, false);
    let Handled::Refused(why) = hands.perform(&click(), &screenshot()).unwrap() else {
        panic!("expected a refusal");
    };
    assert!(why.contains("--real-mouse"), "{why}");
    assert!(log.borrow().done.is_empty());
    assert_eq!(hands.steps[0].means, None);
    let (mut nowhere, log) = hands_nowhere();
    assert!(matches!(
        nowhere
            .perform(&Act::Key { key: Key::Tab }, &screenshot())
            .unwrap(),
        Handled::Refused(_)
    ));
    assert!(log.borrow().done.is_empty());
}

fn hands_nowhere() -> (Actuators<FakeDesk, FakePointer>, Shared) {
    hands(FakeDesk::default(), false)
}

#[test]
fn with_real_mouse_hid_is_the_last_resort_and_is_recorded() {
    let desk = FakeDesk {
        under: spot(None),
        declines: vec!["click"],
        ..FakeDesk::default()
    };
    let (mut hands, log) = hands(desk, true);
    assert_eq!(
        hands.perform(&click(), &screenshot()).unwrap(),
        Handled::By(Actuator::Hid)
    );
    assert_eq!(
        log.borrow().done,
        ["hid Click at 700, 250 Some(Point { x: 1401.0, y: 501.0 })"]
    );
}
