use crate::{
    Offer, Outcome, PurchaseDesk, Request, Trace,
    trace::{Execution, Feedback},
};
use std::time::{Instant, SystemTime};

#[derive(Debug, PartialEq)]
pub enum Applied<E> {
    Outcome(Outcome),
    Failed(E),
    Skipped,
}

impl Offer {
    pub fn accept_each<E>(self, desks: &mut [&mut dyn PurchaseDesk<Error = E>]) -> Vec<Applied<E>> {
        let mut applied = Vec::with_capacity(desks.len());
        let mut stopped = false;
        for desk in desks.iter_mut() {
            if stopped {
                applied.push(Applied::Skipped);
                continue;
            }
            let result = match self.clone().accept(desk) {
                Ok(outcome) => Applied::Outcome(outcome),
                Err(error) => Applied::Failed(error),
            };
            stopped = !matches!(result, Applied::Outcome(Outcome::Verified));
            applied.push(result);
        }
        applied
    }
}

impl Trace {
    pub fn accept_each<E>(
        &mut self,
        offer: Offer,
        desks: &mut [&mut dyn PurchaseDesk<Error = E>],
    ) -> Vec<Applied<E>> {
        let start = SystemTime::now();
        let timer = Instant::now();
        let applied = offer.accept_each(desks);
        let outcome = applied
            .iter()
            .find(|result| !matches!(result, Applied::Outcome(Outcome::Verified)))
            .map_or(Some(Outcome::Verified), |result| match result {
                Applied::Outcome(outcome) => Some(*outcome),
                _ => None,
            });
        self.feedback = Feedback::Accepted(Execution {
            start,
            duration: timer.elapsed(),
            outcome,
        });
        applied
    }
}

impl<T: PurchaseDesk + ?Sized> PurchaseDesk for &mut T {
    type Error = T::Error;

    fn move_if_current(
        &mut self,
        expected: &Request,
        destination: &str,
    ) -> Result<bool, Self::Error> {
        (**self).move_if_current(expected, destination)
    }

    fn read_request(&mut self, id: &str) -> Result<Option<Request>, Self::Error> {
        (**self).read_request(id)
    }
}
