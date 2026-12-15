//! The graphics device: made, watched while it works, and known when it is lost.

use crate::{Fault, Unavailable};
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// A device and its queue, with what it says when it fails.
pub(crate) struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Set by the device when it is lost.
    lost: Arc<AtomicBool>,
    /// What the device refused outside a frame, until a frame reports it.
    stray: Arc<Mutex<Option<Fault>>>,
}

impl Gpu {
    /// Opens a device on the adapter best suited to drawing a user interface, one
    /// that can draw to `surface` where there is one.
    pub(crate) fn new(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, Unavailable> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            // A user interface is light work, and the integrated adapter does it
            // without waking a discrete one.
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: surface,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|why| Unavailable::NoAdapter(why.to_string()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("cadence"),
            // What the adapter offers is always within what it can give.
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .map_err(|why| Unavailable::NoDevice(why.to_string()))?;

        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Release));
        let stray = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&stray);
        device.on_uncaptured_error(Arc::new(move |error| {
            let mut held = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            held.get_or_insert_with(|| Fault::from(error));
        }));
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            lost,
            stray,
        })
    }

    pub(crate) fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    pub(crate) fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    pub(crate) fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub(crate) fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Whether the device has been lost, and everything made on it with it.
    pub(crate) fn is_lost(&self) -> bool {
        // Polling lets a loss the device has noticed reach its callback.
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.lost.load(Ordering::Acquire)
    }

    /// The most pixels a texture of this device spans across or down.
    pub(crate) fn largest(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// Starts listening for what the device refuses, until [`Watch::verdict`].
    pub(crate) fn watch(&self) -> Watch {
        Watch {
            memory: self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            internal: self.device.push_error_scope(wgpu::ErrorFilter::Internal),
            validation: self.device.push_error_scope(wgpu::ErrorFilter::Validation),
            stray: Arc::clone(&self.stray),
        }
    }

    /// Ends the device's life, as a lost device's ends.
    #[cfg(test)]
    pub(crate) fn lose(&self) {
        self.device.destroy();
    }
}

/// Listens for what the device refuses while a piece of work is recorded.
pub(crate) struct Watch {
    memory: wgpu::ErrorScopeGuard,
    internal: wgpu::ErrorScopeGuard,
    validation: wgpu::ErrorScopeGuard,
    stray: Arc<Mutex<Option<Fault>>>,
}

impl Watch {
    /// The first thing the device refused since the watch began, or anything it
    /// refused unwatched before.
    pub(crate) fn verdict(self) -> Result<(), Fault> {
        let mut refused = None;
        // Scopes end in the reverse of the order they began in.
        for scope in [self.validation, self.internal, self.memory] {
            if let Some(error) = settled(scope.pop()) {
                refused.get_or_insert(Fault::from(error));
            }
        }
        let stray = self
            .stray
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        match stray.or(refused) {
            Some(fault) => Err(fault),
            None => Ok(()),
        }
    }
}

/// What a future gives, at once where it is ready, as a scope's verdict is on a
/// native device, and by waiting for it where it is not.
fn settled<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => pollster::block_on(future),
    }
}

impl From<wgpu::Error> for Fault {
    fn from(error: wgpu::Error) -> Self {
        match error {
            wgpu::Error::OutOfMemory { .. } => Self::OutOfMemory,
            wgpu::Error::Validation { description, .. } => Self::Refused(description),
            wgpu::Error::Internal { description, .. } => Self::Refused(description),
        }
    }
}
