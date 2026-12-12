use super::{Pick, draw::tick};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2_app_kit::NSWorkspace;
use std::{
    cell::Cell,
    error::Error,
    time::{Duration, Instant},
};

pub(crate) fn front_bundle(app: &str) -> Option<String> {
    let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let id = front.bundleIdentifier()?.to_string();
    (id == app
        || front
            .localizedName()
            .is_some_and(|name| name.to_string() == app))
    .then_some(id)
}

pub(crate) fn in_front(app: &str) -> bool {
    front_bundle(app).is_some()
}

pub(crate) fn frontmost(app_id: &str) -> bool {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.bundleIdentifier())
        .is_some_and(|id| id.to_string() == app_id)
}

pub(crate) fn hold_keys(app_id: &str, all: bool) -> Result<Pick, Box<dyn Error>> {
    let response = Cell::new(None);
    let start = Instant::now();
    let expired = || start.elapsed() >= Duration::from_secs(15);
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagSecondaryFn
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
            if response.get().is_some() || expired() {
                return CallbackResult::Keep;
            }
            let key = (matches!(kind, CGEventType::KeyDown)
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0)
                .then(|| event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE));
            let held = event.get_flags() & modifiers;
            let enter = |code| {
                code == i64::from(KeyCode::RETURN) || code == i64::from(KeyCode::ANSI_KEYPAD_ENTER)
            };
            let pick = match key {
                Some(code)
                    if code == i64::from(KeyCode::TAB) && held.is_empty() && frontmost(app_id) =>
                {
                    Pick::Primary
                }
                Some(code)
                    if all
                        && enter(code)
                        && held == CGEventFlags::CGEventFlagCommand
                        && frontmost(app_id) =>
                {
                    Pick::All
                }
                Some(code)
                    if code == i64::from(KeyCode::ESCAPE)
                        && held.is_empty()
                        && frontmost(app_id) =>
                {
                    Pick::Dismissed
                }
                _ => Pick::Interrupted,
            };
            response.set(Some(pick));
            if matches!(pick, Pick::Primary | Pick::All) {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
        || {
            while !expired() {
                tick(0.03);
                if let Some(answer) = response.get() {
                    return answer;
                }
                if !frontmost(app_id) {
                    return Pick::Interrupted;
                }
            }
            Pick::TimedOut
        },
    );
    result.map_err(|_| "Allow Accessibility for Carry to handle Tab".into())
}
