//! Notes read a step at a time: the notes a node is written with, and what each stage
//! that notes pass does to them.

use crate::clock::{self, late, Landed};
use crate::draw::{draw, ARP_SEED};
use crate::memory::Kept;
use crate::stream::{swung, Hit, Struck, Timed};
use crate::trail::Seen;
use crate::walk::{remembered, Place, Seat, Stage, Unread, Walk};
use cadence_id::NodeId;
use cadence_model::material::node::Body;
use cadence_model::material::transform::{ArpMode, NodeParam, Transform};
use cadence_music::key::Key;
use cadence_music::note::{Note, NoteGate, Offset, Tone, Tones, Velocity};
use cadence_music::pitch::{Degree, Pitch};
use cadence_notation::note::MidiNote;

/// The least of a step a retriggered note's strikes are spread over.
const SHORTEST_SPREAD: f32 = 1e-4;
/// How near two times within a few steps of each other are when they are one time, in
/// steps. Where a note starts and how long it is held are each written as an `f32`, so
/// a time worked out from them can be off from the one meant by the rounding of a gate
/// up to the longest, as much as four millionths of a step. Two times nearer than this
/// are one time: it is more than that, and less than a frame at the highest rate and
/// slowest tempo the editor plays, 192 kHz at 20 beats a minute, seven millionths.
const ONE_TIME: f64 = 5e-6;
/// The softest a shaped note is played: a curve at nothing still sounds.
const SOFTEST_SHAPED: f32 = 0.01;
/// The least of its gate a shaped note keeps, and how many times its gate a curve at
/// its top gives it.
const SHAPED_GATE: (f32, f32) = (0.05, 2.0);
/// How much softer each strike of a ratchet is than the one before, the softest the
/// last may get as a share of the first, and the softest any is played.
const RATCHET_FALL: (f32, f32, f32) = (0.05, 0.5, 0.05);
/// The share of its tick an arpeggio's note is held, and the shortest and longest that
/// may come to in steps.
const ARP_GATE: (f32, f32, f32) = (0.72, 0.08, 2.0);

/// A note as it sounds in one step: when in the step, its tones, and what it has been
/// given on the way.
#[derive(Clone, Debug, PartialEq)]
pub struct Sounding<'a> {
    pub offset: Offset,
    pub tones: Tones,
    /// The key its degrees are read in: the key of the step it was written at, wherever
    /// a stage has moved it since.
    pub key: &'a Key,
    /// Each control stage it has passed, with where along its dial the stage holds the
    /// control for this note.
    pub locks: Vec<(NodeId, f32)>,
}

impl<'a> Sounding<'a> {
    fn new(offset: Offset, tones: Tones, place: &Place<'a>) -> Self {
        Self {
            offset,
            tones,
            key: place.scope.key(),
            locks: Vec::new(),
        }
    }

    /// When it is struck, counted in steps of the node it was read from at `step`.
    fn time(&self, step: i64) -> f64 {
        step as f64 + f64::from(self.offset.get())
    }

    /// The same with each tone changed. A tone's pitch is read in the note's key.
    pub(crate) fn retoned(mut self, change: impl Fn(Tone, &Key) -> Tone) -> Self {
        let key = self.key;
        self.tones = self.tones.map(|tone| change(tone, key));
        self
    }

    /// The same so many semitones up, in its own key.
    pub(crate) fn transposed(self, semitones: i32) -> Self {
        self.retoned(|tone, key| tone.pitched(key.transposed(tone.pitch, semitones)))
    }

    /// The same played a share as hard.
    pub(crate) fn played_at(self, share: f32) -> Self {
        self.retoned(|tone, _| Tone {
            velocity: tone.velocity.scaled(share),
            ..tone
        })
    }

    /// The note each tone sounds.
    pub(crate) fn sounded(&self) -> Tones<MidiNote> {
        self.tones
            .map(|tone| tone.pitched(self.key.note(tone.pitch)))
    }
}

/// What written notes strike in a step: each on the passes its condition gives it, as
/// often as its chance allows, moved by the harmony of the place, and struck as many
/// times as it retriggers. `pass` is how many times their node has come round, and with
/// none every note sounds whatever its condition. `source` and `step` are what a chance
/// is drawn for.
pub(crate) fn struck<'a>(
    notes: &[Note],
    source: NodeId,
    step: i64,
    pass: Option<i64>,
    place: &Place<'a>,
) -> Vec<Sounding<'a>> {
    let mut sounding = Vec::with_capacity(notes.len());
    for (index, note) in notes.iter().enumerate() {
        if pass.is_some_and(|pass| !note.condition.sounds_on(pass)) {
            continue;
        }
        let share = note.probability.get();
        if share < 1.0 && (share <= 0.0 || draw(0, source, step, index as u32) >= share) {
            continue;
        }
        let harmony = place.harmony;
        let tones = note
            .tones
            .map(|tone| tone.pitched(tone.pitch.shifted(harmony)));
        let count = note.retrigger.count();
        if count <= 1 {
            sounding.push(Sounding::new(note.offset, tones, place));
            continue;
        }
        let from = note.offset.get();
        let mut later = notes[index + 1..].iter().map(|other| other.offset.get());
        let until = later.find(|&other| other > from).unwrap_or(1.0);
        let apart = (until - from).max(SHORTEST_SPREAD) / f32::from(count);
        let tones = tones.map(|tone| Tone {
            gate: NoteGate::clamped(tone.gate.as_f32() / f32::from(count)),
            ..tone
        });
        for strike in 0..count {
            let offset = Offset::clamped(from + f32::from(strike) * apart);
            sounding.push(Sounding::new(offset, tones, place));
        }
    }
    sounding
}

