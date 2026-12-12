use super::super::ui::tick;
use accessibility_sys::{
    AXError, AXUIElementCopyActionNames, AXUIElementCopyAttributeValue,
    AXUIElementCopyElementAtPosition, AXUIElementCopyMultipleAttributeValues,
    AXUIElementCreateApplication, AXUIElementCreateSystemWide, AXUIElementGetPid,
    AXUIElementIsAttributeSettable, AXUIElementPerformAction, AXUIElementRef,
    AXUIElementSetAttributeValue, AXUIElementSetMessagingTimeout, AXValueGetTypeID,
    AXValueGetValue, AXValueRef, kAXErrorCannotComplete, kAXErrorSuccess, kAXValueTypeCGPoint,
    kAXValueTypeCGSize,
};
use carry_agent::operator::{Act, Failure, Key};
use carry_desktop::{
    actuate::{Desk, Element, Frame, Point, Spot, Window},
    marks::ROLES,
};
use core_foundation::{
    array::CFArray,
    base::{CFType, TCFType},
    boolean::CFBoolean,
    dictionary::CFDictionary,
    number::CFNumber,
    string::CFString,
};
use core_graphics::{
    event::{
        CGEvent, CGEventTapLocation, CGEventType, CGKeyCode, CGMouseButton, KeyCode,
        ScrollEventUnit,
    },
    event_source::{CGEventSource, CGEventSourceStateID},
    geometry::{CGPoint, CGRect, CGSize},
    sys::CGEventRef,
    window::{
        CGWindowListCopyWindowInfo, kCGNullWindowID, kCGWindowListExcludeDesktopElements,
        kCGWindowListOptionOnScreenOnly,
    },
};
use foreign_types::ForeignType;
use objc2_app_kit::{NSApplicationActivationOptions, NSWorkspace};
use std::{
    ffi::c_void,
    process,
    sync::OnceLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const SETTLE: f64 = 0.3;
const CLICK_SETTLE: f64 = 0.1;
const AX_SETTLE: f64 = 0.2;
const ACTIVATE_SETTLE: f64 = 0.5;
const CHUNK: usize = 16;
const WALK: Duration = Duration::from_millis(1500);
const NODES: usize = 1500;
const DEPTH: usize = 30;

pub(crate) struct Ax(AXUIElementRef);

impl Drop for Ax {
    fn drop(&mut self) {
        unsafe { core_foundation::base::CFRelease(self.0.cast()) }
    }
}

impl Ax {
    fn system() -> Self {
        let element = Ax(unsafe { AXUIElementCreateSystemWide() });
        unsafe { AXUIElementSetMessagingTimeout(element.0, 1.0) };
        element
    }

    fn application(pid: i32) -> Self {
        let element = Ax(unsafe { AXUIElementCreateApplication(pid) });
        unsafe { AXUIElementSetMessagingTimeout(element.0, 1.0) };
        element
    }

    fn hit(&self, point: Point) -> Option<Self> {
        let mut found: AXUIElementRef = std::ptr::null_mut();
        let error = unsafe {
            AXUIElementCopyElementAtPosition(self.0, point.x as f32, point.y as f32, &mut found)
        };
        (error == kAXErrorSuccess && !found.is_null()).then(|| Ax(found))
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

    fn element(&self, name: &str) -> Option<Ax> {
        let value = self.attribute(name)?;
        let element = Ax(value.as_CFTypeRef() as AXUIElementRef);
        std::mem::forget(value);
        Some(element)
    }

    fn children(&self, name: &str) -> Vec<Ax> {
        let Some(value) = self.attribute(name) else {
            return Vec::new();
        };
        let Some(items) = value.downcast::<CFArray>() else {
            return Vec::new();
        };
        items
            .iter()
            .filter(|item| !item.is_null())
            .map(|item| {
                let item = unsafe { core_foundation::base::CFRetain(*item) };
                Ax(item as AXUIElementRef)
            })
            .collect()
    }

    fn text(&self, name: &str) -> Option<String> {
        self.attribute(name)?
            .downcast::<CFString>()
            .map(|text| text.to_string())
    }

    fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        (unsafe { AXUIElementGetPid(self.0, &mut pid) } == kAXErrorSuccess && pid > 0)
            .then_some(pid)
    }

    fn settable(&self, name: &str) -> bool {
        let name = CFString::new(name);
        let mut settable = 0;
        unsafe {
            AXUIElementIsAttributeSettable(self.0, name.as_concrete_TypeRef(), &mut settable)
                == kAXErrorSuccess
                && settable != 0
        }
    }

    fn actions(&self) -> Vec<String> {
        let mut names = std::ptr::null();
        if unsafe { AXUIElementCopyActionNames(self.0, &mut names) } != kAXErrorSuccess
            || names.is_null()
        {
            return Vec::new();
        }
        let names: CFArray<CFString> = unsafe { CFArray::wrap_under_create_rule(names) };
        names.iter().map(|name| name.to_string()).collect()
    }

    fn value<T: Default>(&self, name: &str, kind: u32) -> Option<T> {
        unpack(&self.attribute(name)?, kind)
    }

    fn many(&self, names: &[&str]) -> Vec<Option<CFType>> {
        let names: Vec<CFString> = names.iter().map(|name| CFString::new(name)).collect();
        let names = CFArray::from_CFTypes(&names);
        let mut values = std::ptr::null();
        let error = unsafe {
            AXUIElementCopyMultipleAttributeValues(
                self.0,
                names.as_concrete_TypeRef(),
                0,
                &mut values,
            )
        };
        if error != kAXErrorSuccess || values.is_null() {
            return vec![None; names.len() as usize];
        }
        let values: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(values) };
        values.iter().map(|value| Some(value.clone())).collect()
    }

    fn sketch(&self) -> (String, Option<Frame>, Vec<Ax>) {
        let values = self.many(&["AXRole", "AXPosition", "AXSize", "AXChildren"]);
        let get = |index: usize| values.get(index).cloned().flatten();
        let role = get(0)
            .and_then(|value| value.downcast::<CFString>())
            .map(|role| role.to_string())
            .unwrap_or_default();
        let origin: Option<CGPointValue> =
            get(1).and_then(|value| unpack(&value, kAXValueTypeCGPoint));
        let size: Option<CGSizeValue> = get(2).and_then(|value| unpack(&value, kAXValueTypeCGSize));
        let frame = origin.zip(size).map(|(origin, size)| Frame {
            x: origin.0.x,
            y: origin.0.y,
            width: size.0.width,
            height: size.0.height,
        });
        let children = get(3)
            .and_then(|value| value.downcast::<CFArray>())
            .map(|array| {
                array
                    .get_all_values()
                    .into_iter()
                    .map(Ax::retained)
                    .collect()
            })
            .unwrap_or_default();
        (role, frame, children)
    }
}

