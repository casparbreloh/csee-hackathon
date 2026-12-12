use crate::{
    Offer, Outcome, PurchaseDesk, Request, Trace,
    plan::{Cell, Change, Target},
    trace::{Execution, Feedback},
};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, PartialEq)]
pub enum Applied<E> {
    Outcome(Outcome),
    Failed(E),
    Skipped,
}

pub trait Adapter {
    type Error;
    fn current(&mut self, change: &Change) -> Result<bool, Self::Error>;
    fn apply(&mut self, change: &Change) -> Result<bool, Self::Error>;
    fn holds(&mut self, change: &Change) -> Result<bool, Self::Error>;
}

pub type Step<'a, E> = (&'a Change, &'a mut dyn Adapter<Error = E>);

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
    pub precheck: Timing,
    pub movement: Timing,
    pub readback: Timing,
}

pub fn execute<E>(steps: &mut [Step<'_, E>]) -> Vec<Applied<E>> {
    run(steps).0
}

fn verify<E>(
    adapter: &mut dyn Adapter<Error = E>,
    change: &Change,
    effect: &mut Effect,
) -> Outcome {
    match effect.readback.measure(|| adapter.holds(change)) {
        Ok(true) => Outcome::Verified,
        _ => Outcome::Unverified,
    }
}

fn run<E>(steps: &mut [Step<'_, E>]) -> (Vec<Applied<E>>, Vec<Effect>) {
    let count = steps.len();
    let mut effects = vec![Effect::default(); count];
    let mut applied: Vec<Applied<E>> = (0..count).map(|_| Applied::Skipped).collect();
    for (index, ((change, adapter), effect)) in steps.iter_mut().zip(&mut effects).enumerate() {
        match effect.precheck.measure(|| adapter.current(change)) {
            Ok(true) => {}
            Ok(false) => {
                applied[index] = Applied::Outcome(Outcome::ContextChanged);
                return (applied, effects);
            }
            Err(error) => {
                applied[index] = Applied::Failed(error);
                return (applied, effects);
            }
        }
    }
    let mut last_attempt = 0;
    for (index, ((change, adapter), effect)) in steps.iter_mut().zip(&mut effects).enumerate() {
        last_attempt = index;
        let result = match effect.movement.measure(|| adapter.apply(change)) {
            Err(error) => Applied::Failed(error),
            Ok(false) => Applied::Outcome(Outcome::ContextChanged),
            Ok(true) => Applied::Outcome(verify(*adapter, change, effect)),
        };
        let verified = matches!(result, Applied::Outcome(Outcome::Verified));
        applied[index] = result;
        if !verified {
            break;
        }
    }
    for (index, ((change, adapter), effect)) in steps
        .iter_mut()
        .zip(&mut effects)
        .enumerate()
        .take(last_attempt)
    {
        applied[index] = Applied::Outcome(verify(*adapter, change, effect));
    }
    (applied, effects)
}

struct Route<'a, E> {
    desk: &'a mut dyn PurchaseDesk<Error = E>,
    request: &'a Request,
    destination: &'a str,
}

impl<E> Adapter for Route<'_, E> {
    type Error = E;

    fn current(&mut self, _: &Change) -> Result<bool, E> {
        Ok(true)
    }

    fn apply(&mut self, _: &Change) -> Result<bool, E> {
        self.desk.move_if_current(self.request, self.destination)
    }

    fn holds(&mut self, _: &Change) -> Result<bool, E> {
        Ok(matches!(self.desk.read_request(&self.request.id)?,
            Some(row) if row.id == self.request.id && row.queue == self.destination))
    }
}

impl Offer {
    fn change(&self) -> Change {
        Change {
            app: String::new(),
            summary: self.plan().action.title(),
            target: Target::Cells {
                table: String::new(),
                row: self.request.id.clone(),
                values: vec![Cell {
                    column: "queue".into(),
                    value: self.destination.clone(),
                    before: None,
                    guessed: false,
                }],
            },
        }
    }

    pub fn accept<D: PurchaseDesk>(self, desk: &mut D) -> Result<Outcome, D::Error> {
        single(self.accept_each(&mut [desk]))
    }

    pub fn accept_each<E>(self, desks: &mut [&mut dyn PurchaseDesk<Error = E>]) -> Vec<Applied<E>> {
        self.execute(desks).0
    }

    fn execute<E>(
        &self,
        desks: &mut [&mut dyn PurchaseDesk<Error = E>],
    ) -> (Vec<Applied<E>>, Vec<Effect>) {
        let change = self.change();
        let mut routes: Vec<Route<'_, E>> = desks
            .iter_mut()
            .map(|desk| Route {
                desk: &mut **desk,
                request: &self.request,
                destination: &self.destination,
            })
            .collect();
        let mut steps: Vec<Step<'_, E>> = routes
            .iter_mut()
            .map(|route| (&change, route as &mut dyn Adapter<Error = E>))
            .collect();
        run(&mut steps)
    }
}

fn single<E>(mut applied: Vec<Applied<E>>) -> Result<Outcome, E> {
    match applied.pop() {
        Some(Applied::Outcome(outcome)) => Ok(outcome),
        Some(Applied::Failed(error)) => Err(error),
        _ => unreachable!("a single change always receives a move attempt"),
    }
}

impl Trace {
    pub fn accept<D: PurchaseDesk>(
        &mut self,
        offer: Offer,
        desk: &mut D,
    ) -> Result<Outcome, D::Error> {
        single(self.accept_each(offer, &mut [desk]))
    }

    pub fn accept_each<E>(
        &mut self,
        offer: Offer,
        desks: &mut [&mut dyn PurchaseDesk<Error = E>],
    ) -> Vec<Applied<E>> {
        self.record(|| offer.execute(desks))
    }

    pub fn accept_changes<E>(&mut self, steps: &mut [Step<'_, E>]) -> Vec<Applied<E>> {
        self.record(|| run(steps))
    }

    fn record<E>(
        &mut self,
        execute: impl FnOnce() -> (Vec<Applied<E>>, Vec<Effect>),
    ) -> Vec<Applied<E>> {
        let start = SystemTime::now();
        let timer = Instant::now();
        let (applied, effects) = execute();
        let outcome = match applied
            .iter()
            .rfind(|result| {
                !matches!(
                    result,
                    Applied::Skipped | Applied::Outcome(Outcome::Verified)
                )
            })
            .or_else(|| applied.last())
        {
            Some(Applied::Outcome(outcome)) => Some(*outcome),
            _ => None,
        };
        self.feedback = Feedback::Accepted(Execution {
            start,
            duration: timer.elapsed(),
            outcome,
            effects,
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
