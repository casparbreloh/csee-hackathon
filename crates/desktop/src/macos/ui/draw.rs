use carry_desktop::marker::Rect;
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSFont, NSPanel, NSScreen, NSTextField,
    NSView, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSRunLoop, NSSize, NSString};

pub(crate) fn rgb(red: f64, green: f64, blue: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.)
}

pub(crate) fn hex(code: u32) -> Retained<NSColor> {
    let channel = |shift: u32| f64::from((code >> shift) & 0xff) / 255.;
    rgb(channel(16), channel(8), channel(0))
}

pub(crate) fn text_field(
    text: &str,
    font: &NSFont,
    mtm: MainThreadMarker,
) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(font));
    label
}

pub(crate) fn width(text: &str, font: &NSFont, mtm: MainThreadMarker) -> f64 {
    let label = text_field(text, font, mtm);
    label.sizeToFit();
    label.frame().size.width
}

pub(crate) fn label(
    view: &NSView,
    text: &str,
    frame: NSRect,
    size: f64,
    color: &NSColor,
    mtm: MainThreadMarker,
) {
    let label = text_field(text, &NSFont::systemFontOfSize_weight(size, 0.23), mtm);
    label.setTextColor(Some(color));
    label.setFrame(frame);
    view.addSubview(&label);
}

pub(crate) fn screen_height(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm).objectAtIndex(0).frame().size.height
}

pub(crate) fn displays(mtm: MainThreadMarker) -> Vec<Rect> {
    let screens = NSScreen::screens(mtm);
    let height = screens.objectAtIndex(0).frame().size.height;
    screens
        .iter()
        .map(|screen| {
            let frame = screen.frame();
            Rect {
                x: frame.origin.x,
                y: frame.origin.y,
                width: frame.size.width,
                height: frame.size.height,
            }
            .flipped(height)
        })
        .collect()
}

pub(crate) fn screen(mtm: MainThreadMarker) -> Rect {
    let size = NSScreen::screens(mtm).objectAtIndex(0).frame().size;
    Rect {
        x: 0.,
        y: 0.,
        width: size.width,
        height: size.height,
    }
}

pub(crate) fn frame(x: f64, y: f64, width: f64, height: f64, mtm: MainThreadMarker) -> NSRect {
    NSRect::new(
        NSPoint::new(x, screen_height(mtm) - y - height),
        NSSize::new(width, height),
    )
}

pub(crate) fn overlay(frame: NSRect, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setLevel(NSFloatingWindowLevel);
    panel.setHidesOnDeactivate(false);
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setHasShadow(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.contentView().unwrap().setWantsLayer(true);
    panel
}

pub(crate) fn tick(seconds: f64) {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
}

pub(crate) fn fade(panels: &[Retained<NSPanel>], seconds: f64) {
    const STEPS: u32 = 8;
    for step in (0..STEPS).rev() {
        for panel in panels {
            panel.setAlphaValue(f64::from(step) / f64::from(STEPS));
        }
        tick(seconds / f64::from(STEPS));
    }
    for panel in panels {
        panel.orderOut(None);
    }
}
