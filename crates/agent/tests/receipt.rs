use carry_agent::{Applied, Change, Outcome, Proposal, receipt};

fn changes() -> Vec<Change> {
    let source = include_str!("fixtures/p104-two-changes.json");
    let scenario: serde_json::Value = serde_json::from_str(source).unwrap();
    match serde_json::from_value(scenario["expected"].clone()).unwrap() {
        Proposal::Offer(plan) => plan.changes,
        _ => panic!("expected an offer"),
    }
}

fn title(applied: [Applied<&str>; 2]) -> (String, bool) {
    let receipt = receipt(&changes(), &applied);
    (receipt.title, receipt.verified)
}

const VERIFIED: Applied<&str> = Applied::Outcome(Outcome::Verified);
const UNVERIFIED: Applied<&str> = Applied::Outcome(Outcome::Unverified);
const CHANGED: Applied<&str> = Applied::Outcome(Outcome::ContextChanged);

#[test]
fn success_is_claimed_only_when_every_change_verified() {
    assert_eq!(
        title([VERIFIED, VERIFIED]),
        ("Both changes verified".into(), true)
    );
    let one = receipt(&changes()[..1], &[VERIFIED]);
    assert_eq!(
        (one.title.as_str(), one.verified),
        ("Verified in Numbers", true)
    );
}

#[test]
fn missing_results_cannot_verify_any_part_of_the_offer() {
    for results in [&[VERIFIED][..], &[]] {
        let report = receipt(&changes(), results);
        assert!(!report.verified);
        assert_eq!(report.title, "Results don't match. Check all changes.");
        assert!(report.lines.is_empty());
    }
}

#[test]
fn extra_results_cannot_be_attributed_to_offered_changes() {
    let report = receipt(&changes()[..1], &[VERIFIED, UNVERIFIED]);
    assert!(!report.verified);
    assert_eq!(report.title, "Results don't match. Check all changes.");
    assert!(report.lines.is_empty());
}

#[test]
fn a_stale_offer_says_nothing_was_done() {
    for applied in [[Applied::Skipped, CHANGED], [CHANGED, Applied::Skipped]] {
        assert_eq!(
            title(applied),
            ("Something changed. Nothing was done.".into(), false)
        );
    }
}

#[test]
fn a_partial_result_names_what_to_check_and_what_held() {
    assert_eq!(
        title([UNVERIFIED, VERIFIED]),
        ("Check Numbers · Finder verified".into(), false)
    );
    assert_eq!(
        title([VERIFIED, Applied::Failed("Finder unavailable")]),
        ("Check Finder · Numbers verified".into(), false)
    );
    assert_eq!(
        title([UNVERIFIED, Applied::Skipped]),
        ("Check Numbers".into(), false)
    );
}

#[test]
fn each_change_gets_a_line_with_its_own_result() {
    let lines = receipt(
        &changes(),
        &[VERIFIED, Applied::Failed("Finder unavailable")],
    )
    .lines;
    assert_eq!(
        lines,
        [
            "✓ Numbers · Set P-104's queue to Vendor review",
            "✗ Finder · Move P-104.txt to Vendor review: Finder unavailable"
        ]
    );
    let lines = receipt(&changes(), &[UNVERIFIED, Applied::Skipped]).lines;
    assert_eq!(
        lines,
        [
            "! Numbers · Set P-104's queue to Vendor review: not confirmed, check it",
            "– Finder · Move P-104.txt to Vendor review: not attempted"
        ]
    );
}
