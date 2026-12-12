use carry_agent::{Decision, Request, Trace};

fn choose(
    id: &str,
    value: &str,
    examples: &[(&str, &str, &str)],
    destinations: &[&str],
) -> Decision {
    let request = |id: &str, queue: &str| Request {
        id: id.into(),
        queue: queue.into(),
    };
    let history: Vec<_> = examples
        .iter()
        .map(|&(id, key, queue)| (key, request(id, queue)))
        .collect();
    let (decision, trace) =
        Trace::route_exact(&request(id, "Inbox"), value, &history, destinations);
    assert!(!trace.model_called());
    assert_eq!(trace.latency_ms(), None);
    decision
}

#[test]
fn the_matching_examples_determine_the_destination_and_count() {
    for queue in ["Red", "Blue"] {
        let mut history = [
            ("A", "CAFÉ", queue),
            ("B", "Café", queue),
            ("C", "Cafe\u{301}", queue),
        ];
        for _ in 0..history.len() {
            let Decision::Offer(offer) = choose("D", "Café", &history, &["Blue", "Red"]) else {
                panic!()
            };
            assert_eq!(offer.request().id, "D");
            assert_eq!(offer.request().queue, "Inbox");
            assert_eq!(offer.destination(), queue);
            assert_eq!(offer.plan().runs, 2);
            assert!(matches!(
                offer.plan().reason.as_str(),
                "B · Café" | "C · Café"
            ));
            history.rotate_left(1);
        }
    }
}

#[test]
fn disagreement_or_an_unknown_outcome_cannot_win_by_majority() {
    for outcome in ["Blue", "Other"] {
        let mut history = [("A", "K", "Red"), ("B", "K", outcome), ("C", "K", "Red")];
        for _ in 0..history.len() {
            assert!(matches!(
                choose("D", "K", &history, &["Red", "Blue"]),
                Decision::Wait
            ));
            history.rotate_left(1);
        }
    }
    let history = [("A", "K", "Red")];
    assert!(matches!(
        choose("D", "K", &history, &["Blue"]),
        Decision::Wait
    ));
    let Decision::Offer(offer) = choose("D", "K", &history, &["Red"]) else {
        panic!()
    };
    assert_eq!(offer.plan().runs, 1);
}

#[test]
fn duplicate_ids_invalid_cells_and_ambiguous_destinations_are_ineligible() {
    let first = ("A", "K", "Red");
    for extra in [
        ("A", "K", "Red"),
        ("Cafe\u{301}", "Other", "Blue"),
        ("B", "K\u{200b}", "Red"),
        (" ", "K", "Red"),
        ("B", "Other", ""),
        ("B", "Other", "inbox"),
    ] {
        assert!(matches!(
            choose("Café", "K", &[first, extra], &["Red"]),
            Decision::Wait
        ));
    }
    for destinations in [
        &["Red", "Red"][..],
        &["Red", "Inbox"],
        &["Red", " "],
        &["Red", "Café", "Cafe\u{301}"],
    ] {
        assert!(matches!(
            choose("D", "K", &[first], destinations),
            Decision::Wait
        ));
    }
}

#[test]
fn matching_is_canonical_but_preserves_case_units_and_punctuation() {
    let history = [("A", "mW", "Red")];
    for key in ["MW", "ｍW", "m W", "m-W", "mW ", "m\u{200b}W"] {
        assert!(matches!(
            choose("D", key, &history, &["Red"]),
            Decision::Wait
        ));
    }
}

#[test]
fn the_current_queue_cannot_be_a_completion_under_another_spelling() {
    let request = |id: &str, queue: &str| Request {
        id: id.into(),
        queue: queue.into(),
    };
    for (current, recorded, destination) in [
        ("Café", "Cafe\u{301}", "Red"),
        ("Intake", "IntaKe", "Red"),
        ("Intake", "Blue", "IntaKe"),
        ("Cafe\u{301}", "Blue", "CAFE\u{301}"),
    ] {
        let history = [
            ("Other", request("A", recorded)),
            ("K", request("B", destination)),
        ];
        let (decision, trace) =
            Trace::route_exact(&request("C", current), "K", &history, &[destination]);
        assert!(
            matches!(decision, Decision::Wait),
            "{current} {recorded} {destination}"
        );
        assert!(!trace.model_called());
    }
}
