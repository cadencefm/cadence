//! Notices a connected port's device going away, however briefly.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Whether a port's device has been away at any time since the port was connected.
///
/// A controller that is unplugged and plugged straight back in keeps its name and its place in
/// the list of ports, so looking at the list cannot tell. It has still lost its lights, and will
/// never release the keys that were held.
#[derive(Clone, Default)]
pub(super) struct Absence(Arc<AtomicBool>);

impl Absence {
    pub fn noticed(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[cfg(target_os = "macos")]
mod listener {
    use super::Absence;
    use coremidi::{AnyObject, Client, IntegerProperty, Notification, Object, Properties};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

    static WATCHED: Mutex<Vec<(AnyObject, Weak<AtomicBool>)>> = Mutex::new(Vec::new());

    /// The system keeps every listener it is given, so one serves the whole program.
    static LISTENER: LazyLock<Option<Client>> =
        LazyLock::new(|| Client::new_with_notifications("cadence", heard).ok());

    /// Have the system report devices to this thread. In practice it reports to the thread that
    /// opens MIDI first, and only while that thread runs an event loop, so call this before
    /// anything else opens MIDI. Later calls change nothing.
    pub fn listen() {
        LazyLock::force(&LISTENER);
    }

    impl Absence {
        pub fn watch(port: AnyObject) -> Self {
            let absence = Self::default();
            listen();
            let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
            watched.retain(|(_, noticed)| noticed.strong_count() > 0);
            watched.push((port, Arc::downgrade(&absence.0)));
            absence
        }
    }

    /// A device says it has gone and that it is back in the same way, and may have done both by
    /// the time this is told. Either means that it has been away.
    fn heard(change: &Notification) {
        let Notification::PropertyChanged(change) = change else {
            return;
        };
        if change.property_name != "offline" {
            return;
        }
        let watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
        for (port, noticed) in watched.iter() {
            if concerns(&change.object, port) {
                if let Some(noticed) = noticed.upgrade() {
                    noticed.store(true, Ordering::Release);
                }
            }
        }
    }

    /// Whether `port` belongs to what changed. A device answers for all its ports.
    fn concerns(changed: &AnyObject, port: &AnyObject) -> bool {
        match changed {
            AnyObject::Device(_) | AnyObject::Entity(_) => {
                hardware(changed.as_ref()) == hardware(port.as_ref())
            }
            _ => changed == port,
        }
    }

    /// The make, the model and the USB socket, which a port has from its device. The socket tells
    /// two controllers of the same kind apart.
    fn hardware(object: &Object) -> (Option<String>, Option<String>, Option<i32>) {
        (
            object.get_property(&Properties::manufacturer()).ok(),
            object.get_property(&Properties::model()).ok(),
            object
                .get_property(&IntegerProperty::new("USBLocationID"))
                .ok(),
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn twins_and_unnamed_ports_are_not_taken_for_each_other() {
            let _turn = crate::midi::take_turns();
            let client = Client::new("cadence-test hardware").unwrap();
            let port = |make: Option<&str>, socket: Option<i32>| {
                let port = client.virtual_source("cadence-test hardware").unwrap();
                if let Some(make) = make {
                    port.set_property(&Properties::manufacturer(), make)
                        .unwrap();
                    port.set_property(&Properties::model(), make).unwrap();
                }
                if let Some(socket) = socket {
                    port.set_property(&IntegerProperty::new("USBLocationID"), socket)
                        .unwrap();
                }
                hardware(&port)
            };
            let keys = port(Some("Keys"), Some(1));
            assert_eq!(keys, port(Some("Keys"), Some(1)));
            assert_ne!(keys, port(Some("Keys"), Some(2)));
            assert_ne!(keys, port(Some("Pads"), None));
            assert_ne!(keys, port(None, None));
            // The system's own network device has a make, and it is blank.
            assert_ne!(port(None, None), port(Some(""), None));
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) use listener::listen;

/// Only macOS reports its devices.
#[cfg(not(target_os = "macos"))]
pub(super) fn listen() {}
