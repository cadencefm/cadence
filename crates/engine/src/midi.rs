//! Bi-directional MIDI input & feedback output onto Cadence's live actions.
//!
//! Parsing (`MidiMessage`) and hardware feedback encoding (`encode_feedback`) are
//! pure and work without hardware dependencies; OS device access (`midir`) is gated
//! behind the `midi` feature.
use cadence_core::midi_map::{FeedbackProtocol, MidiFeedback, TransportLedKind};
pub use cadence_core::runtime::MidiMessage;

#[cfg(all(feature = "midi", unix))]
mod controller;
#[cfg(all(feature = "midi", unix))]
pub use controller::VirtualController;

#[cfg(any(feature = "midi", test))]
mod ring {
    use super::MidiMessage;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    pub(super) const MIDI_RING_CAP: usize = 512; // power of two

    #[inline]
    fn pack(msg: MidiMessage) -> u64 {
        match msg {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => {
                1 | (u64::from(channel) << 8)
                    | (u64::from(note) << 16)
                    | (u64::from(velocity) << 24)
            }
            MidiMessage::NoteOff { channel, note } => {
                2 | (u64::from(channel) << 8) | (u64::from(note) << 16)
            }
            MidiMessage::ProgramChange { channel, program } => {
                3 | (u64::from(channel) << 8) | (u64::from(program) << 16)
            }
            MidiMessage::Control {
                channel,
                controller,
                value,
            } => {
                4 | (u64::from(channel) << 8)
                    | (u64::from(controller) << 16)
                    | (u64::from(value) << 24)
            }
            MidiMessage::PitchBend { channel, value } => {
                let raw = (value as u16) as u64;
                5 | (u64::from(channel) << 8) | (raw << 16)
            }
            MidiMessage::Mmc { command } => 6 | (u64::from(command) << 8),
        }
    }

    #[inline]
    fn unpack(bits: u64) -> Option<MidiMessage> {
        match bits & 0xFF {
            1 => Some(MidiMessage::NoteOn {
                channel: ((bits >> 8) & 0xFF) as u8,
                note: ((bits >> 16) & 0xFF) as u8,
                velocity: ((bits >> 24) & 0xFF) as u8,
            }),
            2 => Some(MidiMessage::NoteOff {
                channel: ((bits >> 8) & 0xFF) as u8,
                note: ((bits >> 16) & 0xFF) as u8,
            }),
            3 => Some(MidiMessage::ProgramChange {
                channel: ((bits >> 8) & 0xFF) as u8,
                program: ((bits >> 16) & 0xFF) as u8,
            }),
            4 => Some(MidiMessage::Control {
                channel: ((bits >> 8) & 0xFF) as u8,
                controller: ((bits >> 16) & 0xFF) as u8,
                value: ((bits >> 24) & 0xFF) as u8,
            }),
            5 => Some(MidiMessage::PitchBend {
                channel: ((bits >> 8) & 0xFF) as u8,
                value: ((bits >> 16) & 0xFFFF) as u16 as i16,
            }),
            6 => Some(MidiMessage::Mmc {
                command: ((bits >> 8) & 0xFF) as u8,
            }),
            _ => None,
        }
    }

    const CACHE_LINE_BYTES: usize = 128;

    #[repr(align(128))]
    struct CacheLineAlign;

    /// Bounded lock-free SPSC MIDI ring buffer (zero heap allocation
    /// in the real-time OS MIDI callback). Producer (`tail`/`dropped`) and consumer
    /// (`head`) cursors sit on separate 128-byte cache lines to eliminate false sharing.
    #[repr(C)]
    pub(super) struct MidiRing {
        slots: Box<[AtomicU64]>,
        _pad_head: CacheLineAlign,
        head: AtomicUsize,
        _pad_tail: CacheLineAlign,
        tail: AtomicUsize,
        dropped: AtomicU64,
        _pad_end: CacheLineAlign,
    }

    const _: () = {
        assert!(std::mem::align_of::<MidiRing>() >= CACHE_LINE_BYTES);
        assert!(
            std::mem::offset_of!(MidiRing, head) / CACHE_LINE_BYTES
                != std::mem::offset_of!(MidiRing, tail) / CACHE_LINE_BYTES
        );
    };

    impl MidiRing {
        pub(super) fn new() -> Self {
            let slots = (0..MIDI_RING_CAP)
                .map(|_| AtomicU64::new(0))
                .collect::<Vec<_>>()
                .into_boxed_slice();
            Self {
                slots,
                _pad_head: CacheLineAlign,
                head: AtomicUsize::new(0),
                _pad_tail: CacheLineAlign,
                tail: AtomicUsize::new(0),
                dropped: AtomicU64::new(0),
                _pad_end: CacheLineAlign,
            }
        }

