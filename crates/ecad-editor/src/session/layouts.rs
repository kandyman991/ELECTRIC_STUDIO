//! The app's layout tools (M15): layout operations through the registry (the same as the CLI
//! and MCP), the explicit placement of not-placed equipment (previewed, confirmed like any
//! global change), and cross-probing between a device's schematic drawings and its place on a
//! layout. Nothing here decides anything the registry and model don't.

use super::{MachineLocationRow, PlannedPathRow, Session};
use crate::registry;
use crate::{Hit, Selected, Tool};
use ecad_model::panel::{LayoutKind, MAX_PLAN_WAYPOINTS, PANEL_GRID};
use ecad_model::structure::LocationKind;
use ecad_model::{Command, PageId, PanelItemId, PanelItemKind, PlannedCablePath, PlannedPathId, Point};

/// The layout operations the app sends by name.
const OPS: &[&str] = &[
    "add_layout_page",
    "set_layout",
    "place_on_layout",
    "add_rail",
    "add_duct",
    "move_layout_item",
    "align_layout_items",
    "remove_layout_item",
    "set_cable_route",
    "set_cable_lengths",
];

impl Session {
    /// A layout edit by registry name: one undo step.
    pub(super) fn layout_op(&mut self, op: &str, args: &serde_json::Value) {
        if op == "place_unplaced" {
            return self.place_unplaced(args);
        }
        if !OPS.contains(&op) {
            self.message = Some(format!("`{op}` is not a layout edit"));
            return;
        }
        let args = if args.is_null() { serde_json::json!({}) } else { args.clone() };
        match registry::lower(self.editor.project(), op, &args) {
            Ok(l) => {
                let r = self.editor.run(&l.label, l.commands);
                self.report(r);
                if self.message.is_none() {
                    self.message = Some(l.label);
                }
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// Preview placing the not-placed equipment into free rail space (a global operation):
    /// confirming applies it as one undo step; nothing already placed moves.
    fn place_unplaced(&mut self, args: &serde_json::Value) {
        let args = if args.is_null() { serde_json::json!({}) } else { args.clone() };
        let ctx = self.context();
        match registry::lower_with(&ctx, self.editor.project(), "place_unplaced", &args) {
            Ok(l) => {
                let mut notes: Vec<String> = l.result["placed"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|x| {
                        format!(
                            "place {} on {} at {}",
                            x["device"].as_str().unwrap_or(""),
                            x["page"].as_str().unwrap_or(""),
                            x["at"]
                        )
                    })
                    .collect();
                notes.extend(crate::change::operation_notes(&l.result));
                self.stage_edit(&l.label, l.commands, notes, true);
            }
            Err(e) => self.message = Some(e),
        }
    }

    /// Show a device's place on its layout and select it.
    pub(super) fn show_on_layout(&mut self, device: ecad_model::DeviceId) {
        let Some(item) = self.editor.project().panel_item_of(device).map(|i| (i.page, i.id)) else {
            let tag = self.editor.project().full_designation(device);
            let target = self
                .editor
                .project()
                .target_layout(device)
                .and_then(|p| self.editor.project().pages.get(&p).map(|pg| pg.name.clone()));
            self.message = Some(match target {
                Some(page) => format!("{tag} is not placed yet: it belongs on layout {page}"),
                None => format!("{tag} is on no layout"),
            });
            return;
        };
        match self.editor.set_page(item.0) {
            Ok(()) => self.editor.select(Some(Selected::PanelItem(item.1))),
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    /// Show a device's first schematic drawing and select it.
    pub(super) fn show_in_schematic(&mut self, device: ecad_model::DeviceId) {
        let project = self.editor.project();
        let pages = project.pages_in_order();
        let rank = |id: &ecad_model::PageId| pages.iter().position(|p| p.id == *id).unwrap_or(usize::MAX);
        let first = project
            .functions_of(device)
            .filter(|f| !project.panels.contains_key(&f.page))
            .min_by_key(|f| (rank(&f.page), f.id.0))
            .map(|f| (f.page, f.id));
        match first {
            Some((page, f)) => match self.editor.set_page(page) {
                Ok(()) => self.editor.select(Some(Selected::Function(f))),
                Err(e) => self.message = Some(e.to_string()),
            },
            None => self.message = Some(format!("{} is not drawn on a schematic", project.full_designation(device))),
        }
    }
}

impl Session {
    pub(super) fn machine_plan_rows(&self, page: PageId) -> (Vec<PlannedPathRow>, Vec<MachineLocationRow>) {
        let project = self.editor.project();
        if project.panels.get(&page).map(|p| p.kind) != Some(LayoutKind::Machine) {
            return Default::default();
        }
        let name = |id| {
            project.panel_items.get(&id).map(|item| match item.kind {
                PanelItemKind::Device { device } => project.device_selector(device),
                PanelItemKind::Location { location } => project.location_designation(location),
                _ => String::new(),
            })
        };
        let paths = project
            .planned_paths_on(page)
            .filter_map(|path| {
                Some(PlannedPathRow {
                    id: path.id,
                    from: name(path.from)?,
                    to: name(path.to)?,
                    spec: path.spec.clone(),
                })
            })
            .collect();
        let already_placed: std::collections::BTreeSet<_> = project
            .panel_items_on(page)
            .into_iter()
            .filter_map(|item| match item.kind {
                PanelItemKind::Location { location } => Some(location),
                _ => None,
            })
            .collect();
        let locations = project
            .locations_in_order()
            .into_iter()
            .filter(|(_, location)| {
                matches!(location.kind, LocationKind::Cabinet | LocationKind::JunctionBox)
                    && !already_placed.contains(&location.id)
            })
            .map(|(_, location)| MachineLocationRow {
                id: location.id,
                kind: location.kind,
                designation: project.location_designation(location.id),
            })
            .collect();
        (paths, locations)
    }

    pub(super) fn start_planned_path(&mut self) {
        let page = self.editor.page();
        let project = self.editor.project();
        if project.panels.get(&page).map(|p| p.kind) != Some(LayoutKind::Machine) {
            self.message = Some("Open a machine layout first.".into());
            return;
        }
        if project
            .panel_items_on(page)
            .iter()
            .filter(|item| matches!(item.kind, PanelItemKind::Device { .. } | PanelItemKind::Location { .. }))
            .take(2)
            .count()
            < 2
        {
            self.message = Some("Place at least two blocks first.".into());
            return;
        }
        self.editor.set_tool(Tool::PlanPath { from: None, waypoints: Vec::new() });
        self.message = Some("Click the first block for the planned cable path.".into());
    }

    pub(super) fn plan_path_click(&mut self, from: Option<PanelItemId>, mut waypoints: Vec<Point>, point: Point) {
        let project = self.editor.project();
        let page = self.editor.page();
        let Some(panel) = project.panels.get(&page).filter(|p| p.kind == LayoutKind::Machine) else { return };
        let Some(frame) = self.editor.panel_frame() else { return };
        let hit = match self.editor.panel_hit(point) {
            Some(Hit::PanelItem(id)) if project.planned_path_anchor(page, id).is_some() => Some(id),
            _ => None,
        };
        match (from, hit) {
            (None, Some(from)) => {
                self.editor.set_tool(Tool::PlanPath { from: Some(from), waypoints });
                self.message =
                    Some("Click the destination block, or click blank space to add a corner. Esc cancels.".into());
            }
            (Some(from), Some(to)) if from != to => {
                let mut commands = Vec::new();
                if self.editor.machine_workspace() && waypoints.iter().any(|&p| !panel.contains_plan_point(p)) {
                    let end = waypoints.iter().fold(Point::ZERO, |m, p| Point::new(m.x.max(p.x), m.y.max(p.y)));
                    let Some(expanded) = super::machine::expand_panel(panel, end) else {
                        self.message = Some("The cable corner exceeds the supported workspace area.".into());
                        return;
                    };
                    commands.push(Command::SetPanel { page, panel: Some(expanded) });
                }
                let id = PlannedPathId::new();
                commands.push(Command::AddPlannedPath(PlannedCablePath {
                    id,
                    page,
                    from,
                    to,
                    waypoints,
                    spec: Default::default(),
                }));
                match self.editor.run("Add planned cable path", commands) {
                    Ok(()) => {
                        self.editor.set_tool(Tool::Select);
                        if self.editor.machine_workspace() {
                            self.inspect_planned_path(id);
                        }
                        self.message = Some("Planned cable path added. No wiring changed.".into());
                    }
                    Err(e) => self.message = Some(e.to_string()),
                }
            }
            (Some(from), None) => {
                let point = frame.to_plate(point);
                let snap = |v: f64| (v / PANEL_GRID).round() * PANEL_GRID;
                let corner = Point::new(snap(point.x), snap(point.y));
                let workspace_area = self.editor.machine_workspace()
                    && point.x >= 0.0
                    && point.y >= 0.0
                    && point.x <= super::machine::WORKSPACE_LIMIT
                    && point.y <= super::machine::WORKSPACE_LIMIT;
                if (workspace_area || (panel.contains_plan_point(point) && panel.contains_plan_point(corner)))
                    && waypoints.len() < MAX_PLAN_WAYPOINTS
                    && waypoints.last() != Some(&corner)
                {
                    waypoints.push(corner);
                    self.editor.set_tool(Tool::PlanPath { from: Some(from), waypoints });
                    self.message = Some("Corner added. Click another corner or the destination block.".into());
                } else {
                    self.message = Some("Choose a new corner inside the machine outline, or finish at a block.".into());
                }
            }
            (Some(_), Some(_)) => self.message = Some("Choose a different destination block.".into()),
            (None, None) => self.message = Some("Start the path by clicking a block.".into()),
        }
    }

    pub(super) fn remove_planned_path(&mut self, id: PlannedPathId) {
        let page = self.editor.page();
        if self.editor.project().planned_paths.get(&id).is_some_and(|p| p.page == page) {
            self.editor.set_tool(Tool::Select);
            let result = self.editor.run("Remove planned cable path", vec![Command::RemovePlannedPath(id)]);
            self.report(result);
            if self.message.is_none() {
                self.message = Some("Planned cable path removed.".into());
            }
        }
    }
}
