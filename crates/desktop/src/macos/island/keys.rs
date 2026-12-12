use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU8, Ordering},
};

const DIGITS: [i64; 9] = [18, 19, 20, 21, 23, 22, 26, 28, 25];
const ESCAPE: i64 = 53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Question,
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pressed {
    Digit(char),
    Escape,
}

static MODE: AtomicU8 = AtomicU8::new(0);
static QUEUE: Mutex<Vec<Pressed>> = Mutex::new(Vec::new());
static WATCHED: OnceLock<Result<(), String>> = OnceLock::new();

fn current() -> Mode {
    match MODE.load(Ordering::SeqCst) {
        1 => Mode::Question,
        2 => Mode::Draw,
        _ => Mode::Off,
    }
}

pub(crate) fn mode(mode: Mode) {
    let code = match mode {
        Mode::Off => 0,
        Mode::Question => 1,
        Mode::Draw => 2,
    };
    MODE.store(code, Ordering::SeqCst);
}

pub(crate) fn pressed() -> Vec<Pressed> {
    QUEUE
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

pub(crate) fn watch(wake: fn()) -> Result<(), String> {
    WATCHED.get_or_init(|| tap(wake)).clone()
}

fn tap(wake: fn()) -> Result<(), String> {
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate;
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![CGEventType::KeyDown],
        move |_, _, event| {
            let mode = current();
            if mode == Mode::Off || !(event.get_flags() & modifiers).is_empty() {
                return CallbackResult::Keep;
            }
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let pressed = match (mode, code) {
                (_, ESCAPE) => Pressed::Escape,
                (Mode::Question, code) => match DIGITS.iter().position(|digit| *digit == code) {
                    Some(at) => Pressed::Digit(char::from(b'1' + at as u8)),
                    None => return CallbackResult::Keep,
                },
                _ => return CallbackResult::Keep,
            };
            if let Ok(mut queue) = QUEUE.lock() {
                queue.push(pressed);
            }
            wake();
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
    std::mem::forget(tap);
    Ok(())
}
