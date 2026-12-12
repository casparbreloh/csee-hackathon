use crate::{
    Approval, Offer, OfferExit, Outcome, PurchaseDesk, Request,
    plan::{Cell, Change, Target},
    trace::{Execution, Feedback, Resolution},
};
use carry_trace::{Attempt, Emitter, Fact, ResultKind, Stage};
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
    fn apply_if(
        &mut self,
        change: &Change,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, Self::Error> {
        if current() {
            self.apply(change)
        } else {
            Ok(false)
        }
    }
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

pub(crate) type ExecutionTrace<'a> = Option<(&'a Attempt, &'a str)>;

pub fn execute<E>(steps: &mut [Step<'_, E>]) -> Vec<Applied<E>> {
    run(steps, &mut || true, None).0
}

fn report<E>(trace: ExecutionTrace<'_>, index: usize, stage: Stage, value: &Result<bool, E>) {
    if let Some((attempt, id)) = trace {
        let result = match value {
            Ok(true) => ResultKind::Passed,
            Ok(false) => ResultKind::Rejected,
            Err(_) => ResultKind::Error,
        };
        attempt.emit(
            Emitter::Agent,
            Fact::Effect {
                index,
                stage,
                result,
            },
            Some(id),
        );
    }
}

fn verify<E>(
    adapter: &mut dyn Adapter<Error = E>,
    change: &Change,
    effect: &mut Effect,
    trace: ExecutionTrace<'_>,
    index: usize,
) -> Outcome {
    let read = effect.readback.measure(|| adapter.holds(change));
    report(trace, index, Stage::ReadBack, &read);
    match read {
        Ok(true) => Outcome::Verified,
        _ => Outcome::Unverified,
    }
}

fn run<E>(
    steps: &mut [Step<'_, E>],
    current: &mut dyn FnMut() -> bool,
    trace: ExecutionTrace<'_>,
) -> (Vec<Applied<E>>, Vec<Effect>) {
    let count = steps.len();
    let mut effects = vec![Effect::default(); count];
    let mut applied: Vec<Applied<E>> = (0..count).map(|_| Applied::Skipped).collect();
    for (index, ((change, adapter), effect)) in steps.iter_mut().zip(&mut effects).enumerate() {
        let checked = effect
            .precheck
            .measure(|| adapter.current(change).map(|ok| ok && current()));
        report(trace, index, Stage::Precheck, &checked);
        match checked {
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
    let mut attempted = 0;
    for (index, ((change, adapter), effect)) in steps.iter_mut().zip(&mut effects).enumerate() {
        let written = effect
            .movement
            .measure(|| adapter.apply_if(change, current));
        report(trace, index, Stage::Write, &written);
        let result = match written {
            Err(error) => Applied::Failed(error),
            Ok(false) => Applied::Outcome(Outcome::ContextChanged),
            Ok(true) => Applied::Outcome(verify(*adapter, change, effect, trace, index)),
        };
        let verified = matches!(result, Applied::Outcome(Outcome::Verified));
        applied[index] = result;
        attempted = index + 1;
        if !verified {
            break;
        }
    }
    for (index, ((change, adapter), effect)) in steps
        .iter_mut()
        .zip(&mut effects)
        .enumerate()
        .take(attempted.saturating_sub(1))
    {
        applied[index] = Applied::Outcome(verify(*adapter, change, effect, trace, index));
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

impl Approval<'_> {
    pub fn accept_changes<E>(self, steps: &mut [Step<'_, E>]) -> Vec<Applied<E>> {
        self.accept_changes_if(steps, &mut || true, None)
    }

    pub(crate) fn accept_changes_if<E>(
        self,
        steps: &mut [Step<'_, E>],
        current: &mut dyn FnMut() -> bool,
        trace: ExecutionTrace<'_>,
    ) -> Vec<Applied<E>> {
        let matches = self
            .changes
            .iter()
            .eq(steps.iter().map(|(change, _)| *change));
        self.resolve(steps, matches, current, trace)
    }

    pub fn accept_primary<E>(self, steps: &mut [Step<'_, E>]) -> Vec<Applied<E>> {
        let primary = self
            .changes
            .iter()
            .position(|change| change.target.in_place())
            .or((!self.changes.is_empty()).then_some(0));
        let matches = primary.is_some_and(|first| {
            let shown = &self.changes[first];
            self.changes
                .iter()
                .enumerate()
                .filter(|(index, change)| {
                    *index == first
                        || change.app != shown.app
                        || change.target.kind() != shown.target.kind()
                })
                .map(|(_, change)| change)
                .eq(steps.iter().map(|(change, _)| *change))
        });
        self.resolve(steps, matches, &mut || true, None)
    }

    fn resolve<E>(
        self,
        steps: &mut [Step<'_, E>],
        matches: bool,
        current: &mut dyn FnMut() -> bool,
        trace: ExecutionTrace<'_>,
    ) -> Vec<Applied<E>> {
        if !matches {
            self.end(OfferExit::ContextChanged);
            return steps.iter().map(|_| Applied::Skipped).collect();
        }
        self.feedback.accept_changes(steps, current, trace)
    }

    pub fn end(self, exit: OfferExit) {
        self.feedback.end(exit);
    }
}

impl Resolution {
    fn accept_changes<E>(
        self,
        steps: &mut [Step<'_, E>],
        current: &mut dyn FnMut() -> bool,
        trace: ExecutionTrace<'_>,
    ) -> Vec<Applied<E>> {
        let start = SystemTime::now();
        let timer = Instant::now();
        let (applied, effects) = run(steps, current, trace);
        if let Some((attempt, id)) = trace {
            let verified = !applied.is_empty()
                && applied
                    .iter()
                    .all(|effect| matches!(effect, Applied::Outcome(Outcome::Verified)));
            attempt.emit(
                Emitter::Agent,
                Fact::ExecutionFinished { verified },
                Some(id),
            );
        }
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

    fn end(self, exit: OfferExit) {
        self.record(Feedback::Closed(exit));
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

    pub fn end(self, exit: OfferExit) {
        self.feedback.end(exit);
    }

    pub fn accept<D: PurchaseDesk>(self, desk: &mut D) -> Result<Outcome, D::Error> {
        match self.accept_each(&mut [desk]).pop() {
            Some(Applied::Outcome(outcome)) => Ok(outcome),
            Some(Applied::Failed(error)) => Err(error),
            _ => unreachable!("a single desk always receives a move attempt"),
        }
    }

    pub fn accept_each<E>(self, desks: &mut [&mut dyn PurchaseDesk<Error = E>]) -> Vec<Applied<E>> {
        let change = self.change();
        let Self {
            feedback,
            request,
            destination,
            ..
        } = self;
        let mut routes: Vec<Route<'_, E>> = desks
            .iter_mut()
            .map(|desk| Route {
                desk: &mut **desk,
                request: &request,
                destination: &destination,
            })
            .collect();
        let mut steps: Vec<Step<'_, E>> = routes
            .iter_mut()
            .map(|route| (&change, route as &mut dyn Adapter<Error = E>))
            .collect();
        feedback.accept_changes(&mut steps, &mut || true, None)
    }

    pub fn bind(self, changes: &[Change]) -> Option<Approval<'_>> {
        let matches = |change: &Change| match &change.target {
            Target::Cells { row, values, .. } => {
                row == &self.request.id
                    && matches!(values.as_slice(), [cell]
                    if cell.column == "Queue" && cell.value == self.destination && !cell.guessed)
            }
            Target::File { name, from, to } => {
                let file = std::path::Path::new(name);
                file.file_name() == Some(name.as_ref())
                    && file.file_stem() == Some(self.request.id.as_ref())
                    && from == &self.request.queue
                    && to == &self.destination
            }
            Target::Text { .. } => false,
        };
        (!changes.is_empty() && changes.iter().all(matches)).then_some(Approval {
            feedback: self.feedback,
            changes,
        })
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

impl Approval<'_> {
    pub fn accept_table<S: crate::table::Sheet>(
        self,
        sheet: &mut S,
        expected: &[Vec<String>],
        mut current: impl FnMut() -> bool,
    ) -> bool {
        let Some((table, edits)) = crate::table::selection(self.changes, expected) else {
            self.end(OfferExit::ContextChanged);
            return false;
        };
        let start = SystemTime::now();
        let timer = Instant::now();
        let mut effect = Effect::default();
        let ready = effect
            .precheck
            .measure(|| sheet.grid(table).ok().as_deref() == Some(expected) && current());
        let outcome = if !ready {
            Outcome::ContextChanged
        } else {
            let written = effect.movement.measure(|| sheet.write(table, &edits));
            let mut after = expected.to_vec();
            for edit in edits {
                after[edit.row][edit.column] = edit.value;
            }
            match written {
                Ok(false) => Outcome::ContextChanged,
                Ok(true)
                    if effect
                        .readback
                        .measure(|| sheet.grid(table).ok() == Some(after)) =>
                {
                    Outcome::Verified
                }
                _ => Outcome::Unverified,
            }
        };
        self.feedback.record(Feedback::Executed(Execution {
            start,
            duration: timer.elapsed(),
            outcome: Some(outcome),
            effects: vec![effect],
        }));
        outcome == Outcome::Verified
    }
}
