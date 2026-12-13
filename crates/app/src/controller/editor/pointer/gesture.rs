//! Document history groups belong to a press and release, even when the
//! pointer crosses a tile, an edit changes the selected node or motion stalls.
use super::{CoalesceKey, ParamRef};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerDragSession {
    generation: u64,
    active: Option<DragProgress>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragProgress {
    start_revision: u64,
    committed: usize,
}

impl PointerDragSession {
    pub fn is_active(self) -> bool {
        self.active.is_some()
    }
    pub fn edits_committed(self) -> usize {
        self.active.map_or(0, |drag| drag.committed)
    }

    /// A held handle may continue after its own writes. Any intervening edit
    /// or history step breaks the uninterrupted sequence from the press.
    pub(crate) fn accepts_revision(self, original: u64, current: u64) -> bool {
        original == current
            || self.active.is_some_and(|drag| {
                original == drag.start_revision
                    && original.checked_add(drag.committed as u64) == Some(current)
            })
    }

    pub(crate) fn begin(&mut self, revision: u64) {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.active = Some(DragProgress {
            start_revision: revision,
            committed: 0,
        });
    }

    pub(crate) fn end(&mut self) {
        self.active = None;
    }

    pub(crate) fn observe(&mut self, before: u64, after: u64) {
        if let Some(drag) = &mut self.active {
            drag.committed = drag
                .committed
                .saturating_add(after.saturating_sub(before) as usize);
        }
    }

    pub(in crate::controller) fn group_key(self) -> CoalesceKey {
        CoalesceKey::PointerDrag(self.generation)
    }

    pub(crate) fn key(self, fallback: CoalesceKey) -> CoalesceKey {
        if self.is_active() {
            self.group_key()
        } else {
            fallback
        }
    }

    pub(crate) fn param_key(self, address: ParamRef) -> CoalesceKey {
        if self.is_active() {
            CoalesceKey::PointerParamDrag {
                gesture_id: self.generation,
                address,
            }
        } else {
            CoalesceKey::Param(address)
        }
    }

    pub(in crate::controller) fn pair_key(self, a: ParamRef, b: ParamRef) -> CoalesceKey {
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
