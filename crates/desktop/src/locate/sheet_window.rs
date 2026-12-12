use super::Foreground;
use crate::marker::Rect;
use agent_desktop_core::{Deadline, InteractionLease, ObservationOps, SystemOps};

#[derive(Clone, Debug, PartialEq)]
pub struct SheetWindow {
    pub number: u32,
    pub bounds: Rect,
    owner: Foreground,
}

impl SheetWindow {
    pub fn focused(
        desktop: &(impl ObservationOps + SystemOps),
        bundle: &str,
        number: u32,
    ) -> Option<Self> {
        let deadline = Deadline::after(250).ok()?;
        let owner = Foreground::capture(desktop, bundle, deadline)?;
        if number == 0 {
            return None;
        }
        let window = desktop.focused_window(deadline).ok()??;
        let bounds = window.bounds?.validate().ok()?;
        (window.id == format!("w-{number}")
            && window.pid == owner.process.pid
            && window.process_instance.as_ref() == Some(&owner.process.instance)
            && window.state.is_focused
            && window.state.visible == Some(true)
            && window.state.minimized != Some(true)
            && bounds.width > 0.
            && bounds.height > 0.)
            .then_some(Self {
                number,
                bounds: Rect {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: bounds.height,
                },
                owner,
            })
    }
    pub fn acquire(&self, desktop: &(impl ObservationOps + SystemOps)) -> Option<InteractionLease> {
        let lease = self.owner.acquire(desktop)?;
        (Self::focused(desktop, &self.owner.bundle, self.number).as_ref() == Some(self)
            && !lease.deadline().is_expired())
        .then_some(lease)
    }
}
