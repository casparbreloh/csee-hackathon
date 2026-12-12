use agent_desktop_core::{AccessibilityNode, Deadline, ObservationOps, TreeOptions, WindowFilter};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::operator::{Act, Failure, Hands, Key, Observation, Screen};
use core_graphics::{
    event::{CGEvent, CGEventTapLocation, CGEventType, CGKeyCode, CGMouseButton, KeyCode},
    event_source::{CGEventSource, CGEventSourceStateID},
    geometry::CGPoint,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSScreen, NSWorkspace};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const WIDTH: u32 = 1280;
const ELEMENTS: usize = 160;

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub(super) points: (f64, f64),
    pub(super) pixels: (u32, u32),
}

impl Geometry {
    pub(super) fn main(mtm: MainThreadMarker) -> Self {
        let size = NSScreen::screens(mtm).objectAtIndex(0).frame().size;
        let height = (f64::from(WIDTH) * size.height / size.width).round() as u32;
        Self {
            points: (size.width, size.height),
            pixels: (WIDTH, height),
        }
    }

    fn scale(&self) -> f64 {
        self.points.0 / f64::from(self.pixels.0)
    }

    fn point(&self, x: i64, y: i64) -> CGPoint {
        let scale = self.scale();
        CGPoint::new((x as f64 + 0.5) * scale, (y as f64 + 0.5) * scale)
    }
}

pub(super) struct Display {
    pub(super) geometry: Geometry,
    pub(super) shots: Option<PathBuf>,
    pub(super) frames: usize,
    pub(super) timings: Vec<Duration>,
}

fn run(program: &str, args: &[&str]) -> Result<(), Failure> {
    let status = Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(format!("{program} failed with {status}").into());
    }
    Ok(())
}

fn label(node: &AccessibilityNode) -> Option<String> {
    let identity = &node.identity;
    [&identity.value, &identity.name, &identity.description]
        .into_iter()
        .flatten()
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|text| !text.is_empty())
        .map(|text| text.chars().take(60).collect())
}

impl Display {
    fn elements(&self, node: &AccessibilityNode, lines: &mut Vec<String>) {
        if lines.len() >= ELEMENTS {
            return;
        }
        if let (Some(bounds), Some(text)) = (node.presentation.bounds, label(node))
            && bounds.width > 0.
            && bounds.height > 0.
        {
            let scale = self.geometry.scale();
            let x = ((bounds.x + bounds.width / 2.) / scale).round();
            let y = ((bounds.y + bounds.height / 2.) / scale).round();
            let (width, height) = self.geometry.pixels;
            if (0. ..f64::from(width)).contains(&x) && (0. ..f64::from(height)).contains(&y) {
                lines.push(format!("{} \"{text}\" center {x}, {y}", node.role));
            }
        }
        for child in &node.children {
            self.elements(child, lines);
        }
    }

    fn accessibility(&self) -> String {
        let Some(app) = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .and_then(|app| app.bundleIdentifier())
            .map(|id| id.to_string())
        else {
            return String::new();
        };
        let filter = WindowFilter {
            app: Some(app.clone()),
            focused_only: true,
        };
        let desktop = MacOSAdapter::new();
        let Ok(deadline) = Deadline::after(1500) else {
            return String::new();
        };
        let Some(window) = desktop
            .list_windows(&filter, deadline)
            .ok()
            .and_then(|windows| windows.into_iter().next())
        else {
            return format!("frontmost app {app}, no focused window");
        };
        let options = TreeOptions {
            include_bounds: true,
            max_depth: 30,
            ..TreeOptions::default()
        };
        let Ok(deadline) = Deadline::after(1500) else {
            return String::new();
        };
        let mut lines = vec![format!("frontmost app {app}, window \"{}\"", window.title)];
        if let Ok(tree) = desktop.get_tree(&window, &options, deadline) {
            self.elements(&tree, &mut lines);
        }
        lines.join("\n")
    }
}

