use carry_agent::{
    Change, Target,
    live::{Coordinator, Desk},
    request::{Focus, Request},
    text::Slot,
};
use carry_desktop::{
    island::{Asked, Island, View, answer, ask, clarify},
    talk::{HOLD_MS, Key, Press},
};

const TABLE: &str = "Fern requests";
const SESSION: &str = "island-session-1";

struct Office {
    grid: Vec<Vec<String>>,
}

impl Office {
    fn new() -> Self {
        let rows = [
            ["Request", "Supplier", "Category", "Queue"],
            ["F-200", "Moss Ink", "New vendor", "Vendor review"],
            ["F-201", "Pine Lamps", "New vendor", ""],
            ["F-202", "Reed Tape", "Renewal", ""],
            ["F-203", "Fern Paper", "New vendor", ""],
            ["F-204", "Vendor review", "Renewal", "Purchasing"],
        ];
        Self {
            grid: rows
                .iter()
                .map(|row| row.iter().map(|cell| (*cell).to_owned()).collect())
                .collect(),
        }
    }
}

impl Desk for Office {
    type Error = String;

    fn frontmost(&mut self, app: &str) -> bool {
        app == "Numbers"
    }

    fn table(&mut self, _: &str, table: &str) -> Result<Vec<Vec<String>>, String> {
        (table == TABLE)
            .then(|| self.grid.clone())
            .ok_or_else(|| "unreadable".to_owned())
    }

    fn fields(&mut self, _: &str) -> Result<Vec<Slot>, String> {
        Ok(Vec::new())
    }

    fn folder(&mut self, _: &str, folder: &str) -> Result<Vec<String>, String> {
        Err(folder.to_owned())
    }
}

fn columns() -> Vec<String> {
    ["Request", "Supplier", "Category", "Queue"]
        .map(String::from)
        .to_vec()
}

fn rows(keys: &[&str], column: Option<&str>) -> Focus {
    Focus::Table {
        app: "Numbers".into(),
        table: TABLE.into(),
        columns: columns(),
        rows: keys.iter().map(|key| (*key).to_owned()).collect(),
        column: column.map(str::to_owned),
    }
}

async fn staged(text: &str, focus: Focus, at_ms: u64) -> Option<Vec<Change>> {
    let mut office = Office::new();
    let mut coordinator = Coordinator::default();
    assert!(coordinator.request(ask(text, focus, SESSION, at_ms)));
    let ready = coordinator.due(&mut office, at_ms)?;
    let decided = Coordinator::decide(ready, None).await;
    let staged = coordinator.settle(decided, &mut office, |_| at_ms)?;
    assert!(staged.explicit());
    Some(staged.changes().to_vec())
}

