//! Durable immutable objects (M9, sections 4.4 and 4.7): pinned library revisions, source
//! snapshots, import reports and assets, each a file `objects/<sha256>` named by the hash of its
//! bytes, in a project or a library folder.
//!
//! This is **not** AI0's last-commit cache (`.ecad/objects`, [`crate::state::OBJECTS`]), which is
//! pruned to the current manifest after every commit. Durable objects are engineering roots:
//!
//! - written before the manifest or project file that names them is published (so a failed
//!   operation can leave an unreferenced object, never a published reference to a missing one);
//! - never overwritten: an existing object that matches its name is kept; one that doesn't is
//!   moved to `objects/damaged/` and the right bytes written;
//! - never deleted by any automatic step. Unreferenced objects are listed, not removed.
//! - checked against their names whenever read: a missing or damaged object is reported with
//!   what needs it and blocks what depends on it.

use crate::{ProjectError, Result, io};
use ecad_model::product::{is_sha256, sha256_hex};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The folder of durable objects, in a project or a library.
pub const DIR: &str = "objects";
/// Where damaged objects are moved, never deleted.
pub const DAMAGED: &str = "objects/damaged";
/// The largest object accepted (a data sheet, a footprint outline).
pub const MAX_OBJECT: u64 = 64 << 20;

thread_local! {
    /// Fault injection for tests: fail the n-th object write (0-based) of this thread.
    static FAIL_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// For fault-injection tests: make this thread's `n`-th durable write from now fail as a crash
/// would (`None`: stop failing).
pub fn fail_write_at(n: Option<usize>) {
    FAIL_AT.with(|f| f.set(n));
    WRITES.with(|w| w.set(0));
}

pub(crate) fn injected_fault(what: &Path) -> Result<()> {
    let n = WRITES.with(|w| {
        let n = w.get();
        w.set(n + 1);
        n
    });
    if FAIL_AT.with(|f| f.get()) == Some(n) {
        return Err(ProjectError::Io { path: what.to_owned(), source: std::io::Error::other("injected fault") });
    }
    Ok(())
}

fn canonical(dir: &Path, what: &str) -> impl FnOnce(String) -> ProjectError {
    let path = dir.join(what);
    move |reason| ProjectError::Canonical { path, reason }
}

/// Write `bytes` as a durable object in `dir` and return its name. Already there and intact:
/// nothing written. There but damaged: moved to `objects/damaged/`, then written.
pub fn write(dir: &Path, bytes: &[u8]) -> Result<String> {
    let name = write_one(dir, bytes)?;
    crate::store::sync_dir(&dir.join(DIR));
    Ok(name)
}

/// [`write`] for many objects, the folder synced once at the end (each file is synced as it
/// is written). Returns their names in order.
pub fn write_all<'a>(dir: &Path, items: impl IntoIterator<Item = &'a [u8]>) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for bytes in items {
        names.push(write_one(dir, bytes)?);
    }
    crate::store::sync_dir(&dir.join(DIR));
    Ok(names)
}

fn write_one(dir: &Path, bytes: &[u8]) -> Result<String> {
    let name = sha256_hex(bytes);
    if bytes.len() as u64 > MAX_OBJECT {
        return Err(ProjectError::Canonical {
            path: dir.join(DIR).join(&name),
            reason: format!("an object over {} MB", MAX_OBJECT >> 20),
        });
    }
    let rel = format!("{DIR}/{name}");
    crate::state::check_on_disk(dir, &rel).map_err(canonical(dir, &rel))?;
    let objects = dir.join(DIR);
    std::fs::create_dir_all(&objects).map_err(io(&objects))?;
    let path = objects.join(&name);
    match read_checked(&path, &name) {
        Ok(Some(_)) => return Ok(name),
        Ok(None) => {}
        Err(_) => quarantine(dir, &name)?,
    }
    injected_fault(&path)?;
    // The staging file: checked like the object, created new (no link followed, F05).
    let tmp_rel = format!("{DIR}/{name}.ecad-new");
    let tmp = crate::library::guard(dir, &tmp_rel)?;
    if tmp.exists() {
        std::fs::remove_file(&tmp).map_err(io(&tmp))?;
    }
    {
        use std::io::Write;
        let mut f = crate::library::create_new(&tmp)?;
        f.write_all(bytes).map_err(io(&tmp))?;
        f.sync_all().map_err(io(&tmp))?;
    }
    std::fs::rename(&tmp, &path).map_err(io(&path))?;
    Ok(name)
}

/// Read an object, checked against its name: `Ok(None)` when it isn't there, an error when it
/// is but doesn't match (damaged) or can't be read.
pub fn read(dir: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    if !is_sha256(name) {
        return Err(ProjectError::Canonical { path: dir.join(DIR).join(name), reason: "not an object name".into() });
    }
    let rel = format!("{DIR}/{name}");
    crate::state::check_on_disk(dir, &rel).map_err(canonical(dir, &rel))?;
    read_checked(&dir.join(DIR).join(name), name)
}

fn read_checked(path: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(path)(e)),
        Ok(m) if !m.file_type().is_file() => {
            return Err(ProjectError::Canonical { path: path.to_owned(), reason: "not a plain file".into() });
        }
        Ok(m) if m.len() > MAX_OBJECT => {
            return Err(ProjectError::Canonical { path: path.to_owned(), reason: "damaged: too large".into() });
        }
        Ok(_) => {}
    }
    let bytes = std::fs::read(path).map_err(io(path))?;
    if sha256_hex(&bytes) != name {
        return Err(ProjectError::Canonical {
            path: path.to_owned(),
            reason: "damaged: doesn't match its hash".into(),
        });
    }
    Ok(Some(bytes))
}

