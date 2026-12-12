use super::{
    super::{
        talk::{self, Grant as Heard},
        ui::{label, rgb},
    },
    talk::key,
    target::{Action, Target},
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
    NSBackingStoreType, NSButton, NSColor, NSFloatingWindowLevel, NSView, NSWindow,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSURL};
use std::ffi::c_void;

#[repr(C)]
struct AeDesc {
    descriptor_type: u32,
    data_handle: *mut c_void,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGPreflightListenEventAccess() -> bool;
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn AECreateDesc(kind: u32, data: *const c_void, size: isize, result: *mut AeDesc) -> i16;
    fn AEDisposeDesc(desc: *mut AeDesc) -> i16;
    fn AEDeterminePermissionToAutomateTarget(
        target: *const AeDesc,
        class: u32,
        id: u32,
        ask: u8,
    ) -> i32;
}

const BUNDLE_ID: u32 = u32::from_be_bytes(*b"bund");
const WILDCARD: u32 = u32::from_be_bytes(*b"****");
const PANE: &str = "x-apple.systempreferences:com.apple.preference.security?";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Grant {
    Granted,
    Missing,
    NotAsked,
    NotRunning,
    Key(&'static str),
}

impl Grant {
    fn word(self) -> &'static str {
        match self {
            Self::Key(label) => label,
            Self::Granted => "Granted",
            Self::Missing => "Missing",
            Self::NotAsked => "Not asked yet",
            Self::NotRunning => "Open the app to check",
        }
    }
}

