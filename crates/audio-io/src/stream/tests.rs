use super::*;
use std::ops::RangeInclusive;
use std::time::Duration;

fn offer(
    format: cpal::SampleFormat,
    channels: u16,
    rates: RangeInclusive<u32>,
) -> SupportedStreamConfigRange {
    offer_with_buffer(format, channels, rates, SupportedBufferSize::Unknown)
}

fn offer_with_buffer(
    format: cpal::SampleFormat,
    channels: u16,
    rates: RangeInclusive<u32>,
    buffer: SupportedBufferSize,
) -> SupportedStreamConfigRange {
    let (lowest, highest) = rates.into_inner();
    SupportedStreamConfigRange::new(channels, lowest, highest, buffer, format)
}

/// The rate, the channels and the format settled on.
fn settled(
    offers: &[SupportedStreamConfigRange],
    asked_rate: u32,
) -> Option<(u32, u16, SampleFormat)> {
    let (settled, _, _) = settle(offers.iter().copied(), asked_rate, BufferSize::Default)?;
    Some((settled.rate.get(), settled.channels.get(), settled.format))
}

#[test]
fn a_float_is_preferred_then_the_widest_whole_numbers_with_signed_before_unsigned() {
    use cpal::SampleFormat as Cpal;
    let at = |formats: &[Cpal]| {
        let offers: Vec<_> = formats
            .iter()
            .map(|&format| offer(format, 2, 48_000..=48_000))
            .collect();
        settled(&offers, 48_000).map(|(_, _, format)| format)
    };
    assert_eq!(
        at(&[Cpal::I16, Cpal::F32, Cpal::I32]),
        Some(SampleFormat::F32)
    );
    assert_eq!(
        at(&[Cpal::I16, Cpal::I24, Cpal::U32, Cpal::I32]),
        Some(SampleFormat::I32)
    );
    // Signed beats unsigned at every integer width (32, 24, 16 and 8 bits).
    assert_eq!(at(&[Cpal::U32, Cpal::I32]), Some(SampleFormat::I32));
    assert_eq!(at(&[Cpal::U24, Cpal::I24]), Some(SampleFormat::I24));
    assert_eq!(at(&[Cpal::U16, Cpal::I16]), Some(SampleFormat::I16));
    assert_eq!(at(&[Cpal::U8, Cpal::I8]), Some(SampleFormat::I8));

    assert_eq!(
        at(&[Cpal::U24, Cpal::I16, Cpal::U16]),
        Some(SampleFormat::U24)
    );
    assert_eq!(
        at(&[Cpal::U8, Cpal::I16, Cpal::I8]),
        Some(SampleFormat::I16)
    );
    // What a stream does not write is passed over, and with nothing else there is
    // nothing to settle on.
    assert_eq!(
        at(&[Cpal::F64, Cpal::I64, Cpal::U64, Cpal::DsdU8, Cpal::U8]),
        Some(SampleFormat::U8)
    );
    assert_eq!(at(&[Cpal::F64, Cpal::I64, Cpal::U64, Cpal::DsdU8]), None);
    assert_eq!(at(&[]), None);
}

#[test]
fn asked_rate_wins_else_lowest_offered_above_else_highest_below() {
    use cpal::SampleFormat as Cpal;
    let one = |format, rates| [offer(format, 2, rates)];
    assert_eq!(
        settled(&one(Cpal::F32, 8_000..=192_000), 48_000),
        Some((48_000, 2, SampleFormat::F32))
    );
    assert_eq!(
        settled(&one(Cpal::F32, 88_200..=96_000), 48_000),
        Some((88_200, 2, SampleFormat::F32))
    );
    assert_eq!(
        settled(&one(Cpal::F32, 8_000..=44_100), 48_000),
        Some((44_100, 2, SampleFormat::F32))
    );
    // The asked rate in whole numbers before a float at another rate.
    let offers = [
        offer(Cpal::F32, 2, 44_100..=44_100),
        offer(Cpal::I16, 2, 48_000..=48_000),
    ];
    assert_eq!(
        settled(&offers, 48_000),
        Some((48_000, 2, SampleFormat::I16))
    );
    // Above beats below even when below is numerically closer (96 kHz beats 22.05 kHz and
    // 44.1 kHz when 48 kHz is asked).
    let offers = [
        offer(Cpal::F32, 2, 22_050..=22_050),
        offer(Cpal::F32, 2, 44_100..=44_100),
        offer(Cpal::F32, 2, 96_000..=96_000),
    ];
    assert_eq!(
        settled(&offers, 48_000),
        Some((96_000, 2, SampleFormat::F32))
    );
    // Among rates above asked, take the lowest.
    let offers = [
        offer(Cpal::F32, 2, 192_000..=192_000),
        offer(Cpal::F32, 2, 88_200..=88_200),
        offer(Cpal::F32, 2, 96_000..=96_000),
    ];
    assert_eq!(
        settled(&offers, 48_000),
        Some((88_200, 2, SampleFormat::F32))
    );
    // Only when nothing is at or above asked, take the highest below.
    let offers = [
        offer(Cpal::F32, 2, 22_050..=22_050),
        offer(Cpal::F32, 2, 44_100..=44_100),
        offer(Cpal::F32, 2, 32_000..=32_000),
    ];
    assert_eq!(
        settled(&offers, 48_000),
        Some((44_100, 2, SampleFormat::F32))
    );
}

