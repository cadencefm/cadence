//! The text form of a controller performance. `cadence-midi-log` writes it from a
//! physical controller and `cadence-midi` plays it through a virtual one.
use anyhow::{bail, ensure, Context, Result};
use cadence_core::store::{expand_tilde, read_bounded};
use cadence_engine::midi::{DriverTime, HeldKeys, MidiMessage, ReceivedMidi};
use std::fmt;
use std::io::{self, Write};
use std::num::NonZeroU64;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, Instant};

/// Room for `play` with the longest path a system accepts.
pub const MAX_LINE: usize = 5_000;
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_WAIT: Duration = Duration::from_secs(60);

/// One thing a performance does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Send {
        /// Position in the performance. Without one, the message goes out immediately.
        at: Option<Duration>,
        message: MidiMessage,
    },
    Wait(Duration),
}

/// One line typed into `cadence-midi`.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Step(Step),
    Play(PathBuf),
    Unplug,
    /// Plug it back in. It takes this long to start.
    Plug(Duration),
    Quit,
}

fn number<T>(token: &str) -> Result<T>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    token
        .parse()
        .with_context(|| format!("{token:?} is not a valid number"))
}

fn channel(token: &str) -> Result<u8> {
    let channel: u8 = number(token)?;
    ensure!((1..=16).contains(&channel), "Expected MIDI channel 1–16");
    Ok(channel - 1)
}

fn delay(token: &str) -> Result<Duration> {
    let delay = Duration::from_millis(number(token)?);
    ensure!(delay <= MAX_WAIT, "Maximum wait is 60,000 ms");
    Ok(delay)
}

fn position(token: &str) -> Result<Duration> {
    let ms: f64 = number(token)?;
    ensure!(
        ms.is_finite() && ms >= 0.0,
        "Expected a time of 0 ms or more"
    );
    Ok(Duration::from_micros((ms * 1e3).round() as u64))
}

fn message(words: &[&str]) -> Result<MidiMessage> {
    let message = match words {
        ["on", ch, note, velocity] => MidiMessage::NoteOn {
            channel: channel(ch)?,
            note: number(note)?,
            velocity: number(velocity)?,
        },
        ["off", ch, note] => MidiMessage::NoteOff {
            channel: channel(ch)?,
            note: number(note)?,
        },
        ["cc", ch, controller, value] => MidiMessage::Control {
            channel: channel(ch)?,
            controller: number(controller)?,
            value: number(value)?,
        },
        ["program", ch, program] => MidiMessage::ProgramChange {
            channel: channel(ch)?,
            program: number(program)?,
        },
        ["bend", ch, value] => MidiMessage::PitchBend {
            channel: channel(ch)?,
            value: number(value)?,
        },
        ["mmc", command] => MidiMessage::Mmc {
            command: number(command)?,
        },
        _ => bail!("Invalid command. See cadence-midi --help"),
    };
    ensure!(
        message.encode(&mut [0; MidiMessage::MAX_BYTES]).is_some(),
        "A value is out of range. See cadence-midi --help"
    );
    Ok(message)
}

/// Reads a path the way a terminal shows it. It may be quoted, start at `~`, or have the
/// escaped spaces of a file dragged into the window.
fn path(text: &str) -> Result<PathBuf> {
    ensure!(!text.is_empty(), "Expected play FILE");
    let quoted = ['"', '\'']
        .into_iter()
        .find_map(|quote| text.strip_prefix(quote)?.strip_suffix(quote));
    if let Some(inside) = quoted {
        return Ok(expand_tilde(inside));
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        plain.extend(if c == '\\' { rest.next() } else { Some(c) });
    }
    Ok(expand_tilde(&plain))
}

impl FromStr for Step {
    type Err = anyhow::Error;

    fn from_str(line: &str) -> Result<Self> {
        let words: Vec<_> = line.split_ascii_whitespace().collect();
        Ok(match words.as_slice() {
            ["wait", ms] => Self::Wait(delay(ms)?),
            ["at", ms, words @ ..] => Self::Send {
                at: Some(position(ms)?),
                message: message(words)?,
            },
            words => Self::Send {
                at: None,
                message: message(words)?,
            },
        })
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (at, message) = match *self {
            Self::Wait(delay) => return write!(f, "wait {}", delay.as_millis()),
            Self::Send { at, message } => (at, message),
        };
        if let Some(at) = at {
            let micros = at.as_micros();
            write!(f, "at {}.{:03} ", micros / 1000, micros % 1000)?;
        }
        match message {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => write!(f, "on {} {note} {velocity}", channel + 1),
            MidiMessage::NoteOff { channel, note } => write!(f, "off {} {note}", channel + 1),
            MidiMessage::Control {
                channel,
                controller,
                value,
            } => write!(f, "cc {} {controller} {value}", channel + 1),
            MidiMessage::ProgramChange { channel, program } => {
                write!(f, "program {} {program}", channel + 1)
            }
            MidiMessage::PitchBend { channel, value } => {
                write!(f, "bend {} {value}", channel + 1)
            }
            MidiMessage::Mmc { command } => write!(f, "mmc {command}"),
        }
    }
}

