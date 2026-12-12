mod delivery;

use super::caret::{Editor, Metadata, Snapshot, Typeface};
use accessibility_sys::{
    AXUIElementCopyAttributeValue, AXUIElementCopyAttributeValues,
    AXUIElementCopyParameterizedAttributeValue, AXUIElementCreateApplication, AXUIElementGetPid,
    AXUIElementGetTypeID, AXUIElementIsAttributeSettable, AXUIElementRef,
    AXUIElementSetAttributeValue, AXUIElementSetMessagingTimeout, AXValueCreate, AXValueGetTypeID,
    AXValueGetValue, AXValueRef, kAXErrorAttributeUnsupported, kAXErrorNoValue, kAXErrorSuccess,
    kAXValueTypeCFRange, kAXValueTypeCGPoint, kAXValueTypeCGRect, kAXValueTypeCGSize,
};
use agent_desktop_core::{
    Deadline, DeliverySemantics, InteractionLease, ObservationOps, ProcessId, ProcessIdentity,
    SystemOps,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{complete::sensitive, text::same_label};
use carry_desktop::{locate::Foreground, marker::Rect};
use carry_observation::changes::{DENIED_APPS, NUMBERS_APPS};
use core_foundation::{
    array::CFArray,
    attributed_string::{CFAttributedString, CFAttributedStringGetAttribute},
    base::{CFRange, CFType, TCFType},
    boolean::CFBoolean,
    dictionary::{CFDictionary, CFDictionaryGetValue},
    number::CFNumber,
    string::{CFString, CFStringGetCharacters},
};
use core_graphics::{
    event::{CGEvent, CGEventFlags},
    event_source::{CGEventSource, CGEventSourceStateID},
    geometry::{CGPoint, CGRect, CGSize},
};
use delivery::{FocusedEdit, FocusedTextOps};
use objc2_app_kit::NSWorkspace;
use std::{
    ptr,
    time::{Duration, Instant},
};

const NODES: usize = 48;
const BUDGET: Duration = Duration::from_millis(70);

#[derive(Clone, PartialEq)]
struct Element(CFType);

impl Element {
    fn new(raw: CFType) -> Option<Self> {
        if raw.type_of() != unsafe { AXUIElementGetTypeID() } {
            return None;
        }
        let element = Self(raw);
        (unsafe { AXUIElementSetMessagingTimeout(element.raw(), 0.025) } == kAXErrorSuccess)
            .then_some(element)
    }

    fn raw(&self) -> AXUIElementRef {
        self.0.as_CFTypeRef() as AXUIElementRef
    }

    fn owned_by(&self, pid: i32) -> bool {
        let mut owner = 0;
        unsafe { AXUIElementGetPid(self.raw(), &mut owner) == kAXErrorSuccess && owner == pid }
    }

    fn attribute(&self, name: &str) -> Option<Option<CFType>> {
        let name = CFString::new(name);
        let mut raw = ptr::null();
        let status = unsafe {
            AXUIElementCopyAttributeValue(self.raw(), name.as_concrete_TypeRef(), &mut raw)
        };
        if status == kAXErrorSuccess && !raw.is_null() {
            Some(Some(unsafe { CFType::wrap_under_create_rule(raw) }))
        } else {
            (status == kAXErrorNoValue || status == kAXErrorAttributeUnsupported).then_some(None)
        }
    }

    fn element(&self, name: &str) -> Option<Self> {
        Self::new(self.attribute(name)??)
    }

    fn text(&self, name: &str) -> Option<Option<String>> {
        match self.attribute(name)? {
            Some(value) => {
                let text = value.downcast::<CFString>()?;
                let length = text.char_len();
                if !(0..=4096).contains(&length) {
                    return None;
                }
                let mut units = vec![0; length as usize];
                unsafe {
                    CFStringGetCharacters(
                        text.as_concrete_TypeRef(),
                        CFRange::init(0, length),
                        units.as_mut_ptr(),
                    );
                }
                String::from_utf16(&units).ok().map(Some)
            }
            None => Some(None),
        }
    }

    fn flag(&self, name: &str) -> Option<Option<bool>> {
        match self.attribute(name)? {
            Some(value) => Some(Some(value.downcast::<CFBoolean>()?.into())),
            None => Some(None),
        }
    }

    fn editable(&self, role: &str) -> Option<bool> {
        let name = CFString::new("AXSelectedText");
        let mut settable = 0;
        let status = unsafe {
            AXUIElementIsAttributeSettable(self.raw(), name.as_concrete_TypeRef(), &mut settable)
        };
        let marked = match self.attribute("AXTextInputMarkedRange")? {
            Some(raw) => decode_range(&raw)?.length,
            None => 0,
        };
        Some(
            super::caret::can_insert(
                role,
                self.flag("AXEnabled")?,
                status == kAXErrorSuccess && settable != 0,
                self.flag("AXFocused")??,
                marked,
            ) && self.flag("AXIsEditable")? != Some(false)
                && self.flag("AXEditable")? != Some(false)
                && self.flag("AXHidden")? != Some(true)
                && self.flag("AXVisible")? != Some(false)
                && self.flag("AXProtectedContent")? != Some(true),
        )
    }

    fn bounds(&self) -> Option<Rect> {
        let point = self.attribute("AXPosition")??;
        let size = self.attribute("AXSize")??;
        let mut rect = CGRect::new(&CGPoint::new(0., 0.), &CGSize::new(0., 0.));
        if point.type_of() != unsafe { AXValueGetTypeID() }
            || size.type_of() != unsafe { AXValueGetTypeID() }
        {
            return None;
        }
        let ok = unsafe {
            AXValueGetValue(
                point.as_CFTypeRef() as AXValueRef,
                kAXValueTypeCGPoint,
                ptr::from_mut(&mut rect.origin).cast(),
            ) && AXValueGetValue(
                size.as_CFTypeRef() as AXValueRef,
                kAXValueTypeCGSize,
                ptr::from_mut(&mut rect.size).cast(),
            )
        };
        ok.then(|| area(rect))
    }

    fn selection(&self) -> Option<(CFType, CFRange)> {
        let raw = self.attribute("AXSelectedTextRange")??;
        let range = decode_range(&raw)?;
        if range.length != 0 || range.location < 0 {
            return None;
        }
        if let Some(ranges) = self.attribute("AXSelectedTextRanges")? {
            let ranges = ranges.downcast::<CFArray>()?;
            if ranges.len() != 1 {
                return None;
            }
            let only = unsafe { CFType::wrap_under_get_rule(*ranges.get(0)?) };
            if decode_range(&only)? != range {
                return None;
            }
        }
        Some((raw, range))
    }

    fn previous(&self, end: isize) -> Option<Rect> {
        if end <= 0 {
            return None;
        }
        let range = CFRange {
            location: end - 1,
            length: 1,
        };
        let raw = unsafe { AXValueCreate(kAXValueTypeCFRange, ptr::from_ref(&range).cast()) };
        if raw.is_null() {
            return None;
        }
        self.caret(&unsafe { CFType::wrap_under_create_rule(raw.cast()) })
    }

    fn caret(&self, selection: &CFType) -> Option<Rect> {
        let name = CFString::new("AXBoundsForRange");
        let mut raw = ptr::null();
        let status = unsafe {
            AXUIElementCopyParameterizedAttributeValue(
                self.raw(),
                name.as_concrete_TypeRef(),
                selection.as_CFTypeRef(),
                &mut raw,
            )
        };
        if status != kAXErrorSuccess || raw.is_null() {
            return None;
        }
        let value = unsafe { CFType::wrap_under_create_rule(raw) };
        if value.type_of() != unsafe { AXValueGetTypeID() } {
            return None;
        }
        let mut rect = CGRect::new(&CGPoint::new(0., 0.), &CGSize::new(0., 0.));
        unsafe {
            AXValueGetValue(
                value.as_CFTypeRef() as AXValueRef,
                kAXValueTypeCGRect,
                ptr::from_mut(&mut rect).cast(),
            )
        }
        .then(|| area(rect))
    }

    fn tail(&self, expected: &Metadata) -> Option<String> {
        let count = self
            .attribute("AXNumberOfCharacters")??
            .downcast::<CFNumber>()?
            .to_i64()?;
        let next = (count > expected.location as i64)
            .then(|| self.substring(expected.location, 1))
            .flatten();
        if !super::caret::paragraph_end(expected.location, count, next.as_deref()) {
            return None;
        }
        let length = isize::try_from(expected.sample_len()?).ok()?;
        self.substring(expected.location - length, length)
    }

    fn substring(&self, location: isize, length: isize) -> Option<String> {
        if length == 0 {
            return Some(String::new());
        }
        let range = CFRange::init(location, length);
        let raw = unsafe { AXValueCreate(kAXValueTypeCFRange, ptr::from_ref(&range).cast()) };
        if raw.is_null() {
            return None;
        }
        let input = unsafe { CFType::wrap_under_create_rule(raw.cast()) };
        let name = CFString::new("AXStringForRange");
        let mut output = ptr::null();
        let status = unsafe {
            AXUIElementCopyParameterizedAttributeValue(
                self.raw(),
                name.as_concrete_TypeRef(),
                input.as_CFTypeRef(),
                &mut output,
            )
        };
        if status != kAXErrorSuccess || output.is_null() {
            return None;
        }
        let value = unsafe { CFType::wrap_under_create_rule(output) }.downcast::<CFString>()?;
        (value.char_len() == length).then(|| value.to_string())
    }

    fn children(&self, limit: usize) -> Option<Vec<Self>> {
        let mut raw = ptr::null();
        let name = CFString::new("AXChildren");
        let status = unsafe {
            AXUIElementCopyAttributeValues(
                self.raw(),
                name.as_concrete_TypeRef(),
                0,
                (limit + 1) as isize,
                &mut raw,
            )
        };
        if status == kAXErrorNoValue || status == kAXErrorAttributeUnsupported {
            return Some(vec![]);
        }
        if status != kAXErrorSuccess || raw.is_null() {
            return None;
        }
        let children: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(raw) };
        if children.len() > limit as isize {
            return None;
        }
        children
            .iter()
            .map(|value| Self::new(value.clone()))
            .collect()
    }
}

