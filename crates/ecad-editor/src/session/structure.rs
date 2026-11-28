//! The machine structure in the desktop session (M8): the trees as the structure panel shows
//! them, and a person's structure edits through the shared registry.
//!
//! An edit that relabels installed equipment (renaming or moving a section or location,
//! reassigning a device, changing the convention), a proposal from tag prefixes, a global
//! operation and anything that takes something out of safety is previewed first and changes
//! nothing until confirmed (D3). Other edits apply at once, as one undo step each.

use super::Session;
use crate::change;
use crate::registry;
use ecad_model::Command;
use ecad_project::state::Quiet;
use serde::Serialize;

/// One section or location in the structure panel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StructureRow {
    pub id: String,
    /// `=CONV.DRV`, `+CAB.P`
    pub designation: String,
    pub name: String,
    pub description: String,
    pub depth: usize,
    /// Locations only: `cabinet`, `plate`, …
    pub kind: String,
    /// Sections only: marked itself.
    pub marked_safety_related: bool,
    /// Sections only: marked, or below a marked one.
    pub safety_related: bool,
    /// Tags of the devices in it.
    pub devices: Vec<String>,
}

/// Both trees and the convention.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StructureInfo {
    pub sections: Vec<StructureRow>,
    pub locations: Vec<StructureRow>,
    pub convention: ecad_model::structure::Convention,
}

/// A structure edit previewed and waiting for confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StructureChangeInfo {
    pub title: String,
    /// Devices whose printed designation changes: tag, before, after.
    pub relabelled: Vec<(String, String, String)>,
    /// Sections and locations: what, before, after.
    pub structure: Vec<(String, String, String)>,
    /// Devices whose tag changes (a proposal from tags): before, after.
    pub renamed: Vec<(String, String)>,
    /// Safety-related items it touches.
    pub safety: Vec<String>,
    /// Pages whose drawing changes (linked boxes' labels).
    pub pages: Vec<String>,
    /// What it reports: tags a proposal left alone, and why.
    pub notes: Vec<String>,
}

/// A previewed edit: its commands against the editor's revision then.
#[derive(Debug)]
pub(super) struct Pending {
    title: String,
    commands: Vec<Command>,
    revision: u64,
    info: StructureChangeInfo,
}

/// The registry operations the structure panel and the inspector use.
pub fn is_structure_operation(op: &str) -> bool {
    registry::find(op).is_some_and(|d| d.class != registry::Class::Query) && registry::structure_operation(op)
}

impl Session {
    pub(super) fn structure_info(&self) -> StructureInfo {
        let p = self.editor.project();
        let devices = |pred: &dyn Fn(&ecad_model::Device) -> bool| {
            let mut v: Vec<String> = p.devices.values().filter(|d| pred(d)).map(|d| d.tag.clone()).collect();
            v.sort();
            v
        };
        StructureInfo {
            sections: p
                .sections_in_order()
                .into_iter()
                .map(|(depth, s)| StructureRow {
                    id: s.id.0.to_string(),
                    designation: p.section_designation(s.id),
                    name: s.name.clone(),
                    description: s.description.clone(),
                    depth,
                    kind: String::new(),
                    marked_safety_related: s.safety_related,
                    safety_related: p.section_safety_related(s.id),
                    devices: devices(&|d| d.section == Some(s.id)),
                })
                .collect(),
            locations: p
                .locations_in_order()
                .into_iter()
                .map(|(depth, l)| StructureRow {
                    id: l.id.0.to_string(),
                    designation: p.location_designation(l.id),
                    name: l.name.clone(),
                    description: l.description.clone(),
                    depth,
                    kind: l.kind.label().to_owned(),
                    marked_safety_related: false,
                    safety_related: false,
                    devices: devices(&|d| d.location == Some(l.id)),
                })
                .collect(),
            convention: p.structure.convention.clone(),
        }
    }

    pub(super) fn structure_change_info(&self) -> Option<StructureChangeInfo> {
        self.structure_change.as_ref().map(|p| p.info.clone())
    }

    /// A person's structure edit (`op` from the registry, by designation and tag).
    pub(super) fn structure_edit(&mut self, op: &str, args: &serde_json::Value) {
        self.structure_change = None;
        if !is_structure_operation(op) {
            self.message = Some(format!("`{op}` is not a structure operation"));
            return;
        }
        let Some(def) = registry::find(op) else { return };
        let project = self.editor.project();
        let lowered = match registry::lower(project, op, args) {
            Ok(l) => l,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let mut after = project.clone();
        if let Err(e) = after.apply(Command::Batch(lowered.commands.clone())) {
            self.message = Some(e.to_string());
            return;
        }
        let impact = match change::compare(project, &after, &Quiet) {
            Ok(i) => i,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let weakened = change::weakened(project, &after);
        let preview = impact.relabelling()
            || def.class == registry::Class::Global
            || op == "propose_structure"
            || weakened.is_some();
        if !preview {
            let r = self.editor.run(def.title, lowered.commands);
            self.report(r);
            if self.message.is_none() {
                self.message = Some(def.title.to_owned());
            }
            return;
        }
        let renamed: Vec<(String, String)> = impact
            .devices
            .iter()
            .filter(|i| i.change == "renamed")
            .map(|i| (i.before.clone(), i.after.clone()))
            .collect();
        let tag = |id: &str| {
            uuid::Uuid::parse_str(id)
                .ok()
                .and_then(|u| project.device(ecad_model::DeviceId(u)).ok())
                .map(|d| d.tag.clone())
                .unwrap_or_default()
        };
        let mut notes: Vec<String> = lowered.result["skipped"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| format!("Left as it is: {s}"))).collect())
            .unwrap_or_default();
        if let Some(w) = weakened {
            notes.push(format!("Safety: {w}"));
        }
        let info = StructureChangeInfo {
            title: def.title.to_owned(),
            relabelled: impact.relabelled.iter().map(|i| (tag(&i.id), i.before.clone(), i.after.clone())).collect(),
            structure: impact.structure.iter().map(|i| (i.change.clone(), i.before.clone(), i.after.clone())).collect(),
            renamed,
            safety: impact.safety_direct.iter().chain(&impact.safety_indirect).cloned().collect(),
            pages: impact.pages.clone(),
            notes,
        };
        let count = info.relabelled.len();
        self.message = Some(if count > 0 {
            format!("{}: {count} devices relabelled; confirm to apply", def.title)
        } else {
            format!("{}: confirm to apply", def.title)
        });
        self.structure_change = Some(Pending {
            title: def.title.to_owned(),
            commands: lowered.commands,
            revision: self.editor.revision(),
            info,
        });
    }

    /// Apply the previewed structure edit, as one undo step, if nothing changed since.
    pub(super) fn confirm_structure_change(&mut self) {
        let Some(pending) = self.structure_change.take() else { return };
        if pending.revision != self.editor.revision() {
            self.message = Some("The project changed since this was previewed: preview it again".into());
            return;
        }
        let r = self.editor.run(&pending.title, pending.commands);
        self.report(r);
        if self.message.is_none() {
            self.message = Some(match pending.info.relabelled.len() {
                0 => pending.title,
                n => format!("{}: {n} devices relabelled", pending.title),
            });
        }
    }
}
