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

fn guessed(value: &str, width: usize) -> Option<Vec<String>> {
    let mut change = draft("Desk", "Note");
    let Target::Text { fields } = &mut change.target else {
        unreachable!()
    };
    fields[0].value = value.into();
    items(&[change], |line| line.chars().count() <= width)
}

#[test]
fn the_guess_stays_with_the_first_whole_character() {
    let rows = guessed("👩‍💻ABC", 6).unwrap();
    assert!(rows.iter().any(|row| row == "? \"👩‍💻"));
    assert!(guessed("👩‍💻ABC", 5).is_none());
}

#[test]
fn long_values_wrap_between_graphemes_within_the_card_budget() {
    let value = "e\u{301}".repeat(300);
    let rows = guessed(&value, 64).unwrap();
    assert_eq!(rows.concat(), format!("Desk · Note → ? \"{value}\""));
    assert!(rows.len() <= 12);
    assert!(rows.iter().all(|row| !row.starts_with('\u{301}')));
}

#[test]
fn one_character_too_large_for_a_row_suppresses_the_card() {
    let value = format!("AB{}", "\u{301}".repeat(64));
    assert!(guessed(&value, 100).is_none());
}

#[test]
fn the_passive_move_quotes_each_component_without_changing_live_offers() {
    use carry_desktop::preview::Ghost;

    let Proposal::Offer(mut plan) = Proposal::from_json(include_bytes!(
        "../../agent/tests/fixtures/p104-two-changes.json"
    ))
    .unwrap() else {
        unreachable!()
    };
    assert_eq!(
        Ghost::Offer.cell(&plan).unwrap().1,
        [
            "Tab accept · Esc dismiss",
            "+ also moves P-104.txt to Vendor review in Finder",
            "like 2 past runs"
        ]
    );
    let mut note = |name: &str, to: &str| {
        plan.changes[1].target = Target::File {
            name: name.into(),
            from: "Intake".into(),
            to: to.into(),
        };
        Ghost::Preview
            .cell(&plan)
            .map(|(_, chip)| chip[1].replace('\u{200c}', "").replace('\u{a0}', " "))
    };
    assert_eq!(
        note("A to", "B").unwrap(),
        r#"+ also moves "A to" to "B" in "Finder""#
    );
    assert_eq!(
        note("A", "to B").unwrap(),
        r#"+ also moves "A" to "to B" in "Finder""#
    );
    assert_ne!(note("A to\u{200c} B", "C"), note("A", "B to\u{200c} C"));
    assert_ne!(note("A\u{a0}to\u{a0}B", "C"), note("A", "B\u{a0}to\u{a0}C"));
    assert!(note("A\"", "B").is_none());
    assert!(note("A", "B\nC").is_none());
}

#[test]
fn wrapping_does_not_spend_a_row_on_a_leading_space() {
    let value = format!("{}? {}", "X".repeat(51), "Y".repeat(55));
    let mut change = draft("Desk", "Note");
    let Target::Text { fields } = &mut change.target else {
        unreachable!()
    };
    fields[0].value = value;
    let rows = items(&vec![change; 3], |s| s.chars().count() <= 55).unwrap();
    assert!(rows.iter().all(|row| !row.trim().is_empty()));
}

#[test]
fn escaped_values_stay_readable_at_a_line_break() {
    assert!(guessed("\nA", 4).is_none());
    let rows = guessed("\nA\u{200b}\nB\\C", 8).unwrap();
    for token in [r#"? "\n"#, r"\u{200b}", r"\\"] {
        assert!(rows.iter().any(|row| row.contains(token)), "{rows:?}");
    }
}

#[test]
fn three_long_edits_use_the_full_row_budget_before_giving_up() {
    let changes = ["Tag0", "Tag1", "Tag2"].map(|tag| {
        let mut change = draft("Desk", tag);
        let Target::Text { fields } = &mut change.target else {
            unreachable!()
        };
        fields[0].value = format!("{}? OK? {}", "X".repeat(47), "Y".repeat(55));
        change
    });
    let rows = items(&changes, |s| s.chars().count() <= 55).unwrap();
    assert!(rows.len() <= 12);
    assert!(rows.iter().all(|row| row.chars().count() <= 55));
    assert_eq!(rows.concat().matches(&"Y".repeat(55)).count(), 3);
}
