use carry_agent::{Context, Outcome, PurchaseDesk, Request};
use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Wait,
    Ask,
    Offer(String),
    #[serde(rename = "offer")]
    Preview,
}

pub struct Case {
    pub name: &'static str,
    pub input: Context,
    pub action: Action,
    pub outcome: Option<Outcome>,
    pub desk: Desk,
    pub expects_model: bool,
}

pub struct Desk {
    selected: Request,
    readable: bool,
}

impl PurchaseDesk for Desk {
    type Error = &'static str;

    fn move_if_current(
        &mut self,
        expected: &Request,
        destination: &str,
    ) -> Result<bool, Self::Error> {
        if self.selected != *expected {
            return Ok(false);
        }
        self.selected.queue = destination.into();
        Ok(true)
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>, Self::Error> {
        if !self.readable {
            return Err("unavailable");
        }
        Ok((self.selected.id == id).then(|| self.selected.clone()))
    }
}

pub fn cases() -> [Case; 8] {
    use Action::{Ask, Offer, Wait};
    use Outcome::{ContextChanged, Unverified, Verified};

    let base: Context = serde_json::from_str(include_str!("../../../tests/fixtures/purchase.json"))
        .expect("valid purchase fixture");
    let mut reversed = base.clone();
    let (a, b) = reversed.demonstrations.split_at_mut(1);
    std::mem::swap(&mut a[0].events[0].activity, &mut b[0].events[0].activity);

    let mut renewal = base.clone();
    renewal.recent[0].activity = "Finished reading request for a renewal".into();
    let mut missing = base.clone();
    missing.recent[0].activity = "Finished reading request. Vendor category is blank".into();
    let mut busy = base.clone();
    busy.recent[1].activity = "Typing a note on this request in Intake".into();
    let mut conflicting = base.clone();
    conflicting.demonstrations[1].events[0].activity = "Read request for a new vendor".into();

    let case = |name, input: Context, action, outcome| Case {
        name,
        expects_model: true,
        desk: Desk {
            selected: input.selected.clone().expect("selected request"),
            readable: true,
        },
        input,
        action,
        outcome,
    };
    let vendor = || Offer("Vendor review".into());
    let purchasing = || Offer("Purchasing".into());
    let mut stale = case(
        "changed-selection",
        base.clone(),
        vendor(),
        Some(ContextChanged),
    );
    stale.input.recent[0].activity = "Reviewed a first-time vendor registration".into();
    stale.desk.selected.id = "P-105".into();
    let mut failed = case("failed-readback", base.clone(), vendor(), Some(Unverified));
    failed.input.recent[0].activity = "Finished reading an application from a new supplier".into();
    failed.desk.readable = false;

    [
        case("new-vendor", base, vendor(), Some(Verified)),
        case(
            "reversed-convention",
            reversed,
            purchasing(),
            Some(Verified),
        ),
        case("renewal", renewal, purchasing(), Some(Verified)),
        case("missing-category", missing, Ask, None),
        case("editing", busy, Wait, None),
        Case {
            expects_model: false,
            ..case("conflicting-evidence", conflicting, Wait, None)
        },
        stale,
        failed,
    ]
}
