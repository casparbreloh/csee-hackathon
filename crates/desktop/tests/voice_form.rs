#![cfg(target_os = "macos")]

use agent_desktop_core::{
    AccessibilityNode, NodeIdentity, NodePresentation, RefMap, SnapshotOwner, WindowInfo,
    WindowState, refs::ref_identity::tagged_element_token, snapshot::SnapshotResult,
};
use carry_agent::{
    Target,
    live::Desk,
    request::{Focus, Intent, Reads, intent, parse},
    text::Slot,
};
use carry_desktop::talk::form::FormSnapshot;

fn field(label: &str, id: &str, focused: bool) -> AccessibilityNode {
    AccessibilityNode {
        ref_id: Some(format!("@sdemo:e{id}")),
        role: "textfield".into(),
        identity: NodeIdentity {
            name: Some(label.into()),
            value: Some("Open".into()),
            retained_object: Some(tagged_element_token(&format!("axtok2:41:fern:0{id}"))),
            ..Default::default()
        },
        presentation: NodePresentation {
            states: focused.then(|| "focused".into()).into_iter().collect(),
            available_actions: vec!["SetValue".into()],
            ..Default::default()
        },
        children_count: None,
        subtree_truncated: false,
        children: vec![],
    }
}

fn snapshot() -> SnapshotResult {
    let tree = AccessibilityNode {
        role: "window".into(),
        children: vec![field("Kind", "1", false), field("Status", "2", true)],
        ..field("Desk", "3", false)
    };
    SnapshotResult {
        owner: SnapshotOwner::Window(WindowInfo {
            id: "w-7".into(),
            title: "Changes".into(),
            app: "Sprout".into(),
            pid: 41_u32.into(),
            process_instance: Some("fern".into()),
            bounds: None,
            state: WindowState {
                is_focused: true,
                ..Default::default()
            },
        }),
        tree,
        refmap: RefMap::new(),
        snapshot_id: Some("sdemo".into()),
        complete: true,
        nodes_observed: 3,
        identity_unproven: None,
    }
}

struct Office(FormSnapshot);

impl Desk for Office {
    type Error = ();

    fn frontmost(&mut self, app: &str) -> bool {
        app == "Sprout"
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, ()> {
        Ok(self
            .0
            .fields
            .iter()
            .map(|field| field.slot.clone())
            .collect())
    }

    fn table(&mut self, _: &str, _: &str) -> Result<Vec<Vec<String>>, ()> {
        Err(())
    }

    fn folder(&mut self, _: &str, _: &str) -> Result<Vec<String>, ()> {
        Err(())
    }
}

#[test]
fn a_spoken_pronoun_offers_the_focused_field_and_keeps_its_identity() {
    let mut ax = snapshot();
    let target = FormSnapshot::read(&ax).focused.unwrap();
    ax.tree.children[1].ref_id = Some("@snext:e8".into());
    let mut office = Office(FormSnapshot::read(&ax));
    let focus = office.0.focus("Sprout", Some(&target)).unwrap();
    let reads = Reads::take(&focus, &mut office).unwrap();
    for (words, label, value) in [
        ("Set it to Amber.", "Status", "Amber"),
        ("Setz das auf Moos.", "Status", "Moos"),
    ] {
        let Intent::Do { changes } = intent(&focus, parse(words), &reads) else {
            panic!("expected an offer for {words}");
        };
        assert!(target.matches(&changes[0]));
        assert!(matches!(&changes[0].target, Target::Text { fields }
            if fields[0].label == label && fields[0].value == value && fields[0].before.as_deref() == Some("Open")));
    }
    assert!(matches!(
        intent(&focus, parse("Do you hear me?"), &reads),
        Intent::Reply { .. }
    ));
    assert_eq!(
        intent(&focus, parse("No, Cobalt."), &reads),
        Intent::Unclear
    );
    let named = office.0.focus("Sprout", None).unwrap();
    let Intent::Do { changes } = intent(&named, parse("Set Kind to Oak."), &reads) else {
        panic!("a named field still works without focus");
    };
    assert!(!target.matches(&changes[0]));
    office.0.retain(&target).unwrap();
    assert_eq!(office.0.fields.len(), 1);
    assert_eq!(office.0.fields[0].reference, "@snext:e8");

    ax.tree.children[1] = field("Status", "4", true);
    let mut replacement = FormSnapshot::read(&ax);
    assert!(matches!(
        replacement.focus("Sprout", Some(&target)),
        Some(Focus::Form { field: None, .. })
    ));
    assert!(replacement.retain(&target).is_none());
    ax.tree.children[1] = field("Status", "2", true);
    let SnapshotOwner::Window(window) = &mut ax.owner else {
        unreachable!()
    };
    window.id = "w-8".into();
    assert!(FormSnapshot::read(&ax).retain(&target).is_none());
}

#[test]
fn ambiguous_or_unwritable_focus_never_supplies_a_pronoun() {
    fn absent(change: impl FnOnce(&mut SnapshotResult)) {
        let mut ax = snapshot();
        change(&mut ax);
        let form = FormSnapshot::read(&ax);
        assert!(form.focused.is_none());
        assert!(matches!(form.focus("Sprout", None),
            Some(Focus::Form { labels, field: None, .. }) if labels.iter().any(|label| label == "Kind")));
    }
    for state in ["secure", "readonly", "disabled", "hidden", "offscreen"] {
        absent(|ax| ax.tree.children[1].presentation.states.push(state.into()));
    }
    absent(|ax| ax.tree.children[1].presentation.states.clear());
    absent(|ax| ax.tree.children[1].presentation.available_actions.clear());
    absent(|ax| ax.tree.children[1].identity.name = None);
    absent(|ax| ax.tree.children[1].identity.retained_object = None);
    absent(|ax| ax.tree.children[1].ref_id = None);
    absent(|ax| ax.tree.children.push(field("Other", "5", true)));
    absent(|ax| ax.tree.children.push(field(" status: ", "5", false)));
    absent(|ax| ax.tree.children.push(field("Other", "2", false)));
    absent(|ax| ax.complete = false);
    absent(|ax| ax.tree.children_count = Some(3));
}
