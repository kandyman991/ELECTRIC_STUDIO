//! Portable functional module libraries (M16), beside the circuit template libraries: each
//! immutable revision is one standalone JSON file `<name>@<revision>.json` holding the
//! definition and every circuit template it pins, so an entry needs no other library to be
//! instantiated. Publishing validates the entry first and never replaces an existing revision.

use ecad_model::modules::{Definition, Resolved};
use ecad_model::templates::{Template, standard};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_REVISION_BYTES: u64 = 16 * 1024 * 1024;

/// One library entry, as listed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Entry {
    pub name: String,
    pub revision: u32,
    pub title: String,
    pub digest: String,
    pub templates: Vec<String>,
}

fn revision_path(root: &Path, name: &str, revision: u32) -> Result<PathBuf, String> {
    if name.len() > 160
        || !name.contains('.')
        || revision == 0
        || !name.split('.').all(|segment| {
            !segment.is_empty() && segment.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        })
    {
        return Err("expected a namespaced module name and positive revision".into());
    }
    Ok(root.join(format!("{name}@{revision}.json")))
}

/// Read and admit one entry file: the definition and its pinned templates must validate.
pub fn read(path: &Path) -> Result<Resolved, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_REVISION_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_REVISION_BYTES {
        return Err(format!("{} exceeds the module revision size limit", path.display()));
    }
    let resolved: Resolved = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    resolved.validate().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(resolved)
}

/// One revision by name; the file must hold exactly that revision.
pub fn load(root: &Path, name: &str, revision: u32) -> Result<Resolved, String> {
    let path = revision_path(root, name, revision)?;
    let resolved = read(&path)?;
    if resolved.definition.name != name || resolved.definition.revision != revision {
        return Err(format!("{} does not contain {name}@{revision}", path.display()));
    }
    Ok(resolved)
}

/// Every admissible revision in the library, by name and revision. A file that fails
/// admission is reported, not skipped silently.
pub fn list(root: &Path) -> Result<(Vec<Entry>, Vec<String>), String> {
    let mut entries = Vec::new();
    let mut rejected = Vec::new();
    let read_dir = match std::fs::read_dir(root) {
        Ok(read_dir) => read_dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((entries, rejected)),
        Err(e) => return Err(format!("{}: {e}", root.display())),
    };
    let mut paths: Vec<PathBuf> = read_dir
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "json")
                && p.file_name().is_some_and(|n| n.to_string_lossy().contains('@'))
        })
        .collect();
    paths.sort();
    for path in paths {
        match read(&path) {
            Ok(resolved) => {
                let expected = format!("{}.json", resolved.definition.key());
                if path.file_name().is_none_or(|n| n.to_string_lossy() != expected) {
                    rejected.push(format!("{}: file name does not match its content", path.display()));
                    continue;
                }
                let digest = resolved.digest().map_err(|e| e.to_string())?;
                entries.push(Entry {
                    name: resolved.definition.name.clone(),
                    revision: resolved.definition.revision,
                    title: resolved.definition.title.clone(),
                    digest,
                    templates: resolved.templates.keys().cloned().collect(),
                });
            }
            Err(error) => rejected.push(error),
        }
    }
    Ok((entries, rejected))
}

/// Resolve a definition's pinned templates from a circuit template library (built-in `iec.`
/// circuits from the program). A missing template, a different digest, or an unreadable file is
/// an error naming the dependency.
pub fn assemble(definition: Definition, circuits: &Path) -> Result<Resolved, String> {
    let mut templates = std::collections::BTreeMap::new();
    for (key, circuit) in &definition.circuits {
        let reference = &circuit.template;
        let template: Template = if reference.name.starts_with("iec.") {
            standard::get(&reference.name, reference.revision).map_err(|e| e.to_string())?
        } else {
            crate::circuit_library::load(circuits, &reference.name, reference.revision)
                .map_err(|e| format!("missing dependency of circuit {key}: {e}"))?
        };
        let digest = template.digest().map_err(|e| e.to_string())?;
        if digest != reference.digest {
            return Err(format!(
                "incompatible dependency of circuit {key}: {} has digest {digest}, the module pins {}",
                reference.key(),
                reference.digest
            ));
        }
        templates.insert(reference.key(), template);
    }
    let resolved = Resolved { definition, templates };
    resolved.validate().map_err(|e| e.to_string())?;
    Ok(resolved)
}

/// Publish an admitted revision. An existing revision is never replaced: the same name and
/// revision with other content would make the library ambiguous.
pub fn publish(root: &Path, resolved: &Resolved) -> Result<PathBuf, String> {
    resolved.validate().map_err(|e| e.to_string())?;
    let path = revision_path(root, &resolved.definition.name, resolved.definition.revision)?;
    let bytes = serde_json::to_vec_pretty(resolved).map_err(|e| e.to_string())?;
    if bytes.len() as u64 + 1 > MAX_REVISION_BYTES {
        return Err("module revision exceeds the library size limit".into());
    }
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let mut staging = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    staging
        .write_all(&bytes)
        .and_then(|_| staging.write_all(b"\n"))
        .and_then(|_| staging.as_file().sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    staging
        .persist_noclobber(&path)
        .map_err(|e| format!("{}: {e} (a published revision is immutable; publish a new revision)", path.display()))?;
    crate::store::sync_dir(root);
    Ok(path)
}
