#[path = "../src/macos/text/caret.rs"]
mod caret;

use caret::{Editor, Metadata, Snapshot};
use carry_agent::{Adapter, Applied, Change, Field, OfferExit, Outcome, Target, Trace};
use carry_desktop::marker::{INSET, Rect};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
struct Form {
    object: usize,
    state: Rc<RefCell<State>>,
}

struct State {
    focus: usize,
    info: Metadata,
    prefix: String,
    reads: usize,
    writes: Vec<String>,
    echo: bool,
    while_waiting: Option<fn(&mut State)>,
}

impl PartialEq for Form {
    fn eq(&self, other: &Self) -> bool {
        self.object == other.object && Rc::ptr_eq(&self.state, &other.state)
    }
}

impl Editor for Form {
    type Lease = ();
    fn acquire(&self) -> Option<()> {
        Some(())
    }
    fn focused(&self) -> bool {
        self.state.borrow().focus == self.object
    }

    fn metadata(&self) -> Option<Metadata> {
        Some(self.state.borrow().info.clone())
    }

    fn value(&self, expected: &Metadata) -> Option<String> {
        let mut state = self.state.borrow_mut();
        if &state.info != expected {
            return None;
        }
        state.reads += 1;
        Some(state.prefix.clone())
    }

    fn insert(
        &self,
        _: &Self::Lease,
        suffix: &str,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let change = self.state.borrow_mut().while_waiting.take();
        if let Some(change) = change {
            change(&mut self.state.borrow_mut());
        }
        if !current() {
            return Ok(false);
        }
        let mut state = self.state.borrow_mut();
        state.writes.push(suffix.to_owned());
        if state.echo {
            state.prefix.push_str(suffix);
            state.info.location = state.prefix.encode_utf16().count() as isize;
            state.info.caret.x += 23.;
        }
        Ok(true)
    }
}

fn form() -> Form {
    Form {
        object: 1,
        state: Rc::new(RefCell::new(State {
            focus: 1,
            info: Metadata {
                role: "AXTextField".into(),
                subrole: None,
                label: "Subject".into(),
                hints: vec![],
                unique: true,
                editable: true,
                multiline: false,
                grid: false,
                bounds: Rect {
                    x: 20.,
                    y: 80.,
                    width: 300.,
                    height: 24.,
                },
                caret: Rect {
                    x: 54.,
                    y: 84.,
                    width: 0.,
                    height: 16.,
                },
                location: 4,
                length: 0,
            },
            prefix: "A🌱 ".into(),
            reads: 0,
            writes: vec![],
            echo: true,
            while_waiting: None,
        })),
    }
}

fn offer(value: &str) -> Change {
    Change {
        app: "Sprout".into(),
        summary: "Complete subject".into(),
        target: Target::Text {
            fields: vec![Field {
                label: "Subject".into(),
                before: Some("A🌱 ".into()),
                value: value.into(),
                guessed: false,
            }],
        },
    }
}

#[test]
fn native_utf16_end_and_real_bounds_drive_the_ghost_and_verified_tab() {
    let editor = form();
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    assert_eq!(
        (snap.label(), snap.prefix(), snap.utf16()),
        ("Subject", "A🌱 ", 4)
    );
    assert_eq!(snap.ghost().x + INSET, snap.caret().x);
    assert_eq!(
        snap.ghost().x + snap.ghost().width,
        snap.bounds().x + snap.bounds().width
    );
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    let (_, approval) = Trace::scenario(std::slice::from_ref(&change));
    assert!(editor.state.borrow().writes.is_empty());
    assert!(matches!(
        approval
            .accept_changes(&mut [(&change, &mut adapter)])
            .as_slice(),
        [Applied::Outcome(Outcome::Verified)]
    ));
    assert_eq!(editor.state.borrow().writes, ["report"]);
    assert!(!snap.current());
}

