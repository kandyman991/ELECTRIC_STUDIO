use super::{App, ERROR, Frame, UiEvent, egui, structure_choice};
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Fields {
    section: String,
    location: String,
    selected: String,
    record: String,
    device: String,
    product: String,
    from: String,
    mapping: String,
    reserve_inputs: u32,
    reserve_outputs: u32,
    verify_note: String,
    error: String,
}

impl App {
    pub(super) fn requirements_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let fields = &mut self.requirement_fields;
        let mut events = Vec::new();
        let event = |op: &str, args| UiEvent::Product { op: op.into(), args };
        egui::Window::new("Equipment requirements")
            .open(&mut self.show_requirements)
            .default_width(680.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if let Some(section) = structure_choice(ui, "requirement-section", "Section", &fields.section, &frame.structure.sections) {
                        fields.section = section;
                    }
                    if let Some(location) = structure_choice(ui, "requirement-location", "Location", &fields.location, &frame.structure.locations) {
                        fields.location = location;
                    }
                });
                let section = frame.structure.sections.iter().find(|row| row.designation == fields.section);
                let location = frame.structure.locations.iter().find(|row| row.designation == fields.location);
                let first = section.or_else(|| frame.structure.sections.first());
                if ui.add_enabled(first.is_some(), egui::Button::new("New requirement")).clicked()
                    && let Some(section) = first
                {
                    let mut record = json!({
                        "id": ecad_model::requirements::RequirementId::new(),
                        "kind": "generic", "section": section.id, "description": "", "quantity": 1, "parameters": {}
                    });
                    if let Some(location) = location {
                        record["location"] = json!(location.id);
                    }
                    fields.selected.clear();
                    fields.record = format!("{record:#}");
                    fields.error.clear();
                }
                egui::ScrollArea::vertical().id_salt("requirement-list").max_height(145.0).show(ui, |ui| {
                    for row in frame.requirements.iter().filter(|row| {
                        (fields.section.is_empty() || row.section == fields.section)
                            && (fields.location.is_empty() || row.location == fields.location)
                    }) {
                        let label = format!("{} {} · {}", row.section, row.location, row.label);
                        if ui.selectable_label(fields.selected == row.id, label).clicked() {
                            fields.selected.clone_from(&row.id);
                            fields.record.clone_from(&row.record);
                            fields.error.clear();
                        }
                    }
                });
                if !fields.record.is_empty() {
                    ui.label("Requirement record");
                    ui.add(egui::TextEdit::multiline(&mut fields.record).code_editor().desired_rows(9).desired_width(f32::INFINITY));
                    if ui.button("Save requirement").clicked() {
                        match serde_json::from_str::<Value>(&fields.record) {
                            Ok(record) => {
                                events.push(event("put_requirement", json!({ "record": record })));
                                fields.error.clear();
                            }
                            Err(error) => fields.error = error.to_string(),
                        }
                    }
                }
                if let Some(row) = frame.requirements.iter().find(|row| row.id == fields.selected) {
                    ui.separator();
                    for issue in &row.issues {
                        ui.colored_label(ERROR, issue);
                    }
                    ui.horizontal(|ui| {
                        ui.label("Verification note");
                        ui.text_edit_singleline(&mut fields.verify_note);
                    });
                    for (key, value, verified) in &row.parameters {
                        ui.horizontal(|ui| {
                            ui.label(format!("{key} = {value}"));
                            if *verified {
                                ui.label("Verified");
                            }
                            if ui.button("Review verification").clicked() {
                                events.push(event("verify_requirement", json!({
                                    "requirement": row.id, "parameter": key, "note": fields.verify_note
                                })));
                            }
                        });
                    }
                    ui.separator();
                    ui.label(format!("Linked devices · {}", row.devices.join(", ")));
                    ui.horizontal(|ui| {
                        ui.label("Device designation");
                        ui.text_edit_singleline(&mut fields.device);
                        if ui.button("Link device").clicked() {
                            events.push(event("link_requirement", json!({ "requirement": row.id, "device": fields.device })));
                        }
                        if ui.button("Unlink device").clicked() {
                            events.push(event("link_requirement", json!({ "device": fields.device })));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Reserved DI / DO");
                        ui.add(egui::DragValue::new(&mut fields.reserve_inputs));
                        ui.add(egui::DragValue::new(&mut fields.reserve_outputs));
                        if ui.button("Set reservations").clicked() {
                            events.push(event("reserve_requirement_io", json!({
                                "device": fields.device, "digital_inputs": fields.reserve_inputs, "digital_outputs": fields.reserve_outputs
                            })));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Product");
                        ui.text_edit_singleline(&mut fields.product);
                        ui.label("Replace product");
                        ui.text_edit_singleline(&mut fields.from);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Terminal mapping");
                        ui.text_edit_singleline(&mut fields.mapping);
                        if ui.button("Review selection").clicked() {
                            let mut args = json!({ "device": fields.device, "product": fields.product, "mapping": fields.mapping });
                            if !fields.from.is_empty() {
                                args["from"] = json!(fields.from);
                            }
                            events.push(event("replace_product", args));
                        }
                    });
                    if ui.button("Remove requirement").clicked() {
                        events.push(event("remove_requirement", json!({ "requirement": row.id })));
                    }
                }
                if !fields.error.is_empty() {
                    ui.colored_label(ERROR, &fields.error);
                }
                ui.label(&frame.status);
            });
        for event in events {
            self.send(event);
        }
    }
}
