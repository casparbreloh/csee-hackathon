use carry_desktop::{
    island::{
        DONE_MS, Entry, Hint, History, Island, Miss, Pane, SAID_MS, TURNS, Turn, View, language,
    },
    notch::{Below, face},
    shell::{Answer, Answers, Shell, Wake, Wakes},
};
use std::{
    sync::mpsc::{Receiver, channel},
    thread::sleep,
    time::{Duration, Instant},
};

const SLOW: Duration = Duration::from_millis(500);
const BOUND: Duration = Duration::from_secs(5);

fn you(text: &str) -> Turn {
    Turn::You(text.into())
}

fn turns(island: &Island) -> Vec<Turn> {
    island.history().turns().cloned().collect()
}

fn drawn(island: &Island) -> Vec<Turn> {
    match face(island, 0).below {
        Below::Chat { turns, .. } => turns,
        _ => Vec::new(),
    }
}

fn slow_model(answers: &mut Answers<String>, asked: String, delay: Duration) -> Receiver<()> {
    let (woke, wakes) = channel();
    answers.ask(
        move || {
            sleep(delay);
            Ok(format!("You asked: {asked}"))
        },
        move || {
            let _ = woke.send(());
        },
    );
    wakes
}

#[test]
fn the_history_keeps_order_caps_the_turns_and_clears() {
    let mut history = History::default();
    assert!(history.is_empty());
    for at in 1..=TURNS + 2 {
        history.push(you(&format!("request {at}")));
    }
    let kept = history.turns().cloned().collect::<Vec<_>>();
    assert_eq!(kept.len(), TURNS);
    assert_eq!(kept.first(), Some(&you("request 3")), "the oldest turns go");
    assert_eq!(
        kept.last(),
        Some(&you(&format!("request {}", TURNS + 2))),
        "the newest turn is at the bottom"
    );
    history.clear();
    assert!(history.is_empty());
    assert_eq!(history.turns().count(), 0);
}

#[test]
fn typed_and_spoken_requests_become_you_turns_in_one_history() {
    let mut island = Island::new(true);
    island.enter(Entry::Menu);
    assert_eq!(
        island.send("  set these to Vendor review "),
        Some("set these to Vendor review".into())
    );
    island.answer(vec![
        "Set 3 rows to Vendor review".into(),
        "Queue · Numbers".into(),
    ]);
    island.settled("All 3 changes verified", true, 1_000);
    island.listen();
    island.partial("set these");
    assert_eq!(
        turns(&island).len(),
        3,
        "a partial transcript is not a turn yet"
    );
    island.heard("set these to Purchasing");
    island.miss(Miss::Unknown("set these to Purchasing".into()), 2_000);
    assert_eq!(
        turns(&island),
        vec![
            you("set these to Vendor review"),
            Turn::Answer(vec![
                "Set 3 rows to Vendor review".into(),
                "Queue · Numbers".into()
            ]),
            Turn::Done {
                line: "All 3 changes verified".into(),
                verified: true
            },
            you("set these to Purchasing"),
            Turn::Missed(Miss::Unknown("set these to Purchasing".into())),
        ]
    );
    assert!(!turns(&island)[0].carry() && turns(&island)[1].carry());
    assert_eq!(island.send("   "), None);
    assert_eq!(turns(&island).len(), 5, "an empty message is not a turn");
}

#[test]
fn the_history_outlives_collapsing_and_clear_empties_it() {
    let mut island = Island::new(true);
    island.enter(Entry::Tap);
    island.send("hello");
    island.reply("Yes, I hear you.", 500);
    assert_eq!(island.view(), &View::Replied("Yes, I hear you.".into()));
    assert!(
        island.chatting(),
        "a reply to a chat message stays in the chat"
    );
    assert!(
        !island.tick(500 + SAID_MS),
        "an open chat never auto-collapses"
    );
    island.escape();
    assert_eq!(island.view(), &View::Compact);
    island.enter(Entry::Click);
    assert!(island.chatting());
    assert_eq!(
        turns(&island),
        vec![you("hello"), Turn::Reply("Yes, I hear you.".into())]
    );
    island.clear();
    assert!(island.history().is_empty());
    assert!(island.chatting(), "Clear keeps the chat open");
}

#[test]
fn a_question_sits_inline_and_its_choice_continues_the_request() {
    let mut island = Island::new(true);
    island.enter(Entry::Menu);
    island.send("set these to Hold");
    island.ask(
        "Which column gets Hold?",
        vec!["Supplier".into(), "Category".into(), "Queue".into()],
    );
    assert_eq!(
        turns(&island).last(),
        Some(&Turn::Question {
            question: "Which column gets Hold?".into(),
            options: vec!["Supplier".into(), "Category".into(), "Queue".into()],
        })
    );
    assert_eq!(island.key('3'), Some("Queue".into()));
    assert_eq!(
        island.view(),
        &View::Thinking {
            asked: "Queue".into()
        }
    );
    assert_eq!(turns(&island).last(), Some(&you("Queue")));
    island.answer(vec!["Set 2 rows to Hold".into()]);
    assert_eq!(turns(&island).len(), 4);
}

