//! Command-line flag definitions, `cadence ctl` client dispatch, and CLI conflict tests.

use anyhow::{bail, ensure, Context, Result};
use cadence::host::{
    ctl::{parse_listen_bars, resolve_ctl_socket, send_ctl_request},
    protocol::{
        HostRequest, ListenRequest, PointerRequest, ScreenshotRequest, DEFAULT_LISTEN_SAMPLE_RATE,
    },
};
use cadence_app::{Action, KeySequence, KeyStep};
use cadence_core::runtime::DEFAULT_SAMPLE_RATE_HZ;
use clap::{ArgGroup, Parser, Subcommand};
use std::path::PathBuf;

pub(crate) const DEFAULT_TAKE_TAIL_BARS: u32 = 2;

#[derive(Parser, Debug)]
#[command(
    name = "cadence",
    version,
    about = "A GPU-accelerated, keyboard-driven musical graph workstation",
    long_about = "A GPU-accelerated, keyboard-driven workspace built on a single Unified Musical Graph of Sections, Events, Control modulators, Synthesis/Sampler voice rigs, and Console Buses. Run with no arguments for the built-in demo, pass a project/bundle/.rbs path, or pass --empty to start from scratch."
)]
pub(crate) struct Args {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Positional project, `.cadpkg` bundle, or external song path to open/import.
    #[arg(
        value_name = "PATH",
        conflicts_with_all = ["project", "import_path", "empty", "write_demo", "render_kit", "list_midi"]
    )]
    pub path: Option<PathBuf>,

    /// Open a Cadence graph project, `.cadpkg` bundle, or supported external song file.
    #[arg(
        short,
        long,
        value_name = "PATH",
        conflicts_with_all = ["path", "import_path", "empty", "write_demo", "render_kit", "list_midi"]
    )]
    pub project: Option<PathBuf>,

    /// Import an external song file (e.g., `.rbs` when enabled) directly into Cadence.
    #[arg(
        long = "import",
        value_name = "PATH",
        conflicts_with_all = ["path", "project", "empty", "write_demo", "render_kit", "list_midi"]
    )]
    pub import_path: Option<PathBuf>,

    /// Start an empty Unified Musical Graph workspace.
    #[arg(
        long,
        conflicts_with_all = ["path", "project", "import_path", "write_demo", "render_kit", "list_midi"]
    )]
    pub empty: bool,

    /// Additional sample root directory for Sampler lookup (repeatable).
    #[arg(long = "sample-dir")]
    pub sample_dir: Vec<PathBuf>,

    /// Additional external preset root directory for `SubgraphPreset` & `filter_grooves` lookup (repeatable).
    #[arg(long = "preset-dir")]
    pub preset_dir: Vec<PathBuf>,

    /// Browse only explicit `--sample-dir` roots; project-relative loading still works.
    #[arg(long)]
    pub sample_roots_only: bool,

    /// Export each pad/voice of `SOURCE` into baked WAV stems + `Split` kit `SubgraphPreset`, synth kit preset, and/or per-voice presets and exit.
    #[arg(
        long = "render-kit",
        value_name = "SOURCE",
        conflicts_with_all = ["path", "project", "import_path", "empty", "write_demo", "render", "stems", "stdio", "script", "key_script", "output", "check", "recover", "ctl", "list_midi", "bars", "take", "replay_take", "record_take", "midi_in", "midi_out"]
    )]
    pub render_kit: Option<PathBuf>,

    /// Output directory for baked kit WAV stems (with `--render-kit`; pair with `--out-preset`).
    #[arg(long = "out-samples", requires = "render_kit")]
    pub out_samples: Option<PathBuf>,

    /// Output path for generated baked `Split` kit `SubgraphPreset` JSON (with `--render-kit`; pair with `--out-samples`).
    #[arg(long = "out-preset", requires = "render_kit")]
    pub out_preset: Option<PathBuf>,

    /// Output path for generated live multi-pad modular synth `Split` kit `SubgraphPreset` JSON (with `--render-kit`).
    #[arg(long = "out-synth-preset", requires = "render_kit")]
    pub out_synth_preset: Option<PathBuf>,

    /// Output directory for individual modular drum voice `SubgraphPreset`s (with `--render-kit`).
    #[arg(long = "out-voices-dir", requires = "render_kit")]
    pub out_voices_dir: Option<PathBuf>,

    /// Optional display kit name override (with `--render-kit`).
    #[arg(long = "kit-name", requires = "render_kit")]
    pub kit_name: Option<String>,

    /// Run the synth and transport clock without opening a hardware audio device.
    #[arg(long, conflicts_with = "list_midi")]
    pub silent: bool,

    /// Override UI theme (`cadence_dark`/`dark`, `midnight_neon`/`neon`, `studio_light`/`light`).
    #[arg(long, value_name = "THEME", conflicts_with_all = ["write_demo", "render_kit", "list_midi"])]
    pub theme: Option<String>,

    /// Disable automatic playhead section follow for this session.
    #[arg(long = "no-follow", conflicts_with_all = ["write_demo", "render_kit", "list_midi"])]
    pub no_follow: bool,

    /// Preferred live audio output device name (substring match; overrides config for this session).
    #[arg(
        long = "audio-device",
        value_name = "NAME",
        conflicts_with_all = ["silent", "write_demo", "render_kit", "list_midi", "render", "stems", "check", "script", "key_script"]
    )]
    pub audio_device: Option<String>,

    /// Preferred live audio input device name for hardware capture/AudioIn nodes (substring match).
    #[arg(
        long = "input-device",
        value_name = "NAME",
        conflicts_with_all = ["silent", "write_demo", "render_kit", "list_midi", "render", "stems", "check", "script", "key_script"]
    )]
    pub input_device: Option<String>,

    /// Preferred live audio callback buffer size in frames (`32..=8192`; overrides config for this session).
    #[arg(
        long = "buffer-size",
        value_name = "FRAMES",
        conflicts_with_all = ["silent", "write_demo", "render_kit", "list_midi", "render", "stems", "check", "script", "key_script"]
    )]
    pub buffer_size: Option<u32>,

    /// Export the current project (or recorded take) to a stereo WAV file and exit.
    #[arg(
        long,
        value_name = "WAV",
        conflicts_with_all = ["stdio", "write_demo", "render_kit", "list_midi", "ctl", "record_take", "midi_in", "midi_out"]
    )]
    pub render: Option<PathBuf>,

    /// Export Master + isolated per-channel stereo WAV stems into `DIR` and exit.
    #[arg(
        long,
        value_name = "DIR",
        conflicts_with_all = ["stdio", "write_demo", "render_kit", "list_midi", "ctl", "take", "replay_take", "record_take", "midi_in", "midi_out"]
    )]
    pub stems: Option<PathBuf>,

    /// Save channel headroom/clipping and PCM tail measurements JSON for `--render`.
    #[arg(long = "render-report", requires = "render")]
    pub render_report: Option<PathBuf>,

    /// Number of bars for offline rendering (defaults to full score timeline; requires `--render` or `--stems`).
    #[arg(long, conflicts_with_all = ["stdio", "write_demo", "render_kit", "list_midi", "ctl"])]
    pub bars: Option<u32>,

    /// Record live performance changes into a streaming `.take.jsonl` journal during GUI or `--stdio`.
    #[arg(
        long = "record-take",
        value_name = "PATH",
        conflicts_with_all = ["render", "stems", "write_demo", "render_kit", "list_midi", "check", "script", "key_script"]
    )]
    pub record_take: Option<PathBuf>,

    /// Replay a recorded `.take.jsonl` performance journal into the session (or render it to WAV when paired with `--render`).
    #[arg(
        long = "replay-take",
        value_name = "PATH",
        conflicts_with_all = ["take", "stems", "write_demo", "render_kit", "list_midi"]
    )]
    pub replay_take: Option<PathBuf>,

    /// Alias for `--replay-take` when rendering a recorded `.take.jsonl` with `--render`.
    #[arg(long, requires = "render", conflicts_with_all = ["replay_take", "stems"])]
    pub take: Option<PathBuf>,

    /// Bars of release tail appended after a recorded take's final step during `--render`.
    #[arg(long = "take-tail-bars", default_value_t = DEFAULT_TAKE_TAIL_BARS)]
    pub take_tail_bars: u32,

    /// Output sample rate in Hz for offline rendering (default `48000`).
    #[arg(long = "sample-rate", default_value_t = DEFAULT_SAMPLE_RATE_HZ)]
    pub sample_rate: u32,

    /// Write the built-in demo as a standalone JSON project and exit.
    #[arg(
        long = "write-demo",
        value_name = "PATH",
        conflicts_with_all = ["path", "project", "import_path", "empty", "render_kit", "script", "key_script", "stdio", "output", "render", "stems", "check", "recover", "ctl", "list_midi", "bars", "take", "replay_take", "record_take", "midi_in", "midi_out"]
    )]
    pub write_demo: Option<PathBuf>,

    /// Apply JSONL host protocol requests before rendering/saving; no window is opened.
    #[arg(
        long,
        value_name = "PATH",
        conflicts_with_all = ["stdio", "key_script", "write_demo", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"]
    )]
    pub script: Option<PathBuf>,

    /// Replay JSONL key/action/advance/expect steps through the pure controller, then exit.
    #[arg(
        long = "key-script",
        value_name = "PATH",
        conflicts_with_all = ["stdio", "script", "write_demo", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"]
    )]
    pub key_script: Option<PathBuf>,

    /// Run the live engine controlled by JSONL on stdin/stdout, without opening a window.
    #[arg(
        long,
        conflicts_with_all = ["render", "stems", "write_demo", "render_kit", "check", "output", "script", "key_script", "ctl", "list_midi", "bars", "take", "midi_in", "midi_out"]
    )]
    pub stdio: bool,

    /// Save the resulting graph project JSON after a batch script, take replay, validation, render, or `.rbs` import.
    #[arg(
        long,
        value_name = "PATH",
        conflicts_with_all = ["stdio", "write_demo", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"]
    )]
    pub output: Option<PathBuf>,

    /// Validate graph invariants, score compilation, and sample readiness; print JSON summary.
    #[arg(
        long,
        conflicts_with_all = ["stdio", "write_demo", "render_kit", "list_midi", "ctl", "midi_in", "midi_out"]
    )]
    pub check: bool,

    /// Restore unsaved changes from the session crash-recovery snapshot (never overwrites disk).
    #[arg(long, conflicts_with_all = ["write_demo", "render_kit", "list_midi"])]
    pub recover: bool,

    /// Override the per-project session directory (locks, recovery autosave, takes, default `ctl.sock`).
    #[arg(long = "session-dir")]
    pub session_dir: Option<PathBuf>,

    /// Enable the live Unix control socket for `cadence ctl` (defaults to `<session_dir>/ctl.sock`).
    #[arg(
        long,
        value_name = "SOCK",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with_all = ["stdio", "script", "key_script", "render", "stems", "check", "output", "write_demo", "render_kit", "list_midi", "bars", "take"]
    )]
    pub ctl: Option<String>,

    /// Connect a MIDI input port whose name contains `PORT` (any port if omitted).
    #[arg(
        long = "midi-in",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with_all = ["stdio", "script", "key_script", "render", "stems", "check", "output", "write_demo", "render_kit", "list_midi"]
    )]
    pub midi_in: Option<String>,

    /// Send LED/OLED feedback to a MIDI output port whose name contains `PORT` (any port if omitted).
    #[arg(
        long = "midi-out",
        num_args = 0..=1,
        default_missing_value = "",
        conflicts_with_all = ["stdio", "script", "key_script", "render", "stems", "check", "output", "write_demo", "render_kit", "list_midi"]
    )]
    pub midi_out: Option<String>,

    /// List hardware MIDI input and output ports and exit.
    #[arg(
        long = "list-midi",
        conflicts_with_all = ["path", "project", "import_path", "empty", "write_demo", "render_kit", "render", "stems", "stdio", "script", "key_script", "output", "check", "recover", "ctl", "bars", "take", "replay_take", "record_take", "midi_in", "midi_out", "silent"]
    )]
    pub list_midi: bool,
}

