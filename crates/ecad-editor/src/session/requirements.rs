use super::Session;
use crate::Tool;
use ecad_model::panel::{LayoutKind, PANEL_GRID, PanelItem, PanelItemKind, UNKNOWN_SIZE};
use ecad_model::requirements::field_devices::FieldDevice;
use ecad_model::requirements::{ParameterRef, Requirement, RequirementId, RequirementKind};
use ecad_model::structure::{Location, LocationKind, Section};
use ecad_model::{Command, Device, DeviceId, LocationId, PanelItemId, Point, Project, SectionId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RequirementRow {
    pub id: String,
    pub key: RequirementId,
    pub kind: RequirementKind,
    pub field_device: Option<FieldDevice>,
    pub description: String,
    pub quantity: u32,
    pub placed: usize,
    pub can_place: bool,
    pub label: String,
    pub section: String,
    pub location: String,
    pub record: String,
    pub parameters: Vec<(String, String, bool)>,
    pub devices: Vec<String>,
    pub issues: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EquipmentEnclosureRow {
    pub kind: LocationKind,
    pub designation: String,
    pub description: String,
}

impl Session {
    pub(super) fn equipment_enclosures(&self) -> Vec<EquipmentEnclosureRow> {
        let p = self.editor.project();
        let ids = p
            .panel_items
            .values()
            .filter_map(|item| match item.kind {
                PanelItemKind::Location { location }
                    if p.panels.get(&item.page).is_some_and(|panel| panel.kind == LayoutKind::Machine) =>
                {
                    Some(location)
                }
                _ => None,
            })
            .collect::<std::collections::BTreeSet<_>>();
        let mut rows: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let location = p.structure.locations.get(&id)?;
                matches!(location.kind, LocationKind::Cabinet | LocationKind::JunctionBox).then(|| {
                    EquipmentEnclosureRow {
                        kind: location.kind,
                        designation: p.location_designation(id),
                        description: location.description.clone(),
                    }
                })
            })
            .collect();
        rows.sort_by(|a, b| a.designation.cmp(&b.designation));
        rows
    }

    pub(super) fn requirement_rows(&self) -> Vec<RequirementRow> {
        let project = self.editor.project();
        if project.requirements.items.is_empty() {
            return Vec::new();
        }
        let mut devices = std::collections::BTreeMap::<_, Vec<_>>::new();
        let mut placement = std::collections::BTreeMap::<_, usize>::new();
        let mut findings = std::collections::BTreeMap::<_, Vec<_>>::new();
        for check in self.editor.checks() {
            if let ecad_rules::Target::Requirement(id) = check.target {
                findings.entry(id).or_default().push(check.message);
            }
        }
        let placed_devices: std::collections::BTreeSet<_> = project
            .panel_items
            .values()
            .filter_map(|item| match item.kind {
                PanelItemKind::Device { device } => Some(device),
                _ => None,
            })
            .collect();
        for (&device, &requirement) in &project.requirements.device_links {
            devices.entry(requirement).or_default().push(project.device_selector(device));
            if placed_devices.contains(&device) {
                *placement.entry(requirement).or_default() += 1;
            }
        }
        let mut rows: Vec<_> = project
            .requirements
            .items
            .values()
            .map(|requirement| {
                let mut record = requirement.clone();
                for parameter in record.parameters.values_mut() {
                    parameter.provenance = None;
                    parameter.verification = None;
                }
                let parameters = requirement
                    .parameters
                    .keys()
                    .map(|key| {
                        let reference = ParameterRef { requirement: requirement.id, parameter: key.clone() };
                        let value = project.requirements.resolve(&reference).ok().and_then(|resolved| resolved.value);
                        let label = match value {
                            Some(ecad_model::requirements::ParameterValue::Quantity { value, unit }) => {
                                format!("{value} {unit}")
                            }
                            Some(ecad_model::requirements::ParameterValue::Count { value }) => value.to_string(),
                            Some(ecad_model::requirements::ParameterValue::Boolean { value }) => value.to_string(),
                            Some(ecad_model::requirements::ParameterValue::Text { text }) => text,
                            None => "Unresolved".into(),
                        };
                        (key.clone(), label, project.requirements.verification_matches(&reference).unwrap_or(false))
                    })
                    .collect();
                let linked = devices.remove(&requirement.id).unwrap_or_default();
                let placed = placement.remove(&requirement.id).unwrap_or_default();
                RequirementRow {
                    key: requirement.id,
                    kind: requirement.kind,
                    field_device: FieldDevice::from_requirement(requirement),
                    description: requirement.description.clone(),
                    quantity: requirement.quantity,
                    placed,
                    can_place: match linked.len().saturating_sub(placed) {
                        1 => true,
                        0 => linked.len() < requirement.quantity as usize,
                        _ => false,
                    },
                    id: requirement.id.0.to_string(),
                    label: if requirement.description.is_empty() {
                        format!("{:?}", requirement.kind)
                    } else {
                        requirement.description.clone()
                    },
                    section: project.section_designation(requirement.section),
                    location: requirement.location.map(|id| project.location_designation(id)).unwrap_or_default(),
                    record: serde_json::to_string_pretty(&record).unwrap_or_default(),
                    parameters,
                    devices: linked,
                    issues: findings.remove(&requirement.id).unwrap_or_default(),
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            (&a.section, &a.location, &a.label, &a.id).cmp(&(&b.section, &b.location, &b.label, &b.id))
        });
        rows
    }
}

/// Layout placement creates either a new schedule row or another placement from an existing one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "camelCase")]
pub enum EquipmentSource {
    New {
        kind: RequirementKind,
    },
    NewField {
        field: FieldDevice,
    },
    /// A library motor symbol with explicit, independent physical pins.
    LibraryMotor {
        symbol: ecad_model::SymbolId,
    },
    Existing {
        id: RequirementId,
    },
    /// A new canonical installation location, shown as a block.
    NewLocation {
        kind: LocationKind,
    },
    ExistingLocation {
        location: LocationId,
    },
    /// Disambiguate multiple linked devices explicitly, never by list order.
    Linked {
        device: DeviceId,
    },
}

impl Session {
    pub(super) fn add_machine_overview(&mut self) {
        let result = (|| {
            let edit = crate::registry::lower(
                self.editor.project(),
                "add_layout_page",
                &serde_json::json!({"kind": "machine", "width": 350.0, "height": 210.0}),
            )?;
            let page = serde_json::from_value(edit.result["id"].clone()).map_err(|e| e.to_string())?;
            self.editor.run("Add machine overview", edit.commands).map_err(|e| e.to_string())?;
            self.editor.set_page(page).map_err(|e| e.to_string())?;
            self.fit();
            self.message = Some("Machine layout added. Choose equipment, then click inside the outline.".into());
            Ok::<_, String>(())
        })();
        self.report(result);
    }

    pub(super) fn add_equipment_row(
        &mut self,
        kind: RequirementKind,
        description: &str,
        quantity: u32,
        section: Option<SectionId>,
    ) {
        let mut commands = Vec::new();
        let section = section.unwrap_or_else(|| equipment_section(self.editor.project(), &mut commands));
        let item = equipment_row(kind, description, quantity, section);
        commands.push(Command::PutRequirement(item));
        self.stage_edit("Add equipment row", commands, Vec::new(), false);
    }

    pub(super) fn add_field_equipment_row(
        &mut self,
        field: FieldDevice,
        description: &str,
        quantity: u32,
        section: Option<SectionId>,
    ) {
        let mut commands = Vec::new();
        let section = section.unwrap_or_else(|| equipment_section(self.editor.project(), &mut commands));
        let item = field_equipment_row(field, description, quantity, section);
        commands.push(Command::PutRequirement(item));
        self.stage_edit("Add field equipment row", commands, Vec::new(), false);
    }

    pub(super) fn edit_equipment_row(&mut self, id: RequirementId, description: &str, quantity: u32) {
        let project = self.editor.project();
        let Some(row) = project.requirements.items.get(&id) else {
            self.message = Some("That equipment row no longer exists.".into());
            return;
        };
        let count = project.requirements.device_links.values().filter(|&&other| other == id).count();
        if (quantity as usize) < count {
            self.message = Some(format!("Quantity cannot be lower than {count} linked devices."));
            return;
        }
        let updated = Requirement { description: description.trim().into(), quantity, ..row.clone() };
        if &updated != row {
            let mut commands = Vec::new();
            if updated.description != row.description {
                let prior_default =
                    if row.description.is_empty() { format!("{:?}", row.kind) } else { row.description.clone() };
                for (&device, &requirement) in &project.requirements.device_links {
                    if requirement == id && project.devices.get(&device).is_some_and(|d| d.description == prior_default)
                    {
                        commands.push(Command::SetDescription { id: device, description: updated.description.clone() });
                    }
                }
            }
            commands.push(Command::PutRequirement(updated));
            self.stage_edit("Edit equipment row", commands, Vec::new(), false);
        }
    }

    pub(super) fn plan_equipment(&mut self, source: EquipmentSource) {
        if let Some(panel) = self.editor.project().panels.get(&self.editor.page())
            && panel.kind == LayoutKind::Machine
        {
            self.editor.set_tool(Tool::PlanEquipment(source));
            self.message = Some("Click inside the machine layout to place equipment, or press Esc.".into());
        } else {
            self.message = Some("Open a machine layout first.".into());
        }
    }

    pub(super) fn place_equipment(&mut self, source: EquipmentSource, point: Point) {
        let result = self.equipment_placement(source, point);
        match result {
            Ok((commands, headline)) => {
                self.editor.set_tool(Tool::Select);
                self.stage_edit(&headline, commands, Vec::new(), false);
            }
            Err(error) => self.message = Some(error),
        }
    }

    fn equipment_placement(&self, source: EquipmentSource, point: Point) -> Result<(Vec<Command>, String), String> {
        let project = self.editor.project();
        let page = self.editor.page();
        let panel = project
            .panels
            .get(&page)
            .filter(|p| p.kind == LayoutKind::Machine)
            .ok_or("Open a machine layout first.")?;
        let frame = self.editor.panel_frame().ok_or("The layout has no drawing area.")?;
        let centre = frame.to_plate(point);
        let grow = self.editor.machine_workspace();

        let mut commands = Vec::new();
        match source {
            EquipmentSource::NewLocation { kind } => {
                let (prefix, name) = match kind {
                    LocationKind::Cabinet => ("CAB", "Cabinet"),
                    LocationKind::JunctionBox => ("JB", "Junction box"),
                    _ => return Err("Choose Cabinet or Junction box.".into()),
                };
                let name_part = (1..)
                    .map(|n| format!("{prefix}{n}"))
                    .find(|key| project.location_by_designation(key).is_none())
                    .ok_or("Could not allocate a location designation.")?;
                let location = LocationId::new();
                commands.push(Command::AddLocation(Location {
                    description: name.into(),
                    ..Location::new(location, &name_part, None, kind)
                }));
                let item = machine_block(
                    panel,
                    page,
                    PanelItemKind::Location { location },
                    centre,
                    UNKNOWN_SIZE,
                    grow,
                    &mut commands,
                )?;
                commands.push(Command::AddPanelItem(item));
                return Ok((commands, format!("Place {name} +{name_part}")));
            }
            EquipmentSource::ExistingLocation { location } => {
                let entry = project.structure.locations.get(&location).ok_or("That location no longer exists.")?;
                if !matches!(entry.kind, LocationKind::Cabinet | LocationKind::JunctionBox) {
                    return Err("Choose a cabinet or junction-box location.".into());
                }
                let size = project.location_size(location).unwrap_or(UNKNOWN_SIZE);
                let item = machine_block(
                    panel,
                    page,
                    PanelItemKind::Location { location },
                    centre,
                    size,
                    grow,
                    &mut commands,
                )?;
                commands.push(Command::AddPanelItem(item));
                return Ok((commands, format!("Place {}", project.location_designation(location))));
            }
            _ => {}
        }
        let exact = match source {
            EquipmentSource::Linked { device } => Some(device),
            _ => None,
        };
        let library_motor = match &source {
            EquipmentSource::LibraryMotor { symbol } => {
                if !matches!(symbol.0.as_str(), "iec.motor_3" | "iec.motor_1") {
                    return Err("Choose a supported motor symbol from the library.".into());
                }
                let def = project.symbol(symbol).map_err(|e| e.to_string())?;
                if def.connection_points.is_empty()
                    || def.connection_points.len() > 16
                    || def.bridged
                    || !def.bridges.is_empty()
                    || def.connection_points.iter().any(|pt| pt.name.trim().is_empty())
                {
                    return Err("This symbol does not define independent motor pins.".into());
                }
                Some(def)
            }
            _ => None,
        };
        let row = match source {
            EquipmentSource::New { kind } => {
                let section = equipment_section(project, &mut commands);
                let row = equipment_row(kind, "", 1, section);
                commands.push(Command::PutRequirement(row.clone()));
                row
            }
            EquipmentSource::NewField { field } => {
                let section = equipment_section(project, &mut commands);
                let row = field_equipment_row(field, "", 1, section);
                commands.push(Command::PutRequirement(row.clone()));
                row
            }
            EquipmentSource::LibraryMotor { .. } => {
                let def = library_motor.expect("validated library motor");
                let section = equipment_section(project, &mut commands);
                let row = if def.id.0 == "iec.motor_3" {
                    field_equipment_row(FieldDevice::InductionMotor, &def.description, 1, section)
                } else {
                    equipment_row(RequirementKind::Motor, &def.description, 1, section)
                };
                commands.push(Command::PutRequirement(row.clone()));
                row
            }
            EquipmentSource::Existing { id } => {
                project.requirements.items.get(&id).cloned().ok_or("That equipment row no longer exists.")?
            }
            EquipmentSource::Linked { device } => project
                .requirements
                .device_links
                .get(&device)
                .and_then(|id| project.requirements.items.get(id))
                .cloned()
                .ok_or("That device is no longer linked to an equipment row.")?,
            EquipmentSource::NewLocation { .. } | EquipmentSource::ExistingLocation { .. } => {
                return Err("Use a location placement.".into());
            }
        };
        let linked = project.requirements.device_links.iter().filter(|&(_, &r)| r == row.id);
        let mut unplaced = linked.clone().filter(|&(d, _)| project.panel_item_of(*d).is_none());
        let label = if row.description.is_empty() { format!("{:?}", row.kind) } else { row.description.clone() };
        let (device, tag, (w, h)) = if let Some(device) = exact {
            if project.panel_item_of(device).is_some() {
                return Err("That device is already on a layout.".into());
            }
            (device, project.full_designation(device), project.device_size(device).0)
        } else {
            match (unplaced.next(), unplaced.next()) {
                (Some((&id, _)), None) => (id, project.full_designation(id), project.device_size(id).0),
                (None, _) if linked.count() < row.quantity as usize => {
                    let id = DeviceId::new();
                    let prefix = match row.kind {
                        RequirementKind::Motor => "-M",
                        RequirementKind::Sensor => "-B",
                        RequirementKind::Actuator | RequirementKind::Valve => "-Y",
                        RequirementKind::Drive => "-U",
                        _ => "-A",
                    };
                    let tag = project.new_device_tag(prefix, page, Some(row.section), row.location);
                    let new =
                        Device { section: Some(row.section), location: row.location, ..Device::new(id, &tag, &label) };
                    commands.push(Command::AddDevice(new));
                    commands.push(Command::LinkRequirement { device: id, requirement: Some(row.id) });
                    (id, tag, UNKNOWN_SIZE)
                }
                (None, _) => return Err("All equipment on this row is already on a layout.".into()),
                _ => {
                    return Err(
                        "Several linked devices are unplaced. Choose the exact device in Not placed yet.".into()
                    );
                }
            }
        };
        let item = machine_block(panel, page, PanelItemKind::Device { device }, centre, (w, h), grow, &mut commands)?;
        let block = item.id;
        commands.push(Command::AddPanelItem(item));
        if let Some(def) = library_motor {
            commands.push(Command::SetLayoutSymbol { item: block, symbol: Some(def.id.clone()) });
            for point in &def.connection_points {
                let raw = uuid::Uuid::new_v4();
                commands.push(Command::AddTerminal(ecad_model::TerminalEntry {
                    id: ecad_model::TerminalId(raw),
                    device,
                    group: ecad_model::connectivity::GroupId(raw),
                    point: String::new(),
                    designation: point.name.clone(),
                    channel: None,
                    unreconciled: false,
                }));
            }
        }
        Ok((commands, format!("Place {tag} · {label}")))
    }
}

fn machine_block(
    panel: &ecad_model::Panel,
    page: ecad_model::PageId,
    kind: PanelItemKind,
    centre: Point,
    (w, h): (f64, f64),
    grow: bool,
    commands: &mut Vec<Command>,
) -> Result<PanelItem, String> {
    let grid = |v: f64| (v / PANEL_GRID).round() * PANEL_GRID;
    let at = Point::new(grid(centre.x - w / 2.0), grid(centre.y - h / 2.0));
    let (min, max) = panel.usable();
    let end = Point::new(at.x + w, at.y + h);
    if !(at.x >= min.x && at.y >= min.y && end.x.is_finite() && end.y.is_finite()) {
        return Err("Place the block above and to the right of the machine origin.".into());
    }
    if end.x > max.x || end.y > max.y {
        if let Some(expanded) = grow.then(|| super::machine::expand_panel(panel, end)).flatten() {
            commands.push(Command::SetPanel { page, panel: Some(expanded) });
        } else {
            return Err("Open the machine workspace to place blocks beyond the sheet outline.".into());
        }
    }
    Ok(PanelItem {
        id: PanelItemId::new(),
        page,
        kind,
        at,
        length: 0.0,
        vertical: false,
        turned: false,
        part: String::new(),
        product: None,
    })
}

fn equipment_section(project: &Project, commands: &mut Vec<Command>) -> SectionId {
    project.section_by_designation("=EQUIPMENT").unwrap_or_else(|| {
        let id = SectionId::new();
        commands.push(Command::AddSection(Section {
            description: "Equipment not assigned to a machine section yet".into(),
            ..Section::new(id, "EQUIPMENT", None)
        }));
        id
    })
}

fn field_equipment_row(field: FieldDevice, description: &str, quantity: u32, section: SectionId) -> Requirement {
    let preset = field.preset();
    let mut row = equipment_row(
        preset.kind,
        if description.trim().is_empty() { preset.label } else { description },
        quantity,
        section,
    );
    field.stamp(&mut row);
    row
}

fn equipment_row(kind: RequirementKind, description: &str, quantity: u32, section: SectionId) -> Requirement {
    Requirement {
        id: RequirementId::new(),
        kind,
        section,
        location: None,
        description: description.trim().into(),
        quantity,
        etim_class: None,
        parameters: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, KeyName, UiEvent};

    fn session() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::open(dir.path()).unwrap();
        session.handle(UiEvent::Resize { width: 900.0, height: 600.0 });
        (dir, session)
    }

    fn click(session: &mut Session, mm: Point) {
        let frame = session.editor.project().panel_frame(session.editor.page()).unwrap();
        let (x, y) = session.view().to_screen(frame.to_paper(mm));
        session.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        session.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
    }

    #[test]
    fn every_second_batch_preset_places_once_and_round_trips_as_one_equipment_row() {
        let dir = tempfile::tempdir().unwrap();
        ecad_project::save(&super::super::blank_project(dir.path()), dir.path()).unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        s.handle(UiEvent::Resize { width: 1200.0, height: 800.0 });
        s.handle(UiEvent::OpenMachineWorkspace);
        let batch: Vec<_> = FieldDevice::ALL.iter().copied().filter(|f| f.preset().group >= 5).collect();
        for (i, &field) in batch.iter().enumerate() {
            if i % 2 == 0 {
                s.handle(UiEvent::AddFieldEquipmentRow {
                    field,
                    description: String::new(),
                    quantity: 1,
                    section: None,
                });
                if field.preset().kind == RequirementKind::SafetyEquipment {
                    assert!(s.structure_change.is_some(), "confirm the new safety requirement");
                    s.handle(UiEvent::ConfirmStructureChange);
                }
                let row = s
                    .requirement_rows()
                    .into_iter()
                    .find(|r| r.field_device == Some(field))
                    .unwrap_or_else(|| panic!("{field:?}: {:?}", s.message));
                s.place_equipment(
                    EquipmentSource::Existing { id: row.key },
                    Point::new(40.0 + (i % 6) as f64 * 46.0, 40.0 + (i / 6) as f64 * 55.0),
                );
            } else {
                s.place_equipment(
                    EquipmentSource::NewField { field },
                    Point::new(40.0 + (i % 6) as f64 * 46.0, 40.0 + (i / 6) as f64 * 55.0),
                );
            }
            if field.preset().kind == RequirementKind::SafetyEquipment {
                assert!(s.structure_change.is_some(), "confirm placement of the safety device");
                s.handle(UiEvent::ConfirmStructureChange);
            }
        }
        let rows = s.requirement_rows();
        assert_eq!(rows.len(), 18);
        for field in batch {
            let r = rows.iter().find(|r| r.field_device == Some(field)).unwrap();
            assert_eq!(r.description, field.preset().label);
            assert_eq!((r.placed, r.devices.len(), r.can_place), (1, 1, false));
        }
        assert!(s.editor().project().terminals.is_empty());
        assert!(s.editor().project().bridges.is_empty());
        assert!(s.editor().project().undrawn.is_empty());
        s.handle(UiEvent::Save);
        let reopened = Session::open(dir.path()).unwrap();
        assert_eq!(reopened.requirement_rows(), rows);
    }

    #[test]
    fn layout_first_adds_one_linked_row_and_reopens_without_changing_the_netlist() {
        let (dir, mut s) = session();
        let netlist = s.editor.project().netlist();
        let schematic = s.editor.page();
        let initial_devices = s.editor.project().devices.len();
        let source = EquipmentSource::New { kind: RequirementKind::Motor };
        s.handle(UiEvent::PlanEquipment { source: source.clone() });
        assert_eq!(s.editor.tool(), &Tool::Select);

        s.handle(UiEvent::AddMachineOverview);
        let machine = s.editor.page();
        assert_ne!(machine, schematic);
        let before = s.editor.project().content_hash().unwrap();
        s.handle(UiEvent::PlanEquipment { source: source.clone() });
        click(&mut s, Point::new(-40.0, 100.0));
        assert_eq!(s.editor.project().content_hash().unwrap(), before);
        s.handle(UiEvent::ShowPage { id: schematic });
        s.handle(UiEvent::ShowPage { id: machine });
        assert_eq!(s.editor.tool(), &Tool::Select);

        s.handle(UiEvent::PlanEquipment { source });
        click(&mut s, Point::new(95.0, 100.0));
        assert_eq!(s.editor.project().devices.len(), initial_devices + 1);
        let rows = s.requirement_rows();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        let id = row.key;
        assert_eq!(row.kind, RequirementKind::Motor);
        assert!(row.parameters.is_empty(), "never guess ratings");
        assert_eq!((row.placed, row.can_place), (1, false));
        let project = s.editor.project();
        let (&device, &requirement) = project.requirements.device_links.iter().next().unwrap();
        assert_eq!(requirement, id);
        assert_eq!(project.panel_item_of(device).unwrap().page, machine);
        assert_eq!(project.functions_of(device).count(), 0);
        assert_eq!(project.netlist(), netlist);
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.editor.project().content_hash().unwrap(), before, "the whole placement undoes atomically");
        s.handle(UiEvent::Key { key: KeyName::Redo });
        assert_eq!(s.editor.project().requirements.device_links.get(&device), Some(&id));
        s.handle(UiEvent::Save);
        let reopened = Session::open(dir.path()).unwrap();
        assert_eq!(reopened.editor.project().panel_item_of(device).unwrap().page, machine);
        assert_eq!(reopened.editor.project().requirements.device_links.get(&device), Some(&id));
        assert_eq!(reopened.editor.project().netlist(), netlist);
    }

    #[test]
    fn schedule_first_places_one_existing_row_and_reuses_linked_device_after_removal() {
        let (_dir, mut s) = session();
        s.handle(UiEvent::AddEquipmentRow {
            kind: RequirementKind::Sensor,
            description: "Infeed sensor".into(),
            quantity: 1,
            section: None,
        });
        let rows = s.requirement_rows();
        let id = rows[0].key;
        let source = EquipmentSource::Existing { id };
        assert_eq!(rows[0].placed, 0);
        s.handle(UiEvent::AddMachineOverview);
        s.handle(UiEvent::PlanEquipment { source: source.clone() });
        click(&mut s, Point::new(100.0, 100.0));
        let placed = s.requirement_rows();
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].key, id);
        assert_eq!(placed[0].placed, 1);
        let project = s.editor.project();
        let (&device, _) = project.requirements.device_links.iter().next().unwrap();
        let item = project.panel_item_of(device).unwrap().id;
        let before = project.content_hash().unwrap();

        // A replay of this UI intent or an invalid quantity must not change anything.
        s.handle(UiEvent::PlanEquipment { source: source.clone() });
        click(&mut s, Point::new(175.0, 100.0));
        s.handle(UiEvent::EditEquipmentRow { id, description: "Invalid edit".into(), quantity: 0 });
        assert_eq!(s.editor.project().content_hash().unwrap(), before);

        s.editor.select(Some(crate::Selected::PanelItem(item)));
        s.handle(UiEvent::Key { key: KeyName::Delete });
        assert_eq!(s.requirement_rows()[0].placed, 0);
        s.handle(UiEvent::PlanEquipment { source });
        click(&mut s, Point::new(175.0, 100.0));
        assert_eq!(s.editor.project().requirements.device_links.len(), 1);
        assert_eq!(s.requirement_rows()[0].key, id);
        assert!(s.editor.project().panel_item_of(device).is_some());
        s.handle(UiEvent::EditEquipmentRow { id, description: "Entry sensor".into(), quantity: 1 });
        assert_eq!(s.requirement_rows()[0].description, "Entry sensor");
        assert_eq!(s.editor.project().requirements.device_links.get(&device), Some(&id));
    }
    #[test]
    fn overview_connects_blocks_without_changing_cables_and_restores_paths_after_delete() {
        use ecad_model::{LayoutKind, Panel, PlannedCablePath, PlannedPathId};
        let (dir, mut s) = session();
        let original_netlist = s.editor.project().netlist();
        let original_cables = s.editor.project().cables.clone();
        let original_routes = s.editor.project().cable_routes.clone();
        let old_format = ecad_project::format_of(dir.path()).unwrap();
        s.handle(UiEvent::AddMachineOverview);
        let page = s.editor.page();
        let cabinet = Point::new(280.0, 115.0);
        let motor = Point::new(80.0, 155.0);
        let sensor = Point::new(80.0, 60.0);
        let junction = Point::new(180.0, 60.0);
        for (kind, point) in [(LocationKind::Cabinet, cabinet), (LocationKind::JunctionBox, junction)] {
            s.handle(UiEvent::PlanEquipment { source: EquipmentSource::NewLocation { kind } });
            click(&mut s, point);
        }
        assert!(s.editor.project().requirements.items.is_empty(), "locations are not device rows");
        assert_eq!(s.editor.project().panel_items_on(page).len(), 2);
        for (kind, point) in [(RequirementKind::Motor, motor), (RequirementKind::Sensor, sensor)] {
            s.handle(UiEvent::PlanEquipment { source: EquipmentSource::New { kind } });
            click(&mut s, point);
        }
        for (from, corners, to) in
            [(motor, vec![], cabinet), (sensor, vec![], junction), (junction, vec![Point::new(280.0, 60.0)], cabinet)]
        {
            s.handle(UiEvent::PlanCablePath);
            click(&mut s, from);
            for corner in corners {
                click(&mut s, corner);
            }
            click(&mut s, to);
        }
        let project = s.editor.project();
        assert_eq!(project.planned_paths.len(), 3);
        assert_eq!(project.planned_paths_on(page).filter(|p| p.waypoints.len() == 1).count(), 1);
        assert_eq!(project.netlist(), original_netlist);
        assert_eq!(project.cables, original_cables);
        assert_eq!(project.cable_routes, original_routes);
        let path = project.planned_paths.values().find(|p| p.waypoints.len() == 1).unwrap().clone();
        let initial_path = project.planned_path_points(&path).unwrap();
        let initial_item = project.panel_items[&path.from].clone();
        let hash = project.content_hash().unwrap();
        // Reversed copies, self-links, out-of-bounds corners and resizing away corners fail closed.
        for invalid in [
            PlannedCablePath { id: PlannedPathId::new(), from: path.to, to: path.from, ..path.clone() },
            PlannedCablePath { id: PlannedPathId::new(), to: path.from, ..path.clone() },
            PlannedCablePath { id: PlannedPathId::new(), waypoints: vec![Point::new(-1.0, 60.0)], ..path.clone() },
        ] {
            assert!(s.editor.run("Invalid path", vec![Command::AddPlannedPath(invalid)]).is_err());
        }
        assert!(
            s.editor
                .run(
                    "Invalid size",
                    vec![Command::SetPanel {
                        page,
                        panel: Some(Panel { kind: LayoutKind::Machine, ..Panel::new(200.0, 170.0) }),
                    }]
                )
                .is_err()
        );
        assert_eq!(s.editor.project().content_hash().unwrap(), hash);

        s.editor
            .run(
                "Move junction",
                vec![Command::UpdatePanelItem(PanelItem {
                    at: Point::new(initial_item.at.x, initial_item.at.y + 30.0),
                    ..initial_item.clone()
                })],
            )
            .unwrap();
        let moved = s.editor.project().planned_path_points(&path).unwrap();
        assert_ne!(moved[0], initial_path[0]);
        assert_eq!(moved[1..], initial_path[1..]);
        s.handle(UiEvent::Key { key: KeyName::Undo });
        let preserved = s.editor.project().content_hash().unwrap();

        // Deleting an enclosure placement leaves its structure location, removes the two
        // attached paths, and undo restores the exact content.
        s.editor.select(Some(crate::Selected::PanelItem(path.from)));
        s.handle(UiEvent::Key { key: KeyName::Delete });
        assert_eq!(s.editor.project().planned_paths.len(), 1);
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.editor.project().content_hash().unwrap(), preserved);

        s.handle(UiEvent::RemovePlannedCablePath { id: path.id });
        assert_eq!(s.editor.project().planned_paths.len(), 2);
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.editor.project().content_hash().unwrap(), preserved);
        s.handle(UiEvent::Save);
        assert_eq!(ecad_project::format_of(dir.path()).unwrap(), ecad_project::FORMAT_PLANNED_PATHS);
        assert!(old_format < ecad_project::FORMAT_PLANNED_PATHS);
        assert!(dir.path().join(".ecad/backup-before-format-11/project.json").is_file());
        let reopened = Session::open(dir.path()).unwrap();
        assert_eq!(reopened.editor.project().content_hash().unwrap(), preserved);
        assert_eq!(reopened.editor.project().netlist(), original_netlist);

        // A whole page deletion uses the same cascade and remains undoable.
        s.handle(UiEvent::DeletePage);
        assert!(s.editor.project().planned_paths.is_empty());
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.editor.project().content_hash().unwrap(), preserved);
    }
}
