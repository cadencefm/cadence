//! Bi-directional MIDI input & feedback output onto Cadence's live actions.
//!
//! Parsing (`MidiMessage`) and hardware feedback encoding (`encode_feedback`) are
//! pure and work without hardware dependencies; OS device access (`midir`) is gated
//! behind the `midi` feature.
use cadence_core::midi_map::{FeedbackProtocol, MidiFeedback, TransportLedKind};
pub use cadence_core::runtime::{MidiInputEvent, MidiMessage};
use std::num::NonZeroU64;
use std::time::Duration;

#[cfg(feature = "midi")]
mod absence;
#[cfg(all(feature = "midi", unix))]
mod controller;
#[cfg(all(feature = "midi", unix))]
pub use controller::VirtualController;
mod held;
pub use held::HeldKeys;
#[cfg(feature = "midi")]
mod identity;

/// Connecting reads the name of every port, which fails if one closes meanwhile.
#[cfg(all(test, feature = "midi", target_os = "macos"))]
fn take_turns() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Input in the order the driver delivered it, before any musical meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceivedMidi {
    Message {
        at: DriverTime,
        message: MidiMessage,
    },
    /// Messages that never arrived, so they have no time of their own.
    Lost(NonZeroU64),
}

impl ReceivedMidi {
    /// The event alone, for a listener that acts on it as soon as it hears it.
    pub fn without_time(self) -> MidiInputEvent {
        match self {
            Self::Message { message, .. } => MidiInputEvent::Message(message),
            Self::Lost(count) => MidiInputEvent::Lost(count),
        }
    }
}

/// When the driver says a message arrived. Each connection counts from a moment of its
/// own, so this can be measured against another message but not against any other clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverTime {
    micros: u64,
}

impl DriverTime {
    /// The time between two messages, or `None` if this one came before `earlier`.
    /// That can also mean that the input was reconnected and its clock started again.
    pub fn checked_since(self, earlier: Self) -> Option<Duration> {
        self.micros
            .checked_sub(earlier.micros)
            .map(Duration::from_micros)
    }
}

#[cfg(any(feature = "midi", test))]
mod ring {
    use super::{DriverTime, MidiMessage, ReceivedMidi};
    use std::num::NonZeroU64;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;

    pub(super) const MIDI_RING_CAP: usize = 512; // power of two

    /// The length, then the bytes that [`MidiMessage::encode`] wrote.
    #[inline]
    fn pack(message: MidiMessage) -> Option<u64> {
        let mut packed = 0u64.to_ne_bytes();
        let [len, _, bytes @ ..] = &mut packed;
        *len = message.encode(bytes)?.len() as u8;
        Some(u64::from_ne_bytes(packed))
    }

    #[inline]
    fn unpack(packed: u64) -> Option<MidiMessage> {
        let [len, _, bytes @ ..] = packed.to_ne_bytes();
        MidiMessage::parse(bytes.get(..usize::from(len))?)
    }

    const CACHE_LINE_BYTES: usize = 128;

    #[repr(align(128))]
    struct CacheLineAlign;

    #[derive(Default)]
    struct Slot {
        message: AtomicU64,
        at_micros: AtomicU64,
        dropped_before: AtomicU64,
    }

    /// Bounded lock-free SPSC MIDI ring buffer (zero heap allocation
    /// in the real-time OS MIDI callback). Producer (`tail`/`dropped`) and consumer
    /// (`head`) cursors sit on separate 128-byte cache lines to eliminate false sharing.
    #[repr(C)]
    struct MidiRing {
        slots: Box<[Slot]>,
        _pad_head: CacheLineAlign,
        head: AtomicUsize,
        _pad_tail: CacheLineAlign,
        tail: AtomicUsize,
        dropped: AtomicU64,
        unsupported: AtomicU64,
        _pad_end: CacheLineAlign,
    }

    const _: () = {
        assert!(std::mem::align_of::<MidiRing>() >= CACHE_LINE_BYTES);
        assert!(
            std::mem::offset_of!(MidiRing, head) / CACHE_LINE_BYTES
                != std::mem::offset_of!(MidiRing, tail) / CACHE_LINE_BYTES
        );
    };

    pub(super) struct Sender(Arc<MidiRing>);

    pub(super) struct Receiver {
        ring: Arc<MidiRing>,
        reported: u64,
    }

    pub(super) fn channel() -> (Sender, Receiver) {
        let ring = Arc::new(MidiRing {
            slots: (0..MIDI_RING_CAP).map(|_| Slot::default()).collect(),
            _pad_head: CacheLineAlign,
            head: AtomicUsize::new(0),
            _pad_tail: CacheLineAlign,
            tail: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
            unsupported: AtomicU64::new(0),
            _pad_end: CacheLineAlign,
        });
        (Sender(Arc::clone(&ring)), Receiver { ring, reported: 0 })
    }