#[derive(Subcommand, Debug)]
pub(crate) enum Command {
    /// Query or control a running Cadence GUI instance via its live `--ctl` Unix socket.
    Ctl(CtlArgs),
    /// Run a stdio Model Context Protocol (MCP) JSON-RPC 2.0 server bridging onto a live `--ctl` socket.
    Mcp(McpArgs),
}

#[derive(Parser, Debug)]
pub(crate) struct McpArgs {
    /// Path to the running Cadence Unix control socket (auto-discovers `CADENCE_CTL_SOCK` or `<session_dir>/ctl.sock` if omitted).
    #[arg(long, visible_alias = "ctl", conflicts_with = "session_dir")]
    pub sock: Option<PathBuf>,
    /// Resolve `<SESSION_DIR>/ctl.sock` explicitly.
    #[arg(long = "session-dir", conflicts_with = "sock")]
    pub session_dir: Option<PathBuf>,
}

#[derive(Parser, Debug)]
pub(crate) struct CtlArgs {
    /// Path to the running Cadence Unix control socket (auto-discovers `CADENCE_CTL_SOCK` or `<session_dir>/ctl.sock` if omitted).
    #[arg(long, visible_alias = "ctl", conflicts_with = "session_dir")]
    pub sock: Option<PathBuf>,
    /// Resolve `<SESSION_DIR>/ctl.sock` explicitly.
    #[arg(long = "session-dir", conflicts_with = "sock")]
    pub session_dir: Option<PathBuf>,
    #[command(subcommand)]
    pub op: CtlCommand,
}