#[test]
fn unsafe_fields_fail_before_any_value_read() {
    for mutate in [
        (|m: &mut Metadata| m.role = "AXTextArea".into()) as fn(&mut Metadata),
        |m| m.subrole = Some("AXSecureTextField".into()),
        |m| m.label = "  : ".into(),
        |m| m.label = "Bank account".into(),
        |m| m.hints.push("creditCardNumber".into()),
        |m| m.unique = false,
        |m| m.editable = false,
        |m| m.multiline = true,
        |m| m.grid = true,
        |m| m.bounds.width = 0.,
        |m| m.caret.x = f64::NAN,
        |m| m.caret.y = 500.,
        |m| m.length = 1,
        |m| m.location = -1,
    ] {
        let editor = form();
        mutate(&mut editor.state.borrow_mut().info);
        assert!(Snapshot::capture("Sprout", editor.clone()).is_none());
        assert_eq!(editor.state.borrow().reads, 0);
    }
}

#[test]
fn stale_utf16_positions_line_breaks_and_card_numbers_stay_quiet() {
    for (text, offset) in [
        ("A🌱 ", 3),
        ("A🌱 ", 6),
        ("A\nB", 3),
        ("A\u{2028}B", 3),
        ("4111 1111 1111 1111", 19),
    ] {
        let editor = form();
        editor.state.borrow_mut().prefix = text.into();
        editor.state.borrow_mut().info.location = offset;
        assert!(Snapshot::capture("Sprout", editor).is_none());
    }
}

#[test]
fn abandoning_an_identical_editor_after_preflight_never_reads_or_writes_it() {
    let editor = form();
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    assert!(adapter.current(&change).unwrap());
    let reads = editor.state.borrow().reads;
    editor.state.borrow_mut().focus = 2;
    assert!(!adapter.apply_if(&change, &mut || true).unwrap());
    assert_eq!(editor.state.borrow().reads, reads);
    let other = Form {
        object: 2,
        ..editor.clone()
    };
    assert!(snap != Snapshot::capture("Sprout", other).unwrap());
    assert!(editor.state.borrow().writes.is_empty());
}

#[test]
fn only_the_exact_offered_append_can_be_approved() {
    let editor = form();
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    for value in ["replace", "A🌱 ", "A🌱 x\ny", "A🌱 4111111111111111"] {
        assert!(snap.adapter(&offer(value)).is_none());
    }
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    assert!(!adapter.current(&offer("A🌱 different")).unwrap());
    assert!(!adapter.apply(&change).unwrap());
    let (_, approval) = Trace::scenario(std::slice::from_ref(&change));
    approval.end(OfferExit::Dismissed);
    assert!(editor.state.borrow().writes.is_empty());
}

#[test]
fn changed_geometry_or_exact_prefix_or_cancellation_blocks_insertion() {
    for change_state in [
        (|s: &mut State| s.prefix = "B🌱 ".into()) as fn(&mut State),
        |s| s.info.bounds.x += 2.,
        |s| s.info.caret.x += 1.,
        |s| s.info.location = 2,
        |s| s.info.length = 1,
    ] {
        let editor = form();
        let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
        let change = offer("A🌱 report");
        let mut adapter = snap.adapter(&change).unwrap();
        assert!(adapter.current(&change).unwrap());
        change_state(&mut editor.state.borrow_mut());
        assert!(!adapter.apply_if(&change, &mut || true).unwrap());
        assert!(editor.state.borrow().writes.is_empty());
    }
}

#[test]
fn a_successful_ax_call_without_a_fresh_echo_is_unverified() {
    let editor = form();
    editor.state.borrow_mut().echo = false;
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    let (_, approval) = Trace::scenario(std::slice::from_ref(&change));
    assert!(matches!(
        approval
            .accept_changes(&mut [(&change, &mut adapter)])
            .as_slice(),
        [Applied::Outcome(Outcome::Unverified)]
    ));
    assert_eq!(editor.state.borrow().writes.len(), 1);
}

#[test]
fn a_change_during_the_final_approval_check_never_receives_the_suffix() {
    let editor = form();
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    assert!(adapter.current(&change).unwrap());
    let mut checks = 0;
    assert!(
        !adapter
            .apply_if(&change, &mut || {
                checks += 1;
                if checks == 2 {
                    editor.state.borrow_mut().prefix = "B🌱 ".into();
                }
                true
            })
            .unwrap()
    );
    assert!(editor.state.borrow().writes.is_empty());
}

