use carry_agent::{Cell, Change, Field, Target};
use carry_desktop::{
    island::{ChatFocus, DONE_MS, Island, Miss, SAID_MS, View, answer},
    shell::{Shell, Wake, Wakes},
};
use std::time::{Duration, Instant};

#[test]
fn compact_keeps_the_activation_state() {
    let mut island = Island::new(true);
    assert_eq!(island.view(), &View::Compact);
    assert!(island.active());
    island.activate(false);
    assert!(!island.active());
}

#[test]
fn a_tap_opens_the_chat_and_a_second_tap_closes_it() {
    let mut island = Island::new(true);
    assert!(!island.expanded());
    island.tap();
    assert!(island.chatting() && island.expanded());
    island.tap();
    assert!(!island.chatting() && !island.expanded());
    assert_eq!(island.view(), &View::Compact);
}

#[test]
fn changing_apps_closes_even_a_still_key_panel_and_restores_the_draft_once() {
    let mut focus = ChatFocus::default();
    assert_eq!(focus.open(Some(10)), "");
    assert!(focus.left(Some(20), true, false, || "  Check July 表 ".into()));
    assert_eq!(focus.open(Some(20)), "  Check July 表 ");
    assert_eq!(focus.open(Some(20)), "");
}

#[test]
fn leaving_the_panel_in_the_same_app_closes_the_chat() {
    for (key, outside) in [(false, false), (true, true)] {
        let mut focus = ChatFocus::default();
        focus.open(Some(10));
        assert!(focus.left(Some(10), key, outside, String::new));
    }
}

#[test]
fn editing_inside_the_chat_never_reads_or_resets_the_draft() {
    let mut focus = ChatFocus::default();
    focus.open(Some(10));
    for app in [Some(10), None, Some(10)] {
        assert!(!focus.left(app, true, false, || panic!("still editing")));
    }
}

#[test]
fn opening_during_an_app_transition_tracks_the_first_known_owner() {
    let mut focus = ChatFocus::default();
    focus.open(None);
    assert!(!focus.left(Some(10), true, false, String::new));
    assert!(focus.left(Some(20), true, false, String::new));
}

#[test]
fn sending_chat_text_thinks_and_hands_the_text_back_once() {
    let mut island = Island::new(true);
    island.tap();
    assert_eq!(island.send("   "), None);
    assert!(island.chatting());
    assert_eq!(
        island.send("  set these to Vendor review "),
        Some("set these to Vendor review".to_owned())
    );
    assert!(island.chatting(), "the chat stays open while Carry thinks");
    assert_eq!(
        island.view(),
        &View::Thinking {
            asked: "set these to Vendor review".into()
        }
    );
}

#[test]
fn listening_shows_the_partial_transcript_then_thinks() {
    let mut island = Island::new(true);
    island.tap();
    island.listen();
    assert!(!island.chatting());
    island.partial("set these");
    assert_eq!(
        island.view(),
        &View::Listening {
            partial: "set these".into()
        }
    );
    island.heard("set these to Vendor review");
    assert!(matches!(island.view(), View::Thinking { .. }));
}

#[test]
fn an_answer_then_a_verified_tab_shows_done_then_collapses() {
    let mut island = Island::new(true);
    island.heard("set these to Vendor review");
    island.answer(vec!["Set 3 rows to Vendor review".into()]);
    assert!(matches!(island.view(), View::Answer { .. }));
    island.settled("Set 3 rows to Vendor review", true, 1_000);
    assert_eq!(
        island.view(),
        &View::Done {
            line: "Set 3 rows to Vendor review".into(),
            verified: true
        }
    );
    assert!(!island.tick(1_000 + DONE_MS - 1));
    assert!(island.tick(1_000 + DONE_MS));
    assert_eq!(island.view(), &View::Compact);
}

#[test]
fn a_question_takes_a_choice_by_number_and_continues_thinking() {
    let mut island = Island::new(true);
    island.heard("set these to Hold");
    island.ask(
        "Which column gets Hold?",
        vec!["Supplier".into(), "Category".into(), "Queue".into()],
    );
    assert!(matches!(island.view(), View::Question { .. }));
    assert_eq!(island.key('7'), None);
    assert_eq!(island.key('x'), None);
    assert!(matches!(island.view(), View::Question { .. }));
    assert_eq!(island.key('3'), Some("Queue".to_owned()));
    assert_eq!(
        island.view(),
        &View::Thinking {
            asked: "Queue".into()
        }
    );
    island.answer(vec!["Set 3 rows to Hold".into()]);
    assert!(matches!(island.view(), View::Answer { .. }));
}