#[derive(Subcommand, Debug)]
pub(crate) enum CtlCommand {
    /// Fetch the live session `StateReport` (omit full project JSON with `--compact`).
    State {
        #[arg(long)]
        compact: bool,
    },
    /// Fetch live Bus peaks, headroom/clip flags, Compressor/Limiter gain reduction, and audio health.
    Meters,
    /// Execute a typed JSON `Action` on the live GUI session.
    Action {
        /// JSON object representing a typed `cadence_app::Action` (e.g. `'{"op":"set_play","playing":true}'`).
        json: String,
        /// Fail with a revision conflict if the live GUI revision does not match.
        #[arg(long = "expected-revision")]
        expected_revision: Option<u64>,
        /// Return compact `StateReport` instead of the full project JSON dump.
        #[arg(long)]
        compact: bool,
    },
    /// Send discrete key strokes, chords, or literal text to the live GUI session.
    Keys {
        /// Discrete key strokes or `+`-separated chords (e.g. `f e Enter Ctrl+Shift+j`).
        strokes: Vec<String>,
        /// Literal text typed verbatim before any trailing strokes (e.g. `--text "Lead" Enter`).
        #[arg(long)]
        text: Option<String>,
        /// Fail with a revision conflict if the live GUI revision does not match.
        #[arg(long = "expected-revision")]
        expected_revision: Option<u64>,
        /// Return the full project JSON dump instead of compact UI state.
        #[arg(long)]
        full: bool,
    },
    /// Send a typed JSON `PointerRequest` gesture to the live GUI session.
    Pointer {
        /// JSON object representing a typed `PointerRequest` (e.g. `'{"kind":"wheel","x":640,"y":360,"delta_y":1.0}'`).
        json: String,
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
        /// Temporary solo node/group names or IDs for `--bars` (comma-separated or repeatable; never mutates GUI state).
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
        /// Output WAV sample rate in Hz (default `24000`).
        #[arg(long = "sr", alias = "sample-rate", default_value_t = DEFAULT_LISTEN_SAMPLE_RATE)]
        sr: u32,
        /// Destination WAV path (defaults to `<session_dir>/ear.wav`).
        #[arg(long = "out", alias = "output")]
        out: Option<PathBuf>,
    },
    /// Request clean shutdown of the running Cadence GUI session.
    Quit,
}

