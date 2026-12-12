use agent_desktop_core::{AccessibilityNode, Deadline, ObservationOps, TreeOptions, WindowFilter};
use agent_desktop_macos::MacOSAdapter;
use block2::RcBlock;
use carry_agent::operator::{Failure, Observation, Screen};
use core_graphics::event::{CGKeyCode, KeyCode};
use objc2::{AnyThread, MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSScreen, NSWorkspace};
use objc2_core_graphics::{CGImage, CGMainDisplayID};
use objc2_foundation::{NSArray, NSDictionary, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use std::{
    fs,
    path::PathBuf,
    process,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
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
}

pub(super) struct Display {
    pub(super) geometry: Geometry,
    pub(super) shots: Option<PathBuf>,
    pub(super) frames: usize,
    pub(super) timings: Vec<Duration>,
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

struct Sendable<T>(T);

unsafe impl<T> Send for Sendable<T> {}

const WAIT: Duration = Duration::from_secs(5);

fn shareable() -> Result<Retained<SCShareableContent>, Failure> {
    let (sender, receiver) = mpsc::channel();
    let block = RcBlock::new(
        move |content: *mut SCShareableContent, error: *mut NSError| {
            let reply = unsafe { Retained::retain(content) }.ok_or_else(|| {
                unsafe { error.as_ref() }
                    .map(|error| error.localizedDescription().to_string())
                    .unwrap_or_else(|| "no shareable content".into())
            });
            let _ = sender.send(Sendable(reply));
        },
    );
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            false, true, &block,
        )
    };
    let Sendable(reply) = receiver
        .recv_timeout(WAIT)
        .map_err(|_| "Screen capture did not answer. Check Screen Recording access.")?;
    Ok(reply.map_err(|why| format!("Screen capture is unavailable: {why}"))?)
}

fn capture(width: u32, height: u32) -> Result<Retained<CGImage>, Failure> {
    let content = shareable()?;
    let main = CGMainDisplayID();
    let displays = unsafe { content.displays() };
    let display = displays
        .iter()
        .find(|display| unsafe { display.displayID() } == main)
        .ok_or("The main display is not available for capture")?;
    let own = process::id() as i32;
    let carry: Vec<Retained<SCWindow>> = unsafe { content.windows() }
        .iter()
        .filter(|window| {
            unsafe { window.owningApplication() }
                .is_some_and(|app| unsafe { app.processID() } == own)
        })
        .collect();
    let filter = unsafe {
        SCContentFilter::initWithDisplay_excludingWindows(
            SCContentFilter::alloc(),
            &display,
            &NSArray::from_retained_slice(&carry),
        )
    };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(width as usize);
        config.setHeight(height as usize);
        config.setShowsCursor(false);
    }
    let (sender, receiver) = mpsc::channel();
    let block = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
        let reply = unsafe { Retained::retain(image) }.ok_or_else(|| {
            unsafe { error.as_ref() }
                .map(|error| error.localizedDescription().to_string())
                .unwrap_or_else(|| "no image".into())
        });
        let _ = sender.send(Sendable(reply));
    });
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &config,
            Some(&block),
        )
    };
    let Sendable(reply) = receiver
        .recv_timeout(WAIT)
        .map_err(|_| "Screenshot timed out")?;
    Ok(reply.map_err(|why| format!("Screenshot failed: {why}"))?)
}

fn jpeg(image: &CGImage) -> Result<Vec<u8>, Failure> {
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
    let options = NSDictionary::new();
    let data =
        unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &options) }
            .ok_or("Could not encode the screenshot")?;
    Ok(data.to_vec())
}

impl Screen for Display {
    fn observe(&mut self) -> Result<Observation, Failure> {
        let start = Instant::now();
        let (width, height) = self.geometry.pixels;
        let shot = capture(width, height)?;
        let image = jpeg(&shot)?;
        if let Some(shots) = &self.shots {
            fs::create_dir_all(shots)?;
            fs::write(shots.join(format!("step-{:02}.jpg", self.frames)), &image)?;
        }
        self.frames += 1;
        let text = self.accessibility();
        self.timings.push(start.elapsed());
        Ok(Observation {
            image,
            width,
            height,
            text,
        })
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