#[test]
fn inverted_or_zero_ranges_are_refused() {
    use cpal::SampleFormat as Cpal;
    // Inverted sample rate range (min > max).
    let inverted_rate =
        SupportedStreamConfigRange::new(2, 96_000, 44_100, SupportedBufferSize::Unknown, Cpal::F32);
    assert_eq!(settled(&[inverted_rate], 48_000), None);
    // Zero sample rate.
    let zero_rate =
        SupportedStreamConfigRange::new(2, 0, 48_000, SupportedBufferSize::Unknown, Cpal::F32);
    assert_eq!(settled(&[zero_rate], 48_000), None);
    // Inverted or zero buffer range.
    let inverted_buf = offer_with_buffer(
        Cpal::F32,
        2,
        48_000..=48_000,
        SupportedBufferSize::Range { min: 512, max: 128 },
    );
    let zero_buf = offer_with_buffer(
        Cpal::F32,
        2,
        48_000..=48_000,
        SupportedBufferSize::Range { min: 0, max: 512 },
    );
    assert_eq!(settled(&[inverted_buf, zero_buf], 48_000), None);
    // A valid offer beside malformed ones is still chosen cleanly.
    let valid = offer(Cpal::I16, 2, 44_100..=44_100);
    assert_eq!(
        settled(&[inverted_rate, inverted_buf, valid], 48_000),
        Some((44_100, 2, SampleFormat::I16))
    );
}

#[test]
fn choose_uses_the_devices_own_default_rate() {
    use cpal::SampleFormat as Cpal;
    let offers = [
        offer(Cpal::F32, 2, 44_100..=44_100),
        offer(Cpal::F32, 2, 48_000..=48_000),
        offer(Cpal::F32, 2, 96_000..=96_000),
    ];
    for own_rate in [44_100, 48_000, 96_000] {
        let own = SupportedStreamConfig::new(2, own_rate, SupportedBufferSize::Unknown, Cpal::F32);
        let (settled, _, _) = choose(&own, offers, BufferSize::Default).unwrap();
        assert_eq!(settled.rate.get(), own_rate);
    }
}

