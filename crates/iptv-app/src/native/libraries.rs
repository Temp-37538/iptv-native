//! Windows looks for a library next to the program before its own folder: the
//! ones of Windows are only taken from there. `build.rs` does the same for
//! those loaded ahead of `main`.
use std::{
    ffi::c_void,
    io,
    mem::transmute,
    ptr::{null_mut, slice_from_raw_parts},
};

type Module = *mut u8;

/// `LOAD_LIBRARY_SEARCH_APPLICATION_DIR`, `_SYSTEM32` and `_DEFAULT_DIRS`, which
/// contains the first.
const PROGRAM: u32 = 0x200;
const SYSTEM: u32 = 0x800;
const DEFAULT: u32 = 0x1000;
/// `LDR_DLL_NOTIFICATION_REASON_LOADED`.
const LOADED: u32 = 1;
/// `PAGE_READWRITE`.
const WRITABLE: u32 = 4;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetDefaultDllDirectories(folders: u32) -> i32;
    fn LoadLibraryExA(name: *const u8, reserved: *mut c_void, flags: u32) -> Module;
    fn LoadLibraryExW(name: *const u16, reserved: *mut c_void, flags: u32) -> Module;
    fn GetModuleHandleW(name: *const u16) -> Module;
    fn GetProcAddress(module: Module, name: *const u8) -> usize;
    fn VirtualProtect(address: *mut c_void, size: usize, protection: u32, before: *mut u32) -> i32;
}

/// `UNICODE_STRING`, whose length is in bytes.
#[repr(C)]
struct Text {
    length: u16,
    room: u16,
    text: *const u16,
}

/// `LDR_DLL_LOADED_NOTIFICATION_DATA`.
#[repr(C)]
struct Notice {
    flags: u32,
    path: *const Text,
    name: *const Text,
    module: Module,
    size: u32,
}

type OnLibrary = unsafe extern "system" fn(u32, *const Notice, *mut c_void);
type Register = unsafe extern "system" fn(u32, OnLibrary, *mut c_void, *mut *mut c_void) -> i32;
type Unregister = unsafe extern "system" fn(*mut c_void) -> i32;

