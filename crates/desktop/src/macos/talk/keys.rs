use super::super::Result;
use carry_desktop::talk::{Key, Shortcut, TalkKey};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField, KeyCode,
};
use objc2_app_kit::NSEvent;
use std::{
    cell::RefCell,
    sync::atomic::{AtomicU64, Ordering},
    task::Poll,
    time::Instant,
};

thread_local! {
    static SHORTCUT: RefCell<Shortcut> = const { RefCell::new(Shortcut::Idle) };
}

static TAB_UPS: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" {
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
}

fn alone(key: TalkKey) -> bool {
    NSEvent::pressedMouseButtons() == 0
        && !(0..128).any(|code| code != key.code() && unsafe { CGEventSourceKeyState(0, code) })
}

fn masks(key: TalkKey) -> (u64, u64) {
    match key {
        TalkKey::RightOption => (0x40, CGEventFlags::CGEventFlagAlternate.bits()),
        TalkKey::RightCommand => (0x10, CGEventFlags::CGEventFlagCommand.bits()),
        TalkKey::RightControl => (0x2000, CGEventFlags::CGEventFlagControl.bits()),
        TalkKey::Function => (CGEventFlags::CGEventFlagSecondaryFn.bits(), 0),
    }
}

pub(in crate::macos) fn watch(key: TalkKey, wake: fn()) -> Result<()> {
    const MODIFIERS: u64 = 0x01ff_20ff;
    let (device, modifier) = masks(key);
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::TailAppendEventTap,
        CGEventTapOptions::ListenOnly,
        vec![
            CGEventType::FlagsChanged,
            CGEventType::KeyDown,
            CGEventType::KeyUp,
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGEventType::LeftMouseDragged,
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGEventType::RightMouseDragged,
            CGEventType::OtherMouseDown,
            CGEventType::OtherMouseUp,
            CGEventType::OtherMouseDragged,
            CGEventType::ScrollWheel,
        ],
        move |_, kind, event| {
            let code = || event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            if matches!(kind, CGEventType::KeyUp) && code() == i64::from(KeyCode::TAB) {
                TAB_UPS.fetch_add(1, Ordering::SeqCst);
            }
            let start = SHORTCUT.with_borrow_mut(|shortcut| {
                if !matches!(kind, CGEventType::FlagsChanged) || code() != i64::from(key.code()) {
                    shortcut.interrupt();
                    return false;
                }
                let flags = event.get_flags().bits() & MODIFIERS;
                let repeat =
                    event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) != 0;
                let now = Instant::now();
                if flags & device != 0 {
                    let solo = !repeat && flags & !(device | modifier) == 0 && alone(key);
                    return shortcut.down(now, solo);
                }
                if repeat || flags != 0 {
                    shortcut.interrupt();
                }
                shortcut.up(now);
                false
            });
            if start {
                wake();
            }
            CallbackResult::Keep
        },
    )
    .map_err(|_| format!("Allow Input Monitoring for Carry to hear {}", key.label()))?;
    let source = tap
        .mach_port()
        .create_runloop_source(0)
        .map_err(|_| "Could not watch the talk key")?;
    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
    tap.enable();
    std::mem::forget(tap);
    Ok(())
}

pub(in crate::macos) fn poll() -> Poll<Option<Key>> {
    SHORTCUT.with_borrow_mut(|shortcut| shortcut.poll(Instant::now()))
}

pub(in crate::macos) fn shortcut() -> Shortcut {
    SHORTCUT.with_borrow(|shortcut| *shortcut)
}

pub(in crate::macos) fn tab_ups() -> u64 {
    TAB_UPS.load(Ordering::SeqCst)
}