#[derive(Clone, Copy)]
enum Check {
    Accessibility,
    ScreenRecording,
    Automation(&'static str),
    Microphone,
    SpeechRecognition,
    InputMonitoring,
    TalkKey,
}

pub(super) struct Permission {
    name: &'static str,
    pane: &'static str,
    check: Check,
}

pub(super) const ALL: [Permission; 10] = [
    Permission {
        name: "Accessibility",
        pane: "Privacy_Accessibility",
        check: Check::Accessibility,
    },
    Permission {
        name: "Automation · System Events",
        pane: "Privacy_Automation",
        check: Check::Automation("com.apple.systemevents"),
    },
    Permission {
        name: "Automation · Numbers",
        pane: "Privacy_Automation",
        check: Check::Automation("com.apple.Numbers"),
    },
    Permission {
        name: "Automation · Finder",
        pane: "Privacy_Automation",
        check: Check::Automation("com.apple.finder"),
    },
    Permission {
        name: "Automation · TextEdit",
        pane: "Privacy_Automation",
        check: Check::Automation("com.apple.TextEdit"),
    },
    Permission {
        name: "Screen Recording",
        pane: "Privacy_ScreenCapture",
        check: Check::ScreenRecording,
    },
    Permission {
        name: "Microphone · talk to Carry",
        pane: "Privacy_Microphone",
        check: Check::Microphone,
    },
    Permission {
        name: "Speech Recognition · talk to Carry",
        pane: "Privacy_SpeechRecognition",
        check: Check::SpeechRecognition,
    },
    Permission {
        name: "Input Monitoring · talk key",
        pane: "Privacy_ListenEvent",
        check: Check::InputMonitoring,
    },
    Permission {
        name: "Talk key · hold to talk",
        pane: "",
        check: Check::TalkKey,
    },
];

fn heard(grant: Heard) -> Grant {
    match grant {
        Heard::Granted => Grant::Granted,
        Heard::Missing => Grant::Missing,
        Heard::NotAsked => Grant::NotAsked,
    }
}

pub(super) fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

fn automation(bundle: &str) -> Grant {
    let mut desc = AeDesc {
        descriptor_type: 0,
        data_handle: std::ptr::null_mut(),
    };
    let created = unsafe {
        AECreateDesc(
            BUNDLE_ID,
            bundle.as_ptr().cast(),
            bundle.len() as isize,
            &mut desc,
        )
    };
    if created != 0 {
        return Grant::Missing;
    }
    let status = unsafe { AEDeterminePermissionToAutomateTarget(&desc, WILDCARD, WILDCARD, 0) };
    unsafe { AEDisposeDesc(&mut desc) };
    match status {
        0 => Grant::Granted,
        -1744 => Grant::NotAsked,
        -600 => Grant::NotRunning,
        _ => Grant::Missing,
    }
}

impl Permission {
    pub(super) fn grant(&self) -> Grant {
        let granted = |yes| if yes { Grant::Granted } else { Grant::Missing };
        match self.check {
            Check::Accessibility => granted(trusted()),
            Check::ScreenRecording => granted(screen_recording()),
            Check::Automation(bundle) => automation(bundle),
            Check::Microphone => heard(talk::microphone()),
            Check::SpeechRecognition => heard(talk::recognition()),
            Check::InputMonitoring => granted(unsafe { CGPreflightListenEventAccess() }),
            Check::TalkKey => Grant::Key(key().label()),
        }
    }
}

pub(super) fn screen_recording() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub(super) fn settings(index: usize) {
    let Some(permission) = ALL
        .get(index)
        .filter(|permission| !permission.pane.is_empty())
    else {
        return;
    };
    let url = format!("{PANE}{}", permission.pane);
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(&url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

const WIDTH: f64 = 520.;
const ROW: f64 = 40.;
const TOP: f64 = 64.;

pub(super) struct Window {
    window: Retained<NSWindow>,
    target: Retained<Target>,
    shown: Vec<Grant>,
}

impl Window {
    pub(super) fn new(target: Retained<Target>, mtm: MainThreadMarker) -> Self {
        let height = TOP + ROW * (ALL.len() + 1) as f64 + 16.;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(WIDTH, height)),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str("Carry Permissions"));
        window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0.09, 0.1, 0.14, 1.,
        )));
        window.setLevel(NSFloatingWindowLevel);
        window.setAppearance(
            NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref(),
        );
        window.center();
        Self {
            window,
            target,
            shown: Vec::new(),
        }
    }

    pub(super) fn visible(&self) -> bool {
        self.window.isVisible()
    }

    pub(super) fn show(&mut self, mtm: MainThreadMarker) {
        self.shown.clear();
        self.refresh(mtm);
        self.window.orderFrontRegardless();
        self.window.makeKeyWindow();
        NSApplication::sharedApplication(mtm).activate();
    }

    pub(super) fn frame(&self) -> NSRect {
        self.window.frame()
    }

    pub(super) fn refresh(&mut self, mtm: MainThreadMarker) {
        let grants = ALL.iter().map(Permission::grant).collect::<Vec<_>>();
        if grants == self.shown {
            return;
        }
        for (permission, grant) in ALL.iter().zip(&grants) {
            println!("Permission {}: {}", permission.name, grant.word());
        }
        let Some(view) = self.window.contentView() else {
            return;
        };
        self.draw(&view, &grants, mtm);
        self.shown = grants;
    }

    fn draw(&self, view: &NSView, grants: &[Grant], mtm: MainThreadMarker) {
        let subviews = view.subviews();
        for index in 0..subviews.count() {
            subviews.objectAtIndex(index).removeFromSuperview();
        }
        let height = view.frame().size.height;
        let muted = rgb(0.64, 0.67, 0.74);
        label(
            view,
            "Carry checks these without asking. Missing ones open System Settings.",
            NSRect::new(
                NSPoint::new(20., height - 38.),
                NSSize::new(WIDTH - 40., 18.),
            ),
            12.,
            &muted,
            mtm,
        );
        let good = rgb(0.52, 0.79, 1.);
        let bad = rgb(0.98, 0.75, 0.3);
        for (index, (permission, grant)) in ALL.iter().zip(grants).enumerate() {
            let y = height - TOP - ROW * (index as f64 + 1.) + 10.;
            label(
                view,
                permission.name,
                NSRect::new(NSPoint::new(20., y), NSSize::new(220., 20.)),
                13.,
                &NSColor::whiteColor(),
                mtm,
            );
            let white = NSColor::whiteColor();
            let (mark, color) = match grant {
                Grant::Granted => ("✓", &good),
                Grant::Key(_) => ("⌨", &white),
                _ => ("!", &bad),
            };
            label(
                view,
                &format!("{mark} {}", grant.word()),
                NSRect::new(NSPoint::new(244., y), NSSize::new(150., 20.)),
                13.,
                color,
                mtm,
            );
            if permission.pane.is_empty() {
                continue;
            }
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Open Settings"),
                    Some(&self.target),
                    Some(Target::action()),
                    mtm,
                )
            };
            button.setTag(Action::Settings(index).tag());
            button.setFrame(NSRect::new(
                NSPoint::new(WIDTH - 130., y - 4.),
                NSSize::new(112., 28.),
            ));
            view.addSubview(&button);
        }
        let engine = talk::ENGINE;
        println!("Speech engine: {engine}");
        label(
            view,
            &format!("Speech engine · {engine}"),
            NSRect::new(
                NSPoint::new(20., height - TOP - ROW * (ALL.len() + 1) as f64 + 10.),
                NSSize::new(WIDTH - 40., 20.),
            ),
            13.,
            &muted,
            mtm,
        );
    }

    pub(super) fn close(&self) {
        self.window.orderOut(None);
    }
}
