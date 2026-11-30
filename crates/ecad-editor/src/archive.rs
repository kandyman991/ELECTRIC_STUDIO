//! Project archive and restore on disk (S1e, section 4.7, D38, D43).
//!
//! - [`archive`] writes one file with every project and workflow file, the committed manifest,
//!   the retained last-committed contents and every durable object anything references (the
//!   working project, every baseline's files, objects and issued documents). The folder must
//!   verify clean and every referenced object be present and intact: an incomplete archive is
//!   refused, naming what is missing and what needs it. Unreferenced objects are not archived.
//! - [`restore`] admits an untrusted archive ([`ecad_exchange::archive::read`]: bounded, no
//!   traversal, links, duplicates or bombs, every entry matching the manifest), writes it into
//!   a new staging folder beside the target, and verifies it there: the committed manifest
//!   clean, every baseline complete, every referenced object present and intact, the project
//!   loading. Only then is the staging folder renamed into place; any failure removes the
//!   staging folder and leaves the target untouched. A restore never writes into an existing
//!   project.

use ecad_project::lifecycle as lc;
use ecad_project::state::{self, Quiet};
use ecad_project::{objects, store};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub revision: String,
    pub files: usize,
    pub objects: usize,
    pub baselines: usize,
    pub bytes: u64,
}

fn e<E: std::fmt::Display>(x: E) -> String {
    x.to_string()
}

/// Resolve the destination's parent once; never follow a link at the destination leaf.
fn destination(path: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("the destination needs a name")?;
    state::check_path(name)?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let parent = std::fs::canonicalize(parent).map_err(e)?;
    state::check_on_disk(&parent, name)?;
    let path = parent.join(name);
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
            return Err("the destination is a reparse point".into());
        }
    }
    Ok(path)
}

/// Archive the project in `dir` into a new file `out` (outside the project folder).
pub fn archive(dir: &Path, out: &Path) -> Result<Summary, String> {
    let dir_abs = std::fs::canonicalize(dir).map_err(e)?;
    let out = destination(out)?;
    let out_parent = out.parent().ok_or("archive destination has no parent")?;
    if out_parent.starts_with(&dir_abs) {
        return Err("write the archive outside the project folder".into());
    }
    let _lock = store::Lock::take(dir).map_err(e)?;
    store::recover(dir).map_err(e)?;
    let v = state::verify(dir, &Quiet).map_err(e)?;
    if v.committed.is_none() {
        return Err("the project has no committed manifest yet: save it once in this version".into());
    }
    if !v.clean() {
        return Err(format!("not archived: {}", v.summary()));
    }
    let manifest = state::read_manifest(dir).map_err(e)?.ok_or("no committed manifest")?;
    if !manifest.content_matches_files() {
        return Err("the committed content digest does not match the engineering file hashes".into());
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let read = |rel: &str| -> Result<Vec<u8>, String> {
        state::check_on_disk(dir, rel)?;
        std::fs::read(dir.join(rel)).map_err(|x| format!("{rel}: {x}"))
    };
    for path in manifest.files.keys().chain(manifest.workflow.keys()) {
        files.push((path.clone(), read(path)?));
    }
    files.push((state::MANIFEST.to_owned(), read(state::MANIFEST)?));
    // The retained contents of the committed generation (D43: the comparison with the last
    // commit needs them).
    let retained: std::collections::BTreeSet<&String> = manifest
        .files
        .values()
        .chain(manifest.workflow.values().filter(|_| manifest.retains_workflow))
        .map(|e| &e.sha256)
        .collect();
    for sha in retained {
        let rel = format!("{}/{sha}", state::OBJECTS);
        let bytes = read(&rel)?;
        if state::sha256(&bytes) != *sha {
            return Err(format!(
                "not archived: retained contents {rel} are damaged; restore the committed files first"
            ));
        }
        files.push((rel, bytes));
    }
    // Durable objects: everything reachable from the roots, present and intact.
    lc::validate_references(dir).map_err(e)?;
    for (baseline, _) in lc::baselines(dir).map_err(e)? {
        let integrity = lc::verify_baseline(dir, &baseline, false).map_err(e)?;
        if !integrity.complete() {
            return Err(integrity.summary());
        }
    }
    let roots = lc::roots(dir).map_err(e)?;
    let report = objects::verify(dir, &roots, false).map_err(e)?;
    if !report.intact() {
        return Err(format!("not archived, the project is incomplete: {}", report.summary()));
    }
    let n_objects = roots.len();
    for name in roots.keys() {
        let bytes = objects::read(dir, name).map_err(e)?.ok_or_else(|| format!("object {name} is missing"))?;
        files.push((format!("{}/{name}", objects::DIR), bytes));
    }
    let revision = manifest.revision().to_string();
    let bytes = ecad_exchange::archive::write(&files, &revision, &lc::now())?;
    // Written beside its target, then renamed: never a half-written archive.
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(out_parent).map_err(e)?;
    tmp.write_all(&bytes).and_then(|()| tmp.as_file().sync_all()).map_err(e)?;
    tmp.persist_noclobber(&out).map_err(e)?;
    sync_folder(out_parent)?;
    Ok(Summary {
        revision,
        files: files.len(),
        objects: n_objects,
        baselines: lc::baselines(dir).map_err(e)?.len(),
        bytes: bytes.len() as u64,
    })
}

fn sync_folder(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    std::fs::File::open(path).and_then(|f| f.sync_all()).map_err(e)?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Restore the archive `file` into the new folder `target` (absent or empty).
pub fn restore(file: &Path, target: &Path) -> Result<Summary, String> {
    let target = destination(target)?;
    match std::fs::read_dir(&target) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(format!("{} is not empty: restore into a new folder", target.display()));
            }
        }
        Err(x) if x.kind() == std::io::ErrorKind::NotFound => {}
        Err(x) => return Err(format!("{}: {x}", target.display())),
    }
    let bytes = ecad_project::read_bounded(file, ecad_exchange::archive::LIMITS.max_file).map_err(e)?;
    let archive = ecad_exchange::archive::read(&bytes)?;
    let parent = target.parent().ok_or("restore destination has no parent")?;
    let staging = tempfile::Builder::new().prefix(".ecad-restore-").tempdir_in(parent).map_err(e)?;
    let summary = write_and_verify(staging.path(), &archive).map_err(|why| format!("not restored: {why}"))?;
    // Check the destination again after staging; never remove a nonempty directory or a link.
    if destination(&target)? != target {
        return Err("restore destination changed during staging".into());
    }
    if target.exists() {
        std::fs::remove_dir(&target).map_err(|x| format!("{}: {x}", target.display()))?;
    }
    std::fs::rename(staging.path(), &target).map_err(|x| format!("{}: {x}", target.display()))?;
    sync_folder(parent)?;
    Ok(summary)
}

