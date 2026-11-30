//! Project archives (S1e, section 4.7, D38, D43): one ZIP file holding a project folder's
//! files, its committed manifest and retained contents, and every durable object anything in
//! it references, with an archive manifest of SHA-256 hashes.
//!
//! This module only encodes and decodes: [`write`] packs entries, [`read`] admits an untrusted
//! archive through [`crate::zipsafe`] (bounded, decompressed and counted, no traversal, links,
//! duplicates or bombs; nothing written anywhere) and checks it against its manifest: every
//! listed entry present with its exact hash and size, nothing unlisted, every path one a
//! project folder may hold. Restoring onto disk, and verifying the restored project, is the
//! caller's (`ecad_editor::archive`).

use ecad_model::product::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;

pub const FORMAT: &str = "electric-studio-archive";
pub const VERSION: u32 = 1;
/// The archive manifest, at the archive's root.
pub const MANIFEST: &str = "ecad-archive.json";

/// Limits for an archive: projects with assets and history are larger than library packages.
pub const LIMITS: crate::zipsafe::Limits = crate::zipsafe::Limits {
    max_file: 1 << 30,
    max_entries: 200_000,
    max_entry: 96 << 20,
    max_total: 2 << 30,
    max_ratio: 500,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    /// The program that wrote it.
    pub program: String,
    pub created: String,
    /// The project's committed revision when archived (`project@generation:content`).
    pub revision: String,
    /// Every file by its path inside the project folder.
    pub entries: BTreeMap<String, Entry>,
}

/// Whether a path is one a project folder's archive may hold: project files at the top and
/// in `pages/`, `symbols/`, `underlays/`; workflow records; the committed manifest; retained
/// contents `.ecad/objects/<sha256>`; durable objects `objects/<sha256>`.
pub fn allowed(path: &str) -> bool {
    let sha = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    let json = |s: &str| s.ends_with(".json") && !s.starts_with('.') && !s.contains('/') && s.len() > 5;
    match path.split_once('/') {
        None => json(path) && path != MANIFEST,
        Some((".ecad", rest)) => rest == "state.json" || rest.strip_prefix("objects/").is_some_and(sha),
        Some(("objects", rest)) => sha(rest),
        Some((dir, rest)) => {
            ["pages", "symbols", "underlays", "proposals", "approvals", "changes", "baselines", "modifications"]
                .contains(&dir)
                && json(rest)
        }
    }
}

/// Pack `files` (path inside the project folder, bytes) with their manifest.
pub fn write(files: &[(String, Vec<u8>)], revision: &str, created: &str) -> Result<Vec<u8>, String> {
    let mut entries = BTreeMap::new();
    for (path, bytes) in files {
        if !allowed(path) {
            return Err(format!("`{path}` is not a project file an archive may hold"));
        }
        entries.insert(path.clone(), Entry { sha256: sha256_hex(bytes), size: bytes.len() as u64 });
    }
    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        program: env!("CARGO_PKG_VERSION").into(),
        created: created.into(),
        revision: revision.into(),
        entries,
    };
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(false);
    let json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    w.start_file(MANIFEST, options).map_err(|e| e.to_string())?;
    w.write_all(&json).map_err(|e| e.to_string())?;
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, bytes) in sorted {
        w.start_file(path.as_str(), options).map_err(|e| e.to_string())?;
        w.write_all(bytes).map_err(|e| e.to_string())?;
    }
    Ok(w.finish().map_err(|e| e.to_string())?.into_inner())
}

/// An archive admitted and checked against its manifest.
#[derive(Debug)]
pub struct Archive {
    pub manifest: Manifest,
    /// Every file, by path inside the project folder, in path order.
    pub files: Vec<(String, Vec<u8>)>,
}

