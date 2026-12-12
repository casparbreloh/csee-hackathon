use super::{Demo, Result, Surface, context, demonstration, observation};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{Adapter, Change, Context, Request, Target};
use carry_desktop::filing::{CONTENT, FILE, PurchaseFile};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSPoint, NSURL};
use std::{
    error::Error,
    path::Path,
    thread,
    time::{Duration, Instant},
};

pub(super) struct Finder {
    file: PurchaseFile,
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
        let root = tempfile::Builder::new().prefix("Carry-").tempdir()?;
        let session = root.path().file_name().unwrap().to_string_lossy();
        let file = PurchaseFile::create(
            root.path().join(format!("Intake · {session}")),
            root.path().join(format!("Vendor review · {session}")),
        )?;
        let intake = file.intake();
        if !NSWorkspace::sharedWorkspace().openURL(&NSURL::from_directory_path(intake).unwrap()) {
            return Err("Could not open the demo folder in Finder".into());
        }
        let _ = root.keep();
        if selected {
            println!("Select {FILE} in {}", intake.display());
        } else {
            println!("Carry will move {FILE} from {}", intake.display());
        }
        Ok(Self { file, selected })
    }

    fn active(&self) -> Result<bool> {
        Ok(!self.selected || Self::selected_in(self.file.intake())?.is_some())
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
        let Some(window) = Self::selected_in(self.file.intake())? else {
            return Ok(None);
        };
        if !self.file.ready()? {
            return Ok(None);
        }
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
        Target::File { name, from, to }
            if name == FILE && from == "Intake" && to == "Vendor review" =>
        {
            Ok(())
        }
        _ => Err(format!("Finder can only move {FILE} from Intake to Vendor review").into()),
    }
}

impl Surface for Finder {
    fn change(&self, request: &Request, destination: &str) -> Change {
        Change {
            app: "Finder".into(),
            summary: format!("Move {FILE} to {destination}"),
            target: Target::File {
                name: FILE.into(),
                from: request.queue.clone(),
                to: destination.into(),
            },
        }
    }

    fn follow_on(&self, _: &str) -> String {
        "move its file there in Finder".into()
    }

    fn ready(&self) -> Result<bool> {
        Ok(self.active()? && self.file.ready()?)
    }
}

impl Adapter for Finder {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        movable(change)?;
        self.ready()
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        movable(change)?;
        if !self.active()? {
            return Ok(false);
        }
        let moved = self.file.apply()?;
        if moved && self.selected {
            let url = NSURL::from_file_path(self.file.destination().join(FILE)).unwrap();
            NSWorkspace::sharedWorkspace()
                .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        }
        Ok(moved)
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        movable(change)?;
        let start = Instant::now();
        while self.selected && Self::selected_in(self.file.destination())?.is_none() {
            if start.elapsed() >= Duration::from_secs(3) {
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(100));
        }
        self.file.verified().map_err(Into::into)
    }
}
