use super::super::Result;
use agent_desktop_core::{AccessibilityNode, Deadline, ObservationOps, TreeOptions, WindowFilter};
use agent_desktop_macos::MacOSAdapter;
use carry_agent::{Adapter, Change, Field, Target};
use std::{error::Error, fs, path::PathBuf, process::Command};

const APP: &str = "com.apple.TextEdit";

pub(super) struct TextEdit {
    title: String,
}

impl TextEdit {
    pub(super) fn open() -> Result<Self> {
        let folder = tempfile::Builder::new().prefix("Carry-").tempdir()?.keep();
        let session = folder.file_name().unwrap_or_default().to_string_lossy();
        let title = format!("Reminder draft {}", session.trim_start_matches("Carry-"));
        let path: PathBuf = folder.join(format!("{title}.txt"));
        fs::write(&path, "")?;
        let status = Command::new("open").args(["-b", APP]).arg(&path).status()?;
        if !status.success() {
            return Err("Could not open the reminder draft in TextEdit".into());
        }
        Ok(Self { title })
    }

    fn body(&self) -> Result<Option<String>> {
        let filter = WindowFilter {
            app: Some(APP.into()),
            focused_only: false,
        };
        let desktop = MacOSAdapter::new();
        let windows = desktop.list_windows(&filter, Deadline::standard()?)?;
        let Some(window) = windows
            .iter()
            .find(|window| window.title.starts_with(&self.title))
        else {
            return Ok(None);
        };
        let options = TreeOptions {
            max_depth: 20,
            ..TreeOptions::default()
        };
        let tree = desktop.get_tree(window, &options, Deadline::standard()?)?;
        Ok(text_area(&tree))
    }
}

fn text_area(node: &AccessibilityNode) -> Option<String> {
    if node.role == "textfield" {
        return Some(node.identity.value.clone().unwrap_or_default());
    }
    node.children.iter().find_map(text_area)
}

fn expected(change: &Change) -> Result<&str> {
    match &change.target {
        Target::Text { fields } => match fields.as_slice() {
            [Field { value, .. }] => Ok(value),
            _ => Err("TextEdit holds one text field".into()),
        },
        _ => Err("TextEdit can only check text".into()),
    }
}

impl Adapter for TextEdit {
    type Error = Box<dyn Error>;

    fn current(&mut self, change: &Change) -> Result<bool> {
        expected(change)?;
        Ok(self.body()?.is_some_and(|body| body.trim().is_empty()))
    }

    fn apply(&mut self, _: &Change) -> Result<bool> {
        Err("TextEdit has no direct write. Use the operator".into())
    }

    fn holds(&mut self, change: &Change) -> Result<bool> {
        let want = expected(change)?;
        Ok(self.body()?.is_some_and(|body| body.trim() == want.trim()))
    }
}