fn spoken(value: CFType) -> Option<String> {
    if let Some(text) = value.downcast::<CFString>() {
        return Some(text.to_string());
    }
    let number = value.downcast::<CFNumber>()?;
    number
        .to_i64()
        .map(|whole| whole.to_string())
        .or_else(|| number.to_f64().map(|real| real.to_string()))
}

fn unpack<T: Default>(value: &CFType, kind: u32) -> Option<T> {
    if value.type_of() != unsafe { AXValueGetTypeID() } {
        return None;
    }
    let mut out = T::default();
    unsafe {
        AXValueGetValue(
            value.as_CFTypeRef() as AXValueRef,
            kind,
            (&mut out as *mut T).cast::<c_void>(),
        )
    }
    .then_some(out)
}

impl Ax {
    fn frame(&self) -> Option<Frame> {
        let origin: CGPointValue = self.value("AXPosition", kAXValueTypeCGPoint)?;
        let size: CGSizeValue = self.value("AXSize", kAXValueTypeCGSize)?;
        Some(Frame {
            x: origin.0.x,
            y: origin.0.y,
            width: size.0.width,
            height: size.0.height,
        })
    }

    fn set(&self, name: &str, value: &CFType) -> AXError {
        let name = CFString::new(name);
        unsafe {
            AXUIElementSetAttributeValue(self.0, name.as_concrete_TypeRef(), value.as_CFTypeRef())
        }
    }

    fn describe(self, pid: i32) -> Spot<Ax> {
        let role = self.text("AXRole").unwrap_or_default();
        Spot {
            pid,
            element: self.frame().map(|frame| self.into_element(role, frame)),
        }
    }

    fn retained(raw: *const c_void) -> Ax {
        unsafe { core_foundation::base::CFRetain(raw) };
        Ax(raw as AXUIElementRef)
    }