#[test]
fn cancelled_preflight_is_consumed_and_cannot_be_retried() {
    let editor = form();
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    assert!(adapter.current(&change).unwrap());
    assert!(!adapter.apply_if(&change, &mut || false).unwrap());
    assert!(!adapter.apply_if(&change, &mut || true).unwrap());
    assert!(editor.state.borrow().writes.is_empty());
}

#[test]
fn bound_change_requires_one_identical_field_and_before_value() {
    let editor = form();
    let snap = Snapshot::capture("Sprout", editor).unwrap();
    let mut change = offer("A🌱 report");
    change.app = "Other".into();
    assert!(snap.adapter(&change).is_none());
    for alter in [
        (|f: &mut Vec<Field>| f[0].before = None) as fn(&mut Vec<Field>),
        |f| f[0].before = Some("A🌱".into()),
        |f| f[0].label = "Title".into(),
        |f| f.push(f[0].clone()),
    ] {
        let mut change = offer("A🌱 report");
        let Target::Text { fields } = &mut change.target else {
            unreachable!()
        };
        alter(fields);
        assert!(snap.adapter(&change).is_none());
    }
}

#[test]
fn secret_aliases_and_financial_amounts_are_not_ordinary_labels_or_values() {
    for label in [
        "userOTPCode",
        "accountPIN",
        "routing",
        "2FA code",
        "card expiry",
        "CC Number",
        "credit limit",
        "pass phrase",
    ] {
        let editor = form();
        editor.state.borrow_mut().info.hints.push(label.into());
        assert!(
            Snapshot::capture("Sprout", editor.clone()).is_none(),
            "{label}"
        );
        assert_eq!(editor.state.borrow().reads, 0);
    }
    for value in [
        "125.50 EUR",
        "USD 125.50",
        "€ 10",
        "4111-1111-1111-1111",
        "sk-fake-example",
    ] {
        let editor = form();
        editor.state.borrow_mut().prefix = value.into();
        editor.state.borrow_mut().info.location = value.encode_utf16().count() as isize;
        assert!(Snapshot::capture("Sprout", editor).is_none(), "{value}");
    }
}

#[test]
fn verification_does_not_need_space_for_another_offer() {
    let editor = form();
    editor.state.borrow_mut().info.bounds.width = 57.;
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    let (_, approval) = Trace::scenario(std::slice::from_ref(&change));
    assert!(matches!(
        approval
            .accept_changes(&mut [(&change, &mut adapter)])
            .as_slice(),
        [Applied::Outcome(Outcome::Verified)]
    ));
    assert!(Snapshot::capture("Sprout", editor).is_none());
}

#[path = "../src/macos/completion/session.rs"]
mod session;

use session::{Session, target};
use std::time::{Duration, Instant};

const APP: &str = "org.example.Sprout";
const PAUSE: Duration = Duration::from_millis(250);

fn read(editor: &Form, value: &str) -> Option<Snapshot<Form>> {
    let mut state = editor.state.borrow_mut();
    state.prefix = value.into();
    state.info.location = value.encode_utf16().count() as isize;
    drop(state);
    Snapshot::capture(APP, editor.clone())
}

fn demonstrate(session: &mut Session<Form>, editor: &Form, now: Instant, text: &str) {
    assert!(session.observe(now, read(editor, "")).is_none());
    session.edited(now);
    session.observe(now + PAUSE, read(editor, text));
    session.commit(now + PAUSE);
}

#[test]
fn command_requires_an_explicit_allowed_bundle_id() {
    assert!(target(APP));
    for app in [
        "",
        "Sprout",
        ".example",
        "a..b",
        "--x.app",
        "org.some App",
        "com.apple.Terminal",
        "com.apple.iWork.Numbers",
    ] {
        assert!(!target(app), "{app}");
    }
}

#[test]
fn a_pause_is_not_a_demonstration_and_each_new_edit_restarts_the_wait() {
    let editor = form();
    let mut session = Session::new();
    let now = Instant::now();
    session.observe(now, read(&editor, ""));
    session.edited(now);
    assert!(session.waiting(now + Duration::from_millis(100)));
    session.edited(now + Duration::from_millis(175));
    assert!(session.waiting(now + PAUSE));
    assert!(!session.waiting(now + PAUSE * 2));
    assert!(
        session
            .observe(now + PAUSE * 2, read(&editor, "Willow garden"))
            .is_some_and(|prompt| prompt.examples.is_empty())
    );
    session.edited(now + PAUSE * 3);
    assert!(
        session
            .observe(now + PAUSE * 4, read(&editor, "Will"))
            .is_none()
    );
}

