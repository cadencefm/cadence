//! The composing mode, remembered pitch and fractional cursor belong to one Material Rack.
use super::Workspace;
use crate::{commands::BloomMode, Id};
use cadence_core::music::TICKS_PER_STEP;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bloom {
    mode: Option<BloomMode>,
    duration: u32,
    dotted: bool,
    ghosts: bool,
    pitch: Option<u8>,
    subdivision: Option<(Id, usize, u32)>,
}
impl Default for Bloom {
    fn default() -> Self {
        Self {
            mode: None,
            duration: TICKS_PER_STEP,
            dotted: false,
            ghosts: true,
            pitch: None,
            subdivision: None,
        }
    }
}

impl Bloom {
    pub(crate) fn mode(&self) -> Option<BloomMode> {
        self.mode
    }
    pub(crate) fn active(&self) -> bool {
        self.mode.is_some()
    }
    pub(crate) fn choosing_tuplet(&self) -> bool {
        self.mode == Some(BloomMode::Tuplet)
    }
    pub(crate) fn ghosts_visible(&self) -> bool {
        self.ghosts
    }
    pub(crate) fn dotted(&self) -> bool {
        self.dotted
    }
    pub(crate) fn effective_dur_ticks(&self) -> u32 {
        if self.dotted {
            self.duration.saturating_mul(3) / 2
        } else {
            self.duration
        }
    }
    pub(crate) fn sub_ticks_for(&self, node: Option<Id>, step: usize) -> u32 {
        self.subdivision
            .filter(|&(n, s, _)| Some(n) == node && s == step)
            .map_or(0, |(_, _, ticks)| ticks)
    }

    pub(crate) fn anchor_pitch(&self, root: u8, kit: Option<&[u8]>) -> u8 {
        let Some(keys) = kit.filter(|keys| !keys.is_empty()) else {
            return self.pitch.unwrap_or(root);
        };
        self.pitch.filter(|p| keys.contains(p)).unwrap_or(keys[0])
    }
}

impl Workspace {
    pub(crate) fn bloom(&self) -> &Bloom {
        &self.pattern_state().bloom
    }

    pub(crate) fn set_sub_ticks(&mut self, ticks: u32) {
        let step = self.pattern_state().position.step();
        let subdivision = self
            .subject
            .node()
            .filter(|_| ticks > 0)
            .map(|node| (node, step, ticks.min(TICKS_PER_STEP - 1)));
        self.pattern_state_mut().bloom.subdivision = subdivision;
    }

    pub(crate) fn set_bloom_active(&mut self, active: bool) {
        self.pattern_state_mut().bloom.mode = active.then_some(BloomMode::Compose);
    }

    pub(crate) fn toggle_tuplet(&mut self) -> bool {
        let state = &mut self.pattern_state_mut().bloom;
        state.mode = match state.mode {
            Some(BloomMode::Compose) => Some(BloomMode::Tuplet),
            Some(BloomMode::Tuplet) => Some(BloomMode::Compose),
            None => None,
        };
        state.choosing_tuplet()
    }

    pub(crate) fn cancel_tuplet(&mut self) {
        if self.bloom().choosing_tuplet() {
            self.set_bloom_active(true);
        }
    }

    pub(crate) fn toggle_ghosts(&mut self) -> bool {
        let state = &mut self.pattern_state_mut().bloom;
        state.ghosts = !state.ghosts;
        state.ghosts
    }

    pub(crate) fn set_bloom_duration(&mut self, ticks: u32) {
        self.pattern_state_mut().bloom.duration = ticks.max(1);
    }
    pub(crate) fn toggle_bloom_dot(&mut self) {
        let state = &mut self.pattern_state_mut().bloom;
        state.dotted = !state.dotted;
    }
    pub(crate) fn remember_bloom_pitch(&mut self, midi: u8) {
        self.pattern_state_mut().bloom.pitch = Some(midi);
    }
}

impl Workspace {
    pub(in crate::controller::editor) fn advance_phrase(
        &mut self,
        project: &crate::Project,
        tick: u32,
        midi: Option<u8>,
    ) {
        self.move_material_cursor(project, (tick / TICKS_PER_STEP) as usize, 0);
        self.set_sub_ticks(tick % TICKS_PER_STEP);
        if let Some(pitch) = midi {
            self.remember_bloom_pitch(pitch);
        }
    }
}
