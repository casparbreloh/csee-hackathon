use carry_desktop::{
    island::{DONE_MS, Display, Hint, Island, Miss, Pane, Turn},
    marker::{Colour, Rect},
    notch::{
        Below, CHAT, Cutout, EAR, Face, Font, Glyph, Layout, MUTED, Mark, accent, clock, count,
        face, layout, pills,
    },
};

const LAPTOP: Rect = Rect {
    x: 0.,
    y: 0.,
    width: 1512.,
    height: 982.,
};

fn notched() -> Display {
    Display {
        frame: LAPTOP,
        top_inset: 38.,
        menu_bar: 38.,
        notch: Some((662., 850.)),
        scale: 2.,
    }
}

fn flat() -> Display {
    Display {
        frame: Rect {
            x: 0.,
            y: 0.,
            width: 1024.,
            height: 768.,
        },
        top_inset: 0.,
        menu_bar: 24.,
        notch: None,
        scale: 2.,
    }
}

fn measure(words: &str, _font: Font) -> f64 {
    7. * words.chars().count() as f64
}

fn shape(island: &Island, display: &Display) -> (Face, Layout) {
    let face = face(island, 3_000);
    let at = layout(&face, Cutout::of(display), display.frame, measure);
    (face, at)
}

fn centre(at: &Layout) -> f64 {
    at.frame.x + at.frame.width / 2.
}

fn clear_of_the_camera(at: &Layout, cutout: Cutout) {
    let camera = (cutout.left - at.frame.x, cutout.right - at.frame.x);
    assert!(at.left_ear().1 <= camera.0 + 0.001, "{at:?}");
    assert!(at.right_ear().0 >= camera.1 - 0.001, "{at:?}");
}

#[test]
fn watching_is_the_notch_a_little_wider_with_one_dot_in_the_right_ear() {
    let (face, at) = shape(&Island::new(true), &notched());
    assert_eq!(face.left, None);
    assert_eq!(face.right, Some(Mark::Glyph(Glyph::Dot)));
    assert_eq!(face.below, Below::Nothing);
    assert_eq!(at.frame.width, 188. + 2. * EAR);
    assert_eq!((at.frame.y, at.frame.height), (0., 38.));
    assert_eq!(centre(&at), 756.);
}

#[test]
fn paused_shows_a_hollow_ring_instead_of_the_dot() {
    let mut island = Island::new(true);
    island.activate(false);
    let (face, _) = shape(&island, &notched());
    assert_eq!(face.right, Some(Mark::Glyph(Glyph::Ring)));
}

#[test]
fn hovering_opens_both_ears_evenly_around_the_camera() {
    let mut island = Island::new(true);
    island.hover(true);
    let (face, at) = shape(&island, &notched());
    assert_eq!(face.left, Some(Mark::Glyph(Glyph::Cursor)));
    assert_eq!(face.right, Some(Mark::Words("⌥ talk · tap to chat".into())));
    assert!(at.ear > EAR + 100., "{at:?}");
    assert_eq!(at.frame.width, 188. + 2. * at.ear);
    assert_eq!(centre(&at), 756.);
    assert_eq!(at.frame.height, 38.);
    clear_of_the_camera(&at, Cutout::of(&notched()));
}

#[test]
fn hover_without_input_monitoring_only_offers_the_chat() {
    let mut island = Island::new(true);
    island.hear_key(false, "right ⌥");
    island.hover(true);
    assert!(matches!(island.hint(), Hint::Allow(_)));
    let (face, _) = shape(&island, &notched());
    assert_eq!(face.right, Some(Mark::Words("tap to chat".into())));
}

#[test]
fn hover_only_changes_the_idle_notch() {
    let mut island = Island::new(true);
    island.listen();
    island.hover(true);
    assert!(!island.hovering());
    let (face, _) = shape(&island, &notched());
    assert_eq!(face.left, Some(Mark::Glyph(Glyph::Wave)));
}

#[test]
fn a_click_on_the_hovered_notch_opens_the_chat() {
    let mut island = Island::new(true);
    island.hover(true);
    island.enter(carry_desktop::island::Entry::Click);
    assert!(island.chatting() && !island.hovering());
}

#[test]
fn listening_shows_the_wave_the_timer_and_the_transcript_below() {
    let mut island = Island::new(true);
    island.listen();
    island.partial("set these to vendor review");
    let (face, at) = shape(&island, &notched());
    assert_eq!(face.left, Some(Mark::Glyph(Glyph::Wave)));
    assert_eq!(face.right, Some(Mark::Words("0:03".into())));
    assert_eq!(
        face.below,
        Below::Line {
            words: "set these to vendor review".into(),
            live: true
        }
    );
    assert!(at.frame.height > 38. && at.below > 0.);
}

