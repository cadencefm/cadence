use anyhow::{bail, ensure, Context, Result};
use cadence::host::{
    self,
    ctl::{parse_listen_bars, resolve_ctl_socket, send_ctl_request},
    protocol::{
        HostRequest, ListenRequest, PointerAction, PointerButton, PointerRequest,
        ScreenshotRequest, DEFAULT_LISTEN_SAMPLE_RATE,
    },
};
use cadence_app::{Action, App, KeySequence, KeyStep};
use cadence_core::wav::{WavDepth, WavFormat};
use cadence_core::{material::Project, sampler::SampleLibrary, store::Destination};
use cadence_engine::audio;
use clap::{ArgGroup, Parser, Subcommand, ValueEnum};
use std::{
    io::{self, BufReader},
    path::{Path, PathBuf},
};

/// Maximum JSONL `--script` file size (16 MiB) to bound memory before replay.
const MAX_SCRIPT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Parser, Debug)]
#[command(
    name = "cadence",
    version,
    about = "A GPU-accelerated, bimanual modeless musical instrument",
    long_about = "A modeless musical workspace with independent nodes, retained transforms, arrangement lanes, sections, and a native mixer. Literal and composed material share the same editor and action interface. Run with no arguments for the demo, or --empty to build from scratch. Press ? for the guide."
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,

    /// Open a retained-material project (or supported external song); otherwise start with Material Sketch.
    #[arg(short, long, conflicts_with_all = ["import", "empty", "render_kit", "list_midi"])]
    project: Option<PathBuf>,
    /// Import a supported external song file directly into Cadence.
    #[arg(long = "import", conflicts_with_all = ["project", "empty", "render_kit", "list_midi"])]
    import: Option<PathBuf>,
    /// Start a genuinely empty authoring workspace.
    #[arg(long, conflicts_with_all = ["project", "import", "render_kit", "list_midi"])]
    empty: bool,
    /// Additional sample root directory for Sampler lookup (repeatable).
    #[arg(long = "sample-dir")]
    sample_dir: Vec<PathBuf>,
    /// Additional external preset root directory for RackPreset & filter_grooves lookup (repeatable).
    #[arg(long = "preset-dir")]
    preset_dir: Vec<PathBuf>,
    /// Browse only explicit --sample-dir roots; project-relative loading still works.
    #[arg(long)]
    sample_roots_only: bool,
    /// Export each Audio channel of SOURCE_PROJECT into baked WAVs/kit preset, live synth kit preset, and/or individual voice presets and exit.
    #[arg(
        long = "render-kit",
        conflicts_with_all = ["project", "import", "empty", "render", "stems", "stdio", "script", "key_script", "output", "check", "recover", "ctl", "list_midi", "bars", "take", "midi_in", "midi_out"]
    )]
    render_kit: Option<PathBuf>,
    /// Output directory for baked kit WAV samples (with --render-kit; pair with --out-preset).
    #[arg(long = "out-samples", requires = "render_kit")]
    out_samples: Option<PathBuf>,
    /// Output path for generated baked sample-kit RackPreset JSON (with --render-kit; pair with --out-samples).
    #[arg(long = "out-preset", requires = "render_kit")]
    out_preset: Option<PathBuf>,
    /// Output path for generated live multi-zone modular synth kit RackPreset JSON (with --render-kit).
    #[arg(long = "out-synth-preset", requires = "render_kit")]
    out_synth_preset: Option<PathBuf>,
    /// Output directory for individual 1-zone modular synth drum voice presets (with --render-kit).
    #[arg(long = "out-voices-dir", requires = "render_kit")]
    out_voices_dir: Option<PathBuf>,
    /// Optional display kit name override (with --render-kit; defaults to source project title).
    #[arg(long = "kit-name", requires = "render_kit")]
    kit_name: Option<String>,
    /// Run the synth and transport without opening an audio device.
    #[arg(long, conflicts_with = "list_midi")]
    silent: bool,
    /// Preferred live audio output device name (substring match; overrides config for this session).
    #[arg(
        long = "audio-device",
        value_name = "NAME",
        conflicts_with_all = ["silent", "render_kit", "list_midi", "render", "stems", "check", "script", "key_script"]
    )]
    audio_device: Option<String>,
    /// Preferred live audio callback buffer size in frames (32..=8192; overrides config for this session).
    #[arg(
        long = "buffer-size",
        value_name = "FRAMES",
        conflicts_with_all = ["silent", "render_kit", "list_midi", "render", "stems", "check", "script", "key_script"]
    )]
    buffer_size: Option<u32>,
    /// Export the current project to a WAV file and exit (no window/device needed).
    #[arg(long, conflicts_with_all = ["stdio", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"])]
    render: Option<PathBuf>,
    /// Export Master + isolated per-channel stereo WAV stems into DIR and exit.
    #[arg(long, conflicts_with_all = ["stdio", "render_kit", "list_midi", "ctl", "take", "midi_in", "midi_out"])]
    stems: Option<PathBuf>,
    /// Save channel overload and PCM/tail measurements for the offline render.
    #[arg(long, requires = "render")]
    render_report: Option<PathBuf>,
    /// Number of bars for offline rendering (defaults to project bar count; requires --render or --stems).
    #[arg(long, conflicts_with_all = ["stdio", "render_kit", "list_midi", "ctl"])]
    bars: Option<u32>,
    /// Render a recorded live take instead of the arrangement (with --render).
    #[arg(long, requires = "render", conflicts_with = "stems")]
    take: Option<PathBuf>,
    /// Bars of release after a take's last step.
    #[arg(long, default_value_t = 2, requires = "take")]
    take_tail_bars: u32,
    /// Output sample rate for offline rendering.
    #[arg(long, default_value_t = 48_000)]
    sample_rate: u32,
    /// Bits kept for each sample by --render and --stems. 16 and 24 clip peaks above full scale.
    #[arg(long, value_enum, default_value_t, conflicts_with_all = ["stdio", "render_kit", "list_midi", "ctl"])]
    bit_depth: BitDepth,
    /// Leave out the faint noise that keeps fades smooth in a 16-bit file.
    #[arg(long, conflicts_with_all = ["stdio", "render_kit", "list_midi", "ctl"])]
    no_dither: bool,
    /// Apply JSONL musical operations before rendering/saving; no window is opened.
    #[arg(long, conflicts_with_all = ["stdio", "key_script", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"])]
    script: Option<PathBuf>,
    /// Replay JSONL key-sequence steps through the real controller, then exit.
    #[arg(long, conflicts_with_all = ["stdio", "script", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"])]
    key_script: Option<PathBuf>,
    /// Run the live engine controlled by JSONL on stdin/stdout, without opening a window.
    #[arg(
        long,
        conflicts_with_all = ["render", "stems", "render_kit", "check", "output", "script", "key_script", "ctl", "list_midi", "bars", "take", "midi_in", "midi_out"]
    )]
    stdio: bool,
    /// Save the resulting score after a batch script, validation, render, or external song import.
    #[arg(long, conflicts_with_all = ["stdio", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"])]
    output: Option<PathBuf>,
    /// Validate score and sample readiness; print a summary and fail if required audio is unavailable.
    #[arg(long, conflicts_with_all = ["stdio", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"])]
    check: bool,
    /// Restore unsaved changes from the newest readable crash-recovery snapshot (never overwrites the saved song).
    #[arg(long, conflicts_with_all = ["render_kit", "list_midi"])]
    recover: bool,
    /// Override the per-project session directory (locks, recovery autosave, auto-recorded takes, default ctl.sock).
    #[arg(long)]
    session_dir: Option<PathBuf>,
    /// Enable the live Unix control socket for `cadence ctl` (defaults to `<session_dir>/ctl.sock`).
    #[arg(
        long,
        value_name = "SOCK",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with_all = ["stdio", "script", "key_script", "render", "stems", "check", "output", "render_kit", "list_midi", "bars", "take"]
    )]
    ctl: Option<String>,
    /// Play from a MIDI input port whose name contains PORT (any port if omitted).
    #[arg(long, num_args = 0..=1, default_missing_value = "", conflicts_with_all = ["stdio", "script", "key_script", "render", "stems", "check", "output", "render_kit", "list_midi"])]
    midi_in: Option<String>,
    /// Send LED/OLED feedback to a MIDI output port whose name contains PORT (any port if omitted).
    #[arg(long, num_args = 0..=1, default_missing_value = "", conflicts_with_all = ["stdio", "script", "key_script", "render", "stems", "check", "output", "render_kit", "list_midi"])]
    midi_out: Option<String>,
    /// List MIDI input and output ports and exit.
    #[arg(long, conflicts_with_all = ["project", "import", "empty", "render_kit", "render", "stems", "stdio", "script", "key_script", "output", "check", "recover", "ctl", "bars", "take", "midi_in", "midi_out", "silent"])]
    list_midi: bool,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Query or control a running Cadence GUI instance via its live `--ctl` Unix socket.
    Ctl(CtlArgs),
    /// Run a stdio Model Context Protocol (MCP) JSON-RPC 2.0 server bridging onto a live `--ctl` socket.
    Mcp(McpArgs),
}

