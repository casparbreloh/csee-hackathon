use super::{Demo, Result, Surface, context, demonstration, observation};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{Adapter, Change, Context, Request, Target};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSPoint, NSURL};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const FILE: &str = "P-104.txt";
const CONTENT: &str = "Purchase request P-104\n\nNorthstar Print is a new vendor.";

pub(super) struct Finder {
    intake: PathBuf,
    destination: PathBuf,
    selected: bool,
}

impl Finder {
    pub(super) fn open() -> Result<Self> {
        Self::create(true)
    }

    pub(super) fn alongside() -> Result<Self> {
        Self::create(false)
    }

    fn create(selected: bool) -> Result<Self> {
        let root = tempfile::Builder::new().prefix("Carry-").tempdir()?.keep();
        let session = root.file_name().unwrap().to_string_lossy();
        let intake = root.join(format!("Intake · {session}"));
        let destination = root.join(format!("Vendor review · {session}"));
        fs::create_dir(&intake)?;
        fs::create_dir(&destination)?;
        fs::write(intake.join(FILE), CONTENT)?;
        if selected {
            println!("Select {FILE} in {}", intake.display());
        } else {
            println!("Carry will move {FILE} from {}", intake.display());
        }
        if !NSWorkspace::sharedWorkspace().openURL(&NSURL::from_directory_path(&intake).unwrap()) {
            return Err("Could not open the demo folder in Finder".into());
        }
        Ok(Self {
            intake,
            destination,
            selected,
        })
    }

    fn unchanged(&self) -> Result<bool> {
        let source = self.intake.join(FILE);
        Ok(source.is_file() && !source.is_symlink() && fs::read(source)? == CONTENT.as_bytes())
    }

    fn selected_in(folder: &Path) -> Result<Option<Rect>> {
        let filter = WindowFilter {
            app: Some(Self::APP.into()),
            focused_only: true,
        };
        let desktop = MacOSAdapter::new();
        let windows = desktop.list_windows(&filter, Deadline::standard()?)?;
        let Some(window) = windows
            .iter()
            .find(|win| Some(win.title.as_ref()) == folder.file_name())
        else {
            return Ok(None);
        };
        let tree = desktop.get_tree(window, &TreeOptions::default(), Deadline::standard()?)?;
        Ok(window.bounds.filter(|_| selected_file(&tree, false)))
    }
}

impl Demo for Finder {
    const APP: &'static str = "com.apple.finder";

    fn observe(&self) -> Result<Option<(NSPoint, Context)>> {
        let source = self.intake.join(FILE);
        if !source.is_file() || source.is_symlink() || fs::read(source)? != CONTENT.as_bytes() {
            return Ok(None);
        }
        let Some(window) = Self::selected_in(&self.intake)? else {
            return Ok(None);
        };
        let anchor = NSPoint::new(window.x + window.width / 2., window.y + 148.);
        let context = context(
            vec![demonstration(
                observation("Finder", "P-103", "Selected a new vendor request in Intake"),
                "Vendor review",
            )],
            observation("Finder", "P-104", format!("Selected in Intake. {CONTENT}")),
        );
        Ok(Some((anchor, context)))
    }
}

fn selected_file(node: &AccessibilityNode, parent_selected: bool) -> bool {
    let selected = parent_selected
        || node
            .presentation
            .states
            .iter()
            .any(|state| state == "selected");
    (selected && node.identity.value.as_deref() == Some(FILE))
        || node
            .children
            .iter()
            .any(|child| selected_file(child, selected))
}

fn movable(change: &Change) -> Result<()> {
    match &change.target {
        Target::File { name, to, .. } if name == FILE && to == "Vendor review" => Ok(()),
        _ => Err(format!("Finder can only move {FILE} to Vendor review").into()),
    }
}

impl Finder {
    fn movable_now(&self) -> Result<bool> {
        Ok(self.unchanged()?
            && fs::symlink_metadata(self.destination.join(FILE)).is_err()
            && (!self.selected || self.observe()?.is_some()))
    }
}

impl Surface for Finder {
    fn change(&self, _: &Request, destination: &str) -> Change {
        Change {
            app: "Finder".into(),
            summary: format!("Move {FILE} to {destination}"),
            target: Target::File {
                name: FILE.into(),
                from: "Intake".into(),
                to: destination.into(),
            },
        }
    }

    fn follow_on(&self, _: &str) -> String {
        "move its file there in Finder".into()
    }

    fn also(&self, destination: &str) -> String {
        format!("+ also moves {FILE} to {destination} in Finder")
    }
}

impl Adapter for Finder {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        movable(change)?;
        self.movable_now()
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        movable(change)?;
        if !self.movable_now()? {
            return Ok(false);
        }
        let target = self.destination.join(FILE);
        match renameat_with(
            CWD,
            self.intake.join(FILE),
            CWD,
            &target,
            RenameFlags::NOREPLACE,
        ) {
            Err(rustix::io::Errno::EXIST) => return Ok(false),
            result => result?,
        }
        if self.selected {
            let url = NSURL::from_file_path(target).unwrap();
            NSWorkspace::sharedWorkspace()
                .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        }
        Ok(true)
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        movable(change)?;
        let start = Instant::now();
        while self.selected && Self::selected_in(&self.destination)?.is_none() {
            if start.elapsed() >= Duration::from_secs(3) {
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(100));
        }
        let target = self.destination.join(FILE);
        Ok(!self.intake.join(FILE).try_exists()?
            && fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_file())
            && fs::read(target)? == CONTENT.as_bytes())
    }
}
