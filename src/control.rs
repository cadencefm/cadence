//! The connection to control clients: the program's half of the control protocol,
//! which [`cadence_wire`] writes and reads.
//!
//! A client connects to the session's socket, or is whoever started the editor with
//! its standard input and output. Each client is served by threads of its own, so
//! the loop only ever takes requests that have arrived and hands back replies, and
//! never waits on a client. Every figure that holds a client is in [`Limits`].
//!
//! `cadence ctl` and `cadence mcp` are clients, in [`ctl`] and [`mcp`].

pub mod ctl;
#[cfg(unix)]
pub mod dial;
#[cfg(unix)]
mod folder;
mod lines;
pub mod mcp;
mod outbox;
mod peer;
mod picture;
#[cfg(unix)]
mod signal;
#[cfg(unix)]
mod socket;

use crate::driver::{Client, Control, Reach, Reply};
use cadence_wire::Request;
use peer::{Hub, Inbox, Peer};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::{self, Read, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The session's folder when none is named: the user's own, in the runtime folder the
/// system names, else among temporary files.
pub fn default_folder() -> PathBuf {
    #[cfg(unix)]
    return folder::default_here();
    #[cfg(not(unix))]
    std::env::temp_dir().join("cadence")
}

/// What holds the clients, each figure for a reason of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most clients on the socket at once. A client is a script, a terminal or an
    /// agent, so a handful at once is a lot; one more is greeted, told the editor is
    /// full, and hung up on.
    pub clients: usize,
    /// The most lines one client may have sent that are not yet answered and written.
    /// A client that sends more is not read from until it has fewer: what holds a
    /// client that floods. Enough for a script to send a burst ahead of its replies.
    pub in_flight: NonZeroUsize,
    /// How long a reply may take to be taken by a client before the client is
    /// dropped: what keeps a client that does not read its replies from holding
    /// what was answered. It is also how long a closing editor waits for its
    /// clients to take their last replies.
    pub write_timeout: Duration,
}

const DEFAULT_IN_FLIGHT: NonZeroUsize = match NonZeroUsize::new(16) {
    Some(limit) => limit,
    None => panic!("in_flight is positive"),
};

impl Limits {
    /// Eight clients, sixteen lines in flight each, ten seconds to take a reply.
    pub const DEFAULT: Self = Self {
        clients: 8,
        in_flight: DEFAULT_IN_FLIGHT,
        write_timeout: Duration::from_secs(10),
    };
}

/// Why the editor could not be reached as it was asked to be.
#[derive(Debug, PartialEq, Eq)]
pub enum Unopened {
    /// The folder could not be made, read or locked.
    Folder {
        folder: PathBuf,
        error: io::ErrorKind,
    },
    /// The folder is not a folder of the user's own that only the user may access.
    Unsafe { folder: PathBuf },
    /// The socket's path is longer than a socket's address holds.
    TooLong { socket: PathBuf, limit: usize },
    /// Another editor is listening for this session.
    Busy { socket: PathBuf },
    /// Something that is not a socket is where the socket goes.
    Occupied { socket: PathBuf },
    /// The socket could not be made or cleared.
    Socket {
        socket: PathBuf,
        error: io::ErrorKind,
    },
    /// Sockets are not built for this system.
    Unsupported,
    /// A thread could not be started for standard input and output.
    Threads(io::ErrorKind),
}

impl fmt::Display for Unopened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Folder { folder, error } => {
                write!(f, "the session folder {} could not be used: {error}", folder.display())
            }
            Self::Unsafe { folder } => write!(
                f,
                "the session folder {} is not yours alone: it must be owned by you and accessible by nobody else",
                folder.display()
            ),
            Self::TooLong { socket, limit } => write!(
                f,
                "the socket {} is longer than the {limit} bytes a socket's address holds: name a shorter --session-dir",
                socket.display()
            ),
            Self::Busy { socket } => write!(
                f,
                "another editor is listening on {}: quit it, or name another --session-dir",
                socket.display()
            ),
            Self::Occupied { socket } => write!(
                f,
                "{} is in the place of the socket and is not one: move it away",
                socket.display()
            ),
            Self::Socket { socket, error } => {
                write!(f, "the socket {} could not be made: {error}", socket.display())
            }
            Self::Unsupported => write!(f, "this system has no sockets for the editor to listen on"),
            Self::Threads(error) => write!(f, "standard input could not be read: {error}"),
        }
    }
}

/// A client on standard input and output, or a pair that stands for them.
pub struct Stdio {
    pub input: Box<dyn Read + Send>,
    pub output: Box<dyn Write + Send>,
}

impl Stdio {
    /// The program's own standard input and output.
    pub fn standard() -> Self {
        Self {
            input: Box::new(io::stdin()),
            output: Box::new(io::stdout()),
        }
    }
}

/// The clients being served, by the name the loop knows each by.
pub struct Peers {
    clients: Mutex<HashMap<Client, Peer>>,
    next: AtomicU64,
}

