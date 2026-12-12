use carry_desktop::island::{Caught, Keystroke, Listen, caught};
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

static LISTEN: AtomicU8 = AtomicU8::new(0);
static QUEUE: Mutex<Vec<Caught>> = Mutex::new(Vec::new());
static WAKE: OnceLock<fn()> = OnceLock::new();

thread_local! {
    static TAP: RefCell<Option<(CGEventTap<'static>, CFRunLoopSource)>> = const { RefCell::new(None) };
}

fn current() -> Listen {
    match LISTEN.load(Ordering::SeqCst) {
        1 => Listen::Digits,
        2 => Listen::Escape,
        _ => Listen::Off,
    }
}

pub(crate) fn watch(wake: fn()) {
    WAKE.get_or_init(|| wake);
}

pub(crate) fn mode(listen: Listen) {
    let code = match listen {
        Listen::Off => 0,
        Listen::Digits => 1,
        Listen::Escape => 2,
    };
    LISTEN.store(code, Ordering::SeqCst);
    TAP.with(|held| {
        let mut held = held.borrow_mut();
        match (listen, held.is_some()) {
            (Listen::Off, true) => {
                if let Some((_, source)) = held.take() {
                    CFRunLoop::get_current()
                        .remove_source(&source, unsafe { kCFRunLoopCommonModes });
                }
            }
            (Listen::Digits | Listen::Escape, false) => match tap() {
                Ok(installed) => *held = Some(installed),
                Err(error) => eprintln!("{error}"),
            },
            _ => {}
        }
    });
}

pub(crate) fn pressed() -> Vec<Caught> {
    QUEUE
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

fn tap() -> Result<(CGEventTap<'static>, CFRunLoopSource), String> {
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagShift;
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![CGEventType::KeyDown],
        move |_, _, event| {
            let key = Keystroke {
                code: event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE),
                modified: !(event.get_flags() & modifiers).is_empty(),
                repeat: event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0,
            };
            let Some(pressed) = caught(current(), key) else {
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
