mod browser;
mod desktop;

pub use browser::Browser;
pub use desktop::Desktop;

use crate::{Approved, Change, Observation};
use std::io;

pub trait Surface {
    fn focused(&self) -> Option<&str> {
        None
    }
    fn can_present(&self, _changes: &[Change]) -> bool {
        true
    }
    fn committed(&self) -> Option<&Observation> {
        None
    }
    fn demonstrated(&self, _field: &str) -> bool {
        true
    }
    fn read(&mut self) -> io::Result<Observation>;
    fn write(&mut self, approved: Approved<'_>) -> io::Result<()>;
}

impl<T: Surface + ?Sized> Surface for &mut T {
    fn focused(&self) -> Option<&str> {
        (**self).focused()
    }
    fn can_present(&self, changes: &[Change]) -> bool {
        (**self).can_present(changes)
    }
    fn read(&mut self) -> io::Result<Observation> {
        (**self).read()
    }
    fn write(&mut self, approved: Approved<'_>) -> io::Result<()> {
        (**self).write(approved)
    }
    fn committed(&self) -> Option<&Observation> {
        (**self).committed()
    }
    fn demonstrated(&self, field: &str) -> bool {
        (**self).demonstrated(field)
    }
}
