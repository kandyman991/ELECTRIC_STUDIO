//! The native CAD window (C0): layers with visibility and lock, a new layer, and the blocks.
//! Every change is a registry edit through the session (one undo step). Drawing tools, grips
//! and snapping come with C1.

use super::{App, Frame, UiEvent, egui};
use serde_json::json;

#[derive(Default)]
pub(super) struct Fields {
    new_layer: String,
}

impl App {
    pub(super) fn cad_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let fields = &mut self.cad_fields;
        let mut events = Vec::new();
        // A layer record with one change; the session refuses anything invalid.
        let layer_op = |row: &ecad_editor::session::cad::CadLayerRow, visible: bool, locked: bool| {
            let mut record = row.record.clone();
            record["visible"] = json!(visible);
            record["locked"] = json!(locked);
            UiEvent::CadOp { op: "put_cad_layer".into(), args: json!({ "record": record }) }
        };
        egui::Window::new("CAD layers and blocks").open(&mut self.show_cad).default_width(420.0).show(ctx, |ui| {
            ui.label(format!("{} annotations on this page", frame.cad.annotations));
            ui.heading("Layers");
            egui::Grid::new("cad-layers").num_columns(4).show(ui, |ui| {
                for row in &frame.cad.layers {
                    let [r, g, b] = row.color;
                    ui.colored_label(egui::Color32::from_rgb(r, g, b), &row.name);
                    let mut visible = row.visible;
                    if ui.checkbox(&mut visible, "visible").changed() {
                        events.push(layer_op(row, visible, row.locked));
                    }
                    let mut locked = row.locked;
                    if ui.checkbox(&mut locked, "locked").changed() {
                        events.push(layer_op(row, row.visible, locked));
                    }
                    ui.label(format!("{} annotations", row.annotations));
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut fields.new_layer);
                if ui.button("New layer").clicked() && !fields.new_layer.trim().is_empty() {
                    events.push(UiEvent::CadOp {
                        op: "put_cad_layer".into(),
                        args: json!({"record": {"name": fields.new_layer.trim(), "color": [0, 0, 0], "line_weight": 25}}),
                    });
                    fields.new_layer.clear();
                }
            });
            ui.heading("Blocks");
            for (_, name, inserts) in &frame.cad.blocks {
                ui.label(format!("{name} ({inserts} inserts)"));
            }
        });
        for e in events {
            self.send(e);
        }
    }
}