impl Command {
    /// `None` is a blank line or a comment.
    pub fn read(line: &str) -> Result<Option<Self>> {
        ensure!(line.len() <= MAX_LINE, "Line exceeds {MAX_LINE} bytes");
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return Ok(None);
        }
        let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        Ok(Some(match verb {
            "play" => Self::Play(path(rest.trim_start())?),
            "unplug" if rest.is_empty() => Self::Unplug,
            "plug" => {
                ensure!(!rest.is_empty(), "Expected plug MILLISECONDS");
                Self::Plug(delay(rest.trim())?)
            }
            "quit" if rest.is_empty() => Self::Quit,
            _ => Self::Step(line.parse()?),
        }))
    }
}

/// Keeps timed steps at their distance from the first one, which goes out at once.
/// A time earlier than the one before it starts a new count from there.
#[derive(Debug, Default)]
pub struct Clock {
    first: Option<(Instant, Duration)>,
    last: Duration,
}

impl Clock {
    /// Performs `step` when its time comes. `pause` lets up to the given time pass, and
    /// can break off to leave the step unplayed.
    pub fn perform(
        &mut self,
        step: Step,
        pause: impl FnMut(Duration) -> ControlFlow<()>,
        send: impl FnOnce(MidiMessage) -> Result<()>,
    ) -> Result<ControlFlow<()>> {
        let deadline = match step {
            Step::Wait(delay) => Instant::now() + delay,
            Step::Send { at: Some(at), .. } => self.deadline(at),
            Step::Send { at: None, .. } => Instant::now(),
        };
        if wait_until(deadline, pause).is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Step::Send { message, .. } = step {
            send(message)?;
        }
        Ok(ControlFlow::Continue(()))
    }

    fn deadline(&mut self, at: Duration) -> Instant {
        if at < self.last {
            self.first = None;
        }
        self.last = at;
        let (start, first) = *self.first.get_or_insert_with(|| (Instant::now(), at));
        start + (at - first)
    }
}

fn wait_until(
    deadline: Instant,
    mut pause: impl FnMut(Duration) -> ControlFlow<()>,
) -> ControlFlow<()> {
    // One long sleep can overrun by milliseconds, so approach the deadline in steps.
    const MARGIN: Duration = Duration::from_millis(5);
    const STEP: Duration = Duration::from_micros(200);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return ControlFlow::Continue(());
        }
        pause(if left > MARGIN {
            left - MARGIN
        } else {
            left.min(STEP)
        })?;
    }
}

/// A file of steps that has been read and checked in full before any of it sounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Performance {
    steps: Vec<Step>,
}

impl FromStr for Performance {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let mut steps = Vec::new();
        for (number, line) in (1..).zip(text.lines()) {
            match Command::read(line).with_context(|| format!("Line {number}"))? {
                None => {}
                Some(Command::Step(step)) => steps.push(step),
                Some(Command::Play(_) | Command::Unplug | Command::Plug(_) | Command::Quit) => {
                    bail!("Line {number}: play, unplug, plug and quit belong at the cadence-midi prompt")
                }
            }
        }
        Ok(Self { steps })
    }
}

impl Performance {
    pub fn read(path: &Path) -> Result<Self> {
        String::from_utf8(read_bounded(path, MAX_FILE)?)
            .context("Expected a text file")
            .and_then(|text| text.parse())
            .with_context(|| path.display().to_string())
    }

