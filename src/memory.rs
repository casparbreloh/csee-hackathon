use crate::Change;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{self, Path, PathBuf};
use tempfile::NamedTempFile;

#[derive(Default)]
pub struct Memory {
    path: Option<PathBuf>,
    session: Vec<Example>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Recall {
    None,
    Conflict,
    Match {
        changes: Vec<Change>,
        support: usize,
    },
}

#[derive(PartialEq, Eq)]
pub(crate) struct Candidate {
    pub changes: Option<Vec<Change>>,
    pub examples: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Example {
    scope: String,
    item: String,
    facts: BTreeMap<String, String>,
    changes: Vec<Change>,
}

impl Example {
    fn valid(&self) -> bool {
        let present = |s: &str| !s.trim().is_empty();
        present(&self.scope)
            && present(&self.item)
            && !self.facts.is_empty()
            && self.facts.iter().all(|(k, v)| present(k) && present(v))
            && !self.changes.is_empty()
            && self
                .changes
                .iter()
                .all(|c| present(&c.field) && present(&c.value))
    }
}

impl Memory {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path::absolute(path)?;
        load(&path)?;
        Ok(Self {
            path: Some(path),
            session: Vec::new(),
        })
    }

    pub fn remember(
        &mut self,
        scope: &str,
        item: &str,
        facts: &BTreeMap<String, String>,
        changes: &[Change],
    ) -> io::Result<()> {
        let example = Example {
            scope: scope.into(),
            item: item.into(),
            facts: facts.clone(),
            changes: changes.to_vec(),
        };
        if !example.valid() {
            return Err(ErrorKind::InvalidInput.into());
        }
        self.update(|examples| {
            if !examples.contains(&example) {
                examples.push(example);
            }
        })
    }

    pub fn recall(
        &self,
        scope: &str,
        item: &str,
        facts: &BTreeMap<String, String>,
    ) -> io::Result<Recall> {
        if item.trim().is_empty() {
            return Err(ErrorKind::InvalidInput.into());
        }
        let stored = self.examples()?;
        Ok(exact(&stored, scope, item, facts))
    }

    pub(crate) fn plan(
        &self,
        before: &crate::Observation,
        semantic: Option<&str>,
    ) -> io::Result<Plan> {
        let examples = self.examples()?;
        Ok(generalize(&examples, before, semantic))
    }

    fn examples(&self) -> io::Result<std::borrow::Cow<'_, [Example]>> {
        match &self.path {
            Some(path) => Ok(std::borrow::Cow::Owned(load(path)?)),
            None => Ok(std::borrow::Cow::Borrowed(&self.session)),
        }
    }

    pub fn forget(&mut self) -> io::Result<()> {
        self.update(Vec::clear)
    }

    fn update(&mut self, edit: impl FnOnce(&mut Vec<Example>)) -> io::Result<()> {
        let Some(path) = &self.path else {
            edit(&mut self.session);
            return Ok(());
        };
        let lock_path = path.with_added_extension("lock");
        let mut options = File::options();
        #[cfg(unix)]
        options.mode(0o600);
        let lock = options
            .write(true)
            .create(!private_file_exists(&lock_path)?)
            .truncate(false)
            .open(lock_path)?;
        lock.lock()?;
        let mut examples = load(path)?;
        edit(&mut examples);
        let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
        let mut next = NamedTempFile::new_in(parent)?;
        next.write_all(&serde_json::to_vec(&examples)?)?;
        next.as_file().sync_all()?;
        next.persist(path)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}

fn private_file_exists(path: &Path) -> io::Result<bool> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if !metadata.is_file() {
        return Err(ErrorKind::InvalidData.into());
    }
    #[cfg(unix)]
    if metadata.mode() & 0o077 != 0 || metadata.nlink() != 1 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(true)
}