#[test]
fn a_completed_manual_value_can_supply_only_the_missing_suffix_once_per_edit() {
    let editor = form();
    let now = Instant::now();
    let mut session = Session::new();
    demonstrate(&mut session, &editor, now, "Willow garden");
    session.edited(now + PAUSE * 2);
    let at = now + PAUSE * 3;
    let input = session.observe(at, read(&editor, "Will")).unwrap();
    assert_eq!(input.current.value, "Will");
    assert_eq!(input.examples.len(), 1);
    assert_eq!(input.examples[0].value, "Willow garden");
    assert!(session.observe(at + PAUSE, read(&editor, "Will")).is_none());
    let snap = read(&editor, "Will").unwrap();
    assert!(session::change(APP, &snap, "ow park", &input.examples).is_none());
    let change = session::change(APP, &snap, "ow garden", &input.examples).unwrap();
    let mut adapter = snap.adapter(&change).unwrap();
    let (_, approval) = Trace::scenario(std::slice::from_ref(&change));
    let results = approval.accept_changes(&mut [(&change, &mut adapter)]);
    assert!(carry_agent::receipt(&[change], &results).verified);
    assert_eq!(editor.state.borrow().writes, ["ow garden"]);
}

#[test]
fn opening_prepopulated_text_or_submitting_a_stale_snapshot_teaches_nothing() {
    for stale in [false, true] {
        let now = Instant::now();
        let editor = form();
        let mut session = Session::new();
        if stale {
            session.observe(now, read(&editor, ""));
            session.edited(now);
        }
        session.observe(now + PAUSE, read(&editor, "Willow garden"));
        if stale {
            editor.state.borrow_mut().focus = 2;
        }
        session.commit(now + PAUSE);
        editor.state.borrow_mut().focus = 1;
        session.edited(now + PAUSE * 2);
        assert!(
            session
                .observe(now + PAUSE * 3, read(&editor, "Will"))
                .is_none()
        );
    }
}

#[test]
fn matching_names_do_not_cross_native_editors_labels_or_the_recent_window() {
    let now = Instant::now();
    let editor = form();
    let mut session = Session::new();
    demonstrate(&mut session, &editor, now, "Willow garden");
    let other = form();
    session.edited(now + PAUSE * 2);
    assert!(
        session
            .observe(now + PAUSE * 3, read(&other, "Will"))
            .is_none()
    );
    editor.state.borrow_mut().info.label = "Queue".into();
    session.edited(now + PAUSE * 4);
    assert!(
        session
            .observe(now + PAUSE * 5, read(&editor, "Will"))
            .is_none()
    );
    editor.state.borrow_mut().info.label = "Subject".into();
    let late = now + Duration::from_secs(601);
    session.observe(late, read(&editor, ""));
    session.edited(late);
    assert!(
        session
            .observe(late + PAUSE, read(&editor, "Will"))
            .is_none()
    );
}

#[test]
fn an_attempted_write_and_its_later_edits_never_become_examples() {
    let now = Instant::now();
    let editor = form();
    let mut session = Session::new();
    demonstrate(&mut session, &editor, now, "Willow garden");
    session.observe(now + PAUSE, read(&editor, ""));
    session.edited(now + PAUSE);
    assert!(
        session
            .observe(now + PAUSE * 2, read(&editor, "Will"))
            .is_some()
    );
    session.reset();
    session.observe(now + PAUSE * 3, read(&editor, "Willow garden"));
    session.edited(now + PAUSE * 3);
    session.observe(now + PAUSE * 4, read(&editor, "Willow garden north"));
    session.commit(now + PAUSE * 4);
    session.edited(now + PAUSE * 5);
    assert!(
        session
            .observe(now + PAUSE * 6, read(&editor, "Willow garden n"))
            .is_some_and(|prompt| prompt.examples.is_empty())
    );
}