    /// Sends every step in time until `pause` breaks off, as in [`Clock::perform`]. However
    /// it ends, the keys it pressed are released.
    pub fn play(
        &self,
        mut pause: impl FnMut(Duration) -> ControlFlow<()>,
        mut send: impl FnMut(MidiMessage) -> Result<()>,
    ) -> Result<()> {
        let mut clock = Clock::default();
        let mut held = HeldKeys::default();
        let mut played = Ok(());
        for &step in &self.steps {
            let performed = clock.perform(step, &mut pause, |message| {
                send(message)?;
                held.observe(message);
                Ok(())
            });
            match performed {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => break,
                Err(err) => {
                    played = Err(err);
                    break;
                }
            }
        }
        for release in held.release() {
            played = played.and(send(release));
        }
        played
    }
}

/// Writes a performance as it arrives, timed from its first message.
pub struct Log<W> {
    out: W,
    start: Option<DriverTime>,
    held: HeldKeys,
    recording: Recording,
}

/// What a finished [`Log`] wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recording {
    pub length: Duration,
    pub messages: usize,
    /// Messages the performance is missing.
    pub lost: u64,
}

impl Recording {
    /// Whether nothing was played. Lost messages show that something was.
    pub fn is_empty(&self) -> bool {
        self.messages == 0 && self.lost == 0
    }
}

