use carry_desktop::talk::{
    HOLD_MS, Key, Press, Shortcut, Speech, TalkKey, Transcript, listen, listen_shortcut, selection,
};
use std::{
    task::Poll,
    time::{Duration, Instant},
};

#[test]
fn a_quick_tab_accepts_and_a_held_tab_talks() {
    let mut press = Press::default();
    assert!(press.down(1_000));
    assert!(!press.held(1_000 + HOLD_MS - 1));
    assert_eq!(press.up(1_000 + HOLD_MS - 1), Some(Key::Tap));

    assert!(!press.pressed());
    assert!(press.down(2_000));
    assert!(press.pressed());
    assert!(!press.down(2_030), "auto-repeat is not a second press");
    assert!(!press.held(2_100));
    assert!(
        press.held(2_000 + HOLD_MS),
        "the threshold itself counts as a hold"
    );
    assert!(!press.held(2_400), "a hold starts once");
    assert_eq!(press.up(3_200), Some(Key::Hold));

    assert_eq!(
        press.up(3_300),
        None,
        "a release without a press is ignored"
    );
    assert!(press.down(4_000));
    assert_eq!(
        press.up(4_000 + HOLD_MS + 40),
        Some(Key::Hold),
        "a late release still holds even if nobody polled"
    );
    assert_eq!(HOLD_MS, 250);
}

#[test]
fn the_talk_key_is_a_setting_with_right_option_by_default() {
    assert_eq!(TalkKey::setting(None), TalkKey::RightOption);
    assert_eq!(TalkKey::setting(Some("bogus")), TalkKey::RightOption);
    assert_eq!(
        TalkKey::setting(Some("right-command")),
        TalkKey::RightCommand
    );
    assert_eq!(TalkKey::setting(Some("fn")), TalkKey::Function);
    assert_eq!(TalkKey::RightOption.code(), 61);
    assert_eq!(TalkKey::RightCommand.code(), 54);
    assert_eq!(TalkKey::RightControl.code(), 62);
    for key in TalkKey::ALL {
        assert_eq!(TalkKey::setting(Some(key.name())), key);
    }
}

#[test]
fn a_numbers_selection_names_its_rows_and_column() {
    let grid = [
        ["Request", "Maker", "Category", "Queue"],
        ["L-500", "Moth & Wick", "New vendor", "Vendor review"],
        ["L-501", "Paper Heron", "New vendor", ""],
        ["L-502", "Quill Lane", "Renewal", "Purchasing"],
    ]
    .map(|row| row.map(String::from).to_vec())
    .to_vec();
    assert_eq!(
        selection(&grid, "D3:D4"),
        Some((vec!["L-501".into(), "L-502".into()], Some("Queue".into())))
    );
    assert_eq!(
        selection(&grid, "A2:D3"),
        Some((vec!["L-500".into(), "L-501".into()], None))
    );
    assert_eq!(
        selection(&grid, "C3"),
        Some((vec!["L-501".into()], Some("Category".into())))
    );
    assert_eq!(
        selection(&grid, "D1:D3"),
        Some((vec!["L-500".into(), "L-501".into()], Some("Queue".into()))),
        "the header row is never a row key"
    );
    for bad in ["", "D9:D9", "Z2:Z3", "D1:D1", "x", "D3:B2"] {
        assert_eq!(selection(&grid, bad), None, "{bad:?}");
    }
}

struct Recorded {
    heard: Vec<Option<String>>,
    started: usize,
    cancelled: usize,
}

impl Speech for Recorded {
    type Error = String;

    fn start(&mut self) -> Result<(), String> {
        self.started += 1;
        Ok(())
    }

    fn finish(&mut self) -> Result<Option<String>, String> {
        Ok(self.heard.remove(0))
    }

    fn cancel(&mut self) {
        self.cancelled += 1;
    }
}

#[test]
fn speech_is_heard_only_while_the_key_is_held() {
    let mut speech = Recorded {
        heard: vec![
            Some("  set these to Vendor review ".into()),
            Some("   ".into()),
            None,
        ],
        started: 0,
        cancelled: 0,
    };
    let mut ticks = 0;
    let heard = listen(&mut speech, || {
        ticks += 1;
        ticks < 3
    });
    assert_eq!(
        heard,
        Ok(Transcript::Heard("set these to Vendor review".into()))
    );
    assert_eq!(ticks, 3);
    assert_eq!(listen(&mut speech, || false), Ok(Transcript::Silence));
    assert_eq!(listen(&mut speech, || false), Ok(Transcript::Silence));
    assert_eq!(speech.started, 3);
    assert_eq!(speech.cancelled, 0);
}

