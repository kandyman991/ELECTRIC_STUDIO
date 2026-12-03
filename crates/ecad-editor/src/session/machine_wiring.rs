use super::Session;
use crate::{Selected, Tool};
use ecad_model::connectivity::{Bridge, GroupId};
use ecad_model::requirements::field_devices::FieldDevice;
use ecad_model::structure::LocationKind;
use ecad_model::{
    CableCore, CableId, Command, ConnectionId, Device, DeviceId, Endpoint, PanelItemId, PanelItemKind, Project,
    TerminalEntry, TerminalId, Wire, WireSpec,
};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WiringPanel {
    pub block: Option<PanelItemId>,
    pub block_label: String,
    pub enclosure: bool,
    pub devices: Vec<WiringDevice>,
    pub from: Option<TerminalRow>,
    /// Only actual bridges, not an assumption that all points on a strip are joined.
    pub bridges: Vec<(TerminalId, TerminalId)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WiringDevice {
    pub id: DeviceId,
    pub tag: String,
    pub full_tag: String,
    pub strip: bool,
    pub can_add: bool,
    pub field_device: Option<FieldDevice>,
    pub terminals: Vec<TerminalRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TerminalRow {
    pub id: TerminalId,
    pub group: GroupId,
    pub label: String,
    pub designation: String,
    pub side: String,
    pub renameable: bool,
    pub connections: Vec<WiringConnection>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WiringConnection {
    pub id: ConnectionId,
    pub peer: String,
    pub label: String,
    pub number: String,
    pub cable: Option<CableId>,
    pub core: String,
    pub cross_section: String,
}

/// A short-lived projection for the context picker. Labels are display only;
/// wire commands always use the device's canonical terminal IDs.
#[derive(Clone, Debug)]
pub struct ContextWirePins {
    pub title: String,
    pub source: Option<ContextWirePin>,
    pub pins: Vec<ContextWirePin>,
}

#[derive(Clone, Debug)]
pub struct ContextWirePin {
    pub id: TerminalId,
    pub label: String,
}

fn enclosure(p: &Project, item: PanelItemId) -> Option<ecad_model::LocationId> {
    let PanelItemKind::Location { location } = p.panel_items.get(&item)?.kind else { return None };
    matches!(p.structure.locations.get(&location)?.kind, LocationKind::Cabinet | LocationKind::JunctionBox)
        .then_some(location)
}

fn strip(p: &Project, device: DeviceId) -> bool {
    p.functions_of(device).any(|f| p.role(f.id).is_ok_and(|r| r == ecad_model::Role::Terminal))
        || p.bridges.iter().any(|b| {
            p.terminals.get(&b.a).zip(p.terminals.get(&b.b)).is_some_and(|(a, b)| {
                a.device == device
                    && b.device == device
                    && a.group == b.group
                    && a.channel.is_none()
                    && b.channel.is_none()
                    && matches!((a.point.as_str(), b.point.as_str()), ("1", "2") | ("2", "1"))
            })
        })
}

fn label(p: &Project, t: &TerminalEntry) -> String {
    let name = format!("{}:{}", p.full_designation(t.device), t.designation);
    if t.point.is_empty() { name } else { format!("{name} (side {})", t.point) }
}

fn short_label(value: &str, optional: bool) -> Result<String, String> {
    let value = value.trim();
    if (!optional && value.is_empty()) || value.len() > 64 || value.chars().any(char::is_control) {
        return Err("Enter a single-line label of at most 64 bytes.".into());
    }
    Ok(value.into())
}

fn terminal_commands(p: &Project, device: DeviceId, text: &str, feedthrough: bool) -> Result<Vec<Command>, String> {
    let designation = if text.trim().is_empty() && feedthrough {
        p.allocate_terminal_number(device).map_err(|e| e.to_string())?
    } else {
        short_label(text, false)?
    };
    if p.terminals.values().any(|t| t.device == device && t.designation.eq_ignore_ascii_case(&designation)) {
        return Err(format!("Terminal {designation} already exists on this device."));
    }
    if feedthrough && let Some(cap) = p.numbering.capacities.get(&device) {
        let used: std::collections::BTreeSet<_> =
            p.terminals.values().filter(|t| t.device == device).map(|t| t.group).collect();
        if used.len() >= *cap as usize {
            return Err("This strip has no more terminal positions.".into());
        }
    }
    let raw = uuid::Uuid::new_v4();
    let first = TerminalId(raw);
    let entry = |id, point: &str| TerminalEntry {
        id,
        device,
        group: GroupId(raw),
        point: point.into(),
        designation: designation.clone(),
        channel: None,
        unreconciled: false,
    };
    let mut cmds = vec![Command::AddTerminal(entry(first, if feedthrough { "1" } else { "" }))];
    if feedthrough {
        let second = TerminalId(uuid::Uuid::new_v4());
        cmds.extend([Command::AddTerminal(entry(second, "2")), Command::AddBridge(Bridge::new(first, second))]);
    }
    Ok(cmds)
}

fn wire_area(value: &str) -> Result<String, String> {
    let value = short_label(value, true)?;
    if !ecad_model::project::valid_conductor_size(&value) {
        return Err("Enter a positive conductor size in mm², or leave it blank.".into());
    }
    Ok(value)
}

fn physical_core(
    p: &Project,
    except: Option<ConnectionId>,
    cable: Option<CableId>,
    core: &str,
) -> Result<Option<CableCore>, String> {
    let Some(cable) = cable else {
        return if core.trim().is_empty() { Ok(None) } else { Err("Select the cable for that core.".into()) };
    };
    let core = short_label(core, false)?;
    let c = p.cables.get(&cable).ok_or("That cable no longer exists.")?;
    let used = p
        .connections
        .values()
        .filter(|w| Some(w.id) != except)
        .filter_map(|w| w.spec.cable.as_ref())
        .chain(p.undrawn.values().filter(|w| Some(w.id) != except).filter_map(|w| w.spec.cable.as_ref()))
        .filter(|s| s.cable == cable)
        .count();
    if c.cores > 0 && (used >= c.cores as usize || core.parse::<u32>().is_ok_and(|i| i == 0 || i > c.cores)) {
        return Err(format!("{} has no such free core.", c.tag));
    }
    Ok(Some(CableCore { cable, core }))
}

fn wire_number(text: &str) -> Result<Option<String>, String> {
    let n = short_label(text, true)?;
    Ok((!n.is_empty()).then_some(n))
}

impl Session {
    fn wiring_block(&self) -> Option<PanelItemId> {
        if self.editor.machine_wiring()
            && let Some(Selected::PanelItem(id)) = self.editor.selection()
            && self.editor.project().planned_path_anchor(self.editor.page(), id).is_some()
        {
            Some(id)
        } else {
            None
        }
    }

    fn wiring_device(&self, device: DeviceId) -> bool {
        self.wiring_block().is_some_and(|block| {
            self.editor.project().machine_block_devices(self.editor.page(), block).contains(&device)
        })
    }

    pub fn machine_context_pins(&self, block: PanelItemId) -> Option<ContextWirePins> {
        let props = self.machine_block_properties(block)?;
        let p = self.editor.project();
        let devices = p.machine_block_devices(self.editor.page(), block);
        let pin = |t: &TerminalEntry| ContextWirePin { id: t.id, label: label(p, t) };
        let mut terminals: Vec<_> = p.terminals.values().filter(|t| devices.contains(&t.device)).collect();
        terminals.sort_by(|a, b| {
            let number = |name: &str| name.parse::<u64>().unwrap_or(u64::MAX);
            p.full_designation(a.device)
                .cmp(&p.full_designation(b.device))
                .then_with(|| number(&a.designation).cmp(&number(&b.designation)))
                .then(a.designation.cmp(&b.designation))
                .then(a.point.cmp(&b.point))
                .then(a.id.cmp(&b.id))
        });
        let source = self.machine_wire_from.and_then(|id| p.terminals.get(&id)).map(pin);
        Some(ContextWirePins { title: props.title, source, pins: terminals.into_iter().map(pin).collect() })
    }

    pub(super) fn machine_context_wire_from(&mut self, block: PanelItemId, pin: TerminalId) {
        if self.editor.selection() != Some(Selected::PanelItem(block))
            || !self.machine_context_pins(block).is_some_and(|p| p.pins.iter().any(|t| t.id == pin))
        {
            self.message = Some("The source pin is not on the selected block.".into());
            return;
        }
        if !self.editor.machine_wiring() {
            self.toggle_machine_wiring(true);
        }
        self.machine_start_wire(pin);
    }

    pub(super) fn machine_wiring_panel(&self) -> Option<WiringPanel> {
        if !self.editor.machine_wiring() {
            return None;
        }
        let p = self.editor.project();
        let block = self.wiring_block();
        let enclosing = block.and_then(|id| enclosure(p, id));
        let owns = block.map(|b| p.machine_block_devices(self.editor.page(), b)).unwrap_or_default();
        let belongs = |id| p.terminals.get(&id).is_some_and(|t| owns.contains(&t.device));
        let mut connections = std::collections::BTreeMap::<_, Vec<_>>::new();
        if !owns.is_empty() {
            for w in p.machine_conductors() {
                let display = w
                    .core
                    .as_ref()
                    .and_then(|c| p.cables.get(&c.cable).map(|k| format!("{}:{}", k.tag, c.core)))
                    .or_else(|| w.number.clone())
                    .unwrap_or_else(|| "Wire".into());
                for (here, peer) in [(w.from, w.to), (w.to, w.from)] {
                    if let Endpoint::Terminal(id) = here
                        && belongs(id)
                    {
                        let peer = if let Endpoint::Terminal(pid) = peer
                            && let Some(t) = p.terminals.get(&pid)
                        {
                            label(p, t)
                        } else {
                            let (tag, point) = p.describe_end_full(&peer);
                            if point.is_empty() { tag } else { format!("{tag}:{point}") }
                        };
                        connections.entry(id).or_default().push(WiringConnection {
                            id: w.id,
                            peer,
                            label: display.clone(),
                            number: w.number.clone().unwrap_or_default(),
                            cross_section: w.cross_section.clone(),
                            cable: w.core.as_ref().map(|c| c.cable),
                            core: w.core.as_ref().map(|c| c.core.clone()).unwrap_or_default(),
                        });
                    }
                }
            }
        }
        let row = |t: &TerminalEntry| TerminalRow {
            id: t.id,
            group: t.group,
            label: label(p, t),
            designation: t.designation.clone(),
            side: t.point.clone(),
            renameable: t.channel.is_none(),
            connections: connections.get(&t.id).cloned().unwrap_or_default(),
        };
        let bridges = p.bridges.iter().filter(|b| belongs(b.a) && belongs(b.b)).map(|b| (b.a, b.b)).collect();
        let mut devices: Vec<_> = owns
            .into_iter()
            .filter_map(|id| {
                let d = p.devices.get(&id)?;
                let is_strip = strip(p, id);
                let mut rows: Vec<_> = p.terminals.values().filter(|t| t.device == id).map(row).collect();
                rows.sort_by(|a, b| {
                    let key = |r: &TerminalRow| r.designation.parse::<u64>().unwrap_or(u64::MAX);
                    key(a).cmp(&key(b)).then(a.designation.cmp(&b.designation)).then(a.side.cmp(&b.side))
                });
                Some(WiringDevice {
                    id,
                    tag: d.tag.clone(),
                    full_tag: p.full_designation(id),
                    strip: is_strip,
                    field_device: FieldDevice::for_device(p, id),
                    can_add: is_strip
                        || (enclosing.is_none()
                            && d.selection.is_none()
                            && d.parts.is_empty()
                            && p.functions_of(id).next().is_none()),
                    terminals: rows,
                })
            })
            .collect();
        devices.sort_by(|a, b| a.full_tag.cmp(&b.full_tag));
        let from = self.machine_wire_from.and_then(|id| p.terminals.get(&id)).map(row);
        let block_label = block
            .and_then(|id| p.panel_items.get(&id))
            .map(|item| match item.kind {
                PanelItemKind::Device { device } => p.full_designation(device),
                PanelItemKind::Location { location } => p.location_designation(location),
                _ => String::new(),
            })
            .unwrap_or_default();
        Some(WiringPanel { block, block_label, enclosure: enclosing.is_some(), devices, from, bridges })
    }

    pub(super) fn toggle_machine_wiring(&mut self, enabled: bool) {
        if self.editor.machine_wiring() == enabled {
            return;
        }
        self.editor.set_machine_wiring(enabled);
        self.editor.set_tool(Tool::Select);
        self.inspected_path = None;
        self.machine_wire_from = None;
        self.message = Some(if enabled {
            "Select a block to work on its terminals and real wiring.".into()
        } else {
            "Planning view. Dashed paths do not alter wiring.".into()
        });
    }

    pub(super) fn machine_add_strip(&mut self, block: PanelItemId, tag: &str, first_terminal: &str) {
        let outcome = (|| {
            if self.wiring_block() != Some(block) {
                return Err("Select the cabinet or junction box first.".into());
            }
            let p = self.editor.project();
            let location = enclosure(p, block).ok_or("Select a cabinet or junction box.")?;
            let device = DeviceId::new();
            let tag = if tag.trim().is_empty() {
                p.new_device_tag("-X", self.editor.page(), None, Some(location))
            } else {
                short_label(tag, false)?
            };
            let mut cmds = vec![Command::AddDevice(Device {
                location: Some(location),
                ..Device::new(device, &tag, "Terminal strip")
            })];
            cmds.extend(terminal_commands(
                p,
                device,
                if first_terminal.trim().is_empty() { "1" } else { first_terminal },
                true,
            )?);
            Ok((format!("Add terminal strip {tag}"), cmds))
        })();
        match outcome {
            Ok((title, cmds)) => self.stage_edit(
                &title,
                cmds,
                vec!["The first feed-through has two internally joined sides.".into()],
                false,
            ),
            Err(error) => self.message = Some(error),
        }
    }

    pub(super) fn machine_add_terminal(&mut self, device: DeviceId, designation: &str) {
        let outcome = (|| {
            if !self.wiring_device(device) {
                return Err("Select the block containing this device.".into());
            }
            let p = self.editor.project();
            let d = p.devices.get(&device).ok_or("Device not found.")?;
            let feedthrough = strip(p, device);
            if !feedthrough
                && (self.wiring_block().and_then(|id| enclosure(p, id)).is_some()
                    || d.selection.is_some()
                    || !d.parts.is_empty()
                    || p.functions_of(device).next().is_some())
            {
                return Err("This device's pins are defined by its schematic or product.".into());
            }
            terminal_commands(p, device, designation, feedthrough)
        })();
        match outcome {
            Ok(cmds) => self.stage_edit("Add terminal", cmds, Vec::new(), false),
            Err(err) => self.message = Some(err),
        }
    }

    pub(super) fn machine_add_pins(&mut self, device: DeviceId, labels: &[String]) {
        let outcome = (|| {
            if !self.wiring_device(device) {
                return Err("Select the block containing this device.".into());
            }
            let p = self.editor.project();
            let d = p.devices.get(&device).ok_or("Device not found.")?;
            if self.wiring_block().and_then(|id| enclosure(p, id)).is_some()
                || strip(p, device)
                || d.selection.is_some()
                || !d.parts.is_empty()
                || p.functions_of(device).next().is_some()
            {
                return Err("Use the existing strip, schematic or product pin definitions.".into());
            }
            if labels.is_empty() || labels.len() > 64 {
                return Err("Enter between 1 and 64 pin labels.".into());
            }
            let mut used = std::collections::BTreeSet::new();
            let mut commands = Vec::new();
            for label in labels {
                let name = short_label(label, false)?;
                if !used.insert(name.to_ascii_lowercase()) {
                    return Err(format!("Pin {name} is listed more than once."));
                }
                commands.extend(terminal_commands(p, device, &name, false)?);
            }
            Ok(commands)
        })();
        match outcome {
            Ok(commands) => self.stage_edit("Add field pins", commands, Vec::new(), false),
            Err(error) => self.message = Some(error),
        }
    }

    pub(super) fn machine_rename_strip(&mut self, device: DeviceId, tag: &str) {
        let p = self.editor.project();
        if !self.wiring_device(device) || !strip(p, device) {
            return;
        }
        match short_label(tag, false) {
            Ok(tag) if p.devices.get(&device).is_some_and(|d| d.tag != tag) => self.stage_edit(
                "Rename terminal strip",
                vec![Command::RenameDevice { id: device, tag }],
                vec!["Stable terminal IDs and wire ends stay unchanged.".into()],
                true,
            ),
            Ok(_) => {}
            Err(err) => self.message = Some(err),
        }
    }

    pub(super) fn machine_rename_terminal(&mut self, id: TerminalId, new: &str) {
        let p = self.editor.project();
        if let Some(t) = p.terminals.get(&id)
            && self.wiring_device(t.device)
            && t.designation != new.trim()
        {
            self.stage_edit(
                "Rename terminal",
                vec![Command::RenameTerminalGroup { terminal: id, designation: new.into() }],
                vec![format!("{} → {}; wire endpoints stay unchanged.", label(p, t), new.trim())],
                true,
            );
        }
    }

    pub(super) fn machine_start_wire(&mut self, id: TerminalId) {
        let p = self.editor.project();
        if let Some(t) = p.terminals.get(&id)
            && self.wiring_device(t.device)
        {
            self.machine_wire_from = Some(id);
            self.message = Some(format!("From {}. Select the destination block and terminal.", label(p, t)));
        }
    }

    pub(super) fn machine_connect(
        &mut self,
        to: TerminalId,
        number: &str,
        cable: Option<CableId>,
        core: &str,
        cross_section: Option<&str>,
    ) {
        let outcome = (|| {
            let from = self.machine_wire_from.ok_or("Choose a source terminal first.")?;
            let p = self.editor.project();
            let a = p.terminals.get(&from).ok_or("The source terminal no longer exists.")?;
            let b = p.terminals.get(&to).ok_or("The destination terminal no longer exists.")?;
            let on_workspace = p.machine_terminals_by_block(self.editor.page());
            if !self.wiring_device(b.device) || !on_workspace.values().any(|pts| pts.contains(&from)) || from == to {
                return Err("Choose two distinct terminals on this machine workspace.".into());
            }
            let (f, t) = (Endpoint::Terminal(from), Endpoint::Terminal(to));
            if p.machine_conductors().any(|w| (w.from, w.to) == (f, t) || (w.from, w.to) == (t, f)) {
                return Err("A wire already connects these exact terminals.".into());
            }
            let cable = physical_core(p, None, cable, core)?;
            let fallback = cable.as_ref().map_or("", |core| p.cables[&core.cable].core_size.as_str());
            let area = cross_section.filter(|input| !input.trim().is_empty()).unwrap_or(fallback);
            Ok::<_, String>((
                Wire {
                    id: ConnectionId::new(),
                    from: f,
                    to: t,
                    wire_number: wire_number(number)?,
                    spec: WireSpec { cable, cross_section: wire_area(area)?, ..Default::default() },
                },
                format!("{} → {}", label(p, a), label(p, b)),
            ))
        })();
        match outcome {
            Ok((wire, note)) => {
                let id = wire.id;
                self.stage_edit("Connect wire", vec![Command::AddWire(wire)], vec![note], false);
                if self.editor.project().undrawn.contains_key(&id) {
                    self.machine_wire_from = None;
                }
            }
            Err(err) => self.message = Some(err),
        }
    }

    fn wiring_owns_wire(&self, id: ConnectionId) -> bool {
        let Some(block) = self.wiring_block() else { return false };
        let p = self.editor.project();
        let by_block = p.machine_terminals_by_block(self.editor.page());
        let Some(pts) = by_block.get(&block) else { return false };
        p.machine_conductors().any(|w| {
            w.id == id && [w.from, w.to].into_iter().any(|e| matches!(e,Endpoint::Terminal(t) if pts.contains(&t)))
        })
    }

    pub(super) fn machine_edit_wire(
        &mut self,
        id: ConnectionId,
        number: &str,
        cable: Option<CableId>,
        core: &str,
        cross_section: Option<&str>,
    ) {
        let result = (|| {
            if !self.wiring_owns_wire(id) {
                return Err("That wire is not connected to this block.".into());
            }
            let p = self.editor.project();
            let number = wire_number(number)?;
            let physical = physical_core(p, Some(id), cable, core)?;
            let original = p
                .connections
                .get(&id)
                .map(|w| &w.spec)
                .or_else(|| p.undrawn.get(&id).map(|w| &w.spec))
                .ok_or("Wire not found.")?;
            let mut cmds = if number.as_deref() != p.wire_number(id) {
                p.set_wire_number_commands(id, number)
            } else {
                Vec::new()
            };
            let cross_section = match cross_section {
                Some(value) if value != original.cross_section => wire_area(value)?,
                _ => original.cross_section.clone(),
            };
            if original.cable != physical || original.cross_section != cross_section {
                cmds.push(Command::SetWireSpec {
                    id,
                    spec: WireSpec { cable: physical, cross_section, ..original.clone() },
                });
            }
            Ok::<_, String>(cmds)
        })();
        match result {
            Ok(cmds) if !cmds.is_empty() => self.stage_edit(
                "Edit wire label, core and size",
                cmds,
                vec!["The wire keeps its endpoints and ID.".into()],
                true,
            ),
            Ok(_) => {}
            Err(err) => self.message = Some(err),
        }
    }

    pub(super) fn machine_remove_wire(&mut self, id: ConnectionId) {
        if !self.wiring_owns_wire(id) {
            return;
        }
        let p = self.editor.project();
        let op = if p.undrawn.contains_key(&id) { Command::RemoveWire(id) } else { Command::Disconnect(id) };
        match p.removal(vec![op]) {
            Ok(cmds) => self.stage_edit(
                "Disconnect wire",
                cmds,
                vec!["Removes the canonical wire from every view.".into()],
                true,
            ),
            Err(err) => self.message = Some(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Button, EquipmentSource, Session, UiEvent};
    use ecad_model::requirements::RequirementKind;
    use ecad_model::requirements::field_devices::FieldDevice;
    use ecad_model::structure::LocationKind;
    use ecad_model::{CableId, Endpoint, PanelItemKind, Point};

    fn click(s: &mut Session, p: Point) {
        let (x, y) = s.view().to_screen(p);
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
    }

    #[test]
    fn library_motor_can_be_rated_and_wired_without_creating_a_schematic_function() {
        use ecad_model::motor_ratings::{MotorConnection, MotorNameplate, MotorRating};
        let tmp = tempfile::tempdir().unwrap();
        ecad_project::save(&super::super::blank_project(tmp.path()), tmp.path()).unwrap();
        let mut s = Session::open(tmp.path()).unwrap();
        s.handle(UiEvent::Resize { width: 1200.0, height: 800.0 });
        s.handle(UiEvent::OpenMachineWorkspace);
        assert!(s.editor().machine_wiring());
        let page = s.editor().page();
        let left = Point::new(72.0, 100.0);
        let right = Point::new(185.0, 100.0);
        let symbol = ecad_model::SymbolId::new("iec.motor_3");
        s.handle(UiEvent::PlanEquipment { source: EquipmentSource::LibraryMotor { symbol: symbol.clone() } });
        click(&mut s, left);
        s.place_equipment(EquipmentSource::NewLocation { kind: LocationKind::Cabinet }, right);
        let p = s.editor().project();
        let motor = p.panel_items_on(page).iter().find(|i| p.layout_symbols.get(&i.id) == Some(&symbol)).unwrap().id;
        let cabinet = p.panel_items_on(page).iter().find(|i| i.id != motor).unwrap().id;
        let device = s.machine_motor_device(motor).unwrap();
        let expected = ["PE", "U", "V", "W"];
        let mut actual: Vec<_> =
            p.terminals.values().filter(|t| t.device == device).map(|t| t.designation.as_str()).collect();
        actual.sort_unstable();
        assert_eq!(actual, expected);
        assert_eq!(p.functions_of(device).count(), 0);
        assert!(p.bridges.is_empty());
        assert_eq!(s.requirement_rows()[0].placed, 1);
        let plate = MotorNameplate {
            power_kw: Some(2.2),
            ratings: vec![MotorRating {
                voltage_v: 400.0,
                current_a: 4.7,
                connection: MotorConnection::Star,
                power_factor: Some(0.82),
                frequency_hz: Some(50.0),
                speed_rpm: None,
            }],
            operating: Some(0),
        };
        s.handle(UiEvent::EditMotorNameplate { device, revision: s.editor().revision(), nameplate: plate.clone() });
        click(&mut s, right);
        s.handle(UiEvent::MachineAddStrip { block: cabinet, tag: String::new(), first_terminal: "1".into() });
        let strip = s.machine_wiring_panel().unwrap().devices[0].id;
        for n in 2..=4 {
            s.handle(UiEvent::MachineAddTerminal { device: strip, designation: n.to_string() });
        }
        let source = s.machine_context_pins(motor).unwrap().pins;
        let dest = s.machine_context_pins(cabinet).unwrap().pins;
        let points: Vec<_> = source.iter().zip(dest.iter().step_by(2)).map(|(a, b)| (a.id, b.id)).collect();
        for (i, &(a, b)) in points.iter().enumerate() {
            click(&mut s, left);
            s.handle(UiEvent::MachineContextWireFrom { block: motor, pin: a });
            click(&mut s, right);
            s.handle(UiEvent::MachineConnectWire {
                to: b,
                number: format!("DEMO-{}", i + 1),
                cable: None,
                core: String::new(),
                cross_section: None,
            });
        }
        let p = s.editor().project();
        assert_eq!(p.undrawn.len(), 4);
        for (a, b) in points {
            assert!(p.undrawn.values().any(|w| w.from == Endpoint::Terminal(a) && w.to == Endpoint::Terminal(b)));
        }
        let diagram = s.editor().base([30, 30, 30]).unwrap();
        let blue = diagram.iter().filter(|g| g.rgb == [67, 171, 209]).count();
        let pins = diagram.iter().filter(|g| g.rgb == [55, 176, 138]).count();
        assert!(blue >= 4 && pins >= 12);
        let expected = p.undrawn.clone();
        let net = p.netlist();
        s.handle(UiEvent::Save);
        let reopened = Session::open(tmp.path()).unwrap();
        let p = reopened.editor().project();
        assert_eq!(p.devices[&device].motor_nameplate, Some(plate));
        assert_eq!(p.undrawn, expected);
        assert_eq!(p.netlist(), net);
    }

    #[test]
    fn context_wiring_selects_canonical_pins_and_preserves_a_failed_draft() {
        let temp = tempfile::tempdir().unwrap();
        ecad_project::save(&super::super::blank_project(temp.path()), temp.path()).unwrap();
        let mut s = Session::open(temp.path()).unwrap();
        s.handle(UiEvent::Resize { width: 1200.0, height: 800.0 });
        s.handle(UiEvent::OpenMachineWorkspace);
        let page = s.editor().page();
        let (a, b) = (Point::new(72.0, 100.0), Point::new(185.0, 100.0));
        s.place_equipment(EquipmentSource::NewField { field: FieldDevice::Photoelectric }, a);
        s.place_equipment(EquipmentSource::NewLocation { kind: LocationKind::JunctionBox }, b);
        let p = s.editor().project();
        let (source, sensor) = p
            .panel_items_on(page)
            .iter()
            .find_map(|i| match i.kind {
                PanelItemKind::Device { device } => Some((i.id, device)),
                _ => None,
            })
            .unwrap();
        let target = p.panel_items_on(page).iter().find(|i| i.id != source).unwrap().id;
        assert!(s.machine_context_pins(source).unwrap().pins.is_empty());
        s.handle(UiEvent::MachineWiring { enabled: true });
        click(&mut s, a);
        s.handle(UiEvent::MachineAddPins { device: sensor, labels: vec!["OUT".into(), "RETURN".into()] });
        click(&mut s, b);
        s.handle(UiEvent::MachineAddStrip { block: target, tag: String::new(), first_terminal: "1".into() });
        let strip = s.machine_wiring_panel().unwrap().devices[0].id;
        s.handle(UiEvent::MachineAddTerminal { device: strip, designation: "2".into() });
        s.handle(UiEvent::AddCable {
            tag: "-W-CTX".into(),
            kind: "Fixture cable".into(),
            cores: 2,
            shielded: false,
            core_size: Some("0.5".into()),
        });
        let cable = s.editor().project().cables.values().next().unwrap().id;
        s.handle(UiEvent::MachineWiring { enabled: false });
        assert!(!s.editor().machine_wiring());
        let target_pins = s.machine_context_pins(target).unwrap();
        assert_eq!(target_pins.pins.len(), 4);
        assert!(target_pins.pins[0].label.ends_with(":1 (side 1)"));
        assert!(target_pins.pins[1].label.ends_with(":1 (side 2)"));
        let src_pins = s.machine_context_pins(source).unwrap();
        let out = src_pins.pins.iter().find(|p| p.label.ends_with(":OUT")).unwrap().id;
        let ret = src_pins.pins.iter().find(|p| p.label.ends_with(":RETURN")).unwrap().id;
        let first = target_pins.pins[0].id;
        let second = target_pins.pins[2].id;
        let right_click = |s: &mut Session, pt: Point| {
            let (x, y) = s.view().to_screen(pt);
            s.handle(UiEvent::SelectMachineContext { x, y });
        };
        let before = s.editor().project().content_hash().unwrap();
        right_click(&mut s, a);
        s.handle(UiEvent::MachineContextWireFrom { block: source, pin: first });
        assert!(!s.editor().machine_wiring(), "a pin on a different block must not arm a wire");
        s.handle(UiEvent::MachineContextWireFrom { block: source, pin: out });
        assert!(s.editor().machine_wiring());
        assert_eq!(s.editor().project().content_hash().unwrap(), before);
        right_click(&mut s, b);
        assert_eq!(s.machine_context_pins(target).unwrap().source.unwrap().id, out);
        s.handle(UiEvent::MachineWiring { enabled: true });
        assert_eq!(
            s.machine_context_pins(target).unwrap().source.unwrap().id,
            out,
            "opening details cannot cancel an armed connection"
        );
        let add = |s: &mut Session, to, core: &str| {
            s.handle(UiEvent::MachineConnectWire {
                to,
                number: String::new(),
                cable: Some(cable),
                core: core.into(),
                cross_section: None,
            })
        };
        add(&mut s, first, "1");
        assert!(s.machine_context_pins(target).unwrap().source.is_none());
        right_click(&mut s, a);
        s.handle(UiEvent::MachineContextWireFrom { block: source, pin: ret });
        right_click(&mut s, b);
        add(&mut s, second, "1");
        assert_eq!(s.editor().project().undrawn.len(), 1);
        assert_eq!(s.machine_context_pins(target).unwrap().source.unwrap().id, ret);
        add(&mut s, second, "2");
        assert!(s.machine_context_pins(target).unwrap().source.is_none());
        let expected = s.editor().project().undrawn.clone();
        let net = s.editor().project().netlist();
        assert_eq!(expected.len(), 2);
        for (f, t, core) in [(out, first, "1"), (ret, second, "2")] {
            assert!(expected.values().any(|wire| wire.from == Endpoint::Terminal(f)
                && wire.to == Endpoint::Terminal(t)
                && wire.spec.cable.as_ref().is_some_and(|c| c.cable == cable && c.core == core)
                && wire.spec.cross_section == "0.5"));
        }
        s.handle(UiEvent::Save);
        let reopened = Session::open(temp.path()).unwrap();
        assert_eq!(reopened.editor().project().undrawn, expected);
        assert_eq!(reopened.editor().project().netlist(), net);
    }

    #[test]
    fn weighing_fixture_keeps_six_conductors_distinct_and_safety_pins_unlinked() {
        use FieldDevice::{GuardLock, LoadCell, WeighingTransmitter};
        let temp = tempfile::tempdir().unwrap();
        ecad_project::save(&super::super::blank_project(temp.path()), temp.path()).unwrap();
        let mut s = Session::open(temp.path()).unwrap();
        s.handle(UiEvent::OpenMachineWorkspace);
        let page = s.editor().page();
        for (field, x, y) in [(LoadCell, 60.0, 95.0), (WeighingTransmitter, 280.0, 95.0), (GuardLock, 85.0, 153.0)] {
            s.place_equipment(EquipmentSource::NewField { field }, Point::new(x, y));
            if field == GuardLock {
                assert!(s.structure_change.is_some(), "guard-lock placement requires review");
                s.handle(UiEvent::ConfirmStructureChange);
            }
        }
        s.place_equipment(EquipmentSource::NewLocation { kind: LocationKind::JunctionBox }, Point::new(165.0, 95.0));
        let p = s.editor().project();
        let block = |field| {
            p.panel_items_on(page)
                .iter()
                .find_map(|i| match i.kind {
                    PanelItemKind::Device { device } if FieldDevice::for_device(p, device) == Some(field) => {
                        Some((i.id, device))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let (load, tx, guard) = (block(LoadCell), block(WeighingTransmitter), block(GuardLock));
        let box_id =
            p.panel_items_on(page).iter().find(|i| matches!(i.kind, PanelItemKind::Location { .. })).unwrap().id;
        assert!(p.terminals.is_empty());
        s.handle(UiEvent::MachineWiring { enabled: true });
        let labels = LoadCell.alternate_pin_variants()[0].1;
        for ((item, device), names) in
            [(load, labels), (tx, WeighingTransmitter.alternate_pin_variants()[0].1), (guard, GuardLock.preset().pins)]
        {
            s.handle(UiEvent::FocusMachineBlock { item });
            s.handle(UiEvent::MachineAddPins { device, labels: names.iter().map(|n| (*n).into()).collect() });
            if device == guard.1 && s.structure_change.is_some() {
                s.handle(UiEvent::ConfirmStructureChange);
            }
        }
        assert!(s.editor().project().bridges.is_empty());
        s.handle(UiEvent::FocusMachineBlock { item: box_id });
        s.handle(UiEvent::MachineAddStrip { block: box_id, tag: String::new(), first_terminal: "1".into() });
        let strip = s.machine_wiring_panel().unwrap().devices[0].id;
        for n in 2..=6 {
            s.handle(UiEvent::MachineAddTerminal { device: strip, designation: n.to_string() });
        }
        for tag in ["-W-FIXTURE-A", "-W-FIXTURE-B"] {
            s.handle(UiEvent::AddCable {
                tag: tag.into(),
                kind: "Fixture cable".into(),
                cores: 6,
                shielded: true,
                core_size: None,
            });
        }
        let p = s.editor().project();
        let ids = p.machine_terminals_by_block(page);
        let terminal = |item, label: &str, side: &str| {
            *ids[&item]
                .iter()
                .find(|id| {
                    let t = &p.terminals[id];
                    t.designation == label && t.point == side
                })
                .unwrap()
        };
        let cable = |tag| p.cables.values().find(|c| c.tag == tag).unwrap().id;
        let (a, b) = (cable("-W-FIXTURE-A"), cable("-W-FIXTURE-B"));
        let plan: Vec<_> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let n = (i + 1).to_string();
                (
                    terminal(load.0, label, ""),
                    terminal(box_id, &n, "1"),
                    terminal(box_id, &n, "2"),
                    terminal(tx.0, label, ""),
                    n,
                )
            })
            .collect();
        let guard_pins = ids[&guard.0].clone();
        for (start, left, right, end, core) in &plan {
            for (from_block, from, to_block, to, cable) in
                [(load.0, *start, box_id, *left, a), (box_id, *right, tx.0, *end, b)]
            {
                s.handle(UiEvent::FocusMachineBlock { item: from_block });
                s.handle(UiEvent::MachineWireFrom { id: from });
                s.handle(UiEvent::FocusMachineBlock { item: to_block });
                s.handle(UiEvent::MachineConnectWire {
                    to,
                    number: String::new(),
                    cable: Some(cable),
                    core: core.clone(),
                    cross_section: None,
                });
            }
        }
        let project = s.editor().project();
        assert_eq!(project.undrawn.len(), 12);
        assert_eq!(project.bridges.len(), 6, "only the six feed-throughs create bridges");
        let net = project.netlist();
        for (from, left, right, to, _) in plan {
            let endpoints = [from, left, right, to].map(Endpoint::Terminal);
            let actual = net.nets.iter().find(|n| n.endpoints.contains(&endpoints[0])).unwrap();
            assert_eq!(actual.endpoints.len(), 4);
            assert!(endpoints.iter().all(|e| actual.endpoints.contains(e)));
        }
        s.handle(UiEvent::FocusMachineBlock { item: guard.0 });
        assert_eq!(guard_pins.len(), 4);
        let guard_panel = s.machine_wiring_panel().unwrap();
        assert!(guard_panel.bridges.is_empty());
        assert!(guard_panel.devices[0].terminals.iter().all(|t| t.connections.is_empty()));
        s.handle(UiEvent::Save);
        let reopened = Session::open(temp.path()).unwrap();
        assert_eq!(reopened.editor().project().netlist(), net);
    }

    #[test]
    fn field_pilot_wires_a_motor_direct_and_two_sensors_through_a_junction_box() {
        use FieldDevice::{InductionMotor, InductiveProximity, Photoelectric};
        let temp = tempfile::tempdir().unwrap();
        ecad_project::save(&super::super::blank_project(temp.path()), temp.path()).unwrap();
        let mut s = Session::open(temp.path()).unwrap();
        s.handle(UiEvent::Resize { width: 1200.0, height: 800.0 });
        s.handle(UiEvent::OpenMachineWorkspace);
        let page = s.editor().page();
        s.handle(UiEvent::AddFieldEquipmentRow {
            field: InductiveProximity,
            description: "Infeed sensor".into(),
            quantity: 1,
            section: None,
        });
        let saved_row = s.requirement_rows()[0].key;
        let place = |s: &mut Session, source, x: f64, y: f64| {
            s.handle(UiEvent::PlanEquipment { source });
            click(s, Point::new(x, y));
        };
        place(&mut s, EquipmentSource::NewField { field: InductionMotor }, 85.0, 157.0);
        place(&mut s, EquipmentSource::Existing { id: saved_row }, 75.0, 75.0);
        place(&mut s, EquipmentSource::NewField { field: Photoelectric }, 135.0, 45.0);
        place(&mut s, EquipmentSource::NewLocation { kind: LocationKind::JunctionBox }, 225.0, 87.0);
        place(&mut s, EquipmentSource::NewLocation { kind: LocationKind::Cabinet }, 300.0, 147.0);
        let rows = s.requirement_rows();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.placed == 1 && r.field_device.is_some()));
        assert!(rows.iter().any(|r| r.key == saved_row && r.description == "Infeed sensor"));
        assert_eq!(s.equipment_enclosures().len(), 2);

        let p = s.editor().project();
        let field_block = |wanted| {
            p.panel_items_on(page)
                .iter()
                .find_map(|item| match item.kind {
                    PanelItemKind::Device { device } if FieldDevice::for_device(p, device) == Some(wanted) => {
                        Some((item.id, device))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let enclosure_block = |wanted| {
            p.panel_items_on(page)
                .iter()
                .find_map(|item| match item.kind {
                    PanelItemKind::Location { location } if p.structure.locations[&location].kind == wanted => {
                        Some(item.id)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let motor = field_block(InductionMotor);
        let sensor_a = field_block(InductiveProximity);
        let sensor_b = field_block(Photoelectric);
        let jb = enclosure_block(LocationKind::JunctionBox);
        let cabinet = enclosure_block(LocationKind::Cabinet);
        assert!(p.terminals.is_empty() && p.bridges.is_empty() && p.undrawn.is_empty());

        s.handle(UiEvent::MachineWiring { enabled: true });
        s.handle(UiEvent::FocusMachineBlock { item: motor.0 });
        s.handle(UiEvent::MachineAddPins { device: motor.1, labels: vec!["U".into(), "u".into()] });
        assert!(s.editor().project().terminals.is_empty(), "a duplicate must reject the entire batch");
        for (block, field) in [(motor, InductionMotor), (sensor_a, InductiveProximity), (sensor_b, Photoelectric)] {
            s.handle(UiEvent::FocusMachineBlock { item: block.0 });
            let row = &s.machine_wiring_panel().unwrap().devices[0];
            assert_eq!(row.field_device, Some(field));
            let labels = field
                .preset()
                .pins
                .iter()
                .map(|&name| if field == Photoelectric && name == "OUT" { "SIGNAL".into() } else { name.into() })
                .collect();
            s.handle(UiEvent::MachineAddPins { device: block.1, labels });
        }
        assert_eq!(s.editor().project().terminals.len(), 10);
        assert!(s.editor().project().bridges.is_empty(), "functional labels never join pins");
        for (block, total) in [(jb, 6), (cabinet, 10)] {
            s.handle(UiEvent::FocusMachineBlock { item: block });
            s.handle(UiEvent::MachineAddStrip { block, tag: String::new(), first_terminal: "1".into() });
            let strip = s.machine_wiring_panel().unwrap().devices[0].id;
            for n in 2..=total {
                s.handle(UiEvent::MachineAddTerminal { device: strip, designation: n.to_string() });
            }
        }
        for (tag, kind, cores, shielded) in [
            ("-WM", "test motor cable", 4, false),
            ("-WSA", "test sensor cable", 3, true),
            ("-WSB", "test sensor cable", 3, false),
            ("-WJ", "test trunk cable", 6, true),
        ] {
            s.handle(UiEvent::AddCable {
                tag: tag.into(),
                kind: kind.into(),
                cores,
                shielded,
                core_size: Some(if tag == "-WM" { "1.5" } else { "" }.into()),
            });
        }
        let p = s.editor().project();
        let ports = p.machine_terminals_by_block(page);
        let pin = |block, name: &str, side: &str| {
            *ports[&block]
                .iter()
                .find(|id| {
                    let t = &p.terminals[id];
                    t.designation == name && t.point == side
                })
                .unwrap()
        };
        let cable = |tag| p.cables.values().find(|c| c.tag == tag).unwrap().id;
        let (wm, wa, wb, wj) = (cable("-WM"), cable("-WSA"), cable("-WSB"), cable("-WJ"));
        let mut runs = Vec::new();
        let mut expected = Vec::new();
        for (i, label) in ["U", "V", "W", "PE"].into_iter().enumerate() {
            let n = (i + 1).to_string();
            let from = pin(motor.0, label, "");
            let to = pin(cabinet, &n, "1");
            runs.push((motor.0, from, cabinet, to, wm, n, "1.5"));
            expected.push((from, to));
        }
        for (sensor, cable, offset, out) in [(sensor_a, wa, 0, "OUT"), (sensor_b, wb, 3, "SIGNAL")] {
            for (i, label) in ["SUPPLY", "COMMON", out].into_iter().enumerate() {
                let j = (offset + i + 1).to_string();
                let c = (offset + i + 5).to_string();
                let src = pin(sensor.0, label, "");
                let dst = pin(cabinet, &c, "1");
                runs.push((sensor.0, src, jb, pin(jb, &j, "1"), cable, (i + 1).to_string(), "0.5"));
                runs.push((jb, pin(jb, &j, "2"), cabinet, dst, wj, j, "0.75"));
                expected.push((src, dst));
            }
        }
        for (a, from, b, to, cable, core, area) in runs {
            s.handle(UiEvent::FocusMachineBlock { item: a });
            s.handle(UiEvent::MachineWireFrom { id: from });
            s.handle(UiEvent::FocusMachineBlock { item: b });
            s.handle(UiEvent::MachineConnectWire {
                to,
                number: String::new(),
                cable: Some(cable),
                core,
                cross_section: Some(if cable == wm { "" } else { area }.into()),
            });
        }
        let p = s.editor().project();
        assert_eq!(p.undrawn.len(), 16);
        assert_eq!(p.undrawn.values().filter(|w| w.spec.cross_section == "1.5").count(), 4);
        assert!(p.cables[&wj].shielded);
        assert_eq!(p.cables[&wm].core_size, "1.5");
        let net = p.netlist();
        for &(src, dst) in &expected {
            let n = net.nets.iter().find(|n| n.endpoints.contains(&Endpoint::Terminal(src))).unwrap();
            assert!(n.endpoints.contains(&Endpoint::Terminal(dst)));
            assert_eq!(
                n.endpoints
                    .iter()
                    .filter(|e| expected.iter().any(|(_, other)| **e == Endpoint::Terminal(*other)))
                    .count(),
                1
            );
        }
        s.handle(UiEvent::FocusMachineBlock { item: jb });
        let panel = s.machine_wiring_panel().unwrap();
        assert_eq!(panel.bridges.len(), 6);
        assert!(panel.devices[0].terminals.iter().all(|t| t.connections.len() == 1));
        s.handle(UiEvent::Save);
        let reopened = Session::open(temp.path()).unwrap();
        assert_eq!(reopened.editor().project().netlist(), net);
        assert_eq!(reopened.requirement_rows(), s.requirement_rows());
        assert_eq!(reopened.editor().project().cables[&wm].core_size, "1.5");
        assert_eq!(ecad_project::format_of(temp.path()).unwrap(), ecad_project::FORMAT_CABLE_CORE_SIZE);
        assert!(temp.path().join(".ecad/backup-before-format-13/project.json").is_file());
        assert_eq!(reopened.editor().project().undrawn, s.editor().project().undrawn);
    }

    #[test]
    fn side_details_are_live_and_a_label_change_keeps_two_separate_nets() {
        let temp = tempfile::tempdir().unwrap();
        let mut s = Session::open(temp.path()).unwrap();
        let original = s.editor().project().netlist();
        s.handle(UiEvent::OpenMachineWorkspace);
        let page = s.editor().page();
        for (src, x) in [
            (EquipmentSource::New { kind: RequirementKind::Sensor }, 80.0),
            (EquipmentSource::NewLocation { kind: LocationKind::JunctionBox }, 175.0),
            (EquipmentSource::NewLocation { kind: LocationKind::Cabinet }, 275.0),
        ] {
            s.handle(UiEvent::PlanEquipment { source: src });
            click(&mut s, Point::new(x, 100.0));
        }
        let p = s.editor().project();
        let location = |want| {
            p.panel_items_on(page)
                .iter()
                .find(|i| matches!(i.kind,PanelItemKind::Location {location} if p.location_designation(location)==want))
                .unwrap()
                .id
        };
        let (jb, cab) = (location("+JB1"), location("+CAB1"));
        let (sensor, dev) = p
            .panel_items_on(page)
            .into_iter()
            .find_map(|i| match i.kind {
                PanelItemKind::Device { device } => Some((i.id, device)),
                _ => None,
            })
            .unwrap();
        assert_eq!(p.netlist(), original);
        s.handle(UiEvent::MachineWiring { enabled: true });
        s.handle(UiEvent::FocusMachineBlock { item: sensor });
        for name in ["OUT", "COM"] {
            s.handle(UiEvent::MachineAddTerminal { device: dev, designation: name.into() });
        }
        for item in [jb, cab] {
            s.handle(UiEvent::FocusMachineBlock { item });
            s.handle(UiEvent::MachineAddStrip { block: item, tag: String::new(), first_terminal: "1".into() });
            let strip = s.machine_wiring_panel().unwrap().devices.remove(0);
            assert!(strip.strip);
            assert_eq!(strip.terminals.len(), 2);
            s.handle(UiEvent::MachineAddTerminal { device: strip.id, designation: "2".into() });
        }
        for tag in ["-WCA", "-WCB"] {
            s.handle(UiEvent::AddCable {
                tag: tag.into(),
                kind: "test".into(),
                cores: 2,
                shielded: false,
                core_size: None,
            });
        }
        let p = s.editor().project();
        let of = p.machine_terminals_by_block(page);
        let port = |block, label, side| {
            *of[&block]
                .iter()
                .find(|id| {
                    let t = &p.terminals[id];
                    t.designation == label && t.point == side
                })
                .unwrap()
        };
        let sensor_out = port(sensor, "OUT", "");
        let sensor_com = port(sensor, "COM", "");
        let j11 = port(jb, "1", "1");
        let j12 = port(jb, "1", "2");
        let j21 = port(jb, "2", "1");
        let j22 = port(jb, "2", "2");
        let cab1 = port(cab, "1", "1");
        let cab2 = port(cab, "2", "1");
        let cable = |tag| p.cables.values().find(|c| c.tag == tag).unwrap().id;
        let (a, b) = (cable("-WCA"), cable("-WCB"));
        let wire = |s: &mut Session, from, src, to, dst, cable: CableId, core: &str| {
            s.handle(UiEvent::FocusMachineBlock { item: from });
            s.handle(UiEvent::MachineWireFrom { id: src });
            s.handle(UiEvent::FocusMachineBlock { item: to });
            s.handle(UiEvent::MachineConnectWire {
                to: dst,
                number: String::new(),
                cable: Some(cable),
                core: core.into(),
                cross_section: Some("0.75".into()),
            });
        };
        wire(&mut s, sensor, sensor_out, jb, j11, a, "1");
        wire(&mut s, sensor, sensor_com, jb, j21, a, "1");
        assert_eq!(s.editor().project().undrawn.len(), 1, "a cable core cannot be used twice");
        wire(&mut s, sensor, sensor_com, jb, j21, a, "2");
        wire(&mut s, jb, j12, cab, cab1, b, "1");
        wire(&mut s, jb, j22, cab, cab2, b, "2");
        let p = s.editor().project();
        assert_eq!(p.undrawn.len(), 4);
        let wires = p.undrawn.clone();
        let net = p.netlist();
        let main = net.nets.iter().find(|n| n.endpoints.contains(&Endpoint::Terminal(sensor_out))).unwrap();
        assert!(main.endpoints.contains(&Endpoint::Terminal(cab1)));
        assert!(!main.endpoints.contains(&Endpoint::Terminal(cab2)));
        s.handle(UiEvent::FocusMachineBlock { item: jb });
        s.handle(UiEvent::MachineRenameTerminal { id: j11, designation: "IN-1".into() });
        s.handle(UiEvent::ConfirmStructureChange);
        let panel = s.machine_wiring_panel().unwrap();
        assert_eq!(panel.bridges.len(), 2);
        let strip = &panel.devices[0];
        let first = strip.terminals.iter().find(|x| x.id == j11).unwrap();
        let second = strip.terminals.iter().find(|x| x.id == j12).unwrap();
        assert_eq!((&first.designation, &second.designation), (&"IN-1".to_string(), &"IN-1".to_string()));
        assert!(first.connections[0].peer.contains("OUT"));
        assert!(second.connections[0].peer.contains("+CAB1"));
        assert_eq!(s.editor().project().undrawn, wires);
        s.handle(UiEvent::Save);
        let reopened = Session::open(temp.path()).unwrap();
        assert_eq!(reopened.editor().project().undrawn, wires);
        assert_eq!(reopened.editor().project().netlist(), net);
    }
}
