#![cfg(any(target_os = "macos", target_os = "linux"))]

use carry_agent::{Adapter, Applied, Change, Outcome};
use carry_desktop::{
    filing::Root,
    preview::{UNREAD, accept_file, suggest_file},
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
    let done = accept_file(shown.offer, &routine, |change| bound(&root, change))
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
    let done = accept_file(shown.offer, &routine, |change| bound(&root, change))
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

    fs::remove_file(&routine)?;
    let result = accept_file(shown.offer, &routine, |change| bound(&root, change)).await;

    assert!(matches!(result, Err(UNREAD)));
    assert_eq!(fs::read(dir.path().join("Imports/Take-23.wav"))?, BYTES);
    assert!(!dir.path().join("Voices/Take-23.wav").exists());
    Ok(())
}
