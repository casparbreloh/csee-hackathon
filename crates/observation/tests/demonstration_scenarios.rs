use std::{
    fs,
    io::Cursor,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use carry_observation::{
    changes::{ChangeApp, ChangeConfig, ChangeEvent, Edit, Presence},
    demonstrations::{
        Case, Keyframes, Limits, Place, Query, Recorded, Recorder, Skip, Store, log, recall,
    },
    live_source::{LiveSource, SourceStatus, WatchConfig},
    request_profiles::RequestProfiles,
};

const DEADLINE: Duration = Duration::from_secs(5);
const REQUESTS: &str = include_str!("fixtures/demonstrations/requests.ndjson");

type Shots = Arc<Mutex<Vec<(String, Option<String>)>>>;

#[derive(Clone, Default)]
struct Camera {
    shots: Shots,
    size: usize,
}

impl Camera {
    fn sized(size: usize) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }

    fn taken(&self) -> Vec<(String, Option<String>)> {
        self.shots.lock().unwrap().clone()
    }
}

impl Keyframes for Camera {
    fn capture(&mut self, app: &ChangeApp, window: Option<&str>) -> Option<Vec<u8>> {
        let mut shots = self.shots.lock().unwrap();
        shots.push((app.name.clone(), window.map(str::to_owned)));
        let mut jpeg = vec![0xFF, 0xD8, 0xFF];
        jpeg.extend(format!("frame {} of {}", shots.len(), app.name).bytes());
        jpeg.resize(jpeg.len().max(self.size), 0);
        Some(jpeg)
    }
}

fn replayed(ndjson: &str) -> (Vec<ChangeEvent>, Vec<Presence>) {
    let config = WatchConfig::new(RequestProfiles::default()).with_changes(ChangeConfig::new());
    let source = LiveSource::replay_changes(config, Cursor::new(ndjson.to_owned()), Duration::ZERO);
    assert_eq!(source.wait(DEADLINE), SourceStatus::Finished);
    (
        std::iter::from_fn(|| source.try_recv_change()).collect(),
        std::iter::from_fn(|| source.try_recv_presence()).collect(),
    )
}

fn recorder(dir: &Path, limits: Limits, camera: &Camera) -> Recorder<Camera> {
    let store = Store::open(dir, limits).unwrap();
    Recorder::new(store, ChangeConfig::new(), camera.clone()).unwrap()
}

fn recorded(dir: &Path, camera: &Camera) -> Recorder<Camera> {
    let mut recorder = recorder(dir, Limits::default(), camera);
    let (changes, presences) = replayed(REQUESTS);
    recorder.record(&changes, &presences).unwrap();
    recorder
}

fn case<'a>(recorder: &'a Recorder<Camera>, item: &str) -> &'a Case {
    recorder
        .cases()
        .iter()
        .find(|case| case.item == item)
        .unwrap_or_else(|| panic!("no case for {item}"))
}

fn kinds(case: &Case) -> Vec<&'static str> {
    case.steps
        .iter()
        .map(|step| match step.change {
            Edit::Cell { .. } => "cell",
            Edit::Field { .. } => "field",
            Edit::FileMove { .. } => "file_move",
        })
        .collect()
}

fn files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

fn cell(row: &str, column: &str, after: &str) -> Edit {
    Edit::Cell {
        document: "Purchase requests".into(),
        table: "Purchase requests".into(),
        row_key: row.into(),
        column: column.into(),
        before: String::new(),
        after: after.into(),
    }
}

fn change(sequence: u64, at_ms: u64, app: &str, window: Option<&str>, edit: Edit) -> ChangeEvent {
    ChangeEvent {
        session_id: "caps".into(),
        sequence,
        at_ms,
        app: ChangeApp {
            bundle_id: Some(format!("com.example.{}", app.to_lowercase())),
            name: app.into(),
        },
        window: window.map(str::to_owned),
        change: edit,
    }
}

fn table() -> Place {
    Place::Table {
        app: "Numbers".into(),
        table: "Purchase requests".into(),
        columns: vec!["ID".into(), "Queue".into()],
    }
}

