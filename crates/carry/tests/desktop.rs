use carry::adapters::Desktop;

#[test]
fn desktop_needs_a_named_app_item_and_context_before_observing() {
    for invalid in ["", "   ", "\nNotes", "Desk\0App", "Notes\rOther", "1234"] {
        assert!(Desktop::observe(invalid, "Ticket", &["Kind".into()]).is_err());
    }
    assert!(Desktop::observe("Ledger", "", &["Kind".into()]).is_err());
    assert!(Desktop::observe("Ledger", "Ticket", &[]).is_err());
}

use agent_desktop_core::{
    Action, ActionOps, ActionRequest, ActionResult, AdapterError, Deadline, ElementState,
    IdentifierEvidence, InputOps, InteractionLease, LiveElement, LiveIdentity, LocatorEvidence,
    LocatorField::{Absent, Known},
    LocatorRefEvidence, NativeHandle, ObservationOps, ObservationRequest, ObservationRoot,
    ObservationSource, ObservedSubtree, ObservedTree, Rect, RefEntry, SystemOps, WindowFilter,
    WindowInfo,
};
use carry::{Agent, Change, Cue, Decision, Surface};
async fn offer<'a>(
    agent: &mut Agent,
    native: &'a mut Desktop,
    change: Change,
) -> carry::Shown<&'a mut Desktop> {
    let Decision::Offer(review) = agent.consider(native, Cue::Fill(vec![change])).await else {
        panic!()
    };
    review.show()
}
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Desk(Arc<Mutex<Form>>);

#[derive(Default)]
struct Form {
    window: String,
    document: String,
    fields: Vec<LocatorEvidence>,
    writes: Vec<(usize, String)>,
    incomplete: bool,
    other_live_token: bool,
    background: bool,
}

fn field(name: &str, value: &str, state: &str) -> LocatorEvidence {
    LocatorEvidence {
        role: Known("textfield".into()),
        name: Known(name.into()),
        description: Absent,
        value: Known(value.into()),
        identifiers: IdentifierEvidence::absent().with_element_token(name),
        states: Known(if state.is_empty() {
            vec![]
        } else {
            vec![state.into()]
        }),
        ref_evidence: LocatorRefEvidence {
            bounds: Known(Rect {
                x: 10.,
                y: 10.,
                width: 120.,
                height: 30.,
            }),
            window_bounds: Absent,
            available_actions: Known(if state == "readonly" {
                vec![]
            } else {
                vec!["SetValue".into()]
            }),
            descriptors: Default::default(),
        },
    }
}

impl Desk {
    fn new() -> Self {
        let desk = Desk::default();
        desk.0.lock().unwrap().fields = vec![
            field("Ticket", "P-7", "readonly"),
            field("Kind", "Proof", "readonly"),
            field("Lane", "", ""),
            field("Body", "", ""),
        ];
        desk
    }

    fn observe(&self) -> Desktop {
        Desktop::with_adapter("Ledger", "Ticket", &["Kind".into()], self.clone()).unwrap()
    }
}

impl ObservationOps for Desk {
    fn app_is_frontmost(&self, pid: u32, _: Deadline) -> Option<bool> {
        assert_eq!(pid, 2_000_001);
        Some(!self.0.lock().unwrap().background)
    }

    fn list_windows(
        &self,
        filter: &WindowFilter,
        _: Deadline,
    ) -> Result<Vec<WindowInfo>, AdapterError> {
        assert_eq!(filter.app.as_deref(), Some("Ledger"));
        let form = self.0.lock().unwrap();
        Ok(vec![WindowInfo {
            id: "win-12".into(),
            app: "Ledger".into(),
            title: form.window.clone(),
            pid: 2_000_001u32.into(),
            process_instance: Some("generation-a".into()),
            bounds: None,
            state: agent_desktop_core::WindowState {
                is_focused: true,
                ..Default::default()
            },
        }])
    }

    fn observe_tree(
        &self,
        root: ObservationRoot<'_>,
        _: &ObservationRequest,
    ) -> Result<ObservedTree, AdapterError> {
        let form = self.0.lock().unwrap();
        let mut document = field(&form.document, "", "");
        document.role = Known("document".into());
        document.ref_evidence.available_actions = Known(vec![]);
        let children = form
            .fields
            .iter()
            .map(|f| ObservedSubtree::new(f.clone(), vec![], true, None))
            .collect();
        ObservedTree::from_roots(
            vec![ObservedSubtree::new(document, children, true, None)],
            ObservationSource::from_root(&root, root.surface()),
            Default::default(),
            !form.incomplete,
        )
    }

