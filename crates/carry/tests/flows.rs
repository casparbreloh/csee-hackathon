mod support;

use carry::{Agent, Change, Decision, Observation};
use std::collections::{BTreeMap, BTreeSet};
use support::Form;
use tokio::time::{Duration, advance};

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
        committed: None,
    }
}

#[tokio::test(start_paused = true)]
async fn the_user_must_have_settled_on_the_target_before_carry_offers() {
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
    advance(interval - Duration::from_millis(1)).await;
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Flow {
    id: String,
    events: Vec<Event>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    scope: String,
    item: String,
    facts: BTreeMap<String, String>,
    fields: BTreeMap<String, String>,
    focus: String,
    manual: bool,
    expect: Vec<Change>,
}

#[tokio::test(start_paused = true)]
async fn replay_activity() {
    let source = match std::env::var_os("CARRY_FLOWS") {
        Some(path) => {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            std::fs::read_to_string(root.join(path)).expect("cannot read activity cases")
        }
        None => include_str!("../../../evals/activity.jsonl").to_owned(),
    };
    let mut ids = BTreeSet::new();
    let (mut hits, mut missed, mut wrong, mut quiet, mut interruptions) = (0, 0, 0, 0, 0);
    let mut correct = 0;
    for (row, line) in source.lines().enumerate() {
        let Flow { id, events } = serde_json::from_str(line)
            .unwrap_or_else(|_| panic!("invalid flow on line {}", row + 1));
        assert!(!id.trim().is_empty() && ids.insert(id) && !events.is_empty());
        let mut agent = Agent::default();
        let mut matched = true;
        for (index, event) in events.into_iter().enumerate() {
            let Event {
                scope,
                item,
                facts,
                fields,
                focus,
                manual,
                expect,
            } = event;
            let mut form = Form {
                view: Observation {
                    revision: format!("{scope}-{item}"),
                    scope,
                    item,
                    facts,
                    fields,
                },
                focus,
                manual,
                committed: None,
            };
            let actual = form.settle(&mut agent).await;
            match (expect.is_empty(), actual.is_empty()) {
                (true, true) => quiet += 1,
                (true, false) => interruptions += 1,
                (false, true) => missed += 1,
                (false, false) if actual == expect => hits += 1,
                _ => wrong += 1,
            }
            if actual != expect {
                matched = false;
                eprintln!("Mismatch at line {}, event {}", row + 1, index + 1);
            }
        }
        correct += usize::from(matched);
    }
    assert!(!ids.is_empty());
    eprintln!(
        "{}",
        serde_json::json!({
            "flows":ids.len(), "correct":correct, "hits":hits, "missed":missed,
            "wrong":wrong, "quiet":quiet, "interruptions":interruptions
        })
    );
    assert_eq!(correct, ids.len());
}

#[tokio::test(start_paused = true)]
async fn returning_to_an_unchanged_form_preserves_manual_edits_and_corrections_only() {
    for (gap, changed) in [(false, false), (true, false), (true, true)] {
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
            if gap {
                if id == 3 {
                    assert!(agent.observe(&mut Hidden).await.is_err());
                } else {
                    other.view.facts.clear();
                    assert!(agent.observe(&mut other).await.unwrap().is_none());
                }
                assert!(agent.next_read().is_none());
            }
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

struct Hidden;

impl carry::Surface for Hidden {
    fn read(&mut self) -> std::io::Result<Observation> {
        Err(std::io::ErrorKind::NotFound.into())
    }

    fn write(&mut self, _: carry::Approved<'_>) -> std::io::Result<()> {
        panic!("lost target")
    }
}

#[tokio::test(start_paused = true)]
async fn a_delayed_manual_commit_must_match_the_record_seen_before_the_gap() {
    for changed_document in [true, false] {
        let mut agent = Agent::default();
        let mut current = ticket(3);
        current.view.facts.remove("Code");
        for id in 1..=2 {
            let mut form = ticket(id);
            form.view.facts.remove("Code");
            assert!(form.settle(&mut agent).await.is_empty());
            form.view.fields.insert("Queue".into(), "Proofing".into());
            assert!(form.settle(&mut agent).await.is_empty());
        }
        assert_eq!(current.settle(&mut agent).await[0].value, "Proofing");
        current.view.fields.insert("Queue".into(), "Hold".into());
        assert!(agent.observe(&mut Hidden).await.is_err());
        if changed_document {
            current.view.revision.push('x');
        }
        let mut next = ticket(4);
        next.view.facts.remove("Code");
        next.committed = Some(current.view);
        let offer = next.settle(&mut agent).await;
        assert_eq!(offer.len(), usize::from(changed_document), "{offer:?}");
    }
}

#[tokio::test]
async fn tab_cannot_resume_a_hint_after_losing_or_switching_the_target() {
    let mut incomplete = ticket(98);
    incomplete.view.facts.clear();
    for changed in [None, Some(incomplete), Some(ticket(99))] {
        let mut agent = Agent::default();
        let mut form = ticket(98);
        let change = Change {
            field: "Queue".into(),
            value: "Hold".into(),
        };
        let Decision::Offer(review) = agent
            .consider(&mut form, carry::Cue::Fill(vec![change]))
            .await
        else {
            panic!()
        };
        let shown = review.show();
        if let Some(mut item) = changed {
            assert!(agent.observe(&mut item).await.unwrap().is_none());
        } else {
            assert!(agent.observe(&mut Hidden).await.is_err());
        }
        let receipt = shown.accept();
        assert!(receipt.blocked());
        assert_eq!(receipt.trace().json()["outcome"], "superseded");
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
