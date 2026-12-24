//! What zgx does not give of the window, asked of Windows itself. All of it on
//! the interface's thread, which owns the window.
use std::cell::Cell;

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn ShowCursor(show: i32) -> i32;
}

/// Windows counts: each call that hides wants one that shows.
#[cfg(windows)]
fn show_cursor(shown: bool) {
    // SAFETY: takes a flag and touches no memory of ours.
    unsafe { ShowCursor(shown.into()) };
}

#[cfg(not(windows))]
fn show_cursor(_shown: bool) {}

#[cfg(windows)]
pub mod libraries;
#[cfg(windows)]
mod moving;
#[cfg(windows)]
mod opening;
#[cfg(windows)]
mod place;
#[cfg(windows)]
pub use {moving::Moving, opening::Opening, place::Place};

/// Elsewhere than on Windows, the application goes on while a window moves.
#[cfg(not(windows))]
pub struct Moving;

#[cfg(not(windows))]
impl Moving {
    pub fn watch(_step: impl Fn() + 'static) -> Self {
        Self
    }
}

/// Elsewhere than on Windows, a maximized window opens as it should.
#[cfg(not(windows))]
pub struct Opening;

#[cfg(not(windows))]
impl Opening {
    pub fn in_place() -> Self {
        Self
    }

    pub fn show(&self) {}

    pub fn done(&self) {}
}

/// Where the window was before the full screen. Elsewhere than on Windows, the
/// system brings it back by itself.
#[cfg(not(windows))]
pub struct Place;

#[cfg(not(windows))]
impl Place {
    pub fn leave() -> Option<Self> {
        None
    }

    pub fn restore(self) {}
}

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
