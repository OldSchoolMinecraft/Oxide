//! The threads that load the world: how many there are, and their place behind the game's own.

/// How many threads each stage of loading a chunk has. The stages feed one another, so they
/// are seldom all at work; with more threads the world loads sooner and the game stutters.
pub fn crew() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    (cores / 3).clamp(1, 6)
}

/// Puts the calling thread behind the game's own: it takes what time they leave.
pub fn step_back() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        const PRIO_PROCESS: i32 = 0;
        const BEHIND: i32 = 10;
        // SAFETY: the call takes no pointers. On Linux a `who` of 0 is the calling thread alone.
        unsafe {
            setpriority(PRIO_PROCESS, 0, BEHIND);
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        // SAFETY: the calls take the calling thread's own pseudo handle and no pointers.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }
}
