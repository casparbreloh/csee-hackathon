use crate::{Offer, Outcome, PurchaseDesk, Request};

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