impl Peers {
    fn clients(&self) -> MutexGuard<'_, HashMap<Client, Peer>> {
        // Nothing done while the lock is held can stop part way.
        self.clients
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn remove(&self, client: Client) {
        self.clients().remove(&client);
    }
}

/// The editor's connection to its clients.
pub struct Connection {
    requests: Receiver<(Client, Request)>,
    /// Requests taken while waiting, which the next call for requests returns first.
    taken: VecDeque<(Client, Request)>,
    peers: Arc<Peers>,
    wake: Arc<Mutex<Option<peer::Wake>>>,
    limits: Limits,
    #[cfg(unix)]
    socket: Option<socket::Listening>,
}

impl Connection {
    /// Listens on the socket in `folder`, where one is named, and serves `stdio`,
    /// where it is given.
    pub fn open(
        limits: Limits,
        folder: Option<&Path>,
        stdio: Option<Stdio>,
    ) -> Result<Self, Unopened> {
        // No client can have more requests waiting than it has lines in flight, so
        // sending a request on never waits for room.
        let room = (limits.clients + 1) * limits.in_flight.get();
        let (sender, requests) = mpsc::sync_channel(room);
        let wake = Arc::new(Mutex::new(None));
        let inbox = Inbox {
            sender,
            wake: Arc::clone(&wake),
        };
        let peers = Arc::new(Peers {
            clients: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        });
        let hub = Hub {
            inbox,
            peers: Arc::clone(&peers),
            in_flight: limits.in_flight,
        };
        #[cfg(unix)]
        let socket = match folder {
            Some(folder) => Some(socket::Listening::open(folder, hub.clone(), limits)?),
            None => None,
        };
        #[cfg(not(unix))]
        if folder.is_some() {
            return Err(Unopened::Unsupported);
        }
        if let Some(Stdio { input, output }) = stdio {
            let mut clients = peers.clients();
            let client = Client(peers.next());
            let peer = peer::serve(client, input, output, None, hub, false);
            let peer = peer.map_err(|error| Unopened::Threads(error.kind()))?;
            clients.insert(client, peer);
        }
        Ok(Self {
            requests,
            taken: VecDeque::new(),
            peers,
            wake,
            limits,
            #[cfg(unix)]
            socket,
        })
    }

    /// Where the socket clients connect to is, when there is one.
    pub fn socket(&self) -> Option<&Path> {
        #[cfg(unix)]
        return self.socket.as_ref().map(socket::Listening::socket);
        #[cfg(not(unix))]
        None
    }

    /// Has the socket removed if the program is ended by a signal that nothing else
    /// handles, as it is when the connection is dropped. For the program's one
    /// connection: a process guards one socket at a time.
    pub fn guard(&self) {
        #[cfg(unix)]
        if let Some(socket) = self.socket() {
            signal::guard(socket);
        }
    }
}

impl Control for Connection {
    fn requests(&mut self) -> Vec<(Client, Request)> {
        let mut requests: Vec<_> = self.taken.drain(..).collect();
        loop {
            match self.requests.try_recv() {
                Ok(request) => requests.push(request),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return requests,
            }
        }
    }

    fn reply(&mut self, to: Client, reply: Reply) {
        let clients = self.peers.clients();
        if let Some(peer) = clients.get(&to) {
            peer.outbox.answer(reply);
        }
    }

    fn wait(&mut self, at_most: Option<Duration>) -> Reach {
        if !self.taken.is_empty() {
            return Reach::Open;
        }
        let arrived = match at_most {
            Some(at_most) => self.requests.recv_timeout(at_most),
            None => self
                .requests
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        };
        match arrived {
            Ok(request) => {
                self.taken.push_back(request);
                Reach::Open
            }
            Err(RecvTimeoutError::Timeout) => Reach::Open,
            Err(RecvTimeoutError::Disconnected) => Reach::Closed,
        }
    }

    fn on_request(&mut self, wake: Box<dyn Fn() + Send + Sync>) {
        let wake: peer::Wake = Arc::from(wake);
        {
            let mut waking = self
                .wake
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *waking = Some(Arc::clone(&wake));
        }
        if self.taken.is_empty() {
            if let Ok(request) = self.requests.try_recv() {
                self.taken.push_back(request);
            }
        }
        if !self.taken.is_empty() {
            wake();
        }
    }
}

impl Drop for Connection {
    /// Stops taking clients and removes the socket, then lets each client take the
    /// replies it was given, for as long as [`Limits::write_timeout`], and hangs up.
    fn drop(&mut self) {
        #[cfg(unix)]
        drop(self.socket.take());
        let clients: Vec<Peer> = self.peers.clients().drain().map(|(_, peer)| peer).collect();
        for peer in &clients {
            peer.outbox.stop();
        }
        let deadline = Instant::now() + self.limits.write_timeout;
        for peer in &clients {
            peer.outbox.flushed(deadline);
            if let Some(hang_up) = &peer.hang_up {
                hang_up();
            }
        }
    }
}
