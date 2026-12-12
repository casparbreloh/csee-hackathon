use carry_desktop::island::QuestionKeys;
use core_foundation::runloop::{CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use objc2_app_kit::NSWorkspace;
use std::{
    cell::RefCell,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const DIGITS: [i64; 9] = [18, 19, 20, 21, 23, 22, 26, 28, 25];
const ESCAPE: i64 = 53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pressed {
    Digit(char),
    Escape,
}

static QUEUE: Mutex<Vec<Pressed>> = Mutex::new(Vec::new());
static WAKE: OnceLock<fn()> = OnceLock::new();

thread_local! {
    static TAP: RefCell<Option<(CGEventTap<'static>, CFRunLoopSource)>> = const { RefCell::new(None) };
}

pub(crate) fn watch(wake: fn()) {
    WAKE.get_or_init(|| wake);
}

pub(crate) fn listen(choices: usize) {
    TAP.with(|held| {
        let mut held = held.borrow_mut();
        match (choices != 0, held.is_some()) {
            (false, true) => {
                if let Some((_, source)) = held.take() {
                    CFRunLoop::get_current()
                        .remove_source(&source, unsafe { kCFRunLoopCommonModes });
                }
            }
            (true, false) => match tap(choices) {
                Ok(installed) => *held = Some(installed),
                Err(error) => eprintln!("{error}"),
            },
            _ => {}
        }
    });
}

pub(crate) fn pressed() -> Vec<Pressed> {
    QUEUE
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

pub(super) fn foreground() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

fn tap(choices: usize) -> Result<(CGEventTap<'static>, CFRunLoopSource), String> {
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagSecondaryFn
        | CGEventFlags::CGEventFlagShift;
    let keys = std::cell::Cell::new(Some(QuestionKeys::new(foreground(), choices)));
    let start = Instant::now();
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::OtherMouseDown,
            CGEventType::ScrollWheel,
        ],
        move |_, kind, event| {
            let Some(mut pending) = keys.take() else {
                return CallbackResult::Keep;
            };
            if !matches!(kind, CGEventType::KeyDown) || start.elapsed() >= Duration::from_secs(15) {
                return CallbackResult::Keep;
            }
            let plain = (event.get_flags() & modifiers).is_empty()
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0;
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let key = if code == ESCAPE {
                Some('\u{1b}')
            } else {
                DIGITS
                    .iter()
                    .position(|digit| *digit == code)
                    .map(|at| char::from(b'1' + at as u8))
            };
            let Some(key) = pending.press(foreground(), key, plain) else {
                return CallbackResult::Keep;
            };
            let pressed = if key == '\u{1b}' {
                Pressed::Escape
            } else {
                Pressed::Digit(key)
            };
            if let Ok(mut queue) = QUEUE.lock() {
                queue.push(pressed);
            } else {
                return CallbackResult::Keep;
            }
            if let Some(wake) = WAKE.get() {
                wake();
            }
            CallbackResult::Drop
        },
    )
    .map_err(|_| "Allow Accessibility for Carry to read island keys".to_owned())?;
    let source = tap
        .mach_port()
        .create_runloop_source(0)
        .map_err(|_| "Could not watch island keys".to_owned())?;
    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
    tap.enable();
    Ok((tap, source))
}
