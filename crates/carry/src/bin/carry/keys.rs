use crate::overlay::Overlay;
use carry::{Change, Key, Observation, Surface, adapters::Desktop};
use std::time::{Duration, Instant};

pub fn hint(
    ui: &Overlay,
    desktop: &mut Desktop,
    before: &Observation,
    change: &Change,
    timeout: Duration,
) -> Key {
    let start = Instant::now();
    if desktop.read().as_ref().ok() != Some(before) || desktop.focused() != Some(&change.field) {
        return Key::Hidden;
    }
    let (Some(pid), Some(bounds)) = (desktop.foreground_pid(), desktop.bounds(&change.field))
    else {
        return Key::Hidden;
    };
    let Some(clicks) = ui.show(bounds, &change.value) else {
        return Key::Hidden;
    };
    let mut last = Instant::now();
    let result = wait(pid, || {
        if start.elapsed() >= timeout {
            return Some(Key::Expired);
        }
        let clicked = clicks.try_recv().is_ok();
        if clicked || last.elapsed() >= Duration::from_millis(160) {
            if desktop.read().as_ref().ok() != Some(before)
                || desktop.foreground_pid() != Some(pid)
                || desktop.focused() != Some(&change.field)
                || desktop.bounds(&change.field) != Some(bounds)
            {
                return Some(Key::Moved);
            }
            last = Instant::now();
        }
        clicked.then_some(Key::Tab(1))
    });
    ui.hide();
    result
}

#[cfg(not(target_os = "macos"))]
fn wait(_pid: u32, mut check: impl FnMut() -> Option<Key>) -> Key {
    loop {
        if let Some(key) = check() {
            return key;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(target_os = "macos")]
fn wait(pid: u32, mut check: impl FnMut() -> Option<Key>) -> Key {
    use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
    use core_graphics::event::{
        CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
        CGEventType, CallbackResult, EventField, KeyCode,
    };
    use objc2_app_kit::NSWorkspace;
    use std::cell::Cell;
    let active = || {
        objc2::rc::autoreleasepool(|_| {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .is_some_and(|app| app.processIdentifier() == pid as i32)
        })
    };
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagSecondaryFn
        | CGEventFlags::CGEventFlagShift;
    let answer = Cell::new(None);
    CGEventTap::with_enabled(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![CGEventType::KeyDown, CGEventType::ScrollWheel],
        |_, kind, event| {
            if answer.get().is_some() {
                return CallbackResult::Keep;
            }
            let plain = matches!(kind, CGEventType::KeyDown)
                && (event.get_flags() & modifiers).is_empty()
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0
                && active();
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let key = if plain && code == i64::from(KeyCode::TAB) {
                Key::Tab(1)
            } else if plain && code == i64::from(KeyCode::ESCAPE) {
                Key::Escape
            } else {
                Key::Moved
            };
            let take = matches!(key, Key::Tab(_) | Key::Escape);
            answer.set(Some(key));
            if take {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
        || loop {
            if !active() {
                return Key::Moved;
            }
            if let Some(key) = check() {
                return key;
            }
            CFRunLoop::run_in_mode(
                unsafe { kCFRunLoopDefaultMode },
                Duration::from_millis(24),
                true,
            );
            if let Some(key) = answer.take() {
                return key;
            }
        },
    )
    .unwrap_or(Key::Hidden)
}
