//! Admitting untrusted ZIP archives (Excel workbooks, library packages) before any parser sees
//! them (M9, section 5.1 "import security").
//!
//! Size metadata is never trusted: every entry is actually decompressed, counting the bytes as
//! they come, and stopped at its limit. An archive is refused, with nothing written anywhere,
//! for: too many entries; absolute, parent (`..`), backslash, drive or device paths; duplicate
//! names or names differing only in case; symbolic links; an entry or the total unpacking past
//! its limit or at a bomb-like ratio; and, for XML, any DTD or entity declaration (XXE, entity
//! expansion). Nothing is extracted to disk.

use std::collections::BTreeSet;
use std::io::Read;

/// Limits for one archive.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_file: usize,
    pub max_entries: usize,
    pub max_entry: u64,
    pub max_total: u64,
    /// Unpacked over packed, beyond which a large archive is taken for a bomb.
    pub max_ratio: u64,
}

/// What an archive holds, admitted.
#[derive(Debug)]
pub struct Admitted {
    /// Entries by name with their bytes, in archive order.
    pub entries: Vec<(String, Vec<u8>)>,
}

impl Admitted {
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.entries.iter().find(|(n, _)| n == name).map(|(_, b)| b.as_slice())
    }
}

/// Windows device names, refused as any path segment's stem.
const DEVICES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A plain relative path inside the archive, or why not.
pub fn check_name(name: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("unsafe path `{name}` in the archive: {why}"));
    if name.is_empty() || name.starts_with('/') || name.contains('\\') || name.contains(':') || name.contains('\0') {
        return bad("absolute, drive, backslash or empty paths are refused");
    }
    for seg in name.trim_end_matches('/').split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return bad("`.`, `..` and empty segments are refused");
        }
        let stem = seg.split('.').next().unwrap_or(seg).to_ascii_lowercase();
        if DEVICES.contains(&stem.as_str()) {
            return bad("a device name");
        }
        if seg.chars().any(|c| c.is_control()) {
            return bad("control characters");
        }
    }
    Ok(())
}

/// Whether bytes declare a DTD or an entity (case ignored).
pub fn declares_dtd(xml: &[u8]) -> bool {
    let lower = |b: &u8| b.to_ascii_lowercase();
    let find = |pat: &[u8]| xml.windows(pat.len()).any(|w| w.iter().map(lower).eq(pat.iter().copied()));
    find(b"<!doctype") || find(b"<!entity")
}

/// Admit `bytes` as an archive within `limits`; every entry decompressed and counted.
pub fn admit(bytes: &[u8], limits: &Limits) -> Result<Admitted, String> {
    if bytes.len() > limits.max_file {
        return Err(format!("the file is over {} MB", limits.max_file >> 20));
    }
    if !bytes.starts_with(b"PK\x03\x04") && !bytes.starts_with(b"PK\x05\x06") {
        return Err("not a ZIP archive".into());
    }
    let mut zip =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a readable archive: {e}"))?;
    if zip.len() > limits.max_entries {
        return Err(format!("over {} entries in the archive", limits.max_entries));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    let mut entries = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("entry {i}: {e}"))?;
        let name = entry.name().map_err(|e| format!("entry {i}: {e}"))?.into_owned();
        check_name(&name)?;
        if entry.is_symlink() {
            return Err(format!("`{name}` is a symbolic link: refused"));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(format!("`{name}` appears twice (or differs only in case)"));
        }
        if entry.is_dir() {
            continue;
        }
        let packed = entry.compressed_size();
        let mut out = Vec::new();
        let cap = limits.max_entry.min(limits.max_total - total.min(limits.max_total));
        let read = (&mut entry).take(cap + 1).read_to_end(&mut out).map_err(|e| format!("`{name}`: {e}"))? as u64;
        if read > cap {
            return Err(format!(
                "`{name}` unpacks past the limit ({} MB per entry, {} MB in all): refused as a possible archive bomb",
                limits.max_entry >> 20,
                limits.max_total >> 20
            ));
        }
        total += read;
        if read > (1 << 20) && packed > 0 && read / packed > limits.max_ratio {
            return Err(format!("`{name}` unpacks {}:1: refused as a possible archive bomb", read / packed));
        }
        let lower = name.to_lowercase();
        if (lower.ends_with(".xml") || lower.ends_with(".rels") || lower.ends_with(".vml")) && declares_dtd(&out) {
            return Err(format!("`{name}` declares a DTD or entities: refused (XXE)"));
        }
        entries.push((name, out));
    }
    Ok(Admitted { entries })
}

