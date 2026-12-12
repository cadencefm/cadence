//! Document history groups belong to a press and release, even when the
//! pointer crosses a tile, an edit changes the selected node or motion stalls.
use super::{CoalesceKey, ParamRef};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerDragSession {
    generation: u64,
    committed: Option<usize>,
}

impl PointerDragSession {
    pub fn is_active(self) -> bool {
        self.committed.is_some()
    }
    pub fn edits_committed(self) -> usize {
        self.committed.unwrap_or_default()
    }

    pub(crate) fn begin(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.committed = Some(0);
    }

    pub(crate) fn end(&mut self) {
        self.committed = None;
    }

    pub(crate) fn observe(&mut self, before: u64, after: u64) {
        if let Some(count) = &mut self.committed {
            *count = count.saturating_add(after.saturating_sub(before) as usize);
        }
    }

    pub(super) fn group_key(self) -> CoalesceKey {
        CoalesceKey::PointerDrag(self.generation)
    }

    pub(super) fn key(self, fallback: CoalesceKey) -> CoalesceKey {
        if self.is_active() {
            self.group_key()
        } else {
            fallback
        }
    }

    pub(super) fn param_key(self, address: ParamRef) -> CoalesceKey {
        if self.is_active() {
            CoalesceKey::PointerParamDrag {
                gesture_id: self.generation,
                address,
            }
        } else {
            CoalesceKey::Param(address)
        }
    }

    pub(super) fn pair_key(self, a: ParamRef, b: ParamRef) -> CoalesceKey {
        if self.is_active() {
            CoalesceKey::PointerParamPairDrag {
                gesture_id: self.generation,
                a,
                b,
            }
        } else {
            CoalesceKey::ParamPair(a, b)
        }
    }
}
