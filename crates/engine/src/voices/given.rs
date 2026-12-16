//! What an instrument and one of its zones give a note.

use cadence_dsp::level::db_to_lin;
use cadence_id::ZoneId;
use cadence_playback::score::Lock;
use cadence_playback::sound::{Slot, Sound};
use cadence_sound::control::{Control, InstrumentParam};
use cadence_sound::instrument::{Common, Instrument, Playing, RackParam, Zone, ZoneParam};

/// Which of an instrument's own parameters, and of a zone's, a note's locks hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    common: [bool; RackParam::ALL.len()],
    playing: [bool; ZoneParam::ALL.len()],
}

impl Held {
    #[inline]
    pub(super) fn holds_rack(&self, param: RackParam) -> bool {
        self.common.get(param.to_index()) == Some(&true)
    }

    #[inline]
    pub(super) fn holds_zone(&self, param: ZoneParam) -> bool {
        self.playing.get(param.to_index()) == Some(&true)
    }
}

/// What an instrument does to one note's voice and how the zone plays the note, with
/// what the note's own locks hold of the two.
///
/// A voice keeps one for as long as its note sounds. What is written to the
/// instrument or the zone meanwhile, or moved by a lane, reaches the voice through
/// [`Self::follow`], which leaves what is held where the note put it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Given {
    common: Common,
    playing: Playing,
    held: Held,
}

impl Given {
    /// What is written, with nothing moved and nothing held.
    pub(super) fn written(common: Common, zone: &Zone) -> Self {
        Self {
            common,
            playing: zone.playing(),
            held: Held::default(),
        }
    }

    /// What is written; then each lane of the sound that moves it, read at
    /// `position` on the lanes when the note has a place there; then the note's own
    /// locks, which hold what they set.
    pub(super) fn read(
        sound: &Sound,
        slot: Slot,
        instrument: &Instrument,
        (id, zone): (ZoneId, &Zone),
        position: Option<f64>,
        locks: &[Lock],
    ) -> Self {
        let mut given = Self::written(instrument.common(), zone);
        if let Some(position) = position {
            let lanes = sound.params().iter();
            for lane in lanes.filter(|lane| lane.at.rack == slot) {
                given.set(lane.at.control, id, lane.moving.at(position), false);
            }
        }
        for lock in locks {
            if let Control::Param(param) = lock.control() {
                given.set(param, id, lock.position(), true);
            }
        }
        given
    }

    /// Moves what `param` names along its dial, when it is the instrument's own or
    /// this zone's.
    fn set(&mut self, param: InstrumentParam, zone: ZoneId, position: f32, hold: bool) {
        match param {
            InstrumentParam::Rack { param } => {
                self.common.set_position(param, position);
                if let Some(held) = self.held.common.get_mut(param.to_index()) {
                    *held |= hold;
                }
            }
            InstrumentParam::Zone { zone: of, param } if of == zone => {
                self.playing.set_position(param, position);
                if let Some(held) = self.held.playing.get_mut(param.to_index()) {
                    *held |= hold;
                }
            }
            InstrumentParam::Zone { .. }
            | InstrumentParam::Module { .. }
            | InstrumentParam::Cable { .. } => {}
        }
    }

    /// Takes up what the instrument now does and how the zone now plays, in all that
    /// reaches a sounding voice at once and the note does not hold. A zone that is no
    /// longer there is not followed.
    pub(super) fn follow(&mut self, common: Common, playing: Option<Playing>) {
        let held = self.held;
        self.common.follow(common, |param| {
            held.common.get(param.to_index()) == Some(&true)
        });
        if let Some(playing) = playing {
            self.playing.follow(playing, |param| {
                held.playing.get(param.to_index()) == Some(&true)
            });
        }
    }

    /// Which instrument and zone parameters this note's locks hold.
    pub(super) const fn held(&self) -> Held {
        self.held
    }

    pub(super) const fn common(&self) -> Common {
        self.common
    }

    pub(super) const fn playing(&self) -> Playing {
        self.playing
    }

