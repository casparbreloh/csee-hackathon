use carry_desktop::shell::{Recent, Shell, Status, Trigger, Wake, Wakes, ago, progress};
use carry_observation::live_source::{ProgressState, ProgressStep, WorkflowProgress};
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);

fn receipt(title: &str, at: Instant) -> Recent {
    Recent {
        title: title.into(),
        summary: "Numbers · Set R-7's queue to Review".into(),
        lines: vec!["✓ Numbers · Set R-7's queue to Review".into()],
        verified: true,
        at,
    }
}

#[test]
fn a_permitted_shell_starts_watching() {
    let now = Instant::now();
    let shell = Shell::new(true);
    assert_eq!(shell.status(now), Status::Watching);
    assert!(shell.may_offer(now));
}

#[test]
fn an_offer_blocks_a_second_offer_until_it_ends() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.offering(true);
    assert_eq!(shell.status(now), Status::Offering);
    assert!(!shell.may_offer(now));
    shell.offering(false);
    assert_eq!(shell.status(now), Status::Watching);
    assert!(shell.may_offer(now));
}

#[test]
fn pausing_blocks_offers_until_resumed() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.pause();
    let later = now + 24 * 60 * MINUTE;
    assert_eq!(shell.status(later), Status::Paused);
    assert!(!shell.may_offer(later));
    assert_eq!(shell.headline(later), "Paused");
    assert!(shell.resume());
    assert!(!shell.resume());
    assert!(shell.may_offer(later));
}

#[test]
fn pausing_for_an_hour_lapses_on_the_injected_clock() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.pause_for(now, 60 * MINUTE);
    assert_eq!(shell.headline(now), "Paused · resumes in 60 min");
    let almost = now + 59 * MINUTE + Duration::from_secs(1);
    assert!(!shell.tick(almost));
    assert_eq!(shell.status(almost), Status::Paused);
    assert_eq!(shell.headline(almost), "Paused · resumes in 1 min");
    let due = now + 60 * MINUTE;
    assert!(shell.tick(due));
    assert!(!shell.tick(due));
    assert_eq!(shell.status(due), Status::Watching);
    assert!(shell.may_offer(due));
}

#[test]
fn an_indefinite_pause_never_lapses_on_its_own() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.pause_for(now, 60 * MINUTE);
    shell.pause();
    assert!(!shell.tick(now + 120 * MINUTE));
    assert_eq!(shell.status(now + 120 * MINUTE), Status::Paused);
}

#[test]
fn recent_keeps_the_five_newest_receipts_newest_first() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    for i in 1..=7 {
        shell.record(receipt(&format!("Receipt {i}"), now));
    }
    let titles: Vec<_> = shell.recent().map(|entry| entry.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Receipt 7",
            "Receipt 6",
            "Receipt 5",
            "Receipt 4",
            "Receipt 3"
        ]
    );
    assert_eq!(shell.recent_at(0).unwrap().title, "Receipt 7");
    assert!(shell.recent_at(5).is_none());
}

#[test]
fn missing_permission_overrides_watching_and_blocks_offers() {
    let now = Instant::now();
    let mut shell = Shell::new(false);
    assert_eq!(shell.status(now), Status::NeedsPermission);
    assert!(!shell.may_offer(now));
    shell.permit(true);
    assert_eq!(shell.status(now), Status::Watching);
}

#[test]
fn an_error_shows_until_the_next_healthy_poll() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.fail("Numbers stopped answering");
    assert_eq!(shell.status(now), Status::Error);
    assert_eq!(shell.headline(now), "Error: Numbers stopped answering");
    assert!(shell.may_offer(now));
    shell.healthy();
    assert_eq!(shell.status(now), Status::Watching);
}

#[test]
fn a_pause_outranks_an_error() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.fail("Numbers stopped answering");
    shell.pause();
    assert_eq!(shell.status(now), Status::Paused);
}

#[test]
fn relative_times_read_naturally() {
    let then = Instant::now();
    let after = |seconds| ago(then, then + Duration::from_secs(seconds));
    assert_eq!(after(0), "just now");
    assert_eq!(after(59), "just now");
    assert_eq!(after(60), "1 min ago");
    assert_eq!(after(59 * 60), "59 min ago");
    assert_eq!(after(60 * 60), "1 h ago");
    assert_eq!(after(25 * 60 * 60), "1 d ago");
}

#[test]
fn a_trigger_fires_once_per_appearance() {
    let mut trigger = Trigger::default();
    assert_eq!(trigger.due(Some("orders")), Some("orders"));
    assert_eq!(trigger.due(Some("orders")), None);
    assert_eq!(trigger.due(None), None);
    assert_eq!(trigger.due(Some("orders")), Some("orders"));
    assert_eq!(trigger.due(Some("reminder")), Some("reminder"));
}

#[test]
fn rearming_fires_again_for_the_same_context() {
    let mut trigger = Trigger::default();
    assert_eq!(trigger.due(Some("orders")), Some("orders"));
    trigger.rearm();
    assert_eq!(trigger.due(Some("orders")), Some("orders"));
}

fn workflow(title: &str, state: ProgressState, label: &str, sequence: u64) -> WorkflowProgress {
    WorkflowProgress {
        title: title.into(),
        rule: title.to_lowercase(),
        workflow_version: 1,
        state,
        steps: vec![ProgressStep {
            key: "step".into(),
            label: label.into(),
            diagnostic: "wait".into(),
            branch: None,
            note: None,
            evidence: vec!["pick-numbers-1".into()],
        }],
        sequence,
    }
}

