use agent_desktop_core::{
    AccessibilityNode, ElementIdentifier, NodeIdentity, NodePresentation, WindowInfo,
};
use carry_desktop::native::{Window, inputs};

fn document() -> WindowInfo {
    WindowInfo {
        id: "doc-19".into(),
        title: "Budget".into(),
        app: "Ledger".into(),
        pid: 15u32.into(),
        process_instance: Some("session-1".into()),
        bounds: None,
        state: Default::default(),
    }
}

fn input(name: &str) -> AccessibilityNode {
    AccessibilityNode {
        ref_id: Some("r1".into()),
        role: "textfield".into(),
        identity: NodeIdentity {
            name: Some(name.into()),
            value: Some(String::new()),
            ..Default::default()
        },
        presentation: NodePresentation {
            available_actions: vec!["SetValue".into()],
            ..Default::default()
        },
        children_count: None,
        subtree_truncated: false,
        children: vec![],
    }
}

#[test]
fn the_same_label_in_a_different_window_or_process_is_never_the_selected_target() {
    let choice = Window::from_info(document()).unwrap();
    assert!(choice.matches(&document()));
    let changes: [fn(&mut WindowInfo); 8] = [
        |w| w.id.push('1'),
        |w| w.app.push('2'),
        |w| w.title.push('3'),
        |w| w.pid = 18u32.into(),
        |w| w.process_instance = Some("session-2".into()),
        |w| w.state.accessible = false,
        |w| w.state.minimized = Some(true),
        |w| w.state.visible = Some(false),
    ];
    for change in changes {
        let mut other = document();
        change(&mut other);
        assert!(!choice.matches(&other));
    }
    let mut missing = document();
    missing.process_instance = None;
    assert!(Window::from_info(missing).is_none());
}

#[test]
fn a_unique_editable_field_must_still_match_its_native_identity_on_refresh() {
    let mut field = input("Memo");
    field.identity.native_id = Some(ElementIdentifier::grid_cell(0, 0));
    let choices = inputs(&field);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].label(), "Memo");
    let mut reread = field.clone();
    reread.ref_id = Some("next-ref".into());
    assert!(choices[0].matches(&reread));
    reread.identity.native_id = Some(ElementIdentifier::grid_cell(0, 1));
    assert!(!choices[0].matches(&reread));
    field.children.push(input("memo:"));
    assert!(inputs(&field).is_empty());
    assert!(!choices[0].matches(&field));
}

#[test]
fn never_offer_hidden_incomplete_secure_or_nonwritable_text_as_a_destination() {
    for state in [
        "secure",
        "readonly",
        "disabled",
        "hidden",
        "offscreen",
        "busy",
    ] {
        let mut field = input("Note");
        field.presentation.states.push(state.into());
        assert!(inputs(&field).is_empty(), "{state}");
    }
    let mut field = input("Note");
    field.presentation.available_actions.clear();
    assert!(inputs(&field).is_empty());
    let mut truncated = input("Note");
    truncated.subtree_truncated = true;
    assert!(inputs(&truncated).is_empty());
    assert!(inputs(&input("Memo\nSend")).is_empty());
}

#[test]
fn the_picker_omits_completed_fields_but_a_bound_target_can_still_be_read_back() {
    let mut field = input("Memo");
    let selected = inputs(&field).remove(0);
    field.identity.value = Some("Proof approved".into());
    assert!(inputs(&field).is_empty());
    assert!(selected.matches(&field));
    field.identity.value = None;
    field.identity.native_id_is_positional = true;
    assert!(!selected.matches(&field));
    assert!(inputs(&field).is_empty());
}
