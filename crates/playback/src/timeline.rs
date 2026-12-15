//! The timeline: which step of the song each step of the transport plays, through loop
//! passes and past the song's end.

use cadence_music::time::EndRule;
use std::num::NonZeroU64;

/// A stretch of a song that repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    start: u64,
    length: NonZeroU64,
}

impl Region {
    /// `length` steps from `start`. A region has at least one step, and ends at a step
    /// that can be counted.
    pub fn new(start: u64, length: u64) -> Option<Self> {
        let length = NonZeroU64::new(length)?;
        start.checked_add(length.get())?;
        Some(Self { start, length })
    }

    pub const fn start(self) -> u64 {
        self.start
    }

    pub const fn length(self) -> u64 {
        self.length.get()
    }

    /// The step after its last.
    pub const fn end(self) -> u64 {
        self.start + self.length.get()
    }
}

/// One stretch of the transport and the song it plays: from transport step `from` the
/// song is at step `song`. With a region, the song repeats it once it is reached.
/// Otherwise `end` says what happens when the song runs out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub from: u64,
    pub song: u64,
    pub region: Option<Region>,
    pub end: EndRule,
}

impl Segment {
    pub const fn new(from: u64, song: u64, region: Option<Region>, end: EndRule) -> Self {
        Self {
            from,
            song,
            region,
            end,
        }
    }

    /// How far into the song the transport is, counted without its region or its end.
    fn reached(&self, transport: u64) -> Option<u64> {
        self.song.checked_add(transport.checked_sub(self.from)?)
    }

    /// The song step at `transport` whatever the song's length: through the region, and
    /// on past where the song now ends. None before the segment starts.
    pub(crate) fn song_step_unbounded(&self, transport: u64) -> Option<u64> {
        let reached = self.reached(transport)?;
        Some(match self.region {
            Some(region) if reached >= region.start() => {
                region.start() + (reached - region.start()) % region.length()
            }
            _ => reached,
        })
    }

    /// The song step heard at `transport`. None before the segment starts, and past the
    /// end of a song that does not loop.
    pub fn song_step(&self, transport: u64, song_length: u64) -> Option<u64> {
        let step = self.song_step_unbounded(transport)?;
        if song_length == 0 {
            return None;
        }
        match self.end {
            _ if step < song_length => Some(step),
            EndRule::Loop => Some(step % song_length),
            EndRule::Stop | EndRule::Continue => None,
        }
    }

    /// The song step a clock that follows the song reads at `transport`: the step
    /// heard, and past the end of a song that does not loop, the step the song would
    /// have reached. None before the segment starts.
    pub fn song_step_onward(&self, transport: u64, song_length: u64) -> Option<u64> {
        let heard = self.song_step(transport, song_length);
        heard.or_else(|| self.song_step_unbounded(transport))
    }

    /// The song step the song's own settings are read at: the step heard, and past the
    /// end of a song that does not loop, its last. None before the segment starts.
    pub fn song_step_held(&self, transport: u64, song_length: u64) -> Option<u64> {
        let reached = self.song_step_unbounded(transport)?;
        let heard = self.song_step(transport, song_length);
        Some(heard.unwrap_or(reached.min(song_length.saturating_sub(1))))
    }

    /// The transport step playback stops at by itself: where a song that ends by
    /// stopping runs out, unless a region keeps it going round.
    pub fn stop_at(&self, song_length: u64) -> Option<u64> {
        if self.end != EndRule::Stop || self.region.is_some() {
            return None;
        }
        self.from.checked_add(song_length.saturating_sub(self.song))
    }

    /// The transport step at which the pass of the region, or of a looping song, that
    /// is playing at `transport` ends.
    pub(crate) fn pass_end(&self, transport: u64, song_length: u64) -> Option<u64> {
        let reached = self.reached(transport)?;
        let left = match self.region {
            Some(region) if reached < region.start() => region.end() - reached,
            Some(region) => region.length() - (reached - region.start()) % region.length(),
            None if self.end == EndRule::Loop && song_length > 0 => {
                song_length - reached % song_length
            }
            None => return None,
        };
        transport.checked_add(left)
    }
}