    fn resolve_element_strict(
        &self,
        entry: &RefEntry,
        _: Deadline,
    ) -> Result<NativeHandle, AdapterError> {
        let form = self.0.lock().unwrap();
        let i = form
            .fields
            .iter()
            .position(|f| {
                f.identifiers.retained_object() == entry.identity.retained_object.as_deref()
            })
            .unwrap();
        assert_ne!(form.fields[i].states, Known(vec!["secure".into()]));
        assert_ne!(form.fields[i].name, Known("Personal".into()));
        Ok(NativeHandle::new(i))
    }

    fn get_live_element(
        &self,
        handle: &NativeHandle,
        _: Deadline,
    ) -> Result<LiveElement, AdapterError> {
        let form = self.0.lock().unwrap();
        let f = &form.fields[*handle.downcast_ref::<usize>().unwrap()];
        Ok(LiveElement {
            identity: LiveIdentity {
                name: f.name.clone(),
                description: Absent,
                identifiers: if form.other_live_token {
                    IdentifierEvidence::absent().with_element_token("different")
                } else {
                    f.identifiers.clone()
                },
            },
            state: ElementState {
                role: "textfield".into(),
                states: f.states.known().unwrap().clone(),
                enabled: Some(true),
                hidden: Some(false),
                offscreen: Some(false),
                value: f.value.known().cloned(),
            },
            states_complete: true,
            bounds: f.ref_evidence.bounds.known().copied(),
            available_actions: f.ref_evidence.available_actions.known().unwrap().clone(),
        })
    }
}

impl InputOps for Desk {}
impl SystemOps for Desk {
    fn focused_window(&self, deadline: Deadline) -> Result<Option<WindowInfo>, AdapterError> {
        assert!(
            !self.0.lock().unwrap().background,
            "inspected an unrelated application's windows"
        );
        Ok(self
            .list_windows(
                &WindowFilter {
                    app: Some("Ledger".into()),
                    focused_only: true,
                },
                deadline,
            )?
            .pop())
    }

    fn acquire_interaction_lease(
        &self,
        deadline: Deadline,
    ) -> Result<InteractionLease, AdapterError> {
        InteractionLease::guarded(deadline, ())
    }
}
impl ActionOps for Desk {
    fn execute_action(
        &self,
        handle: &NativeHandle,
        request: ActionRequest,
        _: &InteractionLease,
    ) -> Result<ActionResult, AdapterError> {
        assert_eq!(
            request.policy,
            agent_desktop_core::InteractionPolicy::headless()
        );
        let Action::SetValue(value) = request.action else {
            panic!()
        };
        let i = *handle.downcast_ref::<usize>().unwrap();
        let mut form = self.0.lock().unwrap();
        assert_eq!(form.fields[i].value, Known(String::new()));
        form.fields[i].value = Known(value.clone());
        form.writes.push((i, value));
        Ok(ActionResult::delivered_unverified("SetValue"))
    }
}

fn lane() -> Change {
    Change {
        field: "Lane".into(),
        value: "Review".into(),
    }
}

#[test]
fn the_observer_reads_only_the_requested_context_and_empty_unique_editable_fields() {
    let desk = Desk::new();
    desk.0.lock().unwrap().fields.extend([
        field("Personal", "Already complete", ""),
        field("Key", "", "secure"),
        field("Notes", "", ""),
        field("no\u{200b}tes:", "", "readonly"),
        field("Off", "", "offscreen"),
        field("Busy", "", "busy"),
        field("Hidden", "", "hidden"),
        field("Locked", "", "disabled"),
        field("Read only", "", "readonly"),
    ]);
    let mut native = desk.observe();
    let before = native.read().unwrap();
    assert_eq!(before.item, "P-7");
    assert_eq!(before.facts, [("Kind".into(), "Proof".into())].into());
    assert_eq!(
        before.fields,
        [
            ("Body".into(), String::new()),
            ("Lane".into(), String::new())
        ]
        .into()
    );
    assert_eq!(before, native.read().unwrap());
}

#[tokio::test]
async fn manual_edits_stay_readable_until_the_next_item() {
    let desk = Desk::new();
    let mut native = desk.observe();
    let mut expected = native.read().unwrap();
    desk.0.lock().unwrap().fields[2].value = Known("Review".into());
    expected.fields.insert("Lane".into(), "Review".into());
    assert_eq!(native.read().unwrap(), expected);
    assert!(matches!(
        Agent::default()
            .consider(&mut native, Cue::Fill(vec![lane()]))
            .await,
        Decision::Quiet(_)
    ));
    desk.0.lock().unwrap().fields[0].value = Known("P-8".into());
    let next = native.read().unwrap();
    assert_eq!(next.item, "P-8");
    assert!(!next.fields.contains_key("Lane"));
    assert_ne!(next.revision, expected.revision);
}

