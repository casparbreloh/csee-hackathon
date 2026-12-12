#![cfg(target_os = "macos")]

#[path = "../src/macos/text/ax/delivery.rs"]
mod delivery;

use agent_desktop_core::{
    AdapterError, AppInfo, Deadline, DeliverySemantics, InteractionLease, ObservationOps,
    ProcessId, ProcessIdentity, SystemOps,
};
use carry_desktop::locate::Foreground;
use delivery::{FocusedEdit, FocusedTextOps};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Desktop {
    held: Arc<()>,
    readings: Mutex<Vec<&'static str>>,
    writes: Mutex<Vec<String>>,
}

impl Desktop {
    fn new(second: &'static str) -> Self {
        Self {
            readings: Mutex::new(vec![second, "preview"]),
            ..Default::default()
        }
    }

    fn send(
        &self,
        current: bool,
        result: DeliverySemantics,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let owner = Foreground {
            bundle: "example.notes".into(),
            process: ProcessIdentity::new(ProcessId::new(77), "preview"),
        };
        let Some(lease) = owner.acquire(self) else {
            return Ok(false);
        };
        self.insert_focused_text(&lease, Edit(self, result, owner), &mut || {
            self.check_lease();
            current
        })
    }

    fn check_lease(&self) {
        assert_eq!(Arc::strong_count(&self.held), 2);
    }
}

impl SystemOps for Desktop {
    fn acquire_interaction_lease(
        &self,
        deadline: Deadline,
    ) -> Result<InteractionLease, AdapterError> {
        InteractionLease::guarded(deadline, self.held.clone())
    }
}

impl ObservationOps for Desktop {
    fn focused_app(&self, _: Deadline) -> Result<Option<AppInfo>, AdapterError> {
        self.check_lease();
        Ok(Some(AppInfo {
            pid: ProcessId::new(77),
            bundle_id: Some("example.notes".into()),
            name: "Notes".into(),
            aliases: vec![],
            presentation: None,
            process_instance: self.readings.lock().unwrap().pop().map(str::to_owned),
        }))
    }
}

impl FocusedTextOps for Desktop {}

struct Edit<'a>(&'a Desktop, DeliverySemantics, Foreground);

impl FocusedEdit for Edit<'_> {
    fn owner(&self) -> &Foreground {
        &self.2
    }

    fn dispatch(self, _: &InteractionLease) -> DeliverySemantics {
        self.0.check_lease();
        self.0.writes.lock().unwrap().push(" Zürich 🐦".into());
        self.1
    }
}

#[test]
fn the_lease_covers_final_observation_and_one_delivery() {
    let d = Desktop::new("preview");
    assert!(
        d.send(true, DeliverySemantics::DeliveredUnverified)
            .unwrap()
    );
    assert_eq!(*d.writes.lock().unwrap(), [" Zürich 🐦"]);
    assert_eq!(Arc::strong_count(&d.held), 1);
    assert!(d.readings.lock().unwrap().is_empty());
}

#[test]
fn reusing_a_pid_after_final_validation_cancels_the_edit() {
    let d = Desktop::new("restarted");
    assert!(
        !d.send(true, DeliverySemantics::DeliveredUnverified)
            .unwrap()
    );
    assert!(d.writes.lock().unwrap().is_empty());
}

#[test]
fn cancellation_while_waiting_for_the_lease_skips_dispatch() {
    let d = Desktop::new("preview");
    assert!(
        !d.send(false, DeliverySemantics::DeliveredUnverified)
            .unwrap()
    );
    assert!(d.writes.lock().unwrap().is_empty());
}

#[test]
fn uncertain_delivery_stops_without_a_second_attempt() {
    let d = Desktop::new("preview");
    assert!(d.send(true, DeliverySemantics::DeliveryUncertain).is_err());
    assert_eq!(d.writes.lock().unwrap().len(), 1);
}
