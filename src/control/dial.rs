//! A client's end of the session's socket: connects, checks the greeting, and asks.

use super::lines::{self, Line};
use super::socket;
use cadence_wire::reply::{self, Answer, Unheard};
use cadence_wire::{request, Id, Reply, Request, MAX_REPLY_LINE};
use std::fmt;
use std::io::{self, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a client waits for the editor to answer before it gives up: long enough
/// for the largest screenshot to be drawn and made a PNG.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// A connection to an editor that has greeted it.
pub struct Dialed {
    output: UnixStream,
    input: BufReader<UnixStream>,
    /// The id the next request carries.
    next: i64,
}

/// Why an editor could not be asked.
#[derive(Debug, PartialEq, Eq)]
pub enum Undialed {
    /// The socket's path is longer than a socket's address holds.
    TooLong { socket: PathBuf, limit: usize },
    /// No editor is listening for the session.
    NoEditor { socket: PathBuf },
    /// The connection failed.
    Io(io::ErrorKind),
    /// The editor ended the connection.
    Ended,
    /// The editor said something the protocol does not say.
    Unheard(Unheard),
    /// The editor answered a request other than the one asked.
    Unexpected,
}

impl fmt::Display for Undialed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { socket, limit } => write!(
                f,
                "the socket {} is longer than the {limit} bytes a socket's address holds: name a shorter --session-dir",
                socket.display()
            ),
            Self::NoEditor { socket } => write!(
                f,
                "no editor is listening on {}: start one with --ctl, or name its --session-dir",
                socket.display()
            ),
            Self::Io(error) => write!(f, "the connection to the editor failed: {error}"),
            Self::Ended => write!(f, "the editor ended the connection"),
            Self::Unheard(Unheard::Malformed) => {
                write!(f, "the editor said something that is not the protocol")
            }
            Self::Unheard(Unheard::Version { protocol, version }) => write!(
                f,
                "the editor speaks {protocol} version {version}, and this client version {}",
                reply::VERSION
            ),
            Self::Unexpected => write!(f, "the editor answered a request that was not asked"),
        }
    }
}

impl Dialed {
    /// Connects to the editor of the session in `folder` and reads its greeting.
    pub fn dial(folder: &Path) -> Result<Self, Undialed> {
        let socket = socket::address(folder);
        if socket.as_os_str().len() > super::folder::MAX_SOCKET_PATH {
            let limit = super::folder::MAX_SOCKET_PATH;
            return Err(Undialed::TooLong { socket, limit });
        }
        let output = UnixStream::connect(&socket).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                Undialed::NoEditor { socket }
            }
            kind => Undialed::Io(kind),
        })?;
        let failed = |error: io::Error| Undialed::Io(error.kind());
        output.set_read_timeout(Some(PATIENCE)).map_err(failed)?;
        output.set_write_timeout(Some(PATIENCE)).map_err(failed)?;
        let input = BufReader::new(output.try_clone().map_err(failed)?);
        let mut dialed = Self {
            output,
            input,
            next: 1,
        };
        let greeting = dialed.line()?;
        reply::greeted(&greeting).map_err(Undialed::Unheard)?;
        Ok(dialed)
    }

    /// The editor's reply to one request.
    pub fn ask(&mut self, asked: &Request) -> Result<Reply, Undialed> {
        let id = Id::Number(self.next);
        self.next += 1;
        let mut line = request::encode(Some(&id), asked);
        line.push('\n');
        let sent = self
            .output
            .write_all(line.as_bytes())
            .and_then(|()| self.output.flush());
        if let Err(error) = sent {
            if matches!(
                error.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
            ) {
                if let Ok(heard) = self.line() {
                    if let Ok(Answer {
                        reply: reply @ Reply::Fault(_),
                        ..
                    }) = reply::decode(&heard)
                    {
                        return Ok(reply);
                    }
                }
            }
            return Err(Undialed::Io(error.kind()));
        }
        let heard = self.line()?;
        let Answer {
            id: answered,
            reply,
        } = reply::decode(&heard).map_err(Undialed::Unheard)?;
        match (answered, &reply) {
            (Some(answered), _) if answered == id => Ok(reply),
            // A fault for a line whose id could not be read carries none.
            (None, Reply::Fault(_)) => Ok(reply),
            _ => Err(Undialed::Unexpected),
        }
    }

    fn line(&mut self) -> Result<Vec<u8>, Undialed> {
        match lines::read(&mut self.input, MAX_REPLY_LINE) {
            Ok(Line::Whole(line)) => Ok(line),
            Ok(Line::TooLong) => Err(Undialed::Unheard(Unheard::Malformed)),
            Ok(Line::End) => Err(Undialed::Ended),
            Err(error) => Err(Undialed::Io(error.kind())),
        }
    }
}