pub(crate) fn has_top_level_session_flags(args: &Args) -> bool {
    args.path.is_some()
        || args.project.is_some()
        || args.import_path.is_some()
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
        || args.theme.is_some()
        || args.no_follow
        || args.audio_device.is_some()
        || args.input_device.is_some()
        || args.buffer_size.is_some()
        || args.render.is_some()
        || args.stems.is_some()
        || args.render_report.is_some()
        || args.bars.is_some()
        || args.record_take.is_some()
        || args.replay_take.is_some()
        || args.take.is_some()
        || args.take_tail_bars != DEFAULT_TAKE_TAIL_BARS
        || args.sample_rate != DEFAULT_SAMPLE_RATE_HZ
        || args.write_demo.is_some()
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

pub(crate) fn validate_args(args: &Args) -> Result<()> {
    if let Some(bars) = args.bars {
        ensure!(
            args.render.is_some() || args.stems.is_some(),
            "--bars requires --render or --stems"
        );
        ensure!(bars >= 1, "--bars must be at least 1");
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
    Ok(())
}

pub(crate) fn run_ctl_client(ctl: CtlArgs) -> Result<()> {
    let sock = resolve_ctl_socket(ctl.sock.as_deref(), ctl.session_dir.as_deref())?;
    let request = match ctl.op {
        CtlCommand::State { compact } => HostRequest {
            compact,
            action: Some(Action::GetState { compact }),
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
            let action: Action = serde_json::from_str(&json)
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
                "Specify at least one key stroke (e.g. `cadence ctl keys f e Enter`) or `--text`"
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
            json,
            expected_revision,
            full,
        } => {
            let pointer: PointerRequest = serde_json::from_str(&json)
                .with_context(|| format!("Parsing PointerRequest JSON '{json}'"))?;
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
        CtlCommand::Quit => HostRequest {
            quit: true,
            ..HostRequest::default()
        },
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn positional_path_and_explicit_project_flag_both_parse_and_conflict() {
        let pos = Args::try_parse_from(["cadence", "song.cadence.json"]).unwrap();
        assert_eq!(pos.path.as_deref(), Some(Path::new("song.cadence.json")));

        let flag = Args::try_parse_from(["cadence", "-p", "song.cadence.json"]).unwrap();
        assert_eq!(
            flag.project.as_deref(),
            Some(Path::new("song.cadence.json"))
        );

        assert!(Args::try_parse_from(["cadence", "a.json", "-p", "b.json"]).is_err());
    }

    #[test]
    fn bare_ctl_theme_no_follow_and_take_flags_parse_cleanly() {
        let parsed = Args::try_parse_from([
            "cadence",
            "--silent",
            "--ctl",
            "--theme",
            "midnight_neon",
            "--no-follow",
            "--record-take",
            "/tmp/live.take.jsonl",
        ])
        .unwrap();
        assert_eq!(parsed.ctl.as_deref(), Some(""));
        assert_eq!(parsed.theme.as_deref(), Some("midnight_neon"));
        assert!(parsed.no_follow);
        assert_eq!(
            parsed.record_take.as_deref(),
            Some(Path::new("/tmp/live.take.jsonl"))
        );

        let ctl_quit = Args::try_parse_from(["cadence", "ctl", "quit"]).unwrap();
        assert!(matches!(
            ctl_quit.command,
            Some(Command::Ctl(CtlArgs {
                op: CtlCommand::Quit,
                ..
            }))
        ));

        let mcp_ctl_alias =
            Args::try_parse_from(["cadence", "mcp", "--ctl", "/tmp/live.sock"]).unwrap();
        assert!(matches!(
            mcp_ctl_alias.command,
            Some(Command::Mcp(McpArgs {
                sock: Some(ref p),
                ..
            })) if p == Path::new("/tmp/live.sock")
        ));
    }

    #[test]
    fn audio_device_input_device_and_buffer_size_flags_parse_cleanly() {
        let parsed = Args::try_parse_from([
            "cadence",
            "--audio-device",
            "MacBook Pro Speakers",
            "--input-device",
            "Built-in Microphone",
            "--buffer-size",
            "512",
        ])
        .unwrap();
        assert_eq!(parsed.audio_device.as_deref(), Some("MacBook Pro Speakers"));
        assert_eq!(parsed.input_device.as_deref(), Some("Built-in Microphone"));
        assert_eq!(parsed.buffer_size, Some(512));
        assert!(has_top_level_session_flags(&parsed));

        assert!(Args::try_parse_from(["cadence", "--silent", "--buffer-size", "256"]).is_err());
    }

    #[test]
    fn render_kit_accepts_standalone_synth_preset_and_voices_dir() {
        let synth_only = Args::try_parse_from([
            "cadence",
            "--render-kit",
            "presets/kits/electro.json",
            "--out-synth-preset",
            "presets/kits/electro-synth.json",
        ])
        .unwrap();
        assert!(synth_only.out_samples.is_none());
        assert!(synth_only.out_preset.is_none());
        assert_eq!(
            synth_only.out_synth_preset.as_deref(),
            Some(Path::new("presets/kits/electro-synth.json"))
        );
    }

    #[test]
    fn cli_rejects_mutually_exclusive_flag_combinations() {
        for bad_args in [
            vec!["cadence", "--stdio", "--check"],
            vec!["cadence", "--stdio", "--output", "ignored.json"],
            vec!["cadence", "--write-demo", "ignored.json", "--check"],
            vec![
                "cadence",
                "--write-demo",
                "ignored.json",
                "--script",
                "missing.jsonl",
            ],
            vec![
                "cadence",
                "--write-demo",
                "ignored.json",
                "--render",
                "ignored.wav",
            ],
            vec!["cadence", "--empty", "--project", "foo.json"],
            vec!["cadence", "--empty", "foo.json"],
            vec!["cadence", "--empty", "--import", "foo.rbs"],
            vec!["cadence", "--stdio", "--stems", "stems_dir"],
            vec!["cadence", "--stdio", "--ctl"],
            vec!["cadence", "--write-demo", "a.json", "--stems", "stems_dir"],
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
    fn validate_args_rejects_zero_bars_and_session_flag_detector_covers_all_options() {
        let zero_render =
            Args::try_parse_from(["cadence", "--render", "out.wav", "--bars", "0"]).unwrap();
        assert!(validate_args(&zero_render)
            .unwrap_err()
            .to_string()
            .contains("--bars must be at least 1"));

        let orphan_bars = Args::try_parse_from(["cadence", "--bars", "4"]).unwrap();
        assert!(validate_args(&orphan_bars)
            .unwrap_err()
            .to_string()
            .contains("--bars requires --render or --stems"));

        let valid_render =
            Args::try_parse_from(["cadence", "--render", "out.wav", "--bars", "2"]).unwrap();
        validate_args(&valid_render).unwrap();

        let bare = Args::try_parse_from(["cadence"]).unwrap();
        assert!(!has_top_level_session_flags(&bare));

        for flag_set in [
            vec!["cadence", "--sample-rate", "24000"],
            vec!["cadence", "--take-tail-bars", "4"],
            vec![
                "cadence",
                "--render",
                "out.wav",
                "--render-report",
                "rep.json",
            ],
            vec![
                "cadence",
                "--render-kit",
                "src.json",
                "--out-samples",
                "s",
                "--out-preset",
                "p.json",
                "--out-voices-dir",
                "v",
                "--kit-name",
                "Demo",
            ],
        ] {
            let parsed = Args::try_parse_from(&flag_set).unwrap();
            assert!(
                has_top_level_session_flags(&parsed),
                "expected has_top_level_session_flags == true for {flag_set:?}"
            );
        }
    }
}
