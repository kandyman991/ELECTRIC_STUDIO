use super::{App, Frame, UiEvent, egui};
use ecad_model::{CableId, ConnectionId, DeviceId, PanelItemId, TerminalId};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Fields {
    project: std::path::PathBuf,
    block: Option<PanelItemId>,
    strip_tag: String,
    strip_first: String,
    pin_draft: Option<(DeviceId, String)>,
    new_terminal: BTreeMap<DeviceId, String>,
    terminal_edit: Option<(TerminalId, String)>,
    strip_edit: Option<(DeviceId, String)>,
    target: Option<TerminalId>,
    wire: WireFields,
    edit_wire: Option<(ConnectionId, WireFields)>,
}

#[derive(Default)]
struct WireFields {
    number: String,
    cable: Option<CableId>,
    core: String,
    cross_section: String,
}

impl WireFields {
    fn controls(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        ui.add(egui::TextEdit::singleline(&mut self.number).hint_text("Wire label (optional)"));
        let selected = frame.cables.iter().find(|c| Some(c.id) == self.cable);
        if self.cable.is_some() && selected.is_none() {
            self.cable = None;
            self.core.clear();
        }
        egui::ComboBox::from_id_salt("actual-cable")
            .selected_text(selected.map_or("Individual wire", |c| c.tag.as_str()))
            .show_ui(ui, |ui| {
                if ui.selectable_value(&mut self.cable, None, "Individual wire").clicked() {
                    self.core.clear();
                }
                for c in &frame.cables {
                    if ui.selectable_value(&mut self.cable, Some(c.id), &c.tag).clicked() {
                        self.core.clear();
                    }
                }
            });
        if let Some(cable) = frame.cables.iter().find(|c| Some(c.id) == self.cable) {
            let count = if cable.cores == 0 { "core count unknown".into() } else { format!("{} cores", cable.cores) };
            let shield = if cable.shielded { "shielded" } else { "unshielded" };
            ui.small(format!(
                "{} · {count} · {shield}",
                if cable.kind.is_empty() { "Type unspecified" } else { &cable.kind }
            ));
            ui.add(egui::TextEdit::singleline(&mut self.core).hint_text("Core number or label"));
            if !cable.core_size.is_empty() {
                ui.small(format!("Cable default: {} mm² for new connections.", cable.core_size));
            }
        }
        ui.add(egui::TextEdit::singleline(&mut self.cross_section).hint_text("Conductor size (mm², optional)"));
    }
}