impl<W: Write> Log<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            start: None,
            held: HeldKeys::default(),
            recording: Recording::default(),
        }
    }

    /// Everything passed here has reached the writer when this returns.
    pub fn record(&mut self, received: Vec<ReceivedMidi>) -> io::Result<()> {
        if received.is_empty() {
            return Ok(());
        }
        for event in received {
            match event {
                ReceivedMidi::Message { at, message } => {
                    let start = *self.start.get_or_insert(at);
                    self.message(at.checked_since(start), message)?;
                }
                ReceivedMidi::Lost(count) => self.gap(count)?,
            }
        }
        self.out.flush()
    }

    /// Ends the performance and closes its writer. A key that is still down lasts until
    /// now, which is `since_last` after the latest message. With no key down, the
    /// performance ends at that message.
    pub fn finish(mut self, since_last: Duration) -> io::Result<Recording> {
        if !self.held.is_empty() {
            self.recording.length += since_last;
            self.release_held()?;
        }
        self.out.flush()?;
        Ok(self.recording)
    }

    /// Positions never go back. A message without one happened at the last known moment.
    fn message(&mut self, at: Option<Duration>, message: MidiMessage) -> io::Result<()> {
        let recording = &mut self.recording;
        recording.length = recording.length.max(at.unwrap_or_default());
        recording.messages += 1;
        self.held.observe(message);
        self.write(message)
    }

    /// The release of any key that is down may be among the missing messages. Cadence lets
    /// go of those keys when it hears the gap, so the performance does the same.
    fn gap(&mut self, count: NonZeroU64) -> io::Result<()> {
        self.recording.lost += count.get();
        writeln!(self.out, "# Messages lost here: {count}")?;
        self.release_held()
    }

    fn release_held(&mut self) -> io::Result<()> {
        for release in self.held.release() {
            self.write(release)?;
        }
        Ok(())
    }

    fn write(&mut self, message: MidiMessage) -> io::Result<()> {
        let at = Some(self.recording.length);
        writeln!(self.out, "{}", Step::Send { at, message })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;
    use std::thread;

    fn sleep(time: Duration) -> ControlFlow<()> {
        thread::sleep(time);
        ControlFlow::Continue(())
    }

    const fn press(note: u8) -> MidiMessage {
        MidiMessage::NoteOn {
            channel: 2,
            note,
            velocity: 100,
        }
    }

    const fn release(note: u8) -> MidiMessage {
        MidiMessage::NoteOff { channel: 2, note }
    }

    fn send(at_ms: u64, message: MidiMessage) -> Step {
        Step::Send {
            at: Some(Duration::from_millis(at_ms)),
            message,
        }
    }

    fn read(line: &str) -> Command {
        Command::read(line).unwrap().unwrap()
    }

    #[test]
    fn commands_use_human_channels_signed_bend_and_performance_time() {
        let step = |at, message| Command::Step(Step::Send { at, message });
        let bend = MidiMessage::PitchBend {
            channel: 15,
            value: -128,
        };
        assert_eq!(read("on 3 36 100"), step(None, press(36)));
        assert_eq!(read(" bend 16 -128 "), step(None, bend));
        let at = Some(Duration::from_micros(1_250_500));
        assert_eq!(read("at 1250.5 on 3 36 100"), step(at, press(36)));
        assert_eq!(read("quit"), Command::Quit);
        for skipped in ["", "  ", "# on 3 36 100"] {
            assert_eq!(Command::read(skipped).unwrap(), None);
        }
        for invalid in [
            "on 0 60 123",
            "on 1 60 0",
            "on 1 128 90",
            "off 17 60",
            "program 2",
            "program 1 200",
            "cc 1 32 -1",
            "cc 1 32 256",
            "bend 1 8192",
            "wait 60001",
            "quit now",
            "play",
            "player one",
            "at",
            "at 10",
            "at -1 off 1 60",
            "at NaN off 1 60",
            "at inf off 1 60",
            "at 10 wait 10",
            "at 10 at 20 off 1 60",
        ] {
            assert!(Command::read(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn a_file_to_play_can_be_plain_quoted_dragged_or_at_home() {
        let play = |line| match read(line) {
            Command::Play(path) => path,
            other => panic!("{other:?}"),
        };
        for line in [
            "play my idea.txt",
            "play   \"my idea.txt\"",
            "play 'my idea.txt'",
            r"play my\ idea.txt",
        ] {
            assert_eq!(play(line), Path::new("my idea.txt"), "{line}");
        }
        assert_eq!(play("play Eve's idea.txt"), Path::new("Eve's idea.txt"));
        assert_eq!(play("play ~/idea.txt"), expand_tilde("~/idea.txt"));
    }

    #[test]
    fn a_file_is_checked_in_full_and_names_the_line_to_correct() {
        let problem = |text: &str| format!("{:#}", text.parse::<Performance>().unwrap_err());
        let silent = "# take one\n\nat 0 on 1 60 96\nat 100 on 1 64 0\n";
        assert!(
            problem(silent).starts_with("Line 4: "),
            "{}",
            problem(silent)
        );
        for unplayable in ["quit", "play other.txt"] {
            assert!(problem(unplayable).starts_with("Line 1: "));
        }

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("idea.txt");
        std::fs::write(&file, "at 0 on 3 60 100\r\nat 5 off 3 60\r\n").unwrap();
        let steps = vec![send(0, press(60)), send(5, release(60))];
        assert_eq!(Performance::read(&file).unwrap(), Performance { steps });
        std::fs::write(&file, [0xff, 0x00]).unwrap();
        let problem = format!("{:#}", Performance::read(&file).unwrap_err());
        assert!(problem.contains("idea.txt"), "{problem}");
    }

    #[test]
    fn the_clock_keeps_distances_and_counts_again_when_time_goes_back() {
        let mut clock = Clock::default();
        let mut started = Instant::now();
        // The second pass is what pasting the same performance again looks like.
        for _ in 0..2 {
            for (at, expected) in [(70, 0), (70, 0), (95, 25), (110, 40)] {
                let step = send(at, press(60));
                assert!(clock
                    .perform(step, sleep, |_| Ok(()))
                    .unwrap()
                    .is_continue());
                let played = started.elapsed();
                assert!(played >= Duration::from_millis(expected), "{played:?}");
                assert!(played < Duration::from_secs(1), "{played:?}");
            }
            started = Instant::now();
        }
    }

    #[test]
    fn a_performance_releases_only_the_keys_it_left_down() {
        let performance: Performance = "on 3 60 100\non 3 64 100\noff 3 60".parse().unwrap();
        let mut sent = Vec::new();
        performance
            .play(sleep, |message| {
                sent.push(message);
                Ok(())
            })
            .unwrap();
        assert_eq!(sent, [press(60), press(64), release(60), release(64)]);

        let mut sent = Vec::new();
        let failed = performance.play(sleep, |message| {
            sent.push(message);
            if message == press(64) {
                return Err(anyhow!("port closed"));
            }
            Ok(())
        });
        assert_eq!(failed.unwrap_err().to_string(), "port closed");
        assert_eq!(sent, [press(60), press(64), release(60)]);
    }

    #[test]
    fn breaking_off_a_performance_releases_its_keys_at_once() {
        let steps = vec![send(0, press(60)), send(3_600_000, press(64))];
        let started = Instant::now();
        let mut sent = Vec::new();
        Performance { steps }
            .play(
                |_| ControlFlow::Break(()),
                |message| {
                    sent.push(message);
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(sent, [press(60), release(60)]);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_logged_performance_reads_back_with_its_timing() {
        let channel = 2;
        let messages = [
            press(60),
            MidiMessage::Control {
                channel,
                controller: 64,
                value: 127,
            },
            MidiMessage::PitchBend {
                channel,
                value: -8192,
            },
            MidiMessage::ProgramChange {
                channel,
                program: 7,
            },
            MidiMessage::Mmc { command: 2 },
            release(60),
        ];
        // Nothing stops a recording that runs for days from being played.
        let time = |index: usize| Duration::from_micros(index as u64 * 40_000_333_333);
        let mut text = Vec::new();
        let mut log = Log::new(&mut text);
        for (index, message) in messages.into_iter().enumerate() {
            log.message(Some(time(index)), message).unwrap();
        }
        let recording = log.finish(Duration::from_secs(3)).unwrap();
        let expected = Recording {
            length: time(messages.len() - 1),
            messages: messages.len(),
            lost: 0,
        };
        assert_eq!(recording, expected);

        let text = String::from_utf8(text).unwrap();
        let steps = (0..)
            .zip(messages)
            .map(|(index, message)| Step::Send {
                at: Some(time(index)),
                message,
            })
            .collect();
        assert_eq!(text.parse::<Performance>().unwrap(), Performance { steps });
    }

    #[test]
    fn keys_held_across_a_gap_are_released_where_it_begins() {
        let mut text = Vec::new();
        let mut log = Log::new(&mut text);
        let ms = |at| Some(Duration::from_millis(at));
        log.message(ms(0), press(60)).unwrap();
        log.message(ms(10), press(64)).unwrap();
        log.message(ms(20), release(60)).unwrap();
        log.gap(NonZeroU64::new(3).unwrap()).unwrap();
        log.message(ms(50), press(67)).unwrap();
        let recording = log.finish(Duration::from_millis(5)).unwrap();
        let expected = Recording {
            length: Duration::from_millis(55),
            messages: 4,
            lost: 3,
        };
        assert_eq!(recording, expected);

        let text = String::from_utf8(text).unwrap();
        assert_eq!(text.lines().nth(3), Some("# Messages lost here: 3"));
        let steps = vec![
            send(0, press(60)),
            send(10, press(64)),
            send(20, release(60)),
            send(20, release(64)),
            send(50, press(67)),
            send(55, release(67)),
        ];
        assert_eq!(text.parse::<Performance>().unwrap(), Performance { steps });
    }

    #[test]
    fn a_closing_chord_lasts_until_the_end_and_silence_after_it_adds_nothing() {
        let chord = vec![
            send(0, press(60)),
            send(5, press(64)),
            send(10, press(67)),
            send(20, release(64)),
        ];
        let releases = |at| [send(at, release(60)), send(at, release(67))];
        let held = [chord.clone(), releases(3_020).to_vec()].concat();
        let let_go = [chord.clone(), releases(30).to_vec()].concat();
        for (played, saved) in [(&chord, &held), (&let_go, &let_go)] {
            let mut text = Vec::new();
            let mut log = Log::new(&mut text);
            for &step in played {
                let Step::Send { at, message } = step else {
                    panic!("{step:?}");
                };
                log.message(at, message).unwrap();
            }
            let recording = log.finish(Duration::from_secs(3)).unwrap();
            assert_eq!(recording.messages, played.len());

            let text = String::from_utf8(text).unwrap();
            let steps = text.parse::<Performance>().unwrap().steps;
            assert_eq!(&steps, saved);
            let Some(&Step::Send { at, .. }) = steps.last() else {
                panic!("{steps:?}");
            };
            assert_eq!(at, Some(recording.length));
        }
    }

    #[test]
    fn a_recording_is_empty_only_when_nothing_was_played_or_lost() {
        let silent = Log::new(Vec::new());
        assert!(silent.finish(Duration::from_secs(3)).unwrap().is_empty());

        let mut played = Log::new(Vec::new());
        played.message(None, release(60)).unwrap();
        assert!(!played.finish(Duration::ZERO).unwrap().is_empty());

        let mut lost = Log::new(Vec::new());
        lost.gap(NonZeroU64::MIN).unwrap();
        assert!(!lost.finish(Duration::ZERO).unwrap().is_empty());
    }

    #[test]
    fn logged_time_never_runs_backwards() {
        let mut text = Vec::new();
        let mut log = Log::new(&mut text);
        for at in [Some(0), Some(20), Some(10), None, Some(30)] {
            log.message(at.map(Duration::from_millis), press(60))
                .unwrap();
        }
        let steps = [0, 20, 20, 20, 30].map(|at| send(at, press(60))).to_vec();
        let text = String::from_utf8(text).unwrap();
        assert_eq!(text.parse::<Performance>().unwrap(), Performance { steps });
    }
}
