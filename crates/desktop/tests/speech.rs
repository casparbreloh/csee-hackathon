#![cfg(any(target_os = "linux", target_os = "macos"))]

use carry_desktop::speech::{
    By, Choice, ENGINE_SETTING, HINT_CHARS, HINTS, Hex, Miss, choose, hints, parse, recognize,
    status, table_hints,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tempfile::TempDir;

const REPLY: &str =
    r#"{"version": 6, "status": "transcript", "text": " Set Queue to Vendor review "}"#;

fn fake(dir: &Path, name: &str, transcribe: &str) -> PathBuf {
    let bin = dir.join(name);
    fs::create_dir_all(&bin).unwrap();
    let program = bin.join("hex");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'hex 0.0.0-fake'; exit 0; fi\n\
             echo \"$@\" > \"$(dirname \"$0\")/args\"\n{transcribe}\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

fn replying(dir: &Path) -> PathBuf {
    fake(dir, "replying", &format!("printf '%s' '{REPLY}'"))
}

fn recording(dir: &Path) -> PathBuf {
    let file = dir.join("speech.wav");
    fs::write(&file, b"RIFF fictional").unwrap();
    file
}

fn apple(said: &str) -> impl FnOnce(&Path, Option<&Miss>) -> Result<Option<String>, String> + '_ {
    move |file, _| {
        assert!(file.exists(), "Apple gets the same recording");
        Ok(Some(said.to_owned()))
    }
}

#[test]
fn the_engine_is_a_setting_with_auto_by_default() {
    assert_eq!(ENGINE_SETTING, "SpeechEngine");
    assert_eq!(Choice::setting(None), Choice::Auto);
    assert_eq!(Choice::setting(Some("bogus")), Choice::Auto);
    assert_eq!(Choice::setting(Some(" hex ")), Choice::Hex);
    assert_eq!(Choice::setting(Some("apple")), Choice::Apple);
    for choice in [Choice::Auto, Choice::Hex, Choice::Apple] {
        assert_eq!(Choice::setting(Some(choice.name())), choice);
    }
}

#[test]
fn auto_and_hex_use_hex_when_it_is_installed_and_apple_never_looks() {
    let dir = TempDir::new().unwrap();
    let program = replying(dir.path());
    let found = || Hex::find([dir.path().join("absent/hex"), program.clone()]);

    let auto = choose(Choice::Auto, found).expect("auto finds Hex");
    assert_eq!(auto.program(), program);
    assert_eq!(
        status(Choice::Auto, Some(&auto)),
        "Hex, Apple on-device fallback"
    );
    let forced = choose(Choice::Hex, found).expect("hex finds Hex");
    assert_eq!(
        status(Choice::Hex, Some(&forced)),
        "Hex, Apple on-device fallback"
    );

    let mut looked = false;
    let apple = choose(Choice::Apple, || {
        looked = true;
        found()
    });
    assert!(apple.is_none());
    assert!(!looked, "apple does not even look for Hex");
    assert_eq!(status(Choice::Apple, None), "Apple on-device");
}

#[test]
fn without_hex_auto_and_hex_use_apple_and_say_so() {
    let dir = TempDir::new().unwrap();
    let missing = || Hex::find([dir.path().join("absent/hex")]);
    assert!(choose(Choice::Auto, missing).is_none());
    assert_eq!(status(Choice::Auto, None), "Apple on-device");
    assert!(choose(Choice::Hex, missing).is_none());
    assert_eq!(status(Choice::Hex, None), "Apple on-device · Hex not found");
}

#[test]
fn a_hex_that_is_not_hex_is_not_found() {
    let dir = TempDir::new().unwrap();
    let other = dir.path().join("other/hex");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "#!/bin/sh\necho 'usage: pwn hex' >&2\nexit 2\n").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(Hex::find([other.clone()]).is_none());
    let real = replying(dir.path());
    assert_eq!(Hex::find([other, real.clone()]).unwrap().program(), real);
}