#[tokio::test]
async fn only_headless_set_value_is_sent_and_both_writes_read_back_on_the_original_refs() {
    let desk = Desk::new();
    let mut native = desk.observe();
    let mut expected = native.read().unwrap();
    for (i, change) in [
        lane(),
        Change {
            field: "Body".into(),
            value: "Line one\nLine two".into(),
        },
    ]
    .into_iter()
    .enumerate()
    {
        {
            let mut view = desk.0.lock().unwrap();
            view.fields[2].states = Known(vec![]);
            view.fields[i + 2].states = Known(vec!["focused".into()]);
        }
        let mut agent = Agent::default();
        assert!(
            offer(&mut agent, &mut native, change.clone())
                .await
                .accept()
                .verified()
        );
        expected.fields.insert(change.field, change.value);
        assert_eq!(native.read().unwrap(), expected);
    }
    assert_eq!(
        desk.0.lock().unwrap().writes,
        [(2, "Review".into()), (3, "Line one\nLine two".into())]
    );
}

#[tokio::test]
async fn unknown_or_read_only_targets_are_never_offered() {
    let desk = Desk::new();
    desk.0.lock().unwrap().fields[2] = field("Lane", "", "focused");
    let mut native = desk.observe();
    let mut agent = Agent::default();
    for field in ["Ticket", "Kind", "unknown"] {
        let change = Change {
            field: field.into(),
            ..lane()
        };
        assert!(matches!(
            agent.consider(&mut native, Cue::Fill(vec![change])).await,
            Decision::Quiet(_)
        ));
    }
}

#[tokio::test]
async fn changed_evidence_or_focus_blocks_dispatch() {
    let mutations: [fn(&mut Form); 12] = [
        |f| f.window.push('B'),
        |f| f.document.push('B'),
        |f| f.fields[0].value = Known("P-8".into()),
        |f| f.fields[1].value = Known("Draft".into()),
        |f| f.fields[2].identifiers = IdentifierEvidence::absent().with_element_token("other"),
        |f| f.fields[2].value = Known("User edit".into()),
        |f| f.fields[2].value = Absent,
        |f| f.incomplete = true,
        |f| f.other_live_token = true,
        |f| f.background = true,
        |f| f.fields[2] = field("Lane", "", ""),
        |f| {
            f.fields[2] = field("Lane", "", "");
            f.fields[3] = field("Body", "", "focused");
        },
    ];
    for mutate in mutations {
        let desk = Desk::new();
        desk.0.lock().unwrap().fields[2] = field("Lane", "", "focused");
        let mut native = desk.observe();
        let mut agent = Agent::default();
        let shown = offer(&mut agent, &mut native, lane()).await;
        mutate(&mut desk.0.lock().unwrap());
        let receipt = shown.accept();
        assert!(!receipt.verified());
        assert!(receipt.blocked());
        assert_eq!(receipt.trace().json()["outcome"], "context_changed");
        assert!(desk.0.lock().unwrap().writes.is_empty());
    }
}

#[test]
fn missing_unsafe_or_ambiguous_context_cannot_teach() {
    for bad in [
        field("Ticket", "", ""),
        field("Ticket", "private", "secure"),
        field("Other", "P-7", ""),
    ] {
        let desk = Desk::new();
        desk.0.lock().unwrap().fields[0] = bad;
        assert!(desk.observe().read().is_err());
    }
    let desk = Desk::new();
    desk.0
        .lock()
        .unwrap()
        .fields
        .push(field("kind:", "Other", ""));
    assert!(desk.observe().read().is_err());
    assert!(Desktop::observe("Ledger", "Ticket", &["ticket:".into()]).is_err());
}

#[tokio::test]
async fn demonstrations_require_field_focus_and_exclude_our_own_actions() {
    let desk = Desk::new();
    let mut native = desk.observe();
    native.read().unwrap();
    assert!(!native.demonstrated("Lane"));
    {
        let mut f = desk.0.lock().unwrap();
        f.fields[2].states = Known(vec!["focused".into()]);
        f.fields[2].value = Known("Review".into());
    }
    native.read().unwrap();
    assert!(native.demonstrated("Lane"));
    {
        let mut view = desk.0.lock().unwrap();
        view.fields[2].states = Known(vec![]);
        view.fields[3].states = Known(vec!["focused".into()]);
    }
    let mut agent = Agent::default();
    let change = Change {
        field: "Body".into(),
        value: "Done".into(),
    };
    assert!(
        offer(&mut agent, &mut native, change)
            .await
            .accept()
            .verified()
    );
    native.read().unwrap();
    assert!(!native.demonstrated("Body"));
}

