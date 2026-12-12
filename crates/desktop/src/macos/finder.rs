use super::{
    Demo, Result, Surface, context, demonstration,
    numbers::apple_script,
    observation,
    ui::{self, Area},
};
use agent_desktop_core::{
    AccessibilityNode, Deadline, ObservationOps, Rect, TreeOptions, WindowFilter,
};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{Adapter, Change, Context, Request, Target};
use carry_desktop::{
    filing::{Move, Root},
    sample,
};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSPoint, NSURL};
use std::{error::Error, fs, path::PathBuf};

pub(super) struct Finder {
    file: Move,
    session: Option<String>,
    selection: bool,
}

struct Shown {
    window: Rect,
    row: Option<Rect>,
}

fn area(rect: Rect) -> Area {
    Area {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

fn root() -> Result<Root> {
    let path = std::env::var_os("CARRY_FILE_ROOT")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("Set CARRY_FILE_ROOT to the folder Carry may move files in")?;
    Ok(Root::open(path)?)
}

const SELECTION: &str = r#"tell application "Finder"
    if (count of Finder windows) is 0 then return ""
    set picked to selection
    if (count of picked) is not 1 then return ""
    return POSIX path of (item 1 of picked as alias)
end tell"#;

fn selection() -> Result<Option<PathBuf>> {
    let path =
        apple_script(SELECTION).map_err(|message| format!("Finder selection failed: {message}"))?;
    Ok((!path.is_empty()).then(|| PathBuf::from(path)))
}

fn named(node: &AccessibilityNode, name: &str) -> Option<Rect> {
    let identity = &node.identity;
    let matches = [&identity.name, &identity.value, &identity.description]
        .into_iter()
        .any(|field| field.as_deref() == Some(name));
    node.presentation
        .bounds
        .filter(|bounds| matches && bounds.width > 0. && bounds.height > 0.)
        .or_else(|| node.children.iter().find_map(|child| named(child, name)))
}

impl Finder {
    pub(super) fn bind(change: &Change) -> Result<Self> {
        Ok(Self {
            file: root()?.bind(change)?,
            session: None,
            selection: false,
        })
    }

    pub(super) fn open() -> Result<Self> {
        Self::sample(true)
    }

    pub(super) fn alongside() -> Result<Self> {
        Self::sample(false)
    }

    fn sample(selection: bool) -> Result<Self> {
        let sample = sample::p104();
        let temp = tempfile::Builder::new().prefix("Carry-").tempdir()?;
        let session = temp
            .path()
            .file_name()
            .ok_or("The sample folder has no name")?
            .to_string_lossy()
            .into_owned();
        let destination = sample
            .destinations
            .first()
            .ok_or("The sample has no destination")?;
        let label = |label: &str| format!("{label} · {session}");
        let (from, to) = (label(&sample.queue), label(destination));
        fs::create_dir(temp.path().join(&from))?;
        fs::create_dir(temp.path().join(&to))?;
        fs::write(
            temp.path().join(&from).join(&sample.file.name),
            &sample.file.content,
        )?;
        let file = Root::open(temp.path())?.bind(&Change {
            app: "Finder".into(),
            summary: String::new(),
            target: Target::File {
                name: sample.file.name.clone(),
                from,
                to,
            },
        })?;
        let finder = Self {
            file,
            session: Some(session),
            selection,
        };
        let source = finder.file.source();
        if !NSWorkspace::sharedWorkspace().openURL(&NSURL::from_directory_path(&source).unwrap()) {
            return Err("Could not open the demo folder in Finder".into());
        }
        let _ = temp.keep();
        let name = finder.file.name();
        if selection {
            println!("Select {name} in {}", source.display());
        } else {
            println!("Carry will move {name} from {}", source.display());
        }
        Ok(finder)
    }

    fn folder(&self, label: &str) -> String {
        match &self.session {
            Some(session) => format!("{label} · {session}"),
            None => label.to_owned(),
        }
    }

    fn shown(&self) -> Result<Option<Shown>> {
        if !selection()?.is_some_and(|path| self.file.is_at(&path)) {
            return Ok(None);
        }
        let filter = WindowFilter {
            app: Some(Self::APP.into()),
            focused_only: true,
        };
        let desktop = MacOSAdapter::new();
        let windows = desktop.list_windows(&filter, Deadline::standard()?)?;
        let Some((window, bounds)) = windows
            .iter()
            .find_map(|window| window.bounds.map(|bounds| (window, bounds)))
        else {
            return Ok(None);
        };
        let options = TreeOptions {
            include_bounds: true,
            ..TreeOptions::default()
        };
        let row = desktop
            .get_tree(window, &options, Deadline::standard()?)
            .ok()
            .and_then(|tree| named(&tree, self.file.name()));
        Ok(Some(Shown {
            window: bounds,
            row,
        }))
    }

    fn selected(&self) -> Result<bool> {
        Ok(ui::frontmost(Self::APP) && self.shown()?.is_some())
    }

    pub(super) fn place(&mut self, change: &Change) -> Result<Vec<Option<Area>>> {
        if !self.file.current(change)? {
            return Err(format!("{} moved or changed since the offer", self.file.name()).into());
        }
        Ok(vec![
            self.shown()?
                .map(|shown| area(shown.row.unwrap_or(shown.window))),
        ])
    }

    fn reveal(&self) {
        let url = NSURL::from_file_path(self.file.destination().join(self.file.name())).unwrap();
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    }
}

impl Demo for Finder {
    const APP: &'static str = "com.apple.finder";

    fn observe(&self) -> Result<Option<(NSPoint, Context)>> {
        let Some(shown) = self.shown()? else {
            return Ok(None);
        };
        if !self.file.ready()? {
            return Ok(None);
        }
        let window = shown.window;
        let anchor = NSPoint::new(window.x + window.width / 2., window.y + 148.);
        let sample = sample::p104();
        let example = &sample.example;
        let context = context(
            vec![demonstration(
                observation("Finder", &example.item, &example.activity),
                &example.queue,
            )],
            observation(
                "Finder",
                &sample.item,
                format!("Selected in {}. {}", sample.queue, sample.file.content),
            ),
            &sample.queue,
            &sample.destinations,
        );
        Ok(Some((anchor, context)))
    }
}

impl Surface for Finder {
    fn change(&self, request: &Request, destination: &str) -> Change {
        let name = self.file.name();
        Change {
            app: "Finder".into(),
            summary: format!("Move {name} to {destination}"),
            target: Target::File {
                name: name.into(),
                from: self.folder(&request.queue),
                to: self.folder(destination),
            },
        }
    }

    fn follow_on(&self, _: &str) -> String {
        "move its file there in Finder".into()
    }

    fn ready(&self) -> Result<bool> {
        Ok((!self.selection || self.shown()?.is_some()) && self.file.ready()?)
    }
}

impl Adapter for Finder {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        Ok(self.file.current(change)?)
    }

    fn apply(&mut self, change: &Change) -> Result<bool> {
        let selected = self.selected()?;
        let moved = self.file.apply(change)?;
        if moved && selected {
            self.reveal();
        }
        Ok(moved)
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        Ok(self.file.holds(change)?)
    }
}