        /// Producer-only push from the OS MIDI callback. Never allocates or blocks.
        #[inline]
        pub(super) fn push(&self, msg: MidiMessage) -> bool {
            let tail = self.tail.load(Ordering::Relaxed);
            let head = self.head.load(Ordering::Acquire);
            if tail.wrapping_sub(head) >= MIDI_RING_CAP {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            self.slots[tail & (MIDI_RING_CAP - 1)].store(pack(msg), Ordering::Relaxed);
            self.tail.store(tail.wrapping_add(1), Ordering::Release);
            true
        }

        /// Consumer-only bounded drain on the UI/host thread.
        pub(super) fn drain(&self, max: usize) -> Vec<MidiMessage> {
            let mut head = self.head.load(Ordering::Relaxed);
            let tail = self.tail.load(Ordering::Acquire);
            let available = tail.wrapping_sub(head).min(max);
            let mut out = Vec::with_capacity(available);
            for _ in 0..available {
                let packed = self.slots[head & (MIDI_RING_CAP - 1)].load(Ordering::Relaxed);
                if let Some(msg) = unpack(packed) {
                    out.push(msg);
                }
                head = head.wrapping_add(1);
            }
            self.head.store(head, Ordering::Release);
            out
        }

        pub(super) fn dropped_count(&self) -> u64 {
            self.dropped.load(Ordering::Relaxed)
        }
    }
}

fn sanitize_ascii(text: &str, max_len: usize) -> Vec<u8> {
    text.chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c as u8
            } else {
                match c {
                    '·' | '•' => b'-',
                    '→' => b'>',
                    '–' | '—' => b'-',
                    _ => b' ',
                }
            }
        })
        .take(max_len)
        .collect()
}

/// Pure wire-protocol serializer for semantic `MidiFeedback` messages.
pub fn encode_feedback(protocol: FeedbackProtocol, feedback: &MidiFeedback) -> Vec<Vec<u8>> {
    match protocol {
        FeedbackProtocol::None => Vec::new(),
        FeedbackProtocol::StandardCcNote => match feedback {
            MidiFeedback::CcValue { channel, cc, value } => {
                vec![vec![0xB0 | (channel & 0x0F), cc & 0x7F, value & 0x7F]]
            }
            MidiFeedback::PadRgb { index, r, g, b } => {
                let lit = (*r).max(*g).max(*b);
                let vel = if lit > 64 {
                    127
                } else if lit > 8 {
                    64
                } else {
                    0
                };
                vec![vec![0x99, 36 + (index & 7), vel]]
            }
            MidiFeedback::InitDawMode(_)
            | MidiFeedback::Display { .. }
            | MidiFeedback::TransportLed { .. } => Vec::new(),
        },
        FeedbackProtocol::ArturiaDaw => match feedback {
            MidiFeedback::InitDawMode(on) => vec![vec![
                0xF0,
                0x00,
                0x20,
                0x6B,
                0x7F,
                0x42,
                0x02,
                0x02,
                0x40,
                0x6A,
                if *on { 0x21 } else { 0x20 },
                0xF7,
            ]],
            MidiFeedback::PadRgb { index, r, g, b } => vec![vec![
                0xF0,
                0x00,
                0x20,
                0x6B,
                0x7F,
                0x42,
                0x02,
                0x02,
                0x16,
                0x04 + (index & 7),
                r & 0x7F,
                g & 0x7F,
                b & 0x7F,
                0xF7,
            ]],
            MidiFeedback::TransportLed { kind, active } => {
                let (id, on_rgb, dim_rgb) = match kind {
                    TransportLedKind::Loop => (0x57, (0, 110, 127), (0, 20, 28)),
                    TransportLedKind::Stop => (0x58, (127, 84, 0), (24, 16, 0)),
                    TransportLedKind::Play => (0x59, (0, 127, 42), (0, 26, 10)),
                    TransportLedKind::Record => (0x5A, (127, 10, 10), (28, 4, 4)),
                    TransportLedKind::Tap => (0x5B, (120, 120, 120), (20, 20, 20)),
                };
                let (r, g, b) = if *active { on_rgb } else { dim_rgb };
                vec![vec![
                    0xF0,
                    0x00,
                    0x20,
                    0x6B,
                    0x7F,
                    0x42,
                    0x02,
                    0x02,
                    0x16,
                    id,
                    r & 0x7F,
                    g & 0x7F,
                    b & 0x7F,
                    0xF7,
                ]]
            }
            MidiFeedback::Display {
                line1,
                line2,
                value_bar,
            } => {
                let l1 = sanitize_ascii(line1, 19);
                let l2 = sanitize_ascii(line2, 15);
                let mut msg = vec![0xF0, 0x00, 0x20, 0x6B, 0x7F, 0x42, 0x04, 0x02, 0x60];
                if let Some(val) = value_bar {
                    msg.extend_from_slice(&[0x1F, 0x03, 0x01, val & 0x7F, 0x00, 0x00]);
                } else {
                    msg.extend_from_slice(&[0x1F, 0x02, 0x01, 0x00]);
                }
                msg.push(0x01);
                msg.extend_from_slice(&l1);
                msg.push(0x00);
                msg.push(0x02);
                msg.extend_from_slice(&l2);
                msg.push(0x00);
                msg.push(0xF7);
                vec![msg]
            }
            MidiFeedback::CcValue { channel, cc, value } => {
                vec![vec![0xB0 | (channel & 0x0F), cc & 0x7F, value & 0x7F]]
            }
        },
    }
}

