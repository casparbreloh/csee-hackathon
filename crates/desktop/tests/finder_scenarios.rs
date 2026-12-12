#![cfg(target_os = "macos")]

#[allow(dead_code)]
mod desktop {
    include!("../src/macos/mod.rs");

    use std::os::unix::fs::{MetadataExt, symlink};

    fn companion() -> Result<(tempfile::TempDir, Finder)> {
        let root = tempfile::tempdir()?;
        let finder = Finder::prepare(root.path().join("in"), root.path().join("out"), false)?;
        Ok((root, finder))
    }

    fn apply(finder: &mut Finder) -> Result<bool> {
        let request = Request {
            id: "P-104".into(),
            queue: "Intake".into(),
        };
        finder.move_if_current(&request, "Vendor review")
    }

    #[test]
    fn occupied_names_block_readiness_and_survive_apply() -> Result<()> {
        let (root, mut finder) = companion()?;
        let target = root.path().join("out/P-104.txt");
        fs::write(&target, b"occupied")?;
        assert!(!finder.ready()?);
        assert!(!apply(&mut finder)?);
        assert_eq!(fs::read(&target)?, b"occupied");
        fs::remove_file(&target)?;
        symlink("missing", &target)?;
        assert!(!finder.ready()?);
        assert!(!apply(&mut finder)?);
        assert_eq!(fs::read_link(target)?, std::path::Path::new("missing"));
        Ok(())
    }

    #[test]
    fn only_the_original_destination_directory_is_ready() -> Result<()> {
        let (root, mut finder) = companion()?;
        let folder = root.path().join("out");
        let original = root.path().join("original");
        fs::rename(&folder, &original)?;
        assert!(!finder.ready()?);
        symlink(&original, &folder)?;
        assert!(!finder.ready()?);
        fs::remove_file(&folder)?;
        fs::create_dir(&folder)?;
        assert!(!finder.ready()?);
        assert!(!apply(&mut finder)?);
        Ok(())
    }

    #[test]
    fn equal_bytes_do_not_authorize_a_different_file() -> Result<()> {
        let (root, mut finder) = companion()?;
        let source = root.path().join("in/P-104.txt");
        let original = root.path().join("original");
        assert!(finder.ready()?);
        fs::rename(&source, &original)?;
        fs::copy(&original, &source)?;
        assert!(!finder.ready()?);
        assert!(!apply(&mut finder)?);
        Ok(())
    }

    #[test]
    fn readback_requires_the_moved_file_and_an_absent_intake_entry() -> Result<()> {
        let (root, mut finder) = companion()?;
        let source = root.path().join("in/P-104.txt");
        let target = root.path().join("out/P-104.txt");
        let inode = source.metadata()?.ino();
        let bytes = fs::read(&source)?;
        assert!(finder.ready()?);
        assert!(apply(&mut finder)?);
        assert_eq!(target.metadata()?.ino(), inode);
        assert_eq!(fs::read(&target)?, bytes);
        assert_eq!(
            finder.read_request("P-104")?.unwrap().queue,
            "Vendor review"
        );
        symlink("missing", &source)?;
        assert!(finder.read_request("P-104")?.is_none());
        fs::remove_file(&source)?;
        fs::write(&target, b"edited")?;
        assert!(finder.read_request("P-104")?.is_none());
        fs::remove_file(&target)?;
        fs::write(&target, bytes)?;
        assert!(finder.read_request("P-104")?.is_none());
        Ok(())
    }
}
