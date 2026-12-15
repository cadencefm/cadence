//! The socket removed when the program is ended by a signal.
//!
//! A program ended by a hang-up, an interrupt, a quit or a terminate signal does not
//! unwind, so the socket would be left behind. Where nothing else handles one of those
//! signals, a handler removes the socket and then ends the program as the signal
//! would have: it is put back as it was and raised again. Removing a file and raising
//! a signal are among the few things a handler may soundly do.

use std::ffi::{c_char, c_int, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

/// The socket to remove, as the system names a path; null when there is none.
static SOCKET: AtomicPtr<c_char> = AtomicPtr::new(ptr::null_mut());

/// The signals that end a program, which a handler can catch.
const ENDING: [c_int; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];

/// Has `socket` removed when the program is ended by one of the signals nothing else
/// handles. One socket is guarded at a time: the last one named.
pub fn guard(socket: &Path) {
    let Ok(path) = CString::new(socket.as_os_str().as_bytes()) else {
        return;
    };
    // Never freed: a handler may be reading the old path while it is replaced.
    SOCKET.store(path.into_raw(), Ordering::SeqCst);
    for signal in ENDING {
        // SAFETY: `sigaction` is given a zeroed structure to fill and a handler that
        // only reads an atomic, removes a file and raises a signal, all of which may
        // be done in a handler.
        unsafe {
            let mut current: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, ptr::null(), &mut current) != 0 {
                continue;
            }
            if current.sa_sigaction != libc::SIG_DFL {
                continue;
            }
            let mut ours: libc::sigaction = std::mem::zeroed();
            ours.sa_sigaction = removed as extern "C" fn(c_int) as libc::sighandler_t;
            ours.sa_flags = libc::SA_RESETHAND;
            libc::sigemptyset(&mut ours.sa_mask);
            libc::sigaction(signal, &ours, ptr::null_mut());
        }
    }
}

/// No socket is removed by a signal any more: it has been removed already.
pub fn forget(socket: &Path) {
    let current = SOCKET.load(Ordering::SeqCst);
    if current.is_null() {
        return;
    }
    // SAFETY: a pointer stored here came from `CString::into_raw` and is never freed.
    let named = unsafe { std::ffi::CStr::from_ptr(current) };
    if named.to_bytes() == socket.as_os_str().as_bytes() {
        let _ =
            SOCKET.compare_exchange(current, ptr::null_mut(), Ordering::SeqCst, Ordering::SeqCst);
    }
}

extern "C" fn removed(signal: c_int) {
    let socket = SOCKET.swap(ptr::null_mut(), Ordering::SeqCst);
    // SAFETY: `unlink` and `raise` may be called in a handler, and the path is a
    // string that is never freed. The handler was put back to the default as it was
    // entered, so raising the signal again ends the program as it would have.
    unsafe {
        if !socket.is_null() {
            libc::unlink(socket);
        }
        libc::raise(signal);
    }
}