#[test]
fn the_state_line_names_the_workflow_that_moved_last() {
    let quiet = workflow("Mail → Numbers", ProgressState::Watching, "", 0);
    assert_eq!(progress(std::slice::from_ref(&quiet), None), None);
    let older = workflow(
        "Finder → Numbers",
        ProgressState::Pending,
        "Waiting for Numbers",
        2,
    );
    let newer = workflow(
        "Numbers → Finder",
        ProgressState::Pending,
        "Waiting for Finder",
        5,
    );
    assert_eq!(
        progress(&[quiet.clone(), older.clone(), newer.clone()], None).as_deref(),
        Some("Numbers → Finder: Waiting for Finder")
    );
    assert_eq!(
        progress(&[quiet, older, newer], Some("Numbers")).as_deref(),
        Some("Offer waits for Numbers")
    );
}

#[test]
fn watching_shows_the_progress_note_and_other_states_hide_it() {
    let now = Instant::now();
    let mut shell = Shell::new(true);
    shell.note(Some("Numbers → Finder: Waiting for Finder".into()));
    assert_eq!(
        shell.headline(now),
        "Watching · Numbers → Finder: Waiting for Finder"
    );
    shell.pause();
    assert_eq!(shell.headline(now), "Paused");
    shell.resume();
    shell.note(None);
    assert_eq!(shell.headline(now), "Watching for an offer");
}

const SAFETY: Duration = Duration::from_secs(3);
const SOON: Duration = Duration::from_millis(5);

fn settled(now: Instant) -> (Shell, Wakes) {
    let shell = Shell::new(true);
    let mut wakes = Wakes::new(SAFETY);
    assert_eq!(wakes.due(&shell, now), Some(Wake::Tick));
    (shell, wakes)
}

#[test]
fn a_trigger_is_acted_on_at_once_without_waiting_for_a_tick() {
    let now = Instant::now();
    let (shell, mut wakes) = settled(now);
    assert_eq!(wakes.due(&shell, now + SOON), None);
    wakes.wake(Wake::Trigger);
    assert_eq!(wakes.due(&shell, now + SOON), Some(Wake::Trigger));
    assert_eq!(wakes.due(&shell, now + 2 * SOON), None);
}

#[test]
fn an_app_activation_is_acted_on_at_once() {
    let now = Instant::now();
    let (shell, mut wakes) = settled(now);
    wakes.wake(Wake::Activated);
    assert_eq!(wakes.due(&shell, now + SOON), Some(Wake::Activated));
}

#[test]
fn without_a_wake_only_the_slow_safety_tick_checks() {
    let now = Instant::now();
    let (shell, mut wakes) = settled(now);
    assert_eq!(wakes.due(&shell, now + SAFETY - SOON), None);
    assert_eq!(wakes.due(&shell, now + SAFETY), Some(Wake::Tick));
    assert_eq!(wakes.due(&shell, now + SAFETY + SOON), None);
}

#[test]
fn a_paused_or_offering_shell_ignores_wakes_until_it_may_offer() {
    let now = Instant::now();
    let (mut shell, mut wakes) = settled(now);
    shell.pause();
    wakes.wake(Wake::Trigger);
    wakes.wake(Wake::Activated);
    assert_eq!(wakes.due(&shell, now + SOON), None);
    assert_eq!(wakes.due(&shell, now + 2 * SAFETY), None);
    shell.resume();
    shell.offering(true);
    assert_eq!(wakes.due(&shell, now + 2 * SAFETY), None);
    shell.offering(false);
    assert_eq!(wakes.due(&shell, now + 2 * SAFETY), Some(Wake::Trigger));
}

#[test]
fn the_live_shell_relinquishes_tab_to_chat_voice_workflows_and_jobs() {
    use carry_desktop::{island::Island, shell::Background};
    let now = Instant::now();
    let mut shell = Shell::new(true);
    let mut island = Island::new(true);
    assert!(shell.may_complete(now, &island));
    island.open();
    assert!(!shell.may_complete(now, &island));
    island.escape();
    island.listen();
    assert!(!shell.may_complete(now, &island));
    island.waiting("Continue?");
    assert!(!shell.may_complete(now, &island));
    island.escape();
    shell.offering(true);
    assert!(!shell.may_complete(now, &island));
    shell.offering(false);
    shell.background(Some(Background::Running { step: 1, of: 3 }));
    assert!(!shell.may_complete(now, &island));
    shell.background(Some(Background::Ready {
        changes: 1,
        title: "Proof".into(),
    }));
    assert!(!shell.may_complete(now, &island));
    shell.background(None);
    assert!(shell.may_complete(now, &island));
}

#[test]
fn paused_unpermitted_or_unhealthy_shells_do_not_request_autocomplete() {
    let now = Instant::now();
    let mut shell = Shell::new(false);
    let island = carry_desktop::island::Island::new(true);
    assert!(!shell.may_complete(now, &island));
    shell.permit(true);
    shell.pause();
    assert!(!shell.may_complete(now, &island));
    shell.resume();
    shell.fail("Disconnected");
    assert!(!shell.may_complete(now, &island));
    shell.healthy();
    assert!(shell.may_complete(now, &island));
}

#[cfg(target_os = "macos")]
#[test]
fn the_combined_session_is_explicit_in_desktop_help() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_carry-desktop"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("--shell --live <config.json> [--activity]")
    );
}
