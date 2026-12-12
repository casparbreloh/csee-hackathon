#![cfg(any(target_os = "macos", target_os = "linux"))]

use carry_agent::{Adapter, Applied, Change, Outcome, Proposal, Target, execute};
use carry_desktop::filing::{Move, Root};
use std::{
    fs,
    io::{ErrorKind, Result},
    os::unix::fs::{MetadataExt, symlink},
    path::{Path, PathBuf},
};

const TAKE: &str = include_str!("fixtures/finder-take.json");
const LEASE: &str = include_str!("fixtures/finder-lease.json");
const BYTES: &[u8] = b"Fictional sample bytes for a file move.\n";

fn scenario(source: &str) -> Change {
    let Proposal::Offer(plan) = Proposal::from_json(source.as_bytes()).unwrap() else {
        panic!("the scenario must offer a change");
    };
    let [change] = <[Change; 1]>::try_from(plan.changes).unwrap();
    change
}

fn moved(name: &str, from: &str, to: &str) -> Change {
    Change {
        app: "Finder".into(),
        summary: format!("Move {name} to {to}"),
        target: Target::File {
            name: name.into(),
            from: from.into(),
            to: to.into(),
        },
    }
}

fn parts(change: &Change) -> (&str, &str, &str) {
    let Target::File { name, from, to } = &change.target else {
        panic!("not a file move");
    };
    (name, from, to)
}

struct Desk {
    dir: tempfile::TempDir,
    root: Root,
}

impl Desk {
    fn new(folders: &[&str]) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("root"))?;
        for folder in folders {
            fs::create_dir_all(dir.path().join("root").join(folder))?;
        }
        let root = Root::open(dir.path().join("root"))?;
        Ok(Self { dir, root })
    }

    fn with(change: &Change) -> Result<Self> {
        let (name, from, to) = parts(change);
        let desk = Self::new(&[from, to])?;
        fs::write(desk.at(from).join(name), BYTES)?;
        Ok(desk)
    }

    fn at(&self, folder: &str) -> PathBuf {
        self.dir.path().join("root").join(folder)
    }

    fn outside(&self) -> PathBuf {
        self.dir.path().join("outside")
    }

    fn bind(&self, change: &Change) -> Result<Move> {
        self.root.bind(change)
    }
}

fn run(adapter: &mut Move, change: &Change) -> Vec<Applied<std::io::Error>> {
    execute(&mut [(change, adapter as &mut dyn Adapter<Error = _>)])
}

fn verified(applied: &[Applied<std::io::Error>]) -> bool {
    matches!(applied, [Applied::Outcome(Outcome::Verified)])
}

