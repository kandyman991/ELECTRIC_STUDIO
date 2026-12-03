use super::Session;
use crate::Tool;
use ecad_model::panel::{LayoutKind, PANEL_GRID, PanelItem, PanelItemKind, UNKNOWN_SIZE};
use ecad_model::requirements::{ParameterRef, Requirement, RequirementId, RequirementKind};
use ecad_model::structure::Section;
use ecad_model::{Command, Device, DeviceId, PanelItemId, Point, Project, SectionId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RequirementRow {
    pub id: String,
    pub key: RequirementId,
    pub kind: RequirementKind,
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

impl Session {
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
    Existing {
        id: RequirementId,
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
            self.stage_edit("Edit equipment row", vec![Command::PutRequirement(updated)], Vec::new(), false);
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
        let frame = project.panel_frame(page).ok_or("The layout has no drawing area.")?;
        let centre = frame.to_plate(point);

        let mut commands = Vec::new();
        let exact = match source {
            EquipmentSource::Linked { device } => Some(device),
            _ => None,
        };
        let row = match source {
            EquipmentSource::New { kind } => {
                let section = equipment_section(project, &mut commands);
                let row = equipment_row(kind, "", 1, section);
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
        let grid = |v: f64| (v / PANEL_GRID).round() * PANEL_GRID;
        let at = Point::new(grid(centre.x - w / 2.0), grid(centre.y - h / 2.0));
        let (min, max) = panel.usable();
        if !(at.x >= min.x && at.y >= min.y && at.x + w <= max.x && at.y + h <= max.y) {
            return Err("Place the whole equipment block inside the layout outline.".into());
        }
        commands.push(Command::AddPanelItem(PanelItem {
            id: PanelItemId::new(),
            page,
            kind: PanelItemKind::Device { device },
            at,
            length: 0.0,
            vertical: false,
            turned: false,
            part: String::new(),
            product: None,
        }));
        Ok((commands, format!("Place {tag} · {label}")))
    }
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
}
