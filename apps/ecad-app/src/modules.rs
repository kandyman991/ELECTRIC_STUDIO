//! The functional module window (M16): open a module library, pick a definition, edit its
//! parameters and interface bindings, and preview. The preview and the explicit confirmation are
//! the structure-change window's; nothing here decides anything the session doesn't.

use super::{App, Frame, UiEvent, egui};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Fields {
    library: String,
    selected: String,
    designation: String,
    parent: String,
    location: String,
    /// Parameter values as typed: a number (the default's unit) or `number unit`, or text.
    parameters: BTreeMap<String, String>,
    /// Interface bindings: `node:<name>`, `terminal:<device>:<designation>` or an endpoint JSON.
    bindings: BTreeMap<String, String>,
    instance: String,
}

/// A typed parameter value from the text a person entered, of the parameter's type.
fn typed(kind: &str, default: &str, text: &str) -> Value {
    let text = text.trim();
    match kind {
        "choice" => return json!({"type":"choice","value": text}),
        "text" => return json!({"type":"text","value": text}),
        "boolean" => return json!({"type":"boolean","value": text == "true"}),
        _ => {}
    }
    let (number, unit) = match text.split_once(' ') {
        Some((n, u)) => (n, u.trim()),
        None => (text, ""),
    };
    let default_unit = default.split_once(' ').map(|(_, u)| u).unwrap_or("");
    if let Ok(value) = number.parse::<f64>() {
        if !default_unit.is_empty() || !unit.is_empty() {
            return json!({"type":"quantity","value":value,"unit": if unit.is_empty() { default_unit } else { unit }});
        }
        if let Ok(count) = number.parse::<u32>() {
            return json!({"type":"count","value":count});
        }
    }
    match text {
        "true" | "false" => json!({"type":"boolean","value": text == "true"}),
        _ => json!({"type":"text","value": text}),
    }
}

impl App {
    pub(super) fn modules_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let fields = &mut self.module_fields;
        let mut events = Vec::new();
        egui::Window::new("Functional modules").open(&mut self.show_modules).default_size([680.0, 560.0]).show(
            ctx,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Module library");
                    ui.text_edit_singleline(&mut fields.library);
                    if ui.button("Open").clicked() && !fields.library.trim().is_empty() {
                        events.push(UiEvent::OpenModuleLibrary { path: fields.library.trim().into() });
                    }
                });
                for r in &frame.modules.rejected {
                    ui.colored_label(egui::Color32::from_rgb(200, 60, 40), r);
                }
                ui.separator();
                egui::ScrollArea::vertical().id_salt("module-definitions").max_height(120.0).show(ui, |ui| {
                    for d in &frame.modules.definitions {
                        let label = format!("{}  {} ({})", d.key, d.title, d.origin);
                        if ui.selectable_label(fields.selected == d.key, label).clicked() {
                            fields.selected = d.key.clone();
                            fields.parameters =
                                d.parameters.iter().map(|(n, v, _, _)| (n.clone(), v.clone())).collect();
                            fields.bindings = d.interfaces.iter().map(|(n, _, _)| (n.clone(), String::new())).collect();
                        }
                    }
                });
                let Some(definition) = frame.modules.definitions.iter().find(|d| d.key == fields.selected) else {
                    return;
                };
                ui.horizontal(|ui| {
                    ui.label("Designation");
                    ui.text_edit_singleline(&mut fields.designation).on_hover_text("The new section, e.g. Z2");
                    ui.label("In section");
                    ui.text_edit_singleline(&mut fields.parent).on_hover_text("=CONV, or empty for the top");
                    ui.label("Location");
                    ui.text_edit_singleline(&mut fields.location).on_hover_text("+CAB, or empty");
                });
                ui.heading("Parameters");
                egui::Grid::new("module-parameters").num_columns(3).show(ui, |ui| {
                    for (name, default, description, _) in &definition.parameters {
                        ui.label(name);
                        ui.text_edit_singleline(
                            fields.parameters.entry(name.clone()).or_insert_with(|| default.clone()),
                        );
                        ui.label(description);
                        ui.end_row();
                    }
                });
                ui.heading("Interfaces");
                egui::ScrollArea::vertical().id_salt("module-interfaces").max_height(200.0).show(ui, |ui| {
                    egui::Grid::new("module-bindings").num_columns(3).show(ui, |ui| {
                        for (name, kind, description) in &definition.interfaces {
                            ui.label(format!("{name} ({kind})"));
                            ui.text_edit_singleline(fields.bindings.entry(name.clone()).or_default())
                                .on_hover_text("node:<name> or terminal:<device>:<designation>");
                            ui.label(description);
                            ui.end_row();
                        }
                    });
                });
                if ui
                    .button("Preview")
                    .on_hover_text("Shows what is created; nothing changes until you confirm")
                    .clicked()
                {
                    let parameters: serde_json::Map<String, Value> = definition
                        .parameters
                        .iter()
                        .filter_map(|(name, default, _, kind)| {
                            let text = fields.parameters.get(name)?;
                            (text != default).then(|| (name.clone(), typed(kind, default, text)))
                        })
                        .collect();
                    let bindings: serde_json::Map<String, Value> = fields
                        .bindings
                        .iter()
                        .filter(|(_, v)| !v.trim().is_empty())
                        .map(|(k, v)| (k.clone(), serde_json::from_str(v).unwrap_or_else(|_| json!(v.trim()))))
                        .collect();
                    let mut configuration = json!({
                        "designation": fields.designation.trim(), "parameters": parameters, "bindings": bindings
                    });
                    if !fields.parent.trim().is_empty() {
                        configuration["parent"] = json!(fields.parent.trim());
                    }
                    if !fields.location.trim().is_empty() {
                        configuration["location"] = json!(fields.location.trim());
                    }
                    let source = if definition.origin == "library" { "library" } else { "retained" };
                    events.push(UiEvent::ModuleOp {
                        op: "instantiate_module".into(),
                        args: json!({"record": {source: definition.key, "configuration": configuration}}),
                    });
                }
                ui.separator();
                ui.heading("Instances");
                for i in &frame.modules.instances {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} {} · {}", i.section, i.module, i.id));
                        if ui
                            .button("Remove…")
                            .on_hover_text("Previewed; refused with the reasons if anything was built on it")
                            .clicked()
                        {
                            fields.instance = i.id.to_string();
                            events.push(UiEvent::ModuleOp { op: "remove_module".into(), args: json!({"id": i.id}) });
                        }
                    });
                }
            },
        );
        for e in events {
            self.send(e);
        }
    }
}
