use carry_agent::{Adapter, Change, Target};
use rustix::{
    fs::{
        AtFlags, CWD, FileType, Mode, OFlags, RenameFlags, Stat, fstat, openat, renameat_with,
        statat,
    },
    io::Errno,
};
use std::{
    fs::File,
    hash::{DefaultHasher, Hasher},
    io::{Error, ErrorKind, Result},
    os::{fd::OwnedFd, unix::fs::FileExt},
    path::{Path, PathBuf},
};

const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

fn refused(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidInput, message.into())
}

fn component(text: &str) -> bool {
    !text.is_empty() && text != "." && text != ".." && !text.contains(['/', '\0'])
}

fn segments(folder: &str) -> Result<Vec<String>> {
    if folder.is_empty() {
        return Ok(Vec::new());
    }
    folder
        .split('/')
        .map(|part| {
            component(part)
                .then(|| part.to_owned())
                .ok_or_else(|| refused(format!("{folder} is not a folder inside the root")))
        })
        .collect()
}

fn split(path: &str) -> Result<(&str, &str)> {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if !component(name) || path.starts_with('/') {
        return Err(refused(format!(
            "{path} is not a file inside the folder of copies"
        )));
    }
    segments(folder)?;
    Ok((folder, name))
}

const PREVIEW: usize = 200;
const LISTED: usize = 80;
const DEPTH: usize = 6;

pub fn inventory(root: &Path, read: &dyn Fn(&Path) -> Option<String>) -> Vec<String> {
    let mut lines = Vec::new();
    list(root, "", 0, read, &mut lines);
    lines
}

fn list(
    folder: &Path,
    prefix: &str,
    depth: usize,
    read: &dyn Fn(&Path) -> Option<String>,
    lines: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(std::result::Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if lines.len() >= LISTED {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let relative = format!("{prefix}{name}");
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && !name.contains('.') {
            if depth < DEPTH {
                list(&path, &format!("{relative}/"), depth + 1, read, lines);
            }
            continue;
        }
        let text = kind
            .is_file()
            .then(|| read(&path))
            .flatten()
            .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|text| !text.is_empty());
        lines.push(match text {
            Some(text) => format!(
                "{relative}: {}",
                text.chars().take(PREVIEW).collect::<String>()
            ),
            None => relative,
        });
    }
}

fn same(a: &Stat, b: &Stat) -> bool {
    a.st_dev == b.st_dev && a.st_ino == b.st_ino
}

fn missing(error: Errno) -> bool {
    matches!(error, Errno::NOENT | Errno::NOTDIR | Errno::LOOP)
}

fn walk(root: &OwnedFd, parts: &[String]) -> rustix::io::Result<OwnedFd> {
    let mut dir = openat(root, ".", DIRECTORY, Mode::empty())?;
    for part in parts {
        dir = openat(&dir, part.as_str(), DIRECTORY, Mode::empty())?;
    }
    Ok(dir)
}

fn entry(dir: &OwnedFd, name: &str) -> Result<Option<Stat>> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => Ok(Some(stat)),
        Err(Errno::NOENT) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Print {
    size: u64,
    digest: u64,
}

impl Print {
    fn of(file: &File) -> Result<Self> {
        let mut hasher = DefaultHasher::new();
        let mut buffer = vec![0; 64 * 1024];
        let mut size = 0;
        loop {
            let read = file.read_at(&mut buffer, size)?;
            if read == 0 {
                return Ok(Self {
                    size,
                    digest: hasher.finish(),
                });
            }
            hasher.write(&buffer[..read]);
            size += read as u64;
        }
    }
}

struct Folder {
    parts: Vec<String>,
    dir: OwnedFd,
}

impl Folder {
    fn open(root: &OwnedFd, label: &str) -> Result<Self> {
        let parts = segments(label)?;
        let dir = walk(root, &parts).map_err(|error| match error {
            Errno::LOOP => refused(format!("{label} passes through a symlink")),
            error => Error::from(error),
        })?;
        Ok(Self { parts, dir })
    }

