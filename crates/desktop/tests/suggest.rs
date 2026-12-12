use carry_agent::{Adapter, Change};
use carry_desktop::preview::{CHANGED, UNREAD, accept, suggest};

const ROUTINE: &str = include_str!("../../agent/tests/fixtures/routine-preview.json");

#[tokio::test]
async fn the_card_shows_every_bound_target_in_order_and_marks_only_the_guess() {
    let card = suggest(async || Ok(ROUTINE.as_bytes().to_vec()), |_| true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        card.items,
        [
            r#"Grid · Orders · row "R2" · Lane → "Review""#,
            r#"Notes · Seat → ? "Lobby""#,
            r#"Files · "R2.pdf" · "Intake" → "Review""#,
        ]
    );
    assert_eq!(card.runs, 1);
}

#[tokio::test]
async fn only_matching_demonstrations_count_and_determine_the_edit() {
    let routine = br#"{
        "examples":[
            {"item":"A","facts":{"Type":"Glass"},"changes":[{"app":"Desk","summary":"Private","target":{"kind":"text","fields":[{"label":"Lane","value":"Check"}]}}]},
            {"item":"B","facts":{"Type":"Wood"},"changes":[{"app":"Desk","summary":"Private","target":{"kind":"text","fields":[{"label":"Lane","value":"Pack"}]}}]},
            {"item":"C","facts":{"Type":"Glass"},"changes":[{"app":"Desk","summary":"Private","target":{"kind":"text","fields":[{"label":"Lane","value":"Check"}]}}]}
        ],
        "current":{"item":"D","session":"demo","complete":true,"focused":"draft","facts":{"Type":"Glass"},
          "slots":[{"item":"D","handle":"draft","app":"Desk","target":{"kind":"text","focus":"Lane",
            "fields":[{"label":"Lane","observed":"","rule":{"fixed":["Pack","Check"]}}]}}]}
    }"#;
    let card = suggest(async || Ok(routine.to_vec()), |_| true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(card.items, [r#"Desk · Lane → "Check""#]);
    assert_eq!(card.runs, 2);
}

#[tokio::test]
async fn incomplete_or_unmatched_input_stops_before_a_second_read() {
    for input in [
        ROUTINE.replace("\"complete\":true", "\"complete\":false"),
        ROUTINE.replacen("Glass", "Wood", 1),
    ] {
        let mut once = Some(input.into_bytes());
        assert!(
            suggest(async || Ok(once.take().unwrap()), |_| true)
                .await
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn a_changed_example_suppresses_even_an_identical_looking_result() {
    let changed = ROUTINE.replace("R1", "R0");
    let mut reads = [ROUTINE, &changed].into_iter();
    assert!(
        suggest(
            async || {
                tokio::task::yield_now().await;
                Ok(reads.next().unwrap().as_bytes().to_vec())
            },
            |_| true
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(reads.next().is_none());
}

#[tokio::test]
async fn a_partial_card_is_never_shown() {
    assert!(
        suggest(
            async || Ok(ROUTINE.as_bytes().to_vec()),
            |line| !line.starts_with('F')
        )
        .await
        .unwrap()
        .is_none()
    );
}

#[tokio::test]
async fn a_precomputed_proposal_is_not_a_routine() {
    let proposal = include_bytes!("../../agent/tests/fixtures/p104-two-changes.json");
    assert!(
        suggest(async || Ok(proposal.to_vec()), |_| true)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_failed_or_truncated_reread_cannot_reuse_the_first_snapshot() {
    for fresh in [Err(std::io::ErrorKind::NotFound.into()), Ok(b"{".to_vec())] {
        let mut reads = [Ok(ROUTINE.as_bytes().to_vec()), fresh].into_iter();
        assert!(
            suggest(async || reads.next().unwrap(), |_| true)
                .await
                .unwrap()
                .is_none()
        );
    }
}

struct Recorder(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

impl Adapter for Recorder {
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        self.0.borrow_mut().push(format!("check {}", change.app));
        Ok(true)
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        self.0.borrow_mut().push(format!("write {}", change.app));
        Ok(true)
    }

    fn holds(&mut self, _: &Change) -> Result<bool, String> {
        Ok(true)
    }
}

async fn offered() -> carry_desktop::preview::Suggestion {
    suggest(async || Ok(ROUTINE.as_bytes().to_vec()), |_| true)
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn tab_rereads_then_writes_every_kind_in_order() {
    let log = std::rc::Rc::default();
    let shown = offered().await;
    let done = accept(
        shown.offer,
        || Ok(ROUTINE.as_bytes().to_vec()),
        |_| Ok(Box::new(Recorder(std::rc::Rc::clone(&log)))),
    )
    .unwrap();
    assert_eq!(
        *log.borrow(),
        [
            "check Grid",
            "check Notes",
            "check Files",
            "write Grid",
            "write Notes",
            "write Files"
        ]
    );
    assert_eq!(done.receipt().title, "All 3 changes verified");
}

#[tokio::test]
async fn a_changed_or_unreadable_snapshot_at_tab_writes_nothing() {
    let changed = ROUTINE.replace("R1", "R0");
    let rereads: [Box<dyn FnOnce() -> std::io::Result<Vec<u8>>>; 3] = [
        Box::new(|| Ok(changed.into_bytes())),
        Box::new(|| Err(std::io::ErrorKind::NotFound.into())),
        Box::new(|| Ok(b"{".to_vec())),
    ];
    for (reread, message) in rereads.into_iter().zip([CHANGED, UNREAD, UNREAD]) {
        let mut built = false;
        let result = accept(offered().await.offer, reread, |_| {
            built = true;
            Err::<Box<dyn Adapter<Error = String>>, _>("unused".to_owned())
        });
        assert_eq!(result.err(), Some(message));
        assert!(!built);
    }
}

#[tokio::test]
async fn the_live_numbers_and_textedit_routines_each_offer_one_named_edit() {
    for (routine, row) in [
        (
            include_str!("../../agent/tests/fixtures/routine-numbers.json"),
            r#"Numbers · Orders · row "O-311" · Status → "Shipped""#,
        ),
        (
            include_str!("../../agent/tests/fixtures/routine-textedit.json"),
            r#"TextEdit · Body → "Friendly reminder: this invoice is overdue. Could you confirm when payment is scheduled?""#,
        ),
    ] {
        let shown = suggest(async || Ok(routine.as_bytes().to_vec()), |_| true)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(shown.items.concat(), row);
        assert_eq!(shown.runs, 1);
    }
}
