use crate::execute::ExecutionTrace;
use crate::{
    Adapter, Applied, Approval, Change, OfferExit, Receipt, Routine, Step, receipt::receipt,
    trace::Resolution,
};
use carry_trace::{Emitter, Fact, ResultKind};
use std::fmt::Display;

pub struct RoutineOffer {
    pub(crate) feedback: Resolution,
    pub(crate) routine: Routine,
    pub(crate) changes: Vec<Change>,
    pub(crate) runs: usize,
    pub(crate) source_id: String,
}

pub struct Prepared {
    pub(crate) routine: Routine,
    pub(crate) changes: Vec<Change>,
    pub(crate) runs: usize,
    pub(crate) source_id: String,
}

impl Prepared {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }
}

pub struct Executed<E> {
    pub changes: Vec<Change>,
    pub applied: Vec<Applied<E>>,
}

impl<E: Display> Executed<E> {
    pub fn receipt(&self) -> Receipt {
        receipt(&self.changes, &self.applied)
    }
}

pub(crate) struct Unavailable<E>(pub(crate) Option<E>);

impl<E> Adapter for Unavailable<E> {
    type Error = E;

    fn current(&mut self, _: &Change) -> Result<bool, E> {
        self.0.take().map_or(Ok(false), Err)
    }

    fn apply(&mut self, _: &Change) -> Result<bool, E> {
        Ok(false)
    }

    fn holds(&mut self, _: &Change) -> Result<bool, E> {
        Ok(false)
    }
}

impl RoutineOffer {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn runs(&self) -> usize {
        self.runs
    }

    pub fn source_id(&self) -> &str {
        &self.source_id
    }

    pub fn end(self, exit: OfferExit) {
        Approval {
            feedback: self.feedback,
            changes: &self.changes,
        }
        .end(exit);
    }

    pub fn accept<'s, E: 's>(
        self,
        current: &Routine,
        adapter: impl FnMut(&Change) -> Result<Box<dyn Adapter<Error = E> + 's>, E>,
    ) -> Option<Executed<E>> {
        self.accept_if(current, adapter, &mut || true, None)
    }

    pub(crate) fn accept_if<'s, E: 's>(
        self,
        current: &Routine,
        mut adapter: impl FnMut(&Change) -> Result<Box<dyn Adapter<Error = E> + 's>, E>,
        valid: &mut dyn FnMut() -> bool,
        trace: ExecutionTrace<'_>,
    ) -> Option<Executed<E>> {
        let Self {
            feedback,
            routine,
            changes,
            ..
        } = self;
        let approval = Approval {
            feedback,
            changes: &changes,
        };
        let fresh = routine == *current;
        if let Some((attempt, id)) = trace {
            let result = if fresh {
                ResultKind::Passed
            } else {
                ResultKind::Rejected
            };
            attempt.emit(Emitter::Agent, Fact::Acceptance { result }, Some(id));
        }
        if !fresh {
            approval.end(OfferExit::ContextChanged);
            return None;
        }
        let mut adapters: Vec<Box<dyn Adapter<Error = E> + 's>> = changes
            .iter()
            .map(|change| {
                adapter(change).unwrap_or_else(|error| Box::new(Unavailable(Some(error))))
            })
            .collect();
        let mut steps: Vec<Step<'_, E>> = changes
            .iter()
            .zip(&mut adapters)
            .map(|(change, adapter)| (change, &mut **adapter as &mut dyn Adapter<Error = E>))
            .collect();
        let applied = approval.accept_changes_if(&mut steps, valid, trace);
        drop(steps);
        Some(Executed { changes, applied })
    }
}