    fn list(&self, name: &str) -> Vec<Ax> {
        self.attribute(name)
            .and_then(|value| value.downcast::<CFArray>())
            .map(|array| {
                array
                    .get_all_values()
                    .into_iter()
                    .map(Ax::retained)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn reading(&self, name: &str) -> Option<String> {
        spoken(self.attribute(name)?)
    }

    fn flag(&self, name: &str) -> Option<bool> {
        self.attribute(name)?
            .downcast::<CFBoolean>()
            .map(bool::from)
    }

    fn label(&self, role: &str, own: Option<String>) -> String {
        own.or_else(|| {
            self.element("AXTitleUIElement")
                .and_then(|title| title.reading("AXValue"))
        })
        .or_else(|| {
            (role == "AXRow" || role == "AXCell")
                .then(|| self.inner_text(3))
                .flatten()
        })
        .unwrap_or_default()
    }

    fn inner_text(&self, depth: usize) -> Option<String> {
        if depth == 0 {
            return None;
        }
        self.list("AXChildren").into_iter().find_map(|child| {
            let role = child.text("AXRole").unwrap_or_default();
            match role.as_str() {
                "AXStaticText" | "AXTextField" => child
                    .reading("AXValue")
                    .filter(|text| !text.trim().is_empty()),
                _ => child.inner_text(depth - 1),
            }
        })
    }

    fn into_element(self, role: String, frame: Frame) -> Element<Ax> {
        let names: &[&str] = if role == "AXSecureTextField" {
            &[
                "AXTitle",
                "AXDescription",
                "AXPlaceholderValue",
                "AXEnabled",
            ]
        } else {
            &[
                "AXTitle",
                "AXDescription",
                "AXPlaceholderValue",
                "AXEnabled",
                "AXValue",
            ]
        };
        let values = self.many(names);
        let own = values
            .iter()
            .take(3)
            .flatten()
            .filter_map(|value| spoken(value.clone()))
            .map(|text| text.trim().to_owned())
            .find(|text| !text.is_empty());
        let enabled = values
            .get(3)
            .cloned()
            .flatten()
            .and_then(|value| value.downcast::<CFBoolean>())
            .is_none_or(bool::from);
        let value = values.get(4).cloned().flatten().and_then(spoken);
        Element {
            label: self.label(&role, own),
            value,
            enabled,
            frame,
            actions: self.actions(),
            focusable: self.settable("AXFocused"),
            insertable: self.settable("AXSelectedText"),
            role,
            handle: self,
        }
    }
}

fn overlaps(frame: &Frame, window: &Frame) -> bool {
    frame.x < window.x + window.width
        && frame.y < window.y + window.height
        && frame.x + frame.width > window.x
        && frame.y + frame.height > window.y
}

struct Walk {
    window: Frame,
    deadline: Instant,
    visited: usize,
    found: Vec<Element<Ax>>,
}

impl Walk {
    fn visit(&mut self, node: Ax, depth: usize) {
        if depth > DEPTH || self.visited >= NODES || Instant::now() >= self.deadline {
            return;
        }
        self.visited += 1;
        let (role, frame, children) = node.sketch();
        if role == "AXSecureTextField" {
            return;
        }
        if frame.is_some_and(|frame| !overlaps(&frame, &self.window)) {
            return;
        }
        let children = if role == "AXRow" {
            Vec::new()
        } else {
            children
        };
        if let Some(frame) = frame
            && ROLES.contains(&role.as_str())
        {
            self.found.push(node.into_element(role, frame));
        }
        for child in children {
            self.visit(child, depth + 1);
        }
    }
}

#[derive(Clone, Copy)]
struct CGPointValue(CGPoint);

impl Default for CGPointValue {
    fn default() -> Self {
        Self(CGPoint::new(0., 0.))
    }
}

#[derive(Clone, Copy)]
struct CGSizeValue(CGSize);

impl Default for CGSizeValue {
    fn default() -> Self {
        Self(CGSize::new(0., 0.))
    }
}

type SetField = unsafe extern "C" fn(CGEventRef, u32, i64);
type SetWindowLocation = unsafe extern "C" fn(CGEventRef, CGPoint);

fn skylight() -> Option<(SetField, SetWindowLocation)> {
    static SYMBOLS: OnceLock<Option<(usize, usize)>> = OnceLock::new();
    let (field, location) = (*SYMBOLS.get_or_init(|| unsafe {
        let library = libc::dlopen(
            c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_LOCAL,
        );
        if library.is_null() {
            return None;
        }
        let field = libc::dlsym(library, c"SLEventSetIntegerValueField".as_ptr());
        let location = libc::dlsym(library, c"CGEventSetWindowLocation".as_ptr());
        (!field.is_null() && !location.is_null()).then_some((field as usize, location as usize))
    }))?;
    Some(unsafe {
        (
            std::mem::transmute::<usize, SetField>(field),
            std::mem::transmute::<usize, SetWindowLocation>(location),
        )
    })
}

const MOUSE_EVENT_NUMBER: u32 = 0;
const MOUSE_CLICK_STATE: u32 = 1;
const MOUSE_BUTTON_NUMBER: u32 = 3;
const MOUSE_SUBTYPE: u32 = 7;
const TARGET_PID: u32 = 40;
const WINDOW_NUMBER: u32 = 51;
const CLICK_GROUP: u32 = 58;
const WINDOW_UNDER_POINTER: u32 = 91;
const WINDOW_THAT_CAN_HANDLE: u32 = 92;

struct Stamp {
    number: i64,
    bounds: CGRect,
}

fn number(dictionary: &CFDictionary<CFString, CFType>, key: &str) -> Option<i64> {
    dictionary
        .find(CFString::new(key))
        .and_then(|value| value.downcast::<CFNumber>())
        .and_then(|value| value.to_i64())
}

fn windows() -> Option<CFArray<CFDictionary<CFString, CFType>>> {
    let list = unsafe {
        CGWindowListCopyWindowInfo(
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
            kCGNullWindowID,
        )
    };
    (!list.is_null()).then(|| unsafe { CFArray::wrap_under_create_rule(list.cast()) })
}

fn bounds_around(window: &CFDictionary<CFString, CFType>, point: Point) -> Option<CGRect> {
    let bounds = window
        .find(CFString::new("kCGWindowBounds"))
        .and_then(|value| value.downcast::<CFDictionary>())
        .and_then(|value| CGRect::from_dict_representation(&value))?;
    let inside = (bounds.origin.x..bounds.origin.x + bounds.size.width).contains(&point.x)
        && (bounds.origin.y..bounds.origin.y + bounds.size.height).contains(&point.y);
    inside.then_some(bounds)
}

fn window_of(pid: i32, point: Point) -> Option<Stamp> {
    windows()?.iter().find_map(|window| {
        let owner = number(&window, "kCGWindowOwnerPID")?;
        let layer = number(&window, "kCGWindowLayer")?;
        let bounds = bounds_around(&window, point)?;
        (owner == i64::from(pid) && layer == 0).then(|| Stamp {
            number: number(&window, "kCGWindowNumber").unwrap_or_default(),
            bounds,
        })
    })
}

fn owner_under(own: i32, point: Point) -> Option<i32> {
    windows()?.iter().find_map(|window| {
        let owner = i32::try_from(number(&window, "kCGWindowOwnerPID")?).ok()?;
        let visible = window
            .find(CFString::new("kCGWindowAlpha"))
            .and_then(|value| value.downcast::<CFNumber>())
            .and_then(|value| value.to_f64())
            .is_none_or(|alpha| alpha > 0.);
        bounds_around(&window, point)?;
        (owner != own && visible).then_some(owner)
    })
}

fn source(state: CGEventSourceStateID) -> Result<CGEventSource, Failure> {
    CGEventSource::new(state).map_err(|_| "Could not create an input source".into())
}

fn keycode(key: Key) -> CGKeyCode {
    match key {
        Key::Return => KeyCode::RETURN,
        Key::Tab => KeyCode::TAB,
        Key::Delete => KeyCode::DELETE,
        Key::Space => KeyCode::SPACE,
        Key::Up => KeyCode::UP_ARROW,
        Key::Down => KeyCode::DOWN_ARROW,
        Key::Left => KeyCode::LEFT_ARROW,
        Key::Right => KeyCode::RIGHT_ARROW,
    }
}

fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(25));
}

fn keyboard(text: &str, state: CGEventSourceStateID) -> Result<Vec<CGEvent>, Failure> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut events = Vec::new();
    for chunk in units.chunks(CHUNK) {
        for down in [true, false] {
            let event = CGEvent::new_keyboard_event(source(state)?, 0, down)
                .map_err(|_| -> Failure { "Could not create a key event".into() })?;
            event.set_string_from_utf16_unchecked(chunk);
            events.push(event);
        }
    }
    Ok(events)
}

