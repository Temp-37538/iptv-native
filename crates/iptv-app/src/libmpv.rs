//! libmpv, carried by the released executable so that it is a single file.
//! Windows only loads a library from the disk: it is unpacked into the data
//! folder the first time, and again when what is there differs.
use flate2::read::GzDecoder;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// The gzip that `build.rs` found in `IPTV_LIBMPV`; empty without it, and
/// libmpv is then looked for next to the program.
const PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libmpv.gz"));
const FILE: &str = "libmpv-2.dll";

/// Loads the carried libmpv, once. Waits when another thread is at it.
pub fn ready() -> Result<(), String> {
    static READY: LazyLock<Result<(), String>> = LazyLock::new(|| {
        if PACKED.is_empty() {
            return Ok(());
        }
        let folder = crate::data_folder().ok_or("Data folder not found")?.join("mpv");
        // Held until it is loaded: nobody changes it in between.
        let (file, _held) = unpack(PACKED, &folder).map_err(|error| format!("Unable to unpack {FILE}: {error}"))?;
        let load = || iptv_player::use_library(&file);
        #[cfg(windows)]
        return crate::native::libraries::held_to_system(FILE, load);
        #[cfg(not(windows))]
        load()
    });
    READY.clone()
}

/// Puts the library in a folder named after its checksum, unless it is
/// already there, and removes the other versions. Gives it open, as `genuine`
/// does.
fn unpack(packed: &[u8], folder: &Path) -> io::Result<(PathBuf, fs::File)> {
    // A gzip ends with the checksum and the size of what it holds.
    let [.., a, b, c, d, _, _, _, _] = *packed else {
        return Err(io::ErrorKind::UnexpectedEof.into());
    };
    let version = format!("{:08x}", u32::from_le_bytes([a, b, c, d]));
    let file = folder.join(&version).join(FILE);
    if let Ok(held) = genuine(packed, &file) {
        return Ok((file, held));
    }

    fs::create_dir_all(folder.join(&version))?;
    // Renamed once complete: an interrupted start leaves no broken library.
    let partial = file.with_extension(format!("{}.partial", std::process::id()));
    let written = fs::File::create(&partial)
        .and_then(|mut output| io::copy(&mut GzDecoder::new(packed), &mut output))
        .and_then(|_| fs::rename(&partial, &file));
    if let Err(error) = written {
        let _ = fs::remove_file(&partial);
        return Err(error);
    }
    let held = genuine(packed, &file)?;

    for other in fs::read_dir(folder)?.flatten().filter(|other| *other.file_name() != *version) {
        // Still in use by an older version left open: the next one removes it.
        let _ = fs::remove_dir_all(other.path());
    }
    Ok((file, held))
}

/// Opens the library if it is, to the last byte, the one carried. On Windows,
/// nobody can write, replace or remove it until it is closed.
fn genuine(packed: &[u8], file: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 1); // FILE_SHARE_READ
    let mut held = options.open(file)?;

    let mut carried = GzDecoder::new(packed);
    let (mut expected, mut found) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let count = carried.read(&mut expected)?;
        if count == 0 {
            break;
        }
        held.read_exact(&mut found[..count])?;
        if found[..count] != expected[..count] {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if held.read(&mut found)? != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    fn pack(content: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(content).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn unpacks_once_repairs_and_replaces() {
        let folder = std::env::temp_dir().join(format!("iptv-libmpv-{}", std::process::id()));
        let unpacked = |content: &[u8]| unpack(&pack(content), &folder).unwrap().0;
        let first = unpacked(b"version 1");
        assert_eq!(fs::read(&first).unwrap(), b"version 1");

        // Of the same size, cut short or longer: written again.
        for other in [&b"version X"[..], b"ver", b"version 1 and more"] {
            fs::write(&first, other).unwrap();
            assert_eq!(unpacked(b"version 1"), first);
            assert_eq!(fs::read(&first).unwrap(), b"version 1");
        }

        let second = unpacked(b"version 2");
        assert_eq!(fs::read(&second).unwrap(), b"version 2");
        assert!(!first.exists());

        // Held: read by others, changed by nobody.
        #[cfg(windows)]
        {
            let (_, _held) = unpack(&pack(b"version 2"), &folder).unwrap();
            assert_eq!(unpacked(b"version 2"), second);
            assert!(fs::write(&second, b"version X").is_err());
            assert!(fs::rename(&second, second.with_extension("old")).is_err());
        }

        let mut damaged = pack(b"version 3");
        damaged[12] ^= 0xff;
        assert!(unpack(&damaged, &folder).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
