use super::Session;
use crate::{Hit, Overlay, Selected, Tool};
use ecad_model::panel::{LayoutKind, MachineBlockSize, UNKNOWN_SIZE};
use ecad_model::{Command, PanelItemId, PanelItemKind, PlannedCableSpec, PlannedPathId, Point, SymbolId};
use serde::Serialize;

const WORKSPACE_MIN_SCALE: f64 = 0.00005;
pub(super) const WORKSPACE_LIMIT: f64 = 1_000_000.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MachineCanvas {
    pub groups: Vec<(Point, Point)>,
    pub min: Point,
    pub max: Point,
    pub blocks: Vec<MachineBlockRow>,
    pub selected_block: Option<PanelItemId>,
    pub selected_symbol: Option<SymbolId>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MachineBlockRow {
    pub id: PanelItemId,
    pub tag: String,
    pub description: String,
    pub zone: String,
    pub section: Option<ecad_model::SectionId>,
    pub hidden: bool,
    pub min: Point,
    pub max: Point,
}

#[derive(Clone, Debug)]
pub struct MachineBlockProperties {
    pub id: PanelItemId,
    pub revision: u64,
    pub title: String,
    pub name: String,
    pub tag: String,
    pub is_enclosure: bool,
    pub shared_schedule_row: bool,
    pub size: Option<MachineBlockSize>,
    pub automatic: MachineBlockSize,
}

pub(super) fn expand_panel(panel: &ecad_model::Panel, end: Point) -> Option<ecad_model::Panel> {
    let extra = panel.margin + 35.0;
    let width = if end.x + panel.margin > panel.width { (end.x + extra).max(panel.width * 1.15) } else { panel.width };
    let height =
        if end.y + panel.margin > panel.height { (end.y + extra).max(panel.height * 1.15) } else { panel.height };
    (width <= WORKSPACE_LIMIT && height <= WORKSPACE_LIMIT).then_some(ecad_model::Panel { width, height, ..*panel })
}

impl Session {
    pub(super) fn view_minimum(&self) -> f64 {
        if self.editor.machine_workspace() { WORKSPACE_MIN_SCALE } else { crate::view::MIN_SCALE }
    }

    pub(super) fn open_machine_workspace(&mut self) {
        use ecad_model::LayoutKind;
        let p = self.editor.project();
        let current = self.editor.page();
        let is_machine = |id| p.panels.get(&id).map(|p| p.kind) == Some(LayoutKind::Machine);
        let target = if is_machine(current) {
            Some(current)
        } else {
            p.pages_in_order().into_iter().map(|p| p.id).find(|&id| is_machine(id))
        };
        if let Some(page) = target {
            let result = self.editor.set_page(page);
            self.report(result);
        } else {
            self.add_machine_overview();
        }
        self.toggle_machine_workspace(true);
    }

    pub(super) fn toggle_machine_workspace(&mut self, enabled: bool) {
        let was = self.editor.machine_workspace();
        self.editor.set_machine_workspace(enabled);
        if was != self.editor.machine_workspace() {
            self.inspected_path = None;
            self.panning = None;
            self.machine_wire_from = None;
            if enabled {
                self.editor.set_machine_wiring(true);
            }
            self.fit();
            self.message = Some(if enabled {
                "Machine workspace: scroll to zoom, middle-drag to pan.".into()
            } else {
                "Sheet view. The workspace equipment and paths are unchanged.".into()
            });
        }
    }

    pub(super) fn center_machine_workspace(&mut self, at: Point) {
        if self.editor.machine_workspace() && at.x.is_finite() && at.y.is_finite() {
            self.view.center = at;
        }
    }

    pub(super) fn export_machine_area(&mut self, path: &std::path::Path) {
        if !self.editor.machine_workspace() {
            self.message = Some("Open a machine workspace first.".into());
            return;
        }
        let min = self.view.to_page(0.0, self.view.height);
        let max = self.view.to_page(self.view.width, 0.0);
        let result = ecad_view::machine_area_pdf(
            self.editor.project(),
            self.editor.page(),
            min,
            max,
            &self.editor.machine_groups(),
            self.editor.machine_wiring(),
        )
        .map_err(|e| e.to_string())
        .and_then(|bytes| std::fs::write(path, bytes).map_err(|e| e.to_string()));
        match result {
            Ok(()) => self.message = Some(format!("Exported the visible machine area to {}.", path.display())),
            Err(error) => self.message = Some(format!("Could not export the machine area: {error}")),
        }
    }

    pub(super) fn focus_machine_block(&mut self, item: PanelItemId) {
        if self.editor.machine_hidden(item)
            && let Some(section) = self.editor.project().machine_section(item)
        {
            self.toggle_machine_zone(section);
        }
        if self.editor.machine_workspace()
            && let Some((lo, hi)) = self.editor.panel_item_box(item)
        {
            self.inspected_path = None;
            self.editor.set_tool(Tool::Select);
            self.editor.select(Some(Selected::PanelItem(item)));
            let pad = 45.0;
            self.view.fit_with_minimum(
                Point::new(lo.x - pad, lo.y - pad),
                Point::new(hi.x + pad, hi.y + pad),
                20.0,
                WORKSPACE_MIN_SCALE,
            );
        }
    }

    pub(super) fn select_machine_context(&mut self, p: Point) {
        if !self.editor.machine_workspace() || !matches!(self.editor.tool(), Tool::Select) {
            return;
        }
        let target = match self.editor.panel_hit(p) {
            Some(Hit::PanelItem(id)) if self.machine_block_properties(id).is_some() => Some(Selected::PanelItem(id)),
            _ => None,
        };
        self.inspected_path = None;
        self.editor.select(target);
    }

    pub fn machine_block_properties(&self, id: PanelItemId) -> Option<MachineBlockProperties> {
        let p = self.editor.project();
        let item = p.panel_items.get(&id)?;
        if !self.editor.machine_workspace()
            || item.page != self.editor.page()
            || p.panels.get(&item.page).map(|p| p.kind) != Some(LayoutKind::Machine)
            || self.editor.machine_hidden(id)
        {
            return None;
        }
        let (title, name, tag, is_enclosure, shared_schedule_row) = match item.kind {
            PanelItemKind::Device { device } => {
                let d = p.devices.get(&device)?;
                let shared =
                    p.requirements.device_links.get(&device).and_then(|id| p.requirements.items.get(id)).is_some_and(
                        |r| {
                            r.quantity > 1
                                || p.requirements.device_links.values().filter(|&&id| id == r.id).take(2).count() > 1
                        },
                    );
                (p.device_selector(device), d.description.clone(), d.tag.clone(), false, shared)
            }
            PanelItemKind::Location { location } => {
                let loc = p.structure.locations.get(&location)?;
                (p.location_designation(location), loc.description.clone(), loc.name.clone(), true, false)
            }
            _ => return None,
        };
        let (width, height) = p.layout_item_size(item).unwrap_or(UNKNOWN_SIZE);
        Some(MachineBlockProperties {
            id,
            revision: self.editor.revision(),
            title,
            name,
            tag,
            is_enclosure,
            shared_schedule_row,
            size: p.machine_block_sizes.get(&id).copied(),
            automatic: MachineBlockSize { width, height },
        })
    }

    pub(super) fn edit_machine_block(
        &mut self,
        id: PanelItemId,
        revision: u64,
        name: &str,
        tag: &str,
        size: Option<MachineBlockSize>,
    ) {
        let result = (|| {
            let current =
                self.machine_block_properties(id).ok_or("Select a component or enclosure in the workspace.")?;
            if self.editor.selection() != Some(Selected::PanelItem(id)) || current.revision != revision {
                return Err("The block changed. Reopen its properties before applying.".into());
            }
            let (name, tag) = (name.trim(), tag.trim());
            if name.len() > 160 || name.chars().any(char::is_control) {
                return Err("Use a single-line name of at most 160 bytes.".into());
            }
            if tag.is_empty() || tag.len() > 64 || tag.chars().any(char::is_control) {
                return Err("Use a nonempty tag of at most 64 bytes.".into());
            }
            let p = self.editor.project();
            let item = &p.panel_items[&id];
            let mut cmds = Vec::new();
            let rename = tag != current.tag;
            match item.kind {
                PanelItemKind::Device { device } => {
                    if rename {
                        cmds.push(Command::RenameDevice { id: device, tag: tag.into() });
                    }
                    if name != current.name {
                        cmds.push(Command::SetDescription { id: device, description: name.into() });
                        if !current.shared_schedule_row
                            && let Some(row) =
                                p.requirements.device_links.get(&device).and_then(|r| p.requirements.items.get(r))
                            && row.description != name
                        {
                            cmds.push(Command::PutRequirement(ecad_model::requirements::Requirement {
                                description: name.into(),
                                ..row.clone()
                            }));
                        }
                    }
                }
                PanelItemKind::Location { location } => {
                    if rename || name != current.name {
                        let mut loc = p.structure.locations[&location].clone();
                        loc.name = tag.into();
                        loc.description = name.into();
                        cmds.push(Command::UpdateLocation(loc));
                    }
                }
                _ => return Err("Choose a machine component or enclosure.".into()),
            }
            if size != current.size {
                if let Some(size) = size {
                    p.check_machine_block_size(id, size).map_err(|e| e.to_string())?;
                }
                let actual = size.unwrap_or(current.automatic);
                let (w, h) = if item.vertical { (actual.height, actual.width) } else { (actual.width, actual.height) };
                let end = Point::new(item.at.x + w, item.at.y + h);
                let panel = &p.panels[&item.page];
                let (_, max) = panel.usable();
                if end.x > max.x || end.y > max.y {
                    let panel =
                        expand_panel(panel, end).ok_or("The block would exceed the Machine workspace limit.")?;
                    cmds.push(Command::SetPanel { page: item.page, panel: Some(panel) });
                }
                cmds.push(Command::SetMachineBlockSize { item: id, size });
            }
            Ok::<_, String>((current.title, cmds, rename))
        })();
        match result {
            Ok((title, cmds, rename)) if !cmds.is_empty() => self.stage_edit(
                &format!("Edit {title}"),
                cmds,
                vec!["The block keeps its terminal, cable and wire connections.".into()],
                rename,
            ),
            Ok(_) => self.message = Some("No block changes.".into()),
            Err(error) => self.message = Some(error),
        }
    }

    pub fn machine_motor_device(&self, id: PanelItemId) -> Option<ecad_model::DeviceId> {
        self.machine_block_properties(id)?;
        let p = self.editor.project();
        let PanelItemKind::Device { device } = p.panel_items.get(&id)?.kind else { return None };
        p.is_motor_device(device).then_some(device)
    }

    pub(super) fn edit_motor_nameplate(
        &mut self,
        id: ecad_model::DeviceId,
        revision: u64,
        edited: ecad_model::motor_ratings::MotorNameplate,
    ) {
        let p = self.editor.project();
        if self.editor.revision() != revision || !p.devices.contains_key(&id) || !p.is_motor_device(id) {
            self.message = Some("The motor changed. Reopen its ratings before applying.".into());
            return;
        }
        let nameplate = (!edited.is_empty()).then_some(edited);
        if p.devices[&id].motor_nameplate == nameplate {
            self.message = Some("No rating changes.".into());
            return;
        }
        let title = format!("Edit motor ratings for {}", p.device_selector(id));
        self.stage_edit(
            &title,
            vec![Command::SetMotorNameplate { id, nameplate }],
            vec!["The operating choice does not change terminals, bridges, wire ends or catalogue approvals.".into()],
            false,
        );
    }

    pub(super) fn machine_canvas(&self) -> Option<MachineCanvas> {
        if !self.editor.machine_workspace() {
            return None;
        }
        let project = self.editor.project();
        let page = self.editor.page();
        let (min, max) = self.editor.machine_extents()?;
        let blocks = project
            .panel_items_on(page)
            .into_iter()
            .filter_map(|item| {
                let (min, max) = project.planned_path_anchor(page, item.id)?;
                let (tag, description, zone) = match item.kind {
                    PanelItemKind::Device { device } => {
                        let d = project.devices.get(&device)?;
                        let zone = d.section.map(|s| project.section_designation(s)).unwrap_or_default();
                        (
                            project.device_selector(device),
                            project.machine_device_caption(device).unwrap_or_default(),
                            zone,
                        )
                    }
                    PanelItemKind::Location { location } => {
                        let tag = project.location_designation(location);
                        let entry = project.structure.locations.get(&location)?;
                        (tag, entry.description.clone(), String::from("Cabinets and junction boxes"))
                    }
                    _ => return None,
                };
                let zone =
                    if zone.is_empty() || zone == "=EQUIPMENT" { String::from("Unassigned equipment") } else { zone };
                Some(MachineBlockRow {
                    id: item.id,
                    tag,
                    description,
                    zone,
                    min,
                    max,
                    section: project.machine_section(item.id),
                    hidden: self.editor.machine_hidden(item.id),
                })
            })
            .collect();
        let selected_block = match self.editor.selection() {
            Some(Selected::PanelItem(id)) if project.planned_path_anchor(page, id).is_some() => Some(id),
            _ => None,
        };
        let selected_symbol = selected_block.and_then(|id| project.layout_symbols.get(&id).cloned());
        let groups = self.editor.machine_groups().values().map(|g| (g.min, g.max)).collect();
        Some(MachineCanvas { min, max, blocks, selected_block, selected_symbol, groups })
    }

    pub(super) fn toggle_machine_zone(&mut self, section: ecad_model::SectionId) {
        self.editor.toggle_machine_section(section);
        self.inspected_path = None;
    }

    pub(super) fn pick_machine_group(&mut self, at: Point) -> bool {
        if !self.editor.machine_workspace()
            || !matches!(self.editor.tool(), Tool::Select)
            || self.editor.panel_hit(at).is_some()
        {
            return false;
        }
        let group = self
            .editor
            .machine_groups()
            .into_iter()
            .find(|(_, g)| at.x >= g.min.x && at.y >= g.min.y && at.x <= g.max.x && at.y <= g.max.y);
        if let Some((id, _)) = group {
            self.toggle_machine_zone(id);
            true
        } else {
            false
        }
    }

    pub(super) fn pick_planned_path(&mut self, at: Point) -> bool {
        if !self.editor.machine_workspace()
            || self.editor.machine_wiring()
            || !matches!(self.editor.tool(), Tool::Select)
            || self.editor.panel_hit(at).is_some()
        {
            return false;
        }
        let project = self.editor.project();
        let page = self.editor.page();
        let groups = self.editor.machine_groups();
        let path = project
            .planned_paths_on(page)
            .filter_map(|path| {
                let points = project.workspace_path_points(path, &groups)?;
                let distance =
                    points.windows(2).map(|p| crate::dist_to_segment(at, p[0], p[1])).min_by(f64::total_cmp)?;
                (distance <= self.editor.hit_tolerance).then_some((path.id, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id);
        if let Some(id) = path {
            self.inspect_planned_path(id);
            true
        } else {
            false
        }
    }

    pub(super) fn inspect_planned_path(&mut self, id: PlannedPathId) {
        if self.editor.project().planned_paths.get(&id).is_some_and(|p| p.page == self.editor.page()) {
            if self.editor.machine_wiring() {
                self.toggle_machine_wiring(false);
            }
            self.editor.select(None);
            self.editor.set_tool(Tool::Select);
            self.inspected_path = Some(id);
            self.message = Some("Planned cable selected. Its details do not change wiring.".into());
        }
    }

    pub(super) fn machine_overlays(&self, mut overlays: Vec<Overlay>) -> Vec<Overlay> {
        let project = self.editor.project();
        if self.editor.machine_workspace()
            && matches!(self.editor.tool(), Tool::Select)
            && let Some(path) = self.inspected_path.and_then(|id| project.planned_paths.get(&id))
            && path.page == self.editor.page()
            && let Some(points) = project.workspace_path_points(path, &self.editor.machine_groups())
        {
            overlays.push(Overlay::Wire { points, selected: true });
        }
        overlays
    }

    pub(super) fn edit_planned_cable_spec(&mut self, id: PlannedPathId, spec: PlannedCableSpec) {
        if let Some(path) = self.editor.project().planned_paths.get(&id)
            && path.page == self.editor.page()
            && path.spec != spec
        {
            let result = self.editor.run("Edit planned cable details", vec![Command::SetPlannedCableSpec { id, spec }]);
            self.report(result);
            if self.message.is_none() {
                self.message = Some("Planned cable details applied. No wiring changed.".into());
            }
        }
    }

    pub(super) fn set_machine_block_symbol(&mut self, item: PanelItemId, symbol: Option<SymbolId>) {
        let project = self.editor.project();
        if project.planned_path_anchor(self.editor.page(), item).is_none() {
            self.message = Some("Select a block on this machine layout.".into());
            return;
        }
        if project.layout_symbols.get(&item) != symbol.as_ref() {
            let result = self.editor.run("Change workspace symbol", vec![Command::SetLayoutSymbol { item, symbol }]);
            self.report(result);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::EquipmentSource;
    use crate::{Button, KeyName, Session, UiEvent};
    use ecad_model::requirements::RequirementKind;
    use ecad_model::structure::LocationKind;
    use ecad_model::{Command, PlannedCableSpec, Point, SymbolId};

    fn click(session: &mut Session, pt: Point) {
        let (x, y) = session.view().to_screen(pt);
        session.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        session.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
    }

    #[test]
    fn motor_operating_rating_switches_the_whole_set_without_changing_canonical_wiring() {
        use ecad_model::motor_ratings::{MotorConnection, MotorNameplate, MotorRating};
        use ecad_model::requirements::field_devices::FieldDevice;
        let dir = tempfile::tempdir().unwrap();
        let initial = ecad_model::conveyor::conveyor().unwrap();
        let schematic_motor = initial.functions.values().find(|f| f.symbol.0 == "iec.motor_3").unwrap().device;
        ecad_project::save(&initial, dir.path()).unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        assert!(s.editor().project().is_motor_device(schematic_motor));
        s.handle(UiEvent::OpenMachineWorkspace);
        s.handle(UiEvent::AddFieldEquipmentRow {
            field: FieldDevice::InductionMotor,
            description: "Conveyor motor".into(),
            quantity: 2,
            section: None,
        });
        let row = s.requirement_rows().into_iter().find(|r| r.description == "Conveyor motor").unwrap();
        for x in [80.0, 170.0] {
            s.place_equipment(EquipmentSource::Existing { id: row.key }, Point::new(x, 100.0));
        }
        let p = s.editor().project();
        let blocks = s.machine_canvas().unwrap().blocks;
        assert_eq!(blocks.len(), 2);
        let motor = s.machine_motor_device(blocks[0].id).unwrap();
        let other = s.machine_motor_device(blocks[1].id).unwrap();
        let original_net = p.netlist();
        let original_drawn = p.connections.clone();
        let original_undrawn = p.undrawn.clone();
        let original_requirements = p.requirements.clone();
        let original = p.content_hash().unwrap();
        let row = |voltage_v, current_a, connection| MotorRating {
            voltage_v,
            current_a,
            connection,
            power_factor: Some(0.82),
            frequency_hz: Some(50.0),
            speed_rpm: Some(1450),
        };
        let mut nameplate = MotorNameplate {
            power_kw: Some(2.2),
            ratings: vec![row(230.0, 8.2, MotorConnection::Delta), row(400.0, 4.7, MotorConnection::Star)],
            operating: None,
        };
        let edit = |s: &mut Session, device, nameplate| {
            s.handle(UiEvent::EditMotorNameplate { device, revision: s.editor().revision(), nameplate })
        };
        let invalid = MotorNameplate { operating: Some(3), ..nameplate.clone() };
        edit(&mut s, motor, invalid);
        assert_eq!(s.editor().project().content_hash().unwrap(), original);
        edit(&mut s, motor, nameplate.clone());
        assert_eq!(s.editor().project().devices[&motor].motor_nameplate, Some(nameplate.clone()));
        let no_choice = s.editor().project().content_hash().unwrap();
        nameplate.operating = Some(1);
        edit(&mut s, motor, nameplate.clone());
        assert_eq!(
            s.editor().project().devices[&motor].motor_nameplate.as_ref().unwrap().operating_rating(),
            Some(&nameplate.ratings[1])
        );
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.editor().project().content_hash().unwrap(), no_choice);
        s.handle(UiEvent::Key { key: KeyName::Redo });
        let p = s.editor().project();
        assert!(p.devices[&other].motor_nameplate.is_none(), "shared list row does not share individual ratings");
        assert_eq!(p.devices[&motor].motor_nameplate, Some(nameplate.clone()));
        assert_eq!(p.requirements, original_requirements);
        assert_eq!(p.connections, original_drawn);
        assert_eq!(p.undrawn, original_undrawn);
        assert_eq!(p.netlist(), original_net);
        s.handle(UiEvent::Save);
        assert_eq!(ecad_project::format_of(dir.path()).unwrap(), ecad_project::FORMAT_MOTOR_RATINGS);
        assert!(dir.path().join(".ecad/backup-before-format-15/project.json").is_file());
        let reopened = Session::open(dir.path()).unwrap();
        assert_eq!(reopened.editor().project().devices[&motor].motor_nameplate, Some(nameplate));
        assert_eq!(reopened.editor().project().netlist(), original_net);
    }

    #[test]
    fn context_edit_targets_clicked_block_and_round_trips_without_rewiring() {
        use ecad_model::panel::MachineBlockSize;
        use ecad_model::requirements::field_devices::FieldDevice;
        let dir = tempfile::tempdir().unwrap();
        ecad_project::save(&super::super::blank_project(dir.path()), dir.path()).unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        s.handle(UiEvent::Resize { width: 1200.0, height: 800.0 });
        s.handle(UiEvent::OpenMachineWorkspace);
        let page = s.editor().page();
        s.place_equipment(EquipmentSource::NewField { field: FieldDevice::InductionMotor }, Point::new(80.0, 100.0));
        s.place_equipment(EquipmentSource::NewLocation { kind: LocationKind::JunctionBox }, Point::new(200.0, 100.0));
        let p = s.editor().project();
        let (motor, device) = p
            .panel_items_on(page)
            .iter()
            .find_map(|i| match i.kind {
                ecad_model::PanelItemKind::Device { device } => Some((i.id, device)),
                _ => None,
            })
            .unwrap();
        let box_id = p.panel_items_on(page).iter().find(|i| i.id != motor).unwrap().id;
        let (a, b) = p.planned_path_anchor(page, motor).unwrap();
        let (c, d) = p.planned_path_anchor(page, box_id).unwrap();
        let mid = |a: Point, b: Point| Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        s.handle(UiEvent::PlanCablePath);
        click(&mut s, mid(a, b));
        click(&mut s, mid(c, d));
        let p = s.editor().project();
        let path = p.planned_paths.values().next().unwrap().clone();
        let ends = p.planned_path_points(&path).unwrap();
        s.handle(UiEvent::MachineWiring { enabled: true });
        click(&mut s, mid(a, b));
        s.handle(UiEvent::MachineAddTerminal { device, designation: "U".into() });
        click(&mut s, mid(c, d));
        s.handle(UiEvent::MachineAddStrip { block: box_id, tag: String::new(), first_terminal: "1".into() });
        let (from, to) = {
            let p = s.editor().project();
            let ports = p.machine_terminals_by_block(page);
            (ports[&motor][0], *ports[&box_id].iter().find(|id| p.terminals[id].point == "1").unwrap())
        };
        click(&mut s, mid(a, b));
        s.handle(UiEvent::MachineWireFrom { id: from });
        click(&mut s, mid(c, d));
        s.handle(UiEvent::MachineConnectWire {
            to,
            number: String::new(),
            cable: None,
            core: String::new(),
            cross_section: None,
        });
        let original = s.editor().project().clone();
        assert_eq!(original.undrawn.len(), 1);
        assert_eq!(s.editor().selection(), Some(crate::Selected::PanelItem(box_id)));
        let (x, y) = s.view().to_screen(mid(a, b));
        s.handle(UiEvent::SelectMachineContext { x, y });
        assert_eq!(s.editor().selection(), Some(crate::Selected::PanelItem(motor)));
        assert_eq!(s.editor().project(), &original, "a context click changes selection only");
        let before = s.machine_block_properties(motor).unwrap();
        let size = MachineBlockSize { width: 110.0, height: 68.0 };
        let edit = || UiEvent::EditMachineBlock {
            item: motor,
            revision: before.revision,
            name: "Infeed drive motor".into(),
            tag: "-M85".into(),
            size: Some(size),
        };
        s.handle(UiEvent::EditMachineBlock {
            item: motor,
            revision: before.revision.wrapping_add(1),
            name: "Stale edit".into(),
            tag: before.tag.clone(),
            size: Some(size),
        });
        assert_eq!(s.editor().project(), &original);
        s.handle(edit());
        assert_eq!(s.editor().project(), &original, "tag changes wait for confirmation");
        assert!(s.structure_change.is_some());
        s.handle(UiEvent::ConfirmStructureChange);
        let updated = s.editor().project();
        assert_eq!(updated.machine_block_sizes[&motor], size);
        assert_eq!(updated.devices[&device].tag, "-M85");
        assert_eq!(updated.devices[&device].description, "Infeed drive motor");
        assert_eq!(s.requirement_rows()[0].description, "Infeed drive motor");
        assert_eq!(updated.layout_item_size(&updated.panel_items[&motor]), None, "not a catalogue dimension");
        assert_eq!(updated.planned_paths[&path.id], path);
        assert_ne!(updated.planned_path_points(&path).unwrap(), ends);
        assert_eq!(updated.undrawn, original.undrawn);
        assert_eq!(updated.bridges, original.bridges);
        let written = updated.content_hash().unwrap();
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.editor().project(), &original);
        s.handle(UiEvent::Key { key: KeyName::Redo });
        assert_eq!(s.editor().project().content_hash().unwrap(), written);
        s.handle(UiEvent::Save);
        assert_eq!(ecad_project::format_of(dir.path()).unwrap(), ecad_project::FORMAT_MACHINE_BLOCK_SIZES);
        assert!(dir.path().join(".ecad/backup-before-format-14/project.json").is_file());
        let reopened = Session::open(dir.path()).unwrap();
        let p = reopened.editor().project();
        assert_eq!(p.content_hash().unwrap(), written);
        let mut scratch = p.clone();
        let undo = scratch.apply(Command::RemovePanelItem(motor)).unwrap();
        assert!(!scratch.machine_block_sizes.contains_key(&motor));
        scratch.apply(undo).unwrap();
        assert_eq!(&scratch, p);
    }

    #[test]
    fn an_expandable_workspace_uses_the_same_layout_and_persists_only_planning_details() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        let net = s.editor().project().netlist();
        let cables = s.editor().project().cables.clone();
        let schematic = s.editor().page();
        s.handle(UiEvent::AddMachineOverview);
        let machine = s.editor().page();
        let unchanged = s.editor().project().content_hash().unwrap();
        let revision = s.editor().scene_revision();
        s.handle(UiEvent::MachineWorkspace { enabled: true });
        assert!(s.editor().machine_workspace());
        assert_ne!(s.editor().scene_revision(), revision);
        assert_eq!(s.editor().project().content_hash().unwrap(), unchanged);
        assert_eq!(s.editor().panel_frame().unwrap().scale, 1.0);

        s.handle(UiEvent::PlanEquipment { source: EquipmentSource::New { kind: RequirementKind::Motor } });
        click(&mut s, Point::new(95.0, 100.0));
        s.handle(UiEvent::CenterMachineWorkspace { at: Point::new(720.0, 300.0) });
        s.handle(UiEvent::PlanEquipment { source: EquipmentSource::NewLocation { kind: LocationKind::Cabinet } });
        click(&mut s, Point::new(720.0, 300.0));
        let p = s.editor().project();
        assert!(p.panels[&machine].width > 720.0);
        let map = s.frame(None, [0; 3]).layout.unwrap().machine_canvas.unwrap();
        assert_eq!(map.blocks.len(), 2);
        assert!(map.max.x > 720.0);
        let motor = map.blocks.iter().find(|row| row.description == "Motor").unwrap().id;
        let cabinet = map.blocks.iter().find(|row| row.description == "Cabinet").unwrap().id;
        let midpoint = |b: (Point, Point)| Point::new((b.0.x + b.1.x) / 2.0, (b.0.y + b.1.y) / 2.0);
        let a = midpoint(p.planned_path_anchor(machine, motor).unwrap());
        let b = midpoint(p.planned_path_anchor(machine, cabinet).unwrap());
        s.handle(UiEvent::PlanCablePath);
        click(&mut s, a);
        click(&mut s, b);
        let path = s.editor().project().planned_paths.values().next().unwrap();
        let id = path.id;
        let pts = s.editor().project().planned_path_points(path).unwrap();
        s.handle(UiEvent::MachineWiring { enabled: false });
        click(&mut s, midpoint((pts[0], pts[1])));
        assert_eq!(s.frame(None, [0; 3]).layout.unwrap().inspected_path, Some(id));
        let blank = s.editor().project().content_hash().unwrap();

        let invalid = PlannedCableSpec { cores: Some(0), ..Default::default() };
        s.handle(UiEvent::EditPlannedCableSpec { id, spec: invalid });
        assert_eq!(s.editor().project().content_hash().unwrap(), blank);

        let spec = PlannedCableSpec {
            cable_type: "Test cable".into(),
            cores: Some(4),
            area_mm2: Some(0.75),
            shielded: Some(true),
        };
        s.handle(UiEvent::EditPlannedCableSpec { id, spec: spec.clone() });
        let symbol = SymbolId::new("iec.motor_1");
        s.handle(UiEvent::SetMachineBlockSymbol { item: motor, symbol: Some(symbol.clone()) });
        assert!(s.editor.run("Delete symbol in use", vec![Command::RemoveSymbol(symbol.clone())]).is_err());
        let project = s.editor().project();
        assert_eq!(project.planned_paths[&id].spec, spec);
        assert_eq!(project.layout_symbols.get(&motor), Some(&symbol));
        assert_eq!(project.netlist(), net);
        assert_eq!(project.cables, cables);
        let expected = project.content_hash().unwrap();
        let section = project.machine_section(motor).unwrap();
        s.handle(UiEvent::ToggleMachineZone { section });
        let groups = s.editor().machine_groups();
        assert_eq!(groups[&section].count, 1);
        let path = &s.editor().project().planned_paths[&id];
        let projected = s.editor().project().workspace_path_points(path, &groups).unwrap();
        assert_ne!(projected[0], pts[0], "the path follows the collapsed zone in the overview");
        assert_eq!(s.editor().project().planned_path_points(path).unwrap(), pts);
        assert_eq!(s.editor().project().content_hash().unwrap(), expected);
        s.handle(UiEvent::FocusMachineBlock { item: motor });
        assert!(s.editor().machine_groups().is_empty(), "focusing a hidden member expands its zone");

        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert!(!s.editor().project().layout_symbols.contains_key(&motor));
        s.handle(UiEvent::Key { key: KeyName::Redo });
        s.handle(UiEvent::Save);
        assert_eq!(ecad_project::format_of(dir.path()).unwrap(), ecad_project::FORMAT_WORKSPACE_DETAILS);
        assert!(dir.path().join(".ecad/backup-before-format-12/project.json").is_file());
        let mut reopened = Session::open(dir.path()).unwrap();
        assert_eq!(reopened.editor().project().content_hash().unwrap(), expected);
        reopened.handle(UiEvent::ShowPage { id: machine });
        reopened.handle(UiEvent::MachineWorkspace { enabled: true });
        assert!(!reopened.frame(None, [0; 3]).base.unwrap().is_empty());
        reopened.handle(UiEvent::FocusMachineBlock { item: cabinet });
        assert_eq!(reopened.frame(None, [0; 3]).layout.unwrap().machine_canvas.unwrap().selected_block, Some(cabinet));
        let pdf = dir.path().join("machine-area.pdf");
        reopened.handle(UiEvent::ExportMachineArea { path: pdf.clone() });
        assert!(std::fs::read(pdf).unwrap().starts_with(b"%PDF-"));
        assert_eq!(reopened.editor().project().content_hash().unwrap(), expected);
        reopened.handle(UiEvent::ShowPage { id: schematic });
        assert!(!reopened.editor().machine_workspace());
    }
}
