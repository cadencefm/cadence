//! Per-thread accounting for the engine test binary. Snapshots can nest, and
//! unrelated tests on the same process cannot contaminate a guarded render.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[derive(Clone, Copy)]
struct Traffic {
    operations: usize,
    bytes: isize,
}

thread_local! {
    static TRAFFIC: Cell<Traffic> = const { Cell::new(Traffic { operations: 0, bytes: 0 }) };
}

// The allocator must never allocate or unwind, including during TLS teardown.
// Only differences across a synchronous operation on this thread are meaningful.
fn record(delta: isize) {
    let _ = TRAFFIC.try_with(|counter| {
        let old = counter.get();
        counter.set(Traffic {
            operations: old.operations.wrapping_add(1),
            bytes: old.bytes.wrapping_add(delta),
        });
    });
}

struct CheckedAllocator;
#[global_allocator]
static ALLOCATOR: CheckedAllocator = CheckedAllocator;

// SAFETY: forward each request unchanged to System, counting successful
// changes of ownership without reading or writing the allocation.
unsafe impl GlobalAlloc for CheckedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        record(if p.is_null() {
            0
        } else {
            layout.size() as isize
        });
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        record(if p.is_null() {
            0
        } else {
            layout.size() as isize
        });
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        record(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, size) };
        record(if p.is_null() {
            0
        } else {
            (size as isize).wrapping_sub(layout.size() as isize)
        });
        p
    }
}

pub(crate) fn assert_no_heap_operations(run: impl FnOnce()) {
    let before = TRAFFIC.get();
    run();
    assert_eq!(
        TRAFFIC.get().operations.wrapping_sub(before.operations),
        0,
        "processing/adoption must neither allocate nor free"
    );
}

pub(crate) fn retained<T>(create: impl FnOnce() -> T) -> (T, isize) {
    let before = TRAFFIC.get();
    let value = create();
    (value, TRAFFIC.get().bytes.wrapping_sub(before.bytes))
}

#[test]
fn retained_counts_resize_and_release() {
    let (mut bytes, initial) = retained(|| std::hint::black_box(vec![0_u8; 128]));
    let ((), growth) = retained(|| bytes.resize(512, 1));
    let ((), freed) = retained(|| drop(std::hint::black_box(bytes)));
    assert!(initial >= 128 && growth > 0 && freed < 0);
    assert_eq!(initial + growth + freed, 0);
}

#[test]
#[should_panic(expected = "processing/adoption")]
fn a_temporary_allocation_is_an_operation_even_at_zero_net_bytes() {
    assert_no_heap_operations(|| drop(std::hint::black_box(Box::new(123))));
}
