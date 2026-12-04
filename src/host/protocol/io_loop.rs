//! Bounded JSONL line framing and `--script` / `--stdio` streaming request loops.

use super::{
    error_response, execute_host_request_bytes, HostRequestContext, HostRequestOutcome,
    MAX_REQUEST_BYTES,
};
use crate::host::{HeadlessOutcomeHooks, HostSession};
use anyhow::{Context, Result};
use cadence_app::App;
use cadence_engine::audio::AudioRuntime;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, mpsc, Arc};
use std::time::Duration;

const IDLE_TICK: Duration = Duration::from_millis(16);
const STDIO_QUEUE_CAPACITY: usize = 64;

/// Serialize `value` as one compact JSONL line (`\n`-terminated) and flush `writer`.
pub(crate) fn write_json_line<W: Write>(
    writer: &mut W,
    value: &serde_json::Value,
) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, value).map_err(io::Error::other)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[inline]
pub(crate) fn oversized_request_message() -> String {
    format!("JSONL request exceeds {} KiB", MAX_REQUEST_BYTES / 1024)
}

enum OwnedRequestLine {
    Eof,
    Complete(Vec<u8>),
    Oversized,
}

fn default_headless_ear_path() -> PathBuf {
    std::env::temp_dir().join(format!("cadence-ear-{}.wav", std::process::id()))
}

fn default_headless_eye_path() -> PathBuf {
    std::env::temp_dir().join(format!("cadence-eye-{}.png", std::process::id()))
}

struct HeadlessTempGuard {
    ear_path: PathBuf,
    eye_path: PathBuf,
}

impl Drop for HeadlessTempGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.ear_path);
        let _ = std::fs::remove_file(&self.eye_path);
    }
}

/// Read requests from `input` until it ends (or receives `quit`), writing one JSON
/// response per line to `stdout`. Successful requests stay applied when a later one fails.
pub fn process_requests<R: BufRead + Send + 'static, W: Write>(
    app: &mut App,
    input: R,
    stdout: W,
    engine: Option<&mut AudioRuntime>,
) -> Result<()> {
    process_requests_with_take(app, input, stdout, engine, None)
}

/// Variant of [`process_requests`] supporting an explicit `--record-take <path>` journal.
pub fn process_requests_with_take<R: BufRead + Send + 'static, W: Write>(
    app: &mut App,
    input: R,
    stdout: W,
    engine: Option<&mut AudioRuntime>,
    record_take: Option<&Path>,
) -> Result<()> {
    let grooves = app
        .host_io()
        .discover_filter_grooves(&[], app.project_path(), app.config());
    let mut session = HostSession::headless(grooves);
    process_requests_with_session(app, input, stdout, engine, record_take, &mut session)
}

