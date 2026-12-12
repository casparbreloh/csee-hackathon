use super::{copy_tree, digest, remove_tree};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

pub type Grid = Vec<Vec<String>>;
pub type Tables = Vec<(String, Grid)>;

const PACKAGES: [&str; 7] = ["numbers", "pages", "key", "rtfd", "app", "bundle", "pkg"];
const TEXT_BYTES: u64 = 1024 * 1024;
const LINES: usize = 50;
const LCS_CELLS: usize = 1_000_000;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Cell {
    pub table: String,
    pub row: String,
    pub column: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Delta {
    Moved {
        from: String,
        to: String,
    },
    Removed {
        path: String,
    },
    Added {
        path: String,
    },
    Edited {
        path: String,
        removed: Vec<String>,
        added: Vec<String>,
    },
    Cells {
        path: String,
        cells: Vec<Cell>,
    },
    Replaced {
        path: String,
    },
    Folder {
        path: String,
        added: bool,
    },
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn inner(path: &str) -> &str {
    path.split_once('/').map_or(path, |(_, rest)| rest)
}

impl Delta {
    pub fn count(&self) -> usize {
        match self {
            Self::Edited { removed, added, .. } => removed.len().max(added.len()).max(1),
            Self::Cells { cells, .. } => cells.len().max(1),
            _ => 1,
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Self::Moved { to, .. } => to,
            Self::Removed { path }
            | Self::Added { path }
            | Self::Edited { path, .. }
            | Self::Cells { path, .. }
            | Self::Replaced { path }
            | Self::Folder { path, .. } => path,
        }
    }

    pub fn line(&self) -> String {
        match self {
            Self::Moved { from, to } if parent(from) == parent(to) => {
                format!("Rename {} → {}", name(from), name(to))
            }
            Self::Moved { from, to } => format!("Move {} → {}", name(from), inner(to)),
            Self::Removed { path } => format!("Remove {}", inner(path)),
            Self::Added { path } => format!("Add {}", inner(path)),
            Self::Edited { path, .. } => {
                let count = self.count();
                format!(
                    "Edit {} · {count} line{}",
                    inner(path),
                    if count == 1 { "" } else { "s" }
                )
            }
            Self::Cells { path, cells } => match &cells[..] {
                [cell] => format!(
                    "Set {} · {} → {} in {}",
                    cell.row,
                    cell.column,
                    cell.after,
                    name(path)
                ),
                _ => format!("Set {} cells in {}", cells.len(), name(path)),
            },
            Self::Replaced { path } => format!("Replace {}", inner(path)),
            Self::Folder { path, added: true } => format!("Create folder {}", inner(path)),
            Self::Folder { path, added: false } => format!("Remove folder {}", inner(path)),
        }
    }
}

enum Entry {
    File(String),
    Folder,
}

fn package(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| PACKAGES.contains(&ext.to_lowercase().as_str()))
}

fn walk(path: &Path, label: &str, into: &mut BTreeMap<String, Entry>) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !meta.is_dir() || package(path) {
        into.insert(label.to_owned(), Entry::File(digest(path)?));
        return Ok(());
    }
    into.insert(label.to_owned(), Entry::Folder);
    let mut names = fs::read_dir(path)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    for child in names.into_iter().filter(|child| child != ".DS_Store") {
        walk(&path.join(&child), &format!("{label}/{child}"), into)?;
    }
    Ok(())
}

fn text(path: &Path) -> Option<Vec<String>> {
    if fs::metadata(path).ok()?.len() > TEXT_BYTES {
        return None;
    }
    let text = String::from_utf8(fs::read(path).ok()?).ok()?;
    (!text.contains('\0')).then(|| {
        text.lines()
            .map(|line| line.trim_end().to_owned())
            .collect()
    })
}

