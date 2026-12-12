use carry_agent::{
    Change, Target,
    memory::{Rule, When},
    request::Focus,
};
use carry_desktop::{
    draw,
    island::{FORGET_ALL, answer, forgotten, recalls, remembered, remembers},
    talk::files,
};
use std::path::Path;

fn renewal() -> Rule {
    Rule::Cells {
        app: "Numbers".into(),
        table: "Lantern requests".into(),
        when: When {
            column: "Category".into(),
            value: "Renewal".into(),
        },
        column: "Queue".into(),
        value: "Purchasing".into(),
    }
}

#[test]
fn the_island_shows_a_parsed_rule_in_plain_words() {
    assert_eq!(
        remembered(&renewal()),
        [
            "Remember this rule".to_owned(),
            "Category Renewal → Queue Purchasing".to_owned(),
        ]
    );
}

#[test]
fn moving_several_selected_files_answers_with_a_count() {
    let moved = |name: &str| Change {
        app: "Finder".into(),
        summary: format!("Move {name} to Vendor review"),
        target: Target::File {
            name: name.into(),
            from: "Intake".into(),
            to: "Vendor review".into(),
        },
    };
    assert_eq!(
        answer(&[moved("L-601.txt"), moved("L-602.txt")]),
        ["Move 2 files to Vendor review", "Intake · Finder"]
    );
    assert_eq!(
        answer(&[moved("L-601.txt")]),
        ["Move L-601.txt to Vendor review", "Finder"]
    );
}

#[test]
fn asking_what_carry_remembers_lists_rules_to_forget() {
    for asked in [
        "What do you remember?",
        "carry remembers",
        "show memory",
        "forget something",
    ] {
        assert!(recalls(asked), "{asked}");
    }
    for other in [
        "remember: renewals go to Purchasing",
        "set these to Purchasing",
    ] {
        assert!(!recalls(other), "{other}");
    }
    let rules = vec!["Category Renewal → Queue Purchasing".to_owned()];
    let (question, options) = remembers(&rules);
    assert_eq!(question, "Carry remembers · pick one to forget");
    assert_eq!(
        options,
        ["✕ Category Renewal → Queue Purchasing", FORGET_ALL]
    );
    assert_eq!(forgotten(&options[0], &rules), Some(Some(0)));
    assert_eq!(forgotten(FORGET_ALL, &rules), Some(None));
    assert_eq!(forgotten("✕ Category Repair → Queue Hold", &rules), None);
    assert_eq!(
        forgotten("Category Renewal → Queue Purchasing", &rules),
        None
    );
    let never = Rule::Never {
        app: "Numbers".into(),
        table: "Lantern requests".into(),
        when: None,
        column: "Queue".into(),
        value: "Hold".into(),
    };
    assert_eq!(
        remembered(&never),
        ["Never suggest this", "Never Queue Hold"]
    );
    let (question, options) = remembers(&[]);
    assert_eq!(question, "Carry remembers nothing yet");
    assert!(options.is_empty());
}

#[test]
fn selected_finder_files_become_a_file_focus_inside_the_root() {
    let root = Path::new("/Users/fictional/Desk");
    let picked =
        |paths: &[&str]| -> Vec<String> { paths.iter().map(|p| (*p).to_owned()).collect() };
    assert_eq!(
        files(
            root,
            &picked(&[
                "/Users/fictional/Desk/Inbox/Scan-01.pdf",
                "/Users/fictional/Desk/Inbox/Scan-02.pdf",
            ])
        ),
        Some(Focus::Files {
            app: "Finder".into(),
            folder: "Inbox".into(),
            names: vec!["Scan-01.pdf".into(), "Scan-02.pdf".into()],
        })
    );
    assert_eq!(
        files(root, &picked(&["/Users/fictional/Desk/a/b/c.txt"])),
        Some(Focus::Files {
            app: "Finder".into(),
            folder: "a/b".into(),
            names: vec!["c.txt".into()],
        })
    );
    for outside in [
        &["/Users/fictional/Elsewhere/x.txt"][..],
        &[
            "/Users/fictional/Desk/Inbox/a.txt",
            "/Users/fictional/Desk/Filed/b.txt",
        ][..],
        &["/Users/fictional/Desk/Inbox/"][..],
        &["/Users/fictional/Desk/../Desk/Inbox/a.txt"][..],
        &[][..],
    ] {
        assert_eq!(files(root, &picked(outside)), None, "{outside:?}");
    }
}

#[test]
fn drawing_is_hidden_unless_the_default_turns_it_on() {
    assert_eq!(draw::DRAW_KEY, "CarryDraw");
    assert!(!draw::enabled(None));
    assert!(!draw::enabled(Some("0")));
    assert!(!draw::enabled(Some("no")));
    for on in ["1", "true", "YES"] {
        assert!(draw::enabled(Some(on)), "{on}");
    }
}