#[test]
fn the_timer_counts_minutes_and_seconds() {
    assert_eq!(clock(0), "0:00");
    assert_eq!(clock(3_400), "0:03");
    assert_eq!(clock(75_000), "1:15");
}

#[test]
fn thinking_stays_in_the_ears() {
    let mut island = Island::new(true);
    island.heard("set these to Vendor review");
    let (face, at) = shape(&island, &notched());
    assert_eq!(face.left, Some(Mark::Glyph(Glyph::Cursor)));
    assert_eq!(face.right, Some(Mark::Glyph(Glyph::Dots)));
    assert_eq!(at.frame.height, 38.);
}

#[test]
fn an_answer_drops_about_a_hundred_points_with_a_tab_pill() {
    let mut island = Island::new(true);
    island.answer(vec![
        "Set 3 rows to Vendor review".into(),
        "Queue · Numbers".into(),
    ]);
    let (face, at) = shape(&island, &notched());
    assert_eq!(
        face.below,
        Below::Answer {
            title: "Set 3 rows to Vendor review".into(),
            detail: Some("Queue · Numbers".into()),
            tab: true,
            settings: None,
        }
    );
    assert!((90. ..=110.).contains(&at.frame.height), "{at:?}");
    assert!(at.frame.width >= 188. + 2. * EAR);
    assert_eq!(at.frame.y, 0.);
}

#[test]
fn a_miss_uses_the_answer_layout_with_secondary_text_and_no_tab() {
    let mut island = Island::new(true);
    island.miss(Miss::Silence, 0);
    let (face, _) = shape(&island, &notched());
    assert_eq!(
        face.below,
        Below::Answer {
            title: "I didn’t hear anything".into(),
            detail: Some("check Microphone, Speech Recognition and Dictation language".into()),
            tab: false,
            settings: Some(Pane::Microphone),
        }
    );
}

#[test]
fn a_reply_has_no_tab_pill() {
    let mut island = Island::new(true);
    island.reply("Yes, I hear you.", 0);
    let (face, _) = shape(&island, &notched());
    assert!(matches!(face.below, Below::Answer { tab: false, .. }));
}

#[test]
fn a_question_drops_down_with_numbered_choices_and_a_skip_pill() {
    let mut island = Island::new(true);
    island.ask("Which queue?", vec!["IT review".into(), "Approval".into()]);
    let (face, at) = shape(&island, &notched());
    let Below::Question { options, .. } = &face.below else {
        panic!("{face:?}");
    };
    let placed = pills(options, at.frame.width, &measure);
    assert_eq!(placed.len(), 3);
    assert!(
        placed
            .windows(2)
            .all(|pair| pair[0].x + pair[0].width <= pair[1].x)
    );
    let last = placed.last().unwrap();
    assert!(at.below >= last.y + last.height);
}

#[test]
fn many_choices_wrap_to_more_rows_inside_the_shape() {
    let options = (1..=9)
        .map(|n| format!("Column number {n}"))
        .collect::<Vec<_>>();
    let placed = pills(&options, 520., &measure);
    assert!(placed.iter().any(|pill| pill.y > 0.));
    assert!(
        placed
            .iter()
            .all(|pill| pill.x + pill.width <= 520. - 16. + 0.001)
    );
}

#[test]
fn done_shows_a_check_and_a_short_count_then_returns_to_watching() {
    let mut island = Island::new(true);
    island.settled("All 3 changes verified", true, 10_000);
    let (face, at) = shape(&island, &notched());
    assert_eq!(face.left, Some(Mark::Words("3 changes".into())));
    assert_eq!(face.right, Some(Mark::Glyph(Glyph::Check)));
    assert_eq!(at.frame.height, 38.);
    const { assert!(DONE_MS <= 1_200) };
    assert!(!island.tick(10_000 + DONE_MS - 1));
    assert!(island.tick(10_000 + DONE_MS));
    let (face, _) = shape(&island, &notched());
    assert_eq!(face.right, Some(Mark::Glyph(Glyph::Dot)));
}

#[test]
fn a_short_count_comes_from_the_first_number_in_the_line() {
    assert_eq!(count("Set 3 rows to Vendor review"), Some("3 rows".into()));
    assert_eq!(count("All 12 changes verified."), Some("12 changes".into()));
    assert_eq!(count("Verified in Numbers"), None);
}

#[test]
fn an_unverified_done_shows_a_cross() {
    let mut island = Island::new(true);
    island.settled("Couldn't verify", false, 0);
    let (face, _) = shape(&island, &notched());
    assert_eq!(face.right, Some(Mark::Glyph(Glyph::Cross)));
}

