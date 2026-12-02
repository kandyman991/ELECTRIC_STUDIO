//! The app's layout tools (M15): layout operations through the registry (the same as the CLI
//! and MCP), the explicit placement of not-placed equipment (previewed, confirmed like any
//! global change), and cross-probing between a device's schematic drawings and its place on a
//! layout. Nothing here decides anything the registry and model don't.

use super::Session;
use crate::Selected;
use crate::registry;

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
