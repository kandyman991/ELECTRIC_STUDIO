//! Portable template libraries. Each immutable revision is a standalone JSON file.

use ecad_model::templates::Template;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_REVISION_BYTES: u64 = 8 * 1024 * 1024;

fn revision_path(root: &Path, name: &str, revision: u32) -> Result<PathBuf, String> {
    if name.len() > 160
        || !name.contains('.')
        || revision == 0
        || !name.split('.').all(|segment| {
            !segment.is_empty() && segment.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        })
    {
        return Err("expected a namespaced circuit name and positive revision".into());
    }
    Ok(root.join(format!("{name}@{revision}.json")))
}

pub fn read(path: &Path) -> Result<Template, String> {
    let mut bytes = Vec::new();
    let metadata = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    file.take(MAX_REVISION_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_REVISION_BYTES {
        return Err(format!("{} exceeds the circuit revision size limit", path.display()));
    }
    let template: Template = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    template.validate().map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(template)
}

pub fn load(root: &Path, name: &str, revision: u32) -> Result<Template, String> {
    let path = revision_path(root, name, revision)?;
    let template = read(&path)?;
    if template.name != name || template.revision != revision {
        return Err(format!("{} does not contain {name}@{revision}", path.display()));
    }
    Ok(template)
}

pub fn publish(root: &Path, template: &Template) -> Result<PathBuf, String> {
    template.validate().map_err(|e| e.to_string())?;
    let path = revision_path(root, &template.name, template.revision)?;
    let bytes = serde_json::to_vec(template).map_err(|e| e.to_string())?;
    if bytes.len() as u64 + 1 > MAX_REVISION_BYTES {
        return Err("circuit revision exceeds the library size limit".into());
    }
    std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let mut staging = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    staging
        .write_all(&bytes)
        .and_then(|_| staging.write_all(b"\n"))
        .and_then(|_| staging.as_file().sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    staging.persist_noclobber(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::store::sync_dir(root);
    Ok(path)
}
