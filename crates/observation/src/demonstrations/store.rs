use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

use super::{Case, Entry, Limits};

const LOG: &str = "changes.ndjson";
const FRAMES: &str = "keyframes";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyframe {
    pub step: usize,
    pub jpeg: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Demonstration {
    pub case_id: String,
    pub item: String,
    pub steps: Vec<String>,
    pub keyframes: Vec<Keyframe>,
}

impl Demonstration {
    pub fn operator_input(&self) -> (Vec<String>, Vec<Vec<u8>>) {
        let mut steps = self.steps.clone();
        let mut jpegs = Vec::new();
        for keyframe in &self.keyframes {
            if let Some(step) = steps.get_mut(keyframe.step) {
                jpegs.push(keyframe.jpeg.clone());
                step.push_str(&format!(" [keyframe {}]", jpegs.len()));
            }
        }
        (steps, jpegs)
    }
}

#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
    limits: Limits,
    frames: HashMap<String, u64>,
}

impl Store {
    pub fn open(dir: impl Into<PathBuf>, limits: Limits) -> io::Result<Self> {
        let dir = dir.into();
        private_dir(&dir.join(FRAMES))?;
        let mut frames = HashMap::new();
        for entry in fs::read_dir(dir.join(FRAMES))? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if let Some(name) = entry.file_name().to_str().filter(|name| plain(name))
                && meta.is_file()
            {
                frames.insert(name.to_owned(), meta.len());
            }
        }
        Ok(Self {
            dir,
            limits,
            frames,
        })
    }

    pub fn default_dir() -> Option<PathBuf> {
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Carry")
                .join("demonstrations")
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn log_path(&self) -> PathBuf {
        self.dir.join(LOG)
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub fn keyframe_path(&self, case: &Case, step: usize) -> Option<PathBuf> {
        let name = case.steps.get(step)?.keyframe.as_deref()?;
        (plain(name) && self.frames.contains_key(name)).then(|| self.dir.join(FRAMES).join(name))
    }

    pub fn keyframe(&self, case: &Case, step: usize) -> io::Result<Option<Vec<u8>>> {
        let Some(path) = self.keyframe_path(case, step) else {
            return Ok(None);
        };
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn demonstration(&self, case: &Case) -> io::Result<Demonstration> {
        let mut keyframes = Vec::new();
        for step in 0..case.steps.len() {
            if let Some(jpeg) = self.keyframe(case, step)? {
                keyframes.push(Keyframe { step, jpeg });
            }
        }
        Ok(Demonstration {
            case_id: case.id.clone(),
            item: case.item.clone(),
            steps: case.plan(),
            keyframes,
        })
    }

    pub(super) fn load(&self) -> io::Result<Vec<Entry>> {
        let file = match fs::File::open(self.log_path()) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut entries = Vec::new();
        for line in BufReader::new(file).lines() {
            if let Ok(entry) = serde_json::from_str::<Entry>(&line?) {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    pub(super) fn frames(&self) -> &HashMap<String, u64> {
        &self.frames
    }

    pub(super) fn frame_size(&self, name: &str) -> u64 {
        self.frames.get(name).copied().unwrap_or(0)
    }

    pub(super) fn append(&self, entry: &Entry) -> io::Result<()> {
        let mut line = serde_json::to_vec(entry).map_err(io::Error::other)?;
        line.push(b'\n');
        let mut file = private_options().append(true).open(self.log_path())?;
        file.write_all(&line)
    }

    pub(super) fn rewrite(&self, entries: &[Entry]) -> io::Result<()> {
        let mut text = Vec::new();
        for entry in entries {
            text.extend(serde_json::to_vec(entry).map_err(io::Error::other)?);
            text.push(b'\n');
        }
        let temporary = self.dir.join(format!("{LOG}.tmp"));
        let mut file = private_options().truncate(true).open(&temporary)?;
        file.write_all(&text)?;
        file.sync_all()?;
        fs::rename(temporary, self.log_path())
    }

    pub(super) fn write_keyframe(&mut self, name: &str, jpeg: &[u8]) -> io::Result<()> {
        if !plain(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "keyframe name is not plain",
            ));
        }
        let mut file = private_options()
            .truncate(true)
            .open(self.dir.join(FRAMES).join(name))?;
        file.write_all(jpeg)?;
        self.frames.insert(name.to_owned(), jpeg.len() as u64);
        Ok(())
    }

    pub(super) fn prune_frames(&mut self, kept: &HashSet<String>) -> io::Result<()> {
        let stale: Vec<String> = self
            .frames
            .keys()
            .filter(|name| !kept.contains(*name))
            .cloned()
            .collect();
        for name in stale {
            match fs::remove_file(self.dir.join(FRAMES).join(&name)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            self.frames.remove(&name);
        }
        Ok(())
    }
}

pub(super) fn frame_name(session_id: &str, sequence: u64) -> String {
    format!("{}-{sequence}.jpg", slug(session_id))
}

pub(super) fn slug(item: &str) -> String {
    let slug: String = item
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if slug.is_empty() { "item".into() } else { slug }
}

fn plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\'])
}

#[cfg(unix)]
fn private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

#[cfg(not(unix))]
fn private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

fn private_options() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}