impl Screen for Display {
    fn observe(&mut self) -> Result<Observation, Failure> {
        let start = Instant::now();
        let folder = tempfile::tempdir()?;
        let full = folder.path().join("screen.png");
        let small = folder.path().join("screen.jpg");
        let (full_path, small_path) = (full.to_string_lossy(), small.to_string_lossy());
        run("screencapture", &["-x", "-C", "-t", "png", &full_path])?;
        let width = self.geometry.pixels.0.to_string();
        run(
            "sips",
            &[
                "-Z",
                &width,
                "-s",
                "format",
                "jpeg",
                "-s",
                "formatOptions",
                "80",
                &full_path,
                "--out",
                &small_path,
            ],
        )?;
        let image = fs::read(&small)?;
        if let Some(shots) = &self.shots {
            fs::create_dir_all(shots)?;
            fs::write(shots.join(format!("step-{:02}.jpg", self.frames)), &image)?;
        }
        self.frames += 1;
        let text = self.accessibility();
        self.timings.push(start.elapsed());
        Ok(Observation {
            image,
            width: self.geometry.pixels.0,
            height: self.geometry.pixels.1,
            text,
        })
    }
}

pub(super) struct Mouse {
    pub(super) geometry: Geometry,
}

fn source() -> Result<CGEventSource, Failure> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| "Could not create an input source".into())
}

fn post(event: Result<CGEvent, ()>) -> Result<(), Failure> {
    event
        .map_err(|_| -> Failure { "Could not create an input event".into() })?
        .post(CGEventTapLocation::HID);
    thread::sleep(Duration::from_millis(30));
    Ok(())
}

fn keycode(key: Key) -> CGKeyCode {
    match key {
        Key::Return => KeyCode::RETURN,
        Key::Tab => KeyCode::TAB,
        Key::Delete => KeyCode::DELETE,
        Key::Up => KeyCode::UP_ARROW,
        Key::Down => KeyCode::DOWN_ARROW,
        Key::Left => KeyCode::LEFT_ARROW,
        Key::Right => KeyCode::RIGHT_ARROW,
    }
}

impl Hands for Mouse {
    fn perform(&mut self, act: &Act, _: &Observation) -> Result<(), Failure> {
        match act {
            Act::Click { x, y } => {
                let point = self.geometry.point(*x, *y);
                for kind in [
                    CGEventType::MouseMoved,
                    CGEventType::LeftMouseDown,
                    CGEventType::LeftMouseUp,
                ] {
                    post(CGEvent::new_mouse_event(
                        source()?,
                        kind,
                        point,
                        CGMouseButton::Left,
                    ))?;
                }
            }
            Act::Type { text } => {
                let units: Vec<u16> = text.encode_utf16().collect();
                for chunk in units.chunks(16) {
                    for down in [true, false] {
                        let event = CGEvent::new_keyboard_event(source()?, 0, down)
                            .map_err(|_| -> Failure { "Could not create a key event".into() })?;
                        event.set_string_from_utf16_unchecked(chunk);
                        post(Ok(event))?;
                    }
                }
            }
            Act::Key { name } => {
                for down in [true, false] {
                    post(CGEvent::new_keyboard_event(source()?, keycode(*name), down))?;
                }
            }
            Act::Done => {}
        }
        thread::sleep(Duration::from_millis(350));
        Ok(())
    }
}

unsafe extern "C" {
    fn CGEventSourceKeyState(state: i32, key: CGKeyCode) -> bool;
}

pub(super) fn escape_watch() -> Arc<AtomicBool> {
    let pressed = Arc::new(AtomicBool::new(false));
    let flag = pressed.clone();
    thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            if unsafe { CGEventSourceKeyState(0, KeyCode::ESCAPE) } {
                flag.store(true, Ordering::Relaxed);
            }
            thread::sleep(Duration::from_millis(10));
        }
    });
    pressed
}
