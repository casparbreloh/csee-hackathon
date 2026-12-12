#![cfg(any(target_os = "macos", target_os = "linux"))]

use carry_agent::operator::{Act, Actuator, Failure, Handled, Hands, Key, Observation, Relocate};
use carry_desktop::{
    actuate::{Actuators, Desk, Guard, Point, Pointer, Spot},
    filing::{Root, inventory},
};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

const SCAN: &[u8] = b"%PDF fictional INVOICE INV-4101 Heron Paper\n";
const OLDER: &[u8] = b"%PDF fictional INVOICE INV-4000 Older\n";

struct Blank;

impl Desk for Blank {
    type Handle = ();

    fn at(&mut self, _: Point) -> Option<Spot<()>> {
        None
    }

    fn focused(&mut self) -> Option<Spot<()>> {
        None
    }

    fn press(&mut self, _: &()) -> Result<bool, Failure> {
        Ok(false)
    }

    fn focus(&mut self, _: &()) -> Result<bool, Failure> {
        Ok(false)
    }

    fn insert(&mut self, _: &(), _: &str) -> Result<bool, Failure> {
        Ok(false)
    }

    fn click(&mut self, _: i32, _: Point) -> Result<bool, Failure> {
        Ok(false)
    }

    fn type_text(&mut self, _: i32, _: &str) -> Result<bool, Failure> {
        Ok(false)
    }

    fn key(&mut self, _: i32, _: Key) -> Result<bool, Failure> {
        Ok(false)
    }

    fn hid(&mut self, _: &Act, _: Option<Point>) -> Result<bool, Failure> {
        Ok(false)
    }
}

struct Still;

impl Pointer for Still {
    fn glide(&mut self, _: Point) {}
    fn click(&mut self, _: Point) {}
    fn typing(&mut self, _: &str, _: Option<Point>) {}
}

struct Paperwork {
    dir: tempfile::TempDir,
}

impl Paperwork {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paperwork = dir.path().join("Paperwork");
        fs::create_dir_all(paperwork.join("Inbox")).unwrap();
        fs::create_dir_all(paperwork.join("Invoices")).unwrap();
        fs::write(paperwork.join("Inbox/Scan-01.pdf"), SCAN).unwrap();
        fs::write(paperwork.join("Invoices/INV-4000.pdf"), OLDER).unwrap();
        fs::write(dir.path().join("outside.pdf"), OLDER).unwrap();
        Self { dir }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join("Paperwork").join(path)
    }

    fn hands(&self) -> Actuators<Blank, Still> {
        Actuators::new(Blank, Still, (1280., 720.), false)
            .filing(Root::open(self.dir.path().join("Paperwork")).unwrap())
    }
}

fn file(from: &str, to: &str) -> Act {
    Act::File {
        file: Relocate {
            from: from.into(),
            to: to.into(),
        },
    }
}

fn frame() -> Observation {
    Observation {
        width: 1280,
        height: 720,
        app: "Finder".into(),
        ..Observation::default()
    }
}

fn refused(handled: Handled) -> String {
    match handled {
        Handled::Refused(why) => why,
        Handled::By(by) => panic!("expected a refusal, got {by}"),
    }
}

fn absent(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err()
}

#[test]
fn a_file_action_renames_and_moves_a_copy_and_reads_it_back() {
    let paperwork = Paperwork::new();
    let mut hands = paperwork.hands();
    let handled = hands
        .perform(
            &file("Inbox/Scan-01.pdf", "Invoices/INV-4101.pdf"),
            &frame(),
        )
        .unwrap();
    assert_eq!(handled, Handled::By(Actuator::Adapter));
    assert!(absent(&paperwork.at("Inbox/Scan-01.pdf")));
    assert_eq!(
        fs::read(paperwork.at("Invoices/INV-4101.pdf")).unwrap(),
        SCAN
    );
    assert_eq!(
        fs::read(paperwork.at("Invoices/INV-4000.pdf")).unwrap(),
        OLDER
    );
}

#[test]
fn a_rename_inside_one_folder_is_filed_too() {
    let paperwork = Paperwork::new();
    let mut hands = paperwork.hands();
    let handled = hands
        .perform(&file("Inbox/Scan-01.pdf", "Inbox/INV-4101.pdf"), &frame())
        .unwrap();
    assert_eq!(handled, Handled::By(Actuator::Adapter));
    assert_eq!(fs::read(paperwork.at("Inbox/INV-4101.pdf")).unwrap(), SCAN);
    assert!(absent(&paperwork.at("Inbox/Scan-01.pdf")));
}

#[test]
fn an_existing_destination_is_never_overwritten() {
    let paperwork = Paperwork::new();
    let mut hands = paperwork.hands();
    let why = refused(
        hands
            .perform(
                &file("Inbox/Scan-01.pdf", "Invoices/INV-4000.pdf"),
                &frame(),
            )
            .unwrap(),
    );
    assert!(why.contains("already exists"), "{why}");
    assert_eq!(fs::read(paperwork.at("Inbox/Scan-01.pdf")).unwrap(), SCAN);
    assert_eq!(
        fs::read(paperwork.at("Invoices/INV-4000.pdf")).unwrap(),
        OLDER
    );
}