#[test]
fn private_fields_and_sensitive_hints_are_rejected_before_value_access() {
    for hint in [
        "Private Browsing",
        "Incognito",
        "Confidential",
        "Medical history",
        "Privates Fenster",
    ] {
        let editor = form();
        editor.state.borrow_mut().info.hints.push(hint.into());
        assert!(read(&editor, "Willow garden").is_none(), "{hint}");
        assert_eq!(editor.state.borrow().reads, 0);
    }
}

#[test]
fn user_motion_during_final_revalidation_cancels_the_approved_append() {
    let editor = form();
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    let before = editor.state.borrow().reads;
    let state = editor.state.clone();
    adapter.guard(move || state.borrow().reads < before + 3);
    let (_, approval) = Trace::scenario(std::slice::from_ref(&change));
    let results = approval.accept_changes(&mut [(&change, &mut adapter)]);
    assert!(matches!(
        results.as_slice(),
        [Applied::Outcome(Outcome::ContextChanged)]
    ));
    assert!(editor.state.borrow().writes.is_empty());
}

#[test]
fn a_new_edit_before_commit_cannot_promote_an_older_pause() {
    let editor = form();
    let now = Instant::now();
    let mut session = Session::new();
    session.observe(now, read(&editor, ""));
    session.edited(now);
    session.observe(now + PAUSE, read(&editor, "Willow garden"));
    session.edited(now + PAUSE);
    session.commit(now + PAUSE);
    session.edited(now + PAUSE * 2);
    assert!(
        session
            .observe(now + PAUSE * 3, read(&editor, "Will"))
            .is_none()
    );
}

#[test]
fn conflicting_manual_completions_are_quiet_until_the_prefix_disambiguates_them() {
    let editor = form();
    let now = Instant::now();
    let mut session = Session::new();
    demonstrate(&mut session, &editor, now, "Willow garden");
    demonstrate(&mut session, &editor, now + PAUSE, "Willow park");
    session.edited(now + PAUSE * 2);
    assert!(
        session
            .observe(now + PAUSE * 3, read(&editor, "Willow"))
            .is_none()
    );
    session.edited(now + PAUSE * 3);
    let input = session
        .observe(now + PAUSE * 4, read(&editor, "Willow p"))
        .unwrap();
    assert_eq!(input.examples.len(), 1);
    assert_eq!(input.examples[0].value, "Willow park");
}

#[test]
fn addresses_links_and_short_verification_codes_cannot_supply_history() {
    for value in [
        "maya@example.invalid",
        "https://example.invalid/inbox",
        "526 491",
        "4111-11",
        "gho_fictionalVerificationValue",
    ] {
        assert!(read(&form(), value).is_none(), "{value}");
    }
    for label in [
        "Home address",
        "E-mail",
        "Phone number",
        "Authentication",
        "Emergency contact",
    ] {
        let editor = form();
        editor.state.borrow_mut().info.label = label.into();
        assert!(read(&editor, "Willow garden").is_none(), "{label}");
        assert_eq!(editor.state.borrow().reads, 0);
    }
}

#[test]
fn a_new_window_identity_or_an_empty_value_cannot_receive_an_append() {
    let editor = form();
    let empty = read(&editor, "").unwrap();
    let mut change = offer("Willow garden");
    change.app = APP.into();
    let Target::Text { fields } = &mut change.target else {
        unreachable!()
    };
    fields[0].before = Some(String::new());
    assert!(empty.adapter(&change).is_none());
    let shown = read(&editor, "Will").unwrap();
    let Target::Text { fields } = &mut change.target else {
        unreachable!()
    };
    fields[0].before = Some("Will".into());
    let mut adapter = shown.adapter(&change).unwrap();
    editor
        .state
        .borrow_mut()
        .info
        .hints
        .push("New project".into());
    assert!(!adapter.current(&change).unwrap());
    assert!(editor.state.borrow().writes.is_empty());
}

