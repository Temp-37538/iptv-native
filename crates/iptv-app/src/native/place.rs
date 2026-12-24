//! The window's place around a full screen: a maximized window goes there in
//! one step, without shrinking first, and comes back maximized. While there,
//! its edges are no longer handles to resize it.
use std::mem::size_of;

type Window = isize;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// `WINDOWPLACEMENT`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Placement {
    length: u32,
    flags: u32,
    show: u32,
    minimized: [i32; 2],
    maximized: [i32; 2],
    /// Counted from the corner of the work area, not of the screen.
    normal: Rect,
}

/// `MONITORINFO`.
#[repr(C)]
#[derive(Default)]
struct Monitor {
    size: u32,
    whole: Rect,
    work: Rect,
    flags: u32,
}

const SHOW_NORMAL: u32 = 1;
const SHOW_MAXIMIZED: u32 = 3;
const NEAREST_MONITOR: u32 = 2;
/// `SWP_NOZORDER | SWP_NOACTIVATE`.
const MOVE_ONLY: u32 = 0x4 | 0x10;
/// `DWMWA_TRANSITIONS_FORCEDISABLED`.
pub(super) const NO_TRANSITIONS: u32 = 3;
/// `DWMWA_WINDOW_CORNER_PREFERENCE`, then two of its values.
const CORNERS: u32 = 33;
const SQUARE: u32 = 1;
const ROUND: u32 = 2;
const WM_NCDESTROY: u32 = 0x82;
const WM_NCHITTEST: u32 = 0x84;
const HTCLIENT: isize = 1;
/// This subclass among the window's others.
const EDGES: usize = 1;

type Procedure = unsafe extern "system" fn(Window, u32, usize, isize, usize, usize) -> isize;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetActiveWindow() -> Window;
    fn GetWindowPlacement(window: Window, placement: *mut Placement) -> i32;
    fn SetWindowPlacement(window: Window, placement: *const Placement) -> i32;
    fn GetWindowRect(window: Window, rect: *mut Rect) -> i32;
    fn SetWindowPos(window: Window, after: Window, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn MonitorFromWindow(window: Window, otherwise: u32) -> isize;
    fn GetMonitorInfoW(monitor: isize, info: *mut Monitor) -> i32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(window: Window, procedure: Procedure, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(window: Window, procedure: Procedure, id: usize) -> i32;
    fn DefSubclassProc(window: Window, message: u32, wparam: usize, lparam: isize) -> isize;
}

/// Says that all of the window is its content. zgx keeps bands along the edges
/// of one that is not maximized, to resize it with, in full screen too: a drag
/// from the top of the screen shrank it.
unsafe extern "system" fn no_edges(
    window: Window,
    message: u32,
    wparam: usize,
    lparam: isize,
    id: usize,
    _data: usize,
) -> isize {
    match message {
        WM_NCHITTEST => return HTCLIENT,
        // SAFETY: takes back the subclass `leave` put, on its own window.
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(window, no_edges, id);
        },
        _ => {}
    }
    // SAFETY: forwards what Windows gave to the next procedure.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(window: Window, attribute: u32, value: *const u32, size: u32) -> i32;
}

/// Where the window was before the full screen.
pub struct Place {
    window: Window,
    placement: Placement,
    /// Its own frame: a window snapped to a side has another one in its
    /// placement.
    frame: Rect,
}

impl Place {
    /// Readies the application's window for the full screen, and gives the
    /// place to bring it back to.
    pub fn leave() -> Option<Self> {
        let mut placement = Placement { length: size_of::<Placement>() as u32, ..Default::default() };
        let mut frame = Rect::default();
        // SAFETY: called on the window's thread; both write into locals of
        // the layouts Windows documents.
        let window = unsafe {
            let window = GetActiveWindow();
            if GetWindowPlacement(window, &mut placement) == 0 || GetWindowRect(window, &mut frame) == 0 {
                return None;
            }
            window
        };
        let place = Self { window, placement, frame };
        set_attribute(window, CORNERS, SQUARE);
        set_attribute(window, NO_TRANSITIONS, 1);
        if placement.show == SHOW_MAXIMIZED {
            place.fill_screen();
        }
        // SAFETY: our own window, from its thread; the procedure keeps nothing.
        unsafe { SetWindowSubclass(window, no_edges, EDGES, 0) };
        Some(place)
    }

    /// Once the window has left the full screen.
    pub fn restore(self) {
        let Rect { left, top, right, bottom } = self.frame;
        // SAFETY: moves our own window, from its thread, and takes back the
        // subclass `leave` put.
        unsafe {
            RemoveWindowSubclass(self.window, no_edges, EDGES);
            if self.placement.show == SHOW_MAXIMIZED {
                // From the size of the screen: with its own size at once,
                // Windows shows it before it maximizes.
                let mut placement = self.placement;
                GetWindowPlacement(self.window, &mut placement);
                placement.show = SHOW_MAXIMIZED;
                SetWindowPlacement(self.window, &placement);
                SetWindowPlacement(self.window, &self.placement);
            } else {
                SetWindowPos(self.window, 0, left, top, right - left, bottom - top, MOVE_ONLY);
            }
        }
        set_attribute(self.window, NO_TRANSITIONS, 0);
        set_attribute(self.window, CORNERS, ROUND);
    }

    /// Unmaximized, for a maximized window leaves the taskbar its room, but
    /// straight to the size of the screen.
    fn fill_screen(&self) {
        let mut monitor = Monitor { size: size_of::<Monitor>() as u32, ..Default::default() };
        // SAFETY: writes into a local of the documented layout.
        if unsafe { GetMonitorInfoW(MonitorFromWindow(self.window, NEAREST_MONITOR), &mut monitor) } == 0 {
            return;
        }
        let Monitor { whole, work, .. } = monitor;
        let (x, y) = (work.left - whole.left, work.top - whole.top);
        let normal =
            Rect { left: whole.left - x, top: whole.top - y, right: whole.right - x, bottom: whole.bottom - y };
        let placement = Placement { show: SHOW_NORMAL, normal, ..self.placement };
        // SAFETY: moves our own window, from its thread.
        unsafe { SetWindowPlacement(self.window, &placement) };
    }
}

/// Windows 10 refuses the corners, which are square there anyway.
pub(super) fn set_attribute(window: Window, attribute: u32, value: u32) {
    // SAFETY: the attribute is read from a local, given with its size.
    unsafe { DwmSetWindowAttribute(window, attribute, &value, size_of::<u32>() as u32) };
}