fn key_events(key: Key, state: CGEventSourceStateID) -> Result<Vec<CGEvent>, Failure> {
    [true, false]
        .into_iter()
        .map(|down| {
            CGEvent::new_keyboard_event(source(state)?, keycode(key), down)
                .map_err(|_| -> Failure { "Could not create a key event".into() })
        })
        .collect()
}

pub(crate) struct MacDesk {
    own: i32,
}

impl MacDesk {
    pub(crate) fn new() -> Self {
        Self {
            own: process::id() as i32,
        }
    }

    fn focused_pid(&self) -> Option<i32> {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| app.processIdentifier())
            .filter(|pid| *pid > 0 && *pid != self.own)
    }
}

impl Desk for MacDesk {
    type Handle = Ax;

    fn at(&mut self, point: Point) -> Option<Spot<Ax>> {
        let element = Ax::system().hit(point)?;
        let element = if element.pid() == Some(self.own) {
            Ax::application(owner_under(self.own, point)?).hit(point)?
        } else {
            element
        };
        let pid = element.pid().filter(|pid| *pid != self.own)?;
        Some(element.describe(pid))
    }

    fn focused(&mut self) -> Option<Spot<Ax>> {
        let pid = self.focused_pid()?;
        Some(match Ax::application(pid).element("AXFocusedUIElement") {
            Some(element) => element.describe(pid),
            None => Spot { pid, element: None },
        })
    }

