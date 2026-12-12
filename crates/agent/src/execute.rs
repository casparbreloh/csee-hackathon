use crate::{
    Offer, OfferExit, Outcome, PurchaseDesk, Request,
    trace::{Execution, Feedback},
};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, PartialEq)]
pub enum Applied<E> {
    Outcome(Outcome),
    Failed(E),
    Skipped,
}

#[derive(Clone, Default)]
pub(crate) struct Timing {
    pub calls: usize,
    pub elapsed: Duration,
}

impl Timing {
    fn measure<T>(&mut self, call: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = call();
        self.elapsed += start.elapsed();
        self.calls += 1;
        result
    }
}

#[derive(Clone, Default)]
pub(crate) struct Effect {
    pub movement: Timing,
    pub readback: Timing,
}

impl Offer {
    fn verify<D: PurchaseDesk + ?Sized>(&self, desk: &mut D, effect: &mut Effect) -> Outcome {
        let row = effect
            .readback
            .measure(|| desk.read_request(&self.request.id));
        match row {
            Ok(Some(row)) if row.id == self.request.id && row.queue == self.destination => {
                Outcome::Verified
            }
            _ => Outcome::Unverified,
        }
    }

    fn apply<D: PurchaseDesk + ?Sized>(
        &self,
        desk: &mut D,
        effect: &mut Effect,
    ) -> Result<Outcome, D::Error> {
        if !effect
            .movement
            .measure(|| desk.move_if_current(&self.request, &self.destination))?
        {
            return Ok(Outcome::ContextChanged);
        }
        Ok(self.verify(desk, effect))
    }

    pub fn end(self, exit: OfferExit) {
        self.record(Feedback::Closed(exit));
    }

    fn record(self, feedback: Feedback) {
        if let Some(slot) = self.feedback.upgrade() {
            let _ = slot.set(feedback);
        }
    }

    pub fn accept<D: PurchaseDesk>(self, desk: &mut D) -> Result<Outcome, D::Error> {
        if self.feedback.strong_count() == 0 {
            return self.apply(desk, &mut Effect::default());
        }
        match self.accept_each(&mut [desk]).pop() {
            Some(Applied::Outcome(outcome)) => Ok(outcome),
            Some(Applied::Failed(error)) => Err(error),
            _ => unreachable!("a single desk always receives a move attempt"),
        }
    }

    pub fn accept_each<E>(self, desks: &mut [&mut dyn PurchaseDesk<Error = E>]) -> Vec<Applied<E>> {
        let start = SystemTime::now();
        let timer = Instant::now();
        let mut effects = vec![Effect::default(); desks.len()];
        let mut applied = Vec::with_capacity(desks.len());
        for (desk, effect) in desks.iter_mut().zip(&mut effects) {
            let result = self
                .apply(*desk, effect)
                .map_or_else(Applied::Failed, Applied::Outcome);
            let verified = matches!(result, Applied::Outcome(Outcome::Verified));
            applied.push(result);
            if !verified {
                break;
            }
        }
        for index in 0..applied.len().saturating_sub(1) {
            applied[index] = Applied::Outcome(self.verify(desks[index], &mut effects[index]));
        }
        applied.resize_with(desks.len(), || Applied::Skipped);
        let outcome = match applied
            .iter()
            .rfind(|step| !matches!(step, Applied::Outcome(Outcome::Verified) | Applied::Skipped))
            .or_else(|| applied.last())
        {
            Some(Applied::Outcome(outcome)) => Some(*outcome),
            _ => None,
        };
        self.record(Feedback::Executed(Execution {
            start,
            duration: timer.elapsed(),
            outcome,
            effects,
        }));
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