/// [`admit`] without keeping anything (F04): every entry is still decompressed and counted,
/// through a small buffer, and its XML scanned for DTDs across chunk boundaries; only the names
/// are returned. For a parent that hands the archive to a worker, which admits it again in
/// full.
pub fn scan(bytes: &[u8], limits: &Limits) -> Result<Vec<String>, String> {
    if bytes.len() > limits.max_file {
        return Err(format!("the file is over {} MB", limits.max_file >> 20));
    }
    if !bytes.starts_with(b"PK\x03\x04") && !bytes.starts_with(b"PK\x05\x06") {
        return Err("not a ZIP archive".into());
    }
    let mut zip =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a readable archive: {e}"))?;
    if zip.len() > limits.max_entries {
        return Err(format!("over {} entries in the archive", limits.max_entries));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    let mut names = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("entry {i}: {e}"))?;
        let name = entry.name().map_err(|e| format!("entry {i}: {e}"))?.into_owned();
        check_name(&name)?;
        if entry.is_symlink() {
            return Err(format!("`{name}` is a symbolic link: refused"));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(format!("`{name}` appears twice (or differs only in case)"));
        }
        if entry.is_dir() {
            continue;
        }
        let packed = entry.compressed_size();
        let cap = limits.max_entry.min(limits.max_total - total.min(limits.max_total));
        let lower = name.to_lowercase();
        let xml = lower.ends_with(".xml") || lower.ends_with(".rels") || lower.ends_with(".vml");
        // The last bytes of the previous chunk, so a declaration split across chunks is seen.
        let mut tail: Vec<u8> = Vec::new();
        let mut read = 0u64;
        loop {
            let n = entry.read(&mut buf).map_err(|e| format!("`{name}`: {e}"))?;
            if n == 0 {
                break;
            }
            read += n as u64;
            if read > cap {
                return Err(format!(
                    "`{name}` unpacks past the limit ({} MB per entry, {} MB in all): refused as a possible archive bomb",
                    limits.max_entry >> 20,
                    limits.max_total >> 20
                ));
            }
            if xml {
                let mut window = std::mem::take(&mut tail);
                window.extend_from_slice(&buf[..n]);
                if declares_dtd(&window) {
                    return Err(format!("`{name}` declares a DTD or entities: refused (XXE)"));
                }
                tail = window[window.len().saturating_sub(16)..].to_vec();
            }
        }
        total += read;
        if read > (1 << 20) && packed > 0 && read / packed > limits.max_ratio {
            return Err(format!("`{name}` unpacks {}:1: refused as a possible archive bomb", read / packed));
        }
        names.push(name);
    }
    Ok(names)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub(crate) fn zip_of(files: &[(&str, &[u8])], deflate: bool) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let method = if deflate { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        let options = zip::write::SimpleFileOptions::default().compression_method(method);
        for (name, bytes) in files {
            w.start_file(*name, options).unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    const LIMITS: Limits =
        Limits { max_file: 1 << 20, max_entries: 10, max_entry: 1 << 20, max_total: 2 << 20, max_ratio: 100 };

    #[test]
    fn hostile_archives_are_refused() {
        assert!(admit(&zip_of(&[("a.txt", b"ok")], false), &LIMITS).is_ok());
        for name in ["../evil", "/abs", "a\\b", "c:/x", "a/./b", "con.txt"] {
            assert!(admit(&zip_of(&[(name, b"x")], false), &LIMITS).is_err(), "{name}");
        }
        assert!(admit(&zip_of(&[("A.txt", b"1"), ("a.txt", b"2")], false), &LIMITS).is_err(), "case collision");
        let bomb = vec![0u8; 3 << 20];
        assert!(admit(&zip_of(&[("bomb", &bomb)], true), &LIMITS).unwrap_err().contains("bomb"));
        let xxe = b"<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY e SYSTEM \"file:///etc/passwd\">]><x>&e;</x>";
        assert!(admit(&zip_of(&[("x.xml", xxe)], false), &LIMITS).unwrap_err().contains("XXE"));
        let many: Vec<(String, &[u8])> = (0..11).map(|i| (format!("f{i}"), &b"x"[..])).collect();
        let many: Vec<(&str, &[u8])> = many.iter().map(|(n, b)| (n.as_str(), *b)).collect();
        assert!(admit(&zip_of(&many, false), &LIMITS).is_err());
        assert!(admit(b"PK\x03\x04 not really", &LIMITS).is_err());
        assert!(admit(b"plain", &LIMITS).is_err());
    }

    #[test]
    fn scanning_refuses_what_admitting_does_and_keeps_nothing() {
        assert_eq!(scan(&zip_of(&[("a.txt", b"ok")], false), &LIMITS).unwrap(), vec!["a.txt".to_owned()]);
        for name in ["../evil", "/abs", "a\\b", "c:/x", "a/./b", "con.txt"] {
            assert!(scan(&zip_of(&[(name, b"x")], false), &LIMITS).is_err(), "{name}");
        }
        assert!(scan(&zip_of(&[("A.txt", b"1"), ("a.txt", b"2")], false), &LIMITS).is_err());
        let bomb = vec![0u8; 3 << 20];
        assert!(scan(&zip_of(&[("bomb", &bomb)], true), &LIMITS).unwrap_err().contains("bomb"));
        // A DTD split across the scan's chunk boundary.
        let mut xml = vec![b' '; (1 << 16) - 4];
        xml.extend_from_slice(b"<!DOCTYPE x []><x/>");
        assert!(scan(&zip_of(&[("x.xml", &xml)], false), &LIMITS).unwrap_err().contains("XXE"));
    }
}