#[test]
fn a_background_job_shows_vm_and_its_progress() {
    let mut island = Island::new(true);
    island.background(Some((4, 12)));
    let (face, at) = shape(&island, &notched());
    assert_eq!(face.left, Some(Mark::Words("VM".into())));
    assert_eq!(
        face.right,
        Some(Mark::Both(Glyph::Progress(4. / 12.), "4/12".into()))
    );
    clear_of_the_camera(&at, Cutout::of(&notched()));
    island.background(None);
    assert_eq!(
        shape(&island, &notched()).0.right,
        Some(Mark::Glyph(Glyph::Dot))
    );
}

#[test]
fn the_chat_opens_to_a_fixed_panel_below_the_notch() {
    let mut island = Island::new(true);
    island.heard("set these to Vendor review");
    island.reply("Done soon.", 0);
    island.open();
    let (face, at) = shape(&island, &notched());
    let Below::Chat { turns, .. } = &face.below else {
        panic!("{face:?}");
    };
    assert_eq!(turns.len(), 2);
    assert_eq!((at.frame.width, at.frame.height), CHAT);
    assert_eq!(centre(&at), 756.);
}

#[test]
fn no_state_draws_over_the_camera() {
    let display = notched();
    let cutout = Cutout::of(&display);
    let build = |change: &dyn Fn(&mut Island)| {
        let mut island = Island::new(true);
        change(&mut island);
        island
    };
    let states = [
        build(&|_| {}),
        build(&|i| i.hover(true)),
        build(&|i| i.listen()),
        build(&|i| i.heard("set these to Hold")),
        build(&|i| i.answer(vec!["Set 2 rows to Hold".into(), "Queue · Numbers".into()])),
        build(&|i| {
            i.ask(
                "Which column gets Hold?",
                vec!["Queue".into(), "Category".into()],
            )
        }),
        build(&|i| i.settled("All 2 changes verified", true, 0)),
        build(&|i| i.background(Some((1, 3)))),
        build(&|i| i.open()),
    ];
    for island in &states {
        let (_, at) = shape(island, &display);
        clear_of_the_camera(&at, cutout);
        assert_eq!(at.top, 38.);
        assert!(at.frame.width >= 188. + 2. * EAR, "{at:?}");
    }
}

#[test]
fn without_a_notch_the_shape_hangs_from_the_top_centre_at_menu_bar_height() {
    let (_, at) = shape(&Island::new(true), &flat());
    assert_eq!((at.frame.y, at.frame.height), (0., 24.));
    assert_eq!(centre(&at), 512.);
    assert!(at.joined());
    assert_eq!(at.frame.width, 2. * EAR);
}

#[test]
fn without_a_notch_the_ears_join_into_one_row() {
    let mut island = Island::new(true);
    island.hover(true);
    let (_, at) = shape(&island, &flat());
    assert!(at.joined());
    assert_eq!(at.frame.width, 34. + 7. * 20. + 20.);
    assert_eq!(centre(&at), 512.);
}

#[test]
fn an_off_centre_notch_still_centres_the_shape_on_it() {
    let display = Display {
        notch: Some((700., 900.)),
        ..notched()
    };
    let (_, at) = shape(&Island::new(true), &display);
    assert_eq!(centre(&at), 800.);
    assert_eq!(at.frame.width, 200. + 2. * EAR);
}

#[test]
fn a_wide_shape_stays_on_screen() {
    let display = Display {
        frame: Rect {
            x: 0.,
            y: 0.,
            width: 400.,
            height: 300.,
        },
        ..flat()
    };
    let mut island = Island::new(true);
    island.open();
    let (_, at) = shape(&island, &display);
    assert_eq!((at.frame.x, at.frame.width), (0., 400.));
}

#[test]
fn a_screen_to_the_right_moves_the_shape_with_it() {
    let display = Display {
        frame: Rect {
            x: 1512.,
            y: 0.,
            width: 1920.,
            height: 1080.,
        },
        ..flat()
    };
    let (_, at) = shape(&Island::new(true), &display);
    assert_eq!(centre(&at), 1512. + 960.);
}

#[test]
fn ink_falls_back_to_grey_so_the_accent_stays_visible_on_black() {
    assert_eq!(accent(Colour::Ink), MUTED);
    assert_eq!(accent(Colour::Slate), 0x8a90a6);
}

#[test]
fn a_long_remembered_rule_takes_its_own_row_and_stays_inside() {
    let options = vec![
        "✕ Never suggest moving files out of Intake on Fridays for this vendor".to_owned(),
        "Forget all".to_owned(),
    ];
    let placed = pills(&options, 520., &measure);
    assert_eq!(placed[0].width, 520. - 32.);
    assert!(placed[1].y > placed[0].y);
    assert!(
        placed
            .iter()
            .all(|pill| pill.x + pill.width <= 520. - 16. + 0.001)
    );
}