#[test]
fn steps_of_one_item_group_into_one_case() {
    let dir = tempfile::tempdir().unwrap();
    let recorder = recorded(dir.path(), &Camera::default());

    let items: Vec<_> = recorder
        .cases()
        .iter()
        .map(|case| case.item.as_str())
        .collect();
    assert_eq!(items, ["P-101", "P-102", "P-103", "P-104"]);
    assert_eq!(case(&recorder, "P-104").steps.len(), 1);
    let p103 = case(&recorder, "P-103");
    assert_eq!(kinds(p103), ["cell", "file_move", "field"]);
}

#[test]
fn an_untitled_document_joins_the_item_the_user_was_on() {
    let dir = tempfile::tempdir().unwrap();
    let recorder = recorded(dir.path(), &Camera::default());

    let untitled = case(&recorder, "P-102").steps.last().unwrap();
    assert_eq!(untitled.window.as_deref(), Some("Untitled"));
}

#[test]
fn steps_keep_the_order_they_were_committed_in() {
    let dir = tempfile::tempdir().unwrap();
    let recorder = recorded(dir.path(), &Camera::default());

    let p101 = case(&recorder, "P-101");
    assert_eq!(kinds(p101), ["cell", "file_move", "field"]);
    let times: Vec<_> = p101.steps.iter().map(|step| step.at_ms).collect();
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn each_step_gets_one_keyframe_of_its_own_window() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Camera::default();
    let recorder = recorded(dir.path(), &camera);

    let steps: usize = recorder.cases().iter().map(|case| case.steps.len()).sum();
    assert_eq!(steps, 10);
    assert_eq!(camera.taken().len(), steps);
    assert_eq!(
        camera.taken()[..3],
        [
            ("Numbers".to_owned(), Some("Purchase requests".to_owned())),
            ("Finder".to_owned(), None),
            ("TextEdit".to_owned(), Some("P-101 note.txt".to_owned())),
        ]
    );
    let p101 = case(&recorder, "P-101");
    let demonstration = recorder.store().demonstration(p101).unwrap();
    assert_eq!(demonstration.keyframes.len(), 3);
    for (index, keyframe) in demonstration.keyframes.iter().enumerate() {
        assert_eq!(keyframe.step, index);
        assert!(keyframe.jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
    }
    assert_ne!(
        demonstration.keyframes[0].jpeg,
        demonstration.keyframes[1].jpeg
    );
}

#[test]
fn secure_fields_and_denied_apps_are_never_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Camera::default();
    let mut recorder = recorder(dir.path(), Limits::default(), &camera);
    let (changes, _) = replayed(REQUESTS);

    let outcomes: Vec<_> = changes
        .iter()
        .filter(|change| matches!(change.app.name.as_str(), "1Password" | "Portal"))
        .map(|change| recorder.change(change).unwrap())
        .collect();

    assert_eq!(
        outcomes,
        [
            Recorded::Skipped(Skip::Private),
            Recorded::Skipped(Skip::Private)
        ]
    );
    assert!(camera.taken().is_empty());
    let mut recorder = recorded(dir.path(), &camera);
    let apps: Vec<_> = recorder
        .cases()
        .iter()
        .flat_map(|case| &case.steps)
        .map(|step| step.app.name.clone())
        .collect();
    assert!(!apps.contains(&"1Password".to_owned()));
    assert!(!apps.contains(&"Portal".to_owned()));
    for file in files(dir.path()) {
        let bytes = fs::read(file).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("correct horse"));
        assert!(!text.contains("hunter2"));
    }
    let denied = ChangeConfig::new().deny("com.example.numbers");
    let store = Store::open(dir.path().join("denied"), Limits::default()).unwrap();
    recorder = Recorder::new(store, denied, camera.clone()).unwrap();
    let edit = change(
        1,
        1_000,
        "Numbers",
        Some("Sheet"),
        cell("P-1", "Queue", "Done"),
    );
    assert_eq!(
        recorder.change(&edit).unwrap(),
        Recorded::Skipped(Skip::Private)
    );
}

