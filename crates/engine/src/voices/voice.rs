//! One voice of the pool: a zone's voice, shaped by its instrument, and what it is
//! sounding for.

use super::given::{Given, Held};
use super::shaping::{Shaping, ShapingPace};
use crate::frames::{first, first_mut};
use crate::lanes::LanePos;
use crate::modular_voice::{
    Locks, ModularVoice, SampleSource, Samples, Staged, VoiceStart, Watched, ZoneTriggerSpec,
};
use cadence_dsp::rate::AUDIO_SUB_BLOCK_FRAMES;
use cadence_dsp::smooth::Pace;
use cadence_dsp::tempo::Bpm;
use cadence_id::{RackId, ZoneId};
use cadence_notation::note::MidiNote;
use cadence_playback::samples::SampleBank;
use cadence_playback::score::Lock;
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::control::{Control, InstrumentParam};
use cadence_sound::instrument::{ChokeGroup, FrameValue, Instrument, RackParam, Zone, ZoneParam};
use cadence_sound::sample::ModuleSampleKey;

/// A zone of an instrument on a rack of the song.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seat {
    pub(super) rack: RackId,
    pub(super) zone: ZoneId,
}

/// What a voice sounds for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// A note of the score.
    Score(Seat),
    /// A note played by hand.
    Live(Seat),
    /// A rack tried out by hand: heard through the rack, or on the preview output
    /// when the rack is silenced.
    Audition(Seat),
    /// Something that is not in the song, tried out on the preview output.
    Preview,
}

impl Origin {
    /// Where in the song it sounds, unless it is not in the song.
    pub(super) const fn seat(self) -> Option<Seat> {
        match self {
            Self::Score(seat) | Self::Live(seat) | Self::Audition(seat) => Some(seat),
            Self::Preview => None,
        }
    }

    /// Whether it is something being tried out, in the song or not.
    pub(super) const fn is_audition(self) -> bool {
        matches!(self, Self::Audition(_) | Self::Preview)
    }
}

/// What a voice is sounding.
#[derive(Clone, Copy, Debug)]
struct Sounding {
    origin: Origin,
    /// The key held down for it, while it is.
    key: Option<MidiNote>,
    choke_group: Option<ChokeGroup>,
    /// How long its note is held, in frames. A note held by a key has no end until
    /// the key comes up.
    gate: u32,
    /// Whether it was something tried out that has been told to stop, and now only
    /// rings out.
    stopped: bool,
    given: Given,
}

/// A note for one zone, and all it is struck with.
#[derive(Clone, Copy)]
pub(super) struct Strike<'a> {
    pub(super) origin: Origin,
    pub(super) zone: &'a Zone,
    pub(super) samples: SampleSource,
    pub(super) given: Given,
    pub(super) key: Option<MidiNote>,
    pub(super) start: VoiceStart,
    pub(super) bpm: Bpm,
    /// With `Some`, the note takes over from the one the voice is sounding, as a
    /// zone played one note at a time does, and with `Some(true)` its envelopes carry
    /// on.
    pub(super) take_over: Option<bool>,
}

/// What moves a zone's modules and cables for one note: the lanes of the sound, read
/// where the note starts, and then the note's own locks.
#[derive(Clone, Copy)]
pub(super) struct Moved<'a> {
    pub(super) sound: &'a Sound,
    pub(super) bank: &'a SampleBank,
    pub(super) slot: Slot,
    pub(super) seat: Seat,
    /// Where on the lanes the note starts, when it has a place there.
    pub(super) position: Option<f64>,
    pub(super) locks: &'a [Lock],
}

/// Snapshot of the parameter locks held by a voice's previous note before a mono
/// take-over replaces them.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HeldLocks {
    given: Held,
    kernel: Locks,
}

impl HeldLocks {
    #[inline]
    fn holds_rack(self, param: RackParam) -> bool {
        self.given.holds_rack(param)
    }

    #[inline]
    fn holds_zone(self, param: ZoneParam) -> bool {
        self.given.holds_zone(param)
    }

    #[inline]
    fn holds_module(
        self,
        module: cadence_id::ModuleId,
        param: cadence_sound::instrument::ModuleParam,
    ) -> bool {
        self.kernel.holds_module(module, param)
    }

