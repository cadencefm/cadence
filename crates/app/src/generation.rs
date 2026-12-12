//! A retained generation identifies one uninterrupted lifetime. A replacement
//! can reuse every external key without matching a handle to its predecessor.
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub(crate) struct Generation(Arc<()>);

impl Generation {
    pub(crate) fn invalidate(&mut self) {
        Arc::make_mut(&mut self.0);
    }
}

impl PartialEq for Generation {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Generation {}
