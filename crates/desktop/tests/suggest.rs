use carry_desktop::preview::suggest;

const ROUTINE: &str = include_str!("../../agent/tests/fixtures/routine-preview.json");

#[tokio::test]
async fn the_card_shows_every_bound_target_in_order_and_marks_only_the_guess() {
    let card = suggest(|| Ok(ROUTINE.as_bytes().to_vec()), |_| true)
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
    let card = suggest(|| Ok(routine.to_vec()), |_| true)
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
            suggest(|| Ok(once.take().unwrap()), |_| true)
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
        suggest(|| Ok(reads.next().unwrap().as_bytes().to_vec()), |_| true)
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
            || Ok(ROUTINE.as_bytes().to_vec()),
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
    assert!(suggest(|| Ok(proposal.to_vec()), |_| true).await.is_err());
}

#[tokio::test]
async fn a_failed_or_truncated_reread_cannot_reuse_the_first_snapshot() {
    for fresh in [Err(std::io::ErrorKind::NotFound.into()), Ok(b"{".to_vec())] {
        let mut reads = [Ok(ROUTINE.as_bytes().to_vec()), fresh].into_iter();
        assert!(
            suggest(|| reads.next().unwrap(), |_| true)
                .await
                .unwrap()
                .is_none()
        );
    }
}