impl App {
    pub(super) fn machine_wiring_inspector(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        let Some(panel) = frame.layout.as_ref().and_then(|l| l.machine_wiring.as_ref()) else { return };
        let fields = &mut self.wiring_fields;
        if fields.project != self.session.dir() {
            *fields = Fields { project: self.session.dir().to_owned(), ..Default::default() };
        }
        if fields.block != panel.block {
            fields.block = panel.block;
            fields.strip_tag.clear();
            fields.strip_first.clear();
            fields.new_terminal.clear();
            fields.pin_draft = None;
            fields.terminal_edit = None;
            fields.strip_edit = None;
            fields.target = None;
            fields.edit_wire = None;
        }
        if panel.from.is_none() {
            fields.target = None;
        }
        let mut events = Vec::new();
        ui.heading("Terminals & wiring");
        ui.small("Solid lines are real wires. Dashed paths are planning guides.");
        if let Some(from) = &panel.from {
            ui.label(format!("From {}", from.label));
            ui.small("Select a destination block, then a terminal below.");
            if ui.button("Cancel wire").clicked() {
                events.push(UiEvent::MachineCancelWire);
            }
        }
        ui.separator();
        let mut show_diagram = false;
        let open_cables = ui.small_button("Manage real cables…").clicked();
        egui::ScrollArea::vertical().id_salt("wiring-inspector").show(ui, |ui| {
            let Some(block) = panel.block else {
                ui.label("Select a device, cabinet or junction box.");
                return;
            };
            ui.strong(&panel.block_label);
            if panel.enclosure {
                show_diagram = ui.button("Terminal diagram…").clicked();
                ui.collapsing("Add terminal strip", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut fields.strip_tag).hint_text("Strip tag (auto if blank)"));
                    ui.add(
                        egui::TextEdit::singleline(&mut fields.strip_first).hint_text("First terminal (1 if blank)"),
                    );
                    if ui.button("Add strip with feed-through").clicked() {
                        events.push(UiEvent::MachineAddStrip {
                            block,
                            tag: fields.strip_tag.clone(),
                            first_terminal: fields.strip_first.clone(),
                        });
                    }
                    ui.small("Its two sides are internally joined. Other terminals stay separate.");
                });
            }
            if panel.devices.is_empty() {
                ui.small("No terminal equipment in this enclosure yet.");
            }
            for device in &panel.devices {
                ui.push_id(device.id.0, |ui| {
                    ui.separator();
                    ui.strong(&device.full_tag);
                    if device.strip && ui.small_button("Rename strip").clicked() {
                        fields.strip_edit = Some((device.id, device.tag.clone()));
                    }
                    if let Some((id, tag)) = &mut fields.strip_edit
                        && *id == device.id
                    {
                        ui.text_edit_singleline(tag);
                        if ui.small_button("Review strip rename").clicked() {
                            events.push(UiEvent::MachineRenameStrip { device: *id, tag: tag.clone() });
                        }
                    }
                    if let Some(field) = device.field_device {
                        let preset = field.preset();
                        ui.label(preset.label);
                        if preset.kind == ecad_model::requirements::RequirementKind::SafetyEquipment {
                            ui.small("Planning only. Pin labels do not validate a safety circuit.");
                        }
                        if device.can_add && !preset.pins.is_empty() && device.terminals.is_empty() {
                            if ui.small_button(format!("Start with {}…", preset.pin_variant)).clicked() {
                                fields.pin_draft = Some((device.id, preset.pins.join(", ")));
                            }
                            if !field.alternate_pin_variants().is_empty() {
                                ui.collapsing("Other pin variants", |ui| {
                                    for &(label, pins) in field.alternate_pin_variants() {
                                        if ui.small_button(label).clicked() {
                                            fields.pin_draft = Some((device.id, pins.join(", ")));
                                        }
                                    }
                                });
                            }
                        }
                        if let Some((id, draft)) = &mut fields.pin_draft
                            && *id == device.id && device.can_add && device.terminals.is_empty()
                        {
                            ui.small("Edit these functional labels to match your device. No manufacturer pinout or internal links are assumed.");
                            ui.text_edit_multiline(draft);
                            if ui.button("Add these pins").clicked() {
                                let labels = draft.split([',', '\n']).map(|s| s.trim().to_owned()).collect();
                                events.push(UiEvent::MachineAddPins { device: device.id, labels });
                            }
                        }
                    }
                    if device.can_add {
                        let name = fields.new_terminal.entry(device.id).or_default();
                        ui.add(egui::TextEdit::singleline(name).hint_text(if device.strip {
                            "Terminal label (auto if blank)"
                        } else {
                            "Pin label, e.g. OUT"
                        }));
                        if ui.button(if device.strip { "Add feed-through" } else { "Add pin" }).clicked() {
                            events.push(UiEvent::MachineAddTerminal { device: device.id, designation: name.clone() });
                        }
                    }
                    if device.terminals.is_empty() && !device.can_add {
                        ui.small("No terminal defined on this device.");
                    }
                    for t in &device.terminals {
                        ui.push_id(t.id.0, |ui| {
                            let side = if t.side.is_empty() { String::new() } else { format!(" · side {}", t.side) };
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(format!("{}{}", t.designation, side));
                                if t.renameable && ui.small_button("Label…").clicked() {
                                    fields.terminal_edit = Some((t.id, t.designation.clone()));
                                }
                            });
                            if let Some((id, name)) = &mut fields.terminal_edit
                                && *id == t.id
                            {
                                ui.text_edit_singleline(name);
                                if ui.small_button("Review label change").clicked() {
                                    events.push(UiEvent::MachineRenameTerminal { id: *id, designation: name.clone() });
                                }
                            }
                            if t.connections.is_empty() {
                                ui.small("No wire on this side.");
                            }
                            for c in &t.connections {
                                ui.push_id(c.id.0, |ui| {
                                    ui.label(format!("{} → {}", c.label, c.peer));
                                    if !c.cross_section.is_empty() {
                                        ui.small(format!("{} mm²", c.cross_section));
                                    }
                                    if ui.small_button("Edit wire…").clicked() {
                                        fields.edit_wire = Some((
                                            c.id,
                                            WireFields {
                                                number: c.number.clone(),
                                                cable: c.cable,
                                                core: c.core.clone(),
                                                cross_section: c.cross_section.clone(),
                                            },
                                        ));
                                    }
                                    if let Some((id, details)) = &mut fields.edit_wire
                                        && *id == c.id
                                    {
                                        details.controls(ui, frame);
                                        if ui.button("Review wire details").clicked() {
                                            events.push(UiEvent::MachineEditWire {
                                                id: *id,
                                                number: details.number.clone(),
                                                cable: details.cable,
                                                core: details.core.clone(),
                                                cross_section: Some(details.cross_section.clone()),
                                            });
                                        }
                                    }
                                    if ui.small_button("Review disconnect").clicked() {
                                        events.push(UiEvent::MachineRemoveWire { id: c.id });
                                    }
                                });
                            }
                            match panel.from.as_ref().map(|f| f.id) {
                                None => {
                                    if ui.small_button("Wire from here").clicked() {
                                        events.push(UiEvent::MachineWireFrom { id: t.id });
                                    }
                                }
                                Some(id) if id != t.id => {
                                    if ui.selectable_label(fields.target == Some(t.id), "Wire to here").clicked() {
                                        fields.target = Some(t.id);
                                    }
                                }
                                _ => {
                                    ui.small("Wire source");
                                }
                            }
                            if fields.target == Some(t.id) && panel.from.as_ref().is_some_and(|f| f.id != t.id) {
                                fields.wire.controls(ui, frame);
                                if ui.button("Connect wire").clicked() {
                                    events.push(UiEvent::MachineConnectWire {
                                        to: t.id,
                                        number: fields.wire.number.clone(),
                                        cable: fields.wire.cable,
                                        core: fields.wire.core.clone(),
                                        cross_section: Some(fields.wire.cross_section.clone()),
                                    });
                                }
                            }
                            ui.add_space(5.0);
                        });
                    }
                });
            }
        });
        if show_diagram {
            self.terminal_diagram.open(self.session.dir(), panel.block);
        }
        if open_cables {
            self.show_cables = true;
        }
        for event in events {
            self.send(event);
        }
    }
}
