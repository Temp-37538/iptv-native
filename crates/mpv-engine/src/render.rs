//! mpv's software render API: mpv draws the picture into memory that the
//! application then shows itself.
use super::{Error, Handle, Library, Player, Result};
use std::ffi::{c_char, c_int, c_void};
use std::sync::Arc;

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

#[repr(C)]
pub(crate) struct RawContext {
    _private: [u8; 0],
}

const API_TYPE: c_int = 1;
const SW_SIZE: c_int = 17;
const SW_FORMAT: c_int = 18;
const SW_STRIDE: c_int = 19;
const SW_POINTER: c_int = 20;
const UPDATE_FRAME: u64 = 1;

type UpdateCallback = unsafe extern "C" fn(*mut c_void);
type CreateFn = unsafe extern "C" fn(*mut *mut RawContext, *mut Handle, *mut Param) -> c_int;
type SetCallbackFn = unsafe extern "C" fn(*mut RawContext, Option<UpdateCallback>, *mut c_void);
type UpdateFn = unsafe extern "C" fn(*mut RawContext) -> u64;
type RenderFn = unsafe extern "C" fn(*mut RawContext, *mut Param) -> c_int;
type FreeFn = unsafe extern "C" fn(*mut RawContext);

pub(crate) struct RenderFns {
    create: CreateFn,
    set_update_callback: SetCallbackFn,
    update: UpdateFn,
    render: RenderFn,
    free: FreeFn,
}

impl RenderFns {
    pub(crate) fn load(lib: &libloading::Library) -> Result<Self> {
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                // SAFETY: the symbol has the signature declared in mpv/render.h.
                let symbol: libloading::Symbol<$ty> = unsafe { lib.get(concat!($name, "\0").as_bytes()) }
                    .map_err(|e| Error::Load(format!("missing symbol {}: {e}", $name)))?;
                *symbol
            }};
        }
        Ok(Self {
            create: sym!("mpv_render_context_create", CreateFn),
            set_update_callback: sym!("mpv_render_context_set_update_callback", SetCallbackFn),
            update: sym!("mpv_render_context_update", UpdateFn),
            render: sym!("mpv_render_context_render", RenderFn),
            free: sym!("mpv_render_context_free", FreeFn),
        })
    }
}

type Notify = Box<dyn Fn() + Send + Sync>;

unsafe extern "C" fn on_update(data: *mut c_void) {
    // SAFETY: `data` is the `Notify` owned by the context that set this
    // callback, which removes the callback before it drops it.
    let notify = unsafe { &*(data as *const Notify) };
    notify();
}

/// Draws a player's picture into memory. Made for a player with `vo=libmpv`,
/// and before a file is loaded. It keeps the player alive: mpv requires the
/// context to be freed first.
pub struct SoftwareRenderer {
    context: *mut RawContext,
    lib: Arc<Library>,
    _notify: Box<Notify>,
    _player: Arc<Player>,
}

// SAFETY: mpv allows the render functions on any thread, one at a time;
// `&mut self` on each gives that.
unsafe impl Send for SoftwareRenderer {}

impl SoftwareRenderer {
    /// `notify` is called from mpv's threads when `needs_frame` is worth
    /// calling. It must not call mpv.
    pub fn new(player: Arc<Player>, notify: impl Fn() + Send + Sync + 'static) -> Result<Self> {
        let lib = player.library().clone();
        let mut params = [
            Param { kind: API_TYPE, data: c"sw".as_ptr() as *mut c_void },
            Param { kind: 0, data: std::ptr::null_mut() },
        ];
        let mut context = std::ptr::null_mut();
        // SAFETY: a live handle and a parameter list ended by kind 0.
        lib.check(unsafe { (lib.render.create)(&mut context, player.mpv.handle.as_ptr(), params.as_mut_ptr()) })?;
        let notify: Box<Notify> = Box::new(Box::new(notify));
        // SAFETY: the box's address is stable and outlives the callback.
        unsafe { (lib.render.set_update_callback)(context, Some(on_update), &*notify as *const Notify as *mut c_void) };
        Ok(Self { context, lib, _notify: notify, _player: player })
    }

    /// Whether mpv has a new frame to draw.
    pub fn needs_frame(&mut self) -> bool {
        // SAFETY: a live context.
        unsafe { (self.lib.render.update)(self.context) & UPDATE_FRAME != 0 }
    }

    /// Draws the current frame, `width * 4` bytes a row, as B, G, R and a
    /// byte without meaning. Blocks until the frame is due.
    pub fn render(&mut self, width: u32, height: u32, pixels: &mut Vec<u8>) -> Result<()> {
        let mut size = [width as c_int, height as c_int];
        let mut stride: usize = width as usize * 4;
        pixels.resize(stride * height as usize, 0);
        let mut params = [
            Param { kind: SW_SIZE, data: size.as_mut_ptr().cast() },
            Param { kind: SW_FORMAT, data: c"bgr0".as_ptr() as *const c_char as *mut c_void },
            Param { kind: SW_STRIDE, data: (&mut stride as *mut usize).cast() },
            Param { kind: SW_POINTER, data: pixels.as_mut_ptr().cast() },
            Param { kind: 0, data: std::ptr::null_mut() },
        ];
        // SAFETY: `pixels` holds `height` rows of `stride` bytes.
        self.lib.check(unsafe { (self.lib.render.render)(self.context, params.as_mut_ptr()) })
    }
}

impl Drop for SoftwareRenderer {
    fn drop(&mut self) {
        // SAFETY: a live context, freed once, its callback removed first.
        unsafe {
            (self.lib.render.set_update_callback)(self.context, None, std::ptr::null_mut());
            (self.lib.render.free)(self.context);
        }
    }
}