#[cfg(feature = "midi")]
mod device {
    use super::ring::MidiRing;
    use super::{encode_feedback, MidiMessage};
    use anyhow::{anyhow, ensure, Context, Result};
    use cadence_core::midi_map::{FeedbackProtocol, MidiFeedback};
    use std::sync::Arc;

    pub struct MidiInput {
        _connection: midir::MidiInputConnection<()>,
        ring: Arc<MidiRing>,
        pub port: String,
    }

    pub struct MidiOutput {
        connection: midir::MidiOutputConnection,
        last_error: Option<String>,
        pub port: String,
    }

    /// A failed name lookup invalidates the scan. A partial list could make a
    /// still-connected controller appear to have been unplugged.
    fn port_names<M: midir::MidiIO>(device: &M, ports: &[M::Port]) -> Result<Vec<String>> {
        ports
            .iter()
            .map(|port| device.port_name(port).context("Reading MIDI port name"))
            .collect()
    }

    pub fn list_ports() -> Result<Vec<String>> {
        let input = midir::MidiInput::new("cadence").context("Opening MIDI input")?;
        port_names(&input, &input.ports())
    }

    pub fn list_output_ports() -> Result<Vec<String>> {
        let output = midir::MidiOutput::new("cadence").context("Opening MIDI output")?;
        port_names(&output, &output.ports())
    }

    enum PortChoice<'a> {
        FirstContaining(&'a str),
        Exact(&'a str),
    }

    impl PortChoice<'_> {
        fn select<M: midir::MidiIO>(self, device: &M) -> Result<(M::Port, String)> {
            let ports = device.ports();
            let names = port_names(device, &ports)?;
            let mut candidates = ports.into_iter().zip(names);
            match self {
                Self::FirstContaining(filter) => {
                    let wanted = filter.to_ascii_lowercase();
                    candidates
                        .find(|(_, name)| name.to_ascii_lowercase().contains(&wanted))
                        .with_context(|| {
                            format!("No MIDI port matches {filter:?}. See --list-midi")
                        })
                }
                Self::Exact(name) => {
                    let mut matches = candidates.filter(|(_, candidate)| candidate == name);
                    let selected = matches
                        .next()
                        .with_context(|| format!("MIDI port {name:?} unavailable"))?;
                    ensure!(
                        matches.next().is_none(),
                        "Multiple MIDI ports named {name:?}"
                    );
                    Ok(selected)
                }
            }
        }
    }

    /// Connect to the first input port whose name contains `filter` (any port when empty).
    pub fn connect(filter: &str) -> Result<MidiInput> {
        open_input(PortChoice::FirstContaining(filter))
    }

    /// Connect only if a single MIDI input port has the requested display name.
    pub fn connect_exact(name: &str) -> Result<MidiInput> {
        open_input(PortChoice::Exact(name))
    }

    fn open_input(choice: PortChoice<'_>) -> Result<MidiInput> {
        let mut input = midir::MidiInput::new("cadence").context("Opening MIDI input")?;
        // Keep SysEx enabled so universal MMC transport messages arrive cleanly.
        input.ignore(midir::Ignore::Time | midir::Ignore::ActiveSense);
        let (port, name) = choice.select(&input).context("Selecting MIDI input")?;
        let ring = Arc::new(MidiRing::new());
        let cb_ring = Arc::clone(&ring);
        let connection = input
            .connect(
                &port,
                "cadence-in",
                move |_, bytes, _| {
                    if let Some(message) = MidiMessage::parse(bytes) {
                        let _ = cb_ring.push(message);
                    }
                },
                (),
            )
            .map_err(|error| anyhow!("Connecting to MIDI input {name}: {error}"))?;
        Ok(MidiInput {
            _connection: connection,
            ring,
            port: name,
        })
    }