fn common(before: &[String], after: &[String]) -> Vec<(usize, usize)> {
    if before.len().saturating_mul(after.len()) > LCS_CELLS {
        return Vec::new();
    }
    let width = after.len() + 1;
    let mut table = vec![0u32; (before.len() + 1) * width];
    for i in (0..before.len()).rev() {
        for j in (0..after.len()).rev() {
            table[i * width + j] = if before[i] == after[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < before.len() && j < after.len() {
        if before[i] == after[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

fn lines(before: &[String], after: &[String]) -> (Vec<String>, Vec<String>) {
    let pairs = common(before, after);
    let kept_before = pairs.iter().map(|(i, _)| *i).collect::<BTreeSet<_>>();
    let kept_after = pairs.iter().map(|(_, j)| *j).collect::<BTreeSet<_>>();
    let rest = |all: &[String], kept: &BTreeSet<usize>| {
        all.iter()
            .enumerate()
            .filter(|(at, _)| !kept.contains(at))
            .map(|(_, line)| line.clone())
            .take(LINES)
            .collect::<Vec<_>>()
    };
    (rest(before, &kept_before), rest(after, &kept_after))
}

fn cells(before: &Tables, after: &Tables) -> Vec<Cell> {
    let mut changed = Vec::new();
    for (table, grid) in after {
        let Some((_, old)) = before.iter().find(|(name, _)| name == table) else {
            continue;
        };
        let header = grid.first().cloned().unwrap_or_default();
        let keyed = |grid: &Grid, key: &str| {
            grid.iter()
                .skip(1)
                .find(|row| row.first().map(String::as_str) == Some(key))
                .cloned()
        };
        for row in grid.iter().skip(1) {
            let Some(key) = row.first().filter(|key| !key.is_empty()) else {
                continue;
            };
            let was = keyed(old, key).unwrap_or_default();
            for (at, column) in header.iter().enumerate().skip(1) {
                let value = row.get(at).cloned().unwrap_or_default();
                let old_at = old
                    .first()
                    .and_then(|names| names.iter().position(|name| name == column));
                let before = old_at
                    .and_then(|at| was.get(at).cloned())
                    .unwrap_or_default();
                if before != value {
                    changed.push(Cell {
                        table: table.clone(),
                        row: key.clone(),
                        column: column.clone(),
                        before,
                        after: value,
                    });
                }
            }
        }
    }
    changed
}

fn changed(
    path: String,
    before: &Path,
    after: &Path,
    tables: &mut dyn FnMut(&Path) -> Option<Tables>,
) -> Delta {
    if let (Some(old), Some(new)) = (tables(before), tables(after)) {
        let cells = cells(&old, &new);
        if !cells.is_empty() {
            return Delta::Cells { path, cells };
        }
    }
    if let (Some(old), Some(new)) = (text(before), text(after)) {
        let (removed, added) = lines(&old, &new);
        if !removed.is_empty() || !added.is_empty() {
            return Delta::Edited {
                path,
                removed,
                added,
            };
        }
    }
    Delta::Replaced { path }
}

pub fn diff(
    before: &Path,
    after: &Path,
    tables: &mut dyn FnMut(&Path) -> Option<Tables>,
) -> io::Result<Vec<Delta>> {
    let mut names = fs::read_dir(before)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    let mut deltas = Vec::new();
    for top in names.into_iter().filter(|top| top != ".DS_Store") {
        let (mut old, mut new) = (BTreeMap::new(), BTreeMap::new());
        walk(&before.join(&top), &top, &mut old)?;
        walk(&after.join(&top), &top, &mut new)?;
        let file = |entries: &BTreeMap<String, Entry>, label: &str| match entries.get(label) {
            Some(Entry::File(hash)) => Some(hash.clone()),
            _ => None,
        };
        let removed = old
            .keys()
            .filter(|label| file(&old, label).is_some() && file(&new, label).is_none())
            .cloned()
            .collect::<Vec<_>>();
        let mut added = new
            .keys()
            .filter(|label| file(&new, label).is_some() && file(&old, label).is_none())
            .cloned()
            .collect::<Vec<_>>();
        let mut gone = Vec::new();
        for label in removed {
            let hash = file(&old, &label);
            match added.iter().position(|to| file(&new, to) == hash) {
                Some(at) => deltas.push(Delta::Moved {
                    from: label,
                    to: added.remove(at),
                }),
                None => gone.push(label),
            }
        }
        deltas.extend(gone.into_iter().map(|path| Delta::Removed { path }));
        deltas.extend(added.into_iter().map(|path| Delta::Added { path }));
        for (label, entry) in &new {
            if let (Entry::File(hash), Some(was)) = (entry, file(&old, label))
                && *hash != was
            {
                let inside = |root: &Path| root.join(label);
                deltas.push(changed(
                    label.clone(),
                    &inside(before),
                    &inside(after),
                    tables,
                ));
            }
        }
        let folder = |entries: &BTreeMap<String, Entry>, label: &str| {
            matches!(entries.get(label), Some(Entry::Folder))
        };
        for label in old
            .keys()
            .filter(|label| folder(&old, label) && !folder(&new, label))
        {
            deltas.push(Delta::Folder {
                path: label.clone(),
                added: false,
            });
        }
        for label in new
            .keys()
            .filter(|label| folder(&new, label) && !folder(&old, label))
        {
            deltas.push(Delta::Folder {
                path: label.clone(),
                added: true,
            });
        }
    }
    Ok(deltas)
}

fn relative(path: &str, top: &str) -> Option<PathBuf> {
    let rest = path.strip_prefix(top)?.strip_prefix('/')?;
    let relative = PathBuf::from(rest);
    relative
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
        .then_some(relative)
}

fn put(from: &Path, to: &Path) -> io::Result<()> {
    let staged = to.with_file_name(format!(
        ".{}.carry-put",
        to.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    remove_tree(&staged)?;
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    copy_tree(from, &staged)?;
    if fs::symlink_metadata(to).is_ok() {
        renameat_with(CWD, &staged, CWD, to, RenameFlags::EXCHANGE)?;
        remove_tree(&staged)
    } else {
        fs::rename(&staged, to)
    }
}

fn folders(root: &Path, into: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if fs::symlink_metadata(&path)?.is_dir() && !package(&path) {
            folders(&path, into)?;
            into.push(path);
        }
    }
    Ok(())
}

pub fn replay(
    original: &Path,
    output: &Path,
    top: &str,
    deltas: &[Delta],
    id: &str,
) -> io::Result<()> {
    let staging = original.join(format!(".carry-{id}"));
    remove_tree(&staging)?;
    fs::create_dir(&staging)?;
    let inside = |path: &str| {
        relative(path, top).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{path} is outside {top}"),
            )
        })
    };
    let moves = deltas
        .iter()
        .filter_map(|delta| match delta {
            Delta::Moved { from, to } => Some((from, to)),
            _ => None,
        })
        .collect::<Vec<_>>();
    for (index, (from, _)) in moves.iter().enumerate() {
        fs::rename(
            original.join(inside(from)?),
            staging.join(index.to_string()),
        )?;
    }
    for delta in deltas {
        match delta {
            Delta::Removed { path } => remove_tree(&original.join(inside(path)?))?,
            Delta::Added { path }
            | Delta::Edited { path, .. }
            | Delta::Cells { path, .. }
            | Delta::Replaced { path } => {
                let at = inside(path)?;
                put(&output.join(&at), &original.join(&at))?;
            }
            Delta::Moved { .. } | Delta::Folder { .. } => {}
        }
    }
    for (index, (_, to)) in moves.iter().enumerate() {
        let target = original.join(inside(to)?);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{to} already exists"),
            ));
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(staging.join(index.to_string()), target)?;
    }
    fs::remove_dir(&staging)?;
    let mut wanted = Vec::new();
    folders(output, &mut wanted)?;
    for folder in wanted {
        if let Ok(inner) = folder.strip_prefix(output) {
            fs::create_dir_all(original.join(inner))?;
        }
    }
    let mut present = Vec::new();
    folders(original, &mut present)?;
    for folder in present {
        if let Ok(inner) = folder.strip_prefix(original)
            && !output.join(inner).is_dir()
        {
            let _ = fs::remove_file(folder.join(".DS_Store"));
            fs::remove_dir(&folder)?;
        }
    }
    Ok(())
}
