use super::{Card, LINE_CHARS, TITLE_CHARS, TITLE_ROWS, Tone, WIDTH, clip, wrap};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSFont, NSPanel, NSScreen, NSTextField,
    NSView, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSRunLoop, NSSize, NSString};

pub(crate) fn rgb(red: f64, green: f64, blue: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.)
}

fn text_field(text: &str, size: f64, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(size, 0.23)));
    label
}

pub(crate) fn fits(text: &str, width: f64, size: f64, mtm: MainThreadMarker) -> bool {
    let label = text_field(text, size, mtm);
    label.sizeToFit();
    label.frame().size.width <= width
}

pub(crate) fn label(
    view: &NSView,
    text: &str,
    frame: NSRect,
    size: f64,
    color: &NSColor,
    mtm: MainThreadMarker,
) {
    let label = text_field(text, size, mtm);
    label.setTextColor(Some(color));
    label.setFrame(frame);
    view.addSubview(&label);
}

pub(crate) fn panel(anchor: NSPoint, card: &Card, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let title = wrap(&card.title, TITLE_CHARS, TITLE_ROWS);
    let rows = title.len().max(1) - 1 + card.items.len() + card.lines.len();
    let height = 46. + 18. * rows as f64;
    let screen = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
    let origin = NSPoint::new(anchor.x - WIDTH / 2., screen - anchor.y - height);
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::new(origin, NSSize::new(WIDTH, height)),
        NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setLevel(NSFloatingWindowLevel);
    panel.setHidesOnDeactivate(false);
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    let view = panel.contentView().unwrap();
    view.setWantsLayer(true);
    let layer: Retained<objc2_quartz_core::CALayer> = view.layer().unwrap();
    layer.setCornerRadius(15.);
    let dark = NSColor::colorWithSRGBRed_green_blue_alpha(0.09, 0.1, 0.14, 0.98);
    layer.setBackgroundColor(Some(&dark.CGColor()));
    layer.setBorderWidth(1.);
    layer.setBorderColor(Some(&NSColor::darkGrayColor().CGColor()));
    let accent = match card.tone {
        Tone::Offer | Tone::Preview | Tone::Done => rgb(0.52, 0.79, 1.),
        Tone::Ask | Tone::Problem => rgb(0.98, 0.75, 0.3),
    };
    let muted = rgb(0.64, 0.67, 0.74);
    let top = height - 34.;
    label(
        &view,
        "✦",
        NSRect::new(NSPoint::new(15., top), NSSize::new(22., 22.)),
        18.,
        &accent,
        mtm,
    );
    for (i, row) in title.iter().enumerate() {
        label(
            &view,
            row,
            NSRect::new(
                NSPoint::new(41., top - 18. * i as f64),
                NSSize::new(WIDTH - 110., 20.),
            ),
            14.,
            &NSColor::whiteColor(),
            mtm,
        );
    }
    label(
        &view,
        card.badge,
        NSRect::new(NSPoint::new(WIDTH - 62., top), NSSize::new(53., 20.)),
        13.,
        &accent,
        mtm,
    );
    let bright = rgb(0.88, 0.9, 0.95);
    let first = top - 20. - 18. * (title.len().max(1) - 1) as f64;
    let rows = card
        .items
        .iter()
        .map(|item| (item, &bright))
        .chain(card.lines.iter().map(|line| (line, &muted)));
    for (i, (text, color)) in rows.enumerate() {
        let text = if card.tone == Tone::Preview && i < card.items.len() {
            text.clone()
        } else {
            clip(text, LINE_CHARS)
        };
        label(
            &view,
            &text,
            NSRect::new(
                NSPoint::new(41., first - 18. * i as f64),
                NSSize::new(WIDTH - 56., 17.),
            ),
            12.,
            color,
            mtm,
        );
    }
    panel.orderFrontRegardless();
    panel
}

pub(crate) fn tick(seconds: f64) {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
}

pub(crate) fn linger(panels: Vec<Retained<NSPanel>>, seconds: f64) {
    tick(seconds);
    for panel in &panels {
        panel.orderOut(None);
    }
}

pub(crate) fn show(anchor: NSPoint, card: &Card, seconds: f64, mtm: MainThreadMarker) {
    let panel = panel(anchor, card, mtm);
    tick(seconds);
    panel.orderOut(None);
}