fn write_and_verify(staging: &Path, archive: &ecad_exchange::archive::Archive) -> Result<Summary, String> {
    use std::io::Write;
    for folder in ["pages", "symbols", "underlays"] {
        std::fs::create_dir(staging.join(folder)).map_err(e)?;
    }
    for (path, bytes) in &archive.files {
        state::check_path(path)?;
        let target = staging.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|x| format!("{}: {x}", parent.display()))?;
        }
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|x| format!("{path}: {x}"))?;
        f.write_all(bytes).map_err(|x| format!("{path}: {x}"))?;
        f.sync_all().map_err(|x| format!("{path}: {x}"))?;
    }
    // The restored folder must be exactly a committed project.
    let v = state::verify(staging, &Quiet).map_err(e)?;
    let manifest = state::read_manifest(staging).map_err(e)?.ok_or("the archive has no committed manifest")?;
    if !manifest.content_matches_files() {
        return Err("the restored content digest does not match the engineering file hashes".into());
    }
    if !v.clean() || !v.unexpected.is_empty() {
        return Err(format!("the restored project doesn't match its committed manifest: {}", v.summary()));
    }
    if v.committed.as_ref().map(ToString::to_string) != Some(archive.manifest.revision.clone()) {
        return Err("the archive's revision doesn't match its committed manifest".into());
    }
    lc::validate_references(staging).map_err(e)?;
    let baselines = lc::baselines(staging).map_err(e)?;
    for (b, _) in &baselines {
        let integrity = lc::verify_baseline(staging, b, false).map_err(e)?;
        if !integrity.complete() {
            return Err(integrity.summary());
        }
    }
    let roots = lc::roots(staging).map_err(e)?;
    let report = objects::verify(staging, &roots, false).map_err(e)?;
    if !report.intact() {
        return Err(format!("objects: {}", report.summary()));
    }
    // Flush each containing directory before publishing the verified folder.
    let folders: std::collections::BTreeSet<_> = archive
        .files
        .iter()
        .filter_map(|(path, _)| Path::new(path).parent())
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    for folder in folders.iter().rev() {
        sync_folder(&staging.join(folder))?;
    }
    if staging.join(".ecad").is_dir() {
        sync_folder(&staging.join(".ecad"))?;
    }
    sync_folder(staging)?;
    Ok(Summary {
        revision: archive.manifest.revision.clone(),
        files: archive.files.len(),
        objects: roots.len(),
        baselines: baselines.len(),
        bytes: archive.files.iter().map(|(_, b)| b.len() as u64).sum(),
    })
}

/// Every object's state in the folder: referenced and missing or damaged (with what needs
/// each), and unreferenced (listed, never deleted here). With `repair`, damaged objects are
/// moved to `objects/damaged/`.
pub fn verify_objects(dir: &Path, repair: bool) -> Result<objects::Report, String> {
    // Quarantine must not race a lifecycle commit or object staging.
    let _lock = if repair {
        let lock = store::Lock::take(dir).map_err(e)?;
        store::recover(dir).map_err(e)?;
        Some(lock)
    } else {
        None
    };
    let roots = lc::roots(dir).map_err(e)?;
    objects::verify(dir, &roots, repair).map_err(e)
}