    #[inline]
    fn holds_cable(self, cable: cadence_id::CableId) -> bool {
        self.kernel.holds_cable(cable)
    }
}

/// The sound as a sounding voice follows it.
#[derive(Clone, Copy)]
pub(super) struct Following<'a> {
    pub(super) sound: &'a Sound,
    pub(super) slot: Slot,
    pub(super) instrument: &'a Instrument,
    /// Where on the lanes the transport is.
    pub(super) lanes: LanePos,
    /// How lane-driven parameters move toward their targets.
    pub(super) pace: Pace,
    /// Whether the sound has been written anew since the voice last followed it.
    pub(super) rewritten: bool,
    /// Parameters that were locked on the preceding note before a mid-interval mono
    /// take-over; unlocking them glides over `GLIDE_MS` instead of snapping across a
    /// short remaining ramp span.
    pub(super) glide_over: Option<HeldLocks>,
}

/// Moves a setting of a module of `zone`, or the amount of one of its cables, for the
/// note being staged. What is the instrument's own or the zone's is in what the note
/// is given, and is not set here.
fn dial(staged: &mut Staged<'_>, zone: ZoneId, param: InstrumentParam, position: f32, hold: bool) {
    match param {
        InstrumentParam::Module {
            zone: of,
            module,
            param,
        } if of == zone => staged.dial(module, param, position, hold),
        InstrumentParam::Cable { zone: of, cable } if of == zone => {
            staged.cable(cable, position, hold);
        }
        InstrumentParam::Rack { .. }
        | InstrumentParam::Zone { .. }
        | InstrumentParam::Module { .. }
        | InstrumentParam::Cable { .. } => {}
    }
}

/// One voice.
///
/// Made once, on the heap, and played many times: nothing here allocates.
#[derive(Debug)]
pub(super) struct Voice {
    kernel: Box<ModularVoice>,
    shaping: Shaping,
    sounding: Option<Sounding>,
    /// How many frames it has given out for its note.
    age: u32,
    last_output: [f32; 2],
}

impl Voice {
    /// A silent voice that runs at `sample_rate`, and at nothing else.
    pub(super) fn idle(sample_rate: f64) -> Self {
        Self {
            kernel: ModularVoice::idle(sample_rate),
            shaping: Shaping::new(sample_rate),
            sounding: None,
            age: 0,
            last_output: [0.0; 2],
        }
    }

    /// Stops at once, with no tail.
    pub(super) fn stop(&mut self) {
        self.sounding = None;
        self.age = 0;
        self.last_output = [0.0; 2];
        self.shaping.clear();
        self.kernel.deactivate();
    }

    pub(super) const fn is_sounding(&self) -> bool {
        self.sounding.is_some()
    }

    /// What it sounds for, while it sounds.
    pub(super) fn origin(&self) -> Option<Origin> {
        self.sounding.map(|sounding| sounding.origin)
    }

    /// Where in the song it sounds, while it sounds there.
    pub(super) fn seat(&self) -> Option<Seat> {
        self.origin().and_then(Origin::seat)
    }

    /// Whether it sounds this zone of this rack.
    pub(super) fn sounds(&self, seat: Seat) -> bool {
        self.seat() == Some(seat)
    }

    /// The key held down for it, while one is.
    pub(super) fn key(&self) -> Option<MidiNote> {
        self.sounding.and_then(|sounding| sounding.key)
    }

    /// The group it chokes with, if any.
    pub(super) fn choke_group(&self) -> Option<ChokeGroup> {
        self.sounding.and_then(|sounding| sounding.choke_group)
    }

    /// Whether its note is still held: by a key, or within its length.
    pub(super) fn is_held(&self) -> bool {
        self.sounding
            .is_some_and(|sounding| sounding.key.is_some() || self.age < sounding.gate)
    }

    /// Whether it is something being tried out that has not been told to stop.
    pub(super) fn is_auditioning(&self) -> bool {
        self.sounding
            .is_some_and(|sounding| sounding.origin.is_audition() && !sounding.stopped)
    }

    pub(super) const fn age(&self) -> u32 {
        self.age
    }