#[test]
fn appkit_caret_one_line_above_the_field_uses_the_matching_last_glyph() {
    let field = Rect {
        x: 297.,
        y: 300.,
        width: 375.,
        height: 35.,
    };
    let above = Rect {
        x: 400.89,
        y: 283.,
        width: 0.,
        height: 23.,
    };
    let glyph = Rect {
        x: 395.89,
        y: 306.,
        width: 5.,
        height: 23.,
    };
    let line = Rect { y: 306., ..above };
    assert_eq!(caret::aligned(field, above, 3, Some(glyph)), Some(line));
    assert_eq!(caret::aligned(field, line, 3, None), Some(line));
    assert_eq!(caret::aligned(field, above, 3, None), None);
    assert_eq!(
        caret::aligned(field, above, 3, Some(Rect { x: 385., ..glyph })),
        None
    );
    assert_eq!(caret::aligned(field, above, 0, None), Some(line));
    assert_eq!(
        caret::aligned(field, Rect { y: 200., ..above }, 0, None),
        None
    );
}

#[test]
fn a_newly_typed_phrase_is_eligible_for_luna_without_a_matching_prior_example() {
    let now = Instant::now();
    let editor = form();
    let mut session = Session::new();
    assert!(
        session
            .observe(now, read(&editor, "Thanks for your hel"))
            .is_none()
    );
    session.edited(now);
    let snap = read(&editor, "Thanks for your help wi").unwrap();
    let input = session.observe(now + PAUSE, Some(snap.clone())).unwrap();
    assert!(input.examples.is_empty());
    assert_eq!(input.current.value, "Thanks for your help wi");
    let change = session::change(APP, &snap, "th this", &input.examples).unwrap();
    assert!(snap.adapter(&change).is_some());
    assert!(session.observe(now + PAUSE * 3, Some(snap)).is_none());
}

fn body(value: &str) -> Form {
    let editor = form();
    {
        let mut state = editor.state.borrow_mut();
        state.info.role = "AXTextArea".into();
        state.info.multiline = true;
        state.info.location = value.encode_utf16().count() as isize;
        state.prefix = value.into();
    }
    editor
}

#[test]
fn a_document_completes_only_the_last_paragraph_at_the_collapsed_caret() {
    let editor = body("Quarterly report\r\nA🌱 ");
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    assert_eq!(snap.prefix(), "A🌱 ");
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    let (_trace, approval) = Trace::scenario(std::slice::from_ref(&change));
    assert!(matches!(
        approval
            .accept_changes(&mut [(&change, &mut adapter)])
            .as_slice(),
        [Applied::Outcome(Outcome::Verified)]
    ));
    assert_eq!(
        editor.state.borrow().prefix,
        "Quarterly report\r\nA🌱 report"
    );
    assert_eq!(editor.state.borrow().writes, ["report"]);
}

#[test]
fn a_document_with_a_selection_a_mid_sentence_caret_or_a_grid_parent_is_untouched() {
    for mutate in [
        (|m: &mut Metadata| m.length = 1) as fn(&mut Metadata),
        |m| m.location -= 1,
        |m| m.grid = true,
        |m| m.subrole = Some("AXSecureTextField".into()),
    ] {
        let editor = body("Header\nThanks for your hel");
        mutate(&mut editor.state.borrow_mut().info);
        assert!(Snapshot::capture("Sprout", editor.clone()).is_none());
        assert!(editor.state.borrow().writes.is_empty());
    }
}

#[test]
fn changing_an_earlier_line_after_preview_invalidates_the_append() {
    let editor = body("Public\nA🌱 ");
    let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
    let change = offer("A🌱 report");
    let mut adapter = snap.adapter(&change).unwrap();
    assert!(adapter.current(&change).unwrap());
    editor.state.borrow_mut().prefix = "Edited\nA🌱 ".into();
    assert!(!adapter.apply(&change).unwrap());
    assert!(editor.state.borrow().writes.is_empty());
}

#[test]
fn a_rich_text_suffix_must_fit_one_delivery_without_splitting_unicode() {
    let snap = Snapshot::capture("Sprout", body("A🌱 ")).unwrap();
    assert!(
        snap.adapter(&offer(&format!("A🌱 {}x", "🌱".repeat(16))))
            .is_none()
    );
    assert!(
        snap.adapter(&offer(&format!("A🌱 {}", "🌱".repeat(16))))
            .is_some()
    );
    let sentence = offer("A🌱 is a sign of new beginnings.");
    let mut adapter = snap.adapter(&sentence).unwrap();
    assert!(adapter.current(&sentence).unwrap());
    assert!(adapter.apply(&sentence).unwrap());
    assert!(adapter.holds(&sentence).unwrap());
}

