use carry::{Agent, Change, Cue, Decision, Observation, Surface};
use std::{cell::RefCell, io, rc::Rc};

#[derive(Clone)]
struct Desk(Rc<RefCell<Observation>>);

impl Desk {
    fn new() -> Self {
        Self(Rc::new(RefCell::new(Observation {
            scope: "Print shop".into(),
            item: "job-87".into(),
            revision: "document A".into(),
            facts: [("Kind".into(), "Proof".into())].into(),
            fields: [
                ("Reply".into(), String::new()),
                ("Lane".into(), String::new()),
            ]
            .into(),
        })))
    }
}

impl Surface for Desk {
    fn read(&mut self) -> io::Result<Observation> {
        Ok(self.0.borrow().clone())
    }
    fn write(&mut self, approved: carry::Approved<'_>) -> io::Result<()> {
        let expected = approved.before();
        let change = approved.authorize()?;
        assert_eq!(&*self.0.borrow(), expected);
        self.0
            .borrow_mut()
            .fields
            .insert(change.field.clone(), change.value.clone());
        Ok(())
    }
}

fn lane() -> Change {
    Change {
        field: "Lane".into(),
        value: "Review".into(),
    }
}

#[tokio::test]
async fn tab_is_bound_to_the_reviewed_document_and_value() {
    let desk = Desk::new();
    let mut agent = Agent::default();
    let request = || Cue::Fill(vec![lane()]);
    let Decision::Offer(review) = agent.consider(desk.clone(), request()).await else {
        panic!()
    };
    assert_eq!(review.changes(), &[lane()]);
    assert!(desk.0.borrow().fields["Lane"].is_empty());
    let shown = review.show();
    desk.0.borrow_mut().revision = "document B".into();
    let changed = shown.accept();
    assert!(!changed.verified());
    assert!(changed.blocked());
    assert!(desk.0.borrow().fields["Lane"].is_empty());

    let Decision::Offer(review) = agent.consider(desk.clone(), request()).await else {
        panic!()
    };
    let receipt = review.show().accept();
    assert!(receipt.verified());
    assert_eq!(desk.0.borrow().fields["Lane"], "Review");
    assert!(desk.0.borrow().fields["Reply"].is_empty());
    assert!(matches!(
        agent.consider(desk.clone(), request()).await,
        Decision::Quiet(_)
    ));
}

#[tokio::test]
async fn two_verified_teachings_survive_restart_and_only_wake_once_for_new_work() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Agent::new(carry::memory::Memory::open(dir.path().join("examples")).unwrap());
    let mut agent = open();
    for item in ["job-1", "job-2"] {
        let desk = Desk::new();
        desk.0.borrow_mut().item = item.into();
        assert!(matches!(
            agent.consider(desk.clone(), Cue::Focus).await,
            Decision::Quiet(_)
        ));
        let Decision::Offer(review) = agent.consider(desk.clone(), Cue::Fill(vec![lane()])).await
        else {
            panic!()
        };
        let receipt = review.show().accept();
        agent.remember(&receipt).unwrap();
    }
    let mut agent = open();
    let desk = Desk::new();
    let Decision::Offer(review) = agent.consider(desk.clone(), Cue::Workflow).await else {
        panic!()
    };
    assert_eq!(review.runs(), 2);
    assert_eq!(review.changes(), &[lane()]);
    review.show().dismiss();
    assert!(matches!(
        agent.consider(desk.clone(), Cue::Focus).await,
        Decision::Quiet(_)
    ));
    assert!(desk.0.borrow().fields["Lane"].is_empty());

    desk.0.borrow_mut().item = "job-99".into();
    desk.0
        .borrow_mut()
        .facts
        .insert("Kind".into(), "Packing".into());
    assert!(matches!(
        agent.consider(desk.clone(), Cue::Workflow).await,
        Decision::Quiet(_)
    ));
    desk.0
        .borrow_mut()
        .facts
        .insert("Kind".into(), "Proof".into());
    let Decision::Offer(review) = agent.consider(desk.clone(), Cue::Focus).await else {
        panic!()
    };
    desk.0.borrow_mut().item = "job-100".into();
    let stale = review.show().accept();
    assert!(agent.remember(&stale).is_err());
    agent.forget().unwrap();
    assert!(matches!(
        open().consider(desk, Cue::Focus).await,
        Decision::Quiet(_)
    ));
}

