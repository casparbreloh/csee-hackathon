use super::{Pick, draw::tick};
use carry_agent::OfferExit;
use carry_desktop::marker::{Input, Keys, Point};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2_app_kit::{NSEvent, NSWorkspace};
use std::{
    cell::{Cell, RefCell},
    error::Error,
    time::Instant,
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

pub(crate) fn pointer() -> Option<Point> {
    let point = NSEvent::mouseLocation();
    (NSEvent::pressedMouseButtons() == 0).then_some((point.x, point.y))
}

fn input(
    kind: CGEventType,
    code: i64,
    flags: CGEventFlags,
    repeat: bool,
    pressed: bool,
    all: bool,
) -> Option<Input> {
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagSecondaryFn
        | CGEventFlags::CGEventFlagShift;
    let held = flags & modifiers;
    let tab = code == i64::from(KeyCode::TAB);
    let enter = code == i64::from(KeyCode::RETURN) || code == i64::from(KeyCode::ANSI_KEYPAD_ENTER);
    Some(match kind {
        CGEventType::FlagsChanged if !pressed || held.is_empty() => return None,
        CGEventType::KeyUp if !tab || !pressed => return None,
        CGEventType::KeyUp if held.is_empty() && !repeat => Input::TabUp,
        CGEventType::KeyDown if repeat || pressed => Input::Interrupt,
        CGEventType::KeyDown if tab && held.is_empty() => Input::TabDown,
        CGEventType::KeyDown if all && enter && held == CGEventFlags::CGEventFlagCommand => {
            Input::All
        }
        CGEventType::KeyDown if code == i64::from(KeyCode::ESCAPE) && held.is_empty() => {
            Input::Dismiss
        }
        _ => Input::Interrupt,
    })
}

pub(crate) fn hold_keys(
    all: bool,
    talk: bool,
    retire: impl FnMut() -> Option<OfferExit>,
) -> Result<(Pick, Option<Point>), Box<dyn Error>> {
    let keys = RefCell::new(Keys::new(talk, retire));
    let start = Instant::now();
    let origin = Cell::new(None);
    let result = CGEventTap::with_enabled(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::KeyUp,
            CGEventType::FlagsChanged,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::ScrollWheel,
        ],
        |_, kind, event| {
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let repeat = event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
            let Some(input) = input(
                kind,
                code,
                event.get_flags(),
                repeat,
                keys.borrow().pressed(),
                all,
            ) else {
                return CallbackResult::Keep;
            };
            let sampled = (input == Input::TabDown).then(pointer);
            if keys.borrow_mut().intercept(input, start.elapsed()) {
                if let Some(point) = sampled {
                    origin.set(point);
                }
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
                tick(0.03);
            }
        },
    );
    result
        .map(|pick| (pick, origin.get()))
        .map_err(|_| "Allow Accessibility for Carry to handle Tab".into())
}