/// A note struck `count` times evenly over a step, each strike softer than the last
/// and a `count`-th as long. Each comes with where it lands.
fn ratcheted<'s, 'a: 's>(
    note: &'s Sounding<'a>,
    count: u8,
) -> impl Iterator<Item = (Landed, Sounding<'a>)> + 's {
    let (fall, least, softest) = RATCHET_FALL;
    (0..count).map(move |strike| {
        let landed = late(note.offset, f64::from(strike) / f64::from(count));
        let level = (1.0 - fall * f32::from(strike)).max(least);
        let struck = note.clone().retoned(|tone, _| Tone {
            velocity: Velocity::clamped((tone.velocity.as_f32() * level).max(softest)),
            gate: tone.gate.scaled(1.0 / f32::from(count)),
            ..tone
        });
        (landed, struck)
    })
}

/// Whether something at `time` has come by `moment`, both in steps: it is at or
/// before it, or after it by less than [`ONE_TIME`].
fn by(time: f64, moment: f64) -> bool {
    time - moment < ONE_TIME
}

/// A tone an arpeggio may play in a step: when it is held, in steps from the step's
/// start, what it sounds, and the note it is a tone of.
struct Held<'n, 'a> {
    /// Where it is struck and where its gate ends, in steps from the start of the step
    /// the arpeggio plays, each summed from what is written.
    from: f64,
    until: f64,
    sounds: MidiNote,
    tone: Tone,
    note: &'n Sounding<'a>,
}

/// What an arpeggio plays at a step: at each of its ticks, one of the tones held at that
/// tick, as its mode goes through them from the lowest. A tone is held at a tick once
/// it is struck and until its gate ends, each timed from its own place in its own step,
/// and a tick lies where the note it plays starts: a tone written to start on a tick is
/// held there, and one written to end on a tick is not. A pitch held by two notes at
/// once is held once, as the one struck last. Its place in its pattern is counted from
/// the step it is read at, not from where a chord begins, so a new chord can begin
/// partway through the pattern.
fn arpeggio<'a>(
    walk: &mut Walk<'a>,
    stage: NodeId,
    mode: ArpMode,
    (step, seat, depth): (i64, &Seat<'a>, usize),
    input: impl Fn(&mut Walk<'a>, i64, &Seat<'a>) -> Result<Vec<Sounding<'a>>, Unread>,
) -> Result<Vec<Sounding<'a>>, Unread> {
    // A tone is held while its gate lasts, so every step a gate could reach back from is
    // read for what is still sounding, each where it was struck. Reading back stops at
    // the first step before the song, or before the reader's first step, since every
    // step before it is too. Each step lies in the song step of the one after it or an
    // earlier one, so the seat found for the one after is asked first.
    let mut struck = Vec::new();
    let mut there = *seat;
    for back in 0..ARP_REACH {
        let Some(found) = walk.back(stage, &there, step, back)? else {
            break;
        };
        there = found;
        let back = back as i64;
        struck.push((back, input(walk, step - back, &there)?));
    }
    // Where each tone is struck and lets go, in steps from the start of this one. Each
    // is struck before this step ends, and those that end by the time it begins are
    // held at none of its ticks.
    let sounding = struck.iter().flat_map(|(back, notes)| {
        notes.iter().flat_map(move |note| {
            let at = f64::from(note.offset.get()) - *back as f64;
            let tones = note.tones.iter();
            tones.map(move |&tone| (at, at + f64::from(tone.gate.as_f32()), tone, note))
        })
    });
    let in_step: Vec<_> = sounding.filter(|&(_, until, ..)| !by(until, 0.0)).collect();
    if in_step.is_empty() {
        return Ok(Vec::new());
    }
    // A whole count from one, as its measure holds it.
    let rate = walk.setting(stage, NodeParam::ArpRate, seat, depth)? as u8;
    // Each tick looks through every tone the step holds at some time.
    walk.spend(in_step.len() as u64 * u64::from(rate), stage)?;
    let mut held: Vec<Held<'_, 'a>> = in_step
        .into_iter()
        .map(|(from, until, tone, note)| Held {
            from,
            until,
            sounds: note.key.note(tone.pitch),
            tone,
            note,
        })
        .collect();
    // From the lowest, and of one pitch, the one struck last first.
    held.sort_by(|one, other| {
        let pitches = one.sounds.cmp(&other.sounds);
        pitches.then(other.from.total_cmp(&one.from))
    });
    let tick_length = 1.0 / f32::from(rate);
    let (share, shortest, longest) = ARP_GATE;
    let gate = NoteGate::clamped((share * tick_length).clamp(shortest, longest));
    let mut now: Vec<&Held<'_, 'a>> = Vec::with_capacity(held.len());
    let mut notes = Vec::new();
    for tick in 0..rate {
        let start = Offset::clamped(f32::from(tick) * tick_length);
        let at = f64::from(start.get());
        now.clear();
        for one in held
            .iter()
            .filter(|one| by(one.from, at) && !by(one.until, at))
        {
            if now.last().is_none_or(|last| last.sounds != one.sounds) {
                now.push(one);
            }
        }
        if now.is_empty() {
            continue;
        }
        // Counted round: only where it is in the pattern matters.
        let turn = step
            .wrapping_mul(i64::from(rate))
            .wrapping_add(i64::from(tick));
        let played = now[arp_turn(mode, stage, turn, now.len())];
        notes.push(Sounding {
            offset: start,
            tones: Tones::one(Tone {
                gate,
                ..played.tone
            }),
            key: played.note.key,
            locks: played.note.locks.clone(),
        });
    }
    Ok(notes)
}

/// Which of `held` tones an arpeggio plays at a tick.
fn arp_turn(mode: ArpMode, stage: NodeId, tick: i64, held: usize) -> usize {
    let round = |length: usize| tick.rem_euclid(length.max(1) as i64) as usize;
    match mode {
        ArpMode::Up => round(held),
        ArpMode::Down => held - 1 - round(held),
        ArpMode::UpDown if held <= 1 => 0,
        ArpMode::UpDown => {
            let there_and_back = 2 * held - 2;
            let at = round(there_and_back);
            at.min(there_and_back - at)
        }
        ArpMode::Random => {
            let drawn = draw(ARP_SEED, stage, tick, 0);
            ((drawn * held as f32) as usize).min(held - 1)
        }
    }
}

impl Timed for Sounding<'_> {
    fn offset(&self) -> Offset {
        self.offset
    }

    fn at(self, offset: Offset) -> Self {
        Self { offset, ..self }
    }
}

