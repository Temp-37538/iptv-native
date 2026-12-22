//! Keeps the screen on while something plays. mpv does it for a window of its
//! own, not for a picture drawn in ours.

/// Lets the screen sleep again when dropped. For the thread that made it:
/// Windows ties the request to it.
pub struct Awake;

impl Awake {
    #[cfg(windows)]
    pub fn keep(&self, on: bool) {
        const CONTINUOUS: u32 = 0x8000_0000;
        const SYSTEM_REQUIRED: u32 = 1;
        const DISPLAY_REQUIRED: u32 = 2;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetThreadExecutionState(flags: u32) -> u32;
        }
        let wanted = if on { SYSTEM_REQUIRED | DISPLAY_REQUIRED } else { 0 };
        // SAFETY: takes flags and touches no memory of ours.
        unsafe { SetThreadExecutionState(CONTINUOUS | wanted) };
    }

    #[cfg(not(windows))]
    pub fn keep(&self, _on: bool) {}
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.keep(false);
    }
}