#[test]
fn the_menu_item_and_a_click_on_the_island_open_the_chat() {
    let mut island = Island::new(false);
    island.enter(Entry::Menu);
    assert!(island.chatting());
    island.enter(Entry::Menu);
    assert!(island.chatting(), "the menu item never closes the chat");
    island.escape();

    island.enter(Entry::Click);
    assert!(island.chatting(), "a click on the compact island opens it");
    island.escape();
    assert!(!island.chatting());

    island.enter(Entry::Tap);
    assert!(island.chatting());
    island.enter(Entry::Tap);
    assert!(!island.chatting(), "a tap still toggles");

    island.listen();
    island.enter(Entry::Click);
    assert!(!island.chatting(), "a click while listening does nothing");
    island.heard("set these to Hold");
    island.enter(Entry::Menu);
    assert!(!island.chatting(), "nothing to type while Carry thinks");
    island.ask("Which column gets Hold?", vec!["Queue".into()]);
    island.enter(Entry::Click);
    assert!(
        island.chatting(),
        "a click beside the choices starts typing"
    );
}

#[test]
fn an_unheard_key_shows_the_input_monitoring_hint() {
    let mut island = Island::new(true);
    assert_eq!(island.hint(), Hint::Talk("hold right ⌥ to talk".into()));
    island.hear_key(false, "right ⌥");
    assert_eq!(
        island.hint(),
        Hint::Allow("Allow Input Monitoring to use right ⌥".into())
    );
    assert_eq!(island.hint().pane(), Some(Pane::InputMonitoring));
    assert!(
        Pane::InputMonitoring.url().ends_with("Privacy_ListenEvent"),
        "{}",
        Pane::InputMonitoring.url()
    );
    island.hear_key(true, "right ⌘");
    assert_eq!(island.hint(), Hint::Talk("hold right ⌘ to talk".into()));
    assert_eq!(island.hint().pane(), None);
}

#[test]
fn each_miss_says_what_went_wrong() {
    assert_eq!(
        Miss::Silence.line(),
        "I didn’t hear anything — check Microphone, Speech Recognition and Dictation language"
    );
    assert_eq!(Miss::Silence.pane(), Some(Pane::Microphone));
    assert_eq!(
        Miss::Unknown("paint it blue".into()).line(),
        "I heard “paint it blue” but don’t know what to do — try “set Queue to Vendor review”"
    );
    assert_eq!(Miss::Unselected.line(), "Select rows first");
    assert_eq!(
        Miss::Failed("Speech took too long".into()).line(),
        "Speech took too long"
    );
    assert_eq!(
        Miss::Offline(language("en-US")).line(),
        "Download English (US) under Keyboard → Dictation"
    );
    assert_eq!(
        Miss::Offline(language("de-DE")).pane(),
        Some(Pane::Dictation)
    );
    assert_eq!(language("fr-CA"), "fr-CA");
    for miss in [
        Miss::Unselected,
        Miss::Unknown("x".into()),
        Miss::Failed("x".into()),
    ] {
        assert_eq!(miss.pane(), None, "{miss:?}");
    }
}

#[test]
fn misses_and_replies_collapse_but_done_keeps_its_time() {
    let mut island = Island::new(true);
    island.miss(Miss::Silence, 100);
    assert_eq!(island.view(), &View::Missed(Miss::Silence));
    assert!(!island.tick(100 + SAID_MS - 1));
    assert!(island.tick(100 + SAID_MS));
    island.settled("All 3 changes verified", true, 0);
    assert!(island.tick(DONE_MS));
    assert_eq!(turns(&island).len(), 2);
}

#[test]
fn a_tap_after_a_reply_or_miss_opens_the_chat_to_answer_it() {
    let mut island = Island::new(true);
    island.send("hello");
    island.reply("Yes, I hear you.", 0);
    island.enter(Entry::Tap);
    assert!(island.chatting(), "a tap on a reply opens the chat");
    island.send("paint it blue");
    island.miss(Miss::Unknown("paint it blue".into()), 0);
    assert!(
        island.chatting(),
        "a miss after a chat message stays in the chat"
    );
    island.enter(Entry::Tap);
    assert!(!island.chatting());
    assert_eq!(island.view(), &View::Compact);
}

#[test]
fn an_open_chat_is_not_collapsed_under_the_typing() {
    let mut island = Island::new(true);
    island.send("hello");
    island.reply("Yes, I hear you.", 0);
    island.enter(Entry::Click);
    assert!(
        !island.tick(SAID_MS * 2),
        "the chat stays as it is while open"
    );
    assert!(island.chatting());
    island.escape();
    assert_eq!(island.view(), &View::Compact);
}