#[test]
fn a_protection_gap_forgets_the_old_binding() {
    let desk = Desk::new();
    let mut native = desk.observe();
    native.read().unwrap();
    desk.0.lock().unwrap().fields[2].states = Known(vec!["secure".into()]);
    assert!(!native.read().unwrap().fields.contains_key("Lane"));
    desk.0.lock().unwrap().fields[2] = field("Lane", "Pre-existing", "");
    assert!(!native.read().unwrap().fields.contains_key("Lane"));
}

#[tokio::test(start_paused = true)]
async fn ordinary_edits_in_two_documents_lead_to_an_offer_on_the_third() {
    use carry::{Agent, Decision};
    use tokio::time::{Duration, advance};

    let desk = Desk::new();
    let mut native = desk.observe();
    let mut agent = Agent::default();
    for item in ["A", "B", "C"] {
        {
            let mut form = desk.0.lock().unwrap();
            form.fields[0].value = Known(item.into());
            form.fields[2] = field("Lane", "", "focused");
        }
        assert!(agent.observe(&mut native).await.unwrap().is_none());
        advance(Duration::from_secs(1)).await;
        let decision = agent.observe(&mut native).await.unwrap().unwrap();
        if item == "C" {
            let Decision::Offer(review) = decision else {
                panic!()
            };
            assert_eq!(review.runs(), 2);
            assert_eq!(review.changes(), &[lane()]);
            assert!(review.show().accept().verified());
            continue;
        }
        assert!(matches!(decision, Decision::Quiet(_)));
        desk.0.lock().unwrap().fields[2] = field("Lane", "Review", "");
        assert!(agent.observe(&mut native).await.unwrap().is_none());
        advance(Duration::from_secs(1)).await;
        assert!(agent.observe(&mut native).await.unwrap().is_none());
    }
    assert_eq!(desk.0.lock().unwrap().writes, [(2, "Review".into())]);
}

#[tokio::test]
async fn rearranging_the_same_controls_does_not_change_their_identities() {
    let desk = Desk::new();
    desk.0.lock().unwrap().fields[2] = field("Lane", "", "focused");
    let mut native = desk.observe();
    let before = native.read().unwrap();
    let mut agent = Agent::default();
    let shown = offer(&mut agent, &mut native, lane()).await;
    desk.0.lock().unwrap().fields.swap(2, 3);
    assert!(shown.accept().verified());
    assert_eq!(native.read().unwrap().revision, before.revision);
    assert_eq!(desk.0.lock().unwrap().writes, [(3, "Review".into())]);
}

#[test]
fn a_synthetic_body_name_cannot_authorize_reading_a_context_value() {
    let desk = Desk::new();
    {
        let mut f = desk.0.lock().unwrap();
        f.fields.pop();
        f.fields[0].name = Absent;
    }
    let mut native = Desktop::with_adapter("Ledger", "Body", &["Kind".into()], desk).unwrap();
    assert!(native.read().is_err());
}

#[test]
fn background_autofill_cannot_become_a_demonstration_by_clicking_it_later() {
    let desk = Desk::new();
    let mut native = desk.observe();
    desk.0.lock().unwrap().fields[2] = field("Lane", "", "focused");
    native.read().unwrap();
    {
        let mut f = desk.0.lock().unwrap();
        f.background = true;
        f.fields[2].value = Known("Review".into());
    }
    native.read().unwrap();
    assert!(!native.demonstrated("Lane"));
    desk.0.lock().unwrap().background = false;
    native.read().unwrap();
    assert!(!native.demonstrated("Lane"));
}