#[test]
fn a_question_takes_a_choice_by_click() {
    let mut island = Island::new(true);
    island.ask("Which column?", vec!["Category".into(), "Queue".into()]);
    assert_eq!(island.choose(5), None);
    assert_eq!(island.choose(0), Some("Category".to_owned()));
}

#[test]
fn a_choice_outside_a_question_does_nothing() {
    let mut island = Island::new(true);
    island.answer(vec!["Set 3 rows to Hold".into()]);
    assert_eq!(island.key('1'), None);
    assert_eq!(island.choose(0), None);
    assert!(matches!(island.view(), View::Answer { .. }));
}

#[test]
fn a_question_keeps_at_most_nine_choices() {
    let mut island = Island::new(true);
    island.ask("Which?", (1..=12).map(|n| format!("C{n}")).collect());
    let View::Question { options, .. } = island.view() else {
        panic!("no question");
    };
    assert_eq!(options.len(), 9);
}

#[test]
fn unclear_says_so_briefly_then_collapses() {
    let mut island = Island::new(true);
    island.heard("hmm");
    island.miss(Miss::Unknown("hmm".into()), 500);
    assert_eq!(island.view(), &View::Missed(Miss::Unknown("hmm".into())));
    assert!(!island.tick(500 + SAID_MS - 1));
    assert!(island.tick(500 + SAID_MS));
    assert_eq!(island.view(), &View::Compact);
}

#[test]
fn esc_collapses_any_state_and_closes_the_chat() {
    let mut island = Island::new(true);
    island.tap();
    island.ask("Which column?", vec!["Queue".into()]);
    island.escape();
    assert_eq!(island.view(), &View::Compact);
    assert!(!island.chatting());
}

#[test]
fn a_dismissed_answer_collapses_without_a_receipt() {
    let mut island = Island::new(true);
    island.answer(vec!["Set 3 rows to Vendor review".into()]);
    island.dismissed();
    assert_eq!(island.view(), &View::Compact);
}

#[test]
fn ticks_leave_lasting_states_alone() {
    let mut island = Island::new(true);
    island.answer(vec!["Set 3 rows to Vendor review".into()]);
    assert!(!island.tick(u64::MAX));
    island.ask("Which column?", vec!["Queue".into()]);
    assert!(!island.tick(u64::MAX));
}

#[test]
fn inactive_carry_offers_nothing_but_the_island_still_opens() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    let mut wakes = Wakes::new(Duration::from_millis(800));
    shell.pause();
    wakes.wake(Wake::Trigger);
    assert!(!shell.active(now));
    assert_eq!(wakes.due(&shell, now), None);
    assert!(shell.may_ask());
    shell.offering(true);
    assert!(!shell.may_ask());
    shell.offering(false);
    let mut island = Island::new(shell.active(now));
    island.tap();
    assert!(island.chatting());
    assert!(!island.active());
    assert_eq!(
        island.send("set these to Vendor review"),
        Some("set these to Vendor review".to_owned())
    );
}

#[test]
fn toggling_carry_active_flips_between_watching_and_paused() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    assert!(shell.active(now));
    assert!(!shell.toggle(now));
    assert!(!shell.active(now));
    assert!(shell.toggle(now));
    assert!(shell.active(now) && shell.may_offer(now));
}

#[test]
fn an_hour_pause_reads_as_inactive_and_the_toggle_ends_it() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.pause_for(now, Duration::from_secs(3600));
    assert!(!shell.active(now));
    assert!(shell.toggle(now));
    assert!(shell.active(now));
}

fn cells(row: &str, column: &str, value: &str) -> Change {
    Change {
        app: "Numbers".into(),
        summary: format!("Set {column}"),
        target: Target::Cells {
            table: "Requests".into(),
            row: row.into(),
            values: vec![Cell {
                column: column.into(),
                value: value.into(),
                before: Some(String::new()),
                guessed: false,
            }],
        },
    }
}