#[test]
fn a_sent_question_shows_pending_at_once_and_the_slow_answer_replaces_it() {
    let mut island = Island::new(true);
    island.enter(Entry::Menu);
    let mut answers = Answers::default();
    let asked = island.send("what is on my screen?").expect("a question");
    let began = Instant::now();
    let wakes = slow_model(&mut answers, asked, SLOW);
    assert!(
        began.elapsed() < SLOW,
        "asking returns before the model answers"
    );
    assert_eq!(
        drawn(&island),
        vec![you("what is on my screen?"), Turn::Pending],
        "the question and the dots show before the answer"
    );
    assert!(answers.waiting());
    assert_eq!(answers.take(), None, "nothing has arrived yet");
    wakes
        .recv_timeout(BOUND)
        .expect("the answer wakes the shell");
    let Some(Answer::Current(reply)) = answers.take() else {
        panic!("the awaited answer is current");
    };
    assert!(!answers.waiting());
    island.reply(&reply, 0);
    assert_eq!(
        drawn(&island),
        vec![
            you("what is on my screen?"),
            Turn::Reply("You asked: what is on my screen?".into())
        ],
        "the answer replaces the dots"
    );
}

#[test]
fn a_cleared_chat_drops_a_late_answer() {
    let mut island = Island::new(true);
    island.enter(Entry::Menu);
    let mut answers = Answers::default();
    let asked = island.send("what is on my screen?").expect("a question");
    let wakes = slow_model(&mut answers, asked, SLOW);
    island.clear();
    answers.forget();
    assert_eq!(drawn(&island), Vec::new(), "Clear also removes the dots");
    assert!(island.chatting(), "Clear keeps the chat open");
    wakes
        .recv_timeout(BOUND)
        .expect("the late answer still arrives");
    assert_eq!(answers.take(), Some(Answer::Stale));
    assert!(island.history().is_empty());
}

#[test]
fn a_newer_question_replaces_the_one_still_waiting() {
    let mut island = Island::new(true);
    island.enter(Entry::Menu);
    let mut answers = Answers::default();
    let first = island.send("first question").expect("a question");
    let older = slow_model(&mut answers, first, SLOW);
    let second = island.send("second question").expect("a question");
    let newer = slow_model(&mut answers, second, Duration::ZERO);
    newer.recv_timeout(BOUND).expect("the newer answer arrives");
    assert_eq!(
        answers.take(),
        Some(Answer::Current("You asked: second question".into()))
    );
    older.recv_timeout(BOUND).expect("the older answer arrives");
    assert_eq!(
        answers.take(),
        Some(Answer::Stale),
        "the older answer no longer counts"
    );
    assert!(!answers.waiting());
}

#[test]
fn an_app_activation_while_waiting_keeps_the_answer_coming() {
    let mut island = Island::new(true);
    island.enter(Entry::Menu);
    let mut answers = Answers::default();
    let mut wakes = Wakes::new(Duration::from_secs(3));
    let shell = Shell::new(true);
    let asked = island.send("what can you do?").expect("a question");
    let arrived = slow_model(&mut answers, asked, SLOW);
    wakes.wake(Wake::Activated);
    assert_eq!(wakes.due(&shell, Instant::now()), Some(Wake::Activated));
    assert_eq!(answers.take(), None);
    assert!(
        answers.waiting(),
        "an activation does not drop the question"
    );
    arrived
        .recv_timeout(BOUND)
        .expect("the answer still arrives");
    assert_eq!(
        answers.take(),
        Some(Answer::Current("You asked: what can you do?".into()))
    );
}

#[test]
fn a_failing_model_leaves_a_miss_and_no_dots() {
    let mut island = Island::new(true);
    island.enter(Entry::Menu);
    let mut answers: Answers<String> = Answers::default();
    island.send("what can you do?").expect("a question");
    let (woke, arrived) = channel();
    answers.ask(
        || panic!("the fake model fails"),
        move || {
            let _ = woke.send(());
        },
    );
    arrived
        .recv_timeout(BOUND)
        .expect("a failure still wakes the shell");
    let Some(Answer::Failed(kind)) = answers.take() else {
        panic!("a failed model call is reported");
    };
    assert!(!kind.is_empty());
    assert!(!answers.waiting());
    island.miss(Miss::Failed("I couldn't reach the model".into()), 0);
    let shown = drawn(&island);
    assert!(!shown.contains(&Turn::Pending), "no dots remain: {shown:?}");
    assert_eq!(
        shown.last(),
        Some(&Turn::Missed(Miss::Failed(
            "I couldn't reach the model".into()
        )))
    );
}
