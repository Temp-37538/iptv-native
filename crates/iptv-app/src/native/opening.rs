//! The window left maximized opens in place. As it plays its opening, Windows
//! draws such a window, which has no frame of its own, too high and too tall:
//! the application seemed to be flattened from the top once it was over. Shown
//! at once instead, it would be white until its first frame, so it waits for it.
use super::place::{NO_TRANSITIONS, set_attribute};
use std::cell::Cell;

type Window = isize;
type Hook = isize;

const WH_CBT: i32 = 5;
/// `HCBT_MINMAX`: a window is about to be maximized, or minimized.
const RESIZES: i32 = 1;
const SHOW_MAXIMIZED: isize = 3;
/// `DWMWA_CLOAK`: out of sight, though Windows holds it for shown.
const CLOAK: u32 = 13;

type OnEvent = unsafe extern "system" fn(i32, Window, isize) -> isize;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowsHookExW(kind: i32, call: OnEvent, module: isize, thread: u32) -> Hook;
    fn UnhookWindowsHookEx(hook: Hook) -> i32;
    fn CallNextHookEx(hook: Hook, code: i32, window: Window, detail: isize) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

thread_local! {
    static MAXIMIZED: Cell<Option<Window>> = const { Cell::new(None) };
}

/// Until it is `done`, this thread's windows maximize without a move.
pub struct Opening(Hook);

impl Opening {
    /// To be called before the window is made: zgx shows it at once.
    pub fn in_place() -> Self {
        // SAFETY: a hook on this thread alone, whose procedure is ours.
        Self(unsafe { SetWindowsHookExW(WH_CBT, resizes, 0, GetCurrentThreadId()) })
    }

    /// Once the window has something to show.
    pub fn show(&self) {
        if let Some(window) = MAXIMIZED.get() {
            set_attribute(window, CLOAK, 0);
        }
    }

    pub fn done(&self) {
        self.show();
        // SAFETY: the hook `in_place` set, from the same thread.
        unsafe { UnhookWindowsHookEx(self.0) };
        if let Some(window) = MAXIMIZED.take() {
            set_attribute(window, NO_TRANSITIONS, 0);
        }
    }
}

unsafe extern "system" fn resizes(code: i32, window: Window, detail: isize) -> isize {
    if code == RESIZES && detail & 0xffff == SHOW_MAXIMIZED {
        set_attribute(window, NO_TRANSITIONS, 1);
        if MAXIMIZED.get().is_none() {
            set_attribute(window, CLOAK, 1);
        }
        MAXIMIZED.set(Some(window));
    }
    // SAFETY: forwards what Windows gave to the next procedure.
    unsafe { CallNextHookEx(0, code, window, detail) }
}
