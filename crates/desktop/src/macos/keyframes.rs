use block2::RcBlock;
use carry_observation::{changes::ChangeApp, demonstrations::Keyframes};
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImageCompressionFactor};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSDictionary, NSError, NSNumber};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};
use std::{sync::mpsc, time::Duration};

const WIDTH: f64 = 1280.;
const QUALITY: f64 = 0.6;
const WAIT: Duration = Duration::from_secs(3);

pub(super) struct WindowShots;

struct Sendable<T>(T);

unsafe impl<T> Send for Sendable<T> {}

impl Keyframes for WindowShots {
    fn capture(&mut self, app: &ChangeApp, window: Option<&str>) -> Option<Vec<u8>> {
        let bundle = app.bundle_id.as_deref()?;
        let content = shareable(true)?;
        let target = pick(&content, bundle, window)?;
        let frame = unsafe { target.frame() };
        let (width, height) = (frame.size.width, frame.size.height);
        if width < 1. || height < 1. {
            return None;
        }
        let scale = (WIDTH / width).min(2.);
        let filter = unsafe {
            SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &target)
        };
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth((width * scale).round().min(WIDTH) as usize);
            config.setHeight((height * scale).round() as usize);
            config.setShowsCursor(false);
        }
        let image = shot(&filter, &config)?;
        jpeg(&image)
    }
}

fn pick(
    content: &SCShareableContent,
    bundle: &str,
    title: Option<&str>,
) -> Option<Retained<SCWindow>> {
    let windows: Vec<Retained<SCWindow>> = unsafe { content.windows() }
        .iter()
        .filter(|window| unsafe { window.windowLayer() } == 0 && unsafe { window.isOnScreen() })
        .filter(|window| {
            unsafe { window.owningApplication() }
                .is_some_and(|owner| unsafe { owner.bundleIdentifier() }.to_string() == bundle)
        })
        .collect();
    let titled = |window: &Retained<SCWindow>| unsafe { window.title() }.map(|t| t.to_string());
    title
        .and_then(|title| {
            windows
                .iter()
                .find(|window| titled(window).as_deref() == Some(title))
                .or_else(|| {
                    windows.iter().find(|window| {
                        titled(window)
                            .is_some_and(|name| !name.is_empty() && title.starts_with(&name))
                    })
                })
        })
        .or_else(|| windows.first())
        .cloned()
}

pub(super) fn shareable(without_desktop: bool) -> Option<Retained<SCShareableContent>> {
    let (sender, receiver) = mpsc::channel();
    let block = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
        let _ = sender.send(Sendable(unsafe { Retained::retain(content) }));
    });
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            without_desktop, true, &block,
        )
    };
    receiver.recv_timeout(WAIT).ok()?.0
}

pub(super) fn shot(
    filter: &SCContentFilter,
    config: &SCStreamConfiguration,
) -> Option<Retained<CGImage>> {
    let (sender, receiver) = mpsc::channel();
    let block = RcBlock::new(move |image: *mut CGImage, _: *mut NSError| {
        let _ = sender.send(Sendable(unsafe { Retained::retain(image) }));
    });
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            filter,
            config,
            Some(&block),
        )
    };
    receiver.recv_timeout(WAIT).ok()?.0
}

pub(super) fn jpeg(image: &CGImage) -> Option<Vec<u8>> {
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
    let quality = NSNumber::new_f64(QUALITY);
    let value: &AnyObject = &quality;
    let options = NSDictionary::from_slices(&[unsafe { NSImageCompressionFactor }], &[value]);
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::JPEG, &options)
    }?;
    Some(data.to_vec())
}