#[test]
fn rich_text_caret_can_be_one_line_high_even_when_it_is_inside_the_document() {
    let area = Rect {
        x: 130.,
        y: 170.,
        width: 896.,
        height: 469.,
    };
    let raw = Rect {
        x: 396.04,
        y: 341.96,
        width: 0.,
        height: 21.5,
    };
    let letter = Rect {
        x: 386.37,
        y: 363.46,
        width: 9.67,
        height: 21.5,
    };
    let expected = Rect { y: letter.y, ..raw };
    assert_eq!(caret::aligned(area, raw, 195, Some(letter)), Some(expected));
    assert_eq!(
        caret::aligned(area, expected, 195, Some(letter)),
        Some(expected)
    );
    assert_eq!(
        caret::aligned(area, raw, 195, Some(Rect { x: 235., ..letter })),
        Some(raw)
    );
    assert_eq!(caret::aligned(area, raw, 195, None), Some(raw));
}

#[test]
fn an_editable_document_can_omit_enabled_but_a_disabled_or_composing_editor_stays_untouched() {
    use caret::can_insert;
    assert!(can_insert("AXTextArea", None, true, true, 0));
    assert!(!can_insert("AXTextArea", Some(false), true, true, 0));
    assert!(!can_insert("AXTextArea", None, false, true, 0));
    assert!(!can_insert("AXTextArea", None, true, false, 0));
    assert!(!can_insert("AXTextArea", Some(true), true, true, 2));
    assert!(!can_insert("AXTextField", None, true, true, 0));
    assert!(can_insert("AXTextField", Some(true), true, true, 0));
}

#[test]
fn a_document_with_a_local_identity_can_lack_a_readable_description() {
    use caret::editor_label;
    assert_eq!(editor_label(true, None, None, true), Some("Document text"));
    assert_eq!(editor_label(true, None, None, false), None);
    assert_eq!(editor_label(false, Some("Name"), None, true), None);
    assert_eq!(
        editor_label(false, None, Some(Some("Title")), false),
        Some("Title")
    );
    assert_eq!(
        editor_label(true, None, Some(Some("  ")), false),
        Some("Document text")
    );
}

#[test]
fn desktop_insertion_line_recovers_missing_geometry_and_rejects_a_different_cursor() {
    let area = Rect {
        x: 130.,
        y: 170.,
        width: 896.,
        height: 469.,
    };
    let raw = Rect {
        x: 396.04,
        y: 341.96,
        width: 0.,
        height: 21.5,
    };
    let agent = Rect {
        x: 396.04,
        y: 363.46,
        width: 2.,
        height: 21.5,
    };
    let expected = Rect { width: 0., ..agent };
    assert_eq!(
        caret::insertion(area, Some(raw), Some(agent), 195),
        Some(expected)
    );
    assert_eq!(
        caret::insertion(area, None, Some(agent), 195),
        Some(expected)
    );
    assert_eq!(
        caret::insertion(area, Some(raw), Some(Rect { x: 498., ..agent }), 195),
        None
    );
    assert_eq!(
        caret::insertion(area, None, Some(Rect { y: 820., ..agent }), 195),
        None
    );
    assert_eq!(caret::insertion(area, Some(raw), None, 195), Some(raw));
}

#[test]
fn a_lazy_editor_can_appear_after_the_typing_pause_without_another_key() {
    let now = Instant::now();
    let mut session = Session::<Form>::new();
    assert_eq!(session.recover(now, true), session::Recovery::Stop);
    session.edited(now);
    let at = now + PAUSE;
    assert_eq!(session.recover(at, true), session::Recovery::Activate);
    assert!(session.waiting(at));
    assert_eq!(
        session.recover(at + Duration::from_millis(120), true),
        session::Recovery::Retry
    );
    let editor = body("Hello, how are y");
    let prompt = session
        .observe(
            at + Duration::from_millis(520),
            Snapshot::capture(APP, editor),
        )
        .unwrap();
    assert_eq!(prompt.current.value, "Hello, how are y");
    assert_eq!(
        session.recover(at + Duration::from_secs(1), true),
        session::Recovery::Stop
    );
}