fn absent(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

#[test]
fn each_scenario_moves_its_own_file_between_its_own_folders() -> Result<()> {
    for source in [TAKE, LEASE] {
        let change = scenario(source);
        let (name, from, to) = parts(&change);
        let desk = Desk::with(&change)?;
        let inode = desk.at(from).join(name).metadata()?.ino();
        let mut adapter = desk.bind(&change)?;
        assert!(verified(&run(&mut adapter, &change)), "{name}");
        assert!(absent(&desk.at(from).join(name)));
        assert_eq!(desk.at(to).join(name).metadata()?.ino(), inode);
        assert_eq!(fs::read(desk.at(to).join(name))?, BYTES);
    }
    Ok(())
}

#[test]
fn a_move_checks_the_live_offer_only_after_the_final_file_read() -> Result<()> {
    let change = scenario(TAKE);
    let desk = Desk::with(&change)?;
    let mut adapter = desk.bind(&change)?;
    let mut checks = 0;
    let mut expired = || {
        checks += 1;
        false
    };
    assert!(!adapter.apply_if(&change, &mut expired)?);
    let file = adapter.source().join(adapter.name());
    assert_eq!(fs::read(&file)?, BYTES);
    assert!(absent(&adapter.destination().join(adapter.name())));
    fs::write(file, b"changed")?;
    assert!(!adapter.apply_if(&change, &mut expired)?);
    assert_eq!(checks, 1);
    Ok(())
}

#[test]
fn a_move_bound_to_one_change_refuses_any_other() -> Result<()> {
    let take = scenario(TAKE);
    let desk = Desk::with(&take)?;
    let mut adapter = desk.bind(&take)?;
    for other in [
        moved("Take-24.wav", "Imports", "Voices"),
        moved("Take-23.wav", "Imports", "Ambience"),
        moved("Take-23.wav", "Voices", "Imports"),
        scenario(LEASE),
    ] {
        assert!(adapter.current(&other).is_err());
        assert!(adapter.apply(&other).is_err());
        assert!(adapter.holds(&other).is_err());
    }
    assert_eq!(fs::read(desk.at("Imports/Take-23.wav"))?, BYTES);
    Ok(())
}

#[test]
fn names_and_folders_that_leave_the_root_are_refused() -> Result<()> {
    let desk = Desk::new(&["Imports", "Voices"])?;
    fs::create_dir(desk.outside())?;
    fs::write(desk.at("Imports").join("Take-23.wav"), BYTES)?;
    fs::write(desk.outside().join("Take-23.wav"), BYTES)?;
    for change in [
        moved("../Take-23.wav", "Imports", "Voices"),
        moved("Imports/Take-23.wav", "", "Voices"),
        moved("..", "Imports", "Voices"),
        moved(".", "Imports", "Voices"),
        moved("", "Imports", "Voices"),
        moved("Take-23.wav", "../outside", "Voices"),
        moved("Take-23.wav", "Imports", "../outside"),
        moved("Take-23.wav", "Imports", "Voices/.."),
        moved("Take-23.wav", "Imports", "/tmp"),
        moved("Take-23.wav", "/Imports", "Voices"),
        moved("Take-23.wav", "Imports/./", "Voices"),
        moved("Take-23.wav", "Imports", "Imports"),
    ] {
        assert!(desk.bind(&change).is_err(), "{:?}", change.target);
    }
    assert_eq!(fs::read(desk.at("Imports/Take-23.wav"))?, BYTES);
    assert_eq!(fs::read(desk.outside().join("Take-23.wav"))?, BYTES);
    Ok(())
}

#[test]
fn symlinks_on_the_way_are_refused() -> Result<()> {
    let desk = Desk::new(&["Imports", "Voices", "Real"])?;
    fs::create_dir(desk.outside())?;
    fs::write(desk.outside().join("Take-23.wav"), BYTES)?;
    fs::write(desk.at("Real").join("Take-23.wav"), BYTES)?;
    symlink(desk.outside(), desk.at("Away"))?;
    symlink(desk.at("Real"), desk.at("Alias"))?;
    symlink(
        desk.outside().join("Take-23.wav"),
        desk.at("Imports/Take-23.wav"),
    )?;
    for change in [
        moved("Take-23.wav", "Away", "Voices"),
        moved("Take-23.wav", "Alias", "Voices"),
        moved("Take-23.wav", "Real", "Away"),
        moved("Take-23.wav", "Real", "Alias"),
        moved("Take-23.wav", "Imports", "Voices"),
    ] {
        assert!(desk.bind(&change).is_err(), "{:?}", change.target);
    }
    assert_eq!(fs::read(desk.outside().join("Take-23.wav"))?, BYTES);
    assert_eq!(fs::read(desk.at("Real/Take-23.wav"))?, BYTES);
    assert!(absent(&desk.at("Voices/Take-23.wav")));
    assert!(absent(&desk.outside().join("Voices")));
    Ok(())
}

#[test]
fn only_an_existing_regular_file_can_be_bound() -> Result<()> {
    let desk = Desk::new(&["Imports", "Voices", "Imports/Takes"])?;
    assert!(
        desk.bind(&moved("Take-23.wav", "Imports", "Voices"))
            .is_err()
    );
    assert!(desk.bind(&moved("Takes", "Imports", "Voices")).is_err());
    assert!(
        desk.bind(&moved("Take-23.wav", "Missing", "Voices"))
            .is_err()
    );
    fs::write(desk.at("Imports/Take-23.wav"), BYTES)?;
    assert!(
        desk.bind(&moved("Take-23.wav", "Imports", "Missing"))
            .is_err()
    );
    assert!(
        desk.bind(&moved("Take-23.wav", "Imports", "Voices"))
            .is_ok()
    );
    Ok(())
}

#[test]
fn content_edited_after_the_offer_stops_the_move() -> Result<()> {
    let change = scenario(LEASE);
    let desk = Desk::with(&change)?;
    let source = desk.at("Inbox/Contracts/Lease 14 Elm St.pdf");
    let mut adapter = desk.bind(&change)?;
    assert!(adapter.current(&change)?);
    let mut edited = BYTES.to_vec();
    edited[0] = b'f';
    fs::write(&source, &edited)?;
    assert!(!adapter.current(&change)?);
    assert!(!adapter.apply(&change)?);
    fs::write(&source, [BYTES, b"more"].concat())?;
    assert!(matches!(
        run(&mut adapter, &change)[..],
        [Applied::Outcome(Outcome::ContextChanged)]
    ));
    assert!(absent(&desk.at("Signed/2026/Lease 14 Elm St.pdf")));
    fs::write(&source, BYTES)?;
    assert!(verified(&run(&mut adapter, &change)));
    Ok(())
}

#[test]
fn occupied_names_block_readiness_and_survive_apply() -> Result<()> {
    let change = scenario(TAKE);
    let desk = Desk::with(&change)?;
    let mut adapter = desk.bind(&change)?;
    let target = desk.at("Voices/Take-23.wav");
    fs::write(&target, b"occupied")?;
    assert!(!adapter.current(&change)?);
    assert!(!adapter.apply(&change)?);
    assert_eq!(fs::read(&target)?, b"occupied");
    fs::remove_file(&target)?;
    symlink("missing", &target)?;
    assert!(!adapter.current(&change)?);
    assert!(!adapter.apply(&change)?);
    assert_eq!(fs::read_link(target)?, Path::new("missing"));
    Ok(())
}

#[test]
fn only_the_original_folders_are_ready() -> Result<()> {
    for folder in ["Voices", "Imports"] {
        let change = scenario(TAKE);
        let desk = Desk::with(&change)?;
        let mut adapter = desk.bind(&change)?;
        let original = desk.at("original");
        fs::rename(desk.at(folder), &original)?;
        assert!(!adapter.current(&change)?);
        symlink(&original, desk.at(folder))?;
        assert!(!adapter.current(&change)?);
        fs::remove_file(desk.at(folder))?;
        fs::create_dir(desk.at(folder))?;
        if folder == "Imports" {
            fs::copy(original.join("Take-23.wav"), desk.at("Imports/Take-23.wav"))?;
        }
        assert!(!adapter.current(&change)?);
        assert!(!adapter.apply(&change)?);
        assert!(absent(&desk.at("Voices/Take-23.wav")));
    }
    Ok(())
}

#[test]
fn equal_bytes_do_not_authorize_a_different_file() -> Result<()> {
    let change = scenario(TAKE);
    let desk = Desk::with(&change)?;
    let mut adapter = desk.bind(&change)?;
    let source = desk.at("Imports/Take-23.wav");
    let original = desk.at("original");
    assert!(adapter.current(&change)?);
    fs::rename(&source, &original)?;
    fs::copy(&original, &source)?;
    assert!(!adapter.current(&change)?);
    assert!(!adapter.apply(&change)?);
    assert!(absent(&desk.at("Voices/Take-23.wav")));
    Ok(())
}

#[test]
fn readback_requires_the_moved_file_and_an_absent_source_entry() -> Result<()> {
    let change = scenario(LEASE);
    let desk = Desk::with(&change)?;
    let mut adapter = desk.bind(&change)?;
    let source = desk.at("Inbox/Contracts/Lease 14 Elm St.pdf");
    let target = desk.at("Signed/2026/Lease 14 Elm St.pdf");
    assert!(adapter.current(&change)?);
    assert!(adapter.apply(&change)?);
    assert!(adapter.holds(&change)?);
    symlink("missing", &source)?;
    assert!(!adapter.holds(&change)?);
    fs::remove_file(&source)?;
    fs::write(&target, [BYTES, b"extra"].concat())?;
    assert!(!adapter.holds(&change)?);
    fs::write(&target, b"edited")?;
    assert!(!adapter.holds(&change)?);
    fs::remove_file(&target)?;
    fs::write(&target, BYTES)?;
    assert!(!adapter.holds(&change)?);
    Ok(())
}

#[test]
fn a_second_apply_after_success_moves_nothing() -> Result<()> {
    let change = scenario(TAKE);
    let desk = Desk::with(&change)?;
    let mut adapter = desk.bind(&change)?;
    assert!(verified(&run(&mut adapter, &change)));
    assert!(!adapter.current(&change)?);
    assert!(!adapter.apply(&change)?);
    assert!(adapter.holds(&change)?);
    Ok(())
}

#[test]
fn the_bound_file_is_recognized_only_where_it_is_now() -> Result<()> {
    let change = scenario(LEASE);
    let desk = Desk::with(&change)?;
    let mut adapter = desk.bind(&change)?;
    let source = desk.at("Inbox/Contracts/Lease 14 Elm St.pdf");
    let target = desk.at("Signed/2026/Lease 14 Elm St.pdf");
    let copy = desk.at("Inbox/Copy.pdf");
    let link = desk.at("Inbox/Link.pdf");
    fs::copy(&source, &copy)?;
    symlink(&source, &link)?;
    assert!(adapter.is_at(&source));
    assert!(!adapter.is_at(&target));
    assert!(!adapter.is_at(&copy));
    assert!(!adapter.is_at(&link));
    assert!(verified(&run(&mut adapter, &change)));
    assert!(adapter.is_at(&target));
    assert!(!adapter.is_at(&source));
    Ok(())
}