    /// The last frame it gave out.
    pub(super) const fn last_output(&self) -> [f32; 2] {
        self.last_output
    }

    pub(super) fn is_releasing(&self) -> bool {
        !self.is_sounding() || self.kernel.is_releasing()
    }

    /// How loud it is, as its envelopes and its instrument have it.
    pub(super) fn level(&self) -> f32 {
        self.kernel.current_level() * self.shaping.level()
    }

    /// Whether its zone is played one note at a time.
    pub(super) fn is_mono(&self) -> bool {
        self.kernel.is_mono()
    }

    /// The pitch it is at, as a fractional key, glide included.
    pub(super) fn pitch(&self) -> f64 {
        self.kernel.current_note_pitch()
    }

    /// The pitch its last note asked for.
    pub(super) fn target_pitch(&self) -> f64 {
        self.kernel.target_note_pitch()
    }

    /// Starts a note. `moved` is what moves the zone's modules and cables for it,
    /// when the zone is in the song.
    pub(super) fn strike(&mut self, strike: &Strike<'_>, moved: Option<&Moved<'_>>) {
        let Strike {
            origin,
            zone,
            samples,
            given,
            key,
            start,
            bpm,
            take_over,
        } = *strike;
        let mut staged = self.kernel.stage(&ZoneTriggerSpec {
            zone,
            samples,
            bpm,
            playing: given.playing(),
            common: given.common(),
        });
        if let Some(moved) = moved {
            let Moved {
                sound,
                bank,
                slot,
                seat,
                position,
                locks,
            } = *moved;
            let frames = |module| {
                let key = ModuleSampleKey {
                    rack: seat.rack,
                    zone: seat.zone,
                    module,
                };
                bank.get(key).map_or(0, |sample| sample.frames())
            };
            // The lanes first, read where the note starts: a sampler's markers, all of
            // one sampler's together so that neither edge of a pair is moved against a
            // stale one, and then modules and cables. Then the note's own locks, in
            // the order they are written, which hold what they set.
            if let Some(position) = position {
                for (module, controls) in sound.markers(slot, seat.zone, position) {
                    staged.frames(module, controls, frames(module));
                }
                let lanes = sound.params().iter();
                for lane in lanes.filter(|lane| lane.at.rack == slot) {
                    dial(
                        &mut staged,
                        seat.zone,
                        lane.at.control,
                        lane.moving.at(position),
                        false,
                    );
                }
            }
            for (at, lock) in locks.iter().enumerate() {
                match lock.control() {
                    Control::Param(param) => {
                        dial(&mut staged, seat.zone, param, lock.position(), true);
                    }
                    // All the locks on one sampler's markers together, where the
                    // first of them is written.
                    Control::Marker(first) if first.zone == seat.zone => {
                        let on_sampler = |lock: &Lock| match lock.control() {
                            Control::Marker(marker) => {
                                (marker.zone, marker.module) == (first.zone, first.module)
                            }
                            Control::Param(_) => false,
                        };
                        if locks.iter().take(at).any(on_sampler) {
                            continue;
                        }
                        let pinned =
                            locks
                                .iter()
                                .skip(at)
                                .filter_map(|lock| match lock.control() {
                                    Control::Marker(marker) if on_sampler(lock) => Some((
                                        marker.marker,
                                        FrameValue::Normalized(lock.position()),
                                    )),
                                    Control::Marker(_) | Control::Param(_) => None,
                                });
                        staged.frames(first.module, pinned.collect(), frames(first.module));
                    }
                    Control::Marker(_) => {}
                }
            }
        }
        match take_over {
            Some(legato) => staged.take_over(start, legato),
            None => staged.start(start),
        }

        self.sounding = Some(Sounding {
            origin,
            key,
            choke_group: zone.choke_group(),
            gate: start.gate_frames.unwrap_or(u32::MAX),
            stopped: false,
            given,
        });
        self.age = 0;
        // A note that takes over carries on from the sound the voice is making, which
        // the instrument goes on shaping; only a voice from rest starts where the
        // note has everything.
        match take_over {
            Some(_) => self.shaping.aim(&given),
            None => {
                self.last_output = [0.0; 2];
                self.shaping.snap(&given);
            }
        }
    }