#[test]
fn caps_bound_each_case_and_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Camera::sized(1_000);
    let limits = Limits {
        max_cases: 2,
        max_steps: 2,
        max_case_bytes: 1_500,
        ..Limits::default()
    };
    let mut recorder = recorder(dir.path(), limits.clone(), &camera);
    let columns = ["Queue", "Owner", "Folder"];
    let mut sequence = 0;
    for (row, item) in ["P-1", "P-2", "P-3"].iter().enumerate() {
        for column in columns {
            sequence += 1;
            let at_ms = 1_000 * sequence + row as u64 * 3_600_000;
            let edit = change(
                sequence,
                at_ms,
                "Numbers",
                Some("Sheet"),
                cell(item, column, "x"),
            );
            recorder.change(&edit).unwrap();
        }
    }

    let items: Vec<_> = recorder
        .cases()
        .iter()
        .map(|case| case.item.clone())
        .collect();
    assert_eq!(items, ["P-2", "P-3"]);
    for case in recorder.cases() {
        assert_eq!(case.steps.len(), 2);
        let frames: Vec<_> = case
            .steps
            .iter()
            .map(|step| step.keyframe.is_some())
            .collect();
        assert_eq!(frames, [true, false]);
    }
    let (steps, jpegs) = recorder
        .store()
        .demonstration(&recorder.cases()[0])
        .unwrap()
        .operator_input();
    assert_eq!(
        steps,
        [
            r#"Numbers · Purchase requests · row P-2 · set Queue = "x" [keyframe 1]"#,
            r#"Numbers · Purchase requests · row P-2 · set Owner = "x""#,
        ]
    );
    assert_eq!(jpegs.len(), 1);
    let frames = fs::read_dir(dir.path().join("keyframes")).unwrap().count();
    assert_eq!(frames, 2);
    let logged = fs::read_to_string(dir.path().join("changes.ndjson")).unwrap();
    assert_eq!(logged.lines().count(), 4);
    assert!(!logged.contains("\"P-1\""));
    let reopened = Recorder::new(
        Store::open(dir.path(), limits).unwrap(),
        ChangeConfig::new(),
        camera.clone(),
    )
    .unwrap();
    assert_eq!(reopened.cases(), recorder.cases());
}

#[test]
fn a_repeated_edit_merges_and_a_reverted_one_drops_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = recorder(dir.path(), Limits::default(), &Camera::default());
    let mut owner = cell("P-7", "Owner", "Sam");
    recorder
        .change(&change(1, 1_000, "Numbers", Some("Sheet"), owner.clone()))
        .unwrap();
    if let Edit::Cell { before, after, .. } = &mut owner {
        *before = "Sam".into();
        *after = "Rio".into();
    }
    recorder
        .change(&change(2, 2_000, "Numbers", Some("Sheet"), owner.clone()))
        .unwrap();

    assert_eq!(recorder.cases()[0].steps.len(), 1);
    assert_eq!(
        recorder.cases()[0].plan(),
        [r#"Numbers · Purchase requests · row P-7 · set Owner = "Rio""#]
    );

    if let Edit::Cell { before, after, .. } = &mut owner {
        *before = "Rio".into();
        *after = String::new();
    }
    let outcome = recorder
        .change(&change(3, 3_000, "Numbers", Some("Sheet"), owner))
        .unwrap();
    assert!(matches!(outcome, Recorded::Reverted { .. }));
    assert!(recorder.cases().is_empty());
}

#[test]
fn a_case_renders_as_a_short_step_plan() {
    let dir = tempfile::tempdir().unwrap();
    let recorder = recorded(dir.path(), &Camera::default());

    assert_eq!(
        case(&recorder, "P-101").plan(),
        [
            r#"Numbers · Purchase requests · row P-101 · set Queue = "Vendor review""#,
            "Finder · move P-101.txt from Intake to Vendor review",
            r#"TextEdit · P-101 note · text "Please send the W-9 …""#,
        ]
    );
    let demonstration = recorder
        .store()
        .demonstration(case(&recorder, "P-103"))
        .unwrap();
    assert_eq!(demonstration.item, "P-103");
    assert_eq!(
        demonstration.steps,
        [
            r#"Numbers · Purchase requests · row P-103 · set Queue = "Purchasing""#,
            "Finder · move P-103.txt from Intake to Purchasing",
            r#"TextEdit · P-103 note · text "Renewal for Cedar …""#,
        ]
    );
}