#[tokio::test]
async fn superseding_a_review_revokes_the_first_even_if_nothing_changed() {
    let desk = Desk::new();
    let mut agent = Agent::default();
    let Decision::Offer(old) = agent.consider(desk.clone(), Cue::Fill(vec![lane()])).await else {
        panic!()
    };
    let old = old.show();
    let Decision::Offer(current) = agent.consider(desk.clone(), Cue::Fill(vec![lane()])).await
    else {
        panic!()
    };
    assert!(old.accept().blocked());
    assert!(current.show().accept().verified());
}

#[tokio::test(start_paused = true)]
async fn expired_cards_have_no_authority_to_write() {
    let desk = Desk::new();
    let mut agent = Agent::default();
    let Decision::Offer(review) = agent.consider(desk.clone(), Cue::Fill(vec![lane()])).await
    else {
        panic!()
    };
    let shown = review.show();
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    assert!(shown.accept().blocked());
    assert!(desk.0.borrow().fields["Lane"].is_empty());
}

#[tokio::test]
async fn unsafe_or_ambiguous_evidence_stays_quiet() {
    let mut agent = Agent::default();
    for hidden in [
        "\u{202e}Review",
        "\u{2800}",
        "\u{200c}",
        " \t ",
        &"A".repeat(4097),
    ] {
        let changes = vec![Change {
            value: hidden.into(),
            ..lane()
        }];
        assert!(matches!(
            agent.consider(Desk::new(), Cue::Fill(changes)).await,
            Decision::Quiet(_)
        ));
    }
    for label in ["Lane ", "lane:", "LANE", "L\u{200b}ane"] {
        let desk = Desk::new();
        desk.0
            .borrow_mut()
            .fields
            .insert(label.to_string(), String::new());
        assert!(matches!(
            agent.consider(desk, Cue::Fill(vec![lane()])).await,
            Decision::Quiet(_)
        ));
    }
    for fact in [false, true] {
        let desk = Desk::new();
        let mut edit = lane();
        if fact {
            desk.0
                .borrow_mut()
                .facts
                .insert("OTPInput".into(), "fictional".into());
        } else {
            edit.field = "Access PIN".into();
            desk.0
                .borrow_mut()
                .fields
                .insert(edit.field.clone(), String::new());
        }
        assert!(matches!(
            agent.consider(desk, Cue::Fill(vec![edit])).await,
            Decision::Quiet(_)
        ));
    }
    let desk = Desk::new();
    desk.0.borrow_mut().item.clear();
    assert!(matches!(
        agent.consider(desk, Cue::Fill(vec![lane()])).await,
        Decision::Quiet(_)
    ));
    assert!(matches!(
        agent
            .consider(Desk::new(), Cue::Fill(vec![lane(), lane()]))
            .await,
        Decision::Quiet(_)
    ));
}

#[tokio::test]
async fn local_receipts_count_one_preflight_and_each_write_and_readback() {
    let desk = Desk::new();
    let mut agent = Agent::default();
    let changes = vec![
        lane(),
        Change {
            field: "Reply".into(),
            value: "Confidential proof".into(),
        },
    ];
    let request = || Cue::Fill(changes.clone());
    let Decision::Offer(first) = agent.consider(desk.clone(), request()).await else {
        panic!()
    };
    let dismissed = first.show().dismiss().json();
    assert_eq!(dismissed["scores"]["accepted"], 0);
    assert_eq!(dismissed["write"]["calls"], 0);
    let Decision::Offer(review) = agent.consider(desk.clone(), request()).await else {
        panic!()
    };
    let receipt = review.show().accept();
    assert!(receipt.verified());
    let trace = receipt.trace().json();
    assert_eq!(trace["scores"]["verified_completion"], 1);
    assert_eq!(trace["preflight"]["calls"], 1);
    assert_eq!(trace["write"]["calls"], 2);
    assert_eq!(trace["verify"]["calls"], 2);
    assert!(trace["model"].is_null());
    assert!(!trace.to_string().contains("Confidential proof"));
}

#[tokio::test]
async fn an_uncertain_write_stops_the_suffix_and_cannot_teach_memory() {
    struct Fault(Desk);
    impl Surface for Fault {
        fn read(&mut self) -> io::Result<Observation> {
            self.0.read()
        }
        fn write(&mut self, approved: carry::Approved<'_>) -> io::Result<()> {
            self.0.write(approved)?;
            Err(io::ErrorKind::Interrupted.into())
        }
    }
    let desk = Desk::new();
    let mut agent = Agent::default();
    let changes = vec![
        lane(),
        Change {
            field: "Reply".into(),
            value: "Proof".into(),
        },
    ];
    let Decision::Offer(review) = agent
        .consider(Fault(desk.clone()), Cue::Fill(changes))
        .await
    else {
        panic!()
    };
    let receipt = review.show().accept();
    assert!(!receipt.blocked());
    assert!(!receipt.verified());
    assert!(agent.remember(&receipt).is_err());
    assert_eq!(desk.0.borrow().fields["Lane"], "Review");
    assert_eq!(desk.0.borrow().fields["Reply"], "");
    let trace = receipt.trace().json();
    assert_eq!(trace["verify"]["calls"], 1);
    assert_eq!(trace["write"]["calls"], 1);
    assert_eq!(trace["scores"]["verified_completion"], 0);
}

