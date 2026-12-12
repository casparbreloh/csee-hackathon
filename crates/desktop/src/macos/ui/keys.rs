use super::{Pick, draw::tick};
use carry_agent::OfferExit;
use carry_desktop::{
    marker::Keys,
    talk::{Key, Press},
};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2_app_kit::NSWorkspace;
use std::{cell::RefCell, error::Error, time::Instant};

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

pub(crate) fn hold_keys(
    app_id: &str,
    all: bool,
    talk: bool,
    retire: impl FnMut() -> Option<OfferExit>,
) -> Result<Pick, Box<dyn Error>> {
    let keys = RefCell::new(Keys::new(retire));
    let press = RefCell::new(Press::default());
    let start = Instant::now();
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
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let repeat = event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
            if matches!(kind, CGEventType::KeyUp) {
                if !talk || code != i64::from(KeyCode::TAB) {
                    return CallbackResult::Keep;
                }
                return match press.borrow_mut().up(since()) {
                    Some(Key::Tap) => {
                        keys.borrow_mut().intercept(Pick::Primary, start.elapsed());
                        CallbackResult::Drop
                    }
                    Some(Key::Hold) => CallbackResult::Drop,
                    None => CallbackResult::Keep,
                };
            }
            if talk && repeat && code == i64::from(KeyCode::TAB) && press.borrow().pressed() {
                return CallbackResult::Drop;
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
                    if talk && keys.borrow_mut().poll(start.elapsed()).is_none() {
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
            if keys.borrow_mut().intercept(pick, start.elapsed()) {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
        || {
            loop {
                if let Some(answer) = keys.borrow_mut().poll(start.elapsed()) {
                    return answer;
                }
                if press.borrow_mut().held(since()) {
                    keys.borrow_mut().intercept(Pick::Talk, start.elapsed());
                    continue;
                }
                if !frontmost(app_id) {
                    return Pick::Interrupted;
                }
                tick(0.03);
            }
        },
    );
    result.map_err(|_| "Allow Accessibility for Carry to handle Tab".into())
}
