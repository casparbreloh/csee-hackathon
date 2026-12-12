use super::{super::keyframes::WindowShots, permissions::screen_recording};
use accessibility_sys::{
    AXUIElementCopyAttributeValue, AXUIElementCreateApplication, AXUIElementRef,
    AXUIElementSetMessagingTimeout, kAXErrorSuccess,
};
use carry_desktop::sight::{Camera, Front, SETTING, Sight};
use carry_observation::{changes::ChangeApp, demonstrations::Keyframes};
use core_foundation::{
    base::{CFType, TCFType},
    string::CFString,
};
use objc2_app_kit::NSWorkspace;
use std::{env, process, time::Instant};

const SECURE: &str = "AXSecureTextField";

struct Element(AXUIElementRef);

impl Drop for Element {
    fn drop(&mut self) {
        unsafe { core_foundation::base::CFRelease(self.0.cast()) }
    }
}

impl Element {
    fn application(pid: i32) -> Self {
        let element = Self(unsafe { AXUIElementCreateApplication(pid) });
        unsafe { AXUIElementSetMessagingTimeout(element.0, 0.25) };
        element
    }

    fn attribute(&self, name: &str) -> Option<CFType> {
        let name = CFString::new(name);
        let mut value = std::ptr::null();
        let error = unsafe {
            AXUIElementCopyAttributeValue(self.0, name.as_concrete_TypeRef(), &mut value)
        };
        (error == kAXErrorSuccess && !value.is_null())
            .then(|| unsafe { CFType::wrap_under_create_rule(value) })
    }

    fn element(&self, name: &str) -> Option<Self> {
        let value = self.attribute(name)?;
        let element = Self(value.as_CFTypeRef() as AXUIElementRef);
        std::mem::forget(value);
        Some(element)
    }

    fn text(&self, name: &str) -> Option<String> {
        self.attribute(name)?
            .downcast::<CFString>()
            .map(|text| text.to_string())
    }
}

pub(super) struct Screen {
    app: Option<ChangeApp>,
    title: Option<String>,
}

impl Screen {
    pub(super) fn new() -> Self {
        Self {
            app: None,
            title: None,
        }
    }
}

impl Camera for Screen {
    fn permitted(&mut self) -> bool {
        screen_recording()
    }

    fn front(&mut self) -> Option<Front> {
        let running = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let pid = running.processIdentifier();
        let bundle = running.bundleIdentifier().map(|id| id.to_string());
        let own = pid == process::id() as i32;
        let app = Element::application(pid);
        let secure = app.element("AXFocusedUIElement").is_some_and(|focused| {
            [focused.text("AXSubrole"), focused.text("AXRole")]
                .iter()
                .flatten()
                .any(|role| role == SECURE)
        });
        self.title = app
            .element("AXFocusedWindow")
            .or_else(|| app.element("AXMainWindow"))
            .and_then(|window| window.text("AXTitle"));
        self.app = bundle.clone().map(|id| ChangeApp {
            bundle_id: Some(id),
            name: running
                .localizedName()
                .map(|name| name.to_string())
                .unwrap_or_default(),
        });
        Some(Front {
            bundle,
            secure,
            own,
        })
    }

    fn capture(&mut self) -> Option<Vec<u8>> {
        let app = self.app.take()?;
        WindowShots.capture(&app, self.title.take().as_deref())
    }
}

pub(super) fn glance() {
    let started = Instant::now();
    let glance = Sight::new(env::var(SETTING).ok().as_deref()).glance(
        "what is on my screen?",
        true,
        &mut Screen::new(),
    );
    println!(
        "screen: {} · {} KB in {} ms",
        glance.screen,
        glance.image.as_ref().map_or(0, Vec::len) / 1024,
        started.elapsed().as_millis()
    );
}