fn decode_range(value: &CFType) -> Option<CFRange> {
    if value.type_of() != unsafe { AXValueGetTypeID() } {
        return None;
    }
    let mut range = CFRange::init(0, 0);
    unsafe {
        AXValueGetValue(
            value.as_CFTypeRef() as AXValueRef,
            kAXValueTypeCFRange,
            ptr::from_mut(&mut range).cast(),
        )
    }
    .then_some(range)
}

fn area(rect: CGRect) -> Rect {
    Rect {
        x: rect.origin.x,
        y: rect.origin.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

#[derive(Clone, PartialEq)]
pub struct Active {
    owner: Foreground,
    pid: i32,
    app: Element,
    window: Element,
    field: Element,
}

impl Snapshot<Active> {
    pub fn typeface(&self) -> Option<(Typeface, char)> {
        let last = self.prefix().chars().next_back()?;
        if last.len_utf16() != 1 || !self.editor.focused() {
            return None;
        }
        let field = &self.editor.field;
        let end = isize::try_from(self.utf16()).ok()?;
        let width = field.previous(end)?.width;
        let range = CFRange::init(end.checked_sub(1)?, 1);
        let raw = unsafe { AXValueCreate(kAXValueTypeCFRange, ptr::from_ref(&range).cast()) };
        if raw.is_null() {
            return None;
        }
        let range = unsafe { CFType::wrap_under_create_rule(raw.cast()) };
        let attribute = CFString::new("AXAttributedStringForRange");
        let mut output = ptr::null();
        let status = unsafe {
            AXUIElementCopyParameterizedAttributeValue(
                field.raw(),
                attribute.as_concrete_TypeRef(),
                range.as_CFTypeRef(),
                &mut output,
            )
        };
        if status != kAXErrorSuccess || output.is_null() {
            return None;
        }
        let text =
            unsafe { CFType::wrap_under_create_rule(output) }.downcast::<CFAttributedString>()?;
        if text.char_len() != 1 {
            return None;
        }
        let font = unsafe {
            CFAttributedStringGetAttribute(
                text.as_concrete_TypeRef(),
                0,
                CFString::new("AXFont").as_concrete_TypeRef(),
                ptr::null_mut(),
            )
        };
        if font.is_null() {
            return None;
        }
        let font = unsafe { CFType::wrap_under_get_rule(font) }.downcast::<CFDictionary>()?;
        let property = |name| {
            let item = unsafe {
                CFDictionaryGetValue(
                    font.as_concrete_TypeRef(),
                    CFString::new(name).as_CFTypeRef(),
                )
            };
            (!item.is_null()).then(|| unsafe { CFType::wrap_under_get_rule(item) })
        };
        let name = property("AXFontName")?.downcast::<CFString>()?;
        if name.char_len() > 128 {
            return None;
        }
        let points = property("AXFontSize")?.downcast::<CFNumber>()?.to_f64()?;
        Some((Typeface::new(&name.to_string(), points, width)?, last))
    }

    pub fn expose(process: ProcessIdentity) -> Option<()> {
        let desktop = MacOSAdapter::new();
        let lease = desktop
            .acquire_interaction_lease(Deadline::after(2550).ok()?)
            .ok()?;
        let front = desktop
            .focused_app(Deadline::from_duration(BUDGET).ok()?)
            .ok()??;
        if front.pid != process.pid || front.process_instance.as_ref() != Some(&process.instance) {
            return None;
        }
        desktop
            .activate_renderer_accessibility(process, &lease)
            .ok()
    }

    pub fn read(app: &str, hidden: &mut Option<ProcessIdentity>) -> Option<Self> {
        let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let bundle = front.bundleIdentifier()?.to_string();
        let pid = front.processIdentifier();
        if pid <= 0
            || DENIED_APPS.contains(&bundle.as_str())
            || NUMBERS_APPS.contains(&bundle.as_str())
            || bundle != app
        {
            return None;
        }
        let owner = Foreground::capture(
            &MacOSAdapter::new(),
            app,
            Deadline::from_duration(BUDGET).ok()?,
        )?;
        if owner.process.pid.get() != pid as u32 {
            return None;
        }
        let raw = unsafe { AXUIElementCreateApplication(pid) };
        if raw.is_null() {
            return None;
        }
        let root = Element::new(unsafe { CFType::wrap_under_create_rule(raw.cast()) })?;
        let field = root.element("AXFocusedUIElement")?;
        if !field.owned_by(pid) {
            return None;
        }
        match field.text("AXRole")??.as_str() {
            "AXTextField" | "AXTextArea" => {}
            "AXScrollArea" | "AXWebArea" => {
                *hidden = Some(owner.process);
                return None;
            }
            _ => return None,
        }
        let window = root.element("AXFocusedWindow")?;
        if !window.owned_by(pid) || field.element("AXWindow")? != window {
            return None;
        }
        Self::capture(
            app,
            Active {
                owner,
                pid,
                app: root,
                window,
                field,
            },
        )
    }
}

fn grid_role(role: &str) -> bool {
    matches!(
        role,
        "AXTable"
            | "AXGrid"
            | "AXRow"
            | "AXColumn"
            | "AXCell"
            | "AXOutline"
            | "AXTableRow"
            | "AXOutlineRow"
    )
}

enum Input {
    Field(CFString, CFString),
    Document(CGEvent, CGEvent, isize),
}

struct Suffix<'a> {
    editor: &'a Active,
    before: isize,
    input: Input,
}

impl FocusedEdit for Suffix<'_> {
    fn owner(&self) -> &Foreground {
        &self.editor.owner
    }

    fn dispatch(self, lease: &InteractionLease) -> DeliverySemantics {
        let target = self.editor;
        let deadline = lease.deadline();
        if target
            .field
            .selection()
            .is_none_or(|(_, range)| range.location != self.before)
            || !target.focused()
            || deadline.is_expired()
        {
            return DeliverySemantics::NotDelivered;
        }
        let sent = match self.input {
            Input::Field(key, text) => unsafe {
                AXUIElementSetAttributeValue(
                    target.field.raw(),
                    key.as_concrete_TypeRef(),
                    text.as_CFTypeRef(),
                ) == kAXErrorSuccess
            },
            Input::Document(down, up, expected) => {
                down.post_to_pid(target.pid);
                up.post_to_pid(target.pid);
                deadline.poll_until(
                    Duration::from_millis(140),
                    Duration::from_millis(6),
                    || {
                        if !target.focused() {
                            return Some(false);
                        }
                        let (_, range) = target.field.selection()?;
                        (range.location != self.before).then_some(range.location == expected)
                    },
                    Option::is_some,
                ) == Some(true)
            }
        };
        if sent {
            DeliverySemantics::DeliveredUnverified
        } else {
            DeliverySemantics::DeliveryUncertain
        }
    }
}

