mod support;

use carry_agent::Outcome::{ContextChanged, Unverified, Verified};
use carry_agent::{Decision, Offer, PurchaseDesk, Request};
use serde_json::json;
use support::{context, decision};

fn request(id: &str, queue: &str) -> Request {
    Request {
        id: id.into(),
        queue: queue.into(),
    }
}

async fn offer() -> Offer {
    let mut input = context();
    input.recent[0].activity = "Finished reading request for a renewal".into();
    let choice = json!({"kind": "offer", "example_id": "P-102"});
    let Decision::Offer(offer) = decision(&input, choice).await else {
        panic!("expected a Purchasing offer");
    };
    offer
}

struct Desk {
    current: Result<Request, &'static str>,
    readback: Result<Option<Request>, &'static str>,
    calls: Vec<&'static str>,
}

impl PurchaseDesk for Desk {
    type Error = &'static str;

    fn move_if_current(
        &mut self,
        expected: &Request,
        destination: &str,
    ) -> Result<bool, Self::Error> {
        self.calls.push("move");
        assert_eq!(expected, &request("P-104", "Intake"));
        assert_eq!(destination, "Purchasing");
        Ok(self.current.clone()? == *expected)
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>, Self::Error> {
        self.calls.push("read");
        assert_eq!(id, "P-104");
        self.readback.clone()
    }
}

#[tokio::test]
async fn changed_selection_or_move_error_stops_before_readback() {
    for (current, expected) in [
        (Ok(request("P-105", "Intake")), Ok(ContextChanged)),
        (Ok(request("P-104", "Approved")), Ok(ContextChanged)),
        (Ok(request("P-104", "Purchasing")), Ok(ContextChanged)),
        (Err("move failed"), Err("move failed")),
    ] {
        let mut desk = Desk {
            current,
            readback: Ok(Some(request("P-104", "Purchasing"))),
            calls: vec![],
        };
        assert_eq!(offer().await.accept(&mut desk), expected);
        assert_eq!(desk.calls, ["move"]);
    }
}

#[tokio::test]
async fn only_a_fresh_read_of_the_promised_item_and_destination_verifies() {
    for (readback, expected) in [
        (Ok(Some(request("P-104", "Purchasing"))), Verified),
        (Ok(Some(request("P-105", "Purchasing"))), Unverified),
        (Ok(Some(request("p-104", "Purchasing"))), Unverified),
        (Ok(Some(request("P-104", "purchasing"))), Unverified),
        (Ok(Some(request("P-104", "Purchasing "))), Unverified),
        (Ok(Some(request("P-104", "Vendor review"))), Unverified),
        (Ok(Some(request("P-104", "Intake"))), Unverified),
        (Ok(None), Unverified),
        (Err("read failed"), Unverified),
    ] {
        let mut desk = Desk {
            current: Ok(request("P-104", "Intake")),
            readback,
            calls: vec![],
        };
        assert_eq!(offer().await.accept(&mut desk), Ok(expected));
        assert_eq!(desk.calls, ["move", "read"]);
    }
}
