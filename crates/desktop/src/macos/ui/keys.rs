use super::{Pick, draw::tick};
use carry_desktop::talk::{Key, Press};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2_app_kit::NSWorkspace;
use std::{
    cell::{Cell, RefCell},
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

pub(crate) fn hold_keys(app_id: &str, all: bool, talk: bool) -> Result<Pick, Box<dyn Error>> {
    let response = Cell::new(None);
    let press = RefCell::new(Press::default());
    let start = Instant::now();
    let expired = || start.elapsed() >= Duration::from_secs(15);
    let since = || start.elapsed().as_millis() as u64;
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
            CGEventType::KeyUp,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::ScrollWheel,
        ],
        |_, kind, event| {
            if response.get().is_some() || expired() {
                return CallbackResult::Keep;
            }
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let tab = code == i64::from(KeyCode::TAB);
            let repeat = event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
            if talk && tab {
                match kind {
                    CGEventType::KeyUp => {
                        return match press.borrow_mut().up(since()) {
                            Some(Key::Tap) => {
                                response.set(Some(Pick::Primary));
                                CallbackResult::Drop
                            }
                            Some(Key::Hold) => CallbackResult::Drop,
                            None => CallbackResult::Keep,
                        };
                    }
                    CGEventType::KeyDown if repeat && press.borrow().pressed() => {
                        return CallbackResult::Drop;
                    }
                    _ => {}
                }
            }
            if matches!(kind, CGEventType::KeyUp) {
                return CallbackResult::Keep;
            }
            let key = (matches!(kind, CGEventType::KeyDown) && !repeat).then_some(code);
            let held = event.get_flags() & modifiers;
            let enter = |code| {
                code == i64::from(KeyCode::RETURN) || code == i64::from(KeyCode::ANSI_KEYPAD_ENTER)
            };
            let pick = match key {
                Some(code)
                    if code == i64::from(KeyCode::TAB) && held.is_empty() && frontmost(app_id) =>
                {
                    if talk {
                        press.borrow_mut().down(since());
                        return CallbackResult::Drop;
                    }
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
                tick(0.02);
                if let Some(answer) = response.get() {
                    return answer;
                }
                if press.borrow_mut().held(since()) {
                    return Pick::Talk;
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