impl Active {
    fn prepare(&self, suffix: &str) -> Option<Suffix<'_>> {
        let (_, before) = self.field.selection()?;
        let input = match self.field.text("AXRole")??.as_str() {
            "AXTextArea" => {
                let units = isize::try_from(suffix.encode_utf16().count()).ok()?;
                if !(1..=carry_agent::complete::MAX_SUFFIX_UNITS as isize).contains(&units) {
                    return None;
                }
                let event = |down| {
                    let source = CGEventSource::new(CGEventSourceStateID::Private).ok()?;
                    let key = CGEvent::new_keyboard_event(source, 0, down).ok()?;
                    key.set_flags(CGEventFlags::empty());
                    Some(key)
                };
                let down = event(true)?;
                down.set_string(suffix);
                Input::Document(down, event(false)?, before.location.checked_add(units)?)
            }
            "AXTextField" => Input::Field(CFString::new("AXSelectedText"), CFString::new(suffix)),
            _ => return None,
        };
        Some(Suffix {
            editor: self,
            before: before.location,
            input,
        })
    }

    fn in_grid(&self, deadline: Instant) -> Option<bool> {
        let mut node = self.field.clone();
        for _ in 0..12 {
            if Instant::now() >= deadline {
                return None;
            }
            node = node.element("AXParent")?;
            if node == self.window {
                return Some(false);
            }
            if grid_role(&node.text("AXRole")??)
                || node.text("AXSubrole")?.as_deref().is_some_and(grid_role)
            {
                return Some(true);
            }
        }
        None
    }

    fn unique(&self, label: &str, deadline: Instant) -> Option<bool> {
        let mut pending = vec![self.window.clone()];
        let mut left = NODES;
        let mut seen = false;
        while let Some(element) = pending.pop() {
            if Instant::now() >= deadline || !element.owned_by(self.pid) {
                return None;
            }
            left = left.checked_sub(1)?;
            if element == self.field {
                if seen {
                    return Some(false);
                }
                seen = true;
                continue;
            }
            let role = element.text("AXRole")??;
            if matches!(role.as_str(), "AXTextField" | "AXTextArea" | "AXComboBox") {
                for key in ["AXTitle", "AXDescription", "AXPlaceholderValue"] {
                    if element
                        .text(key)?
                        .is_some_and(|other| same_label(&other, label))
                    {
                        return Some(false);
                    }
                }
                continue;
            }
            if grid_role(&role) {
                continue;
            }
            pending.extend(element.children(left.checked_sub(pending.len())?)?);
        }
        Some(seen)
    }
}