#[test]
fn buffer_size_requests_hold_to_the_offered_range_and_report_latency() {
    use cpal::SampleFormat as Cpal;
    let nz = |v| NonZeroU32::new(v).unwrap();
    let ranged = [offer_with_buffer(
        Cpal::F32,
        2,
        48_000..=48_000,
        SupportedBufferSize::Range { min: 64, max: 1024 },
    )];
    let expected_range = BufferRange::new(nz(64), nz(1024));

    // Default buffer size passes Default to cpal and leaves size/latency unset until the
    // opened stream reports it.
    let (settled, cpal_buf, _) = settle(ranged, 48_000, BufferSize::Default).unwrap();
    assert_eq!(cpal_buf, cpal::BufferSize::Default);
    assert_eq!(settled.buffer_range, expected_range);
    assert_eq!(settled.buffer_frames, None);
    assert_eq!(settled.latency(), None);

    // An in-range request passes through exact and computes latency.
    let (settled, cpal_buf, _) = settle(ranged, 48_000, BufferSize::Frames(nz(480))).unwrap();
    assert_eq!(cpal_buf, cpal::BufferSize::Fixed(480));
    assert_eq!(settled.buffer_range, expected_range);
    assert_eq!(settled.buffer_frames, Some(nz(480)));
    assert_eq!(settled.latency(), Some(Duration::from_millis(10)));

    // Below minimum clamps up; above maximum clamps down.
    let (low, cpal_low, _) = settle(ranged, 48_000, BufferSize::Frames(nz(16))).unwrap();
    assert_eq!(cpal_low, cpal::BufferSize::Fixed(64));
    assert_eq!(low.buffer_frames, Some(nz(64)));
    let (high, cpal_high, _) = settle(ranged, 48_000, BufferSize::Frames(nz(4096))).unwrap();
    assert_eq!(cpal_high, cpal::BufferSize::Fixed(1024));
    assert_eq!(high.buffer_frames, Some(nz(1024)));

    // When the device reports Unknown buffer range, a requested frame count passes through.
    let unknown = [offer(Cpal::F32, 2, 48_000..=48_000)];
    let (settled, cpal_buf, _) = settle(unknown, 48_000, BufferSize::Frames(nz(256))).unwrap();
    assert_eq!(cpal_buf, cpal::BufferSize::Fixed(256));
    assert_eq!(settled.buffer_range, None);
    assert_eq!(settled.buffer_frames, Some(nz(256)));
    assert_eq!(settled.latency(), Some(Duration::from_nanos(5_333_333)));
}

#[test]
fn two_channels_are_preferred_then_the_fewest_more_then_one() {
    use cpal::SampleFormat as Cpal;
    let channels = |counts: &[u16]| {
        let offers: Vec<_> = counts
            .iter()
            .map(|&count| offer(Cpal::F32, count, 48_000..=48_000))
            .collect();
        settled(&offers, 48_000).map(|(_, channels, _)| channels)
    };
    assert_eq!(channels(&[1, 8, 2]), Some(2));
    assert_eq!(channels(&[1, 8, 6]), Some(6));
    assert_eq!(channels(&[1]), Some(1));
    assert_eq!(channels(&[0]), None);
    // Both sides in whole numbers before a float on one channel.
    let offers = [
        offer(Cpal::F32, 1, 48_000..=48_000),
        offer(Cpal::I16, 2, 48_000..=48_000),
    ];
    assert_eq!(
        settled(&offers, 48_000),
        Some((48_000, 2, SampleFormat::I16))
    );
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
        (ErrorKind::RealtimeDenied, Fault::RealtimeDenied),
        (ErrorKind::DeviceNotAvailable, Fault::DeviceLost),
        (ErrorKind::DeviceChanged, Fault::DeviceChanged),
        (ErrorKind::StreamInvalidated, Fault::Invalidated),
        (ErrorKind::BackendError, Fault::Failed),
        (ErrorKind::Other, Fault::Failed),
    ];
    for (kind, fault) in faults {
        assert_eq!(Fault::of(kind), fault, "{kind:?}");
    }
}

#[test]
fn fault_feed_drains_every_queued_fault_in_order_and_counts_lost_ones() {
    let (mut reporter, mut feed) = fault_ring();
    reporter.report(Fault::DeviceChanged);
    for _ in 0..FAULTS + 1 {
        reporter.report(Fault::Underrun);
    }
    let (drained, lost) = feed.faults().into_parts();
    // The ring holds 1,024: the first and 1,023 underruns, and two did not fit.
    assert_eq!(drained.len(), FAULTS);
    assert_eq!(drained[0], Fault::DeviceChanged);
    assert!(drained[1..].iter().all(|&fault| fault == Fault::Underrun));
    assert_eq!(lost.count(), 2);
    assert_eq!(feed.lost(), 2);

    // Subsequent drain reports empty and zero newly lost, while total lost stays 2.
    let (drained, lost) = feed.faults().into_parts();
    assert!(drained.is_empty());
    assert_eq!(lost.count(), 0);
    assert_eq!(feed.lost(), 2);

    // One more fault arrives cleanly.
    reporter.report(Fault::RealtimeDenied);
    let (drained, lost) = feed.faults().into_parts();
    assert_eq!(drained, [Fault::RealtimeDenied]);
    assert_eq!(lost.count(), 0);
    assert_eq!(feed.lost(), 2);
}