    /// Snapshot of the locks currently held by this voice's note.
    pub(super) fn held_locks(&self) -> HeldLocks {
        HeldLocks {
            given: self.sounding.map_or(Held::default(), |s| s.given.held()),
            kernel: self.kernel.held_locks(),
        }
    }

    /// Takes up the tempo.
    pub(super) fn set_bpm(&mut self, bpm: Bpm) {
        self.kernel.set_bpm(bpm);
    }

    /// Follows the sound while its note sounds: what is written to its instrument and
    /// its zone, when the sound has been written anew, and what the lanes on its rack
    /// have moved to. What its note's locks hold stays where the note put it. A zone
    /// that is silenced is let go, unless it is being tried out.
    pub(super) fn follow(&mut self, following: &Following<'_>) {
        let Following {
            sound,
            slot,
            instrument,
            lanes: lane_pos,
            pace,
            rewritten,
            glide_over,
        } = *following;
        let Some(seat) = self.seat() else {
            return;
        };
        let zone = instrument.zone(seat.zone);
        let lanes = || sound.params().iter().filter(|lane| lane.at.rack == slot);

        let level_glides = glide_over.is_some_and(|held| {
            held.holds_rack(RackParam::Gain) || held.holds_zone(ZoneParam::Gain)
        });
        let rack_pace = |param: RackParam| {
            if param == RackParam::Gain && level_glides
                || glide_over.is_some_and(|held| held.holds_rack(param))
            {
                Pace::Glide
            } else {
                pace
            }
        };
        let zone_pace = |param: ZoneParam| {
            if param == ZoneParam::Gain && level_glides
                || glide_over.is_some_and(|held| held.holds_zone(param))
            {
                Pace::Glide
            } else {
                pace
            }
        };

        let mut common = instrument.common();
        let mut playing = zone.map(Zone::playing);
        let mut moved_above = false;
        let mut shaping_pace = ShapingPace::GLIDE;
        let mut zone_pan_pace = Pace::Glide;
        let mut rack_tune_pace = Pace::Glide;
        for lane in lanes() {
            match lane.at.control {
                InstrumentParam::Rack { param } => {
                    common.set_position(param, lane_pos.read(&lane.moving));
                    moved_above = true;
                    let p = rack_pace(param);
                    match param {
                        RackParam::Gain => shaping_pace.level = p,
                        RackParam::Pan => shaping_pace.pan = p,
                        RackParam::Tune => rack_tune_pace = p,
                        RackParam::Cutoff => shaping_pace.cutoff = p,
                        RackParam::Resonance => shaping_pace.resonance = p,
                    }
                }
                InstrumentParam::Zone { zone, param } => {
                    if let Some(playing) = playing.as_mut().filter(|_| zone == seat.zone) {
                        playing.set_position(param, lane_pos.read(&lane.moving));
                        let p = zone_pace(param);
                        match param {
                            ZoneParam::Gain => shaping_pace.level = p,
                            ZoneParam::Pan => zone_pan_pace = p,
                            ZoneParam::VoiceMode
                            | ZoneParam::Legato
                            | ZoneParam::Glide
                            | ZoneParam::PitchTracking
                            | ZoneParam::PhaseReset
                            | ZoneParam::RootMidi => {}
                        }
                    }
                    moved_above = true;
                }
                InstrumentParam::Module { .. } | InstrumentParam::Cable { .. } => {}
            }
        }

        if rewritten || moved_above {
            let Some(sounding) = self.sounding.as_mut() else {
                return;
            };
            sounding.given.follow(common, playing);
            let (given, tried_out) = (sounding.given, sounding.origin.is_audition());
            self.shaping.aim_paced(&given, shaping_pace);
            if !rewritten {
                self.kernel.aim_paced(
                    given.playing(),
                    given.common(),
                    zone_pan_pace,
                    rack_tune_pace,
                );
            } else if let Some(zone) = zone {
                if !instrument.zone_audible(zone) && !tried_out {
                    self.force_release();
                    return;
                }
                let lane_drives_module = |module, param| {
                    lanes().any(|lane| {
                        lane.at.control
                            == InstrumentParam::Module {
                                zone: seat.zone,
                                module,
                                param,
                            }
                    })
                };
                let lane_drives_cable = |cable| {
                    lanes().any(|lane| {
                        lane.at.control
                            == InstrumentParam::Cable {
                                zone: seat.zone,
                                cable,
                            }
                    })
                };
                self.kernel.follow_zone_except(
                    zone,
                    given.playing(),
                    given.common(),
                    zone_pan_pace,
                    rack_tune_pace,
                    lane_drives_module,
                    lane_drives_cable,
                );
            }
        }

        for lane in lanes() {
            match lane.at.control {
                InstrumentParam::Module {
                    zone,
                    module,
                    param,
                } if zone == seat.zone => {
                    let lane_pace =
                        if glide_over.is_some_and(|held| held.holds_module(module, param)) {
                            Pace::Glide
                        } else {
                            pace
                        };
                    self.kernel
                        .dial_paced(module, param, lane_pos.read(&lane.moving), lane_pace);
                }
                InstrumentParam::Cable { zone, cable } if zone == seat.zone => {
                    let lane_pace = if glide_over.is_some_and(|held| held.holds_cable(cable)) {
                        Pace::Glide
                    } else {
                        pace
                    };
                    self.kernel
                        .cable_paced(cable, lane_pos.read(&lane.moving), lane_pace);
                }
                InstrumentParam::Rack { .. }
                | InstrumentParam::Zone { .. }
                | InstrumentParam::Module { .. }
                | InstrumentParam::Cable { .. } => {}
            }
        }
    }

