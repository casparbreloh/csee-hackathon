use carry_desktop::shell::Wake;
use objc2::{
    class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::NSPoint;
use std::{
    fmt::Display,
    sync::OnceLock,
    time::{Duration, Instant},
};

const SUBTYPE: i16 = 0x4361;

static START: OnceLock<Instant> = OnceLock::new();

fn code(wake: Wake) -> isize {
    match wake {
        Wake::Trigger => 1,
        Wake::Activated => 2,
        Wake::Settled => 3,
        Wake::Tick => 4,
        Wake::Talk => 5,
        Wake::Island => 6,
    }
}

pub(super) fn start() {
    START.get_or_init(Instant::now);
}

fn since() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

pub(super) fn mark(step: impl Display) {
    println!("Timing {:.1} ms · {step}", since());
}

pub(super) fn timed<T>(step: impl Display, work: impl FnOnce() -> T) -> T {
    let began = Instant::now();
    let result = work();
    took(step, began.elapsed());
    result
}

pub(super) fn took(step: impl Display, length: Duration) {
    println!(
        "Timing {:.1} ms · {step} · {:.1} ms",
        since(),
        length.as_secs_f64() * 1000.
    );
}

pub(super) fn post(wake: Wake) {
    if matches!(
        wake,
        Wake::Trigger | Wake::Activated | Wake::Talk | Wake::Island
    ) {
        super::super::completion::interrupt();
    }
    autoreleasepool(|_| send(wake));
}

fn send(wake: Wake) {
    let Some(event) =
        NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::new(0., 0.),
            NSEventModifierFlags::empty(),
            0.,
            0,
            None,
            SUBTYPE,
            code(wake),
            0,
        )
    else {
        return;
    };
    let app: Option<Retained<AnyObject>> =
        unsafe { msg_send![class!(NSApplication), sharedApplication] };
    if let Some(app) = app {
        let _: () = unsafe { msg_send![&*app, postEvent: &*event, atStart: false] };
    }
}

pub(super) fn decode(event: &NSEvent) -> Option<Wake> {
    if event.r#type() != NSEventType::ApplicationDefined || event.subtype().0 != SUBTYPE {
        return None;
    }
    [
        Wake::Trigger,
        Wake::Activated,
        Wake::Settled,
        Wake::Tick,
        Wake::Talk,
        Wake::Island,
    ]
    .into_iter()
    .find(|wake| code(*wake) == event.data1())
}
