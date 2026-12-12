use agent_desktop_core::{
    AccessibilityNode, IdentifierEvidence, ProcessIdentity, Rect, actions::capability,
    app_name_matches, refs::ref_identity::is_element_token, snapshot::SnapshotResult, tree::state,
};
use carry_agent::{
    Change,
    request::Focus,
    text::{Slot, fields, same_label},
};

pub struct TextField {
    pub slot: Slot,
    pub reference: String,
    pub bounds: Option<Rect>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FocusedField {
    app: String,
    process: ProcessIdentity,
    window: String,
    token: String,
    label: String,
}

#[derive(Default)]
pub struct FormSnapshot {
    pub fields: Vec<TextField>,
    pub focused: Option<FocusedField>,
}

fn name(node: &AccessibilityNode) -> Option<&str> {
    [&node.identity.name, &node.identity.description]
        .into_iter()
        .flatten()
        .map(|name| name.trim())
        .find(|name| !name.is_empty())
}

fn label(node: &AccessibilityNode) -> &str {
    let hint = node.presentation.hint.as_deref().map(str::trim);
    name(node)
        .or(hint.filter(|s| !s.is_empty()))
        .unwrap_or("Body")
}

fn secure(node: &AccessibilityNode) -> bool {
    state::has_state(&node.presentation.states, state::SECURE)
        || node.presentation.descriptors.subrole.as_deref() == Some("AXSecureTextField")
}

fn editable(node: &AccessibilityNode) -> bool {
    let presentation = &node.presentation;
    let blocked = [
        state::DISABLED,
        state::READONLY,
        state::HIDDEN,
        state::OFFSCREEN,
        state::BUSY,
    ];
    !secure(node)
        && !presentation
            .states
            .iter()
            .any(|s| blocked.contains(&s.as_str()))
        && capability::contains(&presentation.available_actions, capability::SET_VALUE)
}

fn collect<'a>(node: &'a AccessibilityNode, nodes: &mut Vec<&'a AccessibilityNode>) -> bool {
    let mut complete = !node.subtree_truncated
        && node
            .children_count
            .is_none_or(|total| total as usize <= node.children.len());
    if node.role == "textfield" {
        nodes.push(node);
    }
    for child in &node.children {
        complete &= collect(child, nodes);
    }
    complete
}

impl FocusedField {
    fn capture(snapshot: &SnapshotResult, nodes: &[&AccessibilityNode]) -> Option<Self> {
        let window = snapshot.owner.window()?;
        if !window.state.is_focused
            || !window.state.accessible
            || window.state.visible == Some(false)
            || window.state.minimized == Some(true)
            || window.id.trim().is_empty()
            || window.pid == 0
        {
            return None;
        }
        let mut active = nodes
            .iter()
            .copied()
            .filter(|node| state::has_state(&node.presentation.states, state::FOCUSED));
        let node = active.next()?;
        let named = name(node)?;
        if active.next().is_some() || !editable(node) || same_label(named, "") {
            return None;
        }
        let reference = node.ref_id.as_deref().filter(|id| !id.is_empty())?;
        let retained = node.identity.retained_object.as_ref()?;
        let conflicts = nodes.iter().filter(|other| {
            same_label(label(other), named)
                || other.identity.retained_object.as_ref() == Some(retained)
                || other.ref_id.as_deref() == Some(reference)
        });
        if conflicts.count() != 1 {
            return None;
        }
        let instance = window.process_instance.as_ref().filter(|s| !s.is_empty())?;
        let identity = IdentifierEvidence::default().with_retained_object(retained.clone());
        let token = identity
            .element_token()
            .filter(|token| is_element_token(token))?;
        Some(Self {
            app: window.app.clone(),
            process: ProcessIdentity::new(window.pid, instance),
            window: window.id.clone(),
            token: token.to_owned(),
            label: named.to_owned(),
        })
    }

    pub fn in_app(&self, app: &str) -> bool {
        app_name_matches(&self.app, app)
    }

    pub fn matches(&self, change: &Change) -> bool {
        self.in_app(&change.app)
            && matches!(fields(change), [field] if same_label(&field.label, &self.label))
    }
}

impl FormSnapshot {
    pub fn read(snapshot: &SnapshotResult) -> Self {
        let mut nodes = Vec::new();
        let complete = collect(&snapshot.tree, &mut nodes);
        let focused = if complete && snapshot.complete {
            FocusedField::capture(snapshot, &nodes)
        } else {
            None
        };
        let fields = nodes
            .into_iter()
            .filter_map(|node| {
                let secure = secure(node);
                let value = if secure {
                    String::new()
                } else {
                    node.identity.value.clone().unwrap_or_default()
                };
                Some(TextField {
                    slot: Slot {
                        label: label(node).to_owned(),
                        value,
                        secure,
                    },
                    reference: node.ref_id.clone()?,
                    bounds: node.presentation.bounds,
                })
            })
            .collect();
        Self { fields, focused }
    }

    pub fn retain(&mut self, expected: &FocusedField) -> Option<()> {
        if self.focused.as_ref() != Some(expected) {
            return None;
        }
        self.fields
            .retain(|entry| entry.slot.label == expected.label);
        Some(())
    }

    pub fn focus(&self, app: &str, expected: Option<&FocusedField>) -> Option<Focus> {
        let labels = self
            .fields
            .iter()
            .filter(|entry| !entry.slot.secure)
            .map(|entry| entry.slot.label.clone())
            .collect::<Vec<_>>();
        let field = expected
            .filter(|field| self.focused.as_ref() == Some(field) && field.in_app(app))
            .map(|field| field.label.clone());
        (!labels.is_empty()).then(|| Focus::Form {
            app: app.into(),
            labels,
            field,
        })
    }
}
