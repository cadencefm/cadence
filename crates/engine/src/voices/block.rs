//! What the pool renders into: the sound of the voices rack by rack, and of the
//! preview.

use cadence_dsp::math::AUDIO_SUB_BLOCK_FRAMES;
use cadence_playback::sound::Slot;
use cadence_sound::mixer::MAX_RACKS;

/// Up to [`AUDIO_SUB_BLOCK_FRAMES`] frames of the voices' sound: for each rack, what
/// its voices played and the same as one channel for its scope; and the preview,
/// which carries what is tried out apart from the song.
///
/// Only what something was rendered into is there to read.
pub struct Block {
    racks: Box<[[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]]>,
    scopes: Box<[[f32; AUDIO_SUB_BLOCK_FRAMES]]>,
    preview: [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    /// A bit for each rack that has sound, and for each that has a scope.
    sounding: u32,
    scoped: u32,
    previewing: bool,
    frames: usize,
}

impl Block {
    /// An empty block, on the heap.
    pub fn new() -> Box<Self> {
        Box::new(Self {
            racks: vec![[[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS].into_boxed_slice(),
            scopes: vec![[0.0; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS].into_boxed_slice(),
            preview: [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
            sounding: 0,
            scoped: 0,
            previewing: false,
            frames: 0,
        })
    }

    /// Empties the block.
    pub(super) fn clear(&mut self) {
        self.sounding = 0;
        self.scoped = 0;
        self.previewing = false;
        self.frames = 0;
    }

    /// Where a voice on a rack adds its sound and its scope, silent until something
    /// has. A voice that is `cued` is heard on the preview instead and still shown on
    /// the rack's scope. A rack past the last the block holds is heard on the
    /// preview and shown nowhere.
    pub(super) fn rack(
        &mut self,
        slot: Slot,
        cued: bool,
        frames: usize,
    ) -> (&mut [[f32; 2]], Option<&mut [f32]>) {
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        let index = slot.index();
        if index >= self.racks.len() {
            return (self.preview(frames), None);
        }
        self.frames = self.frames.max(frames);
        let bit = 1u32 << index;
        if self.scoped & bit == 0 {
            self.scopes[index][..frames].fill(0.0);
            self.scoped |= bit;
        }
        if cued && !self.previewing {
            self.preview[..frames].fill([0.0; 2]);
            self.previewing = true;
        } else if !cued && self.sounding & bit == 0 {
            self.racks[index][..frames].fill([0.0; 2]);
            self.sounding |= bit;
        }
        let Self {
            racks,
            scopes,
            preview,
            ..
        } = self;
        let sound = if cued {
            &mut preview[..frames]
        } else {
            &mut racks[index][..frames]
        };
        (sound, Some(&mut scopes[index][..frames]))
    }

    /// Where a voice that is not in the song adds its sound.
    pub(super) fn preview(&mut self, frames: usize) -> &mut [[f32; 2]] {
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        self.frames = self.frames.max(frames);
        if !self.previewing {
            self.preview[..frames].fill([0.0; 2]);
            self.previewing = true;
        }
        &mut self.preview[..frames]
    }

    /// What the voices of a rack played, when any did.
    pub fn sound(&self, slot: Slot) -> Option<&[[f32; 2]]> {
        let rack = self.racks.get(slot.index())?;
        (self.sounding & (1u32 << slot.index()) != 0).then(|| &rack[..self.frames])
    }

    /// What the voices of a rack played as one channel, cued voices included, when
    /// any played.
    pub fn scope(&self, slot: Slot) -> Option<&[f32]> {
        let scope = self.scopes.get(slot.index())?;
        (self.scoped & (1u32 << slot.index()) != 0).then(|| &scope[..self.frames])
    }

    /// What was tried out apart from the song, when anything was.
    pub fn previewed(&self) -> Option<&[[f32; 2]]> {
        self.previewing.then(|| &self.preview[..self.frames])
    }
}
