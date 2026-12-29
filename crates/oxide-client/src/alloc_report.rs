//! The last word of a process that runs out of memory. When an allocation fails, Rust's
//! handler prints its size and aborts: no panic and no backtrace, whatever `RUST_BACKTRACE`
//! says, so a player's log tells how much was asked for and nothing of where. This
//! allocator hands every request to the one beneath it, and when one fails it first writes to
//! the log what asked for it: the thread, and the stack. On Windows each frame is also
//! given as a place in the executable, which the build's `.pdb` names even where the
//! player has none: `llvm-symbolizer --obj=oxide-client.exe 0x140000000+<offset>`.

use std::{
    alloc::{GlobalAlloc, Layout},
    cell::Cell,
    fmt::Write as _,
};

/// mimalloc, for the system's allocators take a lock to free what another thread made. The
/// threads that load the world run behind the game's, and one that lost its core in there
/// kept the game waiting for milliseconds.
#[cfg(not(target_arch = "wasm32"))]
static BENEATH: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(target_arch = "wasm32")]
static BENEATH: std::alloc::System = std::alloc::System;

/// How many times this thread has asked for memory, for the tests of what must not.
#[cfg(test)]
pub fn asked() -> u64 {
    ASKED.with(Cell::get)
}

#[cfg(test)]
thread_local! {
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

/// Counts a request, in the tests alone.
#[inline(always)]
fn count() {
    #[cfg(test)]
    let _ = ASKED.try_with(|asked| asked.set(asked.get() + 1));
}

/// The allocator beneath, telling of a request it cannot meet.
pub struct Reporting;

// Forwards to the allocator beneath; only a null it gives back is looked at.
unsafe impl GlobalAlloc for Reporting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        let at = unsafe { BENEATH.alloc(layout) };
        if at.is_null() {
            failed(layout.size());
        }
        at
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        let at = unsafe { BENEATH.alloc_zeroed(layout) };
        if at.is_null() {
            failed(layout.size());
        }
        at
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        let at = unsafe { BENEATH.realloc(ptr, layout, size) };
        if at.is_null() {
            failed(size);
        }
        at
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { BENEATH.dealloc(ptr, layout) }
    }
}

thread_local! {
    /// Whether this thread is writing a report: what that allocates is not reported again.
    static REPORTING: Cell<bool> = const { Cell::new(false) };
}

/// Writes to the log what is known of a request for `size` bytes that failed. The caller
/// then gives the null back, and Rust's handler aborts as it would have.
pub fn failed(size: usize) {
    if REPORTING.try_with(|on| on.replace(true)).unwrap_or(true) {
        return;
    }
    eprintln!("{}", report(size));
    let _ = REPORTING.try_with(|on| on.set(false));
}

/// What `failed` writes.
fn report(size: usize) -> String {
    let thread = std::thread::current();
    let mut text = format!(
        "Oxide {} could not allocate {size} bytes on thread {:?}. It was asked for here:\n",
        env!("CARGO_PKG_VERSION"),
        thread.name().unwrap_or("unnamed"),
    );
    #[cfg(windows)]
    for (index, frame) in windows::frames().iter().enumerate() {
        let _ = writeln!(text, "  {index:2}: {frame}");
    }
    let _ = write!(text, "{}", std::backtrace::Backtrace::force_capture());
    text
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn RtlCaptureStackBackTrace(
            skip: u32,
            count: u32,
            frames: *mut *mut c_void,
            hash: *mut u32,
        ) -> u16;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }

    /// The return addresses on this thread's stack, as places in the executable where they
    /// are in it.
    pub fn frames() -> Vec<String> {
        // Older Windows take no more than 62 frames at once.
        let mut frames = [std::ptr::null_mut(); 62];
        let count =
            unsafe { RtlCaptureStackBackTrace(0, 62, frames.as_mut_ptr(), std::ptr::null_mut()) };
        let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
        let size = image_size(base);
        frames[..usize::from(count)]
            .iter()
            .map(|&frame| {
                let address = frame as usize;
                match address.checked_sub(base) {
                    Some(offset) if offset < size => format!("oxide-client.exe+{offset:#x}"),
                    _ => format!("{address:#x}"),
                }
            })
            .collect()
    }

    /// How much of the address space the executable loaded at `base` takes: its PE
    /// header's `SizeOfImage`.
    fn image_size(base: usize) -> usize {
        if base == 0 {
            return 0;
        }
        // The DOS header gives where the PE header is; past its signature (4 bytes) and file
        // header (20), the optional header has SizeOfImage 56 bytes in.
        unsafe {
            let pe = base + std::ptr::read_unaligned((base + 0x3c) as *const u32) as usize;
            std::ptr::read_unaligned((pe + 0x18 + 0x38) as *const u32) as usize
        }
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::{GlobalAlloc, Layout};

    /// A request that cannot be met comes back null, as it would without the report,
    /// and the report says how much and where.
    #[test]
    fn a_request_that_fails_is_reported_and_still_fails() {
        let layout = Layout::from_size_align(isize::MAX as usize / 2, 1).unwrap();
        let at = unsafe { super::Reporting.alloc(layout) };
        assert!(at.is_null());
        let report = super::report(51_539_607_552);
        assert!(
            report.contains("could not allocate 51539607552 bytes"),
            "{report}"
        );
        #[cfg(windows)]
        assert!(report.contains("oxide-client.exe+0x"), "{report}");
    }
}
