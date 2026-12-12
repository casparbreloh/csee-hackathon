use carry_desktop::{
    island::{Caught, Island, JobAnswer, Keystroke, Listen, View, caught, job_choice, listen},
    notch::{Below, face},
};

const TAB: i64 = 48;
const ESCAPE: i64 = 53;
const ONE: i64 = 18;

fn key(code: i64) -> Keystroke {
    Keystroke {
        code,
        modified: false,
        repeat: false,
    }
}

fn waiting() -> Island {
    let mut island = Island::new(true);
    island.background(Some((4, 0)));
    island.working(4, "Press Send");
    island.waiting("Send?");
    island
}

#[test]
fn shift_tab_at_a_waiting_gate_does_not_approve() {
    let island = waiting();
    let shifted = Keystroke {
        modified: true,
        ..key(TAB)
    };
    assert_eq!(caught(listen(island.view(), false, false), shifted), None);
}

#[test]
fn a_repeated_tab_at_a_waiting_gate_does_not_approve() {
    let island = waiting();
    let repeated = Keystroke {
        repeat: true,
        ..key(TAB)
    };
    assert_eq!(caught(listen(island.view(), false, false), repeated), None);
}

#[test]
fn tab_and_esc_typed_in_another_app_pass_through_while_a_job_waits_or_works() {
    let mut island = waiting();
    assert_eq!(listen(island.view(), false, false), Listen::Off);
    assert_eq!(caught(Listen::Off, key(TAB)), None);
    assert_eq!(caught(Listen::Off, key(ESCAPE)), None);
    island.working(5, "Press Send");
    assert_eq!(listen(island.view(), false, false), Listen::Off);
    for listened in [Listen::Off, Listen::Digits, Listen::Escape] {
        assert_eq!(caught(listened, key(TAB)), None, "{listened:?}");
    }
}

#[test]
fn modified_or_repeated_keys_never_count_where_keys_are_listened_for() {
    assert_eq!(caught(Listen::Digits, key(ONE)), Some(Caught::Digit('1')));
    assert_eq!(caught(Listen::Digits, key(ESCAPE)), Some(Caught::Escape));
    let shifted = Keystroke {
        modified: true,
        ..key(ONE)
    };
    assert_eq!(caught(Listen::Digits, shifted), None);
    let repeated = Keystroke {
        repeat: true,
        ..key(ESCAPE)
    };
    assert_eq!(caught(Listen::Escape, repeated), None);
}

#[test]
fn a_click_on_the_islands_approve_pill_approves_and_stop_stops() {
    let mut island = waiting();
    assert_eq!(
        face(&island, 0).below,
        Below::Question {
            question: "Waiting for you: Send?".into(),
            options: vec!["Approve".into(), "Stop".into()],
        }
    );
    assert_eq!(job_choice(island.view(), 0), Some(JobAnswer::Approve));
    assert_eq!(job_choice(island.view(), 1), Some(JobAnswer::Stop));
    assert_eq!(job_choice(island.view(), 2), None);
    island.working(5, "Press Send");
    assert_eq!(job_choice(island.view(), 0), Some(JobAnswer::Stop));
    let question = View::Question {
        question: "Which queue?".into(),
        options: vec!["Vendor review".into()],
    };
    assert_eq!(job_choice(&question, 0), None);
}
