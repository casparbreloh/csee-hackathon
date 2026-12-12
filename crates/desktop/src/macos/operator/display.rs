use block2::RcBlock;
use carry_agent::operator::{Failure, Mark};
use carry_desktop::marks::{Canvas, View};
use core_graphics::{
    base::kCGImageAlphaPremultipliedLast,
    color_space::CGColorSpace,
    context::CGContext,
    event::{CGKeyCode, KeyCode},
    geometry::{CGPoint as Origin, CGRect as Area, CGSize as Extent},
    image::CGImage as Picture,
};
use foreign_types::ForeignType;
use objc2::{AnyThread, MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSScreen};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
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
    time::Duration,
};

pub(super) fn main_screen(mtm: MainThreadMarker) -> (f64, f64) {
    let size = NSScreen::screens(mtm).objectAtIndex(0).frame().size;
    (size.width, size.height)
}

pub(super) struct Display {
    pub(super) shots: Option<PathBuf>,
    pub(super) frames: usize,
    pub(super) timings: Vec<Duration>,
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

fn capture(view: &View) -> Result<Retained<CGImage>, Failure> {
    let (width, height) = view.pixels;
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
        config.setSourceRect(CGRect::new(
            CGPoint::new(view.crop.x, view.crop.y),
            CGSize::new(view.crop.width, view.crop.height),
        ));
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

fn marked(shot: Retained<CGImage>, view: &View, marks: &[Mark]) -> Result<Vec<u8>, Failure> {
    let (width, height) = view.pixels;
    let picture = unsafe { Picture::from_ptr(Retained::into_raw(shot).cast()) };
    let mut context = CGContext::create_bitmap_context(
        None,
        width as usize,
        height as usize,
        8,
        width as usize * 4,
        &CGColorSpace::create_device_rgb(),
        kCGImageAlphaPremultipliedLast,
    );
    let whole = Area::new(
        &Origin::new(0., 0.),
        &Extent::new(f64::from(width), f64::from(height)),
    );
    context.draw_image(whole, &picture);
    Canvas {
        rgba: context.data(),
        width,
        height,
    }
    .paint(marks);
    let painted = context
        .create_image()
        .ok_or("Could not draw the marks on the screenshot")?;
    let image = unsafe { &*(painted.as_ptr() as *const CGImage) };
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
    let options = NSDictionary::new();
    let data =
        unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &options) }
            .ok_or("Could not encode the screenshot")?;
    Ok(data.to_vec())
}

impl Display {
    pub(super) fn shoot(&mut self, view: &View, marks: &[Mark]) -> Result<Vec<u8>, Failure> {
        let image = marked(capture(view)?, view, marks)?;
        if let Some(shots) = &self.shots {
            fs::create_dir_all(shots)?;
            fs::write(shots.join(format!("step-{:02}.jpg", self.frames)), &image)?;
        }
        self.frames += 1;
        Ok(image)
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
