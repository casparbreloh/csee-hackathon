use carry_agent::{Adapter, Applied, Change, Decision, Field, Outcome, Request, Target, Trace};

#[derive(Default)]
struct Recorder(Vec<Change>);

impl Adapter for Recorder {
    type Error = ();
    fn current(&mut self, _: &Change) -> Result<bool, ()> {
        Ok(true)
    }
    fn apply(&mut self, change: &Change) -> Result<bool, ()> {
        self.0.push(change.clone());
        Ok(true)
    }
    fn holds(&mut self, change: &Change) -> Result<bool, ()> {
        Ok(self.0.last() == Some(change))
    }
}

fn edit(value: &str) -> Change {
    Change {
        app: "Desk".into(),
        summary: "Fill the label".into(),
        target: Target::Text {
            fields: vec![Field {
                label: "Label".into(),
                value: value.into(),
                guessed: false,
                before: Some(String::new()),
            }],
        },
    }
}

#[test]
fn replacing_a_shown_edit_cannot_write() {
    let changes = [edit("A")];
    let (_trace, approval) = Trace::scenario(&changes);
    let mut desk = Recorder::default();
    let result =
        approval.accept_changes(&mut [(&edit("B"), &mut desk as &mut dyn Adapter<Error = ()>)]);
    assert!(desk.0.is_empty(), "{:?} {result:?}", desk.0);
    assert_ne!(result, [Applied::Outcome(Outcome::Verified)]);
}

fn route() -> carry_agent::Offer {
    let request = |id: &str, queue: &str| Request {
        id: id.into(),
        queue: queue.into(),
    };
    let (Decision::Offer(offer), _trace) = Trace::route_exact(
        &request("P-104", "Intake"),
        "New",
        &[("New", request("P-103", "Vendor review"))],
        &["Vendor review"],
    ) else {
        panic!()
    };
    offer
}

fn fixture(bytes: &[u8]) -> Vec<Change> {
    let carry_agent::Proposal::Offer(plan) = carry_agent::Proposal::from_json(bytes).unwrap()
    else {
        panic!()
    };
    plan.changes
}

#[test]
fn a_route_is_bound_before_display_and_cannot_be_replaced_afterward() {
    let changes = fixture(include_bytes!("fixtures/p104-two-changes.json"));
    assert!(route().bind(&[edit("B")]).is_none());
    assert!(route().bind(&[]).is_none());
    let mut altered = changes.clone();
    let Target::Cells { values, .. } = &mut altered[0].target else {
        panic!()
    };
    values[0].value = "Archive".into();
    assert!(route().bind(&altered).is_none());
    let mut other = changes.clone();
    let Target::File { name, .. } = &mut other[1].target else {
        panic!()
    };
    *name = "P-105.txt".into();
    assert!(route().bind(&other).is_none());
    let approval = route().bind(&changes).unwrap();
    let mut desk = Recorder::default();
    let result =
        approval.accept_changes(&mut [(&edit("B"), &mut desk as &mut dyn Adapter<Error = ()>)]);
    assert!(desk.0.is_empty());
    assert_eq!(result, [Applied::Skipped]);
}

#[test]
fn primary_and_all_have_distinct_ordered_changes() {
    let mut changes = fixture(include_bytes!("fixtures/numbers-orders.json"));
    changes.push(edit("B"));
    for (primary, indices, allowed) in [
        (true, &[0, 2][..], true),
        (false, &[0, 1, 2], true),
        (false, &[0, 2], false),
        (true, &[0, 1, 2], false),
        (true, &[1, 2], false),
        (true, &[0], false),
        (false, &[1, 0, 2], false),
        (true, &[], false),
    ] {
        let (_trace, approval) = Trace::scenario(&changes);
        let mut desks = [
            Recorder::default(),
            Recorder::default(),
            Recorder::default(),
        ];
        let mut steps: Vec<carry_agent::Step<'_, ()>> = indices
            .iter()
            .zip(&mut desks)
            .map(|(&i, desk)| (&changes[i], desk as &mut dyn Adapter<Error = ()>))
            .collect();
        let results = if primary {
            approval.accept_primary(&mut steps)
        } else {
            approval.accept_changes(&mut steps)
        };
        let expected = if allowed {
            Applied::Outcome(Outcome::Verified)
        } else {
            Applied::Skipped
        };
        assert_eq!(results.len(), indices.len());
        assert!(results.iter().all(|result| *result == expected));
        assert_eq!(
            desks.iter().map(|d| d.0.len()).sum::<usize>(),
            if allowed { indices.len() } else { 0 }
        );
    }
}

fn moved(name: &str, to: &str) -> Change {
    Change {
        app: "Finder".into(),
        summary: format!("Move {name} to {to}"),
        target: Target::File {
            name: name.into(),
            from: "Inbox".into(),
            to: to.into(),
        },
    }
}

#[test]
fn tab_on_an_offer_without_in_place_changes_applies_the_first_and_other_kinds() {
    let mut changes = vec![
        moved("Take-23.wav", "Voices"),
        moved("Take-24.wav", "Voices"),
    ];
    let mut elsewhere = moved("Take-23.txt", "Notes");
    elsewhere.app = "Archive".into();
    changes.push(elsewhere);
    for (indices, allowed) in [
        (&[0, 2][..], true),
        (&[0, 1, 2], false),
        (&[1, 2], false),
        (&[0], false),
    ] {
        let (_trace, approval) = Trace::scenario(&changes);
        let mut desks = [
            Recorder::default(),
            Recorder::default(),
            Recorder::default(),
        ];
        let mut steps: Vec<carry_agent::Step<'_, ()>> = indices
            .iter()
            .zip(&mut desks)
            .map(|(&i, desk)| (&changes[i], desk as &mut dyn Adapter<Error = ()>))
            .collect();
        let results = approval.accept_primary(&mut steps);
        let written = desks.iter().map(|d| d.0.len()).sum::<usize>();
        assert_eq!(
            written,
            if allowed { indices.len() } else { 0 },
            "{indices:?}"
        );
        assert_eq!(
            results
                .iter()
                .all(|r| *r == Applied::Outcome(Outcome::Verified)),
            allowed
        );
    }
}
