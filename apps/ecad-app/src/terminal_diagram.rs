//! An electrical (not physical-scale) view of the selected enclosure's real terminals.
use super::{ACCENT, App, Frame, UiEvent, egui};
use ecad_editor::session::machine_wiring::{TerminalRow, WiringDevice};
use ecad_model::{PanelItemId, TerminalId, connectivity::GroupId};

const WIRE: egui::Color32 = egui::Color32::from_rgb(90, 184, 230);
const BRIDGE: egui::Color32 = egui::Color32::from_rgb(240, 182, 91);

#[derive(Default)]
pub(super) struct DiagramState {
    project: std::path::PathBuf,
    block: Option<PanelItemId>,
    selected: Option<TerminalId>,
    draft: Option<(TerminalId, String, String)>,
}

impl DiagramState {
    pub(super) fn open(&mut self, project: &std::path::Path, block: Option<PanelItemId>) {
        *self = Self { project: project.to_owned(), block, ..Default::default() };
    }
}

impl App {
    pub(super) fn terminal_diagram_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let state = &mut self.terminal_diagram;
        if state.block.is_none() {
            return;
        }
        let Some(panel) = frame
            .layout
            .as_ref()
            .and_then(|l| l.machine_wiring.as_ref())
            .filter(|p| p.enclosure && p.block == state.block && state.project == self.session.dir())
        else {
            *state = DiagramState::default();
            return;
        };
        let mut open = true;
        let mut action = None;
        let mut close_for_wire = false;
        egui::Window::new(format!("{} · Terminal diagram", panel.block_label))
            .id(egui::Id::unique("junction-terminal-diagram"))
            .default_width(735.0)
            .default_height(420.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Electrical view · not to scale");
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(WIRE, "Blue: connected wire");
                    ui.colored_label(BRIDGE, "Amber: internal bridge");
                    ui.small("Click a terminal side to inspect it.");
                });
                ui.separator();
                let mut strips = panel.devices.iter().filter(|d| d.strip).peekable();
                if strips.peek().is_none() {
                    ui.label("No terminal strips yet. Add one in the wiring panel.");
                    return;
                }
                egui::ScrollArea::both().id_salt("junction-terminal-shapes").max_height(340.0).show(ui, |ui| {
                    for strip in strips {
                        ui.push_id(strip.id.0, |ui| {
                            ui.heading(&strip.full_tag);
                            let groups = terminal_groups(strip, &panel.bridges);
                            for group in &groups {
                                if let Some(id) = paint_terminal(ui, group, state.selected) {
                                    state.selected = Some(id);
                                }
                            }
                            for (a, b) in between_groups(&groups, &panel.bridges) {
                                ui.colored_label(BRIDGE, format!("Jumper: {} ↔ {}", a.label, b.label));
                            }
                            ui.add_space(8.0);
                        });
                    }
                });
                if let Some(pin) =
                    state.selected.and_then(|id| panel.devices.iter().flat_map(|d| &d.terminals).find(|t| t.id == id))
                {
                    ui.separator();
                    ui.strong(&pin.label);
                    if pin.connections.is_empty() {
                        ui.small("No wire on this side.");
                    }
                    for c in &pin.connections {
                        ui.label(format!("{} → {}", c.label, c.peer));
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Wire from this side").clicked() {
                            action = Some(UiEvent::MachineWireFrom { id: pin.id });
                            close_for_wire = true;
                        }
                        if pin.renameable && ui.button("Rename terminal…").clicked() {
                            state.draft = Some((pin.id, pin.designation.clone(), pin.designation.clone()));
                        }
                    });
                    if let Some((id, original, draft)) = &mut state.draft
                        && *id == pin.id
                        && original == &pin.designation
                    {
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(draft);
                            if ui.button("Review rename").clicked() {
                                action = Some(UiEvent::MachineRenameTerminal { id: *id, designation: draft.clone() });
                            }
                        });
                    }
                }
            });
        if !open || close_for_wire {
            *state = DiagramState::default();
        }
        if let Some(ev) = action {
            self.send(ev);
        }
    }
}

struct Group<'a> {
    id: GroupId,
    pins: Vec<&'a TerminalRow>,
    bridges: Vec<(TerminalId, TerminalId)>,
}

/// Preserve stable group/point identity and the editor's ordering, regardless of labels.
fn terminal_groups<'a>(strip: &'a WiringDevice, bridges: &[(TerminalId, TerminalId)]) -> Vec<Group<'a>> {
    let mut groups = Vec::<Group<'a>>::new();
    let mut index = std::collections::BTreeMap::new();
    let mut owner = std::collections::BTreeMap::new();
    for terminal in &strip.terminals {
        let slot = *index.entry(terminal.group).or_insert_with(|| {
            groups.push(Group { id: terminal.group, pins: Vec::new(), bridges: Vec::new() });
            groups.len() - 1
        });
        groups[slot].pins.push(terminal);
        owner.insert(terminal.id, slot);
    }
    for &(a, b) in bridges {
        if let Some(&slot) = owner.get(&a)
            && owner.get(&b) == Some(&slot)
        {
            groups[slot].bridges.push((a, b));
        }
    }
    groups
}

fn between_groups<'a>(
    groups: &[Group<'a>],
    bridges: &[(TerminalId, TerminalId)],
) -> Vec<(&'a TerminalRow, &'a TerminalRow)> {
    let pins: std::collections::BTreeMap<_, _> =
        groups.iter().flat_map(|g| g.pins.iter().map(|&p| (p.id, p))).collect();
    bridges
        .iter()
        .filter_map(|(a, b)| {
            let (a, b) = (*pins.get(a)?, *pins.get(b)?);
            (a.group != b.group).then_some((a, b))
        })
        .collect()
}

