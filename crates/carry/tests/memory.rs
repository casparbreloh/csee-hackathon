mod support;

use carry::{Agent, Change, Cue, Decision, Observation, memory::Memory};
use std::collections::BTreeMap;
use std::{fs, io};
use support::Form;

fn facts() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("kind".into(), "cobalt".into()),
        ("size".into(), "small".into()),
    ])
}

fn edits() -> Vec<Change> {
    [("tray", "blue"), ("state", "sorted")]
        .map(|(field, value)| Change {
            field: field.into(),
            value: value.into(),
        })
        .into()
}

fn current() -> Form {
    Form {
        view: Observation {
            scope: "studio".into(),
            item: "C".into(),
            revision: "sheet".into(),
            facts: facts(),
            fields: edits()
                .into_iter()
                .map(|c| (c.field, String::new()))
                .collect(),
        },
        focus: "tray".into(),
        manual: false,
        committed: None,
    }
}

#[tokio::test]
async fn only_distinct_examples_with_the_same_scope_and_facts_support_new_work() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("memory");
    let mut left = Memory::open(&path)?;
    let mut right = Memory::open(&path)?;
    let mut agent = Agent::new(Memory::open(&path)?);
    assert!(!path.exists());
    for writer in [&mut left, &mut right] {
        writer.remember("studio", "A", &facts(), &edits())?;
    }
    assert!(matches!(
        agent.consider(current(), Cue::Focus).await,
        Decision::Quiet(_)
    ));
    right.remember("studio", "B", &facts(), &edits())?;
    let mut previous = facts();
    previous.insert("size".into(), "large".into());
    left.remember("studio", "D", &previous, &edits())?;
    let mut missing = facts();
    missing.remove("size");
    let mut changed = facts();
    changed.insert("size".into(), "Small".into());
    let mut extra = facts();
    extra.insert("tag".into(), "new".into());
    for (scope, item, facts) in [
        ("studio", "A", facts()),
        ("studio", "D", facts()),
        ("Studio", "C", facts()),
        ("studio", "C", missing),
        ("studio", "C", changed),
        ("studio", "C", extra),
    ] {
        let mut other = current();
        other.view.scope = scope.into();
        other.view.item = item.into();
        other.view.facts = facts;
        assert!(matches!(
            agent.consider(other, Cue::Focus).await,
            Decision::Quiet(_)
        ));
    }
    let Decision::Offer(review) = agent.consider(current(), Cue::Focus).await else {
        panic!()
    };
    assert_eq!(review.runs(), 2);
    assert_eq!(review.changes(), edits());
    Ok(())
}

#[tokio::test]
async fn a_disputed_step_order_or_value_blocks_reuse_until_forgotten() -> io::Result<()> {
    let mut reversed = edits();
    reversed.reverse();
    let mut revised = edits();
    revised[1].value = "held".into();
    for other in [edits()[..1].to_vec(), reversed, revised] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("memory");
        let mut left = Memory::open(&path)?;
        let mut right = Memory::open(&path)?;
        left.remember("studio", "A", &facts(), &edits())?;
        right.remember("studio", "B", &facts(), &edits())?;
        left.remember("studio", "A", &facts(), &other)?;
        left.remember("studio", "A", &facts(), &edits())?;
        let mut agent = Agent::new(right);
        assert!(matches!(
            agent.consider(current(), Cue::Focus).await,
            Decision::Quiet(_)
        ));
        agent.forget()?;
        left.remember("studio", "D", &facts(), &edits())?;
        assert!(matches!(
            agent.consider(current(), Cue::Focus).await,
            Decision::Quiet(_)
        ));
        left.remember("studio", "E", &facts(), &edits())?;
        assert!(matches!(
            agent.consider(current(), Cue::Focus).await,
            Decision::Offer(_)
        ));
    }
    Ok(())
}

#[test]
fn incomplete_private_or_ambiguous_evidence_is_never_saved() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("memory");
    let mut memory = Memory::open(&path)?;
    let private = BTreeMap::from([("One-time password".into(), "fictional".into())]);
    let mut duplicate = facts();
    duplicate.insert("Kind:".into(), "cobalt".into());
    let nameless = BTreeMap::from([(":".into(), "cobalt".into())]);
    let mut sensitive = edits();
    sensitive[0].field = "PINCode".into();
    let mut ambiguous = edits();
    ambiguous[1].field = "TRAY:".into();
    let mut blank = edits();
    blank[0].field.clear();
    let missing = BTreeMap::from([("kind".into(), " ".into())]);
    for (scope, item, facts, changes) in [
        (" ", "A", facts(), edits()),
        ("studio", "", facts(), edits()),
        ("studio", "A", BTreeMap::new(), edits()),
        ("studio", "A", missing, edits()),
        ("studio", "A", facts(), Vec::new()),
        ("studio", "A", facts(), blank),
        ("studio", "A", private, edits()),
        ("studio", "A", duplicate, edits()),
        ("studio", "A", nameless, edits()),
        ("studio", "A", facts(), sensitive),
        ("studio", "A", facts(), ambiguous),
    ] {
        assert!(memory.remember(scope, item, &facts, &changes).is_err());
        assert!(!path.exists());
    }
    Ok(())
}

#[tokio::test]
async fn damaged_or_unrecognized_stores_never_supply_or_overwrite_evidence() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("memory");
    let mut memory = Memory::open(&path)?;
    memory.remember("studio", "A", &facts(), &edits())?;
    let original = fs::read_to_string(&path)?;
    let mut agent = Agent::new(Memory::open(&path)?);
    for invalid in [
        "[".to_owned(),
        original.replace("cobalt", ""),
        original.replace("\"kind\"", "\"kind\":\"amber\",\"kind\""),
        original.replace("\"scope\"", "\"extra\":1,\"scope\""),
        original.replace("\"field\"", "\"extra\":1,\"field\""),
    ] {
        fs::write(&path, &invalid)?;
        assert!(Memory::open(&path).is_err());
        assert!(matches!(
            agent.consider(current(), Cue::Focus).await,
            Decision::Failed(_)
        ));
        assert!(memory.remember("studio", "B", &facts(), &edits()).is_err());
        assert_eq!(fs::read_to_string(&path)?, invalid);
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn each_write_replaces_the_snapshot_privately_and_refuses_unsafe_paths() -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("memory");
    let mut memory = Memory::open(&path)?;
    memory.remember("studio", "A", &facts(), &edits())?;
    let first = fs::File::open(&path)?;
    let original = fs::read_to_string(&path)?;
    memory.remember("studio", "B", &facts(), &edits())?;
    assert_eq!(io::read_to_string(first)?, original);
    assert_ne!(fs::read_to_string(&path)?, original);
    assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
    let link = dir.path().join("link");
    symlink(&path, &link)?;
    assert!(Memory::open(&link).is_err());
    fs::remove_file(&link)?;
    fs::hard_link(&path, &link)?;
    assert!(Memory::open(&path).is_err());
    fs::remove_file(&link)?;
    let mut agent = Agent::new(Memory::open(&path)?);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    assert!(matches!(
        agent.consider(current(), Cue::Focus).await,
        Decision::Failed(_)
    ));
    assert!(Memory::open(&path).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_redirected_writer_lock_cannot_create_an_unrelated_file() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("memory");
    let unrelated = dir.path().join("unrelated");
    std::os::unix::fs::symlink(&unrelated, path.with_added_extension("lock"))?;
    let mut memory = Memory::open(&path)?;
    assert!(memory.remember("studio", "A", &facts(), &edits()).is_err());
    assert!(!unrelated.exists());
    assert!(!path.exists());
    Ok(())
}
