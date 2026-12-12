use carry::Change;
use carry::memory::{Memory, Recall};
use std::collections::BTreeMap;
use std::{fs, io};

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

fn matched(support: usize) -> Recall {
    Recall::Match {
        changes: edits(),
        support,
    }
}

#[test]
fn support_counts_distinct_items_and_never_recommends_a_seen_one() -> io::Result<()> {
    let mut memory = Memory::default();
    for item in ["A", "A"] {
        memory.remember("studio", item, &facts(), &edits())?;
    }
    assert_eq!(memory.recall("studio", "B", &facts())?, matched(1));
    memory.remember("studio", "B", &facts(), &edits())?;
    assert_eq!(memory.recall("studio", "A", &facts())?, Recall::None);
    assert_eq!(memory.recall("studio", "B", &facts())?, Recall::None);
    assert_eq!(memory.recall("studio", "C", &facts())?, matched(2));
    let mut previous = facts();
    previous.insert("size".into(), "large".into());
    memory.remember("studio", "C", &previous, &edits())?;
    assert_eq!(memory.recall("studio", "C", &facts())?, Recall::None);
    assert_eq!(
        Memory::default().recall("studio", "C", &facts())?,
        Recall::None
    );
    Ok(())
}

#[test]
fn both_scope_and_every_categorical_fact_have_to_match_exactly() -> io::Result<()> {
    let mut memory = Memory::default();
    memory.remember("studio", "A", &facts(), &edits())?;
    assert_eq!(memory.recall("Studio", "B", &facts())?, Recall::None);
    let mut other = facts();
    other.remove("size");
    assert_eq!(memory.recall("studio", "B", &other)?, Recall::None);
    other.insert("size".into(), "Small".into());
    assert_eq!(memory.recall("studio", "B", &other)?, Recall::None);
    other.insert("size".into(), "small".into());
    other.insert("tag".into(), "new".into());
    assert_eq!(memory.recall("studio", "B", &other)?, Recall::None);
    memory.remember("studio", "A", &other, &edits()[..1])?;
    assert_eq!(memory.recall("studio", "B", &facts())?, matched(1));
    Ok(())
}

#[test]
fn a_contradiction_on_the_same_item_cannot_be_voted_away() -> io::Result<()> {
    let mut memory = Memory::default();
    let mut revised = edits();
    revised[1].value = "held".into();
    for changes in [edits(), revised, edits()] {
        memory.remember("studio", "A", &facts(), &changes)?;
    }
    memory.remember("studio", "B", &facts(), &edits())?;
    assert_eq!(memory.recall("studio", "C", &facts())?, Recall::Conflict);
    assert_eq!(memory.recall("studio", "A", &facts())?, Recall::Conflict);
    memory.forget()?;
    assert_eq!(memory.recall("studio", "C", &facts())?, Recall::None);
    Ok(())
}

#[test]
fn a_prefix_or_reordering_is_not_the_same_approved_change() -> io::Result<()> {
    let mut reversed = edits();
    reversed.reverse();
    for other in [edits()[..1].to_vec(), reversed] {
        let mut memory = Memory::default();
        memory.remember("studio", "A", &facts(), &edits())?;
        memory.remember("studio", "B", &facts(), &other)?;
        assert_eq!(memory.recall("studio", "C", &facts())?, Recall::Conflict);
    }
    Ok(())
}

#[test]
fn incomplete_evidence_never_becomes_a_rule() -> io::Result<()> {
    let mut memory = Memory::default();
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
    ] {
        assert!(memory.remember(scope, item, &facts, &changes).is_err());
    }
    assert_eq!(memory.recall("studio", "C", &facts())?, Recall::None);
    memory.remember("studio", "A", &facts(), &edits())?;
    assert!(memory.recall("studio", " ", &facts()).is_err());
    Ok(())
}

#[test]
fn separate_writers_preserve_each_others_examples_conflicts_and_resets() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("memory");
    let mut left = Memory::open(&path)?;
    let mut right = Memory::open(&path)?;
    assert!(!path.exists());
    let fresh = || Memory::open(&path)?.recall("studio", "C", &facts());
    left.remember("studio", "A", &facts(), &edits())?;
    right.remember("studio", "B", &facts(), &edits())?;
    assert_eq!(fresh()?, matched(2));
    left.remember("studio", "A", &facts(), &edits()[..1])?;
    assert_eq!(right.recall("studio", "C", &facts())?, Recall::Conflict);
    assert_eq!(fresh()?, Recall::Conflict);
    right.forget()?;
    assert_eq!(fresh()?, Recall::None);
    left.remember("studio", "D", &facts(), &edits())?;
    assert_eq!(fresh()?, matched(1));
    Ok(())
}

#[test]
fn damaged_or_unrecognized_stores_never_supply_or_overwrite_evidence() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("memory");
    let mut memory = Memory::open(&path)?;
    memory.remember("studio", "A", &facts(), &edits())?;
    let original = fs::read_to_string(&path)?;
    for invalid in [
        "[".to_owned(),
        original.replace("cobalt", ""),
        original.replace("\"kind\"", "\"kind\":\"amber\",\"kind\""),
        original.replace("\"scope\"", "\"extra\":1,\"scope\""),
        original.replace("\"field\"", "\"extra\":1,\"field\""),
    ] {
        fs::write(&path, &invalid)?;
        assert!(Memory::open(&path).is_err());
        assert!(memory.recall("studio", "C", &facts()).is_err());
        assert!(memory.remember("studio", "B", &facts(), &edits()).is_err());
        assert_eq!(fs::read_to_string(&path)?, invalid);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn each_write_replaces_the_snapshot_privately_and_refuses_unsafe_paths() -> io::Result<()> {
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
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    assert!(memory.recall("studio", "C", &facts()).is_err());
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
