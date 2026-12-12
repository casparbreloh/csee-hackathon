use agent_desktop_core::{DeliverySemantics, InteractionLease, ObservationOps};
use agent_desktop_macos::MacOSAdapter;
use carry_desktop::locate::Foreground;
use std::error::Error;

pub trait FocusedEdit {
    fn owner(&self) -> &Foreground;
    fn dispatch(self, lease: &InteractionLease) -> DeliverySemantics;
}

pub trait FocusedTextOps: ObservationOps + Sized {
    fn insert_focused_text(
        &self,
        lease: &InteractionLease,
        edit: impl FocusedEdit,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Box<dyn Error>> {
        let owner = edit.owner();
        let deadline = lease.deadline();
        if deadline.is_expired()
            || !current()
            || Foreground::capture(self, &owner.bundle, deadline).as_ref() != Some(owner)
            || deadline.is_expired()
        {
            return Ok(false);
        }
        match edit.dispatch(lease) {
            DeliverySemantics::NotDelivered => Ok(false),
            DeliverySemantics::DeliveredUnverified | DeliverySemantics::DeliveredVerified => {
                Ok(true)
            }
            DeliverySemantics::DeliveryUncertain | DeliverySemantics::Unknown => {
                Err("The focused field did not confirm insertion".into())
            }
        }
    }
}

impl FocusedTextOps for MacOSAdapter {}