    impl Sender {
        /// Only the OS callback owns this end. It never allocates or waits. A message that
        /// finds no room, or would not read back as itself, is reported as lost.
        #[inline]
        pub(super) fn push(&mut self, at_micros: u64, msg: MidiMessage) -> bool {
            let ring = &self.0;
            let tail = ring.tail.load(Ordering::Relaxed);
            let head = ring.head.load(Ordering::Acquire);
            let full = tail.wrapping_sub(head) >= MIDI_RING_CAP;
            let Some(packed) = pack(msg).filter(|_| !full) else {
                ring.dropped.fetch_add(1, Ordering::Release);
                return false;
            };
            let slot = &ring.slots[tail & (MIDI_RING_CAP - 1)];
            slot.message.store(packed, Ordering::Relaxed);
            slot.at_micros.store(at_micros, Ordering::Relaxed);
            slot.dropped_before
                .store(ring.dropped.load(Ordering::Relaxed), Ordering::Relaxed);
            ring.tail.store(tail.wrapping_add(1), Ordering::Release);
            true
        }

        /// Counts a message that has no [`MidiMessage`] form.
        #[inline]
        pub(super) fn skip(&mut self) {
            self.0.unsupported.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl Receiver {
        pub(super) fn unsupported(&self) -> u64 {
            self.ring.unsupported.load(Ordering::Relaxed)
        }

        /// Consume the final snapshot after the producer has stopped.
        pub(super) fn finish(mut self) -> Vec<ReceivedMidi> {
            self.drain(MIDI_RING_CAP)
        }

        /// Each slot carries the cumulative loss before that message. This
        /// preserves the recovery point across partial drains and refills.
        pub(super) fn drain(&mut self, max: usize) -> Vec<ReceivedMidi> {
            let ring = &self.ring;
            let mut head = ring.head.load(Ordering::Relaxed);
            // Reading this first ensures that the tail includes every message
            // accepted before a trailing gap, even when the input falls silent.
            let dropped = ring.dropped.load(Ordering::Acquire);
            let tail = ring.tail.load(Ordering::Acquire);
            let available = tail.wrapping_sub(head).min(max);
            let mut events = Vec::with_capacity(available);
            let mut report_gap = |total: u64, events: &mut Vec<ReceivedMidi>| {
                if let Some(count) = NonZeroU64::new(total.saturating_sub(self.reported)) {
                    events.push(ReceivedMidi::Lost(count));
                    self.reported = total;
                }
            };
            for _ in 0..available {
                let slot = &ring.slots[head & (MIDI_RING_CAP - 1)];
                report_gap(slot.dropped_before.load(Ordering::Relaxed), &mut events);
                let at = DriverTime {
                    micros: slot.at_micros.load(Ordering::Relaxed),
                };
                // Every slot accounts for its message, readable or not.
                events.push(match unpack(slot.message.load(Ordering::Relaxed)) {
                    Some(message) => ReceivedMidi::Message { at, message },
                    None => ReceivedMidi::Lost(NonZeroU64::MIN),
                });
                head = head.wrapping_add(1);
            }
            if head == tail {
                report_gap(dropped, &mut events);
            }
            ring.head.store(head, Ordering::Release);
            events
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
    use super::absence::{self, Absence};
    use super::ring;
    use super::{encode_feedback, identity, MidiMessage, ReceivedMidi};
    use anyhow::{anyhow, ensure, Context, Result};
    use cadence_core::midi_map::{FeedbackProtocol, MidiFeedback};
    use cadence_core::runtime::MidiPortScan;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    pub struct MidiInput {
        connection: midir::MidiInputConnection<()>,
        endpoint: midir::MidiInputPort,
        absence: Absence,
        events: ring::Receiver,
        pub port: String,
    }

    pub struct MidiOutput {
        connection: midir::MidiOutputConnection,
        endpoint: midir::MidiOutputPort,
        absence: Absence,
        startup: Option<Startup>,
        /// What the device was last addressed in, so that it can be released in the same terms.
        speaking: FeedbackProtocol,
        last_error: Option<String>,
        pub port: String,
    }

    /// Asks a newly connected device to identify itself until it answers. A controller's ports
    /// appear seconds before it starts to listen, and whatever it is sent before then is lost.
    struct Startup {
        answered: Arc<AtomicBool>,
        _listener: midir::MidiInputConnection<()>,
        ask_at: Instant,
        give_up_at: Instant,
    }

    impl Startup {
        const ASK_EVERY: Duration = Duration::from_millis(250);
        /// Many devices never answer. A MiniLab 3 takes about three seconds.
        const PATIENCE: Duration = Duration::from_secs(10);

        /// Listens to the input that shares the output's name. Without one there is no answer to
        /// wait for.
        fn listen(name: &str) -> Option<Self> {
            let input = midir::MidiInput::new("cadence").ok()?;
            let (port, _) = PortChoice::Exact(name)
                .select(&input, source_attached)
                .ok()?;
            let answered = Arc::new(AtomicBool::new(false));
            let heard = Arc::clone(&answered);
            let listener = input
                .connect(
                    &port,
                    "cadence-startup",
                    move |_, bytes, _| {
                        if identity::is_reply(bytes) {
                            heard.store(true, Ordering::Release);
                        }
                    },
                    (),
                )
                .ok()?;
            let now = Instant::now();
            Some(Self {
                answered,
                _listener: listener,
                ask_at: now,
                give_up_at: now + Self::PATIENCE,
            })
        }
    }

    /// A failed name lookup invalidates the scan. A partial list could make a
    /// still-connected controller appear to have been unplugged.
    fn port_names<M: midir::MidiIO>(device: &M, ports: &[M::Port]) -> Result<Vec<String>> {
        ports
            .iter()
            .map(|port| device.port_name(port).context("Reading MIDI port name"))
            .collect()
    }

    /// The ports whose devices are here. The system can keep listing a device for a while after
    /// it is unplugged.
    fn attached_ports<M: midir::MidiIO>(
        device: &M,
        is_attached: impl Fn(&M::Port) -> bool,
    ) -> Vec<M::Port> {
        let mut ports = device.ports();
        ports.retain(is_attached);
        ports
    }

    /// Leaving an unplugged device out of the names, as well as counting its connection as
    /// lost, keeps the editor from trying to reconnect to it. One that has been away and is back
    /// is listed, and its connection still counts as lost.
    fn scan<M: midir::MidiIO>(
        device: &M,
        active: Option<&(M::Port, Absence)>,
        is_attached: impl Fn(&M::Port) -> bool,
    ) -> Result<MidiPortScan>
    where
        M::Port: PartialEq,
    {
        let ports = attached_ports(device, is_attached);
        let names = port_names(device, &ports)?;
        let connection_lost = active
            .is_some_and(|(endpoint, absence)| absence.noticed() || !ports.contains(endpoint));
        Ok(MidiPortScan {
            names,
            connection_lost,
        })
    }

    /// Opaque backend endpoint handles captured when scheduling a scan.
    /// Enumeration and endpoint comparison run on the probe worker.
    #[derive(Default)]
    pub struct MidiPortWatch {
        input: Option<(midir::MidiInputPort, Absence)>,
        output: Option<(midir::MidiOutputPort, Absence)>,
    }

    impl MidiPortWatch {
        pub fn new(input: Option<&MidiInput>, output: Option<&MidiOutput>) -> Self {
            Self {
                input: input.map(|input| (input.endpoint.clone(), input.absence.clone())),
                output: output.map(|output| (output.endpoint.clone(), output.absence.clone())),
            }
        }
    }

    /// Lists the ports as often as it is asked. macOS holds on to a little memory each time MIDI
    /// is opened, for as long as the editor runs, so keep one of these for repeated scans.
    pub struct MidiPortScanner {
        input: Option<midir::MidiInput>,
        output: Option<midir::MidiOutput>,
    }

    impl MidiPortScanner {
        /// Starts listening for devices that come and go. Open the first one on the thread that
        /// runs the window, because the system reports there. It can then work on any thread.
        pub fn open() -> Self {
            absence::listen();
            Self {
                input: None,
                output: None,
            }
        }

        pub fn inputs(&mut self, watch: &MidiPortWatch) -> Result<MidiPortScan> {
            let device = match &mut self.input {
                Some(device) => device,
                none => {
                    none.insert(midir::MidiInput::new("cadence").context("Opening MIDI input")?)
                }
            };
            scan(device, watch.input.as_ref(), source_attached)
        }

        pub fn outputs(&mut self, watch: &MidiPortWatch) -> Result<MidiPortScan> {
            let device = match &mut self.output {
                Some(device) => device,
                none => {
                    none.insert(midir::MidiOutput::new("cadence").context("Opening MIDI output")?)
                }
            };
            scan(device, watch.output.as_ref(), destination_attached)
        }
    }

    #[cfg(target_os = "macos")]
    fn endpoint<E: std::ops::Deref<Target = coremidi::Endpoint>>(
        mut endpoints: impl Iterator<Item = E>,
        id: &str,
    ) -> Option<E> {
        endpoints.find(|endpoint| {
            endpoint
                .unique_id()
                .is_some_and(|endpoint| endpoint.to_string() == id)
        })
    }

    /// Whether the device behind `endpoint` is still plugged in.
    ///
    /// An unplugged device keeps its name and identity and is only marked offline. It also
    /// stays listed in a process that has no event loop to refresh the list.
    #[cfg(target_os = "macos")]
    fn is_online(endpoint: &coremidi::Endpoint) -> bool {
        let offline = coremidi::Properties::offline();
        !endpoint.get_property(&offline).unwrap_or(false)
    }

    #[cfg(target_os = "macos")]
    fn source_attached(port: &midir::MidiInputPort) -> bool {
        endpoint(coremidi::Sources.into_iter(), &port.id()).is_some_and(|source| is_online(&source))
    }

    #[cfg(target_os = "macos")]
    fn destination_attached(port: &midir::MidiOutputPort) -> bool {
        endpoint(coremidi::Destinations.into_iter(), &port.id())
            .is_some_and(|destination| is_online(&destination))
    }

    #[cfg(target_os = "macos")]
    fn watch_source(port: &midir::MidiInputPort) -> Absence {
        endpoint(coremidi::Sources.into_iter(), &port.id())
            .map(|source| Absence::watch(coremidi::AnyObject::Source(source)))
            .unwrap_or_default()
    }

    #[cfg(target_os = "macos")]
    fn watch_destination(port: &midir::MidiOutputPort) -> Absence {
        endpoint(coremidi::Destinations.into_iter(), &port.id())
            .map(|destination| Absence::watch(coremidi::AnyObject::Destination(destination)))
            .unwrap_or_default()
    }

    /// Only macOS says when a device comes and goes. Elsewhere the list of ports is all there is.
    #[cfg(not(target_os = "macos"))]
    fn watch_source(_: &midir::MidiInputPort) -> Absence {
        Absence::default()
    }

    #[cfg(not(target_os = "macos"))]
    fn watch_destination(_: &midir::MidiOutputPort) -> Absence {
        Absence::default()
    }

    #[cfg(not(target_os = "macos"))]
    fn source_attached(_: &midir::MidiInputPort) -> bool {
        true
    }

    #[cfg(not(target_os = "macos"))]
    fn destination_attached(_: &midir::MidiOutputPort) -> bool {
        true
    }

    /// Whether the system still offers the device behind `port`. Other ports can come
    /// and go without affecting the answer.
    #[cfg(target_os = "macos")]
    fn is_present(port: &midir::MidiInputPort) -> bool {
        source_attached(port)
    }

    #[cfg(not(target_os = "macos"))]
    fn is_present(port: &midir::MidiInputPort) -> bool {
        // A device that cannot be looked up has not been shown to be gone.
        midir::MidiInput::new("cadence").map_or(true, |device| device.ports().contains(port))
    }

    pub fn list_ports() -> Result<Vec<String>> {
        let scan = MidiPortScanner::open().inputs(&MidiPortWatch::default());
        Ok(scan?.names)
    }

    pub fn list_output_ports() -> Result<Vec<String>> {
        let scan = MidiPortScanner::open().outputs(&MidiPortWatch::default());
        Ok(scan?.names)
    }

    enum PortChoice<'a> {
        FirstContaining(&'a str),
        Exact(&'a str),
    }

    impl PortChoice<'_> {
        fn select<M: midir::MidiIO>(
            self,
            device: &M,
            is_attached: impl Fn(&M::Port) -> bool,
        ) -> Result<(M::Port, String)> {
            let ports = attached_ports(device, is_attached);
            let names = port_names(device, &ports)?;
            let available = names.join(", ");
            let mut candidates = ports.into_iter().zip(names);
            match self {
                Self::FirstContaining(filter) => {
                    let wanted = filter.to_ascii_lowercase();
                    candidates
                        .find(|(_, name)| name.to_ascii_lowercase().contains(&wanted))
                        .with_context(|| match available.as_str() {
                            "" => "No MIDI ports are available".into(),
                            _ => format!("No MIDI port matches {filter:?}. Available: {available}"),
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
        let (port, name) = choice
            .select(&input, source_attached)
            .context("Selecting MIDI input")?;
        let absence = watch_source(&port);
        let (mut sender, events) = ring::channel();
        let connection = input
            .connect(
                &port,
                "cadence-in",
                move |at_micros, bytes, _| {
                    if let Some(message) = MidiMessage::parse(bytes) {
                        sender.push(at_micros, message);
                    } else if !identity::is_reply(bytes) {
                        sender.skip();
                    }
                },
                (),
            )
            .map_err(|error| anyhow!("Connecting to MIDI input {name}: {error}"))?;
        Ok(MidiInput {
            connection,
            endpoint: port,
            absence,
            events,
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
        let (port, name) = choice
            .select(&output, destination_attached)
            .context("Selecting MIDI output")?;
        let absence = watch_destination(&port);
        let connection = output
            .connect(&port, "cadence-out")
            .map_err(|error| anyhow!("Connecting to MIDI output {name}: {error}"))?;
        Ok(MidiOutput {
            connection,
            endpoint: port,
            absence,
            startup: Startup::listen(&name),
            speaking: FeedbackProtocol::None,
            last_error: None,
            port: name,
        })
    }

    impl MidiInput {
        /// Whether this input's own device is still attached. It is quick enough to ask
        /// between drains, from any thread and with no event loop running.
        pub fn is_connected(&self) -> bool {
            is_present(&self.endpoint)
        }

        /// Messages so far that Cadence has no use for, such as aftertouch. They are only
        /// counted, and [`Self::drain`] does not mention them.
        pub fn unsupported(&self) -> u64 {
            self.events.unsupported()
        }

        /// Retire a hardware input off the callback thread, then collect the
        /// remaining ordered messages and any unreported loss exactly once.
        pub fn close_and_drain(self) -> Vec<ReceivedMidi> {
            drop(self.connection);
            self.events.finish()
        }

        pub fn drain(&mut self) -> Vec<ReceivedMidi> {
            const MAX_MESSAGES_PER_POLL: usize = 256;
            self.events.drain(MAX_MESSAGES_PER_POLL)
        }
    }

    impl MidiOutput {
        /// Says once that the device has started listening since it was connected. Send it all
        /// its feedback again then, because it may have missed what came before.
        ///
        /// Call this regularly. It does the asking, which stops at the answer or after a while.
        pub fn has_started(&mut self, protocol: FeedbackProtocol) -> bool {
            let now = Instant::now();
            let Some(startup) = &mut self.startup else {
                return false;
            };
            let answered = startup.answered.load(Ordering::Acquire);
            if answered || now >= startup.give_up_at {
                self.startup = None;
                return answered;
            }
            if protocol != FeedbackProtocol::None && now >= startup.ask_at {
                startup.ask_at = now + Startup::ASK_EVERY;
                // A lost port shows up in the next scan, and the next request may arrive.
                let _ = self.connection.send(&identity::REQUEST);
            }
            false
        }

        /// Send feedback packets, surfacing any OS MIDI output failure cleanly. A change of
        /// protocol first gives the device back its own lights and display.
        pub fn try_send_feedback(
            &mut self,
            protocol: FeedbackProtocol,
            events: &[MidiFeedback],
        ) -> Result<()> {
            if self.speaking != protocol {
                let release = encode_feedback(self.speaking, &MidiFeedback::InitDawMode(false));
                self.send_packets(release)?;
                self.speaking = protocol;
            }
            self.send_packets(events.iter().flat_map(|ev| encode_feedback(protocol, ev)))?;
            self.last_error = None;
            Ok(())
        }

        fn send_packets(&mut self, packets: impl IntoIterator<Item = Vec<u8>>) -> Result<()> {
            for packet in packets {
                if let Err(err) = self.connection.send(&packet) {
                    let msg = format!("MIDI OUT send to {} failed: {err}", self.port);
                    self.last_error = Some(msg.clone());
                    return Err(anyhow!(msg));
                }
            }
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
        use super::{port_names, scan, Absence, PortChoice};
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
        fn a_same_name_replacement_is_distinct_from_a_surviving_endpoint() {
            let ports = Ports(&[Some("Keys")]);
            let attached = |_: &usize| true;
            let active = |port: usize| (port, Absence::default());
            let original = scan(&ports, Some(&active(0)), attached).unwrap();
            let replacement = scan(&ports, Some(&active(9)), attached).unwrap();
            assert_eq!(original.names, replacement.names);
            assert!(!original.connection_lost);
            assert!(replacement.connection_lost);
            assert!(!scan(&ports, None, attached).unwrap().connection_lost);
            let interrupted = Ports(&[Some("Keys"), None]);
            assert!(scan(&interrupted, Some(&active(0)), attached).is_err());
        }

        #[test]
        fn explicit_ports_require_unique_names_and_complete_scans() {
            use PortChoice::{Exact, FirstContaining};
            let attached = |_: &usize| true;
            let ports = Ports(&[
                Some("Keys MIDI 2"),
                Some("Keys MIDI"),
                Some("Pads"),
                Some("Pads"),
            ]);
            assert_eq!(
                FirstContaining("keys midi")
                    .select(&ports, attached)
                    .unwrap()
                    .0,
                0
            );
            assert_eq!(FirstContaining("").select(&ports, attached).unwrap().0, 0);
            assert_eq!(Exact("Keys MIDI").select(&ports, attached).unwrap().0, 1);
            assert!(Exact("Keys").select(&ports, attached).is_err());
            assert!(Exact("keys midi").select(&ports, attached).is_err());
            assert!(Exact("Pads").select(&ports, attached).is_err());
            let missing = FirstContaining("organ")
                .select(&ports, attached)
                .unwrap_err();
            assert!(missing.to_string().ends_with("Keys MIDI, Pads, Pads"));
            let empty = FirstContaining("organ")
                .select(&Ports(&[]), attached)
                .unwrap_err();
            assert_eq!(empty.to_string(), "No MIDI ports are available");
            let interrupted = Ports(&[Some("Keys MIDI"), None]);
            assert!(port_names(&interrupted, &interrupted.ports()).is_err());
            assert!(Exact("Keys MIDI").select(&interrupted, attached).is_err());
            // One of the twins has been unplugged and is still listed.
            assert_eq!(
                Exact("Pads").select(&ports, |port| *port != 2).unwrap().0,
                3
            );
        }

        /// These need the operating system's own MIDI service.
        #[cfg(target_os = "macos")]
        mod virtual_ports {
            use crate::midi::{
                connect_exact, connect_output_exact, identity, take_turns, MidiMessage,
                MidiPortScanner, MidiPortWatch, ReceivedMidi, VirtualController,
            };
            use cadence_core::midi_map::FeedbackProtocol;
            use std::sync::atomic::{AtomicUsize, Ordering};
            use std::sync::Arc;
            use std::time::{Duration, Instant};

            /// Other tests and programs share the system's port names.
            fn unique(name: &str) -> String {
                format!("cadence-test {name} {}", std::process::id())
            }

            #[test]
            fn an_input_stays_connected_until_its_own_port_closes() {
                let _turn = take_turns();
                let (keys, pads) = (unique("keys"), unique("pads"));
                let source = VirtualController::open(&keys, |_| {}).unwrap();
                let unrelated = VirtualController::open(&pads, |_| {}).unwrap();
                let input = connect_exact(&keys).unwrap();
                assert!(input.is_connected());
                drop(unrelated);
                assert!(input.is_connected());
                drop(source);
                assert!(!input.is_connected());
            }

            #[test]
            fn a_controller_releases_its_keys_before_its_port_closes() {
                let _turn = take_turns();
                let name = unique("held");
                let mut source = VirtualController::open(&name, |_| {}).unwrap();
                let input = connect_exact(&name).unwrap();
                let press = |note| MidiMessage::NoteOn {
                    channel: 3,
                    note,
                    velocity: 80,
                };
                let release = |note| MidiMessage::NoteOff { channel: 3, note };
                source.send(press(60)).unwrap();
                source.send(press(67)).unwrap();
                source.send(release(60)).unwrap();
                assert!(source.send(press(128)).is_err());
                drop(source);
                // Delivery runs on a thread of the system's own.
                std::thread::sleep(std::time::Duration::from_millis(100));
                let heard: Vec<_> = input
                    .close_and_drain()
                    .into_iter()
                    .map(ReceivedMidi::without_time)
                    .collect();
                let expected = [press(60), press(67), release(60), release(67)];
                assert_eq!(heard, expected.map(Into::into));
            }

            #[test]
            fn aftertouch_is_counted_without_disturbing_the_notes_around_it() {
                let _turn = take_turns();
                let name = unique("pads");
                let client = coremidi::Client::new(&name).unwrap();
                let pads = client.virtual_source(&name).unwrap();
                let input = connect_exact(&name).unwrap();
                for bytes in [
                    &[0x90, 60, 90][..],
                    &[0xd0, 70],
                    &[0xa0, 60, 40],
                    &[0x80, 60, 0],
                    // Saying what it is, because some program asked. Nobody played this.
                    &[
                        0xf0, 0x7e, 0x7f, 0x06, 0x02, 0x7d, 0, 0, 0, 0, 0, 0, 0, 0, 0xf7,
                    ],
                ] {
                    pads.received(&coremidi::PacketBuffer::new(0, bytes))
                        .unwrap();
                }
                // Delivery runs on a thread of the system's own.
                std::thread::sleep(std::time::Duration::from_millis(100));
                assert_eq!(input.unsupported(), 2);
                assert_eq!(input.close_and_drain().len(), 2);
            }

            #[test]
            fn an_unplugged_device_that_keeps_its_name_counts_as_disconnected() {
                let _turn = take_turns();
                let name = unique("usb");
                let mut scanner = MidiPortScanner::open();
                let first = scanner.inputs(&MidiPortWatch::default()).unwrap();
                assert!(!first.names.contains(&name));
                let client = coremidi::Client::new(&name).unwrap();
                let device = client.virtual_source(&name).unwrap();
                let offline = coremidi::Properties::offline();
                for unplugged in [false, true, false] {
                    device.set_property(&offline, false).unwrap();
                    let input = connect_exact(&name).unwrap();
                    device.set_property(&offline, unplugged).unwrap();
                    assert_eq!(input.is_connected(), !unplugged);
                    let watch = MidiPortWatch::new(Some(&input), None);
                    let scan = scanner.inputs(&watch).unwrap();
                    assert_eq!(scan.connection_lost, unplugged);
                    assert_eq!(scan.names.contains(&name), !unplugged);
                    assert_eq!(device.display_name().as_ref(), Some(&name));
                }
            }

            /// Takes as long to start as a controller that has just been plugged in, and
            /// ignores everything until then.
            #[test]
            fn a_controller_is_greeted_again_once_when_it_starts_listening() {
                const ANSWER: [u8; 17] = [
                    0xF0, 0x7E, 0x7F, 0x06, 0x02, 0x00, 0x20, 0x6B, 2, 0, 4, 1, 1, 1, 0, 1, 0xF7,
                ];
                let _turn = take_turns();
                let name = unique("starting");
                let client = coremidi::Client::new(&name).unwrap();
                let source = client.virtual_source(&name).unwrap();
                let requests = Arc::new(AtomicUsize::new(0));
                let asked = Arc::clone(&requests);
                let _destination = client
                    .virtual_destination(&name, move |packets| {
                        let sent = packets
                            .iter()
                            .filter(|p| p.data() == identity::REQUEST)
                            .count();
                        asked.fetch_add(sent, Ordering::Relaxed);
                    })
                    .unwrap();
                let mut output = connect_output_exact(&name).unwrap();
                let mut started_within = |time| {
                    let end = Instant::now() + time;
                    let mut started = 0;
                    while Instant::now() < end {
                        started += usize::from(output.has_started(FeedbackProtocol::ArturiaDaw));
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    started
                };
                let say = |bytes: &[u8]| {
                    source
                        .received(&coremidi::PacketBuffer::new(0, bytes))
                        .unwrap();
                };

                say(&[0x90, 60, 90]);
                assert_eq!(started_within(Duration::from_millis(700)), 0);
                let asked = requests.load(Ordering::Relaxed);
                assert!(asked >= 2, "{asked}");
                say(&ANSWER);
                assert_eq!(started_within(Duration::from_millis(400)), 1);
                let asked = requests.load(Ordering::Relaxed);
                say(&ANSWER);
                assert_eq!(started_within(Duration::from_millis(400)), 0);
                assert_eq!(requests.load(Ordering::Relaxed), asked);
            }

            #[test]
            fn a_controller_gets_its_lights_back_when_its_profile_stops_using_them() {
                use crate::midi::encode_feedback;
                use cadence_core::midi_map::MidiFeedback;
                use FeedbackProtocol::{ArturiaDaw, None, StandardCcNote};
                let _turn = take_turns();
                let name = unique("released");
                let client = coremidi::Client::new(&name).unwrap();
                let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
                let into = Arc::clone(&heard);
                let _destination = client
                    .virtual_destination(&name, move |packets| {
                        let mut heard = into.lock().unwrap();
                        heard.extend(packets.iter().map(|p| p.data().to_vec()));
                    })
                    .unwrap();
                let mut output = connect_output_exact(&name).unwrap();
                let mode = MidiFeedback::InitDawMode;
                let packet = |on| encode_feedback(ArturiaDaw, &mode(on)).remove(0);
                for (protocol, on, expected) in [
                    (None, false, vec![]),
                    (ArturiaDaw, true, vec![packet(true)]),
                    (None, false, vec![packet(false)]),
                    (None, false, vec![]),
                    (ArturiaDaw, true, vec![packet(true)]),
                    (StandardCcNote, true, vec![packet(false)]),
                ] {
                    output.try_send_feedback(protocol, &[mode(on)]).unwrap();
                    // Delivery runs on a thread of the system's own.
                    std::thread::sleep(Duration::from_millis(60));
                    assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), expected);
                }
            }
        }
    }
}

#[cfg(feature = "midi")]
pub use device::{
    connect, connect_exact, connect_output, connect_output_exact, list_output_ports, list_ports,
    MidiInput, MidiOutput, MidiPortScanner, MidiPortWatch,
};

#[cfg(test)]
mod tests {
    use super::ring::{channel, MIDI_RING_CAP};
    use super::*;

    fn received(message: MidiMessage) -> ReceivedMidi {
        ReceivedMidi::Message {
            at: DriverTime { micros: 0 },
            message,
        }
    }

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
        let (mut sender, mut receiver) = channel();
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
        for (at, msg) in (0..).zip(samples) {
            assert!(sender.push(at, msg));
        }
        let expected: Vec<_> = (0..)
            .map(|micros| DriverTime { micros })
            .zip(samples)
            .map(|(at, message)| ReceivedMidi::Message { at, message })
            .collect();
        assert_eq!(receiver.drain(64), expected);

        // Overflow drops cleanly with accurate counter and zero panic/alloc.
        for i in 0..(MIDI_RING_CAP + 17) {
            let ok = sender.push(
                0,
                MidiMessage::Control {
                    channel: 0,
                    controller: 1,
                    value: (i & 0x7F) as u8,
                },
            );
            assert_eq!(ok, i < MIDI_RING_CAP);
        }
        let first_half = receiver.drain(MIDI_RING_CAP / 2);
        let second_half = receiver.drain(MIDI_RING_CAP);
        assert_eq!(first_half.len() + second_half.len(), MIDI_RING_CAP + 1);
        assert!(matches!(second_half.last(), Some(ReceivedMidi::Lost(n)) if n.get()==17));
        assert!(receiver.drain(MIDI_RING_CAP).is_empty());
    }

    #[test]
    fn a_message_that_would_not_read_back_is_reported_as_lost_where_it_fell() {
        let (mut sender, mut receiver) = channel();
        let key = |note| MidiMessage::NoteOff { channel: 0, note };
        assert!(sender.push(0, key(60)));
        assert!(!sender.push(0, key(128)));
        assert!(sender.push(0, key(62)));
        let lost = ReceivedMidi::Lost(NonZeroU64::MIN);
        let expected = [received(key(60)), lost, received(key(62))];
        assert_eq!(receiver.drain(MIDI_RING_CAP), expected);
    }

    #[test]
    fn unsupported_messages_are_counted_and_take_no_room_in_the_ring() {
        let (mut sender, mut receiver) = channel();
        for _ in 0..MIDI_RING_CAP {
            sender.skip();
        }
        let key = MidiMessage::NoteOff {
            channel: 0,
            note: 60,
        };
        assert!(sender.push(0, key));
        assert_eq!(receiver.unsupported(), MIDI_RING_CAP as u64);
        assert_eq!(receiver.drain(MIDI_RING_CAP), [received(key)]);
    }

    #[test]
    fn driver_time_measures_forward_and_refuses_a_clock_that_started_again() {
        let at = |micros| DriverTime { micros };
        let gap = at(812_345_600_500).checked_since(at(812_345_600_000));
        assert_eq!(gap, Some(Duration::from_micros(500)));
        assert_eq!(at(7).checked_since(at(7)), Some(Duration::ZERO));
        assert_eq!(at(2_000).checked_since(at(812_345_600_000)), None);
    }

    #[test]
    fn midi_overflow_recovery_precedes_new_keys_even_when_the_ring_refills() {
        let (mut sender, mut receiver) = channel();
        let first = MidiMessage::NoteOn {
            channel: 1,
            note: 60,
            velocity: 100,
        };
        let release = MidiMessage::NoteOff {
            channel: 1,
            note: 60,
        };
        let second = MidiMessage::NoteOn {
            channel: 1,
            note: 67,
            velocity: 120,
        };
        for _ in 0..MIDI_RING_CAP {
            assert!(sender.push(0, first));
        }
        assert!(!sender.push(0, release));
        assert_eq!(receiver.drain(MIDI_RING_CAP - 1).len(), MIDI_RING_CAP - 1);
        assert!(sender.push(0, second));
        let events = receiver.drain(MIDI_RING_CAP);
        assert!(matches!(events.as_slice(),
            [ReceivedMidi::Message { message: a, .. }, ReceivedMidi::Lost(n),
             ReceivedMidi::Message { message: b, .. }]
            if *a == first && n.get() == 1 && *b == second));
        assert!(receiver.drain(MIDI_RING_CAP).is_empty());
    }

    #[test]
    fn retiring_midi_drains_the_unread_tail_and_both_interior_and_trailing_gaps() {
        let (mut sender, mut receiver) = channel();
        let press = MidiMessage::NoteOn {
            channel: 1,
            note: 60,
            velocity: 92,
        };
        let release = MidiMessage::NoteOff {
            channel: 1,
            note: 60,
        };
        for _ in 0..MIDI_RING_CAP {
            assert!(sender.push(0, press));
        }
        assert!(!sender.push(0, release));
        let half = MIDI_RING_CAP / 2;
        assert_eq!(receiver.drain(half).len(), half);
        for _ in 0..half {
            assert!(sender.push(0, release));
        }
        assert!(!sender.push(0, press));
        assert!(!sender.push(0, release));
        drop(sender);
        let tail = receiver.finish();
        assert_eq!(tail.len(), MIDI_RING_CAP + 2);
        assert_eq!(&tail[..half], &[received(press); MIDI_RING_CAP / 2]);
        assert!(matches!(tail[half], ReceivedMidi::Lost(n) if n.get() == 1));
        assert_eq!(
            &tail[half + 1..=MIDI_RING_CAP],
            &[received(release); MIDI_RING_CAP / 2]
        );
        assert!(matches!(tail.last(), Some(ReceivedMidi::Lost(n)) if n.get() == 2));
    }

    #[test]
    fn concurrent_midi_bursts_account_for_every_accepted_or_lost_message_once() {
        use std::sync::atomic::{AtomicBool, Ordering};
        const ATTEMPTS: usize = 65_536;
        let (mut sender, mut receiver) = channel();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for seq in 0..ATTEMPTS {
                    sender.push(
                        0,
                        MidiMessage::PitchBend {
                            channel: (seq >> 14) as u8,
                            value: (seq & 0x3fff) as i16 - 8192,
                        },
                    );
                }
                done.store(true, Ordering::Release);
            });
            let mut next = 0;
            loop {
                let complete = done.load(Ordering::Acquire);
                let batch = receiver.drain(17);
                if complete && batch.is_empty() {
                    break;
                }
                for event in batch {
                    match event {
                        ReceivedMidi::Lost(n) => next += n.get() as usize,
                        ReceivedMidi::Message {
                            message: MidiMessage::PitchBend { channel, value },
                            ..
                        } => {
                            let seq = (usize::from(channel) << 14) + (value + 8192) as usize;
                            assert_eq!(seq, next);
                            next += 1;
                        }
                        _ => panic!("unexpected message"),
                    }
                }
            }
            assert_eq!(next, ATTEMPTS);
        });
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