#[test]
fn the_idle_shape_snaps_outward_to_pixels_and_stays_symmetric() {
    let display = Display {
        frame: Rect {
            x: 0.,
            y: 0.,
            width: 1728.,
            height: 1117.,
        },
        top_inset: 32.2,
        menu_bar: 33.,
        notch: Some((771.3, 956.7)),
        scale: 2.,
    };
    let cutout = Cutout::of(&display);
    assert_eq!(
        (cutout.left, cutout.right, cutout.height),
        (771., 957., 32.5)
    );
    let (_, at) = shape(&Island::new(true), &display);
    let left = cutout.left - at.frame.x;
    let right = at.frame.x + at.frame.width - cutout.right;
    assert_eq!(left, right);
    assert_eq!(left, EAR);
    assert_eq!((at.frame.y, at.frame.height), (0., cutout.height));
    for edge in [at.frame.x, at.frame.x + at.frame.width, at.frame.height] {
        assert_eq!((edge * 2.).fract(), 0., "{at:?}");
    }
    let mut island = Island::new(true);
    island.hover(true);
    let (_, at) = shape(&island, &display);
    assert_eq!(
        cutout.left - at.frame.x,
        at.frame.x + at.frame.width - cutout.right
    );
    assert_eq!(at.ear.fract(), 0.);
}

fn chat_turns(island: &Island) -> Vec<Turn> {
    let Below::Chat { turns, .. } = face(island, 0).below else {
        panic!("the chat closed");
    };
    turns
}

#[test]
fn a_message_sent_in_the_open_chat_stays_in_the_chat_until_the_answer() {
    let mut island = Island::new(true);
    island.open();
    assert_eq!(
        island.send("set these to Hold").as_deref(),
        Some("set these to Hold")
    );
    assert!(island.chatting());
    assert_eq!(
        chat_turns(&island),
        [Turn::You("set these to Hold".into()), Turn::Pending]
    );
    island.answer(vec!["Set 2 rows to Hold".into(), "Queue · Numbers".into()]);
    assert!(island.chatting());
    assert_eq!(
        chat_turns(&island).last(),
        Some(&Turn::Answer(vec![
            "Set 2 rows to Hold".into(),
            "Queue · Numbers".into()
        ]))
    );
    island.settled("All 2 changes verified", true, 0);
    assert!(island.chatting());
    assert!(!island.tick(60_000));
    assert_eq!(chat_turns(&island).last().map(Turn::word), Some("done"));
}

#[test]
fn a_question_in_the_chat_takes_a_typed_number_or_name() {
    let mut island = Island::new(true);
    island.open();
    island.send("set these to Hold");
    island.ask(
        "Which column gets Hold?",
        vec!["Queue".into(), "Category".into()],
    );
    assert!(island.chatting());
    assert_eq!(island.pick("2"), Some(1));
    assert_eq!(island.pick(" queue "), Some(0));
    assert_eq!(island.pick("3"), None);
    assert_eq!(island.pick("paint it blue"), None);
}

#[test]
fn the_operator_keeps_the_step_and_progress_clear_of_the_camera() {
    let mut island = Island::new(true);
    island.working(0, "Starting");
    let start = face(&island, 0);
    assert_eq!(start.left, Some(Mark::Words("VM".into())));
    assert_eq!(
        start.right,
        Some(Mark::Both(Glyph::Progress(0.), "…".into()))
    );
    island.background(Some((4, 12)));
    island.working(4, "Press Save");
    let (face, at) = shape(&island, &notched());
    assert_eq!(face.left, Some(Mark::Words("Step 4".into())));
    assert_eq!(
        face.right,
        Some(Mark::Both(Glyph::Progress(4. / 12.), "4/12".into()))
    );
    assert_eq!(
        face.below,
        Below::Question {
            question: "Press Save".into(),
            options: vec!["Stop".into()]
        }
    );
    clear_of_the_camera(&at, Cutout::of(&notched()));
}

#[test]
fn a_gate_replaces_job_progress_with_the_question_and_approve_and_stop() {
    let mut island = Island::new(true);
    island.background(Some((4, 0)));
    island.working(4, "Press Send");
    island.waiting("Send?");
    let (face, at) = shape(&island, &notched());
    assert_eq!(
        face.below,
        Below::Question {
            question: "Waiting for you: Send?".into(),
            options: vec!["Approve".into(), "Stop".into()]
        }
    );
    clear_of_the_camera(&at, Cutout::of(&notched()));
}
