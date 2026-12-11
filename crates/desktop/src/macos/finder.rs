use super::{Demo, Result, context, demonstration, observation};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{Context, PurchaseDesk, Request};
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
}

impl Finder {
    pub(super) fn open() -> Result<Self> {
        let root = tempfile::Builder::new().prefix("Carry-").tempdir()?.keep();
        let session = root.file_name().unwrap().to_string_lossy();
        let intake = root.join(format!("Intake · {session}"));
        let destination = root.join(format!("Vendor review · {session}"));
        fs::create_dir(&intake)?;
        fs::create_dir(&destination)?;
        fs::write(intake.join(FILE), CONTENT)?;
        println!("Select {FILE} in {}", intake.display());
        if !NSWorkspace::sharedWorkspace().openURL(&NSURL::from_directory_path(&intake).unwrap()) {
            return Err("Could not open the demo folder in Finder".into());
        }
        Ok(Self {
            intake,
            destination,
        })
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
    const ACTION: &'static str = "Move P-104 to";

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

impl PurchaseDesk for Finder {
    type Error = Box<dyn Error>;

    fn move_if_current(&mut self, expected: &Request, destination: &str) -> Result<bool> {
        let source = self.intake.join(FILE);
        if expected.id != "P-104"
            || expected.queue != "Intake"
            || destination != "Vendor review"
            || self.observe()?.is_none()
        {
            return Ok(false);
        }
        let target = self.destination.join(FILE);
        match renameat_with(CWD, &source, CWD, &target, RenameFlags::NOREPLACE) {
            Err(rustix::io::Errno::EXIST) => return Ok(false),
            result => result?,
        }
        let url = NSURL::from_file_path(target).unwrap();
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        Ok(true)
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>> {
        let start = Instant::now();
        while Self::selected_in(&self.destination)?.is_none() {
            if start.elapsed() >= Duration::from_secs(3) {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(100));
        }
        let confirmed = id == "P-104"
            && !self.intake.join(FILE).try_exists()?
            && self.destination.join(FILE).symlink_metadata()?.is_file()
            && fs::read(self.destination.join(FILE))? == CONTENT.as_bytes();
        Ok(confirmed.then(|| Request {
            id: id.into(),
            queue: "Vendor review".into(),
        }))
    }
}