#[test]
fn hex_is_looked_for_in_the_app_then_on_path() {
    let home = Path::new("/Users/fictional");
    let candidates = Hex::candidates(Some(home), Some("/opt/hex/bin:/usr/bin".as_ref()));
    assert_eq!(
        candidates,
        [
            PathBuf::from("/Applications/Hex.app/Contents/MacOS/hex"),
            home.join("Applications/Hex.app/Contents/MacOS/hex"),
            PathBuf::from("/opt/hex/bin/hex"),
            PathBuf::from("/usr/bin/hex"),
        ]
    );
}

#[test]
fn hex_transcribes_the_recording_as_json_with_nothing_else() {
    let dir = TempDir::new().unwrap();
    let hex = Hex::find([replying(dir.path())]).unwrap();
    let file = recording(dir.path());
    let mut ticks = 0;
    let heard = recognize(
        Some(&hex),
        &file,
        || ticks += 1,
        |_, _| -> Result<_, String> { panic!("Apple is not asked when Hex hears") },
    )
    .unwrap();
    assert_eq!(heard.text.as_deref(), Some("Set Queue to Vendor review"));
    assert_eq!(heard.by, By::Hex);
    assert_eq!(heard.missed, None);
    assert_eq!(
        fs::read_to_string(dir.path().join("replying/args")).unwrap(),
        format!("transcribe --json {}\n", file.display())
    );
    assert!(file.exists(), "the caller owns and deletes the recording");
}

#[test]
fn every_hex_miss_falls_back_to_apple_for_the_same_recording() {
    let dir = TempDir::new().unwrap();
    let file = recording(dir.path());
    let cases = [
        (
            "failing",
            "echo 'model-unavailable' >&2; exit 1",
            Miss::Failed(Some(1)),
        ),
        (
            "silent",
            r#"printf '{"status":"error","code":"no-speech"}'; exit 4"#,
            Miss::NoSpeech,
        ),
        (
            "empty",
            r#"printf '{"status":"transcript","text":"  "}'"#,
            Miss::Empty,
        ),
        ("blank", "exit 0", Miss::Empty),
        ("garbled", "echo 7365742051756575", Miss::Unreadable),
    ];
    for (name, script, missed) in cases {
        let hex = Hex::find([fake(dir.path(), name, script)]).unwrap();
        let mut told = None;
        let heard = recognize(
            Some(&hex),
            &file,
            || {},
            |file, miss| {
                told = miss.cloned();
                apple("Set Queue to Purchasing")(file, miss)
            },
        )
        .unwrap();
        assert_eq!(
            told.as_ref(),
            Some(&missed),
            "Apple is told why before it listens: {name}"
        );
        assert_eq!(
            heard.text.as_deref(),
            Some("Set Queue to Purchasing"),
            "{name}"
        );
        assert_eq!(heard.by, By::Apple, "{name}");
        assert_eq!(heard.missed, Some(missed), "{name}");
    }
}

#[test]
fn a_hex_that_vanished_falls_back_to_apple() {
    let dir = TempDir::new().unwrap();
    let program = replying(dir.path());
    let hex = Hex::find([program.clone()]).unwrap();
    fs::remove_file(program).unwrap();
    let heard = recognize(Some(&hex), &recording(dir.path()), || {}, apple("hello")).unwrap();
    assert_eq!(heard.by, By::Apple);
    assert!(matches!(heard.missed, Some(Miss::Missing(_))));
}

#[test]
fn a_slow_hex_is_stopped_and_apple_answers() {
    let dir = TempDir::new().unwrap();
    let hex = Hex::find([fake(dir.path(), "slow", "exec sleep 30")])
        .unwrap()
        .waiting(Duration::from_millis(300));
    let began = Instant::now();
    let mut ticks = 0;
    let heard = recognize(
        Some(&hex),
        &recording(dir.path()),
        || {
            ticks += 1;
            std::thread::sleep(Duration::from_millis(5));
        },
        apple("Set Queue to Vendor review"),
    )
    .unwrap();
    assert_eq!(heard.by, By::Apple);
    assert_eq!(heard.missed, Some(Miss::TimedOut));
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
    assert!(
        ticks > 0,
        "the caller's run loop keeps turning while Hex works"
    );
}

