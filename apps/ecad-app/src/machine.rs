use super::{App, ERROR, Frame, UiEvent, egui};
use ecad_model::{PlannedCableSpec, PlannedPathId, Point, SymbolId};

#[derive(Default)]
pub(super) struct Fields {
    project: std::path::PathBuf,
    key: Option<(PlannedPathId, PlannedCableSpec)>,
    cable_type: String,
    cores: String,
    area: String,
    shielded: Option<bool>,
    error: String,
    symbol_search: String,
}

impl App {
    pub(super) fn workspace_header(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        ui.horizontal(|ui| {
            if ui.button("Back to sheets").clicked() {
                self.send(UiEvent::MachineWorkspace { enabled: false });
            }
            if ui.button("Fit").clicked() {
                self.send(UiEvent::Fit);
            }
        });
        let wiring = frame.layout.as_ref().is_some_and(|layout| layout.machine_wiring.is_some());
        if ui.selectable_label(wiring, "Terminals & wiring").clicked() {
            self.send(UiEvent::MachineWiring { enabled: !wiring });
        }
        if ui.button("Export visible area PDF…").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_title("Export visible machine area")
                .set_file_name("machine-area.pdf")
                .add_filter("PDF", &["pdf"])
                .save_file()
        {
            self.send(UiEvent::ExportMachineArea { path });
        }
        if let Some(page) = frame.pages.iter().find(|p| p.id == frame.page) {
            ui.small(&page.description);
        }
        ui.small("Pan with the middle button. Zoom with the wheel. The workspace grows as you place blocks.");
        ui.separator();
    }

    /// The right panel follows the selected path or block; it edits planning only.
    pub(super) fn machine_inspector(&mut self, ui: &mut egui::Ui, frame: &Frame) -> bool {
        let Some(layout) = &frame.layout else { return false };
        if layout.kind != "machine" {
            return false;
        }
        if layout.machine_wiring.is_some() {
            self.machine_wiring_inspector(ui, frame);
            return true;
        }
        let fields = &mut self.machine_fields;
        if fields.project != self.session.dir() {
            *fields = Fields { project: self.session.dir().to_owned(), ..Default::default() };
        }
        let mut events = Vec::new();
        let path = layout.inspected_path.and_then(|id| layout.planned_paths.iter().find(|row| row.id == id));
        if let Some(path) = path {
            ui.heading("Planned cable");
            ui.strong(format!("{} → {}", path.from, path.to));
            ui.small("Planning only. Does not create wires or assign terminals.");
            if fields.key.as_ref().is_none_or(|(id, spec)| *id != path.id || spec != &path.spec) {
                fields.key = Some((path.id, path.spec.clone()));
                fields.cable_type.clone_from(&path.spec.cable_type);
                fields.cores = path.spec.cores.map(|v| v.to_string()).unwrap_or_default();
                fields.area = path.spec.area_mm2.map(|v| v.to_string()).unwrap_or_default();
                fields.shielded = path.spec.shielded;
                fields.error.clear();
            }
            ui.label("Cable type");
            ui.add(egui::TextEdit::singleline(&mut fields.cable_type).hint_text("Optional designation"));
            ui.label("Core count");
            ui.add(egui::TextEdit::singleline(&mut fields.cores).hint_text("Unknown"));
            ui.label("Conductor area (mm²)");
            ui.add(egui::TextEdit::singleline(&mut fields.area).hint_text("Unknown"));
            egui::ComboBox::from_id_salt("path-shield")
                .selected_text(match fields.shielded {
                    Some(true) => "Shielded",
                    Some(false) => "Unshielded",
                    None => "Shield unknown",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut fields.shielded, None, "Shield unknown");
                    ui.selectable_value(&mut fields.shielded, Some(true), "Shielded");
                    ui.selectable_value(&mut fields.shielded, Some(false), "Unshielded");
                });
            if ui.button("Apply cable details").clicked() {
                match fields.spec() {
                    Ok(spec) => {
                        fields.error.clear();
                        events.push(UiEvent::EditPlannedCableSpec { id: path.id, spec });
                    }
                    Err(error) => fields.error = error.into(),
                }
            }
            if !fields.error.is_empty() {
                ui.colored_label(ERROR, &fields.error);
            }
        }
        if let Some(map) = &layout.machine_canvas {
            if path.is_none() {
                ui.heading("Machine overview");
                if let Some(id) = map.selected_block
                    && let Some(row) = map.blocks.iter().find(|row| row.id == id)
                {
                    ui.strong(&row.tag);
                    ui.label(&row.description);
                    ui.small("Drag to move. Paths follow the block.");
                    if ui.button("View pins and wires").clicked() {
                        events.push(UiEvent::MachineWiring { enabled: true });
                    }
                    let current = map.selected_symbol.as_ref().map(|s| s.0.as_str());
                    let label = current
                        .and_then(|id| frame.palette.iter().find(|p| p.id == id))
                        .map_or("Automatic", |item| item.description.as_str());
                    egui::ComboBox::from_id_salt("machine-symbol-library").selected_text(label).width(165.0).show_ui(
                        ui,
                        |ui| {
                            ui.text_edit_singleline(&mut fields.symbol_search);
                            if ui.selectable_label(current.is_none(), "Automatic").clicked() {
                                events.push(UiEvent::SetMachineBlockSymbol { item: id, symbol: None });
                            }
                            let query = fields.symbol_search.trim().to_lowercase();
                            for item in frame.palette.iter().filter(|item| {
                                item.description.to_lowercase().contains(&query)
                                    || item.id.to_lowercase().contains(&query)
                            }) {
                                if ui.selectable_label(current == Some(item.id.as_str()), &item.description).clicked() {
                                    events.push(UiEvent::SetMachineBlockSymbol {
                                        item: id,
                                        symbol: Some(SymbolId::new(&item.id)),
                                    });
                                    ui.close();
                                }
                            }
                        },
                    );
                }
            }
            ui.separator();
            ui.strong("Minimap");
            if let Some(at) = minimap(
                ui,
                map.min,
                map.max,
                frame,
                map.blocks.iter().filter(|r| !r.hidden).map(|r| (r.min, r.max)).chain(map.groups.iter().copied()),
            ) {
                events.push(UiEvent::CenterMachineWorkspace { at });
            }
            ui.small("Click the minimap to pan.");
            ui.separator();
            ui.strong("Zones");
            let mut zones = std::collections::BTreeMap::<_, Vec<_>>::new();
            for row in &map.blocks {
                zones.entry((&row.zone, row.section)).or_default().push(row);
            }
            egui::ScrollArea::vertical().id_salt("machine-zones").max_height(190.0).show(ui, |ui| {
                for ((name, section), rows) in zones {
                    ui.collapsing(format!("{name} ({})", rows.len()), |ui| {
                        if let Some(section) = section {
                            let label =
                                if rows.iter().all(|r| r.hidden) { "Expand on canvas" } else { "Collapse on canvas" };
                            if ui.small_button(label).clicked() {
                                events.push(UiEvent::ToggleMachineZone { section });
                            }
                        }
                        for row in rows {
                            if ui.link(format!("{} {}", row.tag, row.description)).clicked() {
                                events.push(UiEvent::FocusMachineBlock { item: row.id });
                            }
                        }
                    });
                }
            });
        }
        for event in events {
            self.send(event);
        }
        path.is_some() || layout.machine_canvas.is_some()
    }
}