impl<'a> Struck<'a> for Sounding<'a> {
    fn squeezed(self, rate: f32) -> Self {
        self.retoned(|tone, _| Tone {
            gate: NoteGate::clamped(tone.gate.as_f32() / rate),
            ..tone
        })
    }

    fn seen(read: &[Self]) -> Seen<'a> {
        Seen::Notes(read.to_vec())
    }

    fn recalled(
        walk: &Walk<'a>,
        id: NodeId,
        step: i64,
        seat: &Seat<'a>,
    ) -> Option<Kept<Vec<Self>>> {
        let kept = walk.memory.notes(&remembered(id, step, seat))?;
        Some(Kept {
            read: kept.read.to_vec(),
            cost: kept.cost,
            reach: kept.reach,
        })
    }

    fn kept(
        read: &[Self],
        walk: &mut Walk<'a>,
        id: NodeId,
        step: i64,
        seat: &Seat<'a>,
        (cost, reach): (u64, usize),
    ) {
        let read = read.into();
        let kept = Kept { read, cost, reach };
        walk.memory.keep_notes(remembered(id, step, seat), kept);
    }

    fn written(
        walk: &mut Walk<'a>,
        id: NodeId,
        body: &'a Body,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Vec<Self>, Unread> {
        match body {
            Body::Notes {
                length_steps,
                written,
            } => {
                let length = i64::from((*length_steps).max(1));
                let within = u32::try_from(step.rem_euclid(length)).ok();
                let notes = within.and_then(|within| written.at(within)).unwrap_or(&[]);
                let pass = clock::pass(step, length);
                Ok(struck(notes, id, step, Some(pass), &seat.place))
            }
            Body::Variation { base, changes } => {
                let period = walk.period(*base, &seat.place)?;
                // No change is written past the steps a variation holds.
                let within = u32::try_from(step.rem_euclid(period)).ok();
                match within.and_then(|within| changes.at(within)) {
                    Some(notes) => {
                        let pass = clock::pass(step, period);
                        Ok(struck(notes, id, step, Some(pass), &seat.place))
                    }
                    None => walk.read(*base, step, seat, depth),
                }
            }
            Body::Rhythm { .. }
            | Body::Values { .. }
            | Body::SeededValues { .. }
            | Body::Euclidean { .. }
            | Body::Apply { .. } => Err(Unread::Kind(id)),
        }
    }

    fn staged(
        walk: &mut Walk<'a>,
        stage: Stage<'a>,
        step: i64,
        seat: &Seat<'a>,
        depth: usize,
    ) -> Result<Vec<Self>, Unread> {
        let Stage { id, main, .. } = stage;
        let input = |walk: &mut Walk<'a>, step: i64, seat: &Seat<'a>| {
            walk.read::<Vec<Self>>(main, step, seat, depth)
        };
        match stage.transform {
            Transform::Follow => {
                let curve = stage.side(0)?;
                let mut notes = input(walk, step, seat)?;
                for note in &mut notes {
                    // A curve of degrees reads whole.
                    let degrees: f32 = walk.read(curve, note.time(step), seat, depth)?;
                    let degrees = degrees as i32;
                    note.tones = note
                        .tones
                        .map(|tone| tone.pitched(tone.pitch.shifted(degrees)));
                }
                Ok(notes)
            }
            Transform::Mask => {
                let gate: Vec<Hit> = walk.read(stage.side(0)?, step, seat, depth)?;
                if gate.is_empty() {
                    return Ok(Vec::new());
                }
                input(walk, step, seat)
            }
            Transform::Transpose { .. } => {
                // Whole, as its measure holds it.
                let semitones = walk.setting(id, NodeParam::Transpose, seat, depth)? as i32;
                let notes = input(walk, step, seat)?;
                let moved = notes.into_iter().map(|note| note.transposed(semitones));
                Ok(moved.collect())
            }
            Transform::Velocity { .. } => {
                let scale = walk.setting(id, NodeParam::Velocity, seat, depth)?;
                let notes = input(walk, step, seat)?;
                let scaled = notes.into_iter().map(|note| note.played_at(scale));
                Ok(scaled.collect())
            }
            Transform::Shape => {
                let (level, length) = (stage.side(0)?, stage.sides.get(1).copied());
                let (least, reach) = SHAPED_GATE;
                let mut notes = input(walk, step, seat)?;
                for note in &mut notes {
                    let time = note.time(step);
                    let level: f32 = walk.read(level, time, seat, depth)?;
                    let length = match length {
                        Some(length) => Some(walk.read::<f32>(length, time, seat, depth)?),
                        None => None,
                    };
                    note.tones = note.tones.map(|tone| Tone {
                        velocity: Velocity::clamped(
                            (tone.velocity.as_f32() * level).max(SOFTEST_SHAPED),
                        ),
                        gate: length.map_or(tone.gate, |length| {
                            tone.gate.scaled(length.clamp(least, 1.0) * reach)
                        }),
                        ..tone
                    });
                }
                Ok(notes)
            }
            Transform::Control { .. } => {
                let curve = stage.side(0)?;
                let mut notes = input(walk, step, seat)?;
                for note in &mut notes {
                    let along: f32 = walk.read(curve, note.time(step), seat, depth)?;
                    note.locks.push((id, along));
                }
                Ok(notes)
            }
            Transform::NotesFromValues { .. } => {
                let hits: Vec<Hit> = walk.read(stage.side(0)?, step, seat, depth)?;
                // Whole, as its measure holds it.
                let up = walk.setting(id, NodeParam::DegreeOffset, seat, depth)? as i32;
                let velocity =
                    Velocity::clamped(walk.setting(id, NodeParam::NotesVel, seat, depth)?);
                let gate =
                    NoteGate::clamped(walk.setting(id, NodeParam::NotesGate, seat, depth)?);
                let place = seat.place;
                let mut notes = Vec::with_capacity(hits.len());
                for hit in hits {
                    let time = step as f64 + f64::from(hit.offset.get());
                    let read: f32 = walk.read(main, time, seat, depth)?;
                    // A curve of degrees reads whole, counting from nothing at the root,
                    // and the root is the first degree.
                    let degree = Degree::nearest(read as i32 + up + 1);
                    let tone = Tone {
                        pitch: Pitch::Degree(degree).shifted(place.harmony),
                        velocity,
                        gate,
                    };
                    notes.push(Sounding::new(hit.offset, Tones::one(tone), &place));
                }
                Ok(notes)
            }
            Transform::Swing { .. } => {
                let odd = step.rem_euclid(2) == 1;
                let now = input(walk, step, seat)?;
                let by = f64::from(walk.setting(id, NodeParam::SwingAmount, seat, depth)?);
                let before = match odd {
                    true => None,
                    false => walk.before(id, seat, step)?,
                };
                let before = match before {
                    Some(before) => {
                        let by = walk.setting(id, NodeParam::SwingAmount, &before, depth)?;
                        Some((input(walk, step - 1, &before)?, f64::from(by)))
                    }
                    None => None,
                };
                Ok(swung(odd, now, by, before))
            }
            Transform::Ratchet { .. } => {
                let count = |walk: &mut Walk<'a>, seat: &Seat<'a>| {
                    // A whole count, as its measure holds it, and far below a `u8`'s end.
                    let count = walk.setting(id, NodeParam::RatchetCount, seat, depth)?;
                    Ok::<u8, Unread>(count as u8)
                };
                let mut notes = Vec::new();
                if let Some(before) = walk.before(id, seat, step)? {
                    let count = count(walk, &before)?;
                    let carried = input(walk, step - 1, &before)?;
                    for note in carried.iter().filter(|_| count > 1) {
                        notes.extend(ratcheted(note, count).filter_map(|struck| match struck {
                            (Landed::Next(offset), struck) => Some(struck.at(offset)),
                            (Landed::Here(_), _) => None,
                        }));
                    }
                }
                let count = count(walk, seat)?;
                let now = input(walk, step, seat)?;
                if count <= 1 {
                    notes.extend(now);
                    return Ok(notes);
                }
                for note in &now {
                    notes.extend(ratcheted(note, count).filter_map(|struck| match struck {
                        (Landed::Here(offset), struck) => Some(struck.at(offset)),
                        (Landed::Next(_), _) => None,
                    }));
                }
                Ok(notes)
            }
            Transform::Arp { mode, .. } => arpeggio(walk, id, *mode, (step, seat, depth), input),
            Transform::RangeFold { .. } => {
                // Each end is a whole note number, as its measure holds it.
                let low = walk.setting(id, NodeParam::RangeLow, seat, depth)? as i32;
                let high = walk.setting(id, NodeParam::RangeHigh, seat, depth)? as i32;
                let (low, high) = (low.min(high), low.max(high));
                let fold = |note: MidiNote| {
                    let mut number = i32::from(note.get());
                    while number < low {
                        number += 12;
                    }
                    while number > high {
                        number -= 12;
                    }
                    MidiNote::nearest(number.clamp(low, high))
                };
                let notes = input(walk, step, seat)?;
                let folded = |note: Self| {
                    note.retoned(|tone, key| match tone.pitch {
                        Pitch::Degree(_) => {
                            let folded = fold(key.note(tone.pitch));
                            tone.pitched(Pitch::Degree(key.spell(folded)))
                        }
                        Pitch::Midi(_) => tone,
                    })
                };
                Ok(notes.into_iter().map(folded).collect())
            }
            Transform::Chance { .. }
            | Transform::Stack
            | Transform::TimeScale { .. }
            | Transform::Shift { .. }
            | Transform::Reverse
            | Transform::Every { .. }
            | Transform::Concat => Err(Unread::Kind(id)),
        }
    }
}

/// How many steps an arpeggio reads, its own and those before it, for what is still
/// held: as far back as the longest a gate lasts, a whole number of steps.
const ARP_REACH: u64 = NoteGate::MAX.as_f32() as u64 + 1;

