//! The machine structure in the desktop session (M8): the trees as the structure panel shows
//! them, and a person's structure edits through the shared registry.
//!
//! An edit that relabels installed equipment (renaming or moving a section or location,
//! reassigning a device, changing the convention, renaming a device), a proposal from tag
//! prefixes, a global operation and anything with a safety impact is previewed first and
//! changes nothing until confirmed (D3). Other edits apply at once, as one undo step each.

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
    pub(super) fn generate_schematic(&mut self, target: super::SchematicTarget, regenerate: bool) {
        self.structure_change = None;
        let operation = if regenerate { "regenerate_circuit_schematic" } else { "generate_circuit_schematic" };
        let args = match target {
            super::SchematicTarget::Instance(id) => serde_json::json!({ "instance": id }),
            super::SchematicTarget::Device(id) => serde_json::json!({ "device": format!("id:{}", id.0) }),
        };
        let lowered = match registry::lower(self.editor.project(), operation, &args) {
            Ok(lowered) => lowered,
            Err(error) => {
                self.message = Some(error);
                return;
            }
        };
        let notes = crate::change::operation_notes(&lowered.result);
        if lowered.commands.is_empty() {
            self.message = Some(if notes.is_empty() { "The schematic is up to date".into() } else { notes.join("\n") });
            return;
        }
        self.stage_edit(&lowered.label, lowered.commands, notes, true);
    }

    pub(super) fn structure_info(&self) -> StructureInfo {
        let p = self.editor.project();
        let devices = |pred: &dyn Fn(&ecad_model::Device) -> bool| {
            let mut v: Vec<String> = p.devices.values().filter(|d| pred(d)).map(|d| p.device_selector(d.id)).collect();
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
        let lowered = match registry::lower(self.editor.project(), op, args) {
            Ok(l) => l,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let notes: Vec<String> = lowered.result["skipped"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| format!("Left as it is: {s}"))).collect())
            .unwrap_or_default();
        let always = def.class == registry::Class::Global || op == "propose_structure";
        self.stage_edit(def.title, lowered.commands, notes, always);
    }

    /// Rename the selected device: a change of its printed designation, so always previewed
    /// with every designation and safety effect, and applied only when confirmed (D3, F06).
    /// A node's rename is not a device relabelling and applies at once.
    pub(super) fn rename_device(&mut self, tag: &str) {
        self.structure_change = None;
        match self.editor.rename_commands(tag) {
            Ok(Some((label, commands))) => self.stage_edit(&label, commands, Vec::new(), true),
            Ok(None) => {
                let r = self.editor.rename_selected(tag);
                self.report(r);
            }
            Err(e) => self.report(Err(e)),
        }
    }

    /// Preview `commands` against the project; apply them at once (one undo step) unless they
    /// relabel devices, touch safety, or `always` asks for the preview.
    pub(super) fn stage_edit(&mut self, title: &str, commands: Vec<Command>, mut notes: Vec<String>, always: bool) {
        let project = self.editor.project();
        let mut after = project.clone();
        if let Err(e) = after.apply(Command::Batch(commands.clone())) {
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
        if !(always || impact.relabelling() || impact.safety() || weakened.is_some()) {
            let r = self.editor.run(title, commands);
            self.report(r);
            if self.message.is_none() {
                self.message = Some(title.to_owned());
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
        if let Some(w) = weakened {
            notes.push(format!("Safety: {w}"));
        }
        let info = StructureChangeInfo {
            title: title.to_owned(),
            relabelled: impact.relabelled.iter().map(|i| (tag(&i.id), i.before.clone(), i.after.clone())).collect(),
            structure: impact.structure.iter().map(|i| (i.change.clone(), i.before.clone(), i.after.clone())).collect(),
            renamed,
            safety: impact.safety_direct.iter().chain(&impact.safety_indirect).cloned().collect(),
            pages: impact.pages.clone(),
            notes,
        };
        let count = info.relabelled.len();
        self.message = Some(if count > 0 {
            format!("{title}: {count} devices relabelled; confirm to apply")
        } else {
            format!("{title}: confirm to apply")
        });
        self.structure_change =
            Some(Pending { title: title.to_owned(), commands, revision: self.editor.revision(), info });
    }

    /// What a renumbering preview relabels and which safety-related items it touches: the
    /// renumbering panel shows full designations, not only tags (F06).
    pub(super) fn renumbering_effects(
        &self,
        r: &ecad_model::renumber::Renumbering,
    ) -> (Vec<(String, String, String)>, Vec<String>) {
        let project = self.editor.project();
        let Ok(command) = project.renumbering_command(r) else { return Default::default() };
        let mut after = project.clone();
        if after.apply(command).is_err() {
            return Default::default();
        }
        let Ok(impact) = change::compare(project, &after, &Quiet) else { return Default::default() };
        let tag = |id: &str| {
            uuid::Uuid::parse_str(id)
                .ok()
                .and_then(|u| project.device(ecad_model::DeviceId(u)).ok())
                .map(|d| d.tag.clone())
                .unwrap_or_default()
        };
        (
            impact.relabelled.iter().map(|i| (tag(&i.id), i.before.clone(), i.after.clone())).collect(),
            impact.safety_direct.iter().chain(&impact.safety_indirect).cloned().collect(),
        )
    }

    /// Apply the previewed structure edit, as one undo step, if nothing changed since.
    pub(super) fn confirm_structure_change(&mut self) {
        let Some(pending) = self.structure_change.take() else { return };
        if pending.revision != self.editor.revision() {
            self.message = Some("The project changed since this was previewed: preview it again".into());
            return;
        }
        // A confirmed connection consumes the armed source, just like immediate wiring.
        let placed_wire = matches!(pending.commands.as_slice(), [Command::AddWire(wire)]
            if self.machine_wire_from.is_some_and(|id| wire.from == ecad_model::Endpoint::Terminal(id)));
        let r = self.editor.run(&pending.title, pending.commands);
        if r.is_ok() && placed_wire {
            self.machine_wire_from = None;
        }
        self.report(r);
        if self.message.is_none() {
            self.message = Some(match pending.info.relabelled.len() {
                0 => pending.title,
                n => format!("{}: {n} devices relabelled", pending.title),
            });
        }
    }
}
