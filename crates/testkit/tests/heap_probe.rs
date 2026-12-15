use cadence_testkit::heap_probe::assert_no_heap_operations;
use std::hint::{black_box, spin_loop};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

cadence_testkit::install_heap_probe!();

#[test]
fn passes_when_no_heap_operations_occur_and_returns_value() {
    let value = assert_no_heap_operations(|| {
        let mut sum = 0_u64;
        for i in 1..=16 {
            sum += black_box(i);
        }
        sum
    });
    assert_eq!(value, 136);
}

#[test]
#[should_panic(expected = "the heap was asked for")]
fn detects_heap_allocation() {
    let _boxed = assert_no_heap_operations(|| black_box(Box::new(42_u64)));
}

#[test]
#[should_panic(expected = "the heap was asked for")]
fn detects_zeroed_heap_allocation() {
    let _buf = assert_no_heap_operations(|| black_box(vec![0_u8; 256]));
}

#[test]
#[should_panic(expected = "the heap was asked for")]
fn detects_heap_deallocation() {
    let boxed = Box::new([1_u64; 16]);
    assert_no_heap_operations(|| {
        drop(black_box(boxed));
    });
}

#[test]
#[should_panic(expected = "the heap was asked for")]
fn detects_heap_reallocation() {
    let mut vec = Vec::with_capacity(4);
    vec.extend_from_slice(&[1_u32, 2, 3, 4]);
    assert_no_heap_operations(|| {
        vec.push(black_box(5));
    });
    drop(vec);
}

#[test]
fn ignores_allocations_on_other_threads() {
    let start = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let start_bg = Arc::clone(&start);
    let done_bg = Arc::clone(&done);

    let worker = thread::spawn(move || {
        while !start_bg.load(Ordering::Acquire) {
            spin_loop();
        }
        let mut items = Vec::new();
        for i in 0..64_u32 {
            items.push(Box::new(black_box(i)));
        }
        black_box(items);
        done_bg.store(true, Ordering::Release);
    });

    assert_no_heap_operations(|| {
        start.store(true, Ordering::Release);
        while !done.load(Ordering::Acquire) {
            spin_loop();
        }
    });
    worker.join().unwrap();
}

#[test]
fn restores_counting_state_after_panic_inside_closure() {
    let caught = catch_unwind(AssertUnwindSafe(|| {
        assert_no_heap_operations(|| {
            panic!("boom");
        });
    }));
    assert!(caught.is_err());

    // Allocations after an unwound probe must not leave counting armed, and a
    // subsequent zero-heap section must still pass cleanly.
    let outside = black_box(Box::new(9_u32));
    drop(outside);
    let answer = assert_no_heap_operations(|| black_box(7_u32) * 6);
    assert_eq!(answer, 42);
}

#[test]
#[should_panic(expected = "the heap was asked for")]
fn nested_probes_preserve_outer_counting() {
    assert_no_heap_operations(|| {
        assert_no_heap_operations(|| {
            let _ = black_box(1_u32 + 2);
        });
        // Allocation after an inner probe finishes must still fail the outer probe.
        let leaked_into_outer = black_box(Box::new(1_u32));
        drop(leaked_into_outer);
    });
}

#[test]
#[should_panic(expected = "the heap was asked for")]
fn nested_zero_heap_probe_preserves_prior_outer_operations() {
    let allocated = assert_no_heap_operations(|| {
        let allocated = black_box(Box::new(1_u32));
        assert_no_heap_operations(|| {
            let _ = black_box(2_u32 + 3);
        });
        allocated
    });
    drop(black_box(allocated));
}