/// From now on, a library asked for by its name alone comes from Windows' folder.
pub fn only_from_system() -> io::Result<()> {
    // SAFETY: takes a flag and touches no memory of ours.
    if unsafe { SetDefaultDllDirectories(SYSTEM) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Holds the library called `name` to it too, as `load` loads it. libmpv, and
/// the ffmpeg inside, ask for the program's folder by themselves, the first time
/// before they give the hand back.
pub fn held_to_system(name: &str, load: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let name = wide(name);
    let mut watch = null_mut();
    // SAFETY: the signatures Windows documents. `name` outlives the watch.
    unsafe {
        let system = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        let register = GetProcAddress(system, c"LdrRegisterDllNotification".as_ptr().cast());
        let unregister = GetProcAddress(system, c"LdrUnregisterDllNotification".as_ptr().cast());
        if register == 0
            || unregister == 0
            || transmute::<usize, Register>(register)(0, loaded, (&raw const name).cast_mut().cast(), &mut watch) != 0
        {
            return Err("Unable to watch the libraries loaded".into());
        }
        let done = load();
        transmute::<usize, Unregister>(unregister)(watch);
        done
    }
}

/// Windows calls it once a library is in memory, before any of its code runs.
unsafe extern "system" fn loaded(reason: u32, notice: *const Notice, name: *mut c_void) {
    // SAFETY: valid during the call, says Windows, and `name` as given above.
    unsafe {
        if reason == LOADED && text((*notice).name) == (&*name.cast::<Vec<u16>>()).split_last().unwrap().1 {
            hold((*notice).module);
        }
    }
}

unsafe fn text<'a>(text: *const Text) -> &'a [u16] {
    // SAFETY: a text of Windows, valid during the call that gives it.
    unsafe { &*slice_from_raw_parts((*text).text, usize::from((*text).length / 2)) }
}

/// Gives the library our functions rather than Windows' own.
unsafe fn hold(module: Module) {
    // SAFETY: none of the library's code runs yet. Windows checked its headers,
    // which give its table of imported functions: a list of addresses, where two
    // are replaced by functions of the same signature.
    unsafe {
        let read = |offset: usize| module.add(offset).cast::<u32>().read_unaligned() as usize;
        // The 13th of the directories, 112 bytes into the optional header, which
        // is itself 24 bytes into the header.
        let directory = read(0x3c) + 24 + 112 + 12 * 8;
        let (table, size) = (module.add(read(directory)).cast::<usize>(), read(directory + 4));
        let kernel = GetModuleHandleW(wide("kernel32.dll").as_ptr());
        let replaced = [
            (GetProcAddress(kernel, c"LoadLibraryExA".as_ptr().cast()), load_a as *const () as usize),
            (GetProcAddress(kernel, c"LoadLibraryExW".as_ptr().cast()), load_w as *const () as usize),
        ];
        for index in 0..size / size_of::<usize>() {
            let slot = table.add(index);
            let Some((_, ours)) = replaced.iter().find(|(original, _)| *original == *slot) else {
                continue;
            };
            let mut before = 0;
            if VirtualProtect(slot.cast(), size_of::<usize>(), WRITABLE, &mut before) != 0 {
                *slot = *ours;
                VirtualProtect(slot.cast(), size_of::<usize>(), before, &mut before);
            }
        }
    }
}

unsafe extern "system" fn load_a(name: *const u8, reserved: *mut c_void, flags: u32) -> Module {
    // SAFETY: forwards what libmpv gave.
    unsafe { LoadLibraryExA(name, reserved, without_program(flags)) }
}

unsafe extern "system" fn load_w(name: *const u16, reserved: *mut c_void, flags: u32) -> Module {
    // SAFETY: forwards what libmpv gave.
    unsafe { LoadLibraryExW(name, reserved, without_program(flags)) }
}

fn without_program(flags: u32) -> u32 {
    if flags & (PROGRAM | DEFAULT) == 0 { flags } else { flags & !(PROGRAM | DEFAULT) | SYSTEM }
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpv_engine::{Event, Library, Player, PlayerOptions, PropValue};
    use std::{
        env, fs,
        io::{Read, Write},
        net::TcpListener,
        path::Path,
        process::Command,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleFileNameW(module: Module, name: *mut u16, room: u32) -> u32;
    }

    static PATHS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    unsafe extern "system" fn noted(reason: u32, notice: *const Notice, _: *mut c_void) {
        if reason == LOADED {
            // SAFETY: valid during the call, says Windows.
            let path = unsafe { text((*notice).path) };
            PATHS.lock().unwrap().push(String::from_utf16_lossy(path));
        }
    }

    /// Asked for by the application, its toolkit, its graphics or libmpv. The
    /// last ones come with a driver, and are not in Windows' folder.
    const DECOYS: &str = "avrt bcrypt bcryptprimitives comctl32 cryptbase cryptnet d2d1 d3d11 d3d12 d3d12core \
        d3d9 d3dcompiler_47 dbghelp dcomp dwmapi dwrite dxcore dxgi dxva2 iphlpapi mswsock ncrypt netapi32 opengl32 \
        powrprof profapi propsys secur32 sspicli textshaping uiautomationcore userenv uxtheme version winhttp winmm \
        wtsapi32 amfrt64 dxcompiler dxil dxgidebug libmfx64-gen libmpv-2 libvpl nvcuda nvcuvid vulkan-1";

    /// Runs again as a copy surrounded by decoys, harmless copies of Windows'
    /// own libraries, and plays a video there.
    #[test]
    fn plays_without_a_library_from_the_programs_folder() {
        if let Some(folder) = env::var_os("IPTV_DOSSIER") {
            return play_among_decoys(&fs::canonicalize(folder).unwrap());
        }
        let folder = env::temp_dir().join(format!("iptv-decoys-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("program.exe");
        fs::copy(env::current_exe().unwrap(), &program).unwrap();
        let system = Path::new(&env::var_os("SystemRoot").unwrap()).join("System32");
        for name in DECOYS.split_whitespace() {
            let decoy = folder.join(format!("{name}.dll"));
            if fs::copy(system.join(format!("{name}.dll")), &decoy).is_err() {
                fs::copy(system.join("version.dll"), &decoy).unwrap();
            }
        }
        let name = std::thread::current().name().unwrap().to_owned();
        let ran = Command::new(&program)
            .args(["--exact", &name, "--nocapture"])
            .current_dir(&folder)
            .env("IPTV_DOSSIER", &folder)
            .output()
            .unwrap();
        let _ = fs::remove_dir_all(&folder);
        let said = [ran.stdout, ran.stderr].concat();
        assert!(ran.status.success(), "{}: {}", ran.status, String::from_utf8_lossy(&said));
    }

    fn play_among_decoys(folder: &Path) {
        // Those loaded ahead of `main`, then the next ones.
        for name in DECOYS.split_whitespace() {
            let mut path = [0; 1024];
            // SAFETY: a name that ends with a zero, and a buffer with its size.
            let length = unsafe {
                let module = GetModuleHandleW(wide(&format!("{name}.dll")).as_ptr());
                if module.is_null() { 0 } else { GetModuleFileNameW(module, path.as_mut_ptr(), 1024) }
            };
            PATHS.lock().unwrap().push(String::from_utf16_lossy(&path[..length as usize]));
        }
        // SAFETY: the signature Windows documents.
        unsafe {
            let system = GetModuleHandleW(wide("ntdll.dll").as_ptr());
            let register = GetProcAddress(system, c"LdrRegisterDllNotification".as_ptr().cast());
            let register = transmute::<usize, Register>(register);
            assert_eq!(register(0, noted, null_mut(), &mut null_mut()), 0);
        }

        only_from_system().unwrap();
        crate::libmpv::ready().unwrap();
        // Absent from a build that does not carry it.
        if let Ok(library) = Library::open("libmpv-2.dll") {
            play(library);
        }

        let loaded = PATHS.lock().unwrap();
        let decoy = |path: &&String| {
            Path::new(path).parent().and_then(|near| fs::canonicalize(near).ok()).as_deref() == Some(folder)
        };
        let decoys: Vec<_> = loaded.iter().filter(decoy).collect();
        assert!(decoys.is_empty(), "{decoys:#?}");
    }

    /// The options of the application, without its window: the decoders of the
    /// graphics card are looked for.
    fn play(library: Arc<Library>) {
        let video = fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../outils/test.mp4")).unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/test.mp4", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut client in server.incoming().flatten() {
                let _ = client.read(&mut [0; 4096]);
                let _ =
                    write!(client, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", video.len());
                let _ = client.write_all(&video);
            }
        });
        let options = PlayerOptions { headless: true, hwdec: "auto-copy-safe".into(), ..Default::default() };
        let player = Player::new(library, &options).unwrap();
        player.load(&address, None).unwrap();
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(30), "nothing plays");
            match player.next_event(1.) {
                Event::Property { name, value: PropValue::Double(seconds) } if name == "time-pos" && seconds > 1. => {
                    break;
                }
                event => println!("{event:?}"),
            }
        }
    }
}
