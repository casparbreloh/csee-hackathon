use carry_agent::{Change, Field, Proposal, Target};
use carry_desktop::preview::items;

fn draft(app: &str, label: &str) -> Change {
    Change {
        app: app.into(),
        summary: "Fill the draft".into(),
        target: Target::Text {
            fields: vec![Field {
                label: label.into(),
                value: "First".into(),
                before: None,
                guessed: true,
            }],
        },
    }
}

#[test]
fn the_separator_cannot_move_a_label_into_another_app() {
    let rows = |app, label| items(&[draft(app, label)], |_| true).unwrap();
    assert_ne!(
        rows("Desk · Accounts", "Name"),
        rows("Desk", "Accounts · Name")
    );
}

#[test]
fn a_guess_marks_only_its_own_value_even_when_wrapped() {
    let mut change = draft("Desk", "Arrival");
    let Target::Text { fields } = &mut change.target else {
        unreachable!()
    };
    fields.push(Field {
        label: "Details".into(),
        value: "A\nB".into(),
        before: None,
        guessed: false,
    });
    let rows = items(&[change], |line| line.chars().count() <= 18).unwrap();
    assert!(rows.iter().any(|row| row.contains("? \"First\"")));
    assert_eq!(
        rows.concat(),
        r#"Desk · Arrival → ? "First"Desk · Details → "A\nB""#
    );
}

#[test]
fn the_entire_move_including_its_destination_is_visible_or_the_preview_overflows() {
    let Proposal::Offer(plan) = Proposal::from_json(include_bytes!(
        "../../agent/tests/fixtures/p104-two-changes.json"
    ))
    .unwrap() else {
        unreachable!()
    };
    let rows = items(&plan.changes, |s| s.chars().count() <= 30).unwrap();
    let joined = rows.concat();
    assert!(joined.contains(r#"row "P-104" · Queue → "Vendor review""#));
    assert!(joined.ends_with(r#"Finder · "P-104.txt" · "Intake" → "Vendor review""#));
    assert!(items(&plan.changes, |s| s.chars().count() <= 5).is_none());
}