/// Admit an untrusted archive and check it against its manifest. Nothing is written.
pub fn read(bytes: &[u8]) -> Result<Archive, String> {
    let admitted = crate::zipsafe::admit(bytes, &LIMITS)?;
    let manifest_bytes = admitted.get(MANIFEST).ok_or("not an Electric Studio project archive: no manifest")?;
    let manifest: Manifest =
        serde_json::from_slice(manifest_bytes).map_err(|e| format!("the archive manifest is invalid: {e}"))?;
    if manifest.format != FORMAT {
        return Err(format!("not an Electric Studio project archive (`{}`)", manifest.format));
    }
    if manifest.version > VERSION {
        return Err(format!("archive version {} is newer than this program understands ({VERSION})", manifest.version));
    }
    let mut files = Vec::new();
    let mut problems = Vec::new();
    for (name, bytes) in admitted.entries {
        if name == MANIFEST {
            continue;
        }
        if !allowed(&name) {
            problems.push(format!("`{name}` is not a project file"));
            continue;
        }
        match manifest.entries.get(&name) {
            None => problems.push(format!("`{name}` is not in the archive manifest")),
            Some(e) if e.size != bytes.len() as u64 || e.sha256 != sha256_hex(&bytes) => {
                problems.push(format!("`{name}` is damaged: it doesn't match its hash"))
            }
            Some(_) => files.push((name, bytes)),
        }
    }
    for name in manifest.entries.keys() {
        if !allowed(name) {
            problems.push(format!("the manifest lists `{name}`, not a project file"));
        } else if !files.iter().any(|(n, _)| n == name) && !problems.iter().any(|p| p.contains(name.as_str())) {
            problems.push(format!("`{name}` is missing from the archive"));
        }
    }
    // Content-addressed entries must be named by their content.
    for (name, bytes) in &files {
        if let Some(hash) = name.strip_prefix("objects/").or_else(|| name.strip_prefix(".ecad/objects/"))
            && sha256_hex(bytes) != hash
        {
            problems.push(format!("`{name}` doesn't hold the object it is named after"));
        }
    }
    if !problems.is_empty() {
        problems.sort();
        problems.dedup();
        return Err(format!("the archive is incomplete or damaged: {}", problems.join("; ")));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Archive { manifest, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<(String, Vec<u8>)> {
        let obj = b"object".to_vec();
        vec![
            ("project.json".into(), b"{}".to_vec()),
            ("pages/a.json".into(), b"{}".to_vec()),
            (format!("objects/{}", sha256_hex(&obj)), obj),
        ]
    }

    #[test]
    fn an_archive_round_trips_and_every_tampering_is_refused() {
        let bytes = write(&sample(), "p@1:x", "now").unwrap();
        let a = read(&bytes).unwrap();
        assert_eq!(a.files.len(), 3);
        assert_eq!(a.manifest.revision, "p@1:x");
        // Unsafe paths never get in.
        assert!(write(&[("../x.json".into(), vec![])], "", "").is_err());
        assert!(write(&[(".ecad-lock".into(), vec![])], "", "").is_err());
        assert!(write(&[("objects/abc".into(), vec![])], "", "").is_err());
        // A damaged entry, a missing entry, an extra one.
        let mut damaged = sample();
        damaged[0].1 = b"{\"x\":1}".to_vec();
        let mut manifest_from_good = read(&bytes).unwrap().manifest;
        let repack = |files: &[(String, Vec<u8>)], m: &Manifest| {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let o = zip::write::SimpleFileOptions::default();
            w.start_file(MANIFEST, o).unwrap();
            w.write_all(&serde_json::to_vec(m).unwrap()).unwrap();
            for (n, b) in files {
                w.start_file(n.as_str(), o).unwrap();
                w.write_all(b).unwrap();
            }
            w.finish().unwrap().into_inner()
        };
        assert!(read(&repack(&damaged, &manifest_from_good)).unwrap_err().contains("damaged"));
        assert!(read(&repack(&sample()[1..], &manifest_from_good)).unwrap_err().contains("missing"));
        let mut extra = sample();
        extra.push(("pages/b.json".into(), b"{}".to_vec()));
        assert!(read(&repack(&extra, &manifest_from_good)).unwrap_err().contains("not in the archive manifest"));
        // An object not named after its content, even with a matching manifest entry.
        let mut wrong = sample();
        wrong[2].1 = b"other".to_vec();
        let name = wrong[2].0.clone();
        manifest_from_good.entries.insert(name, Entry { sha256: sha256_hex(b"other"), size: 5 });
        assert!(read(&repack(&wrong, &manifest_from_good)).unwrap_err().contains("named after"));
        assert!(read(b"not a zip").is_err());
    }
}
