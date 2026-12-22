//! What zgx does not give of the window, asked of Windows itself. All of it on
//! the interface's thread, which owns the window.
use std::cell::Cell;

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetActiveWindow() -> isize;
    fn IsZoomed(window: isize) -> i32;
    fn ShowCursor(show: i32) -> i32;
}

/// Whether the application's window fills the screen above the taskbar.
#[cfg(windows)]
pub fn is_maximized() -> bool {
    // SAFETY: both take and give plain values; no window answers 0.
    unsafe { IsZoomed(GetActiveWindow()) != 0 }
}

/// Windows counts: each call that hides wants one that shows.
#[cfg(windows)]
fn show_cursor(shown: bool) {
    // SAFETY: takes a flag and touches no memory of ours.
    unsafe { ShowCursor(shown.into()) };
}

#[cfg(not(windows))]
pub fn is_maximized() -> bool {
    false
}

#[cfg(not(windows))]
fn show_cursor(_shown: bool) {}

/// The mouse's cursor, shown again at the latest when this is dropped.
#[derive(Default)]
pub struct CursorHider(Cell<bool>);

impl CursorHider {
    pub fn hide(&self, hidden: bool) {
        if self.0.replace(hidden) != hidden {
            show_cursor(!hidden);
        }
    }
}

impl Drop for CursorHider {
    fn drop(&mut self) {
        self.hide(false);
    }
}
