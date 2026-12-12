use carry::{Agent, Approved, Change, Decision, Observation, Surface};
use std::io;
use tokio::time::{Duration, advance};

struct Form {
    view: Observation,
    focus: String,
    manual: bool,
}

impl Surface for Form {
    fn read(&mut self) -> io::Result<Observation> {
        Ok(self.view.clone())
    }
    fn focused(&self) -> Option<&str> {
        Some(&self.focus)
    }
    fn can_present(&self, changes: &[Change]) -> bool {
        changes.iter().any(|change| change.field == self.focus)
    }
    fn demonstrated(&self, _: &str) -> bool {
        self.manual
    }
    fn write(&mut self, _: Approved<'_>) -> io::Result<()> {
        panic!("no approval was given")
    }
}

impl Form {
    async fn settle(&mut self, agent: &mut Agent) -> Vec<Change> {
        assert!(agent.observe(self).await.unwrap().is_none());
        let Some(delay) = agent.next_read() else {
            return vec![];
        };
        advance(delay).await;
        match agent.observe(self).await.unwrap() {
            Some(Decision::Offer(review)) => {
                let changes = review.changes().to_owned();
                let trace = review.show().dismiss();
                assert!(!trace.model_called());
                changes
            }
            Some(Decision::Quiet(trace)) => {
                assert!(!trace.model_called());
                vec![]
            }
            Some(Decision::Failed(_)) => panic!("a failed decision is not a quiet decision"),
            None => vec![],
        }
    }
}

fn ticket(id: u32) -> Form {
    Form {
        view: Observation {
            scope: "Intake".into(),
            item: format!("T-{id}"),
            revision: format!("form {id}"),
            facts: [
                ("Kind".into(), "Proof".into()),
                ("Code".into(), format!("R-{id}")),
            ]
            .into(),
            fields: ["Reference", "Queue", "Memo"]
                .map(|k| (k.into(), String::new()))
                .into(),
        },
        focus: "Queue".into(),
        manual: true,
    }
}

#[tokio::test(start_paused = true)]
async fn the_user_must_have_settled_on_the_target_before_carry_offers() {
    for delay in [1, 45, 94] {
        let mut agent = Agent::default();
        for id in 1..=2 {
            let mut form = ticket(id);
            form.view.facts.remove("Code");
            assert!(form.settle(&mut agent).await.is_empty());
            form.view.fields.insert("Queue".into(), "Proofing".into());
            assert!(form.settle(&mut agent).await.is_empty());
        }
        let mut form = ticket(3);
        form.view.facts.remove("Code");
        form.focus = "Memo".into();
        assert!(agent.observe(&mut form).await.unwrap().is_none());
        let interval = agent.next_read().unwrap();
        advance(Duration::from_millis(delay)).await;
        form.focus = "Queue".into();
        assert!(agent.observe(&mut form).await.unwrap().is_none());
        assert_eq!(agent.next_read(), Some(interval));
        advance(interval).await;
        let Some(Decision::Offer(review)) = agent.observe(&mut form).await.unwrap() else {
            panic!()
        };
        assert_eq!(
            review.changes(),
            &[Change {
                field: "Queue".into(),
                value: "Proofing".into()
            }]
        );
        review.show().dismiss();
    }
}

#[tokio::test(start_paused = true)]
async fn interleaved_work_learns_per_scope_and_new_evidence_does_not_repeat_dismissals() {
    for scopes in [&["Intake"][..], &["Intake", "Intake West"][..]] {
        for focus in ["Queue", "Reference"] {
            for copy in [true, false] {
                for ids in [[2, 1, 3, 4, 3, 5], [1, 2, 3, 4, 3, 5]] {
                    replay(scopes, focus, copy, ids).await;
                }
            }
        }
    }
}

async fn replay(scopes: &[&str], focus: &str, copy: bool, ids: [u32; 6]) {
    let mut agent = Agent::default();

    let record = |id, scope: &str| {
        let mut form = ticket(id);
        form.view.scope = scope.into();
        form.focus = focus.into();
        if !copy {
            form.view.facts.remove("Code");
        }
        form
    };
    let expected = |id, scope: &str| {
        let mut edits = vec![
            Change {
                field: "Queue".into(),
                value: format!("Review {scope}"),
            },
            Change {
                field: "Reference".into(),
                value: if copy {
                    format!("R-{id}")
                } else {
                    "Check".into()
                },
            },
        ];
        if focus == "Reference" {
            edits.reverse();
        }
        edits
    };
    for (step, id) in ids.into_iter().enumerate() {
        for &scope in scopes {
            let mut form = record(id, scope);
            let edits = expected(id, scope);
            let actual = form.settle(&mut agent).await;
            assert_eq!(
                actual,
                if matches!(step, 2 | 3 | 5) {
                    edits.as_slice()
                } else {
                    &[]
                },
                "step {step} in {scope}"
            );
            if matches!(step, 0 | 1 | 3) {
                for edit in edits {
                    form.view.fields.insert(edit.field, edit.value);
                }
                assert!(form.settle(&mut agent).await.is_empty());
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn returning_to_an_unchanged_form_preserves_manual_edits_and_corrections_only() {
    for changed in [false, true] {
        let mut agent = Agent::default();
        for id in 1..=4 {
            let mut form = ticket(id);
            form.view.facts.remove("Code");
            let offer = form.settle(&mut agent).await;
            if id == 3 && !changed {
                assert_eq!(
                    offer,
                    [Change {
                        field: "Queue".into(),
                        value: "Proofing".into()
                    }]
                );
            } else {
                assert!(offer.is_empty(), "unexpected offer on ticket {id}");
            }
            if id == 4 || (id == 3 && changed) {
                continue;
            }
            let value = if id == 3 { "Hold" } else { "Proofing" };
            form.view.fields.insert("Queue".into(), value.into());
            assert!(form.settle(&mut agent).await.is_empty());
            let mut other = ticket(id);
            other.view.scope = "Printing".into();
            assert!(other.settle(&mut agent).await.is_empty());
            form.manual = false;
            if changed {
                form.view
                    .fields
                    .insert("Queue".into(), "Edited by app".into());
            }
            assert!(form.settle(&mut agent).await.is_empty());
        }
    }
}

#[tokio::test]
async fn tab_is_bound_to_the_initial_field_even_if_the_new_focus_is_also_in_the_offer() {
    let mut agent = Agent::default();
    let mut form = ticket(7);
    let changes = ["Queue", "Reference"].map(|field| Change {
        field: field.into(),
        value: "Check".into(),
    });
    let Decision::Offer(review) = agent
        .consider(&mut form, carry::Cue::Fill(changes.to_vec()))
        .await
    else {
        panic!()
    };
    let trace = review.present(|form, _, _, _| {
        form.focus = "Reference".into();
        carry::Key::Tab(2)
    });
    assert_eq!(trace.json()["outcome"], "context_changed");
    assert_eq!(trace.json()["write"]["calls"], 0);
}
