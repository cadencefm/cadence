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

/// Builds a synthetic 4-step score with a synth lead rack (plus optional reverb and mute
/// flags) for testing the live callback and preparation pipeline without opening audio
/// hardware.
fn test_score(muted: bool, with_reverb: bool) -> cadence_playback::score::Score {
    use cadence_dsp::reverb::ReverbPatch;
    use cadence_dsp::tempo::Bpm;
    use cadence_id::{id, RackId};
    use cadence_music::note::{NoteGate, Offset, Tone, Tones, Velocity};
    use cadence_music::time::EndRule;
    use cadence_notation::note::MidiNote;
    use cadence_playback::score::{Builder, Span, Start, Tempo};
    use cadence_playback::sound::Sound;
    use cadence_sound::instrument::Instrument;
    use cadence_sound::mixer::{
        EffectDevice, EffectKind, LiveFlags, Mixer, MixerName, Rack, Strip, StripRef,
    };

    let lead_id: RackId = id!(RackId(1));
    let name = |text| MixerName::new(text).expect("valid name");
    let chain = if with_reverb {
        vec![EffectDevice::new(
            id!(EffectId(1)),
            name("Reverb"),
            false,
            EffectKind::Reverb(ReverbPatch {
                decay_seconds: 1.5,
                mix: 0.4,
                ..ReverbPatch::default()
            }),
        )
        .expect("valid effect")]
    } else {
        Vec::new()
    };
    let strip = Strip::new(name("Lead"), chain, Vec::new(), Vec::new(), 1.0, 0.0).unwrap();
    let lead = Rack::new(
        lead_id,
        strip,
        Some(Instrument::default()),
        StripRef::Master,
        Vec::new(),
    )
    .unwrap();
    let mixer = Mixer::new(Strip::master(), vec![lead], Vec::new()).unwrap();
    let mut flags = LiveFlags::default();
    if muted {
        flags.set_strip_muted(StripRef::Rack(lead_id), true);
    }
    let sound = Sound::new(mixer, flags, Arc::from([]), 4, Err).unwrap();
    let mut builder = Builder::new(
        Span::Song { end: EndRule::Loop },
        4,
        Tempo::steady(Bpm::DEFAULT),
        sound,
        [],
    )
    .unwrap();
    let tone = Tone {
        pitch: MidiNote::new(60).unwrap(),
        velocity: Velocity::DEFAULT,
        gate: NoteGate::DEFAULT,
    };
    builder
        .play(
            0,
            lead_id,
            None,
            Start::on_time(Offset::START),
            Tones::one(tone),
            &[],
        )
        .unwrap();
    builder.finish().unwrap()
}

#[test]
fn live_source_callback_and_device_delivery_perform_zero_heap_operations() {
    use cadence_id::{id, RackId};
    use cadence_music::note::Velocity;
    use cadence_notation::note::MidiNote;
    use cadence_playback::link::{self, Command, Meters};
    use cadence_playback::samples::SampleBank;
    use cadence_testkit::heap_probe::assert_no_heap_operations;

    let lead_id: RackId = id!(RackId(1));
    let (mut near, far) = link::open();
    let (mut source, mut prep, _controllers) = live_pair(48_000.0, far);
    let mut block = Box::new([[0.0_f32; 2]; BLOCK_FRAMES]);
    let mut f32_out = vec![0.0_f32; 512 * 2];
    let mut i16_out = vec![0_i16; 256 * 2];
    let mut mono_out = vec![0.0_f32; 128];
    let stereo = NonZeroUsize::new(2).unwrap();
    let mono = NonZeroUsize::new(1).unwrap();

    // 1. Idle callback before any score arrives: zero heap ops, silent output, advancing frames.
    assert_no_heap_operations(|| {
        fill(&mut source, &mut block, &mut f32_out, stereo);
    });
    assert!(f32_out.iter().all(|&s| s == 0.0));
    let idle = near.telemetry.latest().expect("idle telemetry published");
    assert_eq!(idle.frames, 512);
    assert_eq!(idle.meters, Meters::SILENT);

    // 2. Publish initial score off the RT probe and prepare it on the worker.
    near.scores
        .publish(test_score(false, true), SampleBank::default());
    assert!(prep.step());
    near.commands.send(Command::Play).unwrap();
    near.commands
        .send(Command::KeyDown {
            rack: lead_id,
            note: MidiNote::new(64).unwrap(),
            velocity: Velocity::DEFAULT,
        })
        .unwrap();

    // RT callback: takes up Prepared, drains commands, renders, delivers f32 + i16 + mono,
    // publishes telemetry — all with strictly zero heap allocations or deallocations.
    assert_no_heap_operations(|| {
        fill(&mut source, &mut block, &mut f32_out, stereo);
        fill(&mut source, &mut block, &mut i16_out, stereo);
        fill(&mut source, &mut block, &mut mono_out, mono);
    });
    assert!(
        f32_out.iter().any(|&s| s.abs() > 1e-3),
        "live callback must deliver audible audio"
    );
    assert!(i16_out.iter().any(|&s| s != 0));
    let playing = near
        .telemetry
        .latest()
        .expect("playing telemetry published");
    assert!(playing.transport.playing);
    assert_eq!(playing.frames, 512 + 512 + 256 + 128);
    assert!(!playing.meters.master().is_silent());
    assert!(!playing.meters.rack(lead_id).is_silent());

    // 3. Publish a second edited score (reverb removed, rack muted) + remaining commands:
    //    swapping pushes the old Prepared onto the return ring with ZERO frees on the RT thread.
    near.scores
        .publish(test_score(true, false), SampleBank::default());
    assert!(prep.step());
    near.commands
        .send(Command::KeyUp {
            rack: lead_id,
            note: MidiNote::new(64).unwrap(),
        })
        .unwrap();
    near.commands.send(Command::Seek(2)).unwrap();
    near.commands.send(Command::Silence).unwrap();
    near.commands.send(Command::Stop).unwrap();

    assert_no_heap_operations(|| {
        fill(&mut source, &mut block, &mut f32_out, stereo);
    });
    let after_swap = near
        .telemetry
        .latest()
        .expect("post-swap telemetry published");
    assert!(!after_swap.transport.playing);
    assert_eq!(after_swap.transport.step, 2);
    assert_eq!(after_swap.frames, 512 + 512 + 256 + 128 + 512);

    // Off-thread reclamation drops the returned Prepared bundle safely.
    prep.reclaim();
    near.scores.reclaim();
}

