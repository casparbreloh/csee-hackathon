use carry_desktop::{
    island::{Island, JobAnswer, QuestionKeys, View, job_choice, listened},
    notch::{Below, face},
};

const TAB: char = '\t';
const OWNER: Option<i32> = Some(41);

fn waiting() -> Island {
    let mut island = Island::new(true);
    island.background(Some((4, 0)));
    island.working(4, "Press Send");
    island.waiting("Send?");
    island
}

fn keys(island: &Island) -> QuestionKeys {
    QuestionKeys::new(OWNER, listened(island.view(), island.chatting()))
}

#[test]
fn shift_tab_at_a_waiting_gate_does_not_approve() {
    let island = waiting();
    assert_eq!(keys(&island).press(OWNER, Some(TAB), false), None);
}

#[test]
fn a_repeated_tab_at_a_waiting_gate_does_not_approve() {
    let island = waiting();
    let mut keys = keys(&island);
    assert_eq!(keys.press(OWNER, Some(TAB), true), None);
    assert_eq!(keys.press(OWNER, Some(TAB), true), None);
}

#[test]
fn tab_and_esc_typed_in_another_app_pass_through_while_a_job_waits_or_works() {
    let mut island = waiting();
    assert_eq!(
        listened(island.view(), false),
        0,
        "a waiting gate installs no key tap"
    );
    assert_eq!(keys(&island).press(Some(7), Some(TAB), true), None);
    assert_eq!(keys(&island).press(Some(7), Some('\u{1b}'), true), None);
    island.working(5, "Press Send");
    assert_eq!(
        listened(island.view(), false),
        0,
        "a working job installs no key tap"
    );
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
    assert_eq!(listened(&question, false), 1);
}