#[test]
fn without_hex_apple_answers_and_its_errors_stay_errors() {
    let dir = TempDir::new().unwrap();
    let file = recording(dir.path());
    let heard = recognize(None, &file, || {}, apple("Set Queue to Vendor review")).unwrap();
    assert_eq!(heard.by, By::Apple);
    assert_eq!(heard.missed, None);
    let failed = recognize(
        None,
        &file,
        || {},
        |_, miss| {
            assert_eq!(miss, None);
            Err("Speech failed".to_owned())
        },
    );
    assert_eq!(failed.err().as_deref(), Some("Speech failed"));
}

#[test]
fn hex_replies_are_read_as_json_transcripts_only() {
    assert_eq!(parse(REPLY), Ok("Set Queue to Vendor review".into()));
    assert_eq!(
        parse(
            "{\n  \"version\": 6,\n  \"status\": \"transcript\",\n  \"text\": \"Set Q to vendor review\"\n}\n"
        ),
        Ok("Set Q to vendor review".into())
    );
    assert_eq!(
        parse(r#"{"status":"transcript","text":""}"#),
        Err(Miss::Empty)
    );
    assert_eq!(
        parse(r#"{"status":"error","code":"no-speech"}"#),
        Err(Miss::NoSpeech)
    );
    assert_eq!(
        parse(r#"{"status":"error","code":"busy"}"#),
        Err(Miss::Unreadable)
    );
    assert_eq!(parse("Set Queue to Vendor review"), Err(Miss::Unreadable));
    assert_eq!(parse(" \n"), Err(Miss::Empty));
}

#[test]
fn misses_say_what_happened_without_the_transcript() {
    assert_eq!(Miss::TimedOut.to_string(), "Hex took too long");
    assert_eq!(Miss::Failed(Some(1)).to_string(), "Hex exited with 1");
    assert_eq!(Miss::NoSpeech.to_string(), "Hex heard no speech");
    assert_eq!(Miss::Empty.to_string(), "Hex heard nothing");
    assert_eq!(Miss::Unreadable.to_string(), "Hex answered something else");
}

fn grid() -> Vec<Vec<String>> {
    [
        ["Request", "Maker", "Category", "Queue", "Amount"],
        [
            "L-500",
            "Moth & Wick",
            "New vendor",
            "Vendor review",
            "1200",
        ],
        ["L-501", "Paper Heron", "New vendor", "", "80"],
        ["L-502", "Quill Lane", "Renewal", "Purchasing", "310"],
        ["L-503", "Fern Atelier", "renewal", "vendor review", "45"],
    ]
    .map(|row| row.map(String::from).to_vec())
    .to_vec()
}

#[test]
fn a_focused_column_hints_its_names_values_and_rows() {
    assert_eq!(
        table_hints(&grid(), "D3:D4"),
        [
            "Request",
            "Maker",
            "Category",
            "Queue",
            "Amount",
            "Vendor review",
            "Purchasing",
            "L-501",
            "L-502"
        ]
    );
}

#[test]
fn whole_rows_hint_the_values_of_every_other_column() {
    assert_eq!(
        table_hints(&grid(), "A2:E3"),
        [
            "Request",
            "Maker",
            "Category",
            "Queue",
            "Amount",
            "Moth & Wick",
            "Paper Heron",
            "Quill Lane",
            "Fern Atelier",
            "New vendor",
            "Renewal",
            "Vendor review",
            "Purchasing",
            "L-500",
            "L-501"
        ]
    );
    assert_eq!(
        table_hints(&grid(), "Z9"),
        ["Request", "Maker", "Category", "Queue", "Amount"],
        "a selection outside the table still hints its names"
    );
    assert!(table_hints(&[], "A1").is_empty());
}

#[test]
fn hints_are_short_unique_words_and_capped() {
    let long = "x".repeat(HINT_CHARS + 1);
    let exact = "y".repeat(HINT_CHARS);
    assert_eq!(
        hints([
            " Queue ",
            "queue",
            "",
            "  ",
            "1200",
            "2026-01-31",
            &long,
            &exact,
            "Vendor review"
        ]),
        ["Queue".to_owned(), exact, "Vendor review".into()]
    );
    let many = (0..HINTS + 20).map(|at| format!("Fictional {at}"));
    let capped = hints(many);
    assert_eq!(capped.len(), HINTS);
    assert_eq!(capped[0], "Fictional 0");
    assert_eq!(HINTS, 100);
}
