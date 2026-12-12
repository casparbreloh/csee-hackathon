use crate::{OnVerified, overlay::Overlay};
use carry::{Change, Key, Observation, Surface, adapters::Desktop};
use std::time::{Duration, Instant};

pub fn hint(
    ui: &Overlay,
    desktop: &mut Desktop,
    before: &Observation,
    change: &Change,
    timeout: Duration,
) -> (Key, Option<OnVerified<Desktop>>) {
    let start = Instant::now();
    if desktop.read().as_ref().ok() != Some(before) || desktop.focused() != Some(&change.field) {
        return (Key::Hidden, None);
    }
    let (Some(pid), Some(bounds)) = (desktop.foreground_pid(), desktop.bounds(&change.field))
    else {
        return (Key::Hidden, None);
    };
    let Some(shown) = ui.show(bounds, &change.value) else {
        return (Key::Hidden, None);
    };
    let mut last = Instant::now();
    let (key, pointer) = wait(pid, shown.marker, start + timeout, || {
        if start.elapsed() >= timeout {
            return Some(Key::Expired);
        }
        let clicked = shown.clicks.try_recv().is_ok();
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
        clicked.then_some(Key::Tab)
    });
    ui.hide();
    let after = pointer.map(|position| {
        let field = change.field.clone();
        let marker = shown.marker;
        Box::new(move |current: &Desktop| {
            if current.foreground_pid() == Some(pid)
                && current.focused() == Some(&field)
                && current.bounds(&field) == Some(bounds)
            {
                position.land(pid, marker);
            }
        }) as OnVerified<Desktop>
    });
    (key, after)
}

#[cfg(not(target_os = "macos"))]
struct Pointer;

#[cfg(not(target_os = "macos"))]
impl Pointer {
    fn land(self, _: u32, _: [f32; 4]) {}
}

#[cfg(not(target_os = "macos"))]
fn wait(
    _pid: u32,
    _marker: [f32; 4],
    _until: Instant,
    mut check: impl FnMut() -> Option<Key>,
) -> (Key, Option<Pointer>) {
    loop {
        if let Some(key) = check() {
            return (key, None);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(target_os = "macos")]
struct Pointer(core_graphics::geometry::CGPoint);

#[cfg(target_os = "macos")]
impl Pointer {
    fn current() -> Option<Self> {
        use core_graphics::{
            event::CGEvent,
            event_source::{CGEventSource, CGEventSourceStateID},
        };
        let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
        Some(Self(CGEvent::new(source).ok()?.location()))
    }

    fn land(self, pid: u32, [x, y, _, height]: [f32; 4]) {
        use core_graphics::{display::CGDisplay, geometry::CGPoint};
        let tip = CGPoint::new((x + 1.5).into(), (y + height / 2.0 - 6.5).into());
        if active(pid)
            && CGDisplay::display_count_with_point(tip).is_ok_and(|n| n > 0)
            && Self::current().is_some_and(|p| p.0.x == self.0.x && p.0.y == self.0.y)
        {
            let _ = CGDisplay::warp_mouse_cursor_position(tip);
        }
    }
}

#[cfg(target_os = "macos")]
fn active(pid: u32) -> bool {
    objc2::rc::autoreleasepool(|_| {
        objc2_app_kit::NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .is_some_and(|app| app.processIdentifier() == pid as i32)
    })
}

#[cfg(target_os = "macos")]
fn wait(
    pid: u32,
    marker: [f32; 4],
    until: Instant,
    mut check: impl FnMut() -> Option<Key>,
) -> (Key, Option<Pointer>) {
    use std::sync::{OnceLock, mpsc};

    let answer = OnceLock::new();
    std::thread::scope(|scope| {
        let (done, ended) = mpsc::channel();
        let result = &answer;
        scope.spawn(move || {
            intercept(pid, marker, until, result);
            let _ = done.send(());
        });
        while let Err(mpsc::RecvTimeoutError::Timeout) =
            ended.recv_timeout(Duration::from_millis(16))
        {
            if let Some(key) = check() {
                let _ = answer.set((key, None));
                break;
            }
        }
    });
    answer.into_inner().unwrap_or((Key::Hidden, None))
}

#[cfg(target_os = "macos")]
fn intercept(
    pid: u32,
    [x, y, width, height]: [f32; 4],
    until: Instant,
    answer: &std::sync::OnceLock<(Key, Option<Pointer>)>,
) {
    use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
    use core_graphics::event::{
        CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
        CGEventType, CallbackResult, EventField, KeyCode,
    };
    use core_graphics::geometry::{CGPoint, CGRect, CGSize};
    let target = CGRect::new(
        &CGPoint::new(x.into(), y.into()),
        &CGSize::new(width.into(), height.into()),
    );
    let modifiers = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagSecondaryFn
        | CGEventFlags::CGEventFlagShift;
    let _ = CGEventTap::with_enabled(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::ScrollWheel,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::OtherMouseDown,
        ],
        |_, kind, event| {
            if answer.get().is_some()
                || (matches!(kind, CGEventType::LeftMouseDown)
                    && target.contains(&event.location()))
            {
                return CallbackResult::Keep;
            }
            let plain = matches!(kind, CGEventType::KeyDown)
                && (event.get_flags() & modifiers).is_empty()
                && event.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0
                && active(pid);
            let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
            let key = if Instant::now() >= until {
                Key::Expired
            } else if plain && code == i64::from(KeyCode::TAB) {
                Key::Tab
            } else if plain && code == i64::from(KeyCode::ESCAPE) {
                Key::Escape
            } else {
                Key::Moved
            };
            let take = matches!(key, Key::Tab | Key::Escape);
            let pointer = if matches!(key, Key::Tab) {
                Pointer::current()
            } else {
                None
            };
            if answer.set((key, pointer)).is_ok() && take {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
        || {
            while answer.get().is_none() {
                if !active(pid) {
                    let _ = answer.set((Key::Moved, None));
                    break;
                }
                if Instant::now() >= until {
                    let _ = answer.set((Key::Expired, None));
                    break;
                }
                CFRunLoop::run_in_mode(
                    unsafe { kCFRunLoopDefaultMode },
                    Duration::from_millis(8),
                    true,
                );
            }
        },
    );
}
