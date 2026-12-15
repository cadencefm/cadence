//! A device buffer kept from frame to frame, made larger when a frame needs more and
//! never smaller.

/// The fewest bytes a buffer is made with: room for a few shapes, and never the
/// empty binding a device refuses.
const SMALLEST: u64 = 4096;

/// A device buffer that only grows.
pub(crate) struct Grown {
    label: &'static str,
    usage: wgpu::BufferUsages,
    buffer: wgpu::Buffer,
}

impl Grown {
    pub(crate) fn new(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
    ) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Self {
            label,
            usage,
            buffer: make(device, label, usage, SMALLEST),
        }
    }

    pub(crate) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    /// Makes room for `bytes`, doubling until there is, and says whether the buffer
    /// was made anew, losing what it held.
    pub(crate) fn fit(&mut self, device: &wgpu::Device, bytes: u64) -> bool {
        if bytes <= self.buffer.size() {
            return false;
        }
        let size = bytes
            .checked_next_power_of_two()
            .unwrap_or(bytes)
            .max(SMALLEST);
        self.buffer = make(device, self.label, self.usage, size);
        true
    }

    /// Writes `bytes` from the buffer's start, making room first, and says whether
    /// the buffer was made anew.
    pub(crate) fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bytes: &[u8],
    ) -> bool {
        let made = self.fit(device, bytes.len() as u64);
        if !bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytes);
        }
        made
    }
}

fn make(
    device: &wgpu::Device,
    label: &'static str,
    usage: wgpu::BufferUsages,
    size: u64,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}