#[test]
fn prep_thread_delivers_scores_reclaims_replaced_and_shuts_down_cleanly() {
    use cadence_id::{id, RackId};
    use cadence_playback::link::{self, Command};
    use cadence_playback::samples::SampleBank;
    use std::time::Instant;

    let lead_id: RackId = id!(RackId(1));
    let (mut near, far) = link::open();
    let (mut source, worker, _controllers) = live_pair(48_000.0, far);
    let prep = PrepThread::spawn(worker).expect("prep thread spawns");

    near.scores
        .publish(test_score(false, true), SampleBank::default());
    near.commands.send(Command::Play).unwrap();

    let mut out = [[0.0_f32; 2]; 256];
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut heard = false;
    while Instant::now() < deadline {
        source.render(&mut out);
        if let Some(tel) = near.telemetry.latest() {
            if !tel.meters.rack(lead_id).is_silent() && !tel.meters.master().is_silent() {
                heard = true;
                break;
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        heard,
        "prep thread must deliver initial score to LiveSource"
    );

    // Publish an updated muted score and confirm it swaps in seamlessly.
    near.scores
        .publish(test_score(true, false), SampleBank::default());
    let mut muted_down = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        source.render(&mut out);
        if let Some(tel) = near.telemetry.latest() {
            if tel.meters.master().is_silent() {
                muted_down = true;
                break;
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        muted_down,
        "prep thread must deliver muted update and let meters settle to silence"
    );

    // Mirror Stream's Drop order: drop audio callback source BEFORE stopping prep thread.
    drop(source);
    let started_drop = Instant::now();
    drop(prep);
    assert!(
        started_drop.elapsed() < Duration::from_millis(500),
        "prep thread must wake and join promptly on drop"
    );
}

#[test]
fn prep_worker_reclaims_returned_bundles_across_more_than_ring_capacity_swaps() {
    use cadence_id::{id, RackId};
    use cadence_playback::link::{self, Command};
    use cadence_playback::samples::SampleBank;

    let lead_id: RackId = id!(RackId(1));
    let (mut near, far) = link::open();
    let (mut source, mut prep, _controllers) = live_pair(48_000.0, far);
    let mut out = [[0.0_f32; 2]; 256];

    near.commands.send(Command::Play).unwrap();

    // Perform 24 consecutive swaps (exceeding Newest's 16-slot return ring) while muted,
    // then unmute on swap 25: without `reclaim()` inside `PrepWorker::step`, the return
    // ring saturates after 16 swaps and swap 25 can never be taken up.
    for _ in 0..24 {
        near.scores
            .publish(test_score(true, false), SampleBank::default());
        assert!(prep.step());
        source.render(&mut out);
    }

    near.scores
        .publish(test_score(false, false), SampleBank::default());
    assert!(prep.step());
    near.commands.send(Command::Seek(0)).unwrap();
    source.render(&mut out);
    let tel = near.telemetry.latest().expect("telemetry after 25th swap");
    assert!(
        !tel.meters.rack(lead_id).is_silent() && !tel.meters.master().is_silent(),
        "25th swap must take effect after return ring is continuously reclaimed"
    );
}
