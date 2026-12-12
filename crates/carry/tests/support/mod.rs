use carry::{Approved, Change, Observation, Surface};
use std::io;

pub struct Form {
    pub view: Observation,
    pub focus: String,
    pub manual: bool,
    pub committed: Option<Observation>,
}

impl Surface for Form {
    fn read(&mut self) -> io::Result<Observation> {
        Ok(self.view.clone())
    }
    fn focused(&self) -> Option<&str> {
        Some(&self.focus)
    }
    fn can_present(&self, changes: &[Change]) -> bool {
        changes.iter().any(|change| change.field == self.focus)
    }
    fn demonstrated(&self, _: &str) -> bool {
        self.manual
    }
    fn committed(&self) -> Option<&Observation> {
        self.committed.as_ref()
    }
    fn write(&mut self, _: Approved<'_>) -> io::Result<()> {
        panic!("no approval was given")
    }
}
