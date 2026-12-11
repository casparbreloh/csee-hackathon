mod support;

use carry_agent::Outcome::{ContextChanged, Unverified, Verified};
use carry_agent::{Applied, Decision, Offer, PurchaseDesk, Request};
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
    let choice = json!({"kind": "offer", "source_id": "P-102"});
    let Decision::Offer(offer) = decision(&input, choice).await else {
        panic!("expected a Purchasing offer");
    };
    offer
}

struct Desk {
    current: Result<Request, &'static str>,
    reads: std::vec::IntoIter<Result<Option<Request>, &'static str>>,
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
        self.reads.next().expect("unexpected read")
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
            reads: vec![].into_iter(),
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
            reads: vec![readback].into_iter(),
            calls: vec![],
        };
        assert_eq!(offer().await.accept(&mut desk), Ok(expected));
        assert_eq!(desk.calls, ["move", "read"]);
    }
}

#[tokio::test]
async fn each_earlier_desk_must_still_match_even_after_a_failed_confirmation() {
    let moved = Ok(Some(request("P-104", "Purchasing")));
    for confirmation in [
        Ok(Some(request("P-104", "Intake"))),
        Ok(Some(request("p-104", "Purchasing"))),
        Ok(Some(request("P-104", "Purchasing "))),
        Ok(None),
        Err("read failed"),
    ] {
        let desk = |reads: Vec<_>| Desk {
            current: Ok(request("P-104", "Intake")),
            reads: reads.into_iter(),
            calls: vec![],
        };
        let mut first = desk(vec![moved.clone(), confirmation]);
        let mut second = desk(vec![moved.clone(), Ok(None)]);
        let mut last = desk(vec![moved.clone()]);
        let results = offer()
            .await
            .accept_each(&mut [&mut first, &mut second, &mut last]);
        assert_eq!(
            results,
            [Unverified, Unverified, Verified].map(Applied::Outcome)
        );
        assert_eq!(first.calls, ["move", "read", "read"]);
        assert_eq!(second.calls, first.calls);
        assert_eq!(last.calls, ["move", "read"]);
    }
}