#[test]
fn retrieval_picks_the_most_recent_consistent_case_by_shape() {
    let dir = tempfile::tempdir().unwrap();
    let recorder = recorded(dir.path(), &Camera::default());
    let cases = recorder.cases();

    let at_the_table = Query {
        item: Some("P-104".into()),
        place: Some(table()),
        done: Vec::new(),
    };
    let best: Vec<_> = recall(cases, &at_the_table)
        .unwrap()
        .iter()
        .map(|case| case.item.clone())
        .collect();
    assert_eq!(best, ["P-102", "P-101"]);

    let purchasing = Query {
        item: Some("P-105".into()),
        place: Some(table()),
        done: vec![cell("P-105", "Queue", "Purchasing")],
    };
    assert_eq!(recall(cases, &purchasing).unwrap()[0].item, "P-103");

    let in_intake = Query {
        item: Some("P-105".into()),
        place: Some(Place::Folder {
            folder: "Intake".into(),
        }),
        done: Vec::new(),
    };
    assert_eq!(recall(cases, &in_intake).unwrap()[0].item, "P-102");
}

#[test]
fn retrieval_stays_quiet_for_an_unknown_shape_or_a_tie() {
    let dir = tempfile::tempdir().unwrap();
    let recorder = recorded(dir.path(), &Camera::default());
    let cases = recorder.cases();

    let invoices = Query {
        item: Some("I-9".into()),
        place: Some(Place::Table {
            app: "Numbers".into(),
            table: "Invoices".into(),
            columns: vec!["ID".into(), "Status".into()],
        }),
        done: Vec::new(),
    };
    assert!(recall(cases, &invoices).is_none());
    assert!(recall(cases, &Query::default()).is_none());
    let form = Query {
        item: None,
        place: Some(Place::Form {
            app: "Mail".into(),
            labels: vec!["Subject".into()],
        }),
        done: Vec::new(),
    };
    assert!(recall(cases, &form).is_none());

    let tied: Vec<_> = cases
        .iter()
        .filter(|case| case.item == "P-102" || case.item == "P-103")
        .cloned()
        .collect();
    let at_the_table = Query {
        item: Some("P-105".into()),
        place: Some(table()),
        done: Vec::new(),
    };
    assert!(recall(&tied, &at_the_table).is_none());
}

#[test]
fn the_event_log_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let recorder = recorded(dir.path(), &Camera::default());
    let mut written = Vec::new();

    log::write(recorder.cases(), &mut written).unwrap();
    let events = log::read(Cursor::new(&written)).unwrap();

    assert_eq!(events, log::events(recorder.cases()));
    assert_eq!(events.len(), 10);
    let text = String::from_utf8(written).unwrap();
    assert_eq!(text.lines().count(), 10);
    let first = &events[0];
    assert_eq!(first.case, recorder.cases()[0].id);
    assert_eq!(first.item, "P-101");
    assert_eq!(first.seq, 1);
    assert_eq!(first.activity, "Queue set");
    assert_eq!(first.at, "2025-12-06T05:46:48.000Z");
    assert_eq!(first.at_ms, 1_765_000_008_000);
    let objects: Vec<_> = first
        .objects
        .iter()
        .map(|object| (object.kind.as_str(), object.id.as_str()))
        .collect();
    assert_eq!(
        objects,
        [
            ("item", "P-101"),
            ("row", "P-101"),
            ("table", "Purchase requests")
        ]
    );
    let activities: Vec<_> = events[..3]
        .iter()
        .map(|event| event.activity.as_str())
        .collect();
    assert_eq!(activities, ["Queue set", "File moved", "Text written"]);
    assert!(!text.contains("Alder Labs"));
}