impl<'a> Walk<'a> {
    /// The notes a node sounds in one of its steps, in a seat.
    pub(crate) fn notes(
        &mut self,
        node: NodeId,
        step: i64,
        seat: &Seat<'a>,
    ) -> Result<Vec<Sounding<'a>>, Unread> {
        self.read(node, step, seat, 0)
    }

    /// Forgets everything read so far. Nothing read after is changed by it: what is
    /// remembered is kept under everything that decides it.
    pub(crate) fn forget(&mut self) {
        self.memory.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw;
    use crate::fixture::{at, curve, degree, fixed, held_for, n, node, notes, rhythm, song, stage};
    use cadence_dsp::tempo::Bpm;
    use cadence_model::material::kind::ValueUnit;
    use cadence_model::material::node::Body;
    use cadence_model::project::Project;
    use cadence_music::curve::ValueMode;
    use cadence_music::note::{Probability, Retrigger, StepCondition};
    use cadence_sound::filter_grooves::GrooveBank;

    /// When each note of a node sounds over some steps and which note it is: the step,
    /// the hundredths of the step, and the MIDI number of the lead tone.
    fn heard(project: &Project, node: u64, steps: std::ops::Range<i64>) -> Vec<(i64, u32, u8)> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let mut heard = Vec::new();
        for step in steps {
            for note in walk.notes(n(node), step, &seat).expect("the node reads") {
                let hundredths = (note.offset.get() * 100.0).round() as u32;
                heard.push((step, hundredths, note.sounded().lead().pitch.get()));
            }
        }
        heard
    }

    fn gates(project: &Project, node: u64, step: i64) -> Vec<f32> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let read = walk.notes(n(node), step, &seat).expect("the node reads");
        read.iter()
            .map(|note| note.tones.lead().gate.as_f32())
            .collect()
    }

    /// Where in one step each note of a node is struck, in ten-thousandths of the step.
    fn struck_at(project: &Project, node: u64, step: i64) -> Vec<u32> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let read = walk.notes(n(node), step, &seat).expect("the node reads");
        let within = |note: &Sounding<'_>| (note.offset.get() * 10_000.0).round() as u32;
        read.iter().map(within).collect()
    }

    /// The first degree of the fixture's key.
    const C: u8 = 60;

    #[test]
    fn written_notes_sound_on_their_passes_and_a_retrigger_spreads_to_the_next_note() {
        let every_other = Note {
            condition: StepCondition::new(2, 2).unwrap(),
            ..degree(2)
        };
        let never = Note {
            probability: Probability::new(0.0).unwrap(),
            ..degree(3)
        };
        let twice = Note {
            retrigger: Retrigger::new(2).unwrap(),
            ..degree(1)
        };
        let written = [
            (0, twice),
            (0, at(degree(3), 0.5)),
            (1, every_other),
            (1, never),
        ];
        let project = song([(1, notes(2, &written))]);
        // The retrigger strikes twice before the note at the half step, and each strike
        // is half as long.
        assert_eq!(
            heard(&project, 1, 0..4),
            [
                (0, 0, C),
                (0, 25, C),
                (0, 50, C + 4),
                (2, 0, C),
                (2, 25, C),
                (2, 50, C + 4),
                (3, 0, C + 2)
            ]
        );
        assert_eq!(gates(&project, 1, 0), [0.375, 0.375, 0.75]);
        // A note however little later bounds the spread, which is never less than the
        // shortest a retrigger is spread over: the second strike comes after it.
        let close = [(0, twice), (0, at(degree(3), 5e-7))];
        let project = song([(1, notes(1, &close))]);
        assert_eq!(
            heard(&project, 1, 0..1),
            [(0, 0, C), (0, 0, C + 4), (0, 0, C)]
        );
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let struck = walk.notes(n(1), 0, &seat).unwrap();
        let second = struck[2].offset.get();
        assert_eq!(second, SHORTEST_SPREAD / 2.0);
        // A note on the same place does not bound the spread: the next one after does.
        let chord = [(0, twice), (0, degree(3)), (0, at(degree(5), 0.5))];
        let project = song([(1, notes(1, &chord))]);
        assert_eq!(
            heard(&project, 1, 0..1),
            [(0, 0, C), (0, 0, C + 4), (0, 25, C), (0, 50, C + 7)]
        );
    }

    #[test]
    fn a_variation_plays_what_it_changes_and_a_rest_silences_its_step() {
        let base = notes(4, &[(0, degree(1)), (1, degree(2)), (2, degree(3))]);
        let mut changes = cadence_music::note::Written::new();
        changes.write(1, Some(&[degree(5)]));
        changes.write(2, Some(&[]));
        let varied = Body::Variation {
            base: n(1),
            changes,
        };
        let project = song([(1, base), (2, varied)]);
        assert_eq!(
            heard(&project, 2, 0..5),
            [(0, 0, C), (1, 0, C + 7), (4, 0, C)]
        );
    }

    #[test]
    fn a_stretch_reads_notes_at_another_rate_and_their_gates_keep_pace() {
        let base = notes(
            4,
            &[(0, degree(1)), (1, at(degree(2), 0.5)), (2, degree(3))],
        );
        let double = stage(Transform::TimeScale { num: 2, den: 1 }, 1, &[]);
        let half = stage(Transform::TimeScale { num: 1, den: 2 }, 1, &[]);
        let project = song([(1, base), (2, double), (3, half)]);
        assert_eq!(
            heard(&project, 2, 0..2),
            [(0, 0, C), (0, 75, C + 2), (1, 0, C + 4)]
        );
        assert_eq!(
            heard(&project, 3, 0..6),
            [(0, 0, C), (3, 0, C + 2), (4, 0, C + 4)]
        );
        assert_eq!(gates(&project, 2, 0), [0.375, 0.375]);
        assert_eq!(gates(&project, 3, 0), [1.5]);
    }

    #[test]
    fn a_reversal_mirrors_notes_within_steps_and_twice_gives_them_back() {
        let base = notes(
            4,
            &[(0, degree(1)), (1, at(degree(2), 0.25)), (3, degree(4))],
        );
        let once = stage(Transform::Reverse, 1, &[]);
        let twice = stage(Transform::Reverse, 2, &[]);
        let project = song([(1, base), (2, once), (3, twice)]);
        assert_eq!(
            heard(&project, 2, 0..4),
            [(0, 0, C + 5), (1, 75, C + 2), (3, 0, C)]
        );
        assert_eq!(heard(&project, 3, 0..8), heard(&project, 1, 0..8));
    }

    #[test]
    fn swing_and_a_ratchet_carry_what_they_push_past_a_step_into_the_next() {
        let base = notes(4, &[(1, at(degree(2), 0.75)), (2, degree(3))]);
        let swung = stage(Transform::Swing { amount: 0.4 }, 1, &[]);
        let ratchet = stage(Transform::Ratchet { count: 2 }, 1, &[]);
        let project = song([(1, base), (2, swung), (3, ratchet)]);
        // Step one is an odd step: its note lands past the end, early in step two,
        // after the note written there, which is on time.
        assert_eq!(heard(&project, 2, 0..4), [(2, 0, C + 4), (2, 15, C + 2)]);
        // The second strike of the late note lands a quarter into step two.
        assert_eq!(
            heard(&project, 3, 0..4),
            [
                (1, 75, C + 2),
                (2, 0, C + 4),
                (2, 25, C + 2),
                (2, 50, C + 4)
            ]
        );
    }

    /// A song in which a modulation moves a setting of node 2 to `first` at song step 1
    /// and to `second` at song step 2.
    fn moved_between_steps(nodes: [(u64, Body); 2], param: NodeParam, values: [f32; 2]) -> Project {
        use cadence_model::address::Address;
        use cadence_model::modulation::{Edit as Modulate, Modulation};
        use cadence_model::project::Edit;
        let [first, second] = values.map(|value| param.spec().normalize(value));
        let moving = curve(
            ValueUnit::Normalized,
            ValueMode::Hold,
            4,
            &[(1, first), (2, second)],
        );
        let modulation = Modulation {
            id: cadence_id::id!(ModulationId(1)),
            name: cadence_notation::name!("Moves"),
            target: Address::Node { node: n(2), param }.into(),
            node: n(3),
        };
        let edits = [
            node(3, moving),
            Edit::Modulations(Modulate::Add(modulation)),
        ];
        song(nodes).edited(edits).unwrap()
    }

    /// When each note of a node sounds at a song step, in hundredths of the step.
    fn heard_at_song_step(project: &Project, node: u64, song_step: u64) -> Vec<u32> {
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.song_seat(song_step);
        let read = walk.notes(n(node), song_step as i64, &seat).unwrap();
        let hundredths = |note: &Sounding<'_>| (note.offset.get() * 100.0).round() as u32;
        read.iter().map(hundredths).collect()
    }

    #[test]
    fn what_a_swing_and_a_ratchet_carry_into_a_step_is_as_their_setting_is_at_the_step_before() {
        // A late note on an odd step, swung by four tenths there and by a tenth at the
        // step after: it is carried, as far as four tenths take it.
        let late = notes(2, &[(1, at(degree(1), 0.8))]);
        let swung = stage(Transform::Swing { amount: 0.0 }, 1, &[]);
        let swing = NodeParam::SwingAmount;
        let project = moved_between_steps([(1, late.clone()), (2, swung)], swing, [0.4, 0.1]);
        assert_eq!(heard_at_song_step(&project, 2, 2), [20]);
        // Struck twice at the step it is written on and once at the step after: its
        // second strike is carried.
        let early = notes(2, &[(1, at(degree(1), 0.6))]);
        let ratchet = stage(Transform::Ratchet { count: 1 }, 1, &[]);
        let count = NodeParam::RatchetCount;
        let project = moved_between_steps([(1, early), (2, ratchet)], count, [2.0, 1.0]);
        assert_eq!(heard_at_song_step(&project, 2, 2), [10]);
    }

    #[test]
    fn a_ratchet_carries_the_strike_it_pushes_past_the_step_of_a_swung_note() {
        let base = notes(2, &[(1, held_for(5, 1.0))]);
        let swung = stage(Transform::Swing { amount: 0.4 }, 1, &[]);
        let ratchet = stage(Transform::Ratchet { count: 4 }, 2, &[]);
        let project = song([(1, base), (2, swung), (3, ratchet)]);
        // The swing plays the note four tenths late, and the ratchet strikes it every
        // quarter of a step from there: the fourth strike is past the end of the step.
        assert_eq!(struck_at(&project, 3, 1), [4_000, 6_500, 9_000]);
        assert_eq!(struck_at(&project, 3, 2), [1_500]);
        assert_eq!(
            heard(&project, 3, 1..3),
            [
                (1, 40, C + 7),
                (1, 65, C + 7),
                (1, 90, C + 7),
                (2, 15, C + 7)
            ]
        );
    }

    #[test]
    fn notes_stretched_by_three_over_two_keep_their_spacing_reversed() {
        let written = [1, 2, 3].map(|number| held_for(number, 0.5));
        let written: Vec<_> = (0..).zip(written).collect();
        let base = notes(3, &written);
        let triplets = stage(Transform::TimeScale { num: 3, den: 2 }, 1, &[]);
        let once = stage(Transform::Reverse, 2, &[]);
        let twice = stage(Transform::Reverse, 3, &[]);
        let project = song([(1, base), (2, triplets), (3, once), (4, twice)]);
        // Three notes over two steps, two thirds of a step apart.
        assert_eq!(
            heard(&project, 2, 0..2),
            [(0, 0, C), (0, 67, C + 2), (1, 33, C + 4)]
        );
        // Backwards they are as far apart, each mirrored about the step it was in.
        assert_eq!(
            heard(&project, 3, 0..2),
            [(0, 33, C + 2), (1, 0, C), (1, 67, C + 4)]
        );
        let mut times = Vec::new();
        for step in 0..2 {
            let struck = struck_at(&project, 3, step);
            times.extend(struck.iter().map(|within| step as u32 * 10_000 + within));
        }
        let apart: Vec<u32> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert_eq!(apart, [6_667, 6_667]);
        // Reversed twice they are where they were.
        for step in 0..2 {
            assert_eq!(
                struck_at(&project, 4, step),
                struck_at(&project, 2, step),
                "step {step}"
            );
        }
        assert_eq!(heard(&project, 4, 0..2), heard(&project, 2, 0..2));
    }

    #[test]
    fn notes_follow_a_drawn_curve_of_degrees_as_the_written_one_of_the_degrees_it_reads() {
        let drawn = Body::SeededValues {
            unit: ValueUnit::Degrees,
            period: 16,
            seed: 7,
            min: 0.0,
            max: 4.0,
        };
        let project = song([(1, notes(1, &[(0, degree(1))])), (2, drawn)]);
        // The whole degrees it reads, of which some were drawn nearer the next one up.
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let reads: Vec<f32> = (0..16)
            .map(|step| walk.curve(n(2), f64::from(step), &seat).unwrap())
            .collect();
        let drawn: Vec<f32> = (0..16).map(|step| 4.0 * draw::held(7, step)).collect();
        assert!(reads.iter().all(|degrees| degrees.fract() == 0.0));
        assert!(drawn
            .iter()
            .zip(&reads)
            .any(|(drawn, read)| drawn.floor() != *read));
        let points: Vec<(u32, f32)> = (0..).zip(reads).collect();
        let written = curve(ValueUnit::Degrees, ValueMode::Hold, 16, &points);
        let made = Transform::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
        };
        let edits = [
            node(3, written),
            node(4, stage(Transform::Follow, 1, &[2])),
            node(5, stage(Transform::Follow, 1, &[3])),
            node(6, stage(made.clone(), 2, &[1])),
            node(7, stage(made, 3, &[1])),
        ];
        let project = project.edited(edits).unwrap();
        let lead = |node| {
            heard(&project, node, 0..16)
                .into_iter()
                .map(|(_, _, lead)| lead)
        };
        assert!(lead(4).eq(lead(5)));
        assert!(lead(6).eq(lead(7)));
    }

    #[test]
    fn an_arpeggio_plays_what_is_still_held_through_a_short_note() {
        let chord = Note {
            tones: Tones::new(&[held_for(1, 4.0).tones.lead(), held_for(3, 4.0).tones.lead()])
                .unwrap(),
            ..degree(1)
        };
        let base = notes(4, &[(0, chord), (1, degree(5))]);
        let up = stage(
            Transform::Arp {
                mode: ArpMode::Up,
                rate: 2,
            },
            1,
            &[],
        );
        let project = song([(1, base), (2, up)]);
        assert_eq!(
            heard(&project, 2, 0..3),
            [
                (0, 0, C),
                (0, 50, C + 4),
                (1, 0, C + 7),
                (1, 50, C),
                (2, 0, C),
                (2, 50, C + 4)
            ]
        );
    }

    #[test]
    fn an_arpeggio_lets_go_of_a_note_whose_gate_ends_where_a_step_begins() {
        // Held for a step from the start of the first, a note ends where the second
        // begins. Held for a step from a quarter into the third, a note is not yet
        // struck at the third's one tick and is still held at the fourth's.
        let base = notes(4, &[(0, held_for(1, 1.0)), (2, at(held_for(3, 1.0), 0.25))]);
        let up = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        let project = song([(1, base), (2, stage(up, 1, &[]))]);
        assert_eq!(heard(&project, 2, 0..4), [(0, 0, C), (3, 0, C + 4)]);
    }

    #[test]
    fn an_arpeggio_plays_a_note_from_the_step_a_chance_struck_it_until_its_gate_ends() {
        // A note every step, held six steps, through a chance that strikes about one in
        // five: what the chance lets through is not the same every so many steps.
        let base = notes(1, &[(0, held_for(1, 6.0))]);
        let chance = Transform::Chance {
            probability: 0.2,
            seed: 7,
        };
        let up = Transform::Arp {
            mode: ArpMode::Up,
            rate: 1,
        };
        let nodes = [
            (1, base),
            (2, stage(chance, 1, &[])),
            (3, stage(up, 2, &[])),
        ];
        let project = song(nodes);
        let steps = |heard: Vec<(i64, u32, u8)>| heard.into_iter().map(|(step, _, _)| step);
        let struck: Vec<i64> = steps(heard(&project, 2, -5..48)).collect();
        let played: Vec<i64> = steps(heard(&project, 3, 0..48)).collect();
        // A step plays while a note struck there or in the five steps before is held.
        let held = |step: &i64| struck.iter().any(|at| (step - 5..=*step).contains(at));
        let expected: Vec<i64> = (0..48).filter(held).collect();
        assert_eq!(played, expected);
        // The chance leaves a gap longer than a gate, and steps it did not strike are
        // played for what is still held.
        assert!(expected.len() < 48);
        assert!(expected.iter().any(|step| !struck.contains(step)));
    }

    /// A chord of these degrees struck `offset` into its step and held `gate` steps.
    fn chord(offset: f32, gate: f32, degrees: &[i16]) -> Note {
        let tone = |number| held_for(number, gate).tones.lead();
        let tones: Vec<Tone> = degrees.iter().copied().map(tone).collect();
        let tones = Tones::new(&tones).expect("a chord");
        Note {
            tones,
            ..at(Note::new(tones.lead()), offset)
        }
    }

    /// What the band's lane plays over some song steps from an arpeggio of a node
    /// eight steps long with these notes: the song step, the hundredths of the step,
    /// and the MIDI number of each note, and how loud it is in hundredths.
    fn arpeggiated(
        written: &[(u32, Note)],
        mode: ArpMode,
        rate: u8,
        steps: std::ops::Range<u32>,
    ) -> Vec<(u32, u32, u8, u32)> {
        use crate::fixture::{band, item};
        use cadence_model::arrangement::item::Play;
        let arp = Transform::Arp { mode, rate };
        let nodes = [(1, notes(8, written)), (2, stage(arp, 1, &[]))];
        let project = band(nodes).edited([item(1, Play::of(n(2)), 0, 16)]);
        let project = project.expect("an arpeggio on the lane");
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let mut played = Vec::new();
        for step in steps {
            for note in crate::fixture::heard(&mut walk, step) {
                let hundredths = |of: f32| (of * 100.0).round() as u32;
                let lead = note.tones.lead();
                let start = hundredths(note.start.steps());
                let level = hundredths(lead.velocity.as_f32());
                played.push((step, start, lead.pitch.get(), level));
            }
        }
        played
    }

    /// The song step, hundredths and MIDI number of what an arpeggio plays.
    fn where_and_which(played: Vec<(u32, u32, u8, u32)>) -> Vec<(u32, u32, u8)> {
        let which = played.into_iter();
        which
            .map(|(step, start, pitch, _)| (step, start, pitch))
            .collect()
    }

    /// The first, third and fifth degrees.
    const TRIAD: [i16; 3] = [1, 3, 5];
    /// What the second, third, fifth and seventh degrees sound.
    const D: u8 = C + 2;
    const E: u8 = C + 4;
    const G: u8 = C + 7;
    const B: u8 = C + 11;

    #[test]
    fn an_arpeggio_plays_what_is_held_when_it_is_held() {
        // At four ticks a step, each tick plays the next of what is held there, counted
        // from the step: at step `s` the pattern is at `4s + tick`.
        let written = [
            // Let go a quarter in: held at the first tick only.
            (0, chord(0.0, 0.25, &TRIAD)),
            // Struck three quarters in: held at the last tick only.
            (2, chord(0.75, 0.25, &TRIAD)),
            // Held for a step and a quarter: all of step 3 and the first tick of step 4.
            (3, chord(0.0, 1.25, &TRIAD)),
        ];
        let played = where_and_which(arpeggiated(&written, ArpMode::Up, 4, 0..6));
        let expected = [
            (0, 0, C),
            // The twelfth of the pattern: 11 of three is the third.
            (2, 75, G),
            (3, 0, C),
            (3, 25, E),
            (3, 50, G),
            (3, 75, C),
            // The sixteenth: 16 of three is the second.
            (4, 0, E),
        ];
        assert_eq!(played, expected);
    }

    #[test]
    fn an_arpeggio_goes_through_only_what_is_still_held_once_a_chord_is_let_go() {
        // A triad let go halfway through a step, and its second degree held through it.
        let written = [(0, chord(0.0, 0.5, &TRIAD)), (0, held_for(2, 1.0))];
        let played = where_and_which(arpeggiated(&written, ArpMode::Up, 4, 0..2));
        // Four held at the first two ticks, then the second degree alone.
        assert_eq!(played, [(0, 0, C), (0, 25, D), (0, 50, D), (0, 75, D)]);
    }

    #[test]
    fn an_arpeggio_takes_in_a_chord_from_the_tick_it_is_struck() {
        // The second degree held through a step, and a triad struck halfway through it.
        let written = [(0, held_for(2, 1.0)), (0, chord(0.5, 0.5, &TRIAD))];
        let played = where_and_which(arpeggiated(&written, ArpMode::Up, 4, 0..2));
        // The second degree alone at the first two ticks, then the third and fourth of
        // the four held.
        assert_eq!(played, [(0, 0, D), (0, 25, D), (0, 50, E), (0, 75, G)]);
    }

    #[test]
    fn an_arpeggio_holds_a_tone_from_the_tick_it_is_written_to_start_on() {
        // At three ticks a step, the second degree struck a third of the way in, where
        // the second tick plays, under a held first degree.
        let third = 1.0 / 3.0;
        let written = [(0, held_for(1, 1.0)), (0, at(held_for(2, 1.0), third))];
        let played = where_and_which(arpeggiated(&written, ArpMode::Up, 3, 0..1));
        // The first degree alone, then the second and first of the two held.
        assert_eq!(played, [(0, 0, C), (0, 33, D), (0, 67, C)]);
    }

    /// The ticks of steps 0 and 1 an arpeggio at `rate` ticks a step plays something
    /// at, each as its step and its number in the step.
    fn ticks(played: &[(u32, u32, u8, u32)], rate: u8) -> Vec<(u32, u32)> {
        let rate = u32::from(rate);
        let tick = |hundredths: u32| (hundredths * rate + 50) / 100;
        played
            .iter()
            .map(|&(step, start, ..)| (step, tick(start)))
            .collect()
    }

    #[test]
    fn an_arpeggio_holds_a_tone_from_the_tick_it_begins_on_to_the_one_it_ends_on() {
        // A tone struck `a / n` of the way into step 0 and held `b / n` of a step, each
        // written as near as an `f32` holds it, by thirds, fifths and sixths: at each
        // rate it is held at a tick of steps 0 and 1 the fractions put at or after its
        // start and before its end.
        for n in [3_u16, 5, 6] {
            for a in 0..n {
                for b in 1..=2 * n {
                    let gate = f32::from(b) / f32::from(n);
                    let written = [(0, at(held_for(1, gate), f32::from(a) / f32::from(n)))];
                    for rate in 1..=4_u8 {
                        let played = arpeggiated(&written, ArpMode::Up, rate, 0..2);
                        let [a, b, n, r] = [a, b, n, rate.into()].map(u32::from);
                        let held = |&(step, tick): &(u32, u32)| {
                            let tick = step * r + tick;
                            a * r <= tick * n && tick * n < (a + b) * r
                        };
                        let every = (0..2).flat_map(|step| (0..r).map(move |tick| (step, tick)));
                        let expected: Vec<(u32, u32)> = every.filter(held).collect();
                        let written = format!("{a}/{n} held {b}/{n} at {rate} a step");
                        assert_eq!(ticks(&played, rate), expected, "{written}");
                    }
                }
            }
        }
    }

    #[test]
    fn an_arpeggio_holds_a_tone_written_to_start_on_a_tick_from_that_tick() {
        // Struck at any fraction of a step to a thirty-second that a tick falls on, and
        // held half a tick: it is played at that tick alone.
        for n in 1..=32_u16 {
            for a in 0..n {
                for rate in 1..=4_u8 {
                    let r = u16::from(rate);
                    if (a * r) % n != 0 {
                        continue;
                    }
                    let half_a_tick = 0.5 / f32::from(rate);
                    let struck = at(held_for(1, half_a_tick), f32::from(a) / f32::from(n));
                    let played = arpeggiated(&[(0, struck)], ArpMode::Up, rate, 0..1);
                    let tick = u32::from(a * r / n);
                    assert_eq!(
                        ticks(&played, rate),
                        [(0, tick)],
                        "{a}/{n} at {rate} a step"
                    );
                }
            }
        }
    }

    #[test]
    fn an_arpeggio_takes_a_time_nearer_a_tick_than_one_time_as_the_tick() {
        // At two ticks a step, the second halfway: a tone struck two millionths after
        // it is held from it, and one struck twenty after it is not.
        let played = |struck: Note| ticks(&arpeggiated(&[(0, struck)], ArpMode::Up, 2, 0..1), 2);
        assert_eq!(played(at(held_for(1, 0.25), 0.5 + 2e-6)), [(0, 1)]);
        assert_eq!(played(at(held_for(1, 0.25), 0.5 + 2e-5)), []);
        // A tone let go two millionths after it has ended there, and one let go twenty
        // after it is held there.
        assert_eq!(played(held_for(1, 0.5 + 2e-6)), [(0, 0)]);
        assert_eq!(played(held_for(1, 0.5 + 2e-5)), [(0, 0), (0, 1)]);
    }

    #[test]
    fn an_arpeggio_over_a_ratchet_lets_each_strike_go_where_the_next_begins() {
        // A ratchet of three strikes over a note held one step, at one to four ticks a
        // step: one strike is held at every tick of the step, and none at the next.
        for rate in 1..=4 {
            let nodes = [
                (1, notes(8, &[(0, held_for(1, 1.0))])),
                (2, stage(Transform::Ratchet { count: 3 }, 1, &[])),
                (
                    3,
                    stage(
                        Transform::Arp {
                            mode: ArpMode::Up,
                            rate,
                        },
                        2,
                        &[],
                    ),
                ),
            ];
            let played = heard(&song(nodes), 3, 0..2);
            let at = |tick| (0, (100 * tick + u32::from(rate) / 2) / u32::from(rate), C);
            let expected: Vec<_> = (0..u32::from(rate)).map(at).collect();
            assert_eq!(played, expected, "at {rate} a step");
        }
    }

    #[test]
    fn two_times_are_one_nearer_than_floats_can_keep_them_and_never_a_frame_apart() {
        // What a gate up to the longest is rounded by, at most.
        let rounded = f64::from(NoteGate::MAX.as_f32()) * f64::from(f32::EPSILON) / 2.0;
        // A frame of a step at the slowest tempo, at the highest rate the editor plays.
        let highest_rate = 192_000.0;
        let frame = 1.0 / (Bpm::MIN.step_seconds() * highest_rate);
        assert!(rounded < ONE_TIME && ONE_TIME < frame, "{rounded} {frame}");
    }

    #[test]
    fn an_arpeggio_plays_a_chord_held_across_two_steps_at_each_tick_it_is_held() {
        // At two ticks a step, a triad struck halfway through the first step and held
        // for two: from the second tick of step 0 to the first of step 2.
        let written = [(0, chord(0.5, 2.0, &TRIAD))];
        let played = where_and_which(arpeggiated(&written, ArpMode::Up, 2, 0..4));
        // The pattern at 1, 2, 3 and 4: the second, third, first and second of three.
        assert_eq!(played, [(0, 50, E), (1, 0, G), (1, 50, C), (2, 0, E)]);
    }

    #[test]
    fn an_arpeggio_down_goes_from_the_highest_of_what_is_held_at_each_tick() {
        // The seventh degree let go halfway through a step held by a triad.
        let written = [(0, chord(0.0, 1.0, &TRIAD)), (0, held_for(7, 0.5))];
        let played = where_and_which(arpeggiated(&written, ArpMode::Down, 4, 0..2));
        // Four held, from the top at 0 and 1: the seventh and the fifth. Three held at
        // 2 and 3: 2 of three from the top is the first, 3 of three is the fifth.
        assert_eq!(played, [(0, 0, B), (0, 25, G), (0, 50, C), (0, 75, G)]);
    }

    #[test]
    fn an_arpeggio_up_and_down_turns_at_each_end_without_playing_it_twice() {
        // A triad held for two steps at four ticks a step: two rounds of four.
        let written = [(0, chord(0.0, 2.0, &TRIAD))];
        let played = where_and_which(arpeggiated(&written, ArpMode::UpDown, 4, 0..3));
        let pitches: Vec<u8> = played.iter().map(|&(.., pitch)| pitch).collect();
        assert_eq!(pitches, [C, E, G, E, C, E, G, E]);
        // Two held go back and forth; one held plays on.
        let two = [(0, chord(0.0, 1.0, &[1, 3]))];
        let played = where_and_which(arpeggiated(&two, ArpMode::UpDown, 4, 0..1));
        let pitches: Vec<u8> = played.iter().map(|&(.., pitch)| pitch).collect();
        assert_eq!(pitches, [C, E, C, E]);
        let one = [(0, held_for(5, 1.0))];
        let played = where_and_which(arpeggiated(&one, ArpMode::UpDown, 4, 0..1));
        let pitches: Vec<u8> = played.iter().map(|&(.., pitch)| pitch).collect();
        assert_eq!(pitches, [G; 4]);
    }

    #[test]
    fn an_arpeggio_at_random_draws_the_same_each_time_from_what_is_held_at_its_tick() {
        // Every step: a triad for its first half, the seventh degree for its second.
        let written: Vec<(u32, Note)> = (0..8)
            .flat_map(|step| {
                [
                    (step, chord(0.0, 0.5, &TRIAD)),
                    (step, at(held_for(7, 0.5), 0.5)),
                ]
            })
            .collect();
        let played = where_and_which(arpeggiated(&written, ArpMode::Random, 4, 0..16));
        assert_eq!(played.len(), 64);
        let (first, second): (Vec<_>, Vec<_>) = played.iter().partition(|&&(_, at, _)| at < 50);
        assert!(second.iter().all(|&&(.., pitch)| pitch == B));
        let triad = [C, E, G];
        assert!(first.iter().all(|&&(.., pitch)| triad.contains(&pitch)));
        // Each of the triad is drawn somewhere, and not in turn.
        assert!(triad
            .iter()
            .all(|one| first.iter().any(|&&(.., pitch)| pitch == *one)));
        let up = where_and_which(arpeggiated(&written, ArpMode::Up, 4, 0..16));
        assert_ne!(played, up);
        // Read again from nothing, it draws the same.
        assert_eq!(
            played,
            where_and_which(arpeggiated(&written, ArpMode::Random, 4, 0..16))
        );
    }

    #[test]
    fn an_arpeggio_holds_a_pitch_held_by_two_notes_once_as_the_one_struck_last() {
        // The first degree held through a step and struck again, softer, halfway
        // through it, under the third degree held through the step.
        let softer = Note::new(Tone {
            velocity: Velocity::new(0.5).unwrap(),
            ..held_for(1, 0.5).tones.lead()
        });
        let written = [
            (0, held_for(1, 1.0)),
            (0, held_for(3, 1.0)),
            (0, at(softer, 0.5)),
        ];
        let played = arpeggiated(&written, ArpMode::Up, 4, 0..1);
        // Two pitches held at every tick: the first, the third, then the first as the
        // softer note plays it, and the third.
        let loud = (Velocity::DEFAULT.as_f32() * 100.0).round() as u32;
        let expected = [
            (0, 0, C, loud),
            (0, 25, E, loud),
            (0, 50, C, 50),
            (0, 75, E, loud),
        ];
        assert_eq!(played, expected);
    }

    #[test]
    fn a_fixed_note_keeps_its_pitch_through_every_stage_that_moves_degrees() {
        let degrees = crate::fixture::curve(ValueUnit::Degrees, ValueMode::Hold, 4, &[(0, 2.0)]);
        let base = notes(1, &[(0, fixed(61)), (0, degree(1))]);
        let followed = stage(Transform::Follow, 1, &[2]);
        let transposed = stage(Transform::Transpose { semitones: 2 }, 3, &[]);
        let folded = stage(
            Transform::RangeFold {
                low_midi: 72,
                high_midi: 84,
            },
            4,
            &[],
        );
        let project = song([
            (2, degrees),
            (1, base),
            (3, followed),
            (4, transposed),
            (5, folded),
        ]);
        // The degree goes up two degrees to E, two semitones to F sharp, and an octave
        // into the window. The fixed note stays where it was written.
        assert_eq!(heard(&project, 5, 0..1), [(0, 0, 61), (0, 0, 78)]);
    }

    #[test]
    fn a_mask_passes_notes_where_its_gate_sounds_whether_the_gate_is_a_rhythm_or_notes() {
        let base = notes(
            4,
            &[
                (0, degree(1)),
                (1, degree(2)),
                (2, degree(3)),
                (3, degree(4)),
            ],
        );
        let by_rhythm = stage(Transform::Mask, 1, &[2]);
        let by_notes = stage(Transform::Mask, 1, &[3]);
        let gate = notes(4, &[(0, at(degree(1), 0.5)), (3, degree(1))]);
        let project = song([
            (1, base),
            (2, rhythm("x..x")),
            (3, gate),
            (4, by_rhythm),
            (5, by_notes),
        ]);
        assert_eq!(heard(&project, 4, 0..4), [(0, 0, C), (3, 0, C + 5)]);
        assert_eq!(heard(&project, 5, 0..4), heard(&project, 4, 0..4));
    }

    #[test]
    fn a_stage_switched_off_passes_its_notes_through() {
        let base = notes(1, &[(0, degree(1))]);
        let off = Body::Apply {
            transform: Transform::Transpose { semitones: 7 },
            bypassed: true,
            main: n(1),
            sides: Vec::new(),
        };
        let project = song([(1, base), (2, off)]);
        assert_eq!(heard(&project, 2, 0..1), [(0, 0, C)]);
    }

    #[test]
    fn a_shift_an_alternation_and_a_join_read_notes_where_they_send_time() {
        let first = notes(2, &[(0, degree(1))]);
        let second = notes(2, &[(1, degree(5))]);
        let shifted = stage(Transform::Shift { steps: 1 }, 1, &[]);
        let alternated = stage(Transform::Every { interval: 2 }, 1, &[2]);
        let joined = stage(Transform::Concat, 1, &[2]);
        let project = song([
            (1, first),
            (2, second),
            (3, shifted),
            (4, alternated),
            (5, joined),
        ]);
        assert_eq!(heard(&project, 3, 0..4), [(1, 0, C), (3, 0, C)]);
        assert_eq!(
            heard(&project, 4, 0..8),
            [(0, 0, C), (3, 0, C + 7), (4, 0, C), (7, 0, C + 7)]
        );
        assert_eq!(
            heard(&project, 5, 0..8),
            [(0, 0, C), (3, 0, C + 7), (4, 0, C), (7, 0, C + 7)]
        );
    }

    #[test]
    fn notes_made_of_a_curve_take_their_degree_where_each_hit_falls() {
        let degrees = crate::fixture::curve(
            ValueUnit::Degrees,
            ValueMode::Hold,
            4,
            &[(0, 0.0), (2, 2.0)],
        );
        let made = Transform::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::DEFAULT,
            gate: NoteGate::DEFAULT,
        };
        let project = song([(1, degrees), (2, rhythm("x.x.")), (3, stage(made, 1, &[2]))]);
        assert_eq!(heard(&project, 3, 0..4), [(0, 0, C), (2, 0, C + 4)]);
    }

    /// The stage that makes notes of a curve, each as hard as a note is by default and
    /// held for so many steps.
    fn made_of_a_curve(gate: f32) -> Transform {
        Transform::NotesFromValues {
            degree_offset: 0,
            velocity: Velocity::DEFAULT,
            gate: NoteGate::new(gate).unwrap(),
        }
    }

    #[test]
    fn notes_made_of_a_curve_are_struck_at_each_hit_of_a_rhythm_at_twice_the_pace() {
        let degrees = crate::fixture::curve(ValueUnit::Degrees, ValueMode::Hold, 4, &[(0, 0.0)]);
        let double = stage(Transform::TimeScale { num: 2, den: 1 }, 1, &[]);
        let nodes = [
            (1, rhythm("x")),
            (2, double),
            (3, degrees),
            (4, stage(made_of_a_curve(0.5), 3, &[2])),
        ];
        let project = song(nodes);
        // Two hits fall in each step, and each is a note where it falls.
        assert_eq!(struck_at(&project, 4, 0), [0, 5_000]);
        assert_eq!(heard(&project, 4, 0..1), [(0, 0, C), (0, 50, C)]);
    }

    #[test]
    fn written_notes_and_notes_made_of_a_curve_come_round_before_their_first_step() {
        let written = [1, 2, 3, 4, 5].map(degree);
        let written: Vec<_> = (0..).zip(written).collect();
        // A curve of three steps that makes the second, fourth and sixth degrees.
        let points = [(0, 1.0), (1, 3.0), (2, 5.0)];
        let degrees = crate::fixture::curve(ValueUnit::Degrees, ValueMode::Hold, 3, &points);
        let nodes = [
            (1, notes(5, &written)),
            (2, rhythm("xxxx")),
            (3, degrees),
            (4, stage(made_of_a_curve(0.4), 3, &[2])),
        ];
        let project = song(nodes);
        // One note a step, with the step it sounds in.
        let sounded = |node| {
            let heard = heard(&project, node, -5..2);
            let sounded = heard.iter().map(|&(step, _, pitch)| (step, pitch));
            sounded.collect::<Vec<_>>()
        };
        let (d, e, f, g, a) = (C + 2, C + 4, C + 5, C + 7, C + 9);
        // Five steps before its first, a node of five steps is at its first step.
        let five = [(-5, C), (-4, d), (-3, e), (-2, f), (-1, g), (0, C), (1, d)];
        assert_eq!(sounded(1), five);
        // The curve of three steps is then at its second.
        let made = [(-5, f), (-4, a), (-3, d), (-2, f), (-1, a), (0, d), (1, f)];
        assert_eq!(sounded(4), made);
    }

    #[test]
    fn a_dynamic_a_shape_and_a_control_read_their_curves_where_each_note_falls() {
        let share = |points: &[(u32, f32)]| {
            crate::fixture::curve(ValueUnit::Normalized, ValueMode::Ramp, 2, points)
        };
        let base = notes(2, &[(0, degree(1)), (0, at(degree(1), 0.5))]);
        let softer = stage(Transform::Velocity { scale: 0.5 }, 1, &[]);
        let shaped = stage(Transform::Shape, 1, &[2, 2]);
        let pan = Transform::Control {
            target: cadence_model::material::transform::ControlName::new("pan").unwrap(),
        };
        let nodes = [
            (1, base),
            (2, share(&[(0, 0.0), (1, 1.0)])),
            (3, softer),
            (4, shaped),
        ];
        let project = song(nodes.into_iter().chain([(5, stage(pan, 4, &[2]))]));
        let grooves = GrooveBank::empty();
        let mut walk = Walk::new(project.parts(), &grooves);
        let seat = walk.alone();
        let mut levels = |node| {
            let read = walk.notes(n(node), 0, &seat).unwrap();
            let tone = |note: &Sounding<'_>| {
                let lead = note.tones.lead();
                (lead.velocity.as_f32(), lead.gate.as_f32())
            };
            read.iter()
                .map(|note| (tone(note), note.locks.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(levels(3), [((0.4, 0.75), vec![]), ((0.4, 0.75), vec![])]);
        // The curve is at nothing where the first note falls and half way up at the
        // second: a shaped note is never silent, and keeps a twentieth of its gate.
        let shaped = [((0.01, 0.075), vec![]), ((0.4, 0.75), vec![])];
        assert_eq!(levels(4), shaped);
        let locked = levels(5);
        assert_eq!(locked[0].1, [(n(5), 0.0)]);
        assert_eq!(locked[1].1, [(n(5), 0.5)]);
    }

    #[test]
    fn a_chance_keeps_the_same_notes_every_time_it_is_read() {
        let base = notes(1, &[(0, degree(1))]);
        let chance = Transform::Chance {
            probability: 0.5,
            seed: 11,
        };
        let project = song([(1, base), (2, stage(chance, 1, &[]))]);
        let first = heard(&project, 2, 0..64);
        assert_eq!(first, heard(&project, 2, 0..64));
        assert!(
            (16..48).contains(&first.len()),
            "{} of 64 kept",
            first.len()
        );
    }
}