    /// Connect to the first output port whose name contains `filter` (any port when empty).
    pub fn connect_output(filter: &str) -> Result<MidiOutput> {
        open_output(PortChoice::FirstContaining(filter))
    }

    /// Connect only if a single MIDI output port has the requested display name.
    pub fn connect_output_exact(name: &str) -> Result<MidiOutput> {
        open_output(PortChoice::Exact(name))
    }

    fn open_output(choice: PortChoice<'_>) -> Result<MidiOutput> {
        let output = midir::MidiOutput::new("cadence").context("Opening MIDI output")?;
        let (port, name) = choice.select(&output).context("Selecting MIDI output")?;
        let connection = output
            .connect(&port, "cadence-out")
            .map_err(|error| anyhow!("Connecting to MIDI output {name}: {error}"))?;
        Ok(MidiOutput {
            connection,
            last_error: None,
            port: name,
        })
    }

    impl MidiInput {
        pub fn drain(&self) -> Vec<MidiMessage> {
            self.ring.drain(256)
        }

        pub fn dropped_count(&self) -> u64 {
            self.ring.dropped_count()
        }
    }

    impl MidiOutput {
        /// Send feedback packets, surfacing any OS MIDI output failure cleanly.
        pub fn try_send_feedback(
            &mut self,
            protocol: FeedbackProtocol,
            events: &[MidiFeedback],
        ) -> Result<()> {
            for ev in events {
                for packet in encode_feedback(protocol, ev) {
                    if let Err(err) = self.connection.send(&packet) {
                        let msg = format!("MIDI OUT send to {} failed: {err}", self.port);
                        self.last_error = Some(msg.clone());
                        return Err(anyhow!(msg));
                    }
                }
            }
            self.last_error = None;
            Ok(())
        }

        /// Send feedback packets while capturing any failure into [`Self::last_error`].
        pub fn send_feedback(&mut self, protocol: FeedbackProtocol, events: &[MidiFeedback]) {
            let _ = self.try_send_feedback(protocol, events);
        }

        pub fn last_error(&self) -> Option<&str> {
            self.last_error.as_deref()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{port_names, PortChoice};
        use midir::{MidiIO, PortInfoError};

        struct Ports(&'static [Option<&'static str>]);

        impl MidiIO for Ports {
            type Port = usize;
            fn ports(&self) -> Vec<Self::Port> {
                (0..self.port_count()).collect()
            }
            fn port_count(&self) -> usize {
                self.0.len()
            }
            fn port_name(&self, port: &Self::Port) -> Result<String, PortInfoError> {
                self.0[*port]
                    .map(str::to_owned)
                    .ok_or(PortInfoError::InvalidPort)
            }
        }

        #[test]
        fn explicit_ports_require_unique_names_and_complete_scans() {
            use PortChoice::{Exact, FirstContaining};
            let ports = Ports(&[
                Some("Keys MIDI 2"),
                Some("Keys MIDI"),
                Some("Pads"),
                Some("Pads"),
            ]);
            assert_eq!(FirstContaining("keys midi").select(&ports).unwrap().0, 0);
            assert_eq!(FirstContaining("").select(&ports).unwrap().0, 0);
            assert_eq!(Exact("Keys MIDI").select(&ports).unwrap().0, 1);
            assert!(Exact("Keys").select(&ports).is_err());
            assert!(Exact("keys midi").select(&ports).is_err());
            assert!(Exact("Pads").select(&ports).is_err());
            let interrupted = Ports(&[Some("Keys MIDI"), None]);
            assert!(port_names(&interrupted, &interrupted.ports()).is_err());
            assert!(Exact("Keys MIDI").select(&interrupted).is_err());
        }
    }
}

#[cfg(feature = "midi")]
pub use device::{
    connect, connect_exact, connect_output, connect_output_exact, list_output_ports, list_ports,
    MidiInput, MidiOutput,
};

#[cfg(test)]
mod tests {
    use super::ring::{MidiRing, MIDI_RING_CAP};
    use super::*;