    /// Lets its key up: the note goes into its release.
    pub(super) fn lift(&mut self) {
        if let Some(sounding) = self.sounding.as_mut() {
            self.kernel.note_off();
            sounding.key = None;
        }
    }

    /// Lets the note go whatever holds it.
    pub(super) fn force_release(&mut self) {
        if let Some(sounding) = self.sounding.as_mut() {
            self.kernel.force_release();
            sounding.key = None;
        }
    }

    /// Stops something tried out: it rings out, and no longer counts as being tried.
    pub(super) fn stop_audition(&mut self) {
        if let Some(sounding) = self.sounding.as_mut() {
            sounding.stopped = true;
        }
        self.force_release();
    }

    /// Cuts it short, as another zone of its choke group does.
    pub(super) fn choke(&mut self) {
        if let Some(sounding) = self.sounding.as_mut() {
            self.kernel.choke();
            sounding.key = None;
        }
    }

    /// Renders up to [`AUDIO_SUB_BLOCK_FRAMES`] frames, adding them to `out` and, as
    /// one channel, to `scope`. With `heard`, tells it the loudest each module's
    /// output and each cable's signal was.
    pub(super) fn render(
        &mut self,
        samples: Samples<'_>,
        out: &mut [[f32; 2]],
        scope: Option<&mut [f32]>,
        heard: Option<&mut dyn FnMut(Watched, f32)>,
    ) {
        let frames = out.len().min(AUDIO_SUB_BLOCK_FRAMES);
        if !self.is_sounding() || frames == 0 {
            return;
        }
        let mut raw = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let raw = first_mut(&mut raw, frames);
        let rendered = match heard {
            Some(heard) => self.kernel.render_block_watched(samples, raw, heard),
            None => self.kernel.render_block(samples, raw),
        };
        if rendered.faulted {
            let before = rendered.frames.saturating_sub(1);
            if before > 0 {
                let scope = scope.map(|scope| first_mut(scope, before));
                self.shaping.run(
                    first(raw, before),
                    before,
                    false,
                    first_mut(out, before),
                    scope,
                );
            }
            self.shaping.clear();
            self.age = self.age.saturating_add(rendered.frames as u32);
            self.last_output = [0.0; 2];
            self.sounding = None;
            return;
        }
        let finished = !self.kernel.is_active();
        let shaped = self.shaping.run(
            raw,
            rendered.frames,
            finished,
            first_mut(out, frames),
            scope,
        );
        self.age = self.age.saturating_add(shaped.frames as u32);
        if let Some(last) = shaped.last {
            self.last_output = last;
        }
        if shaped.over {
            self.sounding = None;
        }
    }
}
