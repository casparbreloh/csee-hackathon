use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSFont, NSPanel, NSScreen, NSTextField,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSRunLoop, NSSize, NSString};
use std::{
    cell::Cell,
    error::Error,
    time::{Duration, Instant},
};

fn panel(anchor: NSPoint, text: &str, badge: &str, mtm: MainThreadMarker) -> Retained<NSPanel> {
    let height = NSScreen::screens(mtm).objectAtIndex(0).frame().size.height;
    let origin = NSPoint::new(anchor.x - 174., height - anchor.y - 46.);
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::new(origin, NSSize::new(348., 46.)),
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
    let blue = NSColor::colorWithSRGBRed_green_blue_alpha(0.52, 0.79, 1., 1.);
    for (title, x, width, size, color) in [
        ("✦", 15., 22., 18., blue.clone()),
        (text, 41., 242., 14., NSColor::whiteColor()),
        (badge, 289., 53., 13., blue),
    ] {
        let label = NSTextField::labelWithString(&NSString::from_str(title), mtm);
        label.setFont(Some(&NSFont::systemFontOfSize_weight(size, 0.23)));
        label.setTextColor(Some(&color));
        label.setFrame(NSRect::new(NSPoint::new(x, 12.), NSSize::new(width, 20.)));
        view.addSubview(&label);
    }
    panel.orderFrontRegardless();
    panel
}

fn tick(seconds: f64) {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
}

pub(super) fn receipt(anchor: NSPoint, message: &str, verified: bool, mtm: MainThreadMarker) {
    let panel = panel(anchor, message, if verified { "✓" } else { "!" }, mtm);
    tick(2.5);
    panel.orderOut(None);
}

fn frontmost(app_id: &str) -> bool {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.bundleIdentifier())
        .is_some_and(|id| id.to_string() == app_id)
}

pub(super) fn accept(
    app_id: &str,
    anchor: NSPoint,
    title: &str,
    mtm: MainThreadMarker,
) -> Result<bool, Box<dyn Error>> {
    let accepted = Cell::new(None);
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagShift;
    let panel = panel(anchor, title, "Tab ⇥", mtm);
    let result = CGEventTap::with_enabled(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::ScrollWheel,
        ],
        |_, kind, event| {
            if accepted.get().is_some() {
                return CallbackResult::Keep;
            }
            let tab = matches!(kind, CGEventType::KeyDown)
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE)
                    == i64::from(KeyCode::TAB)
                && !event.get_flags().intersects(modifiers)
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0
                && frontmost(app_id);
            accepted.set(Some(tab));
            if tab {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
        || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(15) {
                tick(0.03);
                if let Some(answer) = accepted.get() {
                    return answer;
                }
                if !frontmost(app_id) {
                    break;
                }
            }
            false
        },
    );
    panel.orderOut(None);
    result.map_err(|_| "Allow Accessibility for Carry to handle Tab".into())
}