/// The segments a transport plays through, in the order they take over. There is
/// always one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline {
    segments: Vec<Segment>,
}

impl Timeline {
    pub fn new(initial: Segment) -> Self {
        Self {
            segments: vec![initial],
        }
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// How many segments have taken over by `transport`, the first included.
    fn landed(&self, transport: u64) -> usize {
        let landed = self.segments.partition_point(|held| held.from <= transport);
        landed.max(1)
    }

    /// The segment playing at `transport`.
    pub fn segment_at(&self, transport: u64) -> Segment {
        let index = self.landed(transport).saturating_sub(1);
        self.segments
            .get(index)
            .or_else(|| self.segments.first())
            .copied()
            .unwrap_or(Segment::new(0, 0, None, EndRule::Stop))
    }

    /// The song step heard at `transport`.
    pub fn song_step(&self, transport: u64, song_length: u64) -> Option<u64> {
        self.segment_at(transport).song_step(transport, song_length)
    }

    /// The region repeating at `transport`.
    pub fn looping_at(&self, transport: u64) -> Option<Region> {
        self.segment_at(transport).region
    }

    /// The transport step at which the pass playing at `transport` ends.
    pub fn pass_end(&self, transport: u64, song_length: u64) -> Option<u64> {
        self.segment_at(transport).pass_end(transport, song_length)
    }

    /// The transport step playback stops at by itself, if the segment playing at
    /// `transport` runs out before another takes over.
    pub fn stop_at(&self, transport: u64, song_length: u64) -> Option<u64> {
        let landed = self.landed(transport);
        let stop = self
            .segments
            .get(landed.saturating_sub(1))?
            .stop_at(song_length)?;
        let next = self.segments.get(landed);
        next.is_none_or(|next| next.from > stop).then_some(stop)
    }

    /// Has a segment take over at its first step, in place of any that would have
    /// taken over then or later.
    pub fn remap(&mut self, segment: Segment) {
        self.segments.retain(|held| held.from < segment.from);
        self.segments.push(segment);
    }

    /// Forgets the segments that have not taken over by `transport`.
    pub fn cancel_after(&mut self, transport: u64) {
        self.segments.truncate(self.landed(transport));
    }

    /// Forgets the segments that stopped playing before `transport`.
    pub fn prune_before(&mut self, transport: u64) {
        self.segments
            .drain(..self.landed(transport).saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_wrap_continue_and_stop_rules() {
        let len = 64;
        let looping = Timeline::new(Segment::new(0, 0, None, EndRule::Loop));
        assert_eq!(looping.song_step(0, len), Some(0));
        assert_eq!(looping.song_step(63, len), Some(63));
        assert_eq!(looping.song_step(64, len), Some(0));
        assert_eq!(looping.song_step(130, len), Some(2));
        assert_eq!(looping.pass_end(0, len), Some(64));
        assert_eq!(looping.pass_end(65, len), Some(128));
        assert_eq!(looping.stop_at(0, len), None);

        let continuing = Timeline::new(Segment::new(0, 0, None, EndRule::Continue));
        assert_eq!(continuing.song_step(63, len), Some(63));
        assert_eq!(continuing.song_step(64, len), None);
        assert_eq!(continuing.pass_end(0, len), None);
        assert_eq!(continuing.stop_at(0, len), None);

        let stopping = Timeline::new(Segment::new(0, 0, None, EndRule::Stop));
        assert_eq!(stopping.song_step(63, len), Some(63));
        assert_eq!(stopping.song_step(64, len), None);
        assert_eq!(stopping.stop_at(0, len), Some(64));
        assert_eq!(stopping.stop_at(16, len), Some(64));

        // Past the end of a song that does not loop, a clock runs on and the song's own
        // settings stay at its last step.
        for segment in [continuing.segment_at(0), stopping.segment_at(0)] {
            assert_eq!(segment.song_step_onward(63, len), Some(63));
            assert_eq!(segment.song_step_onward(70, len), Some(70));
            assert_eq!(segment.song_step_held(63, len), Some(63));
            assert_eq!(segment.song_step_held(70, len), Some(63));
        }
        let looping = looping.segment_at(0);
        assert_eq!(looping.song_step_onward(70, len), Some(6));
        assert_eq!(looping.song_step_held(70, len), Some(6));
        let later = Segment::new(8, 0, None, EndRule::Continue);
        assert_eq!(later.song_step_onward(7, len), None);
        assert_eq!(later.song_step_held(7, len), None);

        // A segment that starts past the song's end stops where it starts.
        let late = Segment::new(8, 70, None, EndRule::Stop);
        assert_eq!(late.stop_at(len), Some(8));
        assert_eq!(late.song_step(8, len), None);
        assert_eq!(late.song_step_unbounded(8), Some(70));
        assert_eq!(late.song_step(7, len), None);
        // A region has at least a step and an end that can be counted.
        assert_eq!(Region::new(16, 0), None);
        assert_eq!(Region::new(u64::MAX, 1), None);
        let region = Region::new(16, 8).unwrap();
        assert_eq!((region.start(), region.length(), region.end()), (16, 8, 24));
    }

    #[test]
    fn exact_loop_passes_and_pass_end() {
        let len = 256;
        let tl = Timeline::new(Segment::new(16, 64, Region::new(64, 32), EndRule::Stop));
        assert_eq!(tl.looping_at(16), Region::new(64, 32));
        assert_eq!(tl.song_step(16, len), Some(64));
        assert_eq!(tl.song_step(47, len), Some(95));
        assert_eq!(tl.song_step(48, len), Some(64));
        assert_eq!(tl.song_step(80, len), Some(64));
        assert_eq!(tl.pass_end(16, len), Some(48));
        assert_eq!(tl.pass_end(30, len), Some(48));
        assert_eq!(tl.pass_end(48, len), Some(80));
        assert_eq!(tl.stop_at(16, len), None, "looping prevents auto-stop");

        // Entering a loop region from before its start plays up to start + len on pass 1.
        let lead_in = Timeline::new(Segment::new(0, 48, Region::new(64, 32), EndRule::Loop));
        assert_eq!(lead_in.song_step(0, len), Some(48));
        assert_eq!(lead_in.song_step(16, len), Some(64));
        assert_eq!(lead_in.song_step(48, len), Some(64));
        assert_eq!(lead_in.pass_end(0, len), Some(48));
        assert_eq!(lead_in.pass_end(16, len), Some(48));
    }

    #[test]
    fn remap_lands_on_its_step_cancel_and_prune_work() {
        let len = 256;
        let mut tl = Timeline::new(Segment::new(0, 0, None, EndRule::Loop));
        tl.remap(Segment::new(64, 128, Region::new(128, 64), EndRule::Loop));
        assert_eq!(tl.song_step(63, len), Some(63));
        assert_eq!(tl.song_step(64, len), Some(128));
        assert_eq!(tl.song_step(127, len), Some(191));
        assert_eq!(tl.song_step(128, len), Some(128));
        assert_eq!(tl.segment_at(63).from, 0);
        assert_eq!(tl.segment_at(64).from, 64);

        // Replacing at same step replaces the segment; cancelling drops future ones.
        tl.remap(Segment::new(64, 192, None, EndRule::Stop));
        assert_eq!(tl.song_step(64, len), Some(192));
        assert_eq!(tl.stop_at(64, len), Some(128));
        tl.cancel_after(32);
        assert_eq!(tl.segments().len(), 1);
        assert_eq!(tl.song_step(64, len), Some(64));

        // Pruning drops historical segments strictly before active.
        tl.remap(Segment::new(64, 128, None, EndRule::Loop));
        tl.remap(Segment::new(128, 0, None, EndRule::Loop));
        tl.prune_before(100);
        assert_eq!(tl.segments().len(), 2);
        assert_eq!(tl.segments()[0].from, 64);
        assert_eq!(tl.segments()[1].from, 128);
    }
}