#[test]
fn only_an_isolated_release_can_open_chat() {
    let now = Instant::now();
    let mut shortcut = Shortcut::default();
    assert!(!shortcut.down(now, false), "another key or button is held");
    shortcut.up(now);
    assert_eq!(shortcut.poll(now), Poll::Ready(None));

    assert!(shortcut.down(now, true));
    shortcut.interrupt();
    let later = now + Duration::from_secs(1);
    assert_eq!(shortcut.poll(later), Poll::Ready(None));
    assert!(
        !shortcut.down(later, true),
        "a repeat cannot rearm the chord"
    );
    shortcut.up(later);
    assert_eq!(shortcut.poll(later), Poll::Ready(None));

    assert!(shortcut.down(later, true));
    let release = later + Duration::from_millis(HOLD_MS - 1);
    assert_eq!(shortcut.poll(release), Poll::Pending);
    shortcut.up(release);
    assert_eq!(shortcut.poll(release), Poll::Ready(Some(Key::Tap)));
    assert_eq!(shortcut.poll(release), Poll::Ready(None));
}

#[test]
fn typing_before_the_shell_handles_a_tap_supersedes_it() {
    let now = Instant::now();
    let mut shortcut = Shortcut::default();
    shortcut.down(now, true);
    shortcut.up(now);
    shortcut.interrupt();
    assert_eq!(shortcut.poll(now), Poll::Ready(None));
}

#[test]
fn a_chord_during_dictation_cancels_without_transcribing() {
    let mut speech = Recorded {
        heard: vec![Some("a deliberate request".into())],
        started: 0,
        cancelled: 0,
    };
    let now = Instant::now();
    let held = now + Duration::from_millis(HOLD_MS);
    let mut shortcut = Shortcut::default();
    shortcut.down(now, true);
    assert_eq!(shortcut.poll(held), Poll::Ready(Some(Key::Hold)));
    assert_eq!(shortcut.poll(held), Poll::Ready(None));
    let cancelled = listen_shortcut(&mut speech, || {
        shortcut.interrupt();
        shortcut.up(held);
        shortcut
    });
    assert_eq!(cancelled, Ok(None));
    assert_eq!(speech.cancelled, 1);
    assert_eq!(speech.heard.len(), 1);
    assert_eq!(shortcut.poll(held), Poll::Ready(None));

    assert!(shortcut.down(held, true));
    let release = held + Duration::from_secs(1);
    assert_eq!(shortcut.poll(release), Poll::Ready(Some(Key::Hold)));
    let heard = listen_shortcut(&mut speech, || {
        shortcut.up(release);
        shortcut
    });
    assert_eq!(
        heard,
        Ok(Some(Transcript::Heard("a deliberate request".into())))
    );
    assert_eq!(speech.started, 2);
    assert_eq!(speech.cancelled, 1);
}

#[test]
fn delayed_processing_cannot_turn_a_hold_or_two_taps_into_a_single_tap() {
    let now = Instant::now();
    let mut shortcut = Shortcut::default();
    let late = now + Duration::from_millis(HOLD_MS);
    shortcut.down(now, true);
    shortcut.up(late);
    assert_eq!(shortcut.poll(late), Poll::Ready(None));
    for _ in 0..2 {
        shortcut.down(late, true);
        shortcut.up(late);
    }
    assert_eq!(shortcut.poll(late), Poll::Ready(None));
}

#[test]
fn aggregate_option_is_not_a_second_key_when_only_the_right_side_is_down() {
    for (flags, down, allowed) in [
        (0x80040, vec![61, 58], true),
        (0x80040, vec![61], true),
        (0x80060, vec![61, 58], false),
        (0x80020, vec![58], false),
        (0x80040, vec![61, 58, 123], false),
        (0x80040, vec![61, 0], false),
        (0xa0040, vec![61, 56], false),
    ] {
        assert_eq!(
            TalkKey::RightOption.isolated(flags, |code| down.contains(&code)),
            allowed
        );
    }
}

#[test]
fn the_talk_model_is_on_unless_set_to_zero() {
    use carry_desktop::talk::wants_model;
    assert!(wants_model(None));
    assert!(wants_model(Some("1")));
    assert!(!wants_model(Some("0")));
}
