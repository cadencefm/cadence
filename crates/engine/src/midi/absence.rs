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
    use coremidi::{AnyObject, Client, Notification, Object, Properties};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

    static WATCHED: Mutex<Vec<(AnyObject, Weak<AtomicBool>)>> = Mutex::new(Vec::new());

    /// The system keeps every listener it is given, so one serves the whole program. It hears
    /// something only while the thread that first opened MIDI runs an event loop, as the
    /// editor's does.
    static LISTENER: LazyLock<Option<Client>> =
        LazyLock::new(|| Client::new_with_notifications("cadence", heard).ok());

    impl Absence {
        pub fn watch(port: AnyObject) -> Self {
            let absence = Self::default();
            LazyLock::force(&LISTENER);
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

    /// Whether `port` belongs to what changed. A device answers for all its ports, and they
    /// share its make and model.
    fn concerns(changed: &AnyObject, port: &AnyObject) -> bool {
        match changed {
            AnyObject::Device(_) | AnyObject::Entity(_) => {
                let (changed, port): (&Object, &Object) = (changed.as_ref(), port.as_ref());
                [Properties::manufacturer(), Properties::model()]
                    .iter()
                    .all(|property| {
                        let known = |object: &Object| object.get_property::<String>(property).ok();
                        known(changed)
                            .zip(known(port))
                            .is_none_or(|(changed, port)| changed == port)
                    })
            }
            _ => changed == port,
        }
    }
}