#[test]
fn private_labels_and_placeholders_are_ineligible_even_on_plain_text_controls() {
    let desk = Desk::new();
    {
        let mut f = desk.0.lock().unwrap();
        f.fields.extend([
            field("Passcode", "", ""),
            field("One-time PIN", "", ""),
            field("Access token", "", ""),
            field("accessPin", "", ""),
            field("otp2", "", ""),
            field("CVV2", "", ""),
            field("PINCode", "", ""),
            field("OTPInput", "", ""),
            field("CVVNumber", "", ""),
            field("SSNField", "", ""),
            field("pincode", "", ""),
            field("userpin", "", ""),
            field("cardcvv", "", ""),
            field("TOTP", "", ""),
            field("IBAN", "", ""),
            field("Passkey", "", ""),
            field("api_key", "", ""),
        ]);
        f.fields[2].ref_evidence.descriptors.placeholder = Some("Credit card number".into());
    }
    let before = desk.observe().read().unwrap();
    assert_eq!(before.fields.keys().collect::<Vec<_>>(), ["Body"]);
    desk.0.lock().unwrap().fields[0]
        .ref_evidence
        .descriptors
        .placeholder = Some("Password".into());
    assert!(desk.observe().read().is_err());
}

#[test]
fn manual_evidence_does_not_transfer_to_a_different_unfocused_value() {
    let desk = Desk::new();
    let mut native = desk.observe();
    native.read().unwrap();
    desk.0.lock().unwrap().fields[2] = field("Lane", "Manual", "focused");
    native.read().unwrap();
    assert!(native.demonstrated("Lane"));
    desk.0.lock().unwrap().fields[2] = field("Lane", "Autofill", "");
    native.read().unwrap();
    assert!(!native.demonstrated("Lane"));
}

#[test]
fn hints_follow_live_bounds_and_unique_empty_focus_without_changing_the_revision() {
    let desk = Desk::new();
    let mut native = desk.observe();
    assert!(native.foreground_pid().is_none());
    assert_eq!(native.bounds("Lane"), None);
    let before = native.read().unwrap();
    assert!(native.foreground_pid().is_some());
    assert_eq!(native.focused(), None);
    assert_eq!(native.bounds("Lane"), Some((10., 10., 120., 30.)));
    assert_eq!(native.bounds("Kind"), None);
    {
        let mut f = desk.0.lock().unwrap();
        f.fields[2].states = Known(vec!["focused".into()]);
        f.fields[2].ref_evidence.bounds = Known(Rect {
            x: -42.,
            y: 100.,
            width: 156.,
            height: 32.,
        });
    }
    assert_eq!(native.read().unwrap(), before);
    assert_eq!(native.focused(), Some("Lane"));
    assert_eq!(native.bounds("Lane"), Some((-42., 100., 156., 32.)));
    desk.0.lock().unwrap().fields[3].states = Known(vec!["focused".into()]);
    native.read().unwrap();
    assert!(native.focused().is_none());
    desk.0.lock().unwrap().background = true;
    native.read().unwrap();
    assert!(native.foreground_pid().is_none());
    assert!(native.focused().is_none());
    desk.0.lock().unwrap().incomplete = true;
    assert!(native.read().is_err());
    assert_eq!(native.bounds("Lane"), None);
    assert!(native.foreground_pid().is_none());
}

#[tokio::test(start_paused = true)]
async fn landing_on_the_empty_field_after_the_window_opens_wakes_the_learner() {
    use tokio::time::{Duration, advance};

    let desk = Desk::new();
    let mut native = desk.observe();
    let mut memory = carry::memory::Memory::default();
    let before = native.read().unwrap();
    for item in ["A", "B"] {
        memory
            .remember(&before.scope, item, &before.facts, &[lane()])
            .unwrap();
    }
    let mut agent = Agent::new(memory);
    assert!(agent.observe(&mut native).await.unwrap().is_none());
    advance(Duration::from_secs(1)).await;
    assert!(matches!(
        agent.observe(&mut native).await.unwrap(),
        Some(Decision::Quiet(_))
    ));
    desk.0.lock().unwrap().fields[2] = field("Lane", "", "focused");
    assert!(agent.observe(&mut native).await.unwrap().is_none());
    advance(Duration::from_millis(120)).await;
    let Some(Decision::Offer(review)) = agent.observe(&mut native).await.unwrap() else {
        panic!("missed focus")
    };
    let accepted = review.changes().to_owned();
    assert!(review.show().accept().verified());
    assert_eq!(native.focused(), Some("Lane"));
    assert!(!native.can_present(&accepted));
    assert!(!native.demonstrated("Lane"));
    desk.0.lock().unwrap().fields[3].states = Known(vec!["focused".into()]);
    native.read().unwrap();
    assert_eq!(native.focused(), None);
    desk.0.lock().unwrap().fields[3].states = Known(vec![]);
    desk.0.lock().unwrap().fields[2].states = Known(vec![]);
    native.read().unwrap();
    assert_eq!(native.focused(), None);
}