async fn settle(agent: &mut Agent, desk: &mut Desk) {
    assert!(agent.observe(desk).await.unwrap().is_none());
    tokio::time::advance(std::time::Duration::from_millis(450)).await;
}

#[tokio::test(start_paused = true)]
async fn ordinary_edits_teach_carry_without_any_request_or_teach_button() {
    let mut desk = Desk::new();
    let mut agent = Agent::default();
    for item in ["job-91", "job-92"] {
        desk.0.borrow_mut().item = item.into();
        desk.0.borrow_mut().fields.insert("Lane".into(), "".into());
        settle(&mut agent, &mut desk).await;
        assert!(matches!(
            agent.observe(&mut desk).await.unwrap(),
            Some(Decision::Quiet(_))
        ));
        desk.0
            .borrow_mut()
            .fields
            .insert("Lane".into(), "Rev".into());
        assert!(agent.observe(&mut desk).await.unwrap().is_none());
        desk.0
            .borrow_mut()
            .fields
            .insert("Lane".into(), "Review".into());
        settle(&mut agent, &mut desk).await;
        assert!(agent.observe(&mut desk).await.unwrap().is_none());
    }
    desk.0.borrow_mut().item = "job-93".into();
    desk.0.borrow_mut().fields.insert("Lane".into(), "".into());
    settle(&mut agent, &mut desk).await;
    let Some(Decision::Offer(review)) = agent.observe(&mut desk).await.unwrap() else {
        panic!()
    };
    assert_eq!(review.changes(), &[lane()]);
    assert_eq!(review.runs(), 2);
    let receipt = review.show().accept();
    assert!(receipt.verified());
    assert!(!receipt.trace().model_called());
    assert_eq!(desk.0.borrow().fields["Lane"], "Review");
    settle(&mut agent, &mut desk).await;
    assert!(agent.observe(&mut desk).await.unwrap().is_none());
    desk.0.borrow_mut().item = "job-94".into();
    desk.0.borrow_mut().fields.insert("Lane".into(), "".into());
    settle(&mut agent, &mut desk).await;
    let Some(Decision::Offer(review)) = agent.observe(&mut desk).await.unwrap() else {
        panic!()
    };
    assert_eq!(review.runs(), 2);
    review.show().dismiss();
    assert!(desk.0.borrow().fields["Lane"].is_empty());
    assert!(agent.observe(&mut desk).await.unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn prefilled_or_swapped_screens_are_not_demonstrations() {
    let mut desk = Desk::new();
    let mut agent = Agent::default();
    for item in ["job-91", "job-92", "job-93"] {
        desk.0.borrow_mut().item = item.into();
        desk.0.borrow_mut().fields.insert("Lane".into(), "".into());
        settle(&mut agent, &mut desk).await;
        assert!(matches!(
            agent.observe(&mut desk).await.unwrap(),
            Some(Decision::Quiet(_))
        ));
        desk.0.borrow_mut().revision.push('B');
        desk.0
            .borrow_mut()
            .fields
            .insert("Lane".into(), "Review".into());
        settle(&mut agent, &mut desk).await;
        assert!(!matches!(
            agent.observe(&mut desk).await.unwrap(),
            Some(Decision::Offer(_))
        ));
    }
}

#[tokio::test]
async fn working_on_revokes_the_card_without_a_negative_feedback_score() {
    let desk = Desk::new();
    let mut agent = Agent::default();
    let Decision::Offer(review) = agent.consider(desk.clone(), Cue::Fill(vec![lane()])).await
    else {
        panic!()
    };
    assert_eq!(review.item(), "job-87");
    let mut shown = review.show();
    assert!(shown.current());
    desk.0
        .borrow_mut()
        .fields
        .insert("Lane".into(), "Other".into());
    assert!(!shown.current());
    let data = shown.withdraw().json();
    assert_eq!(data["outcome"], "superseded");
    assert!(data["scores"]["accepted"].is_null());
    assert_eq!(data["write"]["calls"], 0);
}

#[tokio::test(start_paused = true)]
async fn a_pause_between_fields_is_one_demonstration_and_a_changed_field_invalidates_both() {
    let mut agent = Agent::default();
    let mut desk = Desk::new();
    let reply = Change {
        field: "Reply".into(),
        value: "Ready".into(),
    };
    for item in ["job-1", "job-2", "job-3"] {
        desk.0.borrow_mut().item = item.into();
        desk.0
            .borrow_mut()
            .fields
            .values_mut()
            .for_each(|s| s.clear());
        settle(&mut agent, &mut desk).await;
        if item == "job-3" {
            break;
        }
        assert!(matches!(
            agent.observe(&mut desk).await.unwrap(),
            Some(Decision::Quiet(_))
        ));
        for change in [lane(), reply.clone()] {
            desk.0
                .borrow_mut()
                .fields
                .insert(change.field, change.value);
            settle(&mut agent, &mut desk).await;
            assert!(agent.observe(&mut desk).await.unwrap().is_none());
        }
    }
    let alias = desk.clone();
    let Some(Decision::Offer(review)) = agent.observe(&mut desk).await.unwrap() else {
        panic!()
    };
    assert_eq!(review.changes(), &[lane(), reply.clone()]);
    let trace = review.present(|_, before, changes, _| {
        assert_eq!(before.fields["Lane"], "");
        assert_eq!(changes, &[lane(), reply.clone()]);
        alias
            .0
            .borrow_mut()
            .fields
            .insert("Lane".into(), "Somewhere else".into());
        carry::Key::Tab(2)
    });
    assert_eq!(trace.json()["outcome"], "context_changed");
    assert_eq!(trace.json()["write"]["calls"], 0);
    assert_eq!(alias.0.borrow().fields["Reply"], "");
}

#[tokio::test]
async fn the_last_tab_applies_both_changes_and_shares_one_trace() {
    use carry::Key;
    let desk = Desk::new();
    let mut agent = Agent::default();
    let second = Change {
        field: "Reply".into(),
        value: "Ready".into(),
    };
    let Decision::Offer(review) = agent
        .consider(desk.clone(), Cue::Fill(vec![lane(), second.clone()]))
        .await
    else {
        panic!()
    };
    let trace = review.present(|_, before, changes, _| {
        assert_eq!(before.fields["Lane"], "");
        assert_eq!(desk.0.borrow().fields["Lane"], "");
        assert_eq!(changes, &[lane(), second.clone()]);
        Key::Tab(2)
    });
    let data = trace.json();
    assert_eq!(data["outcome"], "verified");
    assert_eq!(data["write"]["calls"], 2);
    assert_eq!(data["verify"]["calls"], 2);
    assert_eq!(desk.0.borrow().fields["Lane"], "Review");
    assert_eq!(desk.0.borrow().fields["Reply"], "Ready");
}

#[tokio::test(start_paused = true)]
async fn dismissing_then_typing_a_correction_suppresses_the_next_wrong_suggestion() {
    let mut desk = Desk::new();
    let mut memory = carry::memory::Memory::default();
    let first = desk.read().unwrap();
    for item in ["job-71", "job-72"] {
        memory
            .remember(&first.scope, item, &first.facts, &[lane()])
            .unwrap();
    }
    let mut agent = Agent::new(memory);
    settle(&mut agent, &mut desk).await;
    let Some(Decision::Offer(review)) = agent.observe(&mut desk).await.unwrap() else {
        panic!()
    };
    review.show().dismiss();
    desk.0
        .borrow_mut()
        .fields
        .insert("Lane".into(), "Rush".into());
    settle(&mut agent, &mut desk).await;
    assert!(agent.observe(&mut desk).await.unwrap().is_none());
    desk.0.borrow_mut().fields.insert("Lane".into(), "".into());
    desk.0.borrow_mut().item = "job-88".into();
    settle(&mut agent, &mut desk).await;
    assert!(matches!(
        agent.observe(&mut desk).await.unwrap(),
        Some(Decision::Quiet(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn first_focus_settles_fast_and_reports_the_whole_delay() {
    use std::time::Duration;
    let mut agent = Agent::default();
    let mut desk = Desk::new();
    assert!(agent.observe(&mut desk).await.unwrap().is_none());
    tokio::time::advance(Duration::from_millis(40)).await;
    assert!(agent.observe(&mut desk).await.unwrap().is_none());
    tokio::time::advance(Duration::from_millis(80)).await;
    let Some(Decision::Quiet(trace)) = agent.observe(&mut desk).await.unwrap() else {
        panic!()
    };
    assert_eq!(trace.json()["decision_ms"], 120.);
    desk.0.borrow_mut().item = "job-88".into();
    settle(&mut agent, &mut desk).await;
    let Some(Decision::Quiet(trace)) = agent.observe(&mut desk).await.unwrap() else {
        panic!()
    };
    assert_eq!(trace.json()["source"], "focus");
}

#[tokio::test]
async fn dismissal_cancels_the_whole_preview() {
    let desk = Desk::new();
    let mut agent = Agent::default();
    let edits = vec![
        lane(),
        Change {
            field: "Reply".into(),
            value: "Ready".into(),
        },
    ];
    let Decision::Offer(review) = agent.consider(desk.clone(), Cue::Fill(edits)).await else {
        panic!()
    };
    let trace = review.present(|_, _, _, _| carry::Key::Escape);
    assert!(desk.0.borrow().fields.values().all(String::is_empty));
    assert_eq!(trace.json()["write"]["calls"], 0);
    assert_eq!(trace.json()["outcome"], "dismissed");
}

#[tokio::test(start_paused = true)]
async fn time_spent_rechecking_the_app_cannot_extend_the_approval_window() {
    struct Slow(Desk, usize);
    impl Surface for Slow {
        fn read(&mut self) -> io::Result<Observation> {
            self.1 += 1;
            if self.1 == 2 {
                std::thread::sleep(std::time::Duration::from_millis(65));
            }
            self.0.read()
        }
        fn write(&mut self, approved: carry::Approved<'_>) -> io::Result<()> {
            self.0.write(approved)
        }
    }
    let desk = Desk::new();
    let mut agent = Agent::default();
    let Decision::Offer(review) = agent
        .consider(Slow(desk.clone(), 0), Cue::Fill(vec![lane()]))
        .await
    else {
        panic!()
    };
    let shown = review.show();
    tokio::time::advance(std::time::Duration::from_millis(29950)).await;
    tokio::time::resume();
    let receipt = shown.accept();
    assert!(receipt.blocked());
    assert_eq!(receipt.trace().json()["write"]["calls"], 0);
    assert_eq!(desk.0.borrow().fields["Lane"], "");
}

#[tokio::test]
async fn fewer_or_extra_confirmations_never_authorize_the_group() {
    let desk = Desk::new();
    let mut agent = Agent::default();
    for count in [0, 1, 3] {
        let changes = vec![
            lane(),
            Change {
                field: "Reply".into(),
                value: "Done".into(),
            },
        ];
        let Decision::Offer(review) = agent.consider(desk.clone(), Cue::Fill(changes)).await else {
            panic!()
        };
        let trace = review.present(|_, _, _, _| carry::Key::Tab(count));
        assert_eq!(trace.json()["write"]["calls"], 0);
        assert!(trace.json()["scores"]["accepted"].is_null());
        assert!(desk.0.borrow().fields.values().all(String::is_empty));
    }
}

#[tokio::test(start_paused = true)]
async fn a_manual_correction_with_an_unchanged_companion_blocks_the_old_preview() {
    let mut desk = Desk::new();
    let mut memory = carry::memory::Memory::default();
    let first = desk.read().unwrap();
    let same = Change {
        field: "Reply".into(),
        value: "Done".into(),
    };
    for item in ["job-71", "job-72"] {
        memory
            .remember(&first.scope, item, &first.facts, &[lane(), same.clone()])
            .unwrap();
    }
    let mut agent = Agent::new(memory);
    settle(&mut agent, &mut desk).await;
    let Some(Decision::Offer(review)) = agent.observe(&mut desk).await.unwrap() else {
        panic!()
    };
    review.show().dismiss();
    desk.0
        .borrow_mut()
        .fields
        .insert("Lane".into(), "Rush".into());
    desk.0.borrow_mut().fields.insert(same.field, same.value);
    settle(&mut agent, &mut desk).await;
    assert!(agent.observe(&mut desk).await.unwrap().is_none());
    *desk.0.borrow_mut() = Observation {
        item: "job-88".into(),
        ..first
    };
    settle(&mut agent, &mut desk).await;
    assert!(matches!(
        agent.observe(&mut desk).await.unwrap(),
        Some(Decision::Quiet(_))
    ));
}

#[tokio::test]
async fn the_settle_period_starts_after_a_slow_read() {
    struct Slow(Desk);
    impl Surface for Slow {
        fn read(&mut self) -> io::Result<Observation> {
            std::thread::sleep(std::time::Duration::from_millis(110));
            self.0.read()
        }
        fn write(&mut self, _: carry::Approved<'_>) -> io::Result<()> {
            panic!()
        }
    }
    let mut agent = Agent::default();
    assert!(
        agent
            .observe(&mut Slow(Desk::new()))
            .await
            .unwrap()
            .is_none()
    );
    assert!(!agent.next_read().unwrap().is_zero());
}
