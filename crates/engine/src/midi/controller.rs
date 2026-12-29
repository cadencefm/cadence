//! Paired virtual MIDI endpoints for driving a workstation through its OS ports.
use super::{identity, HeldKeys, MidiMessage};
use anyhow::{anyhow, ensure, Context, Result};
use midir::os::unix::{VirtualInput, VirtualOutput};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Uses the manufacturer number set aside for experiments.
const IDENTITY: [u8; 15] = [
    0xF0, 0x7E, 0x7F, 0x06, 0x02, 0x7D, 0, 0, 0, 0, 0, 0, 0, 0, 0xF7,
];

type Source = Arc<Mutex<midir::MidiOutputConnection>>;
type Feedback = Box<dyn FnMut(&[u8]) + Send>;

/// A virtual MIDI source for notes and controls, and a destination for feedback.
/// The two ports exist only while this controller is alive.
pub struct VirtualController {
    name: String,
    unit: Arc<Unit>,
    /// Gone while unplugged, on a system that takes an unplugged device's ports away.
    ports: Option<Ports>,
    held: HeldKeys,
}

/// The controller itself, apart from its ports. Each part has a lock of its own, so playing never
/// waits for feedback.
struct Unit {
    feedback: Mutex<Feedback>,
    /// When it starts to listen and play. `None` while it is unplugged.
    ready_at: Mutex<Option<Instant>>,
}

impl Unit {
    fn is_ready(&self) -> bool {
        lock(&self.ready_at).is_some_and(|ready| ready <= Instant::now())
    }
}

struct Ports {
    source: Source,
    _destination: midir::MidiInputConnection<()>,
    #[cfg(target_os = "macos")]
    endpoints: (coremidi::Source, coremidi::Destination),
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl VirtualController {
    /// Feedback runs on the MIDI callback thread and must never wait, because closing the ports
    /// waits for it. Try to put the packet in a bounded queue there, and perform any decoding or
    /// I/O on a separate thread.
    pub fn open(name: &str, feedback: impl FnMut(&[u8]) + Send + 'static) -> Result<Self> {
        ensure!(
            !name.trim().is_empty() && !name.chars().any(char::is_control),
            "Choose a printable, nonempty MIDI port name"
        );
        let unit = Arc::new(Unit {
            feedback: Mutex::new(Box::new(feedback)),
            ready_at: Mutex::new(Some(Instant::now())),
        });
        Ok(Self {
            ports: Some(Ports::open(name, &unit)?),
            name: name.to_owned(),
            unit,
            held: HeldKeys::default(),
        })
    }

    /// Nothing gets through while the controller is unplugged or starting up.
    pub fn send(&mut self, message: MidiMessage) -> Result<()> {
        let mut buffer = [0; MidiMessage::MAX_BYTES];
        let packet = message
            .encode(&mut buffer)
            .with_context(|| format!("Invalid MIDI message {message:?}"))?;
        if let Some(ports) = self.ports.as_ref().filter(|_| self.unit.is_ready()) {
            lock(&ports.source)
                .send(packet)
                .context("Sending virtual MIDI")?;
            self.held.observe(message);
        }
        Ok(())
    }

    /// Pull the cable out. The keys that are down are never released.
    pub fn unplug(&mut self) -> Result<()> {
        ensure!(
            lock(&self.unit.ready_at).take().is_some(),
            "{} is already unplugged",
            self.name
        );
        self.held = HeldKeys::default();
        // macOS keeps the ports of an unplugged device and marks them offline.
        #[cfg(target_os = "macos")]
        self.set_offline(true)?;
        #[cfg(not(target_os = "macos"))]
        {
            self.ports = None;
        }
        Ok(())
    }

    /// Plug the cable back in. A controller takes a while to start, and until then it
    /// ignores everything it is sent.
    pub fn plug(&mut self, starting: Duration) -> Result<()> {
        ensure!(
            lock(&self.unit.ready_at).is_none(),
            "{} is already plugged in",
            self.name
        );
        #[cfg(target_os = "macos")]
        self.set_offline(false)?;
        #[cfg(not(target_os = "macos"))]
        {
            self.ports = Some(Ports::open(&self.name, &self.unit)?);
        }
        *lock(&self.unit.ready_at) = Some(Instant::now() + starting);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn set_offline(&self, offline: bool) -> Result<()> {
        let Some(Ports { endpoints, .. }) = &self.ports else {
            return Ok(());
        };
        let property = coremidi::Properties::offline();
        endpoints
            .0
            .set_property(&property, offline)
            .and_then(|()| endpoints.1.set_property(&property, offline))
            .map_err(|status| anyhow!("Changing {}: error {status}", self.name))
    }
}

impl Drop for VirtualController {
    fn drop(&mut self) {
        for release in self.held.release() {
            let _ = self.send(release);
        }
    }
}

impl Ports {
    fn open(name: &str, unit: &Arc<Unit>) -> Result<Self> {
        let source = midir::MidiOutput::new(name).context("Opening virtual MIDI source")?;
        let create = || {
            source
                .create_virtual(name)
                .map_err(|error| anyhow!("Creating MIDI source {name}: {error}"))
        };
        #[cfg(target_os = "macos")]
        let (source, source_endpoint) =
            with_endpoint(name, || coremidi::Sources.into_iter(), create)?;
        #[cfg(not(target_os = "macos"))]
        let source = create()?;
        let source = Arc::new(Mutex::new(source));

        let mut input = midir::MidiInput::new(name).context("Opening virtual MIDI destination")?;
        input.ignore(midir::Ignore::Time | midir::Ignore::ActiveSense);
        let (unit, answers) = (Arc::clone(unit), Arc::clone(&source));
        let create = || {
            input
                .create_virtual(name, move |_, packet, _| hear(packet, &unit, &answers), ())
                .map_err(|error| anyhow!("Creating MIDI destination {name}: {error}"))
        };
        #[cfg(target_os = "macos")]
        let (destination, destination_endpoint) =
            with_endpoint(name, || coremidi::Destinations.into_iter(), create)?;
        #[cfg(not(target_os = "macos"))]
        let destination = create()?;
        Ok(Self {
            source,
            _destination: destination,
            #[cfg(target_os = "macos")]
            endpoints: (source_endpoint, destination_endpoint),
        })
    }
}

fn hear(packet: &[u8], unit: &Unit, source: &Source) {
    if unit.is_ready() {
        lock(&unit.feedback)(packet);
        if packet == identity::REQUEST {
            let _ = lock(source).send(&IDENTITY);
        }
    }
}

/// What `create` returns and the endpoint it adds, which `midir` keeps to itself. Another program
/// can add one of the same name meanwhile, and nothing tells the two apart.
#[cfg(target_os = "macos")]
fn with_endpoint<T, E, I>(
    name: &str,
    endpoints: impl Fn() -> I,
    create: impl FnOnce() -> Result<T>,
) -> Result<(T, E)>
where
    E: std::ops::Deref<Target = coremidi::Endpoint>,
    I: Iterator<Item = E>,
{
    let named = || endpoints().filter(|endpoint| endpoint.display_name().as_deref() == Some(name));
    let before: Vec<_> = named().map(|endpoint| endpoint.unique_id()).collect();
    let created = create()?;
    let mut added = named().filter(|endpoint| !before.contains(&endpoint.unique_id()));
    let endpoint = added
        .next()
        .with_context(|| format!("The system does not list {name}"))?;
    ensure!(
        added.next().is_none(),
        "Another program has just opened {name}. Try again"
    );
    Ok((created, endpoint))
}
