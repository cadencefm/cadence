//! One client's replies, kept in the order of the lines it sent: the loop answers
//! requests, the reader answers lines that are not requests, and the writer takes
//! each reply once every reply before it has been taken.

use crate::driver::Reply;
use cadence_wire::fault::Fault;
use cadence_wire::Id;
use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Instant;

/// What a client is owed, in its order.
pub struct Outbox {
    queue: Mutex<Queue>,
    /// Signalled whenever the queue changes.
    changed: Condvar,
    /// The most lines a client may have unanswered or answered and unwritten.
    in_flight: NonZeroUsize,
}

struct Queue {
    slots: VecDeque<Slot>,
    /// Screenshots asked for and not yet written: each may hold a whole frame.
    pictures: usize,
    /// The client has sent all it will send.
    read: bool,
    /// Nothing more will be written to the client: it was dropped, or the editor
    /// has stopped.
    dropped: bool,
    /// The loop will answer nothing more.
    stopped: bool,
    /// The writer has written all it will.
    written: bool,
}

struct Slot {
    id: Option<Id>,
    picture: bool,
    reply: Option<Reply>,
}

/// The most screenshots one client may have asked for and not yet been sent.
const PICTURES_IN_FLIGHT: usize = 1;

impl Outbox {
    pub fn new(in_flight: NonZeroUsize) -> Self {
        Self {
            queue: Mutex::new(Queue {
                slots: VecDeque::new(),
                pictures: 0,
                read: false,
                dropped: false,
                stopped: false,
                written: false,
            }),
            changed: Condvar::new(),
            in_flight,
        }
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        // Nothing done while the lock is held can stop part way.
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Holds a place for the reply to a request, once there is room for one: what
    /// holds a client that sends faster than it is answered. False when the client
    /// has been dropped and the request is not to be sent on.
    pub fn expect(&self, id: Option<Id>, picture: bool) -> bool {
        self.hold(Slot {
            id,
            picture,
            reply: None,
        })
    }

    /// Answers a line that is not a request in its place, once there is room. False
    /// when the client has been dropped.
    pub fn refuse(&self, id: Option<Id>, fault: Fault) -> bool {
        let reply = Some(Reply::Told(cadence_wire::Reply::Fault(fault)));
        self.hold(Slot {
            id,
            picture: false,
            reply,
        })
    }

    fn hold(&self, slot: Slot) -> bool {
        let mut queue = self.queue();
        loop {
            if queue.dropped || queue.stopped {
                return false;
            }
            let full = queue.slots.len() >= self.in_flight.get();
            let drawing = slot.picture && queue.pictures >= PICTURES_IN_FLIGHT;
            if !full && !drawing {
                break;
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        queue.pictures += usize::from(slot.picture);
        queue.slots.push_back(slot);
        self.changed.notify_all();
        true
    }

    /// Answers the oldest request not yet answered. Never waits.
    pub fn answer(&self, reply: Reply) {
        let mut queue = self.queue();
        if queue.dropped {
            return;
        }
        let waiting = queue.slots.iter_mut().find(|slot| slot.reply.is_none());
        if let Some(slot) = waiting {
            slot.reply = Some(reply);
            self.changed.notify_all();
        }
    }

    /// The next reply to write, with the id it carries, once it has been answered;
    /// none once there is nothing more to write.
    pub fn next(&self) -> Option<(Option<Id>, Reply)> {
        let mut queue = self.queue();
        loop {
            if queue.dropped {
                return None;
            }
            let front = queue.slots.front().map(|slot| slot.reply.is_some());
            match front {
                Some(true) => break,
                Some(false) if queue.stopped => return None,
                None if queue.read || queue.stopped => return None,
                Some(false) | None => {}
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        let slot = queue.slots.pop_front()?;
        queue.pictures -= usize::from(slot.picture);
        self.changed.notify_all();
        Some((slot.id, slot.reply?))
    }

    /// The client has sent all it will.
    pub fn read(&self) {
        self.queue().read = true;
        self.changed.notify_all();
    }

    /// Nothing more is written to the client, and what it sends is not sent on.
    pub fn drop_client(&self) {
        let mut queue = self.queue();
        queue.dropped = true;
        queue.slots.clear();
        self.changed.notify_all();
    }

    /// The loop answers nothing more: what was answered is written, and the rest is not.
    pub fn stop(&self) {
        self.queue().stopped = true;
        self.changed.notify_all();
    }

    /// The writer has written all it will.
    pub fn written(&self) {
        self.queue().written = true;
        self.changed.notify_all();
    }

    /// Whether the writer has written all it will, waiting for it until `deadline`.
    pub fn flushed(&self, deadline: Instant) -> bool {
        let mut queue = self.queue();
        while !queue.written {
            let now = Instant::now();
            let Some(left) = deadline
                .checked_duration_since(now)
                .filter(|left| !left.is_zero())
            else {
                return false;
            };
            let (next, _) = self
                .changed
                .wait_timeout(queue, left)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            queue = next;
        }
        true
    }

    /// Whether the client is gone: dropped, or done and fully answered.
    pub fn gone(&self) -> bool {
        self.queue().written
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_wire::fault::Fault;
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    fn fault(fault: Fault) -> Reply {
        Reply::Told(cadence_wire::Reply::Fault(fault))
    }

    fn told(reply: Option<(Option<Id>, Reply)>) -> Option<(Option<Id>, cadence_wire::Reply)> {
        reply.and_then(|(id, reply)| match reply {
            Reply::Told(reply) => Some((id, reply)),
            Reply::Drawn { .. } => None,
        })
    }

    fn limit(count: usize) -> NonZeroUsize {
        NonZeroUsize::new(count).expect("positive in_flight")
    }

    #[test]
    fn replies_are_taken_in_the_order_the_lines_came_whoever_answered_first() {
        let outbox = Outbox::new(limit(4));
        assert!(outbox.expect(Some(Id::Number(1)), false));
        assert!(outbox.refuse(Some(Id::Number(2)), Fault::NotAnObject));
        assert!(outbox.expect(Some(Id::Number(3)), false));
        outbox.answer(fault(Fault::Undrawn));
        outbox.answer(fault(Fault::Full { clients: 1 }));
        outbox.read();
        let undrawn = cadence_wire::Reply::Fault(Fault::Undrawn);
        assert_eq!(told(outbox.next()), Some((Some(Id::Number(1)), undrawn)));
        let refused = cadence_wire::Reply::Fault(Fault::NotAnObject);
        assert_eq!(told(outbox.next()), Some((Some(Id::Number(2)), refused)));
        let full = cadence_wire::Reply::Fault(Fault::Full { clients: 1 });
        assert_eq!(told(outbox.next()), Some((Some(Id::Number(3)), full)));
        assert!(outbox.next().is_none());
    }

    #[test]
    fn a_client_waits_for_room_once_its_lines_in_flight_reach_the_bound() {
        let outbox = Arc::new(Outbox::new(limit(2)));
        assert!(outbox.expect(None, true));
        assert!(outbox.expect(None, false));
        let sender = Arc::clone(&outbox);
        let third = thread::spawn(move || sender.expect(None, false));
        thread::sleep(Duration::from_millis(50));
        assert!(!third.is_finished());
        outbox.answer(fault(Fault::Undrawn));
        assert!(outbox.next().is_some());
        assert_eq!(third.join().ok(), Some(true));
    }

    #[test]
    fn a_second_screenshot_waits_for_the_first_to_be_written() {
        let outbox = Arc::new(Outbox::new(limit(16)));
        assert!(outbox.expect(None, true));
        let sender = Arc::clone(&outbox);
        let second = thread::spawn(move || sender.expect(None, true));
        thread::sleep(Duration::from_millis(50));
        assert!(!second.is_finished());
        outbox.drop_client();
        assert_eq!(second.join().ok(), Some(false));
        assert!(outbox.next().is_none());
    }

    #[test]
    fn once_the_loop_stops_what_was_answered_is_written_and_the_rest_is_not() {
        let outbox = Outbox::new(limit(4));
        assert!(outbox.expect(None, false));
        assert!(outbox.expect(None, false));
        outbox.answer(fault(Fault::Undrawn));
        outbox.stop();
        assert!(outbox.next().is_some());
        assert!(outbox.next().is_none());
        assert!(!outbox.expect(None, false));
    }
}