#[derive(Parser, Debug)]
struct McpArgs {
    /// Path to the running Cadence Unix control socket (auto-discovers CADENCE_CTL_SOCK or <session_dir>/ctl.sock per call if omitted).
    #[arg(long, conflicts_with = "session_dir")]
    sock: Option<PathBuf>,
    /// Resolve `<SESSION_DIR>/ctl.sock` explicitly.
    #[arg(long = "session-dir", conflicts_with = "sock")]
    session_dir: Option<PathBuf>,
}

#[derive(Parser, Debug)]
struct CtlArgs {
    /// Path to the running Cadence Unix control socket (auto-discovers CADENCE_CTL_SOCK or <session_dir>/ctl.sock if omitted).
    #[arg(long, conflicts_with = "session_dir")]
    sock: Option<PathBuf>,
    /// Resolve `<SESSION_DIR>/ctl.sock` explicitly.
    #[arg(long = "session-dir", conflicts_with = "sock")]
    session_dir: Option<PathBuf>,
    #[command(subcommand)]
    op: CtlCommand,
}

impl Args {
    /// What `--render` and `--stems` write to `destination`.
    fn wav_output<'a>(&self, destination: &'a Destination) -> audio::WavOutput<'a> {
        audio::WavOutput {
            destination,
            format: WavFormat::new(self.bit_depth.into(), !self.no_dither),
            sample_rate: self.sample_rate,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum BitDepth {
    #[value(name = "16")]
    Pcm16,
    #[default]
    #[value(name = "24")]
    Pcm24,
    /// 32-bit float
    #[value(name = "32", alias = "float")]
    Float32,
}

impl From<BitDepth> for WavDepth {
    fn from(depth: BitDepth) -> Self {
        match depth {
            BitDepth::Pcm16 => Self::Pcm16,
            BitDepth::Pcm24 => Self::Pcm24,
            BitDepth::Float32 => Self::Float32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
enum CliPointerAction {
    Move,
    Click,
    #[value(alias = "double-click")]
    DoubleClick,
    #[value(alias = "right-click")]
    RightClick,
    Drag,
    Wheel,
    Pinch,
}

impl From<CliPointerAction> for PointerAction {
    fn from(action: CliPointerAction) -> Self {
        match action {
            CliPointerAction::Move => Self::Move,
            CliPointerAction::Click => Self::Click,
            CliPointerAction::DoubleClick => Self::DoubleClick,
            CliPointerAction::RightClick => Self::RightClick,
            CliPointerAction::Drag => Self::Drag,
            CliPointerAction::Wheel => Self::Wheel,
            CliPointerAction::Pinch => Self::Pinch,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "snake_case")]
enum CliPointerButton {
    #[default]
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl From<CliPointerButton> for PointerButton {
    fn from(button: CliPointerButton) -> Self {
        match button {
            CliPointerButton::Left => Self::Left,
            CliPointerButton::Right => Self::Right,
            CliPointerButton::Middle => Self::Middle,
            CliPointerButton::Back => Self::Back,
            CliPointerButton::Forward => Self::Forward,
        }
    }
}

#[derive(Subcommand, Debug)]
enum CtlCommand {
    /// Fetch the live session state (omit full project JSON with `--compact`).
    State {
        #[arg(long)]
        compact: bool,
    },
    /// Fetch live mixer channel peaks/headroom/clip flags and Compressor/Limiter GR meters.
    Meters,
    /// Execute a typed JSON `Action` on the live GUI session.
    Action {
        /// JSON object representing a typed `cadence_app::Action` (e.g. `'{"op":"play","playing":true}'`).
        json: String,
        /// Fail with a revision conflict if the live GUI revision does not match.
        #[arg(long = "expected-revision")]
        expected_revision: Option<u64>,
        /// Return compact telemetry instead of the full project JSON dump.
        #[arg(long)]
        compact: bool,
    },
    /// Send discrete key strokes, chords, or literal text to the live GUI session.
    Keys {
        /// Discrete key strokes or `+`-separated chords (e.g. `g a Enter Alt+1`; use `-- -` for `-`).
        strokes: Vec<String>,
        /// Literal text typed verbatim before any trailing strokes (e.g. `--text "Shared Ground" Enter`).
        #[arg(long)]
        text: Option<String>,
        /// Fail with a revision conflict if the live GUI revision does not match.
        #[arg(long = "expected-revision")]
        expected_revision: Option<u64>,
        /// Return the full project JSON dump instead of compact UI state.
        #[arg(long)]
        full: bool,
    },
    /// Dispatch a synthetic mouse or trackpad pointer gesture against the live GUI session.
    Pointer {
        /// Gesture kind (`move`, `click`, `double_click`, `right_click`, `drag`, `wheel`, `pinch`).
        #[arg(value_enum)]
        action: CliPointerAction,
        /// Logical X coordinate (or drag start X).
        #[arg(allow_hyphen_values = true)]
        x: f32,
        /// Logical Y coordinate (or drag start Y).
        #[arg(allow_hyphen_values = true)]
        y: f32,
        /// Drag destination logical X coordinate (required for `drag`).
        #[arg(long = "to-x", allow_hyphen_values = true)]
        to_x: Option<f32>,
        /// Drag destination logical Y coordinate (required for `drag`).
        #[arg(long = "to-y", allow_hyphen_values = true)]
        to_y: Option<f32>,
        /// Mouse button (`left`, `right`, `middle`, `back`, `forward`).
        #[arg(long, value_enum, default_value_t = CliPointerButton::Left)]
        button: CliPointerButton,
        /// Horizontal scroll delta in wheel lines (for `wheel`).
        #[arg(
            long = "dx",
            alias = "delta-x",
            default_value_t = 0.0,
            allow_hyphen_values = true
        )]
        dx: f32,
        /// Vertical scroll delta in wheel lines (for `wheel`).
        #[arg(
            long = "dy",
            alias = "delta-y",
            default_value_t = 0.0,
            allow_hyphen_values = true
        )]
        dy: f32,
        /// Pinch zoom delta (for `pinch`; zoom factor = 1 + delta).
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        delta: f32,
        /// Optional drag interpolation step count (`1..=64`).
        #[arg(long)]
        steps: Option<u8>,
        /// Hold Shift modifier.
        #[arg(long)]
        shift: bool,
        /// Hold Ctrl modifier.
        #[arg(long)]
        ctrl: bool,
        /// Hold Alt/Option modifier.
        #[arg(long)]
        alt: bool,
        /// Hold Meta/Command modifier.
        #[arg(long)]
        meta: bool,
        /// Optional logical viewport width override (`64..=7680`).
        #[arg(long)]
        width: Option<u32>,
        /// Optional logical viewport height override (`64..=4320`).
        #[arg(long)]
        height: Option<u32>,
        /// Fail with a revision conflict if the live GUI revision does not match.
        #[arg(long = "expected-revision")]
        expected_revision: Option<u64>,
        /// Return the full project JSON dump instead of compact UI state.
        #[arg(long)]
        full: bool,
    },
    /// Capture a PNG screenshot of the live GUI frame without OS window-capture permissions.
    Screenshot {
        /// Destination PNG path (defaults to `<session_dir>/eye.png`).
        #[arg(long = "out", alias = "output")]
        out: Option<PathBuf>,
        /// Optional pixel width override (`64..=7680`; defaults to live window width).
        #[arg(long)]
        width: Option<u32>,
        /// Optional pixel height override (`64..=4320`; defaults to live window height).
        #[arg(long)]
        height: Option<u32>,
    },
    /// Capture stereo 16-bit WAV audio (offline bar window or live speaker tap) with telemetry.
    #[command(group(ArgGroup::new("listen_mode").required(true).args(["bars", "live"])))]
    Listen {
        /// Render 1-based half-open bar window `A..B` (or inclusive `A..=B`) from live in-memory state.
        #[arg(long, value_name = "A..B", conflicts_with = "live")]
        bars: Option<String>,
        /// Solo `rack:ID` or `lane:ID` for this bar render only. Bare IDs and names
        /// must be unique across both. Repeat or separate targets with commas.
        #[arg(
            long,
            value_delimiter = ',',
            requires = "bars",
            conflicts_with = "live"
        )]
        solo: Vec<String>,
        /// Capture `SECONDS` (`0.25..=30.0`) of live speaker output from the lock-free audio tap ring.
        #[arg(long, value_name = "SECONDS", conflicts_with = "bars")]
        live: Option<f64>,
        /// Output WAV sample rate in Hz (default 24000).
        #[arg(long = "sr", alias = "sample-rate", default_value_t = DEFAULT_LISTEN_SAMPLE_RATE)]
        sr: u32,
        /// Destination WAV path (defaults to `<session_dir>/ear.wav`).
        #[arg(long = "out", alias = "output")]
        out: Option<PathBuf>,
    },
}