    #[test]
    fn channel_voice_pitch_bend_and_mmc_messages_parse_cleanly() {
        assert_eq!(
            MidiMessage::parse(&[0x92, 60, 100]),
            Some(MidiMessage::NoteOn {
                channel: 2,
                note: 60,
                velocity: 100
            })
        );
        assert_eq!(
            MidiMessage::parse(&[0x90, 60, 0]),
            Some(MidiMessage::NoteOff {
                channel: 0,
                note: 60
            })
        );
        assert_eq!(
            MidiMessage::parse(&[0xc9, 4]),
            Some(MidiMessage::ProgramChange {
                channel: 9,
                program: 4
            })
        );
        // Pitch bend center (LSB=0, MSB=64 -> 8192 - 8192 = 0)
        assert_eq!(
            MidiMessage::parse(&[0xe0, 0x00, 0x40]),
            Some(MidiMessage::PitchBend {
                channel: 0,
                value: 0
            })
        );
        // Universal MMC Play SysEx (strict 6-byte F0 7F 7F 06 02 F7)
        assert_eq!(
            MidiMessage::parse(&[0xf0, 0x7f, 0x7f, 0x06, 0x02, 0xf7]),
            Some(MidiMessage::Mmc { command: 0x02 })
        );
        // Reject non-6-byte SysEx payloads (e.g. Locate / trailing data).
        assert_eq!(
            MidiMessage::parse(&[0xf0, 0x7f, 0x7f, 0x06, 0x44, 0x06, 0x01, 0xf7]),
            None
        );
        assert_eq!(MidiMessage::parse(&[0x90, 200, 1]), None);
        assert_eq!(MidiMessage::parse(&[0xf8]), None);
        assert_eq!(MidiMessage::parse(&[]), None);
    }

    #[test]
    fn lock_free_midi_ring_roundtrips_all_variants_and_bounds_overflow() {
        let ring = MidiRing::new();
        let samples = [
            MidiMessage::NoteOn {
                channel: 15,
                note: 127,
                velocity: 127,
            },
            MidiMessage::NoteOff {
                channel: 3,
                note: 42,
            },
            MidiMessage::ProgramChange {
                channel: 9,
                program: 12,
            },
            MidiMessage::Control {
                channel: 1,
                controller: 74,
                value: 99,
            },
            MidiMessage::PitchBend {
                channel: 0,
                value: -8192,
            },
            MidiMessage::PitchBend {
                channel: 4,
                value: 8191,
            },
            MidiMessage::Mmc { command: 0x02 },
        ];
        for msg in samples {
            assert!(ring.push(msg));
        }
        assert_eq!(ring.drain(64), samples);
        assert_eq!(ring.dropped_count(), 0);

        // Overflow drops cleanly with accurate counter and zero panic/alloc.
        for i in 0..(MIDI_RING_CAP + 17) {
            let ok = ring.push(MidiMessage::Control {
                channel: 0,
                controller: 1,
                value: (i & 0x7F) as u8,
            });
            assert_eq!(ok, i < MIDI_RING_CAP);
        }
        assert_eq!(ring.dropped_count(), 17);
        let first_half = ring.drain(256);
        let second_half = ring.drain(512);
        assert_eq!(first_half.len() + second_half.len(), MIDI_RING_CAP);
    }

    #[test]
    fn arturia_daw_and_standard_feedback_encode_valid_frames() {
        let init = encode_feedback(
            FeedbackProtocol::ArturiaDaw,
            &MidiFeedback::InitDawMode(true),
        );
        assert_eq!(
            init[0],
            vec![0xF0, 0x00, 0x20, 0x6B, 0x7F, 0x42, 0x02, 0x02, 0x40, 0x6A, 0x21, 0xF7]
        );
        let pad = encode_feedback(
            FeedbackProtocol::ArturiaDaw,
            &MidiFeedback::PadRgb {
                index: 2,
                r: 127,
                g: 40,
                b: 10,
            },
        );
        assert_eq!(
            pad[0],
            vec![0xF0, 0x00, 0x20, 0x6B, 0x7F, 0x42, 0x02, 0x02, 0x16, 0x06, 127, 40, 10, 0xF7]
        );
        let oled = encode_feedback(
            FeedbackProtocol::ArturiaDaw,
            &MidiFeedback::Display {
                line1: "Cutoff".into(),
                line2: "1.20 kHz".into(),
                value_bar: Some(90),
            },
        );
        assert_eq!(oled[0][0], 0xF0);
        assert_eq!(*oled[0].last().unwrap(), 0xF7);
        assert!(oled[0].windows(6).any(|w| w == b"Cutoff"));

        let std_cc = encode_feedback(
            FeedbackProtocol::StandardCcNote,
            &MidiFeedback::CcValue {
                channel: 1,
                cc: 74,
                value: 100,
            },
        );
        assert_eq!(std_cc[0], vec![0xB1, 74, 100]);
    }
}
