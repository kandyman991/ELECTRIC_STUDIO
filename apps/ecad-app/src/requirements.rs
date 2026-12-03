use super::{App, ERROR, Frame, UiEvent, egui, structure_choice};
use ecad_editor::{EquipmentSource, LayoutInfo};
use ecad_model::SectionId;
use ecad_model::requirements::field_devices::{FieldDevice, GROUPS};
use ecad_model::requirements::{RequirementId, RequirementKind};
use ecad_model::structure::LocationKind;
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

pub(super) struct EquipmentFields {
    project: std::path::PathBuf,
    kind: RequirementKind,
    field: Option<FieldDevice>,
    description: String,
    quantity: u32,
    section: Option<SectionId>,
    edit: Option<(RequirementId, String, u32)>,
}

impl Default for EquipmentFields {
    fn default() -> Self {
        Self {
            project: Default::default(),
            kind: RequirementKind::Motor,
            field: None,
            description: String::new(),
            quantity: 1,
            section: None,
            edit: None,
        }
    }
}

const EQUIPMENT_KINDS: &[RequirementKind] = &[
    RequirementKind::Motor,
    RequirementKind::Sensor,
    RequirementKind::Actuator,
    RequirementKind::Valve,
    RequirementKind::Drive,
    RequirementKind::OperatorDevice,
    RequirementKind::PowerSupply,
    RequirementKind::Plc,
    RequirementKind::RemoteIo,
    RequirementKind::ProtectionDevice,
    RequirementKind::SafetyEquipment,
    RequirementKind::Generic,
];

fn kind_label(kind: RequirementKind) -> &'static str {
    match kind {
        RequirementKind::Motor => "Motor",
        RequirementKind::Sensor => "Sensor",
        RequirementKind::Actuator => "Actuator",
        RequirementKind::Valve => "Valve",
        RequirementKind::Drive => "Drive / inverter",
        RequirementKind::OperatorDevice => "Operator device",
        RequirementKind::PowerSupply => "Power supply",
        RequirementKind::Plc => "PLC",
        RequirementKind::RemoteIo => "Remote I/O",
        RequirementKind::ProtectionDevice => "Protection device",
        RequirementKind::SafetyEquipment => "Safety equipment",
        RequirementKind::Generic => "Other",
    }
}

