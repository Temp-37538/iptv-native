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

/// Until the first frame, a window of this thread that maximizes is hidden. It
/// does so without a move until all is `done`.
pub struct Opening(Cell<Hook>);

impl Opening {
    /// To be called before the window is made: zgx shows it at once.
    pub fn in_place() -> Self {
        // SAFETY: a hook on this thread alone, whose procedure is ours.
        Self(Cell::new(unsafe { SetWindowsHookExW(WH_CBT, resizes, 0, GetCurrentThreadId()) }))
    }

    /// Once the window has something to show. From then on it is the user who
    /// maximizes it: hidden again, it would seem to close.
    pub fn show(&self) {
        // SAFETY: the hook `in_place` set, from the same thread; nothing the
        // second time.
        unsafe { UnhookWindowsHookEx(self.0.take()) };
        if let Some(window) = MAXIMIZED.get() {
            set_attribute(window, CLOAK, 0);
        }
    }

    pub fn done(&self) {
        self.show();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{mem::size_of, ptr::null};

    const WS_OVERLAPPEDWINDOW: u32 = 0xCF_0000;
    const SW_SHOWNORMAL: i32 = 1;
    const SW_SHOWMAXIMIZED: i32 = 3;
    /// `DWMWA_CLOAKED`: not 0 while the window is out of sight.
    const CLOAKED: u32 = 14;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            extended: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Window,
            menu: isize,
            module: isize,
            data: *const u8,
        ) -> Window;
        fn ShowWindow(window: Window, how: i32) -> i32;
        fn DestroyWindow(window: Window) -> i32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmGetWindowAttribute(window: Window, attribute: u32, value: *mut u32, size: u32) -> i32;
    }

    fn open() -> Window {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a class of Windows itself, whose name outlives the call.
        let window =
            unsafe { CreateWindowExW(0, class.as_ptr(), null(), WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, 0, 0, 0, null()) };
        assert_ne!(window, 0);
        window
    }

    fn show(window: Window, how: i32) {
        // SAFETY: a window of this thread.
        unsafe { ShowWindow(window, how) };
    }

    fn hidden(window: Window) -> bool {
        let mut cloaked = 0;
        // SAFETY: writes into a local, given with its size.
        let result = unsafe { DwmGetWindowAttribute(window, CLOAKED, &mut cloaked, size_of::<u32>() as u32) };
        assert_eq!(result, 0);
        cloaked != 0
    }

    #[test]
    fn a_window_opened_maximized_waits_for_its_first_frame() {
        let (opening, window) = (Opening::in_place(), open());
        show(window, SW_SHOWMAXIMIZED);
        assert!(hidden(window));
        opening.show();
        assert!(!hidden(window));
        opening.done();
        // SAFETY: a window of this thread.
        unsafe { DestroyWindow(window) };
    }

    #[test]
    fn a_window_maximized_once_open_stays_in_sight() {
        let (opening, window) = (Opening::in_place(), open());
        show(window, SW_SHOWNORMAL);
        opening.show();
        show(window, SW_SHOWMAXIMIZED);
        assert!(!hidden(window));
        opening.done();
        // SAFETY: a window of this thread.
        unsafe { DestroyWindow(window) };
    }
}
