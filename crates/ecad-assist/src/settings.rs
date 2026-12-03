//! The assistant's settings and per-project data-access policy, kept **outside the project
//! folder**, in the person's own settings file:
//!
//! - the local endpoint and the chosen model (per person, per computer);
//! - for each project folder, whether the assistant may read it (**off unless a person turned it
//!   on for that folder**) and which confidential values are never given to a model.
//!
//! Turning the assistant on or off is not an engineering change: it doesn't touch the project's
//! files, its revision or any approval (owner decision D-AI1-1). Conversations are never saved.

use crate::error::{AssistError, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The settings file's name.
pub const FILE: &str = "assistant.json";
/// Overrides the settings file's location (tests, portable installs).
pub const ENV: &str = "ECAD_ASSIST_SETTINGS";
const MAX: u64 = 1 << 20;

/// Confidential values a model is never given (their exact text is redacted from every query
/// result before it reaches the model).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Excluded {
    /// The title block's customer.
    Customer,
    /// The title block's plant or machine name.
    Plant,
    /// Free-text notes: numbering reservations and retirements, product verification notes.
    Notes,
    /// People's names: designer, revision authors, verifiers.
    People,
}

impl Excluded {
    pub const ALL: [Excluded; 4] = [Excluded::Customer, Excluded::Plant, Excluded::Notes, Excluded::People];

    pub fn label(self) -> &'static str {
        match self {
            Excluded::Customer => "customer",
            Excluded::Plant => "plant",
            Excluded::Notes => "notes",
            Excluded::People => "people's names",
        }
    }
}

/// One project folder's policy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectPolicy {
    /// The assistant may read this project (through its read-only queries).
    pub enabled: bool,
    /// What is never given to a model.
    pub exclude: BTreeSet<Excluded>,
}

impl Default for ProjectPolicy {
    /// Off; customer, plant and notes excluded (architecture 11.6).
    fn default() -> Self {
        ProjectPolicy { enabled: false, exclude: [Excluded::Customer, Excluded::Plant, Excluded::Notes].into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    /// The local provider's address (loopback only; checked when used).
    pub endpoint: String,
    /// The chosen model; none until a person picks one.
    pub model: Option<String>,
    /// Per project folder (see [`project_key`]).
    pub projects: BTreeMap<String, ProjectPolicy>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { endpoint: crate::endpoint::DEFAULT.into(), model: None, projects: BTreeMap::new() }
    }
}

/// A project folder's key: its canonical path. A moved or copied project starts with the
/// assistant off again.
pub fn project_key(dir: &Path) -> String {
    let p = dir.canonicalize().unwrap_or_else(|_| std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned()));
    p.to_str().map_or_else(
        || format!("encoded-path:{}", ecad_model::product::sha256_hex(p.as_os_str().as_encoded_bytes())),
        str::to_owned,
    )
}

/// Where the settings file is: `$ECAD_ASSIST_SETTINGS`, else the platform's per-user
/// configuration folder (`%APPDATA%\Electric Studio`, `~/Library/Application Support/Electric
/// Studio`, `$XDG_CONFIG_HOME/electric-studio` or `~/.config/electric-studio`).
pub fn default_path() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os(ENV).filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("APPDATA").map(|d| d.join("Electric Studio"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support/Electric Studio"))
    } else {
        var("XDG_CONFIG_HOME")
            .map(|d| d.join("electric-studio"))
            .or_else(|| var("HOME").map(|h| h.join(".config/electric-studio")))
    };
    dir.map(|d| d.join(FILE)).ok_or_else(|| AssistError::Settings("no per-user configuration folder".into()))
}

/// Resolve the settings destination and refuse paths inside the active project, including
/// directory aliases. Paths in another project folder are also refused.
pub fn project_settings_path(path: &Path, project: &Path) -> Result<PathBuf> {
    let err = |e: std::io::Error| AssistError::Settings(format!("{}: {e}", path.display()));
    let absolute = std::path::absolute(path).map_err(err)?;
    let project = project.canonicalize().map_err(err)?;
    let mut existing = absolute.as_path();
    let mut suffix = Vec::new();
    let resolved = loop {
        match existing.canonicalize() {
            Ok(p) => break p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let name = existing.file_name().ok_or_else(|| err(e))?;
                suffix.push(name);
                existing = existing.parent().ok_or_else(|| AssistError::Settings("no settings parent".into()))?;
            }
            Err(e) => return Err(err(e)),
        }
    };
    let candidate = suffix.into_iter().rev().fold(resolved, |p, name| p.join(name));
    if candidate.starts_with(project) || candidate.ancestors().skip(1).any(|p| p.join("project.json").is_file()) {
        return Err(AssistError::Settings("assistant settings must be outside the project folder".into()));
    }
    Ok(candidate)
}

impl Settings {
    /// Read the settings; a missing file gives the defaults (assistant off everywhere). A
    /// damaged file is an error, never read as "on".
    pub fn load(path: &Path) -> Result<Settings> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(e) => return Err(AssistError::Settings(format!("{}: {e}", path.display()))),
        };
        let meta = file.metadata().map_err(|e| AssistError::Settings(format!("{}: {e}", path.display())))?;
        if !meta.is_file() {
            return Err(AssistError::Settings(format!("{}: expected a regular settings file", path.display())));
        }
        let mut bytes = Vec::new();
        file.take(MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| AssistError::Settings(format!("{}: {e}", path.display())))?;
        if bytes.len() as u64 > MAX {
            return Err(AssistError::Settings(format!("{}: larger than {MAX} bytes", path.display())));
        }
        serde_json::from_slice(&bytes).map_err(|e| AssistError::Settings(format!("{}: {e}", path.display())))
    }

    /// Write the settings atomically (a temporary file renamed over the old one).
    pub fn save(&self, path: &Path) -> Result<()> {
        let err = |e: std::io::Error| AssistError::Settings(format!("{}: {e}", path.display()));
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(dir).map_err(err)?;
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|e| AssistError::Settings(e.to_string()))?;
        bytes.push(b'\n');
        if bytes.len() as u64 > MAX {
            return Err(AssistError::Settings(format!("{}: larger than {MAX} bytes", path.display())));
        }
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(err)?;
        tmp.write_all(&bytes).map_err(err)?;
        tmp.persist(path).map_err(|e| err(e.error))?;
        Ok(())
    }

    /// The policy of the project at `key` (off when never set).
    pub fn policy(&self, key: &str) -> ProjectPolicy {
        self.projects.get(key).cloned().unwrap_or_default()
    }

    pub fn set_policy(&mut self, key: &str, policy: ProjectPolicy) {
        if policy == ProjectPolicy::default() {
            self.projects.remove(key);
        } else {
            self.projects.insert(key.to_owned(), policy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_round_trips_and_damage_is_never_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg").join(FILE);
        let mut s = Settings::load(&path).unwrap();
        assert_eq!(s, Settings::default());
        assert!(!s.policy("/any").enabled);
        assert_eq!(s.policy("/any").exclude.len(), 3);
        s.set_policy("/p", ProjectPolicy { enabled: true, ..ProjectPolicy::default() });
        s.model = Some("m".into());
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), s);
        s.set_policy("/p", ProjectPolicy::default());
        assert!(s.projects.is_empty());
        std::fs::write(&path, b"{\"projects\": {\"/p\": {\"enabled\": tru").unwrap();
        assert!(matches!(Settings::load(&path), Err(AssistError::Settings(_))));
    }
}