#[test]
fn accessibility_recovery_is_bounded_and_cancelled_when_focus_changes() {
    let now = Instant::now();
    let mut session = Session::<Form>::new();
    session.edited(now);
    let at = now + PAUSE;
    assert_eq!(session.recover(at, false), session::Recovery::Retry);
    assert_eq!(
        session.recover(at + Duration::from_millis(120), false),
        session::Recovery::Stop
    );
    session.edited(at);
    assert_eq!(
        session.recover(at + PAUSE, true),
        session::Recovery::Activate
    );
    assert_eq!(
        session.recover(at + PAUSE + Duration::from_secs(1), true),
        session::Recovery::Stop
    );
    session.reset();
    session.edited(at + PAUSE + Duration::from_secs(2));
    assert_eq!(
        session.recover(at + PAUSE * 2 + Duration::from_secs(2), true),
        session::Recovery::Retry
    );
    session.reset();
    assert_eq!(
        session.recover(at + PAUSE * 2 + Duration::from_secs(3), true),
        session::Recovery::Stop
    );
}

#[test]
fn document_boundary_allows_the_end_of_a_paragraph_but_never_a_mid_word_insertion() {
    assert!(caret::paragraph_end(17, 17, None));
    assert!(caret::paragraph_end(17, 38, Some("\n")));
    assert!(caret::paragraph_end(17, 18, Some("\r")));
    assert!(!caret::paragraph_end(17, 20, Some("e")));
    assert!(!caret::paragraph_end(17, 20, Some(" ")));
    assert!(!caret::paragraph_end(17, 20, None));
    assert!(!caret::paragraph_end(17, 16, Some("\n")));
}

#[test]
fn edits_before_delivery_cancel_a_waiting_append() {
    for mutate in [
        (|s: &mut State| s.prefix = "B🌱 ".into()) as fn(&mut State),
        |s| s.focus = 2,
        |s| s.info.length = 1,
        |s| s.info.hints.push("Private Browsing".into()),
    ] {
        let editor = form();
        let snap = Snapshot::capture("Sprout", editor.clone()).unwrap();
        let change = offer("A🌱 report");
        let mut adapter = snap.adapter(&change).unwrap();
        assert!(adapter.current(&change).unwrap());
        editor.state.borrow_mut().while_waiting = Some(mutate);
        assert!(!adapter.apply(&change).unwrap());
        assert!(editor.state.borrow().writes.is_empty());
    }
}

#[test]
fn scrolling_or_switching_away_does_not_keep_probing_the_editor() {
    let now = Instant::now();
    let mut session = Session::<Form>::new();
    assert!(session.take_read(now));
    assert!(!session.take_read(now));
    session.edited(now);
    assert!(!session.take_read(now));
    session.reset();
    for _ in 0..60 {
        session.reset();
        assert!(!session.take_read(now + PAUSE));
    }
    session.focus();
    assert!(session.take_read(now + PAUSE));
    assert!(!session.take_read(now + PAUSE));
    session.edited(now + PAUSE);
    assert!(session.take_read(now + PAUSE * 2));
    assert_eq!(
        session.recover(now + PAUSE * 2, true),
        session::Recovery::Activate
    );
    assert!(session.take_read(now + PAUSE * 3));
    assert!(!session.take_read(now + PAUSE * 3));
}

#[test]
fn the_preview_uses_the_editors_font_and_the_scale_of_the_last_glyph() {
    let font = caret::Typeface::new("Menlo-Regular", 11., 6.62).unwrap();
    assert_eq!(font.name, "Menlo-Regular");
    assert_eq!(font.size(6.5, 14.), Some(11.));
    let zoomed = caret::Typeface::new("HelveticaNeue", 11., 7.65).unwrap();
    assert!((zoomed.size(6.12, 16.).unwrap() - 13.75).abs() < 0.01);
    assert_eq!(zoomed.size(0., 16.), None);
    assert_eq!(zoomed.size(6.12, 7.), None);
    assert_eq!(font.size(1., 14.), None);
    assert!(caret::Typeface::new("bad\nname", 11., 6.62).is_none());
    assert!(caret::Typeface::new("Body", f64::NAN, 6.62).is_none());
}