impl App {
    pub(super) fn machine_equipment_tools(
        &mut self,
        ui: &mut egui::Ui,
        frame: &Frame,
        layout: &LayoutInfo,
        events: &mut Vec<UiEvent>,
    ) {
        if layout.machine_canvas.is_none() && ui.button("Open machine workspace").clicked() {
            events.push(UiEvent::MachineWorkspace { enabled: true });
        }
        ui.small("Place equipment, then right-click to connect pins.");
        ui.menu_button("+ Library motor…", |ui| {
            for symbol in frame.palette.iter().filter(|s| matches!(s.id.as_str(), "iec.motor_3" | "iec.motor_1")) {
                if ui.button(&symbol.description).clicked() {
                    events.push(UiEvent::PlanEquipment {
                        source: EquipmentSource::LibraryMotor { symbol: ecad_model::SymbolId::new(&symbol.id) },
                    });
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Place a motor symbol and its library pins. No manufacturer part or ratings are assumed.");
        egui::containers::menu::MenuButton::new("+ Field device…")
            .config(
                egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
            )
            .ui(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("field-catalog")
                    .min_scrolled_height(300.0)
                    .max_height(380.0)
                    .auto_shrink([true, false])
                    .show(ui, |ui| {
                        ui.set_min_width(215.0);
                        for (group, heading) in GROUPS.iter().enumerate() {
                            egui::CollapsingHeader::new(*heading).default_open(group == 0).show(ui, |ui| {
                                for &field in FieldDevice::ALL.iter().filter(|f| f.preset().group == group) {
                                    if ui.button(field.preset().label).clicked() {
                                        events.push(UiEvent::PlanEquipment {
                                            source: EquipmentSource::NewField { field },
                                        });
                                        ui.close();
                                    }
                                }
                                if *heading == "Field wiring" && ui.button("Passive junction box").clicked() {
                                    events.push(UiEvent::PlanEquipment {
                                        source: EquipmentSource::NewLocation { kind: LocationKind::JunctionBox },
                                    });
                                    ui.close();
                                }
                            });
                        }
                    });
            });
        ui.horizontal_wrapped(|ui| {
            for kind in [RequirementKind::Motor, RequirementKind::Sensor, RequirementKind::Actuator] {
                if ui
                    .button(format!("+ {}", kind_label(kind)))
                    .on_hover_text("Click the layout next. This also adds one row to Equipment.")
                    .clicked()
                {
                    events.push(UiEvent::PlanEquipment { source: EquipmentSource::New { kind } });
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [(LocationKind::Cabinet, "+ Cabinet"), (LocationKind::JunctionBox, "+ Junction box")] {
                if ui
                    .button(label)
                    .on_hover_text("Create a new location block. Pick an existing location below to reuse it.")
                    .clicked()
                {
                    events.push(UiEvent::PlanEquipment { source: EquipmentSource::NewLocation { kind } });
                }
            }
        });
        if !layout.unplaced_locations.is_empty() {
            ui.menu_button("Place existing location…", |ui| {
                for location in &layout.unplaced_locations {
                    let name = match location.kind {
                        LocationKind::Cabinet => "Cabinet",
                        LocationKind::JunctionBox => "Junction box",
                        _ => "Location",
                    };
                    if ui.button(format!("{name} {}", location.designation)).clicked() {
                        events.push(UiEvent::PlanEquipment {
                            source: EquipmentSource::ExistingLocation { location: location.id },
                        });
                        ui.close();
                    }
                }
            });
        }
        let routing = frame.tool.starts_with("plan-path-");
        if ui
            .selectable_label(routing, "Plan cable path")
            .on_hover_text("Click two blocks. Click blank space for corners. No wiring or cable lengths are created.")
            .clicked()
        {
            events.push(UiEvent::PlanCablePath);
        }
        match frame.tool.as_str() {
            "plan-equipment" => {
                ui.small("Click inside the layout to place. Esc cancels.");
            }
            "plan-path-start" => {
                ui.small("Click the first block.");
            }
            "plan-path-end" => {
                ui.small("Click a corner or the destination. Esc cancels.");
            }
            _ => {}
        }
        if !layout.planned_paths.is_empty() {
            ui.collapsing(format!("Planned paths ({})", layout.planned_paths.len()), |ui| {
                ui.small("Dashed paths are planning only, not wired cables.");
                ui.small("Saving paths with cable details uses project format 12.");
                for path in &layout.planned_paths {
                    ui.horizontal_wrapped(|ui| {
                        if ui.link(format!("{} → {}", path.from, path.to)).clicked() {
                            events.push(UiEvent::SelectPlannedCablePath { id: path.id });
                        }
                        if ui.small_button("Remove").clicked() {
                            events.push(UiEvent::RemovePlannedCablePath { id: path.id });
                        }
                    });
                }
            });
        }
        if ui.button("Equipment list…").clicked() {
            self.show_equipment = true;
        }
        ui.separator();
    }

    pub(super) fn equipment_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let fields = &mut self.equipment_fields;
        if fields.project != self.session.dir() {
            *fields = EquipmentFields { project: self.session.dir().to_owned(), ..Default::default() };
        }
        if fields.edit.as_ref().is_some_and(|(id, ..)| !frame.requirements.iter().any(|r| r.key == *id)) {
            fields.edit = None;
        }
        let sections: Vec<_> = frame
            .structure
            .sections
            .iter()
            .filter_map(|row| row.id.parse().ok().map(|id| (SectionId(id), row.designation.as_str())))
            .collect();
        if fields.section.is_some_and(|selected| !sections.iter().any(|&(id, _)| id == selected)) {
            fields.section = None;
        }
        let machine = frame.layout.as_ref().is_some_and(|layout| layout.kind == "machine");
        let mut events = Vec::new();
        let mut motor_edit = None;
        let p = self.session.editor().project();
        let mut motors = std::collections::BTreeMap::<_, Vec<_>>::new();
        for (&device, &requirement) in &p.requirements.device_links {
            if p.is_motor_device(device) {
                motors.entry(requirement).or_default().push((
                    device,
                    p.device_selector(device),
                    p.devices[&device].motor_nameplate.as_ref().map(|n| n.summary()),
                ));
            }
        }
        let mut place = false;
        egui::Window::new("Equipment list").open(&mut self.show_equipment).default_width(730.0).show(ctx, |ui| {
            ui.label("Add equipment here or place new blocks on a machine layout. Both use the same list.");
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("new-equipment-kind").selected_text(kind_label(fields.kind)).show_ui(
                    ui,
                    |ui| {
                        for &kind in EQUIPMENT_KINDS {
                            ui.selectable_value(&mut fields.kind, kind, kind_label(kind));
                        }
                    },
                );
                let options = FieldDevice::ALL.iter().copied().filter(|f| f.preset().kind == fields.kind);
                if fields.field.is_some_and(|f| f.preset().kind != fields.kind) {
                    fields.field = None;
                }
                if options.clone().next().is_some() {
                    egui::ComboBox::from_id_salt("equipment-field-variant")
                        .selected_text(fields.field.map_or("Generic / no preset", |f| f.preset().label))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut fields.field, None, "Generic / no preset");
                            for field in options {
                                ui.selectable_value(&mut fields.field, Some(field), field.preset().label);
                            }
                        });
                }
                ui.add(
                    egui::TextEdit::singleline(&mut fields.description).hint_text("Description").desired_width(190.0),
                );
                ui.add(egui::DragValue::new(&mut fields.quantity).range(1..=u32::MAX).prefix("Qty "));
                let section_label = sections
                    .iter()
                    .find(|&&(id, _)| Some(id) == fields.section)
                    .map_or("Unassigned", |&(_, label)| label);
                egui::ComboBox::from_id_salt("new-equipment-section").selected_text(section_label).show_ui(ui, |ui| {
                    ui.selectable_value(&mut fields.section, None, "Unassigned (=EQUIPMENT)");
                    for &(id, label) in &sections {
                        ui.selectable_value(&mut fields.section, Some(id), label);
                    }
                });
                if ui.button("Add row").clicked() {
                    events.push(if let Some(field) = fields.field {
                        UiEvent::AddFieldEquipmentRow {
                            field,
                            description: fields.description.clone(),
                            quantity: fields.quantity,
                            section: fields.section,
                        }
                    } else {
                        UiEvent::AddEquipmentRow {
                            kind: fields.kind,
                            description: fields.description.clone(),
                            quantity: fields.quantity,
                            section: fields.section,
                        }
                    });
                }
            });
            ui.separator();
            if frame.requirements.is_empty() && frame.equipment_enclosures.is_empty() {
                ui.label("No equipment listed yet.");
            } else {
                egui::ScrollArea::both().max_height(340.0).show(ui, |ui| {
                    egui::Grid::new("equipment-grid").striped(true).spacing([14.0, 5.0]).show(ui, |ui| {
                        for heading in ["Type", "Description", "Qty", "Section", "On layout", "Devices", ""] {
                            ui.strong(heading);
                        }
                        ui.end_row();
                        for row in &frame.requirements {
                            ui.label(row.field_device.map_or_else(|| kind_label(row.kind), |f| f.preset().label));
                            ui.label(if row.description.is_empty() { "·" } else { &row.description });
                            ui.label(row.quantity.to_string());
                            ui.label(&row.section);
                            ui.label(format!("{}/{}", row.placed, row.quantity));
                            ui.vertical(|ui| {
                                ui.label(row.devices.join(", "));
                                if let Some(entries) = motors.get(&row.key) {
                                    for (device, tag, status) in entries {
                                        if ui
                                            .link(format!(
                                                "{tag}: {}",
                                                status.as_deref().unwrap_or("Set motor ratings…")
                                            ))
                                            .clicked()
                                        {
                                            motor_edit = Some(*device);
                                        }
                                    }
                                }
                            });
                            ui.push_id(row.key.0.as_u128(), |ui| {
                                ui.horizontal(|ui| {
                                    if ui.button("Edit").clicked() {
                                        fields.edit = Some((row.key, row.description.clone(), row.quantity));
                                    }
                                    if ui
                                        .add_enabled(machine && row.can_place, egui::Button::new("Place"))
                                        .on_disabled_hover_text(if machine {
                                            "Already placed, or choose an exact device under Not placed yet."
                                        } else {
                                            "Open a machine layout to place this row."
                                        })
                                        .clicked()
                                    {
                                        events.push(UiEvent::PlanEquipment {
                                            source: EquipmentSource::Existing { id: row.key },
                                        });
                                        place = true;
                                    }
                                });
                            });
                            ui.end_row();
                        }
                        for row in &frame.equipment_enclosures {
                            ui.label(if row.kind == LocationKind::JunctionBox {
                                "Passive junction box"
                            } else {
                                "Cabinet"
                            });
                            ui.label(if row.description.is_empty() { "·" } else { &row.description });
                            ui.label("1");
                            ui.label("·");
                            ui.label("1/1");
                            ui.label(&row.designation);
                            ui.label("");
                            ui.end_row();
                        }
                    });
                });
            }
            let mut done = false;
            if let Some((id, description, quantity)) = &mut fields.edit {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Edit row:");
                    ui.text_edit_singleline(description);
                    ui.add(egui::DragValue::new(quantity).range(1..=u32::MAX).prefix("Qty "));
                    if ui.button("Apply").clicked() {
                        events.push(UiEvent::EditEquipmentRow {
                            id: *id,
                            description: description.clone(),
                            quantity: *quantity,
                        });
                    }
                    if ui.button("Done").clicked() {
                        done = true;
                    }
                });
            }
            ui.separator();
            if done {
                fields.edit = None;
            }
            if ui.button("Advanced requirements…").clicked() {
                self.show_requirements = true;
            }
            ui.small(&frame.status);
        });
        if let Some(device) = motor_edit {
            self.open_motor_ratings(device);
        }
        if place {
            self.show_equipment = false;
        }
        for event in events {
            self.send(event);
        }
    }
}
