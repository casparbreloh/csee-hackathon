use carry_agent::operator::{
    Act, Actuator, Bounds, Expect, Failure, Handled, Hands, Key, Mark, Observation, Pixel,
};
use carry_desktop::{
    actuate::{Actuators, Desk, Element, Frame, Means, Point, Pointer, Spot, Window},
    marks::{Canvas, MAX_PIXELS, View},
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const SECRET: &str = "fictional-passphrase-7731";
const PID: i32 = 4242;

#[derive(Default)]
struct Log {
    done: Vec<String>,
}

type Shared = Rc<RefCell<Log>>;

#[derive(Default)]
struct FormDesk {
    window: Option<Window<&'static str>>,
    values: BTreeMap<&'static str, String>,
    title: String,
    declines: Vec<&'static str>,
    log: Shared,
}

impl FormDesk {
    fn did(&mut self, means: &'static str, detail: String) -> Result<bool, Failure> {
        if self.declines.contains(&means) {
            return Ok(false);
        }
        self.log.borrow_mut().done.push(format!("{means} {detail}"));
        Ok(true)
    }
}

impl Desk for FormDesk {
    type Handle = &'static str;

    fn at(&mut self, point: Point) -> Option<Spot<&'static str>> {
        self.log
            .borrow_mut()
            .done
            .push(format!("hit test {},{}", point.x, point.y));
        Some(Spot {
            pid: PID,
            element: None,
        })
    }

    fn focused(&mut self) -> Option<Spot<&'static str>> {
        Some(Spot {
            pid: PID,
            element: None,
        })
    }

    fn press(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.did("press", element.to_string())
    }

    fn focus(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.did("focus", element.to_string())
    }

    fn insert(&mut self, element: &&'static str, text: &str) -> Result<bool, Failure> {
        self.did("insert", format!("{element} {text}"))
    }

    fn click(&mut self, pid: i32, point: Point) -> Result<bool, Failure> {
        self.did("click", format!("{pid} {},{}", point.x, point.y))
    }

    fn type_text(&mut self, pid: i32, text: &str) -> Result<bool, Failure> {
        self.did("type", format!("{pid} {text}"))
    }

    fn key(&mut self, pid: i32, key: Key) -> Result<bool, Failure> {
        self.did("key", format!("{pid} {key:?}"))
    }

    fn hid(&mut self, act: &Act, _: Option<Point>) -> Result<bool, Failure> {
        self.did("hid", act.to_string())
    }

    fn window(&mut self) -> Option<Window<&'static str>> {
        self.window.clone()
    }

    fn set_value(&mut self, element: &&'static str, text: &str) -> Result<bool, Failure> {
        let done = self.did("set", format!("{element} {text}"))?;
        if done {
            self.values.insert(element, text.to_owned());
        }
        Ok(done)
    }

    fn select(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.did("select", element.to_string())
    }

    fn raise(&mut self, element: &&'static str) -> Result<bool, Failure> {
        self.did("raise", element.to_string())
    }

    fn read(&mut self, element: &&'static str) -> Option<String> {
        self.values.get(element).cloned()
    }

    fn title(&mut self) -> Option<String> {
        Some(self.title.clone())
    }

    fn app(&mut self) -> Option<String> {
        Some("Carry Requests".into())
    }

    fn activate(&mut self, app: &str) -> Result<bool, Failure> {
        self.did("activate", app.to_owned())
    }

    fn scroll(&mut self, pid: i32, point: Point, lines: i32) -> Result<bool, Failure> {
        self.did("scroll", format!("{pid} {},{} {lines}", point.x, point.y))
    }
}

struct Quiet;

impl Pointer for Quiet {
    fn glide(&mut self, _: Point) {}
    fn click(&mut self, _: Point) {}
    fn typing(&mut self, _: &str, _: Option<Point>) {}
}

fn element(
    handle: &'static str,
    role: &str,
    label: &str,
    value: Option<&str>,
    frame: (f64, f64, f64, f64),
) -> Element<&'static str> {
    Element {
        handle,
        role: role.into(),
        frame: Frame {
            x: frame.0,
            y: frame.1,
            width: frame.2,
            height: frame.3,
        },
        actions: match role {
            "AXButton" | "AXRow" => vec!["AXPress".into()],
            _ => Vec::new(),
        },
        focusable: true,
        insertable: true,
        label: label.into(),
        value: value.map(str::to_owned),
        enabled: true,
    }
}