    fn press(&mut self, element: &Ax) -> Result<bool, Failure> {
        let action = CFString::new("AXPress");
        let error = unsafe { AXUIElementPerformAction(element.0, action.as_concrete_TypeRef()) };
        tick(AX_SETTLE);
        if error == kAXErrorSuccess || error == kAXErrorCannotComplete {
            return Ok(true);
        }
        Err(format!("AXPress returned {error}").into())
    }

    fn focus(&mut self, element: &Ax) -> Result<bool, Failure> {
        let error = element.set("AXFocused", &CFBoolean::true_value().as_CFType());
        tick(AX_SETTLE);
        if error == kAXErrorSuccess {
            return Ok(true);
        }
        Err(format!("AXFocused returned {error}").into())
    }

    fn insert(&mut self, element: &Ax, text: &str) -> Result<bool, Failure> {
        let before = element.text("AXValue");
        let error = element.set("AXSelectedText", &CFString::new(text).as_CFType());
        tick(AX_SETTLE);
        if error != kAXErrorSuccess {
            return Err(format!("AXSelectedText returned {error}").into());
        }
        let after = element.text("AXValue");
        Ok(after != before && after.is_some_and(|value| value.contains(text)))
    }

    fn click(&mut self, pid: i32, point: Point) -> Result<bool, Failure> {
        let (Some((set_field, set_location)), Some(window)) = (skylight(), window_of(pid, point))
        else {
            return Ok(false);
        };
        let screen = CGPoint::new(point.x, point.y);
        let local = CGPoint::new(
            point.x - window.bounds.origin.x,
            point.y - window.bounds.origin.y,
        );
        let group = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|time| i64::from(time.subsec_nanos()))
            .unwrap_or_default();
        for (kind, phase) in [
            (CGEventType::MouseMoved, 2),
            (CGEventType::LeftMouseDown, 3),
            (CGEventType::LeftMouseUp, 3),
        ] {
            let event = CGEvent::new_mouse_event(
                source(CGEventSourceStateID::Private)?,
                kind,
                screen,
                CGMouseButton::Left,
            )
            .map_err(|_| -> Failure { "Could not create a mouse event".into() })?;
            let click = i64::from(!matches!(kind, CGEventType::MouseMoved));
            let raw = event.as_ptr();
            unsafe {
                set_location(raw, local);
                for (field, value) in [
                    (MOUSE_EVENT_NUMBER, phase),
                    (MOUSE_CLICK_STATE, click),
                    (MOUSE_BUTTON_NUMBER, 0),
                    (MOUSE_SUBTYPE, 3),
                    (TARGET_PID, i64::from(pid)),
                    (WINDOW_NUMBER, window.number),
                    (CLICK_GROUP, group),
                    (WINDOW_UNDER_POINTER, window.number),
                    (WINDOW_THAT_CAN_HANDLE, window.number),
                ] {
                    set_field(raw, field, value);
                }
            }
            event.post_to_pid(pid);
            pause();
        }
        tick(CLICK_SETTLE);
        Ok(true)
    }

    fn type_text(&mut self, pid: i32, text: &str) -> Result<bool, Failure> {
        for event in keyboard(text, CGEventSourceStateID::Private)? {
            event.post_to_pid(pid);
            pause();
        }
        tick(SETTLE);
        Ok(true)
    }

    fn key(&mut self, pid: i32, key: Key) -> Result<bool, Failure> {
        for event in key_events(key, CGEventSourceStateID::Private)? {
            event.post_to_pid(pid);
            pause();
        }
        tick(SETTLE);
        Ok(true)
    }

    fn hid(&mut self, act: &Act, point: Option<Point>) -> Result<bool, Failure> {
        let state = CGEventSourceStateID::HIDSystemState;
        let events = match (act, point) {
            (Act::Type { r#type: text } | Act::Set { text, .. }, _) => keyboard(text, state)?,
            (Act::Key { key }, _) => key_events(*key, state)?,
            (Act::Scroll { .. } | Act::Open { .. }, _) => return Ok(false),
            (_, Some(point)) => [
                CGEventType::MouseMoved,
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
            ]
            .into_iter()
            .map(|kind| {
                CGEvent::new_mouse_event(
                    source(state)?,
                    kind,
                    CGPoint::new(point.x, point.y),
                    CGMouseButton::Left,
                )
                .map_err(|_| -> Failure { "Could not create a mouse event".into() })
            })
            .collect::<Result<Vec<_>, _>>()?,
            _ => return Ok(false),
        };
        for event in events {
            event.post(CGEventTapLocation::HID);
            pause();
        }
        tick(SETTLE);
        Ok(true)
    }

    fn window(&mut self) -> Option<Window<Ax>> {
        let pid = self.focused_pid()?;
        Ax::system();
        let app = Ax::application(pid);
        let front = app
            .element("AXFocusedWindow")
            .or_else(|| app.element("AXMainWindow"))?;
        let frame = front.frame()?;
        let title = front.text("AXTitle").unwrap_or_default();
        let name = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .and_then(|app| app.localizedName())
            .map(|name| name.to_string())
            .unwrap_or_default();
        let others: Vec<(Ax, Frame, String)> = app
            .list("AXWindows")
            .into_iter()
            .filter_map(|window| {
                let frame = window.frame()?;
                let title = window.text("AXTitle").unwrap_or_default();
                Some((window, frame, title))
            })
            .collect();
        let mut walk = Walk {
            window: frame,
            deadline: Instant::now() + WALK,
            visited: 0,
            found: Vec::new(),
        };
        walk.visit(front, 0);
        for (window, other, name) in others {
            if (other == frame && name == title) || name.trim().is_empty() {
                continue;
            }
            walk.found.push(Element {
                handle: window,
                role: "AXWindow".into(),
                frame: other,
                actions: vec!["AXRaise".into()],
                focusable: false,
                insertable: false,
                label: name,
                value: None,
                enabled: true,
            });
        }
        Some(Window {
            pid,
            app: name,
            title,
            frame,
            elements: walk.found,
        })
    }

    fn set_value(&mut self, element: &Ax, text: &str) -> Result<bool, Failure> {
        if !element.settable("AXValue") {
            return Ok(false);
        }
        let error = element.set("AXValue", &CFString::new(text).as_CFType());
        tick(AX_SETTLE);
        if error != kAXErrorSuccess {
            return Err(format!("AXValue returned {error}").into());
        }
        Ok(element.reading("AXValue").as_deref() == Some(text))
    }

    fn select(&mut self, element: &Ax) -> Result<bool, Failure> {
        if !element.settable("AXSelected") {
            return Ok(false);
        }
        let error = element.set("AXSelected", &CFBoolean::true_value().as_CFType());
        tick(AX_SETTLE);
        if error != kAXErrorSuccess {
            return Err(format!("AXSelected returned {error}").into());
        }
        Ok(element.flag("AXSelected").unwrap_or(false))
    }

    fn raise(&mut self, element: &Ax) -> Result<bool, Failure> {
        let action = CFString::new("AXRaise");
        let error = unsafe { AXUIElementPerformAction(element.0, action.as_concrete_TypeRef()) };
        element.set("AXMain", &CFBoolean::true_value().as_CFType());
        tick(AX_SETTLE);
        if error == kAXErrorSuccess {
            return Ok(true);
        }
        Err(format!("AXRaise returned {error}").into())
    }

    fn read(&mut self, element: &Ax) -> Option<String> {
        element.reading("AXValue")
    }

    fn app(&mut self) -> Option<String> {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .and_then(|app| app.localizedName())
            .map(|name| name.to_string())
    }

    fn activate(&mut self, app: &str) -> Result<bool, Failure> {
        let running = NSWorkspace::sharedWorkspace().runningApplications();
        let found = (0..running.count())
            .map(|index| running.objectAtIndex(index))
            .find(|running| {
                running
                    .localizedName()
                    .is_some_and(|name| name.to_string().eq_ignore_ascii_case(app))
            });
        let done = match found {
            Some(running) => running.activateWithOptions(NSApplicationActivationOptions::empty()),
            None => process::Command::new("open")
                .args(["-a", app])
                .status()?
                .success(),
        };
        tick(ACTIVATE_SETTLE);
        Ok(done)
    }

    fn scroll(&mut self, pid: i32, point: Point, lines: i32) -> Result<bool, Failure> {
        let event = CGEvent::new_scroll_event(
            source(CGEventSourceStateID::Private)?,
            ScrollEventUnit::LINE,
            1,
            -lines,
            0,
            0,
        )
        .map_err(|_| -> Failure { "Could not create a scroll event".into() })?;
        event.set_location(CGPoint::new(point.x, point.y));
        event.post_to_pid(pid);
        tick(SETTLE);
        Ok(true)
    }

    fn title(&mut self) -> Option<String> {
        let app = Ax::application(self.focused_pid()?);
        app.element("AXFocusedWindow")
            .or_else(|| app.element("AXMainWindow"))?
            .text("AXTitle")
    }

    fn cursor(&mut self) -> Option<Point> {
        let event = CGEvent::new(source(CGEventSourceStateID::CombinedSessionState).ok()?).ok()?;
        let location = event.location();
        Some(Point {
            x: location.x,
            y: location.y,
        })
    }
}

fn local(url: &str) -> String {
    let path = url.strip_prefix("file://").unwrap_or(url);
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let decoded = (bytes[at] == b'%' && at + 2 < bytes.len())
            .then(|| u8::from_str_radix(&path[at + 1..at + 3], 16).ok())
            .flatten();
        match decoded {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn close_windows(prefixes: &[String], folders: &[String]) -> usize {
    let mut closed = 0;
    for app in NSWorkspace::sharedWorkspace().runningApplications() {
        let name = app
            .localizedName()
            .map(|name| name.to_string())
            .unwrap_or_default();
        if !["Finder", "TextEdit", "Preview"].contains(&name.as_str()) {
            continue;
        }
        let pid = app.processIdentifier();
        for window in Ax::application(pid).children("AXWindows") {
            let document = window.text("AXDocument").map(|url| local(&url));
            let title = window.text("AXTitle").unwrap_or_default();
            let ours = document.as_deref().is_some_and(|path| {
                prefixes
                    .iter()
                    .any(|prefix| path.starts_with(prefix.as_str()))
            }) || (name == "Finder" && folders.contains(&title));
            if !ours {
                continue;
            }
            if let Some(close) = window.element("AXCloseButton") {
                let action = CFString::new("AXPress");
                let pressed =
                    unsafe { AXUIElementPerformAction(close.0, action.as_concrete_TypeRef()) };
                if pressed == kAXErrorSuccess {
                    closed += 1;
                }
            }
        }
    }
    closed
}

pub(super) fn front_title(app: &str) -> Option<String> {
    let running = NSWorkspace::sharedWorkspace().runningApplications();
    let pid = (0..running.count())
        .map(|index| running.objectAtIndex(index))
        .find(|running| {
            running
                .localizedName()
                .is_some_and(|name| name.to_string() == app)
                || running
                    .bundleIdentifier()
                    .is_some_and(|id| id.to_string() == app)
        })?
        .processIdentifier();
    let application = Ax::application(pid);
    application
        .element("AXFocusedWindow")
        .or_else(|| application.element("AXMainWindow"))?
        .text("AXTitle")
}
