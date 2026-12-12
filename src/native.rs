use crate::{Observation, Surface, text};
use agent_desktop_core::{
    AccessibilityNode, Action, ActionRequest, Deadline, DeliverySemantics, PlatformAdapter, Rect,
    RefEntry, TreeOptions, WindowInfo, app_name_matches, ref_action,
    refs::{ref_identity::element_token, resolve_saved_ref::resolve_saved_ref},
    snapshot,
};
#[cfg(target_os = "linux")]
use agent_desktop_linux::LinuxAdapter as Platform;
#[cfg(target_os = "macos")]
use agent_desktop_macos::MacOSAdapter as Platform;
#[cfg(target_os = "windows")]
use agent_desktop_windows::WindowsAdapter as Platform;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::io::{self, ErrorKind};

pub struct Native {
    app: String,
    context: Vec<String>,
    desktop: Box<dyn PlatformAdapter>,
    revision: String,
    bound: BTreeMap<String, Binding>,
    foreground: bool,
    pid: u32,
}

struct Binding {
    entry: RefEntry,
    bounds: Option<Rect>,
    edit: Edit,
}

enum Edit {
    Empty { focused: bool },
    Manual([u8; 32]),
    Other,
}

fn valid_name(s: &str) -> bool {
    text::visible(s) && !s.chars().any(char::is_control)
}

fn key(label: &str) -> String {
    text::visible_key(label)
        .trim_end_matches(':')
        .trim()
        .to_lowercase()
}

fn sensitive(name: &str) -> bool {
    let name = text::visible_key(name).to_lowercase();
    let compact: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    [
        "password",
        "passcode",
        "passphrase",
        "secret",
        "token",
        "payment",
        "creditcard",
        "cardnumber",
        "securitycode",
        "verificationcode",
        "onetime",
        "apikey",
    ]
    .iter()
    .any(|term| compact.contains(term))
        || name
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| matches!(word, "pin" | "otp" | "cvv" | "cvc" | "ssn"))
}

fn named(node: &AccessibilityNode) -> Option<&str> {
    [
        &node.identity.name,
        &node.identity.description,
        &node.presentation.descriptors.placeholder,
    ]
    .into_iter()
    .flatten()
    .map(|name| name.trim())
    .find(|name| !name.is_empty())
}

fn label(node: &AccessibilityNode) -> &str {
    named(node)
        .or(node.presentation.hint.as_deref())
        .unwrap_or("Body")
}

fn usable(window: &WindowInfo, app: &str) -> bool {
    app_name_matches(&window.app, app)
        && !window.id.trim().is_empty()
        && window.pid.get() != 0
        && window.pid.get() != std::process::id()
        && window
            .process_instance
            .as_ref()
            .is_some_and(|id| !id.trim().is_empty())
        && window.state.accessible
        && window.state.visible != Some(false)
        && window.state.minimized != Some(true)
}

fn readable(states: &[String]) -> bool {
    !states.iter().any(|s| {
        matches!(
            s.as_str(),
            "secure" | "disabled" | "hidden" | "offscreen" | "busy"
        )
    })
}

fn writable(states: &[String], actions: &[String]) -> bool {
    !states.iter().any(|s| s == "readonly") && actions.iter().any(|s| s == "SetValue")
}

fn collect<'a>(
    node: &'a AccessibilityNode,
    visible: bool,
    fields: &mut BTreeMap<String, Option<&'a AccessibilityNode>>,
    revision: &mut Sha256,
) -> io::Result<()> {
    if node.subtree_truncated
        || node
            .children_count
            .is_some_and(|n| n as usize > node.children.len())
    {
        return Err(ErrorKind::InvalidData.into());
    }
    let visible = visible && readable(&node.presentation.states);
    if node.role == "textfield" {
        let name = label(node);
        let key = key(name);
        let eligible = visible
            && valid_name(name)
            && !key.is_empty()
            && !node.identity.native_id_is_positional
            && ![
                node.identity.name.as_deref(),
                node.identity.description.as_deref(),
                node.presentation.descriptors.placeholder.as_deref(),
                node.identity.native_id.as_ref().map(|id| id.value.as_str()),
            ]
            .into_iter()
            .flatten()
            .any(sensitive)
            && node.presentation.descriptors.subrole.as_deref() != Some("AXSecureTextField");
        fields
            .entry(key)
            .and_modify(|entry| *entry = None)
            .or_insert(eligible.then_some(node));
    } else if matches!(
        node.role.as_str(),
        "window" | "dialog" | "sheet" | "document" | "webarea" | "form"
    ) {
        let id = &node.identity;
        revision.update(serde_json::to_vec(&(
            &node.role,
            &id.name,
            &id.description,
            &id.native_id,
            &id.retained_object,
            &node.presentation.descriptors.subrole,
            (node.role == "webarea").then_some(&id.value),
        ))?);
    }
    for child in &node.children {
        collect(child, visible, fields, revision)?;
    }
    Ok(())
}