#[test]
fn paths_that_leave_the_folder_of_copies_are_refused() {
    let paperwork = Paperwork::new();
    let mut hands = paperwork.hands();
    let outside = paperwork.dir.path().join("outside.pdf");
    for (from, to) in [
        ("../outside.pdf", "Invoices/INV-1.pdf"),
        (outside.to_str().unwrap(), "Invoices/INV-1.pdf"),
        ("Inbox/Scan-01.pdf", "../INV-4101.pdf"),
        ("Inbox/Scan-01.pdf", "Inbox/../../INV-4101.pdf"),
        ("Inbox/Scan-01.pdf", "Invoices/"),
        ("Inbox/Scan-01.pdf", ""),
    ] {
        refused(hands.perform(&file(from, to), &frame()).unwrap());
    }
    assert_eq!(fs::read(paperwork.at("Inbox/Scan-01.pdf")).unwrap(), SCAN);
    assert_eq!(fs::read(&outside).unwrap(), OLDER);
    assert!(absent(&paperwork.dir.path().join("INV-4101.pdf")));
    assert!(absent(&paperwork.at("Invoices/INV-1.pdf")));
}

#[test]
fn a_symlink_is_never_filed_and_a_folder_is_never_moved() {
    let paperwork = Paperwork::new();
    symlink(
        paperwork.dir.path().join("outside.pdf"),
        paperwork.at("Inbox/Link.pdf"),
    )
    .unwrap();
    let mut hands = paperwork.hands();
    let link = refused(
        hands
            .perform(&file("Inbox/Link.pdf", "Invoices/INV-9.pdf"), &frame())
            .unwrap(),
    );
    assert!(link.contains("symlink"), "{link}");
    let folder = refused(
        hands
            .perform(&file("Inbox", "Invoices/Inbox"), &frame())
            .unwrap(),
    );
    assert!(folder.contains("not a regular file"), "{folder}");
    assert!(
        fs::symlink_metadata(paperwork.at("Inbox/Link.pdf"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(paperwork.at("Inbox").is_dir());
}

#[test]
fn a_missing_source_or_destination_folder_is_refused_and_nothing_is_created() {
    let paperwork = Paperwork::new();
    let mut hands = paperwork.hands();
    let source = refused(
        hands
            .perform(&file("Inbox/Scan-09.pdf", "Invoices/INV-9.pdf"), &frame())
            .unwrap(),
    );
    assert!(source.contains("Scan-09.pdf"), "{source}");
    let folder = refused(
        hands
            .perform(&file("Inbox/Scan-01.pdf", "Archive/INV-4101.pdf"), &frame())
            .unwrap(),
    );
    assert!(folder.contains("Archive"), "{folder}");
    assert!(absent(&paperwork.at("Archive")));
    assert_eq!(fs::read(paperwork.at("Inbox/Scan-01.pdf")).unwrap(), SCAN);
}

#[test]
fn without_a_folder_of_copies_the_file_action_is_refused() {
    let paperwork = Paperwork::new();
    let mut hands = Actuators::new(Blank, Still, (1280., 720.), false);
    let why = refused(
        hands
            .perform(
                &file("Inbox/Scan-01.pdf", "Invoices/INV-4101.pdf"),
                &frame(),
            )
            .unwrap(),
    );
    assert!(why.contains("no folder of copies"), "{why}");
    assert_eq!(fs::read(paperwork.at("Inbox/Scan-01.pdf")).unwrap(), SCAN);
}

fn guarded(paperwork: &Paperwork, allowed: Option<Vec<String>>) -> Actuators<Blank, Still> {
    paperwork.hands().guarded(Guard {
        allowed,
        asker: Box::new(|_: &str| panic!("filing a copy never asks")),
        halted: Arc::new(AtomicBool::new(false)),
    })
}

#[test]
fn the_gate_admits_filing_copies_in_a_job_and_keeps_foreground_runs_to_their_apps() {
    let paperwork = Paperwork::new();
    let act = file("Inbox/Scan-01.pdf", "Invoices/INV-4101.pdf");
    let mut job = guarded(&paperwork, None);
    assert_eq!(job.admit(&act, &frame(), None), Ok(()));
    let mut finder = guarded(&paperwork, Some(vec!["Finder".into()]));
    assert_eq!(finder.admit(&act, &frame(), None), Ok(()));
    let mut numbers = guarded(&paperwork, Some(vec!["Numbers".into()]));
    let numbers_frame = Observation {
        app: "Numbers".into(),
        ..frame()
    };
    let why = numbers.admit(&act, &numbers_frame, None).unwrap_err();
    assert!(why.contains("Finder"), "{why}");
}

#[test]
fn the_inventory_lists_every_copy_with_its_text_and_skips_hidden_files_and_packages() {
    let paperwork = Paperwork::new();
    fs::write(paperwork.at(".DS_Store"), b"x").unwrap();
    fs::create_dir_all(paperwork.at("Requests Form.app/Contents/MacOS")).unwrap();
    fs::write(
        paperwork.at("Requests Form.app/Contents/MacOS/RequestsForm"),
        b"x",
    )
    .unwrap();
    fs::write(
        paperwork.at("note.txt"),
        b"R-301\n\nSupplier:   Heron Paper\n",
    )
    .unwrap();
    let lines = inventory(&paperwork.at(""), &|path: &Path| {
        let text = fs::read_to_string(path).ok()?;
        text.starts_with("%PDF")
            .then(|| text.replace("%PDF fictional ", ""))
    });
    assert_eq!(
        lines,
        [
            "Inbox/Scan-01.pdf: INVOICE INV-4101 Heron Paper",
            "Invoices/INV-4000.pdf: INVOICE INV-4000 Older",
            "Requests Form.app",
            "note.txt",
        ]
    );
}