impl Fields {
    fn spec(&self) -> Result<PlannedCableSpec, &'static str> {
        let cable_type = self.cable_type.trim().to_owned();
        if cable_type.len() > 160 || cable_type.chars().any(char::is_control) {
            return Err("Use a single-line cable type of at most 160 bytes.");
        }
        let cores = if self.cores.trim().is_empty() {
            None
        } else {
            Some(
                self.cores
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or("Core count must be a positive whole number.")?,
            )
        };
        let area_mm2 = if self.area.trim().is_empty() {
            None
        } else {
            Some(
                self.area
                    .trim()
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .ok_or("Conductor area must be a positive number.")?,
            )
        };
        Ok(PlannedCableSpec { cable_type, cores, area_mm2, shielded: self.shielded })
    }
}

fn minimap(
    ui: &mut egui::Ui,
    min: Point,
    max: Point,
    frame: &Frame,
    blocks: impl Iterator<Item = (Point, Point)>,
) -> Option<Point> {
    let (response, painter) =
        ui.allocate_painter(egui::vec2(ui.available_width().max(80.0), 96.0), egui::Sense::click());
    let rect = response.rect.shrink(5.0);
    let scale = (rect.width() as f64 / (max.x - min.x).max(1.0)).min(rect.height() as f64 / (max.y - min.y).max(1.0));
    if scale <= 0.0 || !scale.is_finite() {
        return None;
    }
    let cx = min.x / 2.0 + max.x / 2.0;
    let cy = min.y / 2.0 + max.y / 2.0;
    let center = rect.center();
    let map = |p: Point| egui::pos2(center.x + ((p.x - cx) * scale) as f32, center.y - ((p.y - cy) * scale) as f32);
    painter.rect_filled(response.rect, 4.0, egui::Color32::from_rgb(25, 30, 39));
    let painter = painter.with_clip_rect(response.rect);
    for (lo, hi) in blocks {
        let b = egui::Rect::from_two_pos(map(lo), map(hi)).expand(1.0);
        painter.rect_filled(b, 1.0, egui::Color32::LIGHT_GRAY);
    }
    let lo = frame.view.to_page(0.0, frame.view.height);
    let hi = frame.view.to_page(frame.view.width, 0.0);
    let window = egui::Rect::from_two_pos(map(lo), map(hi)).intersect(response.rect.shrink(2.0));
    painter.rect_stroke(window, 2.0, egui::Stroke::new(1.0, super::ACCENT), egui::StrokeKind::Inside);
    response
        .clicked()
        .then(|| response.interact_pointer_pos())
        .flatten()
        .map(|p| Point::new(cx + f64::from(p.x - center.x) / scale, cy - f64::from(p.y - center.y) / scale))
}
