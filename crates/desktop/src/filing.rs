use rustix::fs::{RenameFlags, renameat_with};
use std::{
    fs::{self, File},
    io::{ErrorKind, Result, Write},
    os::unix::fs::{FileExt, MetadataExt},
    path::{Path, PathBuf},
};

pub const FILE: &str = "P-104.txt";
pub const CONTENT: &str = "Purchase request P-104\n\nNorthstar Print is a new vendor.";

fn same_file(path: &Path, original: &File) -> Result<bool> {
    let expected = original.metadata()?;
    Ok(path
        .symlink_metadata()
        .is_ok_and(|entry| entry.dev() == expected.dev() && entry.ino() == expected.ino()))
}

struct Folder {
    path: PathBuf,
    dir: File,
}

impl Folder {
    fn create(path: PathBuf) -> Result<Self> {
        fs::create_dir(&path)?;
        let dir = File::open(&path)?;
        Ok(Self { path, dir })
    }
}

pub struct PurchaseFile {
    intake: Folder,
    destination: Folder,
    file: File,
}

impl PurchaseFile {
    pub fn create(intake: PathBuf, destination: PathBuf) -> Result<Self> {
        let intake = Folder::create(intake)?;
        let destination = Folder::create(destination)?;
        let mut file = File::create_new(intake.path.join(FILE))?;
        file.write_all(CONTENT.as_bytes())?;
        Ok(Self {
            intake,
            destination,
            file,
        })
    }

    pub fn intake(&self) -> &Path {
        &self.intake.path
    }

    pub fn destination(&self) -> &Path {
        &self.destination.path
    }

    fn located_in(&self, here: &Folder, empty: &Folder) -> Result<bool> {
        let mut bytes = [0; CONTENT.len() + 1];
        Ok(same_file(&here.path, &here.dir)?
            && same_file(&empty.path, &empty.dir)?
            && fs::symlink_metadata(empty.path.join(FILE))
                .is_err_and(|e| e.kind() == ErrorKind::NotFound)
            && self.file.read_at(&mut bytes, 0)? == CONTENT.len()
            && &bytes[..CONTENT.len()] == CONTENT.as_bytes()
            && same_file(&here.path.join(FILE), &self.file)?)
    }

    pub fn ready(&self) -> Result<bool> {
        self.located_in(&self.intake, &self.destination)
    }

    pub fn apply(&self) -> Result<bool> {
        if !self.ready()? {
            return Ok(false);
        }
        match renameat_with(
            &self.intake.dir,
            FILE,
            &self.destination.dir,
            FILE,
            RenameFlags::NOREPLACE,
        ) {
            Err(rustix::io::Errno::EXIST) => return Ok(false),
            result => result?,
        }
        Ok(true)
    }

    pub fn verified(&self) -> Result<bool> {
        self.located_in(&self.destination, &self.intake)
    }
}
