use super::Session;
use crate::{Overlay, Selected, Tool};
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
                        (project.device_selector(device), d.description.clone(), zone)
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
