use agent_desktop_core::{Deadline, InteractionLease, ObservationOps, ProcessIdentity, SystemOps};

#[derive(Clone, Debug, PartialEq)]
pub struct Foreground {
    pub process: ProcessIdentity,
    pub bundle: String,
}

impl Foreground {
    pub fn capture(
        desktop: &impl ObservationOps,
        bundle: &str,
        deadline: Deadline,
    ) -> Option<Self> {
        let app = desktop.focused_app(deadline).ok()??;
        if app.bundle_id.as_deref() != Some(bundle) || bundle.is_empty() || app.pid.get() == 0 {
            return None;
        }
        let instance = app.process_instance.filter(|token| !token.is_empty())?;
        Some(Self {
            process: ProcessIdentity::new(app.pid, instance),
            bundle: bundle.into(),
        })
    }

    pub fn acquire(&self, desktop: &(impl ObservationOps + SystemOps)) -> Option<InteractionLease> {
        let deadline = Deadline::after(160).ok()?;
        let lease = desktop.acquire_interaction_lease(deadline).ok()?;
        (Self::capture(desktop, &self.bundle, deadline).as_ref() == Some(self)
            && !deadline.is_expired())
        .then_some(lease)
    }
}
