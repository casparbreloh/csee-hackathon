use carry_desktop::talk::{HOLD_MS, Key, Press, Speech, TalkKey, Transcript, listen, selection};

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
