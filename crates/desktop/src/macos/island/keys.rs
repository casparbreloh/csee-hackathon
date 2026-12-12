use core_foundation::runloop::{CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use std::{
    cell::RefCell,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const DIGITS: [i64; 9] = [18, 19, 20, 21, 23, 22, 26, 28, 25];
const ESCAPE: i64 = 53;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pressed {
    Digit(char),
    Escape,
}

static LISTENING: AtomicBool = AtomicBool::new(false);
static QUEUE: Mutex<Vec<Pressed>> = Mutex::new(Vec::new());
static WAKE: OnceLock<fn()> = OnceLock::new();

thread_local! {
    static TAP: RefCell<Option<(CGEventTap<'static>, CFRunLoopSource)>> = const { RefCell::new(None) };
}

pub(crate) fn watch(wake: fn()) {
    WAKE.get_or_init(|| wake);
}

pub(crate) fn listen(active: bool) {
    LISTENING.store(active, Ordering::SeqCst);
    TAP.with(|held| {
        let mut held = held.borrow_mut();
        match (active, held.is_some()) {
            (false, true) => {
                if let Some((_, source)) = held.take() {
                    CFRunLoop::get_current()
                        .remove_source(&source, unsafe { kCFRunLoopCommonModes });
                }
            }
            (true, false) => match tap() {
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
            if !LISTENING.load(Ordering::SeqCst) || !(event.get_flags() & modifiers).is_empty() {
                return CallbackResult::Keep;
            }
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let pressed = if code == ESCAPE {
                Pressed::Escape
            } else if let Some(at) = DIGITS.iter().position(|digit| *digit == code) {
                Pressed::Digit(char::from(b'1' + at as u8))
            } else {
                return CallbackResult::Keep;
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
