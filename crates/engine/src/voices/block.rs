//! What the pool renders into: the sound of the voices rack by rack, and of the
//! preview.

use crate::frames::first_mut;
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_playback::sound::Slot;
use cadence_sound::mixer::MAX_RACKS;

/// What the voices of one rack played in a block, and the same as one channel for its
/// scope, with whether anything was added to each.
#[derive(Clone, Copy)]
struct Rack {
    sound: [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    scope: [f32; AUDIO_SUB_BLOCK_FRAMES],
    sounding: bool,
    scoped: bool,
}

impl Rack {
    const SILENT: Self = Self {
        sound: [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
        scope: [0.0; AUDIO_SUB_BLOCK_FRAMES],
        sounding: false,
        scoped: false,
    };
}

/// Up to [`AUDIO_SUB_BLOCK_FRAMES`] frames of the voices' sound: for each rack, what
/// its voices played and the same as one channel for its scope; and the preview,
/// which carries what is tried out apart from the song.
///
/// Only what something was rendered into is there to read.
pub struct Block {
    racks: Box<[Rack]>,
    preview: [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    previewing: bool,
    frames: usize,
}

impl Block {
    /// An empty block, on the heap.
    pub fn new() -> Box<Self> {
        Box::new(Self {
            racks: vec![Rack::SILENT; MAX_RACKS].into_boxed_slice(),
            preview: [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
            previewing: false,
            frames: 0,
        })
    }

    /// Empties the block.
    pub(crate) fn clear(&mut self) {
        for rack in self.racks.iter_mut() {
            rack.sounding = false;
            rack.scoped = false;
        }
        self.previewing = false;
        self.frames = 0;
    }

    /// Where a voice on a rack adds its sound and its scope, silent until something
    /// has. A voice that is `cued` is heard on the preview instead and still shown on
    /// the rack's scope. A rack past the last the block holds is heard on the
    /// preview and shown nowhere.
    pub(crate) fn rack(
        &mut self,
        slot: Slot,
        cued: bool,
        frames: usize,
    ) -> (&mut [[f32; 2]], Option<&mut [f32]>) {
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        let Self {
            racks,
            preview,
            previewing,
            frames: most,
        } = self;
        let Some(rack) = racks.get_mut(slot.index()) else {
            return (Self::open_preview(preview, previewing, most, frames), None);
        };
        *most = (*most).max(frames);
        let scope = first_mut(&mut rack.scope, frames);
        if !std::mem::replace(&mut rack.scoped, true) {
            scope.fill(0.0);
        }
        let sound = if cued {
            Self::open_preview(preview, previewing, most, frames)
        } else {
            let sound = first_mut(&mut rack.sound, frames);
            if !std::mem::replace(&mut rack.sounding, true) {
                sound.fill([0.0; 2]);
            }
            sound
        };
        (sound, Some(scope))
    }

    /// Where a voice that is not in the song adds its sound.
    pub(crate) fn preview(&mut self, frames: usize) -> &mut [[f32; 2]] {
        let frames = frames.min(AUDIO_SUB_BLOCK_FRAMES);
        let (preview, previewing, most) =
            (&mut self.preview, &mut self.previewing, &mut self.frames);
        Self::open_preview(preview, previewing, most, frames)
    }

    /// The first `frames` of the preview, silent until something has been added.
    fn open_preview<'a>(
        preview: &'a mut [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
        previewing: &mut bool,
        most: &mut usize,
        frames: usize,
    ) -> &'a mut [[f32; 2]] {
        *most = (*most).max(frames);
        let preview = first_mut(preview, frames);
        if !std::mem::replace(previewing, true) {
            preview.fill([0.0; 2]);
        }
        preview
    }

    /// What the voices of a rack played, when any did.
    pub fn sound(&self, slot: Slot) -> Option<&[[f32; 2]]> {
        let rack = self.racks.get(slot.index()).filter(|rack| rack.sounding)?;
        rack.sound.get(..self.frames)
    }

    /// What the voices of a rack played as one channel, cued voices included, when
    /// any played.
    pub fn scope(&self, slot: Slot) -> Option<&[f32]> {
        let rack = self.racks.get(slot.index()).filter(|rack| rack.scoped)?;
        rack.scope.get(..self.frames)
    }

    /// What was tried out apart from the song, when anything was.
    pub fn previewed(&self) -> Option<&[[f32; 2]]> {
        self.preview.get(..self.frames).filter(|_| self.previewing)
    }
}