    /// The instrument's level and the zone's together, as a factor.
    pub(super) fn level(&self) -> f32 {
        db_to_lin(self.common.gain_db() + self.playing.gain_db())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::fixture::{lock, racks, short_zone, slot, song, sound, FIRST, LEAD};
    use cadence_music::curve::ValueMode;
    use cadence_playback::moving::Moving;
    use cadence_playback::score::Score;
    use cadence_sound::instrument::VoiceMode;

    /// A song of four steps whose lead has its level low and its zone to one side
    /// over the last two.
    fn song_that_moves() -> Score {
        let mut sound = sound(racks(), 4);
        let mut drive = |param: InstrumentParam, rest: f32, moved: f32| {
            let moving = Moving::new(ValueMode::Hold, [rest, rest, moved, moved]).unwrap();
            sound.drive(LEAD, param, moving).unwrap();
        };
        let (gain, pan) = (RackParam::Gain, ZoneParam::Pan);
        drive(
            InstrumentParam::Rack { param: gain },
            gain.spec().normalize(0.0),
            gain.spec().normalize(-24.0),
        );
        drive(
            InstrumentParam::Zone {
                zone: FIRST,
                param: pan,
            },
            pan.spec().normalize(0.0),
            pan.spec().normalize(1.0),
        );
        song(sound).finish().unwrap()
    }

    fn read(score: &Score, position: Option<f64>, locks: &[Lock]) -> Given {
        let slot = slot(score, LEAD);
        let instrument = score.sound().rack(slot).unwrap().instrument().unwrap();
        let (id, zone) = instrument.first();
        Given::read(score.sound(), slot, instrument, (id, zone), position, locks)
    }

    #[test]
    fn a_note_is_given_what_is_written_then_what_the_lanes_have_then_its_own_locks() {
        let score = song_that_moves();
        // With no place on the lanes, a note has what is written.
        let written = read(&score, None, &[]);
        assert_eq!(
            (written.common().gain_db(), written.playing().pan()),
            (0.0, 0.0)
        );
        assert_eq!(written.level(), 1.0);

        // With a place there, it has what the lanes have at that place.
        let early = read(&score, Some(1.5), &[]);
        assert_eq!(
            (early.common().gain_db(), early.playing().pan()),
            (0.0, 0.0)
        );
        let late = read(&score, Some(2.5), &[]);
        assert_eq!(
            (late.common().gain_db(), late.playing().pan()),
            (-24.0, 1.0)
        );
        assert!((late.level() - db_to_lin(-24.0)).abs() < 1e-6);

        // Its own locks come last, and a lock on another zone is not this zone's.
        let elsewhere = InstrumentParam::Zone {
            zone: cadence_id::id!(ZoneId(9)),
            param: ZoneParam::Pan,
        };
        let locks = [
            lock(RackParam::Gain, -6.0),
            lock(RackParam::Cutoff, 1_000.0),
            Lock::new(elsewhere.into(), 0.0),
        ];
        let locked = read(&score, Some(2.5), &locks);
        assert!((locked.common().gain_db() + 6.0).abs() < 1e-4);
        assert!((locked.common().cutoff_hz() - 1_000.0).abs() < 0.5);
        assert_eq!(locked.playing().pan(), 1.0);
    }

    #[test]
    fn a_sounding_note_follows_what_it_does_not_hold() {
        let score = song_that_moves();
        let locks = [lock(RackParam::Gain, -6.0)];
        let mut given = read(&score, Some(0.0), &locks);
        let held = given.common().gain_db();

        let mut now = Common::default();
        now.set_param(RackParam::Gain, -12.0).unwrap();
        now.set_param(RackParam::Resonance, 0.5).unwrap();
        let mut zone = short_zone();
        zone.set_param(ZoneParam::Gain, -3.0).unwrap();
        zone.set_param(ZoneParam::Pan, -0.5).unwrap();
        let one_at_a_time = zone.playing().voice().with_voice_mode(VoiceMode::Mono);
        zone.set_voice(one_at_a_time);
        zone.move_root(72);

        given.follow(now, Some(zone.playing()));
        // The level the note locked stays; the resonance, which it left free, follows.
        assert_eq!(
            (given.common().gain_db(), given.common().resonance()),
            (held, 0.5)
        );
        // A zone's level and place reach a sounding voice; how it plays a note and
        // its root wait for the next note.
        assert_eq!(
            (given.playing().gain_db(), given.playing().pan()),
            (-3.0, -0.5)
        );
        assert_eq!(given.playing().voice().voice_mode, VoiceMode::Poly);
        assert_eq!(given.playing().root_midi(), 60);

        // A zone that is no longer there leaves the note as it last was.
        given.follow(Common::default(), None);
        assert_eq!(
            (given.playing().gain_db(), given.common().resonance()),
            (-3.0, 0.0)
        );
        assert_eq!(given.common().gain_db(), held);
    }
}
