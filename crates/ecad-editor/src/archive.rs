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

/// Archive the project in `dir` into the file `out` (outside the project folder).
pub fn archive(dir: &Path, out: &Path) -> Result<Summary, String> {
    let dir_abs = std::fs::canonicalize(dir).map_err(e)?;
    let out_parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let out_parent = std::fs::canonicalize(out_parent).map_err(|x| format!("{}: {x}", out_parent.display()))?;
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
    let tmp = out.with_extension("ecad-archive-new");
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|x| format!("{}: {x}", tmp.display()))?;
        f.write_all(&bytes).and_then(|()| f.sync_all()).map_err(|x| format!("{}: {x}", tmp.display()))?;
    }
    std::fs::rename(&tmp, out).map_err(|x| format!("{}: {x}", out.display()))?;
    Ok(Summary {
        revision,
        files: files.len(),
        objects: n_objects,
        baselines: lc::baselines(dir).map_err(e)?.len(),
        bytes: bytes.len() as u64,
    })
}

fn staging_for(target: &Path) -> Result<PathBuf, String> {
    let name = target.file_name().and_then(|n| n.to_str()).ok_or("the target needs a folder name")?;
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    Ok(parent.join(format!(".{name}.ecad-restore-{}", std::process::id())))
}

/// Restore the archive `file` into the new folder `target` (absent or empty).
pub fn restore(file: &Path, target: &Path) -> Result<Summary, String> {
    match std::fs::read_dir(target) {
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
    let staging = staging_for(target)?;
    if std::fs::symlink_metadata(&staging).is_ok() {
        return Err(format!("{} is in the way: remove it first", staging.display()));
    }
    std::fs::create_dir_all(&staging).map_err(|x| format!("{}: {x}", staging.display()))?;
    let result = write_and_verify(&staging, &archive);
    match result {
        Ok(summary) => {
            if target.exists() {
                std::fs::remove_dir(target).map_err(|x| format!("{}: {x}", target.display()))?;
            }
            std::fs::rename(&staging, target).map_err(|x| format!("{}: {x}", target.display()))?;
            Ok(summary)
        }
        Err(why) => {
            let _ = std::fs::remove_dir_all(&staging);
            Err(format!("not restored: {why}"))
        }
    }
}

fn write_and_verify(staging: &Path, archive: &ecad_exchange::archive::Archive) -> Result<Summary, String> {
    use std::io::Write;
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
    if v.committed.is_none() {
        return Err("the archive has no committed manifest".into());
    }
    if !v.clean() || !v.unexpected.is_empty() {
        return Err(format!("the restored project doesn't match its committed manifest: {}", v.summary()));
    }
    if v.committed.as_ref().map(ToString::to_string) != Some(archive.manifest.revision.clone()) {
        return Err("the archive's revision doesn't match its committed manifest".into());
    }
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
    let roots = lc::roots(dir).map_err(e)?;
    objects::verify(dir, &roots, repair).map_err(e)
}
