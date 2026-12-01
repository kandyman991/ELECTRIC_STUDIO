use super::{GeneratedPage, TemplatePagePlan, build_template_page, device::build_device_page};
use crate::templates::{TemplateError, invalid};
use crate::{Command, Connection, ConnectionId, DeviceId, Function, FunctionId, Project};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Debug, Default, PartialEq)]
pub struct RegenerationPlan {
    pub commands: Vec<Command>,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverrideTarget {
    Drawing(FunctionId),
    Wire(ConnectionId),
}

/// Detach a live drawing or restore a deleted representation in a reviewed batch.
pub fn plan_override(
    project: &Project,
    instance: Uuid,
    item: OverrideTarget,
    detach: bool,
) -> Result<RegenerationPlan, TemplateError> {
    let record = project
        .template_instances
        .get(&instance)
        .and_then(|instance| instance.generation.clone())
        .ok_or_else(|| invalid("the circuit instance has no generated page"))?;
    edit_override(
        project,
        record,
        item,
        detach,
        |generated| Command::SetInstanceGeneration { id: instance, generated: Some(generated) },
        |scratch, target| plan_regeneration_with_restore(scratch, instance, Some(target)),
    )
}

pub fn plan_device_override(
    project: &Project,
    device: DeviceId,
    item: OverrideTarget,
    detach: bool,
) -> Result<RegenerationPlan, TemplateError> {
    let record =
        project.device_schematics.get(&device).cloned().ok_or_else(|| invalid("the device has no generated page"))?;
    edit_override(
        project,
        record,
        item,
        detach,
        |generated| Command::SetDeviceGeneration { id: device, generated: Some(generated) },
        |scratch, target| plan_device_regeneration_with_restore(scratch, device, Some(target)),
    )
}

fn edit_override(
    project: &Project,
    mut record: GeneratedPage,
    item: OverrideTarget,
    detach: bool,
    store: impl FnOnce(Box<GeneratedPage>) -> Command,
    regenerate: impl FnOnce(&Project, OverrideTarget) -> Result<RegenerationPlan, TemplateError>,
) -> Result<RegenerationPlan, TemplateError> {
    let valid = match item {
        OverrideTarget::Drawing(id) => {
            record.drawings.remove(&id).is_some()
                && if detach {
                    project.functions.contains_key(&id) && record.detached_drawings.insert(id)
                } else {
                    !project.functions.contains_key(&id)
                }
        }
        OverrideTarget::Wire(id) => {
            record.wires.remove(&id).is_some()
                && if detach {
                    project.connections.contains_key(&id) && record.detached_wires.insert(id)
                } else {
                    project.undrawn.contains_key(&id)
                }
        }
    };
    if !valid {
        return Err(invalid("the chosen representation does not have the requested override state"));
    }
    if detach {
        return Ok(RegenerationPlan { commands: vec![store(Box::new(record))], notes: Vec::new() });
    }
    // Restore in the same merge that owns the complete provenance record. Removing
    // a wire from that record first can invalidate its surviving continuation.
    let mut scratch = project.clone();
    let regenerated = regenerate(project, item)?;
    scratch.apply(Command::Batch(regenerated.commands.clone())).map_err(|error| invalid(error.to_string()))?;
    let restored = match item {
        OverrideTarget::Drawing(id) => scratch.functions.contains_key(&id),
        OverrideTarget::Wire(id) => scratch.connections.contains_key(&id),
    };
    if !restored {
        return Err(invalid(format!(
            "the generator could not restore the representation. {}",
            regenerated.notes.join("\n")
        )));
    }
    Ok(regenerated)
}

/// Refresh one instance while retaining hand-edited placement and drawings outside the instance.
pub fn plan_regeneration(project: &Project, id: Uuid) -> Result<RegenerationPlan, TemplateError> {
    plan_regeneration_with_restore(project, id, None)
}

fn plan_regeneration_with_restore(
    project: &Project,
    id: Uuid,
    restore: Option<OverrideTarget>,
) -> Result<RegenerationPlan, TemplateError> {
    let instance =
        project.template_instances.get(&id).ok_or_else(|| invalid(format!("unknown template instance {id}")))?;
    let base = instance.generation.as_ref().ok_or_else(|| invalid("the circuit instance has no generated page"))?;
    merge_generation(
        project,
        base,
        restore,
        |basis| build_template_page(basis, instance, None, Some(base)),
        |generated| Command::SetInstanceGeneration { id, generated: Some(generated) },
    )
}

pub fn plan_device_regeneration(project: &Project, id: DeviceId) -> Result<RegenerationPlan, TemplateError> {
    plan_device_regeneration_with_restore(project, id, None)
}

fn plan_device_regeneration_with_restore(
    project: &Project,
    id: DeviceId,
    restore: Option<OverrideTarget>,
) -> Result<RegenerationPlan, TemplateError> {
    let device = project.device(id).map_err(|error| invalid(error.to_string()))?;
    let base = project.device_schematics.get(&id).ok_or_else(|| invalid("the device has no generated page"))?;
    merge_generation(
        project,
        base,
        restore,
        |basis| build_device_page(basis, device, None, Some(base)),
        |generated| Command::SetDeviceGeneration { id, generated: Some(generated) },
    )
}

fn merge_generation(
    project: &Project,
    base: &GeneratedPage,
    restore: Option<OverrideTarget>,
    build: impl FnOnce(&Project) -> Result<TemplatePagePlan, TemplateError>,
    store: impl FnOnce(Box<GeneratedPage>) -> Command,
) -> Result<RegenerationPlan, TemplateError> {
    if !project.pages.contains_key(&base.page.id) {
        return Ok(RegenerationPlan {
            notes: vec![format!("Page {} has a deletion override", base.page.name)],
            ..RegenerationPlan::default()
        });
    }

    let mut basis = project.clone();
    for drawing in base.drawings.keys().filter(|drawing| project.functions.contains_key(drawing)) {
        basis.apply(Command::UnplaceRepresentation(*drawing)).map_err(|error| invalid(error.to_string()))?;
    }
    for wire in base.wires.keys() {
        if basis.connections.contains_key(wire) {
            basis.apply(Command::UndrawWire(*wire)).map_err(|error| invalid(error.to_string()))?;
        }
    }
    // Unplacing a managed drawing temporarily undraws every attached wire,
    // including wires a person drew independently. These are not candidates
    // for generation and must never be adopted into this scope's provenance.
    for id in project.connections.keys().filter(|id| !base.wires.contains_key(id)) {
        if basis.undrawn.contains_key(id) {
            basis.apply(Command::RemoveWire(*id)).map_err(|error| invalid(error.to_string()))?;
        }
    }
    let output = build(&basis)?;
    let mut commands = output.commands;
    let mut generated = match commands.pop() {
        Some(Command::SetInstanceGeneration { generated: Some(record), .. })
        | Some(Command::SetDeviceGeneration { generated: Some(record), .. }) => record,
        _ => return Err(invalid("regeneration produced no record")),
    };
    let mut plan = RegenerationPlan { notes: output.notes, ..Default::default() };
    let mut scratch = project.clone();
    let mut conflicts = BTreeSet::new();
    for command in commands {
        if matches!(command, Command::AddSymbol(_)) {
            apply(&mut scratch, &mut plan, command)?;
        }
    }
    for (id, before) in &base.drawings {
        let Some(current) = project.functions.get(id) else {
            if restore == Some(OverrideTarget::Drawing(*id))
                && let Some(next) = generated.drawings.get(id)
            {
                apply(&mut scratch, &mut plan, Command::Place(next.clone()))?;
                continue;
            }
            plan.notes.push(format!("Drawing {} has a deletion override", id.0));
            generated.drawings.insert(*id, before.clone());
            continue;
        };
        let Some(next) = generated.drawings.get(id) else {
            if current == before
                && !project.connections.values().any(|wire| {
                    (wire.from.function == *id || wire.to.function == *id) && base.wires.get(&wire.id) != Some(wire)
                })
            {
                apply(&mut scratch, &mut plan, Command::UnplaceRepresentation(*id))?;
            } else {
                plan.notes.push(format!("Drawing {} is retained as an orphan", id.0));
                conflicts.insert(*id);
                generated.drawings.insert(*id, before.clone());
            }
            continue;
        };
        let mut merged = next.clone();
        if current.position != before.position {
            merged.position = current.position;
        }
        if current.rotation != before.rotation {
            merged.rotation = current.rotation;
        }
        if current.mirrored != before.mirrored {
            merged.mirrored = current.mirrored;
        }
        let mut fields = Vec::new();
        macro_rules! content {
            ($field:ident) => {
                if merge_content(&mut merged.$field, &before.$field, &current.$field) {
                    fields.push(stringify!($field));
                }
            };
        }
        content!(device);
        content!(node);
        content!(symbol);
        content!(page);
        content!(designations);
        content!(terminals);
        let keys: BTreeSet<_> = before.properties.keys().chain(current.properties.keys()).collect();
        let mut properties = Vec::new();
        for key in keys {
            let mut value = merged.properties.get(key).cloned();
            if merge_content(&mut value, &before.properties.get(key).cloned(), &current.properties.get(key).cloned()) {
                properties.push(key.as_str());
            }
            if let Some(value) = value {
                merged.properties.insert(key.clone(), value);
            } else {
                merged.properties.remove(key);
            }
        }
        fields.extend(properties);
        if !fields.is_empty() {
            plan.notes.push(format!("Drawing {} has a content conflict in {}", id.0, fields.join(", ")));
            conflicts.insert(*id);
        }
        if &merged != current {
            let command = if same_content(&merged, current) {
                let mut placement = Vec::new();
                if merged.position != current.position {
                    placement.push(Command::Move { id: *id, to: merged.position });
                }
                if merged.rotation != current.rotation {
                    placement.push(Command::Rotate { id: *id, to: merged.rotation });
                }
                if merged.mirrored != current.mirrored {
                    placement.push(Command::Mirror { id: *id, to: merged.mirrored });
                }
                Command::Batch(placement)
            } else {
                Command::UpdateRepresentation(merged)
            };
            match scratch.apply(command.clone()) {
                Ok(_) => plan.commands.push(command),
                Err(error) => {
                    plan.notes.push(format!("Drawing {} is retained because its dependencies conflict: {error}", id.0));
                    conflicts.insert(*id);
                    generated.drawings.insert(*id, before.clone());
                }
            }
        }
    }
    for (id, drawing) in &generated.drawings {
        if !base.drawings.contains_key(id) && !scratch.functions.contains_key(id) {
            apply(&mut scratch, &mut plan, Command::Place(drawing.clone()))?;
        }
    }
    for (id, before) in &base.wires {
        let Some(current) = project.connections.get(id) else {
            if restore == Some(OverrideTarget::Wire(*id))
                && let Some(next) = generated.wires.get(id)
            {
                draw(&mut scratch, &mut plan, next, next.bend)?;
                continue;
            }
            plan.notes.push(format!("Wire {} is undrawn because its drawing or an endpoint was removed", id.0));
            generated.wires.insert(*id, before.clone());
            continue;
        };
        if conflicts.contains(&current.from.function) || conflicts.contains(&current.to.function) {
            plan.notes.push(format!("Wire {} follows a retained drawing with a conflict", id.0));
        }
        let Some(next) = generated.wires.get_mut(id) else {
            if !scratch.connections.contains_key(id) {
                continue;
            }
            if current == before {
                apply(&mut scratch, &mut plan, Command::UndrawWire(*id))?;
            } else {
                plan.notes.push(format!("Wire {} is retained as an orphan", id.0));
                generated.wires.insert(*id, before.clone());
            }
            continue;
        };
        // Wire numbers and specifications come from engineering, independent of drawing.
        next.wire_number = before.wire_number.clone();
        next.spec = before.spec.clone();
        if (current.from != before.from || current.to != before.to)
            && (current.from != next.from || current.to != next.to)
        {
            if next.from != before.from || next.to != before.to {
                plan.notes.push(format!("Wire {} has an endpoint conflict", id.0));
            }
            continue;
        }
        let bend = if current.bend == before.bend { next.bend } else { current.bend };
        if current.from == next.from && current.to == next.to && scratch.connections.contains_key(id) {
            if current.bend != bend {
                apply(&mut scratch, &mut plan, Command::SetWireBend { id: *id, bend })?;
            }
        } else if let Err(error) = draw(&mut scratch, &mut plan, next, bend) {
            plan.notes.push(format!("Wire {} could not follow its generated endpoints: {error}", id.0));
            generated.wires.insert(*id, before.clone());
        }
    }
    let mut failed = Vec::new();
    for (id, wire) in &generated.wires {
        if !base.wires.contains_key(id)
            && !scratch.connections.contains_key(id)
            && let Err(error) = draw(&mut scratch, &mut plan, wire, wire.bend)
        {
            plan.notes.push(format!("Wire {} could not follow its generated endpoints: {error}", id.0));
            failed.push(*id);
        }
    }
    for id in failed {
        generated.wires.remove(&id);
    }
    plan.notes.extend(output.undrawn_wires.iter().map(|id| format!("Wire {} has no available drawing point", id.0)));
    if generated.as_ref() != base {
        apply(&mut scratch, &mut plan, store(generated))?;
    }
    Ok(plan)
}

/// Keep explicit edits and report whether generation proposed a third value for the field.
fn merge_content<T: Clone + PartialEq>(next: &mut T, before: &T, current: &T) -> bool {
    if current == before {
        return false;
    }
    let conflict = next != before && next != current;
    *next = current.clone();
    conflict
}

fn same_content(a: &Function, b: &Function) -> bool {
    a.device == b.device
        && a.node == b.node
        && a.symbol == b.symbol
        && a.page == b.page
        && a.designations == b.designations
        && a.terminals == b.terminals
        && a.properties == b.properties
}

fn draw(
    project: &mut Project,
    plan: &mut RegenerationPlan,
    target: &Connection,
    bend: Option<f64>,
) -> Result<(), TemplateError> {
    let id = target.id;
    let mut commands = Vec::new();
    if project.connections.contains_key(&id) {
        commands.push(Command::UndrawWire(id));
    }
    commands.push(Command::DrawWire { id, from: target.from.clone(), to: target.to.clone() });
    if bend.is_some() {
        commands.push(Command::SetWireBend { id, bend });
    }
    apply(project, plan, Command::Batch(commands))
}

fn apply(project: &mut Project, plan: &mut RegenerationPlan, command: Command) -> Result<(), TemplateError> {
    project.apply(command.clone()).map_err(|error| invalid(error.to_string()))?;
    plan.commands.push(command);
    Ok(())
}