    fn still(&self, root: &OwnedFd) -> Result<bool> {
        match walk(root, &self.parts) {
            Ok(dir) => Ok(same(&fstat(&dir)?, &fstat(&self.dir)?)),
            Err(error) if missing(error) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

pub struct Root {
    path: PathBuf,
    dir: OwnedFd,
}

impl Root {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let dir = openat(
            CWD,
            &path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        Ok(Self { path, dir })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn relocate(&self, from: &str, to: &str) -> Result<()> {
        let (from_folder, from_name) = split(from)?;
        let (to_folder, to_name) = split(to)?;
        let root = openat(&self.dir, ".", DIRECTORY, Mode::empty())?;
        let source = Folder::open(&root, from_folder)?;
        let destination = Folder::open(&root, to_folder)
            .map_err(|_| refused(format!("there is no folder {to_folder} to file into")))?;
        let file = match openat(
            &source.dir,
            from_name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        ) {
            Ok(file) => file,
            Err(Errno::LOOP) => return Err(refused(format!("{from} is a symlink"))),
            Err(Errno::NOENT) => return Err(refused(format!("there is no file {from}"))),
            Err(error) => return Err(error.into()),
        };
        if FileType::from_raw_mode(fstat(&file)?.st_mode) != FileType::RegularFile {
            return Err(refused(format!("{from} is not a regular file")));
        }
        let file = File::from(file);
        let print = Print::of(&file)?;
        if entry(&destination.dir, to_name)?.is_some() {
            return Err(refused(format!("{to} already exists")));
        }
        renameat_with(
            &source.dir,
            from_name,
            &destination.dir,
            to_name,
            RenameFlags::NOREPLACE,
        )
        .map_err(|error| match error {
            Errno::EXIST => refused(format!("{to} already exists")),
            error => Error::from(error),
        })?;
        let held = fstat(&file)?;
        let landed = entry(&destination.dir, to_name)?.is_some_and(|stat| same(&stat, &held));
        let left = entry(&source.dir, from_name)?.is_none();
        if landed && left && Print::of(&file)? == print {
            Ok(())
        } else {
            Err(Error::other(format!("{to} did not read back as {from}")))
        }
    }

    pub fn bind(&self, change: &Change) -> Result<Move> {
        let Target::File { name, from, to } = &change.target else {
            return Err(refused("only file moves can be bound to a folder"));
        };
        if !component(name) {
            return Err(refused(format!("{name} is not a file name")));
        }
        let root = openat(&self.dir, ".", DIRECTORY, Mode::empty())?;
        let source = Folder::open(&root, from)?;
        let destination = Folder::open(&root, to)?;
        if same(&fstat(&source.dir)?, &fstat(&destination.dir)?) {
            return Err(refused(format!("{from} and {to} are the same folder")));
        }
        let file = openat(
            &source.dir,
            name.as_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|error| match error {
            Errno::LOOP => refused(format!("{name} is a symlink")),
            error => Error::from(error),
        })?;
        if FileType::from_raw_mode(fstat(&file)?.st_mode) != FileType::RegularFile {
            return Err(refused(format!("{name} is not a regular file")));
        }
        let file = File::from(file);
        let print = Print::of(&file)?;
        Ok(Move {
            path: self.path.clone(),
            target: change.target.clone(),
            name: name.clone(),
            root,
            source,
            destination,
            file,
            print,
        })
    }
}

impl crate::actuate::Files for Root {
    fn relocate(&self, from: &str, to: &str) -> Result<()> {
        Root::relocate(self, from, to)
    }
}

pub struct Move {
    path: PathBuf,
    target: Target,
    name: String,
    root: OwnedFd,
    source: Folder,
    destination: Folder,
    file: File,
    print: Print,
}

impl Move {
    fn located(&self, here: &Folder, empty: &Folder) -> Result<bool> {
        Ok(self.source.still(&self.root)?
            && self.destination.still(&self.root)?
            && entry(&empty.dir, &self.name)?.is_none()
            && Print::of(&self.file)? == self.print
            && entry(&here.dir, &self.name)?
                .is_some_and(|stat| fstat(&self.file).is_ok_and(|held| same(&stat, &held))))
    }

    fn bound(&self, change: &Change) -> Result<()> {
        if change.target == self.target {
            Ok(())
        } else {
            Err(refused("this file move is bound to another change"))
        }
    }

    fn at(&self, folder: &Folder) -> PathBuf {
        folder
            .parts
            .iter()
            .fold(self.path.clone(), |path, part| path.join(part))
    }

    pub fn is_at(&self, path: &Path) -> bool {
        match (
            statat(CWD, path, AtFlags::SYMLINK_NOFOLLOW),
            fstat(&self.file),
        ) {
            (Ok(entry), Ok(held)) => same(&entry, &held),
            _ => false,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn source(&self) -> PathBuf {
        self.at(&self.source)
    }

    pub fn destination(&self) -> PathBuf {
        self.at(&self.destination)
    }

    pub fn ready(&self) -> Result<bool> {
        self.located(&self.source, &self.destination)
    }

    pub fn verified(&self) -> Result<bool> {
        self.located(&self.destination, &self.source)
    }

    fn rename(&self, current: &mut dyn FnMut() -> bool) -> Result<bool> {
        if !self.ready()? || !current() {
            return Ok(false);
        }
        match renameat_with(
            &self.source.dir,
            self.name.as_str(),
            &self.destination.dir,
            self.name.as_str(),
            RenameFlags::NOREPLACE,
        ) {
            Ok(()) => Ok(true),
            Err(Errno::EXIST | Errno::NOENT) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

impl Adapter for Move {
    type Error = Error;

    fn current(&mut self, change: &Change) -> Result<bool> {
        self.bound(change)?;
        self.ready()
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        self.apply_if(change, &mut || true)
    }

    fn apply_if(&mut self, change: &Change, current: &mut dyn FnMut() -> bool) -> Result<bool> {
        self.bound(change)?;
        self.rename(current)
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        self.bound(change)?;
        self.verified()
    }
}