/// Move a damaged object to `objects/damaged/<name>[.n]`: never overwritten, never deleted.
pub fn quarantine(dir: &Path, name: &str) -> Result<()> {
    if !is_sha256(name) {
        return Err(ProjectError::Canonical { path: dir.join(DIR).join(name), reason: "not an object name".into() });
    }
    let from = crate::library::guard(dir, &format!("{DIR}/{name}"))?;
    crate::state::check_on_disk(dir, DAMAGED)
        .map_err(|reason| ProjectError::Canonical { path: dir.join(DAMAGED), reason })?;
    let damaged = dir.join(DAMAGED);
    std::fs::create_dir_all(&damaged).map_err(io(&damaged))?;
    let mut n = 0;
    let to = loop {
        let leaf = if n == 0 { name.to_owned() } else { format!("{name}.{n}") };
        let to = crate::library::guard(dir, &format!("{DAMAGED}/{leaf}"))?;
        if std::fs::symlink_metadata(&to).is_err() {
            break to;
        }
        n += 1;
    };
    std::fs::rename(&from, &to).map_err(io(&from))?;
    crate::store::sync_dir(&damaged);
    Ok(())
}

/// The object names present in `dir` (damaged ones included, unverified).
pub fn present(dir: &Path) -> Result<BTreeSet<String>> {
    let objects = dir.join(DIR);
    let entries = match std::fs::read_dir(&objects) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(io(&objects)(e)),
    };
    let mut out = BTreeSet::new();
    for e in entries {
        let e = e.map_err(io(&objects))?;
        let name = e.file_name().to_string_lossy().into_owned();
        if is_sha256(&name) {
            out.insert(name);
        }
    }
    Ok(out)
}

/// What a folder's durable objects hold against what is referenced.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Report {
    /// Referenced and absent, with what needs each.
    pub missing: Vec<(String, String)>,
    /// Referenced and not matching their hash, with what needs each.
    pub damaged: Vec<(String, String)>,
    /// Present and referenced by nothing: listed, never deleted.
    pub unreferenced: Vec<String>,
}

impl Report {
    pub fn intact(&self) -> bool {
        self.missing.is_empty() && self.damaged.is_empty()
    }
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.missing.is_empty() {
            let l: Vec<String> = self.missing.iter().map(|(n, w)| format!("{} ({w})", &n[..12.min(n.len())])).collect();
            parts.push(format!("missing: {}", l.join(", ")));
        }
        if !self.damaged.is_empty() {
            let l: Vec<String> = self.damaged.iter().map(|(n, w)| format!("{} ({w})", &n[..12.min(n.len())])).collect();
            parts.push(format!("damaged: {}", l.join(", ")));
        }
        if !self.unreferenced.is_empty() {
            parts.push(format!("{} unreferenced (kept)", self.unreferenced.len()));
        }
        if parts.is_empty() { "all objects present and intact".into() } else { parts.join("; ") }
    }
}

/// Check every referenced object (name → what needs it) and list unreferenced ones. With
/// `repair`, damaged objects are moved to `objects/damaged/` (never deleted).
pub fn verify(dir: &Path, referenced: &BTreeMap<String, String>, repair: bool) -> Result<Report> {
    let mut r = Report::default();
    for (name, what) in referenced {
        match read(dir, name) {
            Ok(Some(_)) => {}
            Ok(None) => r.missing.push((name.clone(), what.clone())),
            Err(_) => {
                if repair && dir.join(DIR).join(name).exists() {
                    quarantine(dir, name)?;
                }
                r.damaged.push((name.clone(), what.clone()));
            }
        }
    }
    r.unreferenced = present(dir)?.into_iter().filter(|n| !referenced.contains_key(n)).collect();
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_are_content_addressed_kept_and_quarantined_never_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let name = write(dir.path(), b"revision").unwrap();
        assert_eq!(name, sha256_hex(b"revision"));
        assert_eq!(read(dir.path(), &name).unwrap().unwrap(), b"revision");
        assert_eq!(write(dir.path(), b"revision").unwrap(), name, "written once");
        // Damaged on disk: read refuses; a write moves it aside and restores it.
        std::fs::write(dir.path().join(DIR).join(&name), b"tampered").unwrap();
        assert!(read(dir.path(), &name).is_err());
        let referenced: BTreeMap<String, String> = [(name.clone(), "product A".to_owned())].into();
        let report = verify(dir.path(), &referenced, false).unwrap();
        assert_eq!(report.damaged.len(), 1);
        write(dir.path(), b"revision").unwrap();
        assert_eq!(read(dir.path(), &name).unwrap().unwrap(), b"revision");
        assert_eq!(std::fs::read(dir.path().join(DAMAGED).join(&name)).unwrap(), b"tampered");
        // Unreferenced: listed, kept.
        let other = write(dir.path(), b"other").unwrap();
        let report = verify(dir.path(), &referenced, false).unwrap();
        assert!(report.intact());
        assert_eq!(report.unreferenced, std::slice::from_ref(&other));
        assert!(dir.path().join(DIR).join(&other).exists());
        // Missing: reported.
        std::fs::remove_file(dir.path().join(DIR).join(&name)).unwrap();
        assert_eq!(verify(dir.path(), &referenced, false).unwrap().missing.len(), 1);
        assert!(read(dir.path(), "../x").is_err());
    }
}
