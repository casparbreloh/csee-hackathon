use super::{Bounds, Demo, Numbers, SheetWindow, Snapshot, front_sheet};
use crate::macos::{
    keyframes::{shareable, shot},
    ui,
};
use carry_desktop::locate::grid_frame;
use core_graphics::{
    base::kCGImageAlphaPremultipliedLast,
    color_space::CGColorSpace,
    context::CGContext,
    geometry::{CGPoint, CGRect, CGSize},
    image::CGImage,
};
use foreign_types::ForeignType;
use objc2::{AnyThread, rc::Retained};
use objc2_screen_capture_kit::{SCContentFilter, SCStreamConfiguration};

unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

pub(super) fn measure(snapshot: &Snapshot, selected: Option<&SheetWindow>) -> Option<Bounds> {
    let window = front_sheet()?;
    let bounds = window.bounds;
    if selected.is_some_and(|expected| expected != &window)
        || snapshot.window != Some(bounds)
        || !ui::frontmost(Numbers::APP)
        || !unsafe { CGPreflightScreenCaptureAccess() }
    {
        return None;
    }
    let (w, h) = (
        bounds.width.round() as usize,
        bounds.height.round() as usize,
    );
    if w.checked_mul(h)? > 16_777_216 || w == 0 || h == 0 {
        return None;
    }
    let content = shareable(true)?;
    let target = unsafe { content.windows() }
        .iter()
        .find(|win| unsafe { win.windowID() } == window.number)?;
    let filter = unsafe {
        SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &target)
    };
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setWidth(w);
        config.setHeight(h);
        config.setIgnoreShadowsSingleWindow(true);
        config.setShowsCursor(false);
    }
    let image = shot(&filter, &config)?;
    let image = unsafe { CGImage::from_ptr(Retained::into_raw(image).cast()) };
    let mut surface = CGContext::create_bitmap_context(
        None,
        w,
        h,
        8,
        w * 4,
        &CGColorSpace::create_device_rgb(),
        kCGImageAlphaPremultipliedLast,
    );
    surface.draw_image(
        CGRect::new(&CGPoint::new(0., 0.), &CGSize::new(w as f64, h as f64)),
        &image,
    );
    let frame = grid_frame(surface.data(), w, h, &snapshot.widths, &snapshot.heights)?;
    (front_sheet()? == window && ui::frontmost(Numbers::APP)).then_some(frame)
}