#[test]
fn an_answer_for_several_rows_counts_them() {
    let changes = ["R-1", "R-2", "R-3"].map(|row| cells(row, "Queue", "Vendor review"));
    assert_eq!(
        answer(&changes),
        vec![
            "Set 3 rows to Vendor review".to_owned(),
            "Queue · Numbers".to_owned()
        ]
    );
}

#[test]
fn an_answer_for_one_row_names_it() {
    assert_eq!(
        answer(&[cells("R-1", "Queue", "Hold")]),
        vec!["Set R-1's Queue to Hold".to_owned(), "Numbers".to_owned()]
    );
}

#[test]
fn an_answer_for_a_field_names_the_field() {
    let change = Change {
        app: "TextEdit".into(),
        summary: "Fill Subject".into(),
        target: Target::Text {
            fields: vec![Field {
                label: "Subject".into(),
                value: "Invoice follow-up".into(),
                before: None,
                guessed: false,
            }],
        },
    };
    assert_eq!(
        answer(&[change]),
        vec![
            "Fill Subject with Invoice follow-up".to_owned(),
            "TextEdit".to_owned()
        ]
    );
}

#[test]
fn an_answer_for_a_file_names_the_destination() {
    let change = Change {
        app: "Finder".into(),
        summary: "Move".into(),
        target: Target::File {
            name: "R-1.txt".into(),
            from: "Intake".into(),
            to: "Vendor review".into(),
        },
    };
    assert_eq!(
        answer(&[change]),
        vec![
            "Move R-1.txt to Vendor review".to_owned(),
            "Finder".to_owned()
        ]
    );
}

#[test]
fn question_shortcuts_only_take_one_plain_key_for_a_visible_choice_in_the_original_app() {
    use carry_desktop::island::QuestionKeys;
    let key = |n| Some(char::from(n));
    for (app, pressed, plain, expected) in [
        (Some(7), key(b'2'), true, key(b'2')),
        (Some(7), key(27), true, key(27)),
        (Some(7), key(b'3'), true, None),
        (Some(7), key(b'0'), true, None),
        (Some(8), key(b'1'), true, None),
        (None, key(b'1'), true, None),
        (Some(7), key(b'2'), false, None),
        (Some(7), None, true, None),
    ] {
        let mut shortcuts = QuestionKeys::new(Some(7), 2);
        assert_eq!(shortcuts.press(app, pressed, plain), expected);
        assert_eq!(shortcuts.press(Some(7), key(b'1'), true), None);
    }
    let mut unknown = QuestionKeys::new(None, 2);
    assert_eq!(unknown.press(None, key(b'1'), true), None);
}

#[test]
fn a_click_on_the_open_notch_closes_every_expanded_state() {
    let open = |change: &dyn Fn(&mut Island)| {
        let mut island = Island::new(true);
        change(&mut island);
        island
    };
    let states = [
        open(&|i| i.open()),
        open(&|i| i.answer(vec!["Set 2 rows to Hold".into()])),
        open(&|i| i.reply("Yes, I hear you.", 0)),
        open(&|i| i.miss(Miss::Unknown("paint it blue".into()), 0)),
        open(&|i| i.settled("All 2 changes verified", true, 0)),
    ];
    for mut island in states {
        island.toggle();
        assert_eq!(*island.view(), View::Compact);
        assert!(!island.chatting());
    }
    let mut island = Island::new(true);
    assert!(!island.toggle());
    assert!(island.chatting());
    assert!(island.toggle());
    assert!(!island.expanded());
}

#[test]
fn a_click_while_listening_or_thinking_changes_nothing() {
    let mut island = Island::new(true);
    island.listen();
    island.toggle();
    assert!(matches!(island.view(), View::Listening { .. }));
    island.heard("set these to Hold");
    island.toggle();
    assert!(matches!(island.view(), View::Thinking { .. }));
}

#[test]
fn a_click_beside_the_job_pills_leaves_the_job_on_screen() {
    let mut island = Island::new(true);
    island.working(4, "Press Save");
    assert!(!island.toggle());
    assert!(matches!(island.view(), View::Working { .. }));
    island.waiting("Send?");
    assert!(!island.toggle());
    assert!(matches!(island.view(), View::Waiting { .. }));
}
