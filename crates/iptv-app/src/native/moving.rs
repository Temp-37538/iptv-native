//! While the user moves or resizes a window, Windows runs a loop of its own and
//! winit's no longer turns: neither zgx's tasks nor its frames go on. A timer,
//! which that loop does serve, stands in for them.
use std::{
    cell::{Cell, RefCell},
    ptr::null,
    rc::Rc,
};

type Window = isize;
type Hook = isize;

/// `EVENT_SYSTEM_MOVESIZESTART` and `EVENT_SYSTEM_MOVESIZEEND`.
const START: u32 = 0xA;
const END: u32 = 0xB;
/// `USER_TIMER_MINIMUM`, in milliseconds.
const SHORTEST: u32 = 10;
/// `RDW_INTERNALPAINT`: a paint though nothing of the window was uncovered.
const PAINT: u32 = 2;

type OnEvent = unsafe extern "system" fn(Hook, u32, Window, i32, i32, u32, u32);
type OnTimer = unsafe extern "system" fn(Window, u32, usize, u32);
type OnWindow = unsafe extern "system" fn(Window, isize) -> i32;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(
        first: u32,
        last: u32,
        module: isize,
        call: OnEvent,
        process: u32,
        thread: u32,
        flags: u32,
    ) -> Hook;
    fn UnhookWinEvent(hook: Hook) -> i32;
    fn SetTimer(window: Window, id: usize, milliseconds: u32, call: OnTimer) -> usize;
    fn KillTimer(window: Window, id: usize) -> i32;
    fn EnumThreadWindows(thread: u32, call: OnWindow, data: isize) -> i32;
    fn IsWindowVisible(window: Window) -> i32;
    fn RedrawWindow(window: Window, area: *const u8, region: isize, flags: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
}

thread_local! {
    static STEP: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
    static TIMER: Cell<usize> = const { Cell::new(0) };
}

/// Stops when dropped.
pub struct Moving(Hook);

impl Moving {
    /// Calls `step`, then draws the windows, again and again while one of them
    /// is moved or resized.
    pub fn watch(step: impl Fn() + 'static) -> Self {
        STEP.set(Some(Rc::new(step)));
        // SAFETY: a hook on this thread's windows alone, called back from this
        // thread's own message loop.
        Self(unsafe { SetWinEventHook(START, END, 0, changed, GetCurrentProcessId(), GetCurrentThreadId(), 0) })
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        // SAFETY: the hook `watch` set, from the same thread.
        unsafe { UnhookWinEvent(self.0) };
        stop();
        STEP.take();
    }
}

fn stop() {
    let timer = TIMER.take();
    if timer != 0 {
        // SAFETY: a timer of this thread, which `changed` set.
        unsafe { KillTimer(0, timer) };
    }
}

unsafe extern "system" fn changed(_: Hook, event: u32, _: Window, _: i32, _: i32, _: u32, _: u32) {
    stop();
    if event == START {
        // SAFETY: a timer of this thread, with no window.
        TIMER.set(unsafe { SetTimer(0, 0, SHORTEST, tick) });
    }
}

unsafe extern "system" fn tick(_: Window, _: u32, _: usize, _: u32) {
    let step = STEP.with_borrow(Clone::clone);
    if let Some(step) = step {
        step();
    }
    // SAFETY: only asks for paints, which come as messages of their own.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), paint, 0) };
}

unsafe extern "system" fn paint(window: Window, _: isize) -> i32 {
    // SAFETY: a window of this thread, just listed.
    unsafe {
        if IsWindowVisible(window) != 0 {
            RedrawWindow(window, null(), 0, PAINT);
        }
    }
    1
}