const MAX_RENDER_REPORT_BYTES: u64 = 16 * 1024 * 1024;

fn write_render_report(
    report_path: &Path,
    report: &cadence_engine::audio::RenderReport,
) -> Result<()> {
    let dto = host::RenderReportDto::from(report);
    cadence_core::store::write_atomic(report_path, MAX_RENDER_REPORT_BYTES, |buf| {
        serde_json::to_writer_pretty(&mut *buf, &dto).context("Serializing render report JSON")?;
        buf.push(b'\n');
        Ok(())
    })
}

fn has_top_level_session_flags(args: &Args) -> bool {
    args.project.is_some()
        || args.import.is_some()
        || args.empty
        || !args.sample_dir.is_empty()
        || !args.preset_dir.is_empty()
        || args.sample_roots_only
        || args.render_kit.is_some()
        || args.out_samples.is_some()
        || args.out_preset.is_some()
        || args.out_synth_preset.is_some()
        || args.out_voices_dir.is_some()
        || args.kit_name.is_some()
        || args.silent
        || args.audio_device.is_some()
        || args.buffer_size.is_some()
        || args.render.is_some()
        || args.stems.is_some()
        || args.render_report.is_some()
        || args.bars.is_some()
        || args.take.is_some()
        || args.take_tail_bars != 2
        || args.sample_rate != 48_000
        || args.bit_depth != BitDepth::default()
        || args.no_dither
        || args.script.is_some()
        || args.key_script.is_some()
        || args.stdio
        || args.output.is_some()
        || args.check
        || args.recover
        || args.session_dir.is_some()
        || args.ctl.is_some()
        || args.midi_in.is_some()
        || args.midi_out.is_some()
        || args.list_midi
}

