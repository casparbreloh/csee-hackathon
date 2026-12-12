use carry_agent::{Change, Field, Proposal, Target};
use carry_desktop::{
    marker::{CURSOR, Rect, Spot, place},
    preview::{Workflow, items, workflow},
};

fn handoff() -> Vec<Change> {
    let Proposal::Offer(plan) = Proposal::from_json(include_bytes!(
        "../../agent/tests/fixtures/p104-two-changes.json"
    ))
    .unwrap() else {
        unreachable!()
    };
    plan.changes
}

fn display(width: f64, height: f64) -> Rect {
    Rect {
        x: -1100.,
        y: 58.,
        width,
        height,
    }
}

fn card(changes: &[Change], screen: Rect) -> Option<Workflow> {
    workflow(changes, screen, 58., |s| {
        (s.chars().count() as f64 * 8., 17.)
    })
}

#[test]
fn a_workflow_shows_every_edit_and_file_move_with_one_key_after_the_destination() {
    let mut changes = handoff();
    let mut second = changes[1].clone();
    let Target::File { name, .. } = &mut second.target else {
        unreachable!()
    };
    *name = "P-104 (copy).txt".into();
    changes.push(second);
    let screen = display(860., 550.);
    let shown = card(&changes, screen).unwrap();
    let frame = shown.frame;
    assert!(frame.y > screen.y && frame.y + frame.height < screen.y + screen.height);
    assert!((frame.x + frame.width / 2. - (screen.x + screen.width / 2.)).abs() <= 1.);
    let mut lines = String::new();
    let mut bottom = frame.y;
    for (row, line) in &shown.rows {
        assert!(row.x >= frame.x && row.x + row.width <= frame.x + frame.width);
        assert!(row.y >= bottom && row.y + row.height <= frame.y + frame.height);
        bottom = row.y + row.height;
        lines.push_str(line);
    }
    assert_eq!(lines, items(&changes, |_| true).unwrap().concat());
    assert!(lines.ends_with(r#"Finder · "P-104 (copy).txt" · "Intake" → "Vendor review""#));
    let last = shown.rows.last().unwrap().0;
    let marker = place(Spot::Field, last, &[screen]).unwrap();
    let pill = marker.pill(screen, 58., CURSOR);
    assert!(marker.tip().0 > last.x + last.width);
    assert!(pill.x + pill.width <= frame.x + frame.width);
    assert!(pill.y + pill.height <= frame.y + frame.height);
}

#[test]
fn a_multi_file_request_lists_every_move_but_never_an_overlapping_destination() {
    let first = handoff().pop().unwrap();
    let mut second = first.clone();
    let Target::File { name, .. } = &mut second.target else {
        unreachable!()
    };
    *name = "P-105.txt".into();
    let screen = display(860., 550.);
    let shown = card(&[first.clone(), second], screen).unwrap();
    assert_eq!(shown.rows.len(), 2);
    assert!(shown.rows[0].1.contains("P-104.txt"));
    assert!(shown.rows[1].1.contains("P-105.txt"));
    let mut overlap = first.clone();
    let Target::File { from, .. } = &mut overlap.target else {
        unreachable!()
    };
    *from = "Other folder".into();
    assert!(card(&[first, overlap], screen).is_none());
}

#[test]
fn each_short_action_fits_on_one_measured_line() {
    let changes = handoff();
    let shown = card(&changes, display(860., 550.)).unwrap();
    assert_eq!(shown.rows.len(), 2);
    assert!(shown.rows[0].1.ends_with(r#"Queue → "Vendor review""#));
    assert!(shown.rows[1].1.starts_with("Finder ·"));
}

#[test]
fn a_clipped_or_unmeasurable_handoff_cannot_be_offered() {
    let changes = handoff();
    assert!(card(&changes, display(860., 50.)).is_none());
    assert!(card(&changes, display(120., 600.)).is_none());
    let screen = display(860., 550.);
    assert!(workflow(&changes, screen, 58., |_| (f64::NAN, 17.)).is_none());
    assert!(workflow(&changes, screen, 58., |_| (90., 60.)).is_none());
    let mut huge = changes;
    let Target::File { to, .. } = &mut huge[1].target else {
        unreachable!()
    };
    *to = "Long folder name ".repeat(80);
    assert!(card(&huge, screen).is_none());
}

#[test]
fn ambiguous_or_unrelated_actions_never_get_a_workflow_card() {
    let screen = display(860., 550.);
    let mut changes = handoff();
    assert!(card(&changes[..1], screen).is_none());
    assert!(card(&changes[1..], screen).is_none());
    changes.push(draft("Mail", "Reply"));
    assert!(card(&changes, screen).is_none());
    changes[2] = changes[1].clone();
    assert!(card(&changes, screen).is_none());
    changes.pop();
    let Target::Cells { values, .. } = &mut changes[0].target else {
        unreachable!()
    };
    values.push(values[0].clone());
    assert!(card(&changes, screen).is_none());
}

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
fn one_known_cell_is_ghosted_and_a_linked_file_move_rides_along() {
    use carry_desktop::preview::ghost_cell;

    let Proposal::Offer(mut plan) = Proposal::from_json(include_bytes!(
        "../../agent/tests/fixtures/p104-two-changes.json"
    ))
    .unwrap() else {
        unreachable!()
    };
    assert_eq!(ghost_cell(&plan).unwrap().value, "Vendor review");
    let mut edit = |change: &dyn Fn(&mut carry_agent::Cell)| {
        let Target::Cells { values, .. } = &mut plan.changes[0].target else {
            unreachable!()
        };
        change(&mut values[0]);
        ghost_cell(&plan).is_some()
    };
    assert!(!edit(&|cell| cell.guessed = true));
    assert!(!edit(&|cell| {
        cell.guessed = false;
        cell.value = " ".into();
    }));
    assert!(edit(&|cell| cell.value = "Vendor review".into()));
    plan.changes[1] = draft("Mail", "Subject");
    assert!(ghost_cell(&plan).is_none());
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
