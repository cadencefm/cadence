//! A count of what the heap is asked for, so a test can show that a stretch of code
//! asks it for nothing: what runs on the audio thread may neither allocate nor free.
//!
//! Test binaries opt in with [`crate::install_heap_probe!`], which installs [`HeapProbe`]
//! as the binary's `#[global_allocator]`. [`assert_no_heap_operations`] verifies that
//! [`HeapProbe`] is actually active before arming the counter, so forgetting the macro
//! fails loudly instead of silently reporting zero operations.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};

static INSTALLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static COUNT_HEAP: Cell<bool> = const { Cell::new(false) };
    static HEAP_OPS: Cell<usize> = const { Cell::new(0) };
}

/// Global allocator wrapper around [`System`] that counts allocations, reallocations and
/// frees on threads currently inside [`assert_no_heap_operations`].
///
/// Install once per test binary via [`crate::install_heap_probe!`].
pub struct HeapProbe;

fn count_heap() {
    if !INSTALLED.load(Ordering::Relaxed) {
        INSTALLED.store(true, Ordering::Relaxed);
    }
    if COUNT_HEAP.try_with(Cell::get).unwrap_or(false) {
        let _ = HEAP_OPS.try_with(|n| n.set(n.get().saturating_add(1)));
    }
}

unsafe impl GlobalAlloc for HeapProbe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_heap();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_heap();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count_heap();
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_heap();
        unsafe { System.realloc(ptr, layout, size) }
    }
}

/// Runs `run` and fails if it allocated, reallocated or freed anything on the calling
/// thread, returning `run`'s result.
///
/// Panics if [`crate::install_heap_probe!`] has not been invoked in the current test
/// binary.
pub fn assert_no_heap_operations<R>(run: impl FnOnce() -> R) -> R {
    if !INSTALLED.load(Ordering::Relaxed) {
        // Perform one tiny heap allocation before arming the counter. When `HeapProbe`
        // is installed as the global allocator it observes this allocation and flips
        // `INSTALLED`; otherwise `INSTALLED` remains false and we fail loudly.
        let probe = black_box(Box::new(0_u8));
        let _ = black_box(*probe);
        drop(probe);
        assert!(
            INSTALLED.load(Ordering::Relaxed),
            "cadence_testkit::install_heap_probe!() must be invoked in this test binary before calling assert_no_heap_operations"
        );
    }

    struct Guard {
        prev_counting: bool,
        prev_ops: usize,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            let ops = HEAP_OPS.with(Cell::get);
            HEAP_OPS.with(|value| value.set(self.prev_ops.saturating_add(ops)));
            COUNT_HEAP.with(|value| value.set(self.prev_counting));
        }
    }

    let prev_ops = HEAP_OPS.with(|value| value.replace(0));
    let prev_counting = COUNT_HEAP.with(|value| value.replace(true));
    let guard = Guard {
        prev_counting,
        prev_ops,
    };
    let result = run();
    let ops = HEAP_OPS.with(Cell::get);
    drop(guard);
    assert_eq!(ops, 0, "the heap was asked for {ops} operation(s)");
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "install_heap_probe")]
    fn panics_when_global_allocator_probe_is_not_installed() {
        assert_no_heap_operations(|| {});
    }
}
