use carry_agent::{Adapter, Change};

pub struct Spoken<A>(pub A);

impl<A: Adapter> Adapter for Spoken<A>
where
    A::Error: ToString,
{
    type Error = String;

    fn current(&mut self, change: &Change) -> Result<bool, String> {
        self.0.current(change).map_err(|e| e.to_string())
    }

    fn apply(&mut self, change: &Change) -> Result<bool, String> {
        self.0.apply(change).map_err(|e| e.to_string())
    }

    fn apply_if(
        &mut self,
        change: &Change,
        current: &mut dyn FnMut() -> bool,
    ) -> Result<bool, String> {
        self.0.apply_if(change, current).map_err(|e| e.to_string())
    }

    fn holds(&mut self, change: &Change) -> Result<bool, String> {
        self.0.holds(change).map_err(|e| e.to_string())
    }
}
