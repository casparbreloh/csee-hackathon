use core_foundation::runloop::{CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use std::{
    cell::RefCell,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};

const DIGITS: [i64; 9] = [18, 19, 20, 21, 23, 22, 26, 28, 25];
const ESCAPE: i64 = 53;
const TAB: i64 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Question,
    Draw,
    Stop,
    Gate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pressed {
    Digit(char),
    Escape,
    Tab,
}

static MODE: AtomicU8 = AtomicU8::new(0);
static QUEUE: Mutex<Vec<Pressed>> = Mutex::new(Vec::new());
static WAKE: OnceLock<fn()> = OnceLock::new();

thread_local! {
    static TAP: RefCell<Option<(CGEventTap<'static>, CFRunLoopSource)>> = const { RefCell::new(None) };
}

fn current() -> Mode {
    match MODE.load(Ordering::SeqCst) {
        1 => Mode::Question,
        2 => Mode::Draw,
        3 => Mode::Stop,
        4 => Mode::Gate,
        _ => Mode::Off,
    }
}

pub(crate) fn watch(wake: fn()) {
    WAKE.get_or_init(|| wake);
}

pub(crate) fn mode(mode: Mode) {
    let code = match mode {
        Mode::Off => 0,
        Mode::Question => 1,
        Mode::Draw => 2,
        Mode::Stop => 3,
        Mode::Gate => 4,
    };
    MODE.store(code, Ordering::SeqCst);
    TAP.with(|held| {
        let mut held = held.borrow_mut();
        match (mode, held.is_some()) {
            (Mode::Off, true) => {
                if let Some((_, source)) = held.take() {
                    CFRunLoop::get_current()
                        .remove_source(&source, unsafe { kCFRunLoopCommonModes });
                }
            }
            (Mode::Question | Mode::Draw | Mode::Stop | Mode::Gate, false) => match tap() {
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

fn tap() -> Result<(CGEventTap<'static>, CFRunLoopSource), String> {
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
                (Mode::Gate, TAB) => Pressed::Tab,
                (Mode::Question, code) => match DIGITS.iter().position(|digit| *digit == code) {
                    Some(at) => Pressed::Digit(char::from(b'1' + at as u8)),
                    None => return CallbackResult::Keep,
                },
                _ => return CallbackResult::Keep,
            };
            if let Ok(mut queue) = QUEUE.lock() {
                queue.push(pressed);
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
