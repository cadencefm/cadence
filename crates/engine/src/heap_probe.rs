//! A count of what the heap is asked for, so a test can show that a stretch of code
//! asks it for nothing: what runs on the audio thread may neither allocate nor free.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static COUNT_HEAP: Cell<bool> = const { Cell::new(false) };
    static HEAP_OPS: Cell<usize> = const { Cell::new(0) };
}

struct CheckedAllocator;
#[global_allocator]
static ALLOCATOR: CheckedAllocator = CheckedAllocator;

fn count_heap() {
    if COUNT_HEAP.try_with(Cell::get).unwrap_or(false) {
        let _ = HEAP_OPS.try_with(|n| n.set(n.get() + 1));
    }
}

unsafe impl GlobalAlloc for CheckedAllocator {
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

/// Runs `run` and fails if it allocated or freed anything. Only the calling thread is
/// counted.
pub(crate) fn assert_no_heap_operations(run: impl FnOnce()) {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            COUNT_HEAP.with(|value| value.set(false));
        }
    }
    HEAP_OPS.with(|value| value.set(0));
    COUNT_HEAP.with(|value| value.set(true));
    let guard = Guard;
    run();
    drop(guard);
    assert_eq!(
        HEAP_OPS.with(Cell::get),
        0,
        "the heap was asked for something"
    );
}
