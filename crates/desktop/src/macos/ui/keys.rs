use super::{
    Card, Pick,
    draw::{panel, tick},
};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSPanel, NSWorkspace};
use objc2_foundation::NSPoint;
use std::{
    cell::Cell,
    error::Error,
    time::{Duration, Instant},
};

pub(crate) fn frontmost(app_id: &str) -> bool {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.bundleIdentifier())
        .is_some_and(|id| id.to_string() == app_id)
}

pub(crate) fn accept(
    app_id: &str,
    anchor: NSPoint,
    card: &Card,
    alternative: bool,
    mtm: MainThreadMarker,
) -> Result<Option<Pick>, Box<dyn Error>> {
    hold(app_id, vec![panel(anchor, card, mtm)], alternative)
}

pub(crate) fn hold(
    app_id: &str,
    panels: Vec<Retained<NSPanel>>,
    alternative: bool,
) -> Result<Option<Pick>, Box<dyn Error>> {
    hold_keys(app_id, panels, alternative, false)
}

pub(crate) fn hold_keys(
    app_id: &str,
    panels: Vec<Retained<NSPanel>>,
    alternative: bool,
    all: bool,
) -> Result<Option<Pick>, Box<dyn Error>> {
    let accepted: Cell<Option<Option<Pick>>> = Cell::new(None);
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagShift;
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
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let fresh = matches!(kind, CGEventType::KeyDown)
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0
                && frontmost(app_id);
            let tab = fresh && code == i64::from(KeyCode::TAB);
            let enter = fresh
                && (code == i64::from(KeyCode::RETURN)
                    || code == i64::from(KeyCode::ANSI_KEYPAD_ENTER));
            let held = event.get_flags() & modifiers;
            let pick = match (tab, enter, held) {
                (true, _, held) if held.is_empty() => Some(Pick::Primary),
                (true, _, held) if alternative && held == CGEventFlags::CGEventFlagAlternate => {
                    Some(Pick::Alternative)
                }
                (_, true, held) if all && held == CGEventFlags::CGEventFlagCommand => {
                    Some(Pick::All)
                }
                _ => None,
            };
            accepted.set(Some(pick));
            if pick.is_some() {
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
            None
        },
    );
    for panel in &panels {
        panel.orderOut(None);
    }
    result.map_err(|_| "Allow Accessibility for Carry to handle Tab".into())
}
