#![cfg(any(target_os = "macos", target_os = "linux"))]

use carry_desktop::filing::PurchaseFile;
use std::{
    fs,
    io::Result,
    os::unix::fs::{MetadataExt, symlink},
};

fn companion() -> Result<(tempfile::TempDir, PurchaseFile)> {
    let root = tempfile::tempdir()?;
    let filing = PurchaseFile::create(root.path().join("in"), root.path().join("out"))?;
    Ok((root, filing))
}

#[test]
fn occupied_names_block_readiness_and_survive_apply() -> Result<()> {
    let (root, filing) = companion()?;
    let target = root.path().join("out/P-104.txt");
    fs::write(&target, b"occupied")?;
    assert!(!filing.ready()?);
    assert!(!filing.apply()?);
    assert_eq!(fs::read(&target)?, b"occupied");
    fs::remove_file(&target)?;
    symlink("missing", &target)?;
    assert!(!filing.ready()?);
    assert!(!filing.apply()?);
    assert_eq!(fs::read_link(target)?, std::path::Path::new("missing"));
    Ok(())
}

#[test]
fn only_the_original_destination_directory_is_ready() -> Result<()> {
    let (root, filing) = companion()?;
    let folder = root.path().join("out");
    let original = root.path().join("original");
    fs::rename(&folder, &original)?;
    assert!(!filing.ready()?);
    symlink(&original, &folder)?;
    assert!(!filing.ready()?);
    fs::remove_file(&folder)?;
    fs::create_dir(&folder)?;
    assert!(!filing.ready()?);
    assert!(!filing.apply()?);
    Ok(())
}

#[test]
fn equal_bytes_do_not_authorize_a_different_file() -> Result<()> {
    let (root, filing) = companion()?;
    let source = root.path().join("in/P-104.txt");
    let original = root.path().join("original");
    assert!(filing.ready()?);
    fs::rename(&source, &original)?;
    fs::copy(&original, &source)?;
    assert!(!filing.ready()?);
    assert!(!filing.apply()?);
    Ok(())
}

#[test]
fn readback_requires_the_moved_file_and_an_absent_intake_entry() -> Result<()> {
    let (root, filing) = companion()?;
    let source = root.path().join("in/P-104.txt");
    let target = root.path().join("out/P-104.txt");
    let inode = source.metadata()?.ino();
    let bytes = fs::read(&source)?;
    assert!(filing.ready()?);
    assert!(filing.apply()?);
    assert_eq!(target.metadata()?.ino(), inode);
    assert_eq!(fs::read(&target)?, bytes);
    assert!(filing.verified()?);
    symlink("missing", &source)?;
    assert!(!filing.verified()?);
    fs::remove_file(&source)?;
    fs::write(&target, [&bytes[..], b"extra"].concat())?;
    assert!(!filing.verified()?);
    fs::write(&target, b"edited")?;
    assert!(!filing.verified()?);
    fs::remove_file(&target)?;
    fs::write(&target, bytes)?;
    assert!(!filing.verified()?);
    Ok(())
}
