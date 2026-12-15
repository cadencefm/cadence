//! Scoped flush-to-zero and denormals-are-zero guard for the audio callback thread.
//!
//! Sets the calling thread's hardware floating-point control register to flush subnormal
//! inputs and results to zero for the duration of a callback and restores the prior
//! register state when dropped: `FPCR.FZ` on aarch64, `MXCSR.FTZ | MXCSR.DAZ` on x86-64,
//! and a no-op on other targets.

use std::marker::PhantomData;

/// Keeps flush-to-zero and denormals-are-zero enabled on the current thread until
/// dropped, then restores the floating-point control register to what it held on entry.
///
/// Not `Send`: the floating-point control register is per-thread, so the guard must be
/// dropped on the same thread that entered it.
pub(crate) struct NoDenormals {
    #[cfg(target_arch = "aarch64")]
    previous: u64,
    #[cfg(target_arch = "x86_64")]
    previous: u32,
    _not_send: PhantomData<*mut ()>,
}

#[cfg(target_arch = "aarch64")]
mod arch {
    /// AArch64 `FPCR` bit 24 (`FZ`): flush subnormal inputs and results to zero.
    pub(super) const FZ: u64 = 1 << 24;

    /// Reads `FPCR`, writes `next(previous)` when it differs, and returns `previous`.
    #[inline]
    pub(super) fn update_control(next: impl FnOnce(u64) -> u64) -> u64 {
        let previous: u64;
        // SAFETY: `FPCR` is an unprivileged per-thread control register on aarch64.
        // Reading and writing it touches no memory or stack, preserves condition flags,
        // and only toggles the calling thread's `FZ` mode bit (restored on drop on the
        // same thread because `NoDenormals` is `!Send`). Omitting `nomem` keeps LLVM
        // from reordering memory-touching calls and buffer reads/writes (such as
        // `source.render` and `deliver`) across the control-register update; pure
        // register-only floating-point arithmetic has no data dependency on `FPCR`.
        unsafe {
            core::arch::asm!(
                "mrs {}, fpcr",
                out(reg) previous,
                options(nostack, preserves_flags),
            );
            let updated = next(previous);
            if updated != previous {
                core::arch::asm!(
                    "msr fpcr, {}",
                    in(reg) updated,
                    options(nostack, preserves_flags),
                );
            }
        }
        previous
    }
}

#[cfg(target_arch = "x86_64")]
mod arch {
    /// x86-64 `MXCSR` bit 15 (`FTZ`) and bit 6 (`DAZ`): flush subnormal results and treat
    /// subnormal inputs as zero. Both bits are part of the x86-64 SSE2 baseline.
    pub(super) const FTZ_DAZ: u32 = (1 << 15) | (1 << 6);

    /// Reads `MXCSR`, writes `next(previous)` when it differs, and returns `previous`.
    #[inline]
    pub(super) fn update_control(next: impl FnOnce(u32) -> u32) -> u32 {
        let mut previous: u32 = 0;
        // SAFETY: `stmxcsr` and `ldmxcsr` operate on the unprivileged per-thread SSE2
        // `MXCSR` register (baseline on x86-64) through aligned stack-local `u32`
        // pointers valid for the duration of the instructions. Only the calling thread's
        // `FTZ`/`DAZ` bits are modified and the exact prior register value is restored on
        // drop on the same thread (`NoDenormals` is `!Send`). Omitting `nomem` keeps LLVM
        // from reordering memory-touching calls and buffer reads/writes (such as
        // `source.render` and `deliver`) across the control-register update; pure
        // register-only floating-point arithmetic has no data dependency on `MXCSR`.
        unsafe {
            core::arch::asm!(
                "stmxcsr [{}]",
                in(reg) &mut previous,
                options(nostack, preserves_flags),
            );
            let updated = next(previous);
            if updated != previous {
                core::arch::asm!(
                    "ldmxcsr [{}]",
                    in(reg) &updated,
                    options(nostack, preserves_flags),
                );
            }
        }
        previous
    }
}

impl NoDenormals {
    /// Enables flush-to-zero and denormals-are-zero on this thread until the returned
    /// guard is dropped.
    #[inline]
    pub(crate) fn enter() -> Self {
        #[cfg(target_arch = "aarch64")]
        let previous = arch::update_control(|fpcr| fpcr | arch::FZ);
        #[cfg(target_arch = "x86_64")]
        let previous = arch::update_control(|mxcsr| mxcsr | arch::FTZ_DAZ);
        Self {
            #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
            previous,
            _not_send: PhantomData,
        }
    }
}

impl Drop for NoDenormals {
    #[inline]
    fn drop(&mut self) {
        #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
        {
            let previous = self.previous;
            arch::update_control(|_| previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    #[test]
    fn inside_the_guard_subnormals_flush_to_zero_and_after_it_the_mode_is_restored() {
        use std::hint::black_box;

        let smallest_normal = f32::MIN_POSITIVE;
        let half = 0.5_f32;
        let subnormal = smallest_normal * half;
        assert!(subnormal.is_subnormal() && subnormal != 0.0);

        let before = black_box(black_box(smallest_normal) * black_box(half));
        assert_eq!(before.to_bits(), subnormal.to_bits());

        {
            let _guard = NoDenormals::enter();
            // Flush-to-zero on subnormal result.
            let product = black_box(black_box(smallest_normal) * black_box(half));
            assert_eq!(product, 0.0);
            // Denormals-are-zero on subnormal input.
            let input = black_box(black_box(subnormal) * black_box(1.0_f32));
            assert_eq!(input, 0.0);

            // A nested guard keeps flush-to-zero active when the inner guard drops.
            {
                let _nested = NoDenormals::enter();
                let inner = black_box(black_box(smallest_normal) * black_box(half));
                assert_eq!(inner, 0.0);
            }
            let still_zero = black_box(black_box(smallest_normal) * black_box(half));
            assert_eq!(still_zero, 0.0);
        }

        // Dropping the outer guard restores the previous mode.
        let after = black_box(black_box(smallest_normal) * black_box(half));
        assert_eq!(after.to_bits(), subnormal.to_bits());
    }
}