fn paint_terminal(ui: &mut egui::Ui, group: &Group<'_>, selected: Option<TerminalId>) -> Option<TerminalId> {
    use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
    let width = ui.available_width().max(540.0);
    let half_count = group.pins.len().div_ceil(2).max(1);
    let height = 37.0 + half_count as f32 * 33.0;
    let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(row);
    let body = Rect::from_min_max(
        pos2(row.center().x - 70.0, row.top() + 4.0),
        pos2(row.center().x + 70.0, row.bottom() - 4.0),
    );
    painter.rect_filled(body, 5.0, Color32::from_rgb(40, 48, 58));
    painter.rect_stroke(body, 5.0, Stroke::new(1.0, Color32::from_rgb(112, 125, 141)), StrokeKind::Inside);
    let designation = group.pins.first().map_or("", |t| t.designation.as_str());
    let title: String = designation.chars().take(18).collect();
    painter.text(
        pos2(body.center().x, body.top() + 12.0),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(14.0),
        Color32::WHITE,
    );

    let positions: std::collections::BTreeMap<TerminalId, Pos2> = group
        .pins
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let x = if i % 2 == 0 { body.left() + 7.0 } else { body.right() - 7.0 };
            (t.id, pos2(x, body.top() + 38.0 + 33.0 * (i / 2) as f32))
        })
        .collect();
    for &(a, b) in &group.bridges {
        let (a, b) = (positions[&a], positions[&b]);
        let stroke = Stroke::new(2.0, BRIDGE);
        if a.x == b.x {
            let inward = (body.center().x - a.x).signum() * 14.0;
            painter.line_segment([a, a + vec2(inward, 0.0)], stroke);
            painter.line_segment([a + vec2(inward, 0.0), b + vec2(inward, 0.0)], stroke);
            painter.line_segment([b + vec2(inward, 0.0), b], stroke);
        } else {
            painter.line_segment([a, b], stroke);
        }
    }

    let mut hit = None;
    for (i, pin) in group.pins.iter().enumerate() {
        let at = positions[&pin.id];
        let left = i % 2 == 0;
        let open = pin.connections.is_empty();
        let outward = if left { -1.0 } else { 1.0 };
        let wire_end = at + vec2(outward * 37.0, 0.0);
        let align = if left { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
        let side_mark = if pin.side.is_empty() { "Pin".into() } else { format!("Side {}", pin.side) };
        painter.text(
            at + vec2(outward * -17.0, 13.0),
            Align2::CENTER_CENTER,
            side_mark,
            FontId::proportional(10.0),
            Color32::LIGHT_GRAY,
        );
        if !open {
            painter.line_segment([at, wire_end], Stroke::new(2.0, WIRE));
        }
        let text_at = wire_end + vec2(outward * 6.0, 0.0);
        let caption = match pin.connections.as_slice() {
            [] => "Unconnected".into(),
            [c] => format!("{} · {}", c.label, c.peer),
            rows => format!("{} wires · {}", rows.len(), rows[0].label),
        };
        let caption: String = caption.chars().take(if width < 635.0 { 23 } else { 36 }).collect();
        painter.text(
            text_at,
            align,
            &caption,
            FontId::proportional(12.0),
            if open { Color32::GRAY } else { Color32::WHITE },
        );
        let response = ui
            .interact(
                Rect::from_center_size(at, vec2(21.0, 21.0)),
                ui.scope_id().with((group.id.0, pin.id.0)),
                Sense::click(),
            )
            .on_hover_text(&pin.label);
        if selected == Some(pin.id) || response.hovered() {
            painter.circle_stroke(at, 9.0, Stroke::new(1.5, ACCENT));
        }
        painter.circle(
            at,
            4.6,
            if open { Color32::from_rgb(40, 48, 58) } else { WIRE },
            Stroke::new(1.3, if open { Color32::LIGHT_GRAY } else { WIRE }),
        );
        if response.clicked() {
            hit = Some(pin.id);
        }
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_model::DeviceId;
    #[test]
    fn only_real_bridges_connect_sides_and_cross_group_jumpers_are_separate() {
        let a = TerminalId(uuid::Uuid::from_u128(1));
        let b = TerminalId(uuid::Uuid::from_u128(2));
        let c = TerminalId(uuid::Uuid::from_u128(3));
        let make = |id, group, side: &str| TerminalRow {
            id,
            group: GroupId(uuid::Uuid::from_u128(group)),
            label: "Same printed label".into(),
            designation: "01".into(),
            side: side.into(),
            renameable: true,
            connections: Vec::new(),
        };
        let strip = WiringDevice {
            id: DeviceId::from_u128(7),
            tag: "-X1".into(),
            full_tag: "+JB1-X1".into(),
            strip: true,
            can_add: true,
            field_device: None,
            terminals: vec![make(a, 1, "1"), make(b, 1, "2"), make(c, 2, "1")],
        };
        let groups = terminal_groups(&strip, &[(b, c)]);
        assert_eq!(groups.len(), 2, "equal printed labels do not merge groups");
        assert!(groups[0].bridges.is_empty(), "two sides do not imply a bridge");
        assert_eq!(between_groups(&groups, &[(b, c)])[0].1.id, c);
        let groups = terminal_groups(&strip, &[(a, b)]);
        assert_eq!(groups[0].bridges, vec![(a, b)]);
    }
}