fn load(path: &Path) -> io::Result<Vec<Example>> {
    if !private_file_exists(path)? {
        return Ok(Vec::new());
    }
    let bytes = fs::read(path)?;
    let examples: Vec<Example> =
        serde_json::from_slice(&bytes).map_err(|_| ErrorKind::InvalidData)?;
    if !examples.iter().all(Example::valid) || serde_json::to_vec(&examples)? != bytes {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(examples)
}

fn exact(
    examples: &[Example],
    scope: &str,
    item: &str,
    facts: &BTreeMap<String, String>,
) -> Recall {
    let mut matches = examples
        .iter()
        .filter(|e| e.scope == scope && &e.facts == facts);
    let Some(first) = matches.next() else {
        return Recall::None;
    };
    let mut items = BTreeSet::from([first.item.as_str()]);
    for example in matches {
        if example.changes != first.changes {
            return Recall::Conflict;
        }
        items.insert(&example.item);
    }
    if examples.iter().any(|e| e.scope == scope && e.item == item) {
        return Recall::None;
    }
    Recall::Match {
        changes: first.changes.clone(),
        support: items.len(),
    }
}

pub(crate) enum Plan {
    Quiet,
    Local(Vec<Change>, usize),
    Select(Vec<Candidate>),
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Value<'a> {
    Copy(&'a str),
    Fixed(&'a str),
}

fn generalize(examples: &[Example], before: &crate::Observation, semantic: Option<&str>) -> Plan {
    let mut groups = BTreeMap::<_, BTreeMap<_, _>>::new();
    let label = semantic.filter(|name| before.facts.contains_key(*name));
    for (time, e) in examples
        .iter()
        .enumerate()
        .filter(|(_, e)| e.scope == before.scope)
    {
        if e.item == before.item {
            return Plan::Quiet;
        }
        if !e.facts.keys().eq(before.facts.keys()) {
            continue;
        }
        let mut pattern = Vec::new();
        let mut inputs = BTreeSet::new();
        for change in &e.changes {
            let mut matching = e
                .facts
                .iter()
                .filter(|(k, v)| Some(k.as_str()) != label && **v == change.value);
            let value = match (matching.next(), matching.next()) {
                (Some((name, _)), None) => {
                    inputs.insert(name.as_str());
                    Value::Copy(name)
                }
                _ => Value::Fixed(&change.value),
            };
            pattern.push((change.field.as_str(), value));
        }
        if e.facts.iter().any(|(k, v)| {
            Some(k.as_str()) != label && !inputs.contains(k.as_str()) && before.facts[k] != *v
        }) {
            continue;
        }
        let group = groups.entry(pattern).or_default();
        group.insert(&e.item, (time, e));
    }
    if label.is_none() && groups.len() != 1 {
        return Plan::Quiet;
    }
    let mut candidates = Vec::new();
    let mut owners = BTreeMap::new();
    let mut disputed = BTreeSet::new();
    for (i, (pattern, items)) in groups.into_iter().enumerate() {
        let mut edits = Vec::new();
        let mut supported = items.len() >= 2;
        for (field, source) in pattern {
            let value = match source {
                Value::Fixed(s) => s,
                Value::Copy(k) => {
                    let current = &before.facts[k];
                    let mut values = items.values().map(|(_, e)| &e.facts[k]);
                    let first = values.next();
                    supported &= first == Some(current) || values.any(|v| Some(v) != first);
                    current
                }
            };
            edits.push(Change {
                field: field.into(),
                value: value.into(),
            });
        }
        let Some(k) = label else {
            return if supported && before.permits(&edits) {
                Plan::Local(edits, items.len())
            } else {
                Plan::Quiet
            };
        };
        let mut recent: Vec<_> = items.into_values().collect();
        recent.sort_unstable_by_key(|(time, _)| std::cmp::Reverse(*time));
        let descriptions: Vec<_> = recent
            .into_iter()
            .map(|(_, e)| e.facts[k].clone())
            .collect();
        for s in &descriptions {
            if !crate::text::visible(s) {
                return Plan::Quiet;
            }
            if let Some(old) = owners.insert(s.clone(), i)
                && old != i
            {
                disputed.extend([old, i]);
            }
        }
        supported &= before.permits(&edits);
        candidates.push(Candidate {
            changes: supported.then_some(edits),
            examples: descriptions,
        });
    }
    for i in disputed {
        candidates[i].changes = None;
    }
    let mut matches = candidates
        .iter()
        .filter(|c| label.is_none_or(|k| c.examples.contains(&before.facts[k])));
    if let Some(first) = matches.next() {
        if matches.next().is_some() {
            return Plan::Quiet;
        }
        if let Some(changes) = &first.changes {
            return Plan::Local(changes.clone(), first.examples.len());
        }
        return Plan::Quiet;
    }
    if candidates.len() <= 8 && candidates.iter().any(|c| c.changes.is_some()) {
        Plan::Select(candidates)
    } else {
        Plan::Quiet
    }
}