fn run_ctl_client(ctl: CtlArgs) -> Result<()> {
    let sock = resolve_ctl_socket(ctl.sock.as_deref(), ctl.session_dir.as_deref())?;
    let request = match ctl.op {
        CtlCommand::State { compact } => HostRequest {
            compact,
            action: Some(Action::GetState),
            ..HostRequest::default()
        },
        CtlCommand::Meters => HostRequest {
            meters: true,
            ..HostRequest::default()
        },
        CtlCommand::Action {
            json,
            expected_revision,
            compact,
        } => {
            let action = cadence::host::protocol::wire::parse_action_json(&json)
                .with_context(|| format!("Parsing Action JSON '{json}'"))?;
            HostRequest {
                expected_revision,
                compact,
                action: Some(action),
                ..HostRequest::default()
            }
        }
        CtlCommand::Keys {
            strokes,
            text,
            expected_revision,
            full,
        } => {
            let mut steps = Vec::new();
            if let Some(literal) = text {
                steps.push(KeyStep::text(literal));
            }
            for stroke in strokes {
                steps.push(KeyStep::stroke(stroke));
            }
            ensure!(
                !steps.is_empty(),
                "Specify at least one key stroke (e.g. `cadence ctl keys g a Enter`) or `--text`"
            );
            let keys = KeySequence::from_steps(steps)?;
            HostRequest {
                expected_revision,
                compact: !full,
                keys: Some(keys),
                ..HostRequest::default()
            }
        }
        CtlCommand::Pointer {
            action,
            x,
            y,
            to_x,
            to_y,
            button,
            dx,
            dy,
            delta,
            steps,
            shift,
            ctrl,
            alt,
            meta,
            width,
            height,
            expected_revision,
            full,
        } => {
            let pointer = PointerRequest {
                action: action.into(),
                x,
                y,
                to_x,
                to_y,
                button: button.into(),
                delta_x: dx,
                delta_y: dy,
                delta,
                steps,
                shift,
                ctrl,
                alt,
                meta,
                width,
                height,
            };
            pointer.validate()?;
            HostRequest {
                expected_revision,
                compact: !full,
                pointer: Some(pointer),
                ..HostRequest::default()
            }
        }
        CtlCommand::Screenshot { out, width, height } => HostRequest {
            screenshot: Some(ScreenshotRequest {
                out_path: out,
                width,
                height,
            }),
            ..HostRequest::default()
        },
        CtlCommand::Listen {
            bars,
            solo,
            live,
            sr,
            out,
        } => {
            let listen = if let Some(spec) = bars {
                let (start_bar, end_bar) = parse_listen_bars(&spec)?;
                ListenRequest::Bars {
                    start_bar,
                    end_bar,
                    solo,
                    sample_rate: sr,
                    out_path: out,
                }
            } else if let Some(seconds) = live {
                ListenRequest::Live {
                    seconds,
                    sample_rate: sr,
                    out_path: out,
                }
            } else {
                bail!("Specify either --bars A..B or --live SECONDS")
            };
            HostRequest {
                listen: Some(listen),
                ..HostRequest::default()
            }
        }
    };
    let response = send_ctl_request(&sock, &request)?;
    println!("{}", serde_json::to_string(&response)?);
    if response["ok"] != true {
        let err_msg = response["error"]
            .as_str()
            .or_else(|| response["audio_error"].as_str())
            .unwrap_or("Control request failed");
        bail!("{err_msg}");
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("cadence: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = Args::parse();
    if let Some(cmd) = args.command.take() {
        match cmd {
            Command::Ctl(ctl_args) => {
                ensure!(
                    !has_top_level_session_flags(&args),
                    "Top-level session flags cannot be combined with `cadence ctl`; pass --sock or --session-dir after `ctl`"
                );
                return run_ctl_client(ctl_args);
            }
            Command::Mcp(mcp_args) => {
                ensure!(
                    !has_top_level_session_flags(&args),
                    "Top-level session flags cannot be combined with `cadence mcp`; pass --sock or --session-dir after `mcp`"
                );
                return host::mcp::run_mcp_stdio(
                    mcp_args.sock.as_deref(),
                    mcp_args.session_dir.as_deref(),
                );
            }
        }
    }

    if let Some(bars) = args.bars {
        if args.render.is_none() && args.stems.is_none() {
            bail!("--bars requires --render or --stems");
        }
        ensure!(
            (1..=cadence_core::material::MAX_BARS as u32).contains(&bars),
            "--bars must be between 1 and {}",
            cadence_core::material::MAX_BARS
        );
    }
    if let Some(frames) = args.buffer_size {
        ensure!(
            (cadence_core::runtime::MIN_AUDIO_BUFFER_FRAMES
                ..=cadence_core::runtime::MAX_AUDIO_BUFFER_FRAMES)
                .contains(&frames),
            "--buffer-size must be between {} and {} frames",
            cadence_core::runtime::MIN_AUDIO_BUFFER_FRAMES,
            cadence_core::runtime::MAX_AUDIO_BUFFER_FRAMES
        );
    }

    let project_is_import = args.project.as_deref().is_some_and(|path| {
        cadence_formats::find_import_format_for_path(path).is_some()
            || cadence_formats::is_known_import_path(path)
    });
    let has_output_producer = args.script.is_some()
        || args.key_script.is_some()
        || args.render.is_some()
        || args.stems.is_some()
        || args.check
        || args.import.is_some()
        || project_is_import;
    if args.output.is_some() && !has_output_producer {
        bail!(
            "--output requires a batch operation (--script, --key-script, --check, --render, --stems, --import, or --project <external-song>)"
        );
    }

    if args.list_midi {
        #[cfg(feature = "midi")]
        {
            let inputs = cadence_engine::midi::list_ports()?;
            let outputs = cadence_engine::midi::list_output_ports()?;
            println!("MIDI Input Ports ({}):", inputs.len());
            if inputs.is_empty() {
                println!("  (none)");
            }
            for port in inputs {
                println!("  {port}");
            }
            println!("MIDI Output Ports ({}):", outputs.len());
            if outputs.is_empty() {
                println!("  (none)");
            }
            for port in outputs {
                println!("  {port}");
            }
            return Ok(());
        }
        #[cfg(not(feature = "midi"))]
        bail!("This build has no MIDI support; build with the midi feature");
    }
    if let Some(source_project) = &args.render_kit {
        let summary = host::render_kit(&host::KitRenderOptions {
            source_project,
            out_samples: args.out_samples.as_deref(),
            out_preset: args.out_preset.as_deref(),
            out_synth_preset: args.out_synth_preset.as_deref(),
            out_voices_dir: args.out_voices_dir.as_deref(),
            kit_name_override: args.kit_name.as_deref(),
            sample_rate: args.sample_rate,
            extra_sample_dirs: &args.sample_dir,
            sample_roots_only: args.sample_roots_only,
        })?;
        if let Some(preset_path) = &summary.preset_path {
            println!(
                "Rendered baked kit '{}' ({} voices, {:.1} KiB total @ {} Hz) → {}",
                summary.kit_name,
                summary.voices.len(),
                summary.total_bytes as f64 / 1024.0,
                summary.sample_rate,
                preset_path.display()
            );
            for v in &summary.voices {
                println!(
                    "  {:02} {:<10} MIDI {:>3} {:>2}ch  {:>6.1} ms  peak {:>6.3}  dc {:>7.5}  {:>6.1} KiB  {}",
                    v.index,
                    v.name,
                    v.midi,
                    v.channels,
                    v.frames as f64 * 1000.0 / f64::from(summary.sample_rate),
                    v.peak,
                    v.dc_abs,
                    v.bytes as f64 / 1024.0,
                    v.locator
                );
            }
        }
        if let Some(synth_path) = &summary.synth_preset_path {
            println!(
                "Exported live synth kit '{}' ({} zones, {} pins) → {}",
                summary.synth_kit_name,
                summary.synth_zone_count,
                summary.synth_pin_count,
                synth_path.display()
            );
        }
        if !summary.voice_presets.is_empty() {
            println!(
                "Exported {} modular voice preset(s) for '{}':",
                summary.voice_presets.len(),
                summary.kit_name
            );
            for vp in &summary.voice_presets {
                println!(
                    "  {:02} {:<14} MIDI {:>3}  {:>2} mods  {:>2} cables  {:>2} pins  {}",
                    vp.index,
                    vp.name,
                    vp.midi,
                    vp.modules,
                    vp.cables,
                    vp.pins,
                    vp.path.display()
                );
            }
        }
        return Ok(());
    }
    let config_load = cadence_formats::config::load_user_config_default_diagnostic();
    if let Some(warning) = &config_load.warning {
        eprintln!("cadence: warning: {warning}");
    }
    let user_config = config_load.config;
    let config_corrupt_on_disk = config_load.corrupt_on_disk;
    let mut startup_warnings: Vec<String> = config_load.warning.into_iter().collect();
    let library = |path: &Path| {
        if args.sample_roots_only {
            SampleLibrary::from_roots_only(&args.sample_dir, Some(path))
        } else {
            cadence_formats::samples::discover_samples_with_config(
                &args.sample_dir,
                Some(path),
                &user_config,
            )
        }
    };
    let works_on_song =
        args.script.is_some() || args.key_script.is_some() || args.check || args.output.is_some();
    let batch_mode = works_on_song || args.render.is_some() || args.stems.is_some();
    let io = host::FormatsHostIo::os(cadence_formats::config::default_path());
    let import = args
        .import
        .as_ref()
        .or_else(|| args.project.as_ref().filter(|_| project_is_import));
    let (mut app, import_status) = if let Some(path) = import {
        let catalog =
            cadence_formats::presets::discover_presets(&args.preset_dir, Some(path), &user_config);
        let imported = cadence_formats::import_file_with_presets(path, &catalog)?;
        let suggested = path.with_extension("cadence.json");
        let samples = library(&suggested);
        (
            App::untitled_with_host_io(imported.project, suggested, samples, io)?,
            Some(imported.status_line),
        )
    } else if let Some(path) = &args.project {
        let (project, flags) = cadence_formats::project::load_document(path)?;
        (
            App::with_host_io(project, flags, path.clone(), library(path), io)?,
            None,
        )
    } else {
        let blank = || Project::empty_with_config(&user_config);
        let project = match (!args.empty).then(launch_song) {
            None => blank(),
            Some(Ok(song)) => song,
            // Recovered work replaces this song, and a take is played or rendered from its own.
            Some(Err(_)) if args.recover || (args.take.is_some() && !works_on_song) => blank(),
            // A render or check of nothing would look like a success.
            Some(Err(err)) if batch_mode => return Err(err),
            Some(Err(err)) => {
                let warning = format!("Started a blank song: {err:#}");
                eprintln!("cadence: warning: {warning}");
                startup_warnings.push(warning);
                blank()
            }
        };
        let suggested = PathBuf::from("cadence-project.json");
        let samples = library(&suggested);
        (
            App::untitled_with_host_io(project, suggested, samples, io)?,
            None,
        )
    };
    let save_path = app.document().save_path().clone();
    let preset_roots = cadence_formats::presets::default_preset_roots(
        &args.preset_dir,
        Some(&save_path),
        &user_config,
    );
    app.set_filter_grooves(cadence_formats::filter_grooves::load_filter_grooves_for(
        &save_path,
        &preset_roots,
    ));
    if !args.preset_dir.is_empty() {
        app.set_preset_catalog(cadence_formats::presets::discover_from_roots(&preset_roots));
    }
    if let Some(status) = import_status {
        app.set_status(status);
    }
    let mut stream_request = user_config.audio_stream_request();
    if let Some(dev) = &args.audio_device {
        let trimmed = dev.trim();
        if !trimmed.is_empty() {
            stream_request.output_device = Some(trimmed.to_owned());
        }
    }
    if let Some(frames) = args.buffer_size {
        stream_request.buffer_frames = Some(frames);
    }
    let interactive = !batch_mode && !args.stdio;
    if !batch_mode {
        app.apply_config(user_config)?;
        if let Some(problem) = app.midi_profile_problem() {
            eprintln!("cadence: warning: {problem}");
            startup_warnings.push(problem);
        }
        app.set_config_persist_on_change(!config_corrupt_on_disk);
    }
    if interactive {
        if let Some(opened) = args.project.as_ref().or(args.import.as_ref()) {
            if let Err(err) = app.record_recent_project(opened) {
                let msg = format!("{err:#}");
                eprintln!("cadence: warning: {msg}");
                startup_warnings.push(msg);
            }
        }
    }
    let mut session_dir = None;
    let mut recovery = host::RecoverySync::default();
    if interactive || args.recover || args.session_dir.is_some() {
        let dir = match &args.session_dir {
            Some(path) => cadence_core::store::SessionDir::at(path.clone()),
            None => cadence_core::store::SessionDir::for_project(&save_path)?,
        };
        let lock = dir.acquire_lock()?;
        app.set_session_takes_dir(dir.takes_dir());
        if args.recover {
            recovery = host::RecoverySync::restore(lock, &mut app)?;
        } else {
            recovery = host::RecoverySync::new(lock)?;
            if let Some(notice) = recovery.notice() {
                app.set_status(notice);
            }
        }
        session_dir = Some(dir);
    }
    if !startup_warnings.is_empty() {
        app.prepend_status_warning(startup_warnings.join(" · "));
    }
    if let Some(path) = &args.script {
        let bytes = cadence_core::store::read_bounded(path, MAX_SCRIPT_BYTES)
            .with_context(|| format!("reading script {}", path.display()))?;
        let reader = BufReader::new(io::Cursor::new(bytes));
        host::process_requests(&mut app, reader, io::stdout().lock(), None)?;
    }
    let key_summary = args
        .key_script
        .as_deref()
        .map(|path| host::replay_key_script(&mut app, path))
        .transpose()?;
    ensure!(
        !app.project_replacement_pending(),
        "Project replacement awaits confirmation. Save, discard or cancel before ending the script."
    );
    ensure!(
        !app.in_confirm_mode(),
        "The script ended with a question unanswered. Answer it or cancel before the end."
    );
    if let Some(summary) = key_summary {
        println!("{summary}");
    }
    if args.check {
        app.project().validate()?;
        let control_warnings = app.project().check_control_warnings();
        for warning in &control_warnings {
            eprintln!("cadence: warning: {warning}");
        }
        println!(
            "{}",
            serde_json::json!({
                "valid": true,
                "ready": app.ready(),
                "sample_issues": app
                    .sample_issues()
                    .iter()
                    .map(cadence_formats::dto::inspect::SampleIssueDto::from)
                    .collect::<Vec<_>>(),
                "control_warnings": control_warnings
                    .iter()
                    .map(cadence_formats::dto::inspect::ControlWarningDto::from)
                    .collect::<Vec<_>>(),
                "title": app.project().title.as_str(),
                "bpm": app.project().bpm.as_f64(),
                "time_signature": app.project().time_signature.label(),
                "nodes": app.project().nodes.len(),
                "racks": app.project().racks.len(),
                "voice_racks": app.project().voice_rack_count(),
                "lanes": app.project().lanes.len(),
                "sections": app.project().sections.len(),
                "instances": app.project().instances.len(),
                "bars": app.project().bars.get(),
                "arrangement_steps": app.project().arrangement_steps(),
                "revision": app.revision(),
            })
        );
        app.ensure_samples_ready()?;
    }
    if let Some(path) = &args.output {
        app.save_output(path)?;
    }
    if let (Some(path), Some(take_path)) = (&args.render, &args.take) {
        let take = cadence_formats::take::load_take(take_path)?;
        let grooves = app.filter_grooves().compiled_bank();
        let scores = take.compile_with_grooves(args.take_tail_bars, grooves)?;
        let segment_banks = app.prepare_take_samples(&scores)?;
        let schedule: Vec<_> = scores.iter().map(|(at, c)| (*at, c)).collect();
        let (start_step, steps) = take.render_step_span(args.take_tail_bars)?;
        let report = audio::render_schedule_segments_report(
            &schedule,
            segment_banks,
            start_step,
            steps,
            args.wav_output(&Destination::replacing(path)),
        )?;
        if let Some(report_path) = &args.render_report {
            write_render_report(report_path, &report)?;
        }
        eprintln!(
            "Rendered take ({} frames including tail) at {} Hz to {}",
            report.frames,
            args.sample_rate,
            path.display()
        );
    } else if let Some(path) = &args.render {
        app.ensure_samples_ready()?;
        let bars = args.bars.unwrap_or(app.project().bars.get() as u32);
        let report = audio::render_wav_with_samples_report(
            app.compiled_project(),
            app.sample_bank(),
            args.wav_output(&Destination::replacing(path)),
            bars,
        )?;
        if let Some(report_path) = &args.render_report {
            write_render_report(report_path, &report)?;
        }
        eprintln!(
            "Rendered {} bars at {} Hz to {}",
            bars,
            args.sample_rate,
            path.display()
        );
    }
    if let Some(stems_dir) = &args.stems {
        app.ensure_samples_ready()?;
        let bars = args.bars.unwrap_or(app.project().bars.get() as u32);
        let stem_steps = app.project().bar_map().bar_start(bars as usize);
        let grooves = app.filter_grooves().compiled_bank();
        let stems = audio::render_stems_with_grooves_and_samples_report(
            app.project(),
            app.flags(),
            &grooves,
            app.sample_bank(),
            args.wav_output(&Destination::replacing(stems_dir)),
            0,
            stem_steps,
        )?;
        eprintln!(
            "Rendered Master + {} channel stems ({} bars @ {} Hz) to {}",
            stems.stems.len(),
            bars,
            args.sample_rate,
            stems_dir.display()
        );
    }
    if batch_mode {
        recovery.finish(&app);
        return Ok(());
    }

    if !app.sample_issues().is_empty() {
        eprintln!("{} sampler instrument(s) unavailable; affected instruments are silent. Open Sample Assets from the action palette (` / Cmd+K) to inspect or repair.", app.sample_issues().len());
    }
    let (mut engine, warning) = host::start_audio_with_config(&app, args.silent, stream_request)?;
    app.set_audio_inventory(engine.enumerate_inventory());
    if args.stdio {
        if let Some(warning) = warning {
            eprintln!("{warning}");
        }
        eprintln!("Cadence JSONL engine: {}", engine.description());
        let result = host::process_requests(
            &mut app,
            io::BufReader::new(io::stdin()),
            io::stdout().lock(),
            Some(&mut engine),
        );
        engine.shutdown();
        recovery.finish(&app);
        return result;
    }
    if let Some(warning) = warning {
        app.prepend_status_warning(warning);
    }
    #[cfg(feature = "gui")]
    {
        let ctl_server = if let Some(ctl_arg) = &args.ctl {
            let trimmed = ctl_arg.trim();
            let (sock_path, ear_path, eye_path) = if trimmed.is_empty() {
                let dir = session_dir
                    .as_ref()
                    .context("Session directory unavailable for default --ctl socket")?;
                (
                    dir.ctl_socket_path(),
                    dir.ear_wav_path(),
                    dir.eye_png_path(),
                )
            } else {
                let explicit = PathBuf::from(trimmed);
                let parent = explicit
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                let ear = session_dir
                    .as_ref()
                    .map(|d| d.ear_wav_path())
                    .unwrap_or_else(|| parent.join("ear.wav"));
                let eye = session_dir
                    .as_ref()
                    .map(|d| d.eye_png_path())
                    .unwrap_or_else(|| parent.join("eye.png"));
                (explicit, ear, eye)
            };
            let server = host::ctl::CtlServer::bind(sock_path, ear_path, eye_path)?;
            eprintln!("Cadence control socket: {}", server.path().display());
            Some(server)
        } else {
            None
        };
        let result = host::run_gui(
            &mut app,
            &mut engine,
            args.midi_in.as_deref(),
            args.midi_out.as_deref(),
            recovery,
            ctl_server,
        );
        engine.shutdown();
        result
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = (session_dir, args.ctl);
        engine.shutdown();
        bail!("This build has no GUI support; build with the gui feature or use --render / --stdio")
    }
}

/// The song that opens when none is named.
fn launch_song() -> Result<Project> {
    let data = cadence_formats::resources::bundled_root()
        .context("Cannot find the folder of songs that comes with Cadence")?;
    cadence_formats::project::load_project(&data.join("examples/material-sketch/project.json"))
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn bare_ctl_flag_parses_with_and_without_explicit_socket() {
        let bare = Args::try_parse_from(["cadence", "--silent", "--ctl"]).unwrap();
        assert_eq!(bare.ctl.as_deref(), Some(""));

        let with_session =
            Args::try_parse_from(["cadence", "--silent", "--session-dir", "/tmp/s", "--ctl"])
                .unwrap();
        assert_eq!(with_session.ctl.as_deref(), Some(""));

        let explicit =
            Args::try_parse_from(["cadence", "--silent", "--ctl", "/tmp/cadence.sock"]).unwrap();
        assert_eq!(explicit.ctl.as_deref(), Some("/tmp/cadence.sock"));
    }

    #[test]
    fn renders_are_24_bit_and_16_bit_ones_dithered_unless_told_otherwise() {
        let destination = Destination::unused("song.wav");
        let format = |flags: &[&str]| {
            let args = ["cadence", "--render", "song.wav"].iter().chain(flags);
            let args = Args::try_parse_from(args).unwrap();
            args.wav_output(&destination).format
        };
        assert_eq!(format(&[]), WavFormat::Pcm24);
        assert_eq!(
            format(&["--bit-depth", "16"]),
            WavFormat::Pcm16 { dither: true }
        );
        assert_eq!(
            format(&["--bit-depth", "16", "--no-dither"]),
            WavFormat::Pcm16 { dither: false }
        );
        assert_eq!(format(&["--bit-depth", "32"]), WavFormat::Float32);
    }

    #[test]
    fn audio_device_and_buffer_size_flags_parse_cleanly() {
        let parsed = Args::try_parse_from([
            "cadence",
            "--audio-device",
            "MacBook Pro Speakers",
            "--buffer-size",
            "512",
        ])
        .unwrap();
        assert_eq!(parsed.audio_device.as_deref(), Some("MacBook Pro Speakers"));
        assert_eq!(parsed.buffer_size, Some(512));
        assert!(has_top_level_session_flags(&parsed));

        assert!(
            Args::try_parse_from(["cadence", "--silent", "--buffer-size", "256"]).is_err(),
            "--buffer-size must conflict with --silent"
        );
    }

    #[test]
    fn render_kit_accepts_standalone_synth_preset_and_voices_dir() {
        let synth_only = Args::try_parse_from([
            "cadence",
            "--render-kit",
            "factory-sources/tr-808/project.json",
            "--out-synth-preset",
            "presets/kits/tr-808-synth.json",
        ])
        .unwrap();
        assert!(synth_only.out_samples.is_none());
        assert!(synth_only.out_preset.is_none());
        assert_eq!(
            synth_only.out_synth_preset.as_deref(),
            Some(Path::new("presets/kits/tr-808-synth.json"))
        );

        let voices_only = Args::try_parse_from([
            "cadence",
            "--render-kit",
            "factory-sources/tr-808/project.json",
            "--out-voices-dir",
            "presets/drums",
        ])
        .unwrap();
        assert_eq!(
            voices_only.out_voices_dir.as_deref(),
            Some(Path::new("presets/drums"))
        );
    }

    #[test]
    fn cli_rejects_mutually_exclusive_flag_combinations() {
        for bad_args in [
            vec!["cadence", "--stdio", "--check"],
            vec!["cadence", "--stdio", "--output", "ignored.json"],
            vec!["cadence", "--empty", "--project", "foo.json"],
            vec!["cadence", "--empty", "--import", "foo.rbs"],
            vec!["cadence", "--stdio", "--stems", "stems_dir"],
            vec!["cadence", "--stdio", "--ctl"],
            vec!["cadence", "--list-midi", "--render", "a.wav"],
            vec!["cadence", "--ctl", "--render", "a.wav"],
            vec!["cadence", "--ctl", "--check"],
        ] {
            let err = Args::try_parse_from(&bad_args).unwrap_err();
            assert_eq!(
                err.exit_code(),
                2,
                "expected clap conflict exit code 2 for {bad_args:?}, got {err}"
            );
        }
    }

    #[test]
    fn ctl_pointer_flags_and_negative_deltas_parse_cleanly() {
        let wheel = Args::try_parse_from([
            "cadence", "ctl", "pointer", "wheel", "420.5", "310", "--dx", "-1.5", "--dy", "-2.0",
            "--ctrl", "--shift", "--alt", "--meta", "--width", "1280", "--height", "800",
        ])
        .unwrap();
        let Some(Command::Ctl(ctl)) = wheel.command else {
            panic!("expected ctl command");
        };
        let CtlCommand::Pointer {
            action,
            x,
            y,
            dx,
            dy,
            shift,
            ctrl,
            alt,
            meta,
            width,
            height,
            ..
        } = ctl.op
        else {
            panic!("expected pointer subcommand");
        };
        assert_eq!(action, CliPointerAction::Wheel);
        assert_eq!(x, 420.5);
        assert_eq!(y, 310.0);
        assert_eq!(dx, -1.5);
        assert_eq!(dy, -2.0);
        assert!(shift && ctrl && alt && meta);
        assert_eq!(width, Some(1280));
        assert_eq!(height, Some(800));

        let drag = Args::try_parse_from([
            "cadence",
            "ctl",
            "pointer",
            "drag",
            "100",
            "200",
            "--to-x",
            "150",
            "--to-y",
            "120",
            "--button",
            "middle",
            "--steps",
            "12",
            "--expected-revision",
            "4",
        ])
        .unwrap();
        let Some(Command::Ctl(drag_ctl)) = drag.command else {
            panic!("expected ctl command");
        };
        let CtlCommand::Pointer {
            action,
            to_x,
            to_y,
            button,
            steps,
            expected_revision,
            ..
        } = drag_ctl.op
        else {
            panic!("expected pointer drag subcommand");
        };
        assert_eq!(action, CliPointerAction::Drag);
        assert_eq!(to_x, Some(150.0));
        assert_eq!(to_y, Some(120.0));
        assert_eq!(button, CliPointerButton::Middle);
        assert_eq!(steps, Some(12));
        assert_eq!(expected_revision, Some(4));

        let pinch = Args::try_parse_from([
            "cadence", "ctl", "pointer", "pinch", "500", "400", "--delta", "-0.25",
        ])
        .unwrap();
        let Some(Command::Ctl(pinch_ctl)) = pinch.command else {
            panic!("expected ctl command");
        };
        let CtlCommand::Pointer { action, delta, .. } = pinch_ctl.op else {
            panic!("expected pointer pinch subcommand");
        };
        assert_eq!(action, CliPointerAction::Pinch);
        assert_eq!(delta, -0.25);
    }
}
