//! The app's functional module tool (M16): pick a definition (retained by the project, or from a
//! module library folder the person opens), edit its parameters and interface bindings, preview
//! the impact and confirm. Everything goes through the registry's module operations, the same
//! as the CLI and MCP; the preview is the structure-change preview, confirmed explicitly with
//! [`super::UiEvent::ConfirmStructureChange`] and applied as one undo step.

use super::Session;
use crate::registry;
use ecad_model::modules::{Resolved, retained};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// What the module panel shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ModulesInfo {
    /// The module library folder opened, if any.
    pub library: Option<String>,
    /// Library entries that failed admission, with the reason.
    pub rejected: Vec<String>,
    /// Retained definitions first, then the library's (`name@revision`, unique).
    pub definitions: Vec<ModuleDefinitionInfo>,
    pub instances: Vec<ModuleInstanceInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModuleDefinitionInfo {
    pub key: String,
    pub title: String,
    /// `retained` (in the project) or `library`.
    pub origin: String,
    /// (name, default value as text, description, type: boolean, count, text, choice or
    /// quantity)
    pub parameters: Vec<(String, String, String, String)>,
    /// (name, kind, description)
    pub interfaces: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModuleInstanceInfo {
    pub id: uuid::Uuid,
    pub module: String,
    pub designation: String,
    pub section: String,
}

/// The module library the session has open.
#[derive(Debug, Default)]
pub(super) struct State {
    pub library: Option<std::path::PathBuf>,
    pub entries: BTreeMap<String, Resolved>,
    pub rejected: Vec<String>,
}

fn value_text(value: &ecad_model::templates::Value) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| {
            let unit = v.get("unit").and_then(Value::as_str).map(|u| format!(" {u}")).unwrap_or_default();
            v.get("value").map(|x| format!("{}{unit}", x.as_str().map_or_else(|| x.to_string(), str::to_owned)))
        })
        .unwrap_or_default()
}

fn definition_info(resolved: &Resolved, origin: &str) -> ModuleDefinitionInfo {
    let d = &resolved.definition;
    ModuleDefinitionInfo {
        key: d.key(),
        title: d.title.clone(),
        origin: origin.into(),
        parameters: d
            .parameters
            .iter()
            .map(|(n, p)| {
                let kind = serde_json::to_value(&p.default).ok().and_then(|v| v["type"].as_str().map(str::to_owned));
                (n.clone(), value_text(&p.default), p.description.clone(), kind.unwrap_or_default())
            })
            .collect(),
        interfaces: d
            .interfaces
            .iter()
            .map(|(n, i)| {
                let kind = serde_json::to_value(i.kind).ok().and_then(|v| v.as_str().map(str::to_owned));
                (n.clone(), kind.unwrap_or_default(), i.description.clone())
            })
            .collect(),
    }
}

impl Session {
    /// Open a module library folder: its admissible entries become selectable; the others are
    /// listed with the reason. Nothing in the project changes.
    pub(super) fn open_module_library(&mut self, path: &Path) {
        match ecad_project::module_library::list(path) {
            Ok((entries, rejected)) => {
                let mut loaded = BTreeMap::new();
                let mut problems = rejected;
                for entry in entries {
                    match ecad_project::module_library::load(path, &entry.name, entry.revision) {
                        Ok(resolved) => {
                            loaded.insert(resolved.definition.key(), resolved);
                        }
                        Err(e) => problems.push(e),
                    }
                }
                self.message = Some(format!("{} module definitions in {}", loaded.len(), path.display()));
                self.modules = State { library: Some(path.to_owned()), entries: loaded, rejected: problems };
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// A module operation by registry name. `module` in `args` may name a library entry by
    /// `name@revision`; it is sent as the complete definition. Every module change is
    /// previewed (sections, devices, safety, pages) and needs an explicit confirmation.
    pub(super) fn module_op(&mut self, op: &str, args: &Value) {
        if !registry::module_operation(op) || registry::find(op).is_some_and(|d| d.class == registry::Class::Query) {
            self.message = Some(format!("`{op}` is not a module change"));
            return;
        }
        let mut args = if args.is_null() { json!({}) } else { args.clone() };
        if let Some(key) = args.pointer("/record/library").and_then(Value::as_str).map(str::to_owned) {
            let Some(resolved) = self.modules.entries.get(&key) else {
                self.message = Some(format!("the open module library has no {key}"));
                return;
            };
            let record = &mut args["record"];
            if let Some(map) = record.as_object_mut() {
                map.remove("library");
            }
            record["module"] = serde_json::to_value(resolved).unwrap_or(Value::Null);
        }
        let ctx = self.context();
        match registry::lower_with(&ctx, self.editor.project(), op, &args) {
            Ok(l) => {
                let mut notes = Vec::new();
                for circuit in l.result["circuits"].as_array().into_iter().flatten() {
                    let devices: Vec<&str> = circuit["devices"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|d| d["designation"].as_str())
                        .collect();
                    notes.push(format!(
                        "circuit {} ({}): {}",
                        circuit["key"].as_str().unwrap_or(""),
                        circuit["template"].as_str().unwrap_or(""),
                        if devices.is_empty() { "connections only".to_owned() } else { devices.join(", ") }
                    ));
                }
                for note in l.result["notes"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    notes.push(note.to_owned());
                }
                self.stage_edit(&l.label, l.commands, notes, true);
            }
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn modules_info(&self) -> ModulesInfo {
        let project = self.editor.project();
        let kept = retained(project);
        let mut definitions: Vec<_> = kept.values().map(|r| definition_info(r, "retained")).collect();
        definitions.extend(
            self.modules
                .entries
                .values()
                .filter(|r| !kept.contains_key(&r.definition.key()))
                .map(|r| definition_info(r, "library")),
        );
        ModulesInfo {
            library: self.modules.library.as_ref().map(|p| p.display().to_string()),
            rejected: self.modules.rejected.clone(),
            definitions,
            instances: project
                .module_instances
                .values()
                .map(|i| ModuleInstanceInfo {
                    id: i.id,
                    module: i.definition.key(),
                    designation: i.configuration.designation.clone(),
                    section: format!("={}", project.section_path(i.root_section()).join(".")),
                })
                .collect(),
        }
    }
}