fn form() -> Window<&'static str> {
    let mut disabled = element(
        "archive",
        "AXButton",
        "Archive",
        None,
        (1300., 560., 80., 24.),
    );
    disabled.enabled = false;
    Window {
        pid: PID,
        app: "Requests".into(),
        title: "Request R-502".into(),
        frame: Frame {
            x: 1000.,
            y: 400.,
            width: 720.,
            height: 260.,
        },
        elements: vec![
            element(
                "caption",
                "AXStaticText",
                "Owner",
                None,
                (1020., 480., 80., 22.),
            ),
            element(
                "owner",
                "AXTextField",
                "Owner",
                Some(""),
                (1110., 480., 230., 24.),
            ),
            element(
                "secret",
                "AXSecureTextField",
                "Passphrase",
                Some(SECRET),
                (1110., 520., 230., 24.),
            ),
            element("save", "AXButton", "Save", None, (1110., 560., 80., 24.)),
            disabled,
            element("group", "AXGroup", "", None, (1000., 440., 720., 200.)),
            element(
                "elsewhere",
                "AXButton",
                "Off window",
                None,
                (200., 100., 80., 24.),
            ),
            element("row", "AXRow", "R-501", None, (1400., 480., 300., 20.)),
            element(
                "other",
                "AXWindow",
                "Request R-501",
                None,
                (40., 300., 720., 260.),
            ),
        ],
    }
}

fn hands(desk: FormDesk, real_mouse: bool) -> (Actuators<FormDesk, Quiet>, Shared) {
    let log = desk.log.clone();
    (Actuators::new(desk, Quiet, (2560., 1440.), real_mouse), log)
}

fn surveyed(real_mouse: bool) -> (Actuators<FormDesk, Quiet>, Shared, Observation) {
    let desk = FormDesk {
        window: Some(form()),
        title: "Request R-502".into(),
        ..FormDesk::default()
    };
    let (mut hands, log) = hands(desk, real_mouse);
    let survey = hands.survey(MAX_PIXELS);
    let view = survey.view.unwrap();
    let frame = Observation {
        width: view.pixels.0,
        height: view.pixels.1,
        app: survey.app,
        title: survey.title,
        marks: survey.marks,
        ..Observation::default()
    };
    (hands, log, frame)
}

#[test]
fn marks_number_the_front_windows_interactive_elements_and_leave_out_secure_disabled_and_hidden_ones()
 {
    let (_, _, frame) = surveyed(false);
    assert_eq!(frame.title, "Request R-502");
    assert_eq!((frame.width, frame.height), (720, 260));
    assert_eq!(
        frame.elements(),
        [
            r#"[1] AXTextField "Owner" = """#,
            r#"[2] AXButton "Save""#,
            r#"[3] AXRow "R-501""#,
            r#"[4] AXWindow "Request R-501""#,
        ]
        .join("\n")
    );
    assert_eq!(
        frame.mark(1).unwrap().frame,
        Bounds {
            x: 110,
            y: 80,
            width: 230,
            height: 24
        }
    );
    assert!(!format!("{:?}", frame.marks).contains(SECRET));
    assert!(!frame.elements().contains("Passphrase"));
}

#[test]
fn a_large_window_is_cropped_to_the_screen_and_scaled_down_to_the_pixel_budget() {
    let view = View::fit(
        Frame {
            x: -100.,
            y: 40.,
            width: 2660.,
            height: 1400.,
        },
        (2560., 1440.),
        MAX_PIXELS,
    )
    .unwrap();
    assert_eq!(view.crop.x, 0.);
    assert_eq!(view.crop.width, 2560.);
    assert_eq!(view.pixels, (1280, 700));
    assert_eq!(view.point(640, 350), Point { x: 1281., y: 741. });
}

#[test]
fn each_id_reaches_its_own_element_through_accessibility() {
    let (mut hands, log, frame) = surveyed(false);
    for act in [
        Act::Set {
            set: 1,
            text: "Sam Rivera".into(),
        },
        Act::Press { press: 2 },
        Act::SelectRow { select_row: 3 },
        Act::Press { press: 4 },
        Act::Focus { focus: 1 },
    ] {
        assert_eq!(
            hands.perform(&act, &frame).unwrap(),
            Handled::By(Actuator::Ax),
            "{act}"
        );
    }
    assert_eq!(
        log.borrow().done,
        [
            "set owner Sam Rivera",
            "press save",
            "select row",
            "raise other",
            "focus owner"
        ]
    );
}

#[test]
fn an_id_that_is_not_on_screen_is_refused_and_nothing_runs() {
    let (mut hands, log, frame) = surveyed(true);
    assert_eq!(
        hands.perform(&Act::Press { press: 9 }, &frame).unwrap(),
        Handled::Refused("no element [9] in this window".into())
    );
    assert_eq!(
        hands.perform(&Act::Press { press: 0 }, &frame).unwrap(),
        Handled::Refused("no element [0] in this window".into())
    );
    assert!(log.borrow().done.is_empty());
}

