//! Linux efivarfs access (`/sys/firmware/efi/efivars`): each variable
//! is a file named `<Name>-<GUID>` whose contents are a 4-byte
//! little-endian attributes word followed by the variable data.

use crate::{EfiGuid, EfiVariable};
use std::fs;
use std::io;
use std::path::Path;

/// Default efivarfs mount point.
pub const DEFAULT_DIR: &str = "/sys/firmware/efi/efivars";

/// Parse a canonical GUID string `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`.
pub fn parse_guid(s: &str) -> Option<EfiGuid> {
    EfiGuid::parse(s)
}

/// efivarfs filename for a variable: `<name>-<guid>`.
pub fn filename(name: &str, guid: &EfiGuid) -> String {
    format!("{name}-{guid}")
}

/// Split an efivarfs filename into (name, guid). Names may not
/// contain `-` before the GUID suffix in practice; we split at the
/// last dash followed by a GUID-shaped tail.
pub fn parse_filename(fname: &str) -> Option<(String, EfiGuid)> {
    // Filename is `<name>-<36-char GUID>`: name ends 37 bytes before EOF.
    let name_end = fname.len().checked_sub(37)?;
    let (name, tail) = fname.split_at(name_end);
    if name.is_empty() || !tail.starts_with('-') {
        return None;
    }
    let guid = parse_guid(&tail[1..])?;
    Some((name.to_string(), guid))
}

/// Read all variables in `dir`. Files that fail to parse or read are
/// skipped silently — efivarfs may contain entries we can't decode.
pub fn read_all(dir: &Path) -> io::Result<Vec<EfiVariable>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_string();
        let Some((name, guid)) = parse_filename(&fname) else {
            continue;
        };
        let Ok(raw) = fs::read(entry.path()) else {
            continue;
        };
        if raw.len() < 4 {
            continue;
        }
        let attributes = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        let mtime_ms = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        out.push(EfiVariable {
            name,
            guid,
            attributes,
            data: raw[4..].to_vec(),
            timestamp_ms: mtime_ms,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Read a single variable; `None` if absent or malformed.
pub fn read_one(dir: &Path, name: &str, guid: &EfiGuid) -> io::Result<Option<EfiVariable>> {
    let path = dir.join(filename(name, guid));
    let raw = match fs::read(&path) {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if raw.len() < 4 {
        return Ok(None);
    }
    Ok(Some(EfiVariable {
        name: name.to_string(),
        guid: *guid,
        attributes: u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
        data: raw[4..].to_vec(),
        timestamp_ms: 0,
    }))
}

/// Write `data` to an existing variable file (efivarfs semantics:
/// the file must already exist; the kernel enforces read-only and
/// append-only attributes).
pub fn write_one(
    dir: &Path,
    name: &str,
    guid: &EfiGuid,
    attributes: u32,
    data: &[u8],
) -> io::Result<()> {
    let path = dir.join(filename(name, guid));
    let mut buf = Vec::with_capacity(4 + data.len());
    buf.extend_from_slice(&attributes.to_le_bytes());
    buf.extend_from_slice(data);
    fs::write(&path, buf)
}

/// Resolve a variable path by name only, trying the global GUID first
/// then any GUID (efivarfs allows same name under different GUIDs).
pub fn find_by_name(dir: &Path, name: &str) -> io::Result<Vec<EfiVariable>> {
    Ok(read_all(dir)?
        .into_iter()
        .filter(|v| v.name == name)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_roundtrip_aaa() {
        let g = EfiGuid::GLOBAL;
        // Canonical efivarfs spelling of the global GUID.
        assert_eq!(g.to_string(), "8be4df61-93ca-11d2-aa0d-00e098032b8c");
        let back = parse_guid(&g.to_string()).unwrap();
        assert_eq!(back, g);
    }

    #[test]
    fn filename_parse_roundtrip_aaa() {
        let g = EfiGuid::GLOBAL;
        let f = filename("BootOrder", &g);
        let (name, guid) = parse_filename(&f).unwrap();
        assert_eq!(name, "BootOrder");
        assert_eq!(guid, g);
    }

    #[test]
    fn parse_filename_rejects_garbage_aaa() {
        assert!(parse_filename("README").is_none());
        assert!(parse_filename("x-notaguid").is_none());
    }

    #[test]
    fn read_write_fixture_aaa() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let g = EfiGuid::GLOBAL;
        write_one(dir, "TestVar", &g, 0x7, b"hello").unwrap();
        // write_one writes the file itself in a fixture dir; in real
        // efivarfs the kernel creates files — read back what we wrote.
        let v = read_one(dir, "TestVar", &g).unwrap().unwrap();
        assert_eq!(v.attributes, 0x7);
        assert_eq!(v.data, b"hello");
        let all = read_all(dir).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "TestVar");
    }

    #[test]
    fn find_by_name_matches_aaa() {
        let tmp = tempfile::tempdir().unwrap();
        write_one(tmp.path(), "A", &EfiGuid::GLOBAL, 1, b"x").unwrap();
        write_one(tmp.path(), "B", &EfiGuid::IMAGE_SECURITY, 1, b"y").unwrap();
        let found = find_by_name(tmp.path(), "A").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].guid, EfiGuid::GLOBAL);
    }
}
