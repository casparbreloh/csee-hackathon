#![cfg(any(target_os = "macos", target_os = "linux"))]

use carry_agent::{Adapter, Applied, Change, Outcome};
use carry_desktop::{
    filing::Root,
    preview::{Targets, UNREAD, accept_file, suggest_file},
};
use std::{fs, io, path::Path};

const ROUTINE: &str = include_str!("fixtures/routine-finder.json");
const BYTES: &[u8] = b"Fictional interview take.\n";

fn desk(dir: &Path) -> io::Result<Root> {
    for folder in ["Imports", "Ambience", "Voices"] {
        fs::create_dir(dir.join(folder))?;
    }
    fs::write(dir.join("Imports/Take-23.wav"), BYTES)?;
    Root::open(dir)
}

fn bound(root: &Root, change: &Change) -> io::Result<Box<dyn Adapter<Error = io::Error>>> {
    Ok(Box::new(root.bind(change)?))
}

#[tokio::test]
async fn a_routine_file_move_is_applied_and_read_back_by_the_generic_adapter() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = desk(dir.path())?;
    let routine = dir.path().join("routine.json");
    fs::write(&routine, ROUTINE)?;

    let shown = suggest_file(&routine, |_| true).await.unwrap().unwrap();
    assert_eq!(
        shown.items.concat(),
        r#"Finder · "Take-23.wav" · "Imports" → "Voices""#
    );
    let mut targets = Targets::bind(shown.offer.changes(), |change| bound(&root, change))?;
    let done = accept_file(shown.offer, &routine, |change| targets.take(change))
        .await
        .unwrap();
    assert!(matches!(
        done.applied[..],
        [Applied::Outcome(Outcome::Verified)]
    ));
    assert_eq!(done.receipt().title, "Verified in Finder");
    assert!(!dir.path().join("Imports/Take-23.wav").exists());
    assert_eq!(fs::read(dir.path().join("Voices/Take-23.wav"))?, BYTES);
    Ok(())
}

#[tokio::test]
async fn a_routine_file_move_into_an_occupied_name_moves_nothing() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = desk(dir.path())?;
    fs::write(dir.path().join("Voices/Take-23.wav"), b"occupied")?;
    let routine = dir.path().join("routine.json");
    fs::write(&routine, ROUTINE)?;

    let shown = suggest_file(&routine, |_| true).await.unwrap().unwrap();
    let mut targets = Targets::bind(shown.offer.changes(), |change| bound(&root, change))?;
    let done = accept_file(shown.offer, &routine, |change| targets.take(change))
        .await
        .unwrap();
    assert!(matches!(
        done.applied[..],
        [Applied::Outcome(Outcome::ContextChanged)]
    ));
    assert_eq!(fs::read(dir.path().join("Imports/Take-23.wav"))?, BYTES);
    assert_eq!(
        fs::read(dir.path().join("Voices/Take-23.wav"))?,
        b"occupied"
    );
    Ok(())
}

#[tokio::test]
async fn a_disappearing_routine_file_prevents_the_previewed_move() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = desk(dir.path())?;
    let routine = dir.path().join("routine.json");
    fs::write(&routine, ROUTINE)?;
    let shown = suggest_file(&routine, |_| true).await.unwrap().unwrap();

    let mut targets = Targets::bind(shown.offer.changes(), |change| bound(&root, change))?;
    fs::remove_file(&routine)?;
    let result = accept_file(shown.offer, &routine, |change| targets.take(change)).await;

    assert!(matches!(result, Err(UNREAD)));
    assert_eq!(fs::read(dir.path().join("Imports/Take-23.wav"))?, BYTES);
    assert!(!dir.path().join("Voices/Take-23.wav").exists());
    Ok(())
}

#[tokio::test]
async fn tab_cannot_move_a_changed_file_or_a_replacement_with_identical_bytes() -> io::Result<()> {
    for replace in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = desk(dir.path())?;
        let routine = dir.path().join("routine.json");
        fs::write(&routine, ROUTINE)?;
        let shown = suggest_file(&routine, |_| true).await.unwrap().unwrap();
        let mut targets = Targets::bind(shown.offer.changes(), |change| bound(&root, change))?;
        let source = dir.path().join("Imports/Take-23.wav");
        let edited = b"Fictional interview edit.\n";
        if replace {
            let other = dir.path().join("Other.wav");
            fs::write(&other, BYTES)?;
            fs::rename(other, &source)?;
        } else {
            fs::write(&source, edited)?;
        }
        let done = accept_file(shown.offer, &routine, |change| targets.take(change))
            .await
            .unwrap();
        assert!(
            matches!(
                done.applied[..],
                [Applied::Outcome(Outcome::ContextChanged)]
            ),
            "replace={replace}: {:?}",
            done.applied
        );
        assert_eq!(fs::read(&source)?, if replace { BYTES } else { edited });
        assert!(!dir.path().join("Voices/Take-23.wav").exists());
    }
    Ok(())
}

struct Earlier;

impl Adapter for Earlier {
    type Error = io::Error;

    fn current(&mut self, _: &Change) -> io::Result<bool> {
        Ok(true)
    }

    fn apply(&mut self, _: &Change) -> io::Result<bool> {
        panic!("a stale file must block all earlier writes")
    }

    fn holds(&mut self, _: &Change) -> io::Result<bool> {
        panic!("no writes to verify")
    }
}

#[tokio::test]
async fn a_stale_companion_file_blocks_the_table_and_form_before_either_write() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    for folder in ["Intake", "Review"] {
        fs::create_dir(dir.path().join(folder))?;
    }
    let source = dir.path().join("Intake/R2.pdf");
    fs::write(&source, BYTES)?;
    let root = Root::open(dir.path())?;
    let routine = dir.path().join("routine.json");
    fs::write(
        &routine,
        include_bytes!("../../agent/tests/fixtures/routine-preview.json"),
    )?;
    let shown = suggest_file(&routine, |_| true).await.unwrap().unwrap();
    let build = |change: &Change| {
        if matches!(change.target, carry_agent::Target::File { .. }) {
            bound(&root, change)
        } else {
            Ok(Box::new(Earlier) as Box<dyn Adapter<Error = io::Error>>)
        }
    };
    let mut targets = Targets::bind(shown.offer.changes(), build)?;
    fs::write(&source, b"A different document")?;
    let done = accept_file(shown.offer, &routine, |change| targets.take(change))
        .await
        .unwrap();
    assert!(matches!(
        done.applied[..],
        [
            Applied::Skipped,
            Applied::Skipped,
            Applied::Outcome(Outcome::ContextChanged)
        ]
    ));
    assert_eq!(fs::read(source)?, b"A different document");
    Ok(())
}

#[tokio::test]
async fn a_disagreement_at_the_first_target_invalidates_the_entire_binding() {
    let source = include_bytes!("../../agent/tests/fixtures/routine-preview.json");
    let shown = carry_desktop::preview::suggest(async || Ok(source.to_vec()), |_| true)
        .await
        .unwrap()
        .unwrap();
    let changes = shown.offer.changes();
    let mut targets = Targets::bind(changes, |c| Ok::<_, io::Error>(c.summary.clone())).unwrap();
    assert!(targets.take(&changes[1]).is_err());
    assert!(targets.take(&changes[1]).is_err());
    assert!(targets.take(&changes[2]).is_err());
}