impl Native {
    pub fn foreground_pid(&self) -> Option<u32> {
        self.foreground.then_some(self.pid)
    }
    pub fn foreground(&self) -> bool {
        self.foreground
    }

    pub fn focused(&self) -> Option<&str> {
        let mut active = self
            .bound
            .iter()
            .filter(|(_, field)| matches!(field.edit, Edit::Empty { focused: true }));
        let (name, _) = active.next()?;
        active.next().is_none().then_some(name)
    }

    pub fn bounds(&self, label: &str) -> Option<(f32, f32, f32, f32)> {
        let rect = self.bound.get(label)?.bounds?.validate().ok()?;
        (rect.width > 0. && rect.height > 0.).then_some((
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
        ))
    }

    pub fn new(app: &str) -> io::Result<Self> {
        Self::with_adapter(app, None, Platform::new())
    }

    pub fn observe(app: &str, item: &str, facts: &[String]) -> io::Result<Self> {
        Self::with_adapter(app, Some((item, facts)), Platform::new())
    }

    pub fn with_adapter(
        app: &str,
        context: Option<(&str, &[String])>,
        desktop: impl PlatformAdapter + 'static,
    ) -> io::Result<Self> {
        if !valid_name(app) || app.trim().bytes().all(|b| b.is_ascii_digit()) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut labels = Vec::new();
        if let Some((item, facts)) = context {
            let mut seen = BTreeSet::new();
            for label in std::iter::once(item).chain(facts.iter().map(String::as_str)) {
                let key = key(label);
                if !valid_name(label) || key.is_empty() || !seen.insert(key) {
                    return Err(ErrorKind::InvalidInput.into());
                }
                labels.push(label.to_owned());
            }
            labels[1..].sort();
        }
        Ok(Self {
            app: app.into(),
            desktop: Box::new(desktop),
            context: labels,
            revision: String::new(),
            bound: BTreeMap::new(),
            foreground: false,
            pid: 0,
        })
    }
}

fn live(
    desktop: &dyn PlatformAdapter,
    entry: &RefEntry,
    target: bool,
) -> io::Result<(String, bool, Option<Rect>)> {
    let deadline = Deadline::after(800).map_err(io::Error::other)?;
    let handle =
        resolve_saved_ref(desktop, entry, deadline, None).map_err(|_| ErrorKind::NotFound)?;
    let live = desktop
        .get_live_element(&handle, deadline)
        .map_err(|_| ErrorKind::InvalidData)?;
    let state = live.state;
    let ids = &live.identity.identifiers;
    if element_token(entry).is_some_and(|token| ids.element_token() != Some(token))
        || entry
            .identity
            .native_id
            .as_ref()
            .is_some_and(|id| !ids.identifiers().contains(id))
        || !live.states_complete
        || state.role != "textfield"
        || state.enabled == Some(false)
        || state.hidden == Some(true)
        || state.offscreen == Some(true)
        || !readable(&state.states)
        || (target && !writable(&state.states, &live.available_actions))
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let focused = state.states.iter().any(|s| s == "focused");
    Ok((
        state.value.ok_or(ErrorKind::InvalidData)?,
        focused,
        live.bounds,
    ))
}

impl Surface for Native {
    fn can_present(&self, changes: &[crate::Change]) -> bool {
        matches!(changes, [one] if self.focused() == Some(one.field.as_str()))
    }

    fn demonstrated(&self, field: &str) -> bool {
        !self.context.is_empty()
            && self
                .bound
                .get(field)
                .is_some_and(|b| matches!(b.edit, Edit::Manual(_)))
    }

