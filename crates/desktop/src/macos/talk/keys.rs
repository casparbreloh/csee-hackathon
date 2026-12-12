use super::super::Result;
use carry_desktop::talk::TalkKey;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField, KeyCode,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static DOWN: AtomicBool = AtomicBool::new(false);
static PRESSED: AtomicBool = AtomicBool::new(false);
static TAB_UPS: AtomicU64 = AtomicU64::new(0);

fn mask(key: TalkKey) -> u64 {
    match key {
        TalkKey::RightOption => 0x40,
        TalkKey::RightCommand => 0x10,
        TalkKey::RightControl => 0x2000,
        TalkKey::Function => 0x0080_0000,
    }
}

pub(in crate::macos) fn watch(key: TalkKey, wake: fn()) -> Result<()> {
    let code = i64::from(key.code());
    let mask = mask(key);
    let tap = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::TailAppendEventTap,
        CGEventTapOptions::ListenOnly,
        vec![CGEventType::FlagsChanged, CGEventType::KeyUp],
        move |_, kind, event| {
            let pressed = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            match kind {
                CGEventType::FlagsChanged if pressed == code => {
                    if event.get_flags().bits() & mask != 0 {
                        if !DOWN.swap(true, Ordering::SeqCst) {
                            PRESSED.store(true, Ordering::SeqCst);
                            wake();
                        }
                    } else {
                        DOWN.store(false, Ordering::SeqCst);
                    }
                }
                CGEventType::KeyUp if pressed == i64::from(KeyCode::TAB) => {
                    TAB_UPS.fetch_add(1, Ordering::SeqCst);
                }
                _ => {}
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

pub(in crate::macos) fn pressed() -> bool {
    PRESSED.swap(false, Ordering::SeqCst)
}

pub(in crate::macos) fn talk_down() -> bool {
    DOWN.load(Ordering::SeqCst)
}

pub(in crate::macos) fn tab_ups() -> u64 {
    TAB_UPS.load(Ordering::SeqCst)
}
