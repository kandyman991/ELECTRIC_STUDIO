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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContextWireAction {
    Start,
    Connect { source: TerminalId },
}

pub(super) struct ContextWireDraft {
    project: std::path::PathBuf,
    page: ecad_model::PageId,
    block: PanelItemId,
    revision: u64,
    action: ContextWireAction,
    search: String,
    pin: Option<TerminalId>,
    wire: WireFields,
    error: String,
}

impl App {
    pub(super) fn context_wire_menu(&mut self, ui: &mut egui::Ui, block: PanelItemId) {
        let Some(p) = self.session.machine_context_pins(block) else { return };
        let start = ui
            .add_enabled(!p.pins.is_empty(), egui::Button::new("Connect from here…"))
            .on_disabled_hover_text("Use View pins and wires to define pins or add a terminal strip first.")
            .clicked();
        let mut action = start.then_some(ContextWireAction::Start);
        if let Some(source) = p.source {
            let can_target = p.pins.iter().any(|pin| pin.id != source.id);
            ui.small(format!("From {}", source.label));
            if ui
                .add_enabled(can_target, egui::Button::new("Connect to here…"))
                .on_disabled_hover_text("This block needs a different pin or terminal.")
                .clicked()
            {
                action = Some(ContextWireAction::Connect { source: source.id });
            }
            if ui.button("Cancel connection").clicked() {
                self.send(UiEvent::MachineCancelWire);
                ui.close();
                return;
            }
        }
        if let Some(action) = action {
            self.context_wire = Some(ContextWireDraft {
                project: self.session.dir().to_owned(),
                page: self.session.editor().page(),
                block,
                revision: self.session.editor().revision(),
                action,
                search: String::new(),
                pin: None,
                wire: WireFields::default(),
                error: String::new(),
            });
            ui.close();
        }
    }

    pub(super) fn context_wire_window(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.context_wire.take() else { return };
        if draft.project != self.session.dir()
            || draft.page != self.session.editor().page()
            || self.session.editor().selection() != Some(ecad_editor::Selected::PanelItem(draft.block))
        {
            return;
        }
        let Some(p) = self.session.machine_context_pins(draft.block) else { return };
        let from = p.source.as_ref().map(|t| t.id);
        let excluded = match draft.action {
            ContextWireAction::Start => None,
            ContextWireAction::Connect { source } => Some(source),
        };
        let stale = draft.revision != self.session.editor().revision() || excluded.is_some_and(|id| from != Some(id));
        if draft.pin.is_some_and(|id| Some(id) == excluded || !p.pins.iter().any(|pin| pin.id == id)) {
            draft.pin = None;
        }
        let mut apply = false;
        let mut cancel = false;
        let frame = self.panels_frame();
        egui::Modal::new(egui::Id::unique("machine-context-wire")).show(ctx, |ui| {
            ui.set_width(410.0);
            let start = draft.action == ContextWireAction::Start;
            ui.heading(if start { "Choose source pin" } else { "Connect wire" });
            if !start && let Some(source) = &p.source {
                ui.label(format!("From {}", source.label));
            }
            ui.strong(&p.title);
            if stale {
                ui.colored_label(super::ERROR, "The connection changed. Close this and reopen the right-click menu.");
            } else {
                if p.pins.len() > 5 {
                    ui.add(egui::TextEdit::singleline(&mut draft.search).hint_text("Find a pin or terminal"));
                }
                let term = draft.search.trim().to_lowercase();
                egui::ScrollArea::vertical().id_salt("machine-context-wire-pins").max_height(210.0).show(ui, |ui| {
                    let mut visible = 0;
                    for pin in &p.pins {
                        if Some(pin.id) != excluded && pin.label.to_lowercase().contains(&term) {
                            visible += 1;
                            ui.radio_value(&mut draft.pin, Some(pin.id), &pin.label);
                        }
                    }
                    if visible == 0 {
                        ui.small("No matching pins or terminals.");
                    }
                });
                if !start {
                    if let Some(pin) = draft.pin.and_then(|id| p.pins.iter().find(|t| t.id == id)) {
                        ui.small(format!("To {}", pin.label));
                    }
                    ui.separator();
                    draft.wire.controls(ui, &frame);
                }
                if !draft.error.is_empty() {
                    ui.colored_label(super::ERROR, &draft.error);
                }
            }
            ui.horizontal(|ui| {
                apply = ui
                    .add_enabled(
                        !stale && draft.pin.is_some(),
                        egui::Button::new(if start { "Start wire" } else { "Connect wire" }),
                    )
                    .clicked();
                cancel = ui.button("Back").clicked() || ui.input(|input| input.key_pressed(egui::Key::Escape));
            });
        });
        if cancel {
            return;
        }
        if apply && let Some(pin) = draft.pin {
            match draft.action {
                ContextWireAction::Start => {
                    self.send(UiEvent::MachineContextWireFrom { block: draft.block, pin });
                    if self
                        .session
                        .machine_context_pins(draft.block)
                        .and_then(|p| p.source)
                        .is_some_and(|src| src.id == pin)
                    {
                        return;
                    }
                }
                ContextWireAction::Connect { .. } => {
                    self.send(UiEvent::MachineConnectWire {
                        to: pin,
                        number: draft.wire.number.clone(),
                        cable: draft.wire.cable,
                        core: draft.wire.core.clone(),
                        cross_section: Some(draft.wire.cross_section.clone()),
                    });
                    if self.session.editor().revision() != draft.revision
                        || self.panels_frame().structure_change.is_some()
                    {
                        return;
                    }
                }
            }
            draft.error = self.panels_frame().status;
        }
        self.context_wire = Some(draft);
    }
}