    fn read(&mut self) -> io::Result<Observation> {
        self.foreground = false;
        let mut previous = std::mem::take(&mut self.bound);
        let desktop = &*self.desktop;
        let options = TreeOptions {
            include_bounds: true,
            max_depth: 40,
            ..TreeOptions::default()
        };
        let snapshot = snapshot::build(
            desktop,
            &options,
            Some(&self.app),
            None,
            Deadline::after(1500).map_err(io::Error::other)?,
        )
        .map_err(|_| io::Error::other("Could not read the named app"))?;
        let window = snapshot
            .owner
            .window()
            .filter(|window| snapshot.complete && usable(window, &self.app))
            .ok_or(ErrorKind::InvalidData)?;
        let foreground = desktop
            .focused_window(Deadline::after(800).map_err(io::Error::other)?)
            .ok()
            .flatten()
            .is_some_and(|active| {
                active.id == window.id
                    && active.pid == window.pid
                    && active.process_instance == window.process_instance
            });
        let scope = serde_json::to_string(&("native", &window.app, &self.context))?;
        let mut digest = Sha256::new();
        digest.update(serde_json::to_vec(&(
            &scope,
            &window.id,
            &window.title,
            window.pid,
            &window.process_instance,
        ))?);
        let mut nodes = BTreeMap::new();
        collect(&snapshot.tree, true, &mut nodes, &mut digest)?;
        let mut entries = BTreeMap::new();
        for node in nodes.into_values().flatten() {
            let name = label(node);
            if named(node).is_none() && self.context.iter().any(|c| c == name) {
                continue;
            }
            if let Some(entry) = node
                .ref_id
                .as_deref()
                .and_then(|id| snapshot.refmap.get(id))
            {
                let id = &node.identity;
                digest.update(serde_json::to_vec(&(
                    name,
                    &id.name,
                    &id.description,
                    &id.native_id,
                    &id.retained_object,
                    &node.presentation.descriptors.subrole,
                    &entry.scope.chain,
                ))?);
                entries.insert(name, entry);
            }
        }
        let mut facts = BTreeMap::new();
        let mut item = String::new();
        for (index, label) in self.context.iter().enumerate() {
            let entry = entries.remove(label.as_str()).ok_or(ErrorKind::NotFound)?;
            let (value, ..) = live(desktop, entry, false)?;
            if index == 0 && valid_name(&value) {
                item = value;
            } else if index > 0 && text::visible(&value) {
                facts.insert(label.clone(), value);
            } else {
                return Err(ErrorKind::InvalidData.into());
            }
        }
        digest.update(item.as_bytes());
        let mut revision = String::with_capacity(64);
        for byte in digest.finalize() {
            write!(revision, "{byte:02x}").map_err(io::Error::other)?;
        }
        if self.revision != revision {
            previous.clear();
        }
        if item.is_empty() {
            item.clone_from(&revision);
        }
        let mut fields = BTreeMap::new();
        let mut bound = BTreeMap::new();
        for (name, entry) in entries {
            if !writable(
                &entry.capabilities.states,
                &entry.capabilities.available_actions,
            ) {
                continue;
            }
            let (mut binding, value, focused, bounds) = if let Some(old) = previous.remove(name) {
                let (value, focused, bounds) = live(desktop, &old.entry, true)?;
                (old, value, focused, bounds)
            } else if entry.identity.value.is_none()
                && let Ok((value, focused, bounds)) = live(desktop, entry, true)
                && value.is_empty()
            {
                (
                    Binding {
                        entry: entry.clone(),
                        edit: Edit::Other,
                        bounds,
                    },
                    value,
                    focused,
                    bounds,
                )
            } else {
                continue;
            };
            binding.bounds = bounds;
            binding.edit = match binding.edit {
                _ if value.is_empty() => Edit::Empty {
                    focused: foreground && focused,
                },
                Edit::Empty { focused: was } if foreground && (was || focused) => {
                    Edit::Manual(Sha256::digest(&value).into())
                }
                Edit::Manual(last) => {
                    let current = Sha256::digest(&value).into();
                    if current == last || (foreground && focused) {
                        Edit::Manual(current)
                    } else {
                        Edit::Other
                    }
                }
                _ => Edit::Other,
            };
            bound.insert(name.to_owned(), binding);
            fields.insert(name.to_owned(), value);
        }
        self.pid = window.pid.get();
        self.foreground = foreground;
        self.bound = bound;
        self.revision.clone_from(&revision);
        Ok(Observation {
            scope,
            item,
            revision,
            facts,
            fields,
        })
    }

    fn write(&mut self, approved: crate::Approved<'_>) -> io::Result<()> {
        let before = approved.before();
        let field = approved.field();
        if self.revision != before.revision
            || self.focused() != Some(field)
            || self.read()? != *before
            || self.focused() != Some(field)
        {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let binding = self.bound.get_mut(field).ok_or(ErrorKind::NotFound)?;
        let (value, focused, _) = live(&*self.desktop, &binding.entry, true)?;
        if !focused || !value.is_empty() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let change = approved.authorize()?;
        let request = ActionRequest::headless(Action::SetValue(change.value.clone()));
        binding.edit = Edit::Other;
        let action = ref_action::execute_entry(&*self.desktop, &binding.entry, request)
            .map_err(|_| io::Error::other("Could not set the selected field"))?;
        if !matches!(
            action.disposition(),
            DeliverySemantics::DeliveredVerified | DeliverySemantics::DeliveredUnverified
        ) {
            return Err(io::Error::other("Field delivery was not confirmed"));
        }
        Ok(())
    }
}