/// Variant of [`process_requests`] driven by an explicit error-accumulating [`HostSession`]
/// so teardown always runs audition stop, live notes off, take sealing, and recovery flush.
pub fn process_requests_with_session<R: BufRead + Send + 'static, W: Write>(
    app: &mut App,
    mut input: R,
    mut stdout: W,
    engine: Option<&mut AudioRuntime>,
    record_take: Option<&Path>,
    session: &mut HostSession,
) -> Result<()> {
    let temp_guard = HeadlessTempGuard {
        ear_path: default_headless_ear_path(),
        eye_path: default_headless_eye_path(),
    };
    let default_ear = temp_guard.ear_path.clone();
    let default_eye = temp_guard.eye_path.clone();
    let tap_busy = Arc::new(AtomicBool::new(false));
    if let Some(take_path) = record_take {
        session.start_take(take_path.to_path_buf(), app)?;
    }
    let mut hooks = HeadlessOutcomeHooks;

    if let Some(audio) = engine {
        let (tx, rx) = mpsc::sync_channel::<io::Result<OwnedRequestLine>>(STDIO_QUEUE_CAPACITY);
        std::thread::Builder::new()
            .name("cadence-stdio-reader".into())
            .spawn(move || {
                let mut line = Vec::with_capacity(MAX_REQUEST_BYTES);
                loop {
                    match read_request_line(&mut input, &mut line) {
                        Ok(RequestLine::Eof) => {
                            let _ = tx.send(Ok(OwnedRequestLine::Eof));
                            break;
                        }
                        Ok(RequestLine::Oversized) => {
                            if tx.send(Ok(OwnedRequestLine::Oversized)).is_err() {
                                break;
                            }
                        }
                        Ok(RequestLine::Complete) => {
                            if tx
                                .send(Ok(OwnedRequestLine::Complete(line.clone())))
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(Err(err));
                            break;
                        }
                    }
                }
            })
            .context("Spawning stdio reader thread")?;
        let mut failed = false;
        let loop_res: Result<()> = (|| {
            loop {
                session
                    .runtime_state
                    .observe_live_engine(app, audio, &mut hooks)?;
                match rx.recv_timeout(IDLE_TICK) {
                    Ok(Ok(OwnedRequestLine::Eof)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        break
                    }
                    Ok(Err(err)) => return Err(err.into()),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Ok(Ok(OwnedRequestLine::Oversized)) => {
                        failed = true;
                        let response =
                            error_response(None, app.revision(), oversized_request_message());
                        write_json_line(&mut stdout, &response)?;
                    }
                    Ok(Ok(OwnedRequestLine::Complete(bytes))) => {
                        if bytes.iter().all(u8::is_ascii_whitespace) {
                            continue;
                        }
                        session
                            .runtime_state
                            .observe_live_engine(app, audio, &mut hooks)?;
                        let mut ctx = HostRequestContext {
                            audio: Some(&mut *audio),
                            runtime_state: &mut session.runtime_state,
                            default_ear_path: default_ear.clone(),
                            default_eye_path: default_eye.clone(),
                            live_tap_busy: Some(&tap_busy),
                            capture_screenshot: None,
                        };
                        let (response, req_failed, quit) =
                            match execute_host_request_bytes(app, &bytes, &mut ctx, &mut hooks) {
                                HostRequestOutcome::Immediate {
                                    response,
                                    failed,
                                    quit,
                                    ..
                                } => (response, failed, quit),
                                HostRequestOutcome::DeferredLiveListen(job) => {
                                    let (resp, err) = job.execute();
                                    (resp, err, false)
                                }
                            };
                        failed |= req_failed;
                        session.sync_recovery(app);
                        write_json_line(&mut stdout, &response)?;
                        if quit {
                            break;
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(err) = loop_res {
            session.record_error(err);
        }
        if failed {
            session.record_error(anyhow::anyhow!(
                "one or more JSONL requests failed; successful requests remain applied"
            ));
        }
        return session.shutdown(app, Some(audio));
    }

    let mut line = Vec::with_capacity(MAX_REQUEST_BYTES);
    let mut failed = false;
    let loop_res: Result<()> = (|| {
        loop {
            let mut quit = false;
            let response = match read_request_line(&mut input, &mut line)? {
                RequestLine::Eof => break,
                RequestLine::Oversized => {
                    failed = true;
                    error_response(None, app.revision(), oversized_request_message())
                }
                RequestLine::Complete if line.iter().all(u8::is_ascii_whitespace) => continue,
                RequestLine::Complete => {
                    let mut ctx = HostRequestContext {
                        audio: None,
                        runtime_state: &mut session.runtime_state,
                        default_ear_path: default_ear.clone(),
                        default_eye_path: default_eye.clone(),
                        live_tap_busy: Some(&tap_busy),
                        capture_screenshot: None,
                    };
                    let (response, req_failed, req_quit) =
                        match execute_host_request_bytes(app, &line, &mut ctx, &mut hooks) {
                            HostRequestOutcome::Immediate {
                                response,
                                failed,
                                quit,
                                ..
                            } => (response, failed, quit),
                            HostRequestOutcome::DeferredLiveListen(job) => {
                                let (resp, err) = job.execute();
                                (resp, err, false)
                            }
                        };
                    failed |= req_failed;
                    quit = req_quit;
                    response
                }
            };
            write_json_line(&mut stdout, &response)?;
            if quit {
                break;
            }
        }
        Ok(())
    })();
    if let Err(err) = loop_res {
        session.record_error(err);
    }
    if failed {
        session.record_error(anyhow::anyhow!(
            "one or more JSONL requests failed; successful requests remain applied"
        ));
    }
    session.shutdown(app, None)
}

pub enum RequestLine {
    Eof,
    Complete,
    Oversized,
}

/// Read one newline-delimited frame bounded to `max_bytes`.
pub fn read_bounded_line<R: BufRead>(
    input: &mut R,
    line: &mut Vec<u8>,
    max_bytes: usize,
    drain_oversized: bool,
) -> io::Result<RequestLine> {
    line.clear();
    let mut saw_bytes = false;
    let mut oversized = false;
    loop {
        let available = input.fill_buf()?;
        if available.is_empty() {
            return Ok(if !saw_bytes {
                RequestLine::Eof
            } else if oversized {
                RequestLine::Oversized
            } else {
                RequestLine::Complete
            });
        }
        saw_bytes = true;
        let newline = available.iter().position(|&byte| byte == b'\n');
        let length = newline.unwrap_or(available.len());
        if !oversized {
            if length <= max_bytes.saturating_sub(line.len()) {
                line.extend_from_slice(&available[..length]);
            } else {
                oversized = true;
                line.clear();
                if !drain_oversized {
                    input.consume(length + usize::from(newline.is_some()));
                    return Ok(RequestLine::Oversized);
                }
            }
        }
        input.consume(length + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(if oversized {
                RequestLine::Oversized
            } else {
                RequestLine::Complete
            });
        }
    }
}

pub fn read_request_line<R: BufRead>(input: &mut R, line: &mut Vec<u8>) -> io::Result<RequestLine> {
    read_bounded_line(input, line, MAX_REQUEST_BYTES, true)
}
