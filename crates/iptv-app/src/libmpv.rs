//! libmpv, carried by the released executable so that it is a single file.
//! Windows only loads a library from the disk: it is unpacked into the data
//! folder the first time, and again when its version changes.
use flate2::read::GzDecoder;
use std::{
    fs, io,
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
        let file = unpack(PACKED, &folder).map_err(|error| format!("Unable to unpack {FILE}: {error}"))?;
        iptv_player::use_library(&file)
    });
    READY.clone()
}

/// Puts the library in a folder named after its checksum, unless it is
/// already there, and removes the other versions.
fn unpack(packed: &[u8], folder: &Path) -> io::Result<PathBuf> {
    // A gzip ends with the checksum and the size of what it holds.
    let [.., a, b, c, d, e, f, g, h] = *packed else {
        return Err(io::ErrorKind::UnexpectedEof.into());
    };
    let version = format!("{:08x}", u32::from_le_bytes([a, b, c, d]));
    let size = u32::from_le_bytes([e, f, g, h]);
    let file = folder.join(&version).join(FILE);
    if fs::metadata(&file).is_ok_and(|found| found.len() == u64::from(size)) {
        return Ok(file);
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

    for other in fs::read_dir(folder)?.flatten().filter(|other| *other.file_name() != *version) {
        // Still in use by an older version left open: the next one removes it.
        let _ = fs::remove_dir_all(other.path());
    }
    Ok(file)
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
        let first = unpack(&pack(b"version 1"), &folder).unwrap();
        assert_eq!(fs::read(&first).unwrap(), b"version 1");

        // Same size: left alone. Cut short: written again.
        fs::write(&first, b"version X").unwrap();
        assert_eq!(unpack(&pack(b"version 1"), &folder).unwrap(), first);
        assert_eq!(fs::read(&first).unwrap(), b"version X");
        fs::write(&first, b"ver").unwrap();
        unpack(&pack(b"version 1"), &folder).unwrap();
        assert_eq!(fs::read(&first).unwrap(), b"version 1");

        let second = unpack(&pack(b"version 2"), &folder).unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"version 2");
        assert!(!first.exists());

        let mut damaged = pack(b"version 3");
        damaged[12] ^= 0xff;
        assert!(unpack(&damaged, &folder).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