#[test]
fn a_set_that_accessibility_refuses_focuses_the_field_and_types_to_the_app_process() {
    let mut desk = FormDesk {
        window: Some(form()),
        declines: vec!["set"],
        ..FormDesk::default()
    };
    desk.title = "Request R-502".into();
    let (mut hands, log) = hands(desk, false);
    let survey = hands.survey(MAX_PIXELS);
    let frame = Observation {
        width: 720,
        height: 260,
        marks: survey.marks,
        ..Observation::default()
    };
    let set = Act::Set {
        set: 1,
        text: "Sam Rivera".into(),
    };
    assert_eq!(
        hands.perform(&set, &frame).unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(log.borrow().done, ["focus owner", "type 4242 Sam Rivera"]);
    assert_eq!(hands.steps[0].means, Some(Means::Type(PID)));
}

#[test]
fn a_pixel_click_on_a_marked_element_uses_the_element_and_only_unmarked_pixels_are_clicked() {
    let (mut hands, log, frame) = surveyed(false);
    let on_save = Act::Click {
        click: Pixel { x: 150, y: 170 },
    };
    assert_eq!(
        hands.perform(&on_save, &frame).unwrap(),
        Handled::By(Actuator::Ax)
    );
    let on_canvas = Act::Click {
        click: Pixel { x: 600, y: 240 },
    };
    assert_eq!(
        hands.perform(&on_canvas, &frame).unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(
        log.borrow().done,
        [
            "press save",
            "hit test 1600.5,640.5",
            "click 4242 1600.5,640.5"
        ]
    );
}

#[test]
fn without_accessibility_marks_a_click_falls_back_to_the_pixel_ladder() {
    let (mut hands, log) = hands(FormDesk::default(), false);
    let survey = hands.survey(MAX_PIXELS);
    assert!(survey.marks.is_empty());
    let view = survey.view.unwrap();
    let frame = Observation {
        width: view.pixels.0,
        height: view.pixels.1,
        ..Observation::default()
    };
    assert_eq!(
        hands
            .perform(
                &Act::Click {
                    click: Pixel { x: 100, y: 50 }
                },
                &frame
            )
            .unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(
        log.borrow().done,
        ["hit test 201,101", "click 4242 201,101"]
    );
}

#[test]
fn expectations_read_the_elements_value_and_the_front_window_title_again() {
    let (mut hands, _, frame) = surveyed(false);
    let owner = Expect::Value {
        id: 1,
        value: "Sam Rivera".into(),
    };
    assert_eq!(
        hands.check(&owner, &frame).unwrap(),
        Some("[1] has no readable value".into())
    );
    hands
        .perform(
            &Act::Set {
                set: 1,
                text: "Sam Rivera".into(),
            },
            &frame,
        )
        .unwrap();
    assert_eq!(hands.check(&owner, &frame).unwrap(), None);
    assert_eq!(
        hands
            .check(
                &Expect::Window {
                    window: "request r-502".into()
                },
                &frame
            )
            .unwrap(),
        None
    );
    assert_eq!(
        hands
            .check(
                &Expect::Window {
                    window: "Request R-501".into()
                },
                &frame
            )
            .unwrap(),
        Some("front window is “Request R-502”, expected “Request R-501”".into())
    );
}

#[test]
fn painting_draws_each_marks_box_and_number_and_leaves_the_rest_of_the_image_alone() {
    let (width, height) = (60u32, 40u32);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    let marks = [Mark::new(
        7,
        "AXButton",
        "Save",
        None,
        Bounds {
            x: 20,
            y: 20,
            width: 30,
            height: 12,
        },
    )];
    Canvas {
        rgba: &mut rgba,
        width,
        height,
    }
    .paint(&marks);
    let pixel = |x: u32, y: u32| {
        let at = ((y * width + x) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]]
    };
    assert_eq!(pixel(35, 31), [0xE0, 0x1E, 0x84, 0xFF]);
    assert_eq!(pixel(49, 25), [0xE0, 0x1E, 0x84, 0xFF]);
    assert_eq!(pixel(35, 26), [0, 0, 0, 0]);
    assert_eq!(pixel(5, 5), [0, 0, 0, 0]);
    assert_eq!(pixel(24, 8), [0xFF, 0xFF, 0xFF, 0xFF]);
}

#[test]
fn open_brings_an_app_to_front_and_scroll_wheels_the_marked_element_without_the_real_cursor() {
    let (mut hands, log, frame) = surveyed(false);
    assert_eq!(
        hands
            .perform(
                &Act::Open {
                    open: "Numbers".into()
                },
                &frame
            )
            .unwrap(),
        Handled::By(Actuator::Ax)
    );
    assert_eq!(
        hands
            .perform(&Act::Scroll { scroll: 3, down: 5 }, &frame)
            .unwrap(),
        Handled::By(Actuator::Pid)
    );
    assert_eq!(
        log.borrow().done,
        ["activate Numbers", "scroll 4242 1550,490 5"]
    );
    assert_eq!(
        hands
            .check(
                &Expect::App {
                    app: "Numbers".into()
                },
                &frame
            )
            .unwrap(),
        Some("“Carry Requests” is in front, expected “Numbers”".into())
    );
    assert_eq!(
        hands
            .check(
                &Expect::App {
                    app: "carry requests".into()
                },
                &frame
            )
            .unwrap(),
        None
    );
}