impl Editor for Active {
    type Lease = InteractionLease;

    fn acquire(&self) -> Option<Self::Lease> {
        self.owner.acquire(&MacOSAdapter::new())
    }

    fn focused(&self) -> bool {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .is_some_and(|front| {
                front.processIdentifier() == self.pid
                    && front
                        .bundleIdentifier()
                        .is_some_and(|id| id.to_string() == self.owner.bundle)
            })
            && self.app.element("AXFocusedUIElement").as_ref() == Some(&self.field)
            && self.app.element("AXFocusedWindow").as_ref() == Some(&self.window)
    }

    fn metadata(&self) -> Option<Metadata> {
        let deadline = Instant::now() + BUDGET;
        let field = &self.field;
        let role = field.text("AXRole")??;
        let subrole = field.text("AXSubrole")?;
        let document = role == "AXTextArea" && subrole.is_none();
        if !(document
            || (role == "AXTextField"
                && matches!(subrole.as_deref(), None | Some("AXStandardTextField"))))
            || self.window.flag("AXMinimized")? == Some(true)
            || self.window.flag("AXProtectedContent")? == Some(true)
            || field.element("AXWindow")? != self.window
        {
            return None;
        }
        let editable = field.editable(&role)?;
        if !editable {
            return None;
        }
        let (raw, range) = field.selection()?;
        let grid = self.in_grid(deadline)?;
        if grid {
            return None;
        }
        let title = field.text("AXTitle")?;
        let description = field.text("AXDescription");
        let identifier = field.text("AXIdentifier")?;
        let heading = self.window.text("AXTitle")?;
        let identified = [&identifier, &heading]
            .into_iter()
            .all(|text| text.as_deref().is_some_and(|s| !s.trim().is_empty()));
        let label = super::caret::editor_label(
            document,
            title.as_deref(),
            description.as_ref().map(|value| value.as_deref()),
            identified,
        )?
        .to_owned();
        let hints: Vec<String> = [
            title,
            description.flatten(),
            field.text("AXPlaceholderValue")?,
            identifier,
            heading,
        ]
        .into_iter()
        .flatten()
        .collect();
        if sensitive(&label) || hints.iter().any(|text| sensitive(text)) || !self.focused() {
            return None;
        }
        let bounds = field.bounds()?;
        let raw_caret = field.caret(&raw);
        let measured = (range.location > 0)
            .then(|| {
                let time = deadline.checked_duration_since(Instant::now())?;
                MacOSAdapter::new()
                    .get_focused_insertion_caret(
                        Some(ProcessId::new(self.pid as u32)),
                        Deadline::from_duration(time).ok()?,
                    )
                    .ok()
                    .flatten()
                    .map(|r| Rect {
                        x: r.x,
                        y: r.y,
                        width: r.width,
                        height: r.height,
                    })
            })
            .flatten();
        let caret = if measured.is_none() && raw_caret?.y < bounds.y {
            super::caret::aligned(
                bounds,
                raw_caret?,
                range.location,
                field.previous(range.location),
            )?
        } else {
            super::caret::insertion(bounds, raw_caret, measured, range.location)?
        };
        let window = self.window.bounds()?;
        if !(window.x..window.x + window.width).contains(&caret.x)
            || !(window.y..window.y + window.height).contains(&caret.y)
        {
            return None;
        }
        let line = match field.attribute("AXInsertionPointLineNumber")? {
            Some(number) => number.downcast::<CFNumber>()?.to_i64()?,
            None => 0,
        };
        let multiline = document
            || line != 0
            || field.flag("AXMultiline")?.unwrap_or(false)
            || field.flag("AXMultiLine")?.unwrap_or(false);
        if multiline && !document {
            return None;
        }
        let unique = document || self.unique(&label, deadline)?;
        (Instant::now() < deadline).then_some(Metadata {
            role,
            subrole,
            label,
            hints,
            unique,
            editable,
            multiline,
            grid,
            bounds,
            caret,
            location: range.location,
            length: range.length,
        })
    }

    fn value(&self, expected: &Metadata) -> Option<String> {
        if self.field.text("AXRole")?? != expected.role
            || self.field.text("AXSubrole")? != expected.subrole
            || self.field.flag("AXProtectedContent")? == Some(true)
            || !self.focused()
        {
            return None;
        }
        let value = if expected.multiline {
            self.field.tail(expected)?
        } else {
            self.field.text("AXValue")??
        };
        if !self.focused() {
            return None;
        }
        let (_, range) = self.field.selection()?;
        (range.location == expected.location && range.length == 0).then_some(value)
    }

    fn insert(
        &self,
        lease: &Self::Lease,
        suffix: &str,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let Some(edit) = self.prepare(suffix) else {
            return Ok(false);
        };
        MacOSAdapter::new().insert_focused_text(lease, edit, current)
    }
}
