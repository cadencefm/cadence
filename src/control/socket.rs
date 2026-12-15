//! The session's socket, and the thread that takes each client who connects to it.

use super::folder::{self, Held};
use super::peer::{self, Hub};
use super::{Limits, Unopened};
use crate::driver::Client;
use cadence_wire::fault::Fault;
use cadence_wire::reply;
use std::fs;
use std::io::Write;
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// How long the acceptor rests after the system refuses it a client, as it does when
/// the program has as many files open as it may: long enough not to spin, short
/// enough that nobody notices.
const RESPITE: Duration = Duration::from_millis(50);

/// A socket being listened on.
pub struct Listening {
    held: Held,
    stop: Arc<AtomicBool>,
    acceptor: Option<JoinHandle<()>>,
}

impl Listening {
    /// Listens on the socket in `folder`, taking each client who connects while there
    /// is room for one.
    pub fn open(folder: &Path, hub: Hub, limits: Limits) -> Result<Self, Unopened> {
        let held = folder::hold(folder)?;
        let failed = |error: std::io::Error| Unopened::Socket {
            socket: held.socket.clone(),
            error: error.kind(),
        };
        let listener = UnixListener::bind(&held.socket).map_err(failed)?;
        if let Err(error) = folder::private(&held.socket) {
            let refused = failed(error);
            let _ = fs::remove_file(&held.socket);
            return Err(refused);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let acceptor = thread::Builder::new()
            .name("control acceptor".into())
            .spawn(move || accept(&listener, &stopping, &hub, limits));
        let acceptor = match acceptor {
            Ok(acceptor) => acceptor,
            Err(error) => {
                let refused = failed(error);
                let _ = fs::remove_file(&held.socket);
                return Err(refused);
            }
        };
        Ok(Self {
            held,
            stop,
            acceptor: Some(acceptor),
        })
    }

    /// Where the socket is.
    pub fn socket(&self) -> &Path {
        &self.held.socket
    }
}

impl Drop for Listening {
    /// Stops taking clients, removes the socket, and clears the signal guard while
    /// the folder lock is still held. The acceptor is woken by a connection of the
    /// editor's own.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(acceptor) = self.acceptor.take() {
            if UnixStream::connect(&self.held.socket).is_ok() {
                let _ = acceptor.join();
            }
        }
        let _ = fs::remove_file(&self.held.socket);
        super::signal::forget(&self.held.socket);
    }
}

fn accept(listener: &UnixListener, stop: &AtomicBool, hub: &Hub, limits: Limits) {
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        match stream {
            Ok(stream) => admit(stream, hub, limits),
            Err(_) => thread::sleep(RESPITE),
        }
    }
}

/// Serves a client who connected, or tells it there is no room.
fn admit(stream: UnixStream, hub: &Hub, limits: Limits) {
    let _ = stream.set_write_timeout(Some(limits.write_timeout));
    let mut clients = hub.peers.clients();
    clients.retain(|_, peer| !peer.outbox.gone());
    let active = clients.values().filter(|peer| peer.socket).count();
    if active >= limits.clients {
        drop(clients);
        full(stream, limits.clients);
        return;
    }
    let (Ok(input), Ok(ending)) = (stream.try_clone(), stream.try_clone()) else {
        return;
    };
    let hang_up: peer::HangUp = Arc::new(move || {
        let _ = ending.shutdown(Shutdown::Both);
    });
    let client = Client(hub.peers.next());
    if let Ok(peer) = peer::serve(client, input, stream, Some(hang_up), hub.clone(), true) {
        clients.insert(client, peer);
    }
}

/// Greets a client there is no room for, says so, and hangs up. Non-blocking so a
/// peer that never reads cannot stall the acceptor.
fn full(mut stream: UnixStream, clients: usize) {
    let _ = stream.set_nonblocking(true);
    let refused = cadence_wire::Reply::Fault(Fault::Full { clients });
    let said = format!("{}\n{}\n", reply::greeting(), reply::encode(None, &refused));
    let _ = stream.write_all(said.as_bytes());
    let _ = stream.shutdown(Shutdown::Both);
}

/// The socket a client connects to for the session in `folder`.
pub fn address(folder: &Path) -> PathBuf {
    folder::socket(folder)
}
