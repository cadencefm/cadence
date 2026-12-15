//! One client, served by two threads of its own: one reads its lines and sends its
//! requests to the loop, the other writes its replies in order. Neither is the loop's,
//! so a client that is slow, silent or gone never holds the editor up.

use super::lines::{self, Line};
use super::outbox::Outbox;
use super::picture;
use super::Peers;
use crate::driver::{Client, Reply};
use cadence_wire::fault::Fault;
use cadence_wire::request::{self, Asked, Refused};
use cadence_wire::{reply, Id, Request, MAX_REQUEST_LINE};
use std::io::{self, BufReader, Read, Write};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread;

/// What is called each time a request arrives.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where requests go: to the loop, waking it.
#[derive(Clone)]
pub struct Inbox {
    pub sender: SyncSender<(Client, Request)>,
    pub wake: Arc<Mutex<Option<Wake>>>,
}

impl Inbox {
    /// Sends a request on, and wakes whoever waits for one. False when the loop takes
    /// no more.
    fn send(&self, client: Client, request: Request) -> bool {
        if self.sender.send((client, request)).is_err() {
            return false;
        }
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(wake) = wake {
            wake();
        }
        true
    }
}

/// Ends a client's connection both ways, so that its threads stop.
pub type HangUp = Arc<dyn Fn() + Send + Sync>;

/// A client being served.
pub struct Peer {
    pub outbox: Arc<Outbox>,
    pub hang_up: Option<HangUp>,
    /// Whether this client connected over the session socket (and counts toward the
    /// socket client limit).
    pub socket: bool,
}

/// Where requests go and where active peers are registered.
#[derive(Clone)]
pub struct Hub {
    pub inbox: Inbox,
    pub peers: Arc<Peers>,
    pub in_flight: usize,
}

/// Serves a client reading from `input` and writing to `output`, the greeting first.
pub fn serve(
    client: Client,
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    hang_up: Option<HangUp>,
    hub: Hub,
    socket: bool,
) -> io::Result<Peer> {
    let outbox = Arc::new(Outbox::new(hub.in_flight));
    let writing = Arc::clone(&outbox);
    let ending = hang_up.clone();
    let peers = hub.peers;
    thread::Builder::new()
        .name(format!("control writer {}", client.0))
        .spawn(move || write(client, output, &writing, ending, &peers))?;
    let reading = Arc::clone(&outbox);
    let inbox = hub.inbox;
    let reader = thread::Builder::new()
        .name(format!("control reader {}", client.0))
        .spawn(move || read(client, input, &reading, &inbox));
    if let Err(error) = reader {
        outbox.drop_client();
        if let Some(hang_up) = &hang_up {
            hang_up();
        }
        return Err(error);
    }
    Ok(Peer {
        outbox,
        hang_up,
        socket,
    })
}

/// Reads a client's lines until it ends them or is dropped.
fn read(client: Client, input: impl Read, outbox: &Outbox, inbox: &Inbox) {
    let mut input = BufReader::with_capacity(8 * 1024, input);
    loop {
        let kept = match lines::read(&mut input, MAX_REQUEST_LINE) {
            Ok(Line::End) | Err(_) => break,
            Ok(Line::TooLong) => {
                let limit = MAX_REQUEST_LINE;
                outbox.refuse(None, Fault::LineTooLong { limit })
            }
            Ok(Line::Whole(line)) if line.trim_ascii().is_empty() => true,
            Ok(Line::Whole(line)) => match request::decode(&line) {
                Ok(Asked { id, request }) => {
                    let picture = matches!(request, Request::Screenshot);
                    outbox.expect(id, picture) && inbox.send(client, request)
                }
                Err(Refused { id, fault }) => outbox.refuse(id, fault),
            },
        };
        if !kept {
            break;
        }
    }
    outbox.read();
}

/// Writes the greeting, then each reply in order, until there is nothing more to
/// write or the client cannot be written to. A client that cannot be written to is
/// dropped.
fn write(
    client: Client,
    mut output: impl Write,
    outbox: &Outbox,
    hang_up: Option<HangUp>,
    peers: &Peers,
) {
    let mut fine = say(&mut output, reply::greeting());
    while fine {
        let Some((id, reply)) = outbox.next() else {
            break;
        };
        fine = say(&mut output, told(id.as_ref(), reply));
    }
    if !fine {
        outbox.drop_client();
    }
    if let Some(hang_up) = hang_up {
        hang_up();
    }
    outbox.written();
    peers.remove(client);
}

fn say(output: &mut impl Write, mut line: String) -> bool {
    line.push('\n');
    output
        .write_all(line.as_bytes())
        .and_then(|()| output.flush())
        .is_ok()
}

/// A reply as the line a client reads. A frame is made a PNG here, away from the loop.
fn told(id: Option<&Id>, reply: Reply) -> String {
    let told = match reply {
        Reply::Told(told) => told,
        Reply::Drawn { image, points } => match picture::screenshot(&image, points) {
            Ok(screenshot) => cadence_wire::Reply::Screenshot(screenshot),
            Err(fault) => cadence_wire::Reply::Fault(fault),
        },
    };
    reply::encode(id, &told)
}