fn queued(changes: &[Change]) -> Vec<(String, String)> {
    changes
        .iter()
        .filter_map(|change| match &change.target {
            Target::Cells { row, values, .. } => Some((
                row.clone(),
                format!("{}={}", values[0].column, values[0].value),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_tap_of_the_talk_key_opens_the_island_and_a_hold_listens() {
    let mut press = Press::default();
    let mut island = Island::new(true);
    press.down(1_000);
    let tap = press.up(1_000 + HOLD_MS - 1).unwrap();
    assert_eq!(tap, Key::Tap);
    island.press(tap);
    assert!(island.chatting());
    island.press(tap);
    assert!(!island.chatting());
    press.down(5_000);
    assert!(press.held(5_000 + HOLD_MS));
    let hold = press.up(5_000 + HOLD_MS + 400).unwrap();
    assert_eq!(hold, Key::Hold);
    island.press(hold);
    assert!(matches!(island.view(), View::Listening { .. }));
}

#[test]
fn chat_text_becomes_a_request_with_the_focus_and_session() {
    let mut island = Island::new(true);
    island.tap();
    let text = island.send(" set these to Vendor review ").unwrap();
    let focus = rows(&["F-201", "F-202"], Some("Queue"));
    let request = ask(&text, focus.clone(), SESSION, 42);
    assert_eq!(
        request,
        Request {
            transcript: "set these to Vendor review".into(),
            focus,
            session_id: SESSION.into(),
            at_ms: 42,
        }
    );
}

#[tokio::test]
async fn chat_on_selected_rows_answers_in_the_island_with_ghost_changes() {
    let mut island = Island::new(true);
    island.tap();
    let text = island.send("set these to vendor review").unwrap();
    let changes = staged(
        &text,
        rows(&["F-201", "F-202", "F-203"], Some("Queue")),
        1_000,
    )
    .await
    .expect("the grammar offers");
    island.answer(answer(&changes));
    assert_eq!(
        island.view(),
        &View::Answer {
            lines: vec![
                "Set 3 rows to Vendor review".into(),
                "Queue · Numbers".into()
            ]
        }
    );
}

#[test]
fn a_named_column_needs_no_question() {
    let grid = Office::new().grid;
    let focus = rows(&["F-201"], None);
    assert_eq!(
        clarify(focus.clone(), "set queue to Hold", Some(&grid)),
        Asked::Ready(focus)
    );
}

#[test]
fn a_value_found_in_one_column_picks_that_column() {
    let grid = Office::new().grid;
    assert_eq!(
        clarify(rows(&["F-201"], None), "set these to renewal", Some(&grid)),
        Asked::Ready(rows(&["F-201"], Some("Category")))
    );
}

#[test]
fn a_focused_column_or_another_focus_passes_through() {
    let grid = Office::new().grid;
    let focus = rows(&["F-201"], Some("Queue"));
    assert_eq!(
        clarify(focus.clone(), "set these to Hold", Some(&grid)),
        Asked::Ready(focus)
    );
    let form = Focus::Form {
        app: "TextEdit".into(),
        labels: vec!["Subject".into()],
        field: None,
    };
    assert_eq!(
        clarify(form.clone(), "set it to Hold", None),
        Asked::Ready(form)
    );
    let free = rows(&["F-201"], None);
    assert_eq!(
        clarify(free.clone(), "hmm, whatever", Some(&grid)),
        Asked::Ready(free)
    );
}

#[test]
fn a_value_in_several_columns_asks_among_them() {
    let grid = Office::new().grid;
    let Asked::Question {
        question, options, ..
    } = clarify(
        rows(&["F-201"], None),
        "set these to Vendor review",
        Some(&grid),
    )
    else {
        panic!("expected a question");
    };
    assert_eq!(question, "Which column gets Vendor review?");
    assert_eq!(options, vec!["Supplier".to_owned(), "Queue".to_owned()]);
}

#[tokio::test]
async fn an_unknown_value_asks_which_column_and_the_choice_continues() {
    let grid = Office::new().grid;
    let mut island = Island::new(true);
    island.tap();
    let text = island.send("set these to Hold").unwrap();
    let Asked::Question {
        question,
        options,
        focus,
    } = clarify(rows(&["F-201", "F-203"], None), &text, Some(&grid))
    else {
        panic!("expected a question");
    };
    assert_eq!(
        options,
        vec![
            "Supplier".to_owned(),
            "Category".to_owned(),
            "Queue".to_owned()
        ]
    );
    island.ask(&question, options);
    let chosen = island.key('3').expect("3 picks Queue");
    let focus = Asked::choose(focus, &chosen);
    assert_eq!(focus, rows(&["F-201", "F-203"], Some("Queue")));
    let changes = staged(&text, focus, 2_000).await.expect("offers");
    island.answer(answer(&changes));
    assert_eq!(
        queued(&changes),
        vec![
            ("F-201".into(), "Queue=Hold".into()),
            ("F-203".into(), "Queue=Hold".into())
        ]
    );
    assert!(matches!(island.view(), View::Answer { .. }));
}

#[tokio::test]
async fn without_a_column_the_agent_stays_unclear() {
    assert_eq!(
        staged("set these to Hold", rows(&["F-201"], None), 3_000).await,
        None
    );
}
