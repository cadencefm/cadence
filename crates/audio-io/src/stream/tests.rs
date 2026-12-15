use super::*;
use cpal::SupportedBufferSize;
use std::ops::RangeInclusive;

fn offer(
    format: SampleFormat,
    channels: u16,
    rates: RangeInclusive<u32>,
) -> SupportedStreamConfigRange {
    let (lowest, highest) = rates.into_inner();
    let buffer = SupportedBufferSize::Unknown;
    SupportedStreamConfigRange::new(channels, lowest, highest, buffer, format)
}

/// The rate, the channels and the format settled on.
fn settled(
    offers: &[SupportedStreamConfigRange],
    own_rate: u32,
) -> Option<(u32, u16, SampleFormat)> {
    let (settled, _) = settle(offers.iter().copied(), own_rate)?;
    Some((settled.rate, settled.channels.get(), settled.format))
}

#[test]
fn a_float_is_preferred_then_the_widest_whole_numbers() {
    use SampleFormat::*;
    let at = |formats: &[SampleFormat]| {
        let offers: Vec<_> = formats
            .iter()
            .map(|&format| offer(format, 2, 48_000..=48_000))
            .collect();
        settled(&offers, 48_000).map(|(_, _, format)| format)
    };
    assert_eq!(at(&[I16, F32, I32]), Some(F32));
    assert_eq!(at(&[I16, I24, U32, I32]), Some(I32));
    assert_eq!(at(&[U24, I16, U16]), Some(U24));
    assert_eq!(at(&[U8, I16, I8]), Some(I16));
    // What a stream does not write is passed over, and with nothing else there is
    // nothing to settle on.
    assert_eq!(at(&[F64, I64, U64, DsdU8, U8]), Some(U8));
    assert_eq!(at(&[F64, I64, U64, DsdU8]), None);
    assert_eq!(at(&[]), None);
}

#[test]
fn the_devices_own_rate_is_preferred_and_otherwise_the_nearest_offered() {
    use SampleFormat::*;
    let one = |format, rates| [offer(format, 2, rates)];
    assert_eq!(
        settled(&one(F32, 8_000..=192_000), 48_000),
        Some((48_000, 2, F32))
    );
    assert_eq!(
        settled(&one(F32, 88_200..=96_000), 48_000),
        Some((88_200, 2, F32))
    );
    assert_eq!(
        settled(&one(F32, 8_000..=44_100), 48_000),
        Some((44_100, 2, F32))
    );
    // The device's own rate in whole numbers before a float at another rate.
    let offers = [
        offer(F32, 2, 44_100..=44_100),
        offer(I16, 2, 48_000..=48_000),
    ];
    assert_eq!(settled(&offers, 48_000), Some((48_000, 2, I16)));
    // Of two rates neither the device's own, the nearer.
    let offers = [
        offer(F32, 2, 96_000..=96_000),
        offer(F32, 2, 22_050..=22_050),
    ];
    assert_eq!(settled(&offers, 48_000), Some((22_050, 2, F32)));
}

#[test]
fn two_channels_are_preferred_then_the_fewest_more_then_one() {
    use SampleFormat::*;
    let channels = |counts: &[u16]| {
        let offers: Vec<_> = counts
            .iter()
            .map(|&count| offer(F32, count, 48_000..=48_000))
            .collect();
        settled(&offers, 48_000).map(|(_, channels, _)| channels)
    };
    assert_eq!(channels(&[1, 8, 2]), Some(2));
    assert_eq!(channels(&[1, 8, 6]), Some(6));
    assert_eq!(channels(&[1]), Some(1));
    assert_eq!(channels(&[0]), None);
    // Both sides in whole numbers before a float on one channel.
    let offers = [
        offer(F32, 1, 48_000..=48_000),
        offer(I16, 2, 48_000..=48_000),
    ];
    assert_eq!(settled(&offers, 48_000), Some((48_000, 2, I16)));
}

/// A source whose frames count up, the right half the left and of the other sign, and
/// that remembers the most it was asked for at once.
struct Counting {
    next: u32,
    most: usize,
}

impl Counting {
    fn frame(count: u32) -> [f32; 2] {
        let level = (count % 1_000) as f32 / 1_000.0;
        [level, -0.5 * level]
    }
}

impl Source for Counting {
    fn render(&mut self, out: &mut [[f32; 2]]) {
        self.most = self.most.max(out.len());
        for frame in out {
            *frame = Self::frame(self.next);
            self.next += 1;
        }
    }
}

#[test]
fn a_device_is_given_every_frame_once_whatever_it_asks_for_at_a_time() {
    for channels in [1, 2, 3] {
        let channels = NonZeroUsize::new(channels).unwrap();
        let mut source = Counting { next: 0, most: 0 };
        let mut block = Box::new([[0.0; 2]; BLOCK_FRAMES]);
        let asked = [1, 7, 0, 1_024, 1_025, 3_000, 64];
        let mut heard = Vec::new();
        for frames in asked {
            let mut out = vec![9.0_f32; frames * channels.get()];
            fill(&mut source, &mut block, &mut out, channels);
            heard.extend(out);
        }
        let total: usize = asked.iter().sum();
        assert_eq!(source.next as usize, total);
        // A block at most is rendered at a time.
        assert_eq!(source.most, BLOCK_FRAMES);
        let expected: Vec<f32> = (0..total as u32)
            .flat_map(|count| {
                let [left, right] = Counting::frame(count);
                match channels.get() {
                    1 => vec![0.5 * left + 0.5 * right],
                    more => [vec![left, right], vec![0.0; more - 2]].concat(),
                }
            })
            .collect();
        assert_eq!(heard, expected);
    }
}

#[test]
fn a_buffer_that_ends_partway_through_a_frame_ends_in_silence() {
    let channels = NonZeroUsize::new(2).unwrap();
    let mut source = Counting { next: 1, most: 0 };
    let mut block = Box::new([[0.0; 2]; BLOCK_FRAMES]);
    let mut out = [9_i16; 5];
    fill(&mut source, &mut block, &mut out, channels);
    // One and two thousandths of full scale on the left, half as much the other way on
    // the right, and the odd sample silent.
    assert_eq!(out, [33, -16, 66, -33, 0]);
    assert_eq!(source.next, 3);
}

#[test]
fn each_fault_says_what_befell_the_stream() {
    let faults = [
        (ErrorKind::Xrun, Fault::Underrun),
        (ErrorKind::DeviceNotAvailable, Fault::DeviceLost),
        (ErrorKind::DeviceChanged, Fault::Rerouted),
        (ErrorKind::StreamInvalidated, Fault::Invalidated),
        (ErrorKind::BackendError, Fault::Failed),
        (ErrorKind::Other, Fault::Failed),
    ];
    for (kind, fault) in faults {
        assert_eq!(Fault::of(kind), fault, "{kind:?}");
    }
}

#[test]
fn faults_past_a_full_ring_are_counted_as_missed() {
    let (mut reporter, mut read, missed) = faults();
    reporter.report(Fault::Rerouted);
    for _ in 0..1_024 + 1 {
        reporter.report(Fault::Underrun);
    }
    assert_eq!(read.pop(), Ok(Fault::Rerouted));
    let mut underruns = 0;
    while let Ok(fault) = read.pop() {
        assert_eq!(fault, Fault::Underrun);
        underruns += 1;
    }
    // The ring holds 1,024: the first and 1,023 underruns, and two did not fit.
    assert_eq!(underruns, 1_023);
    assert_eq!(missed.load(Ordering::Relaxed), 2);
}
