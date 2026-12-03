use super::{App, ERROR, UiEvent, egui};
use ecad_model::DeviceId;
use ecad_model::motor_ratings::{MAX_MOTOR_RATINGS, MotorConnection, MotorNameplate, MotorRating};
use std::path::PathBuf;

pub(super) struct Draft {
    project: PathBuf,
    device: DeviceId,
    revision: u64,
    title: String,
    power: String,
    rows: Vec<RatingDraft>,
    operating: Option<usize>,
    error: String,
}

#[derive(Default)]
struct RatingDraft {
    voltage: String,
    current: String,
    connection: MotorConnection,
    cos_phi: String,
    frequency: String,
    speed: String,
}

fn opt_display<T: ToString>(v: Option<T>) -> String {
    v.map(|value| value.to_string()).unwrap_or_default()
}

impl From<&MotorRating> for RatingDraft {
    fn from(row: &MotorRating) -> Self {
        Self {
            voltage: row.voltage_v.to_string(),
            current: row.current_a.to_string(),
            connection: row.connection,
            cos_phi: opt_display(row.power_factor),
            frequency: opt_display(row.frequency_hz),
            speed: opt_display(row.speed_rpm),
        }
    }
}

fn decimal(value: &str, field: &str) -> Result<Option<f64>, String> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(None);
    }
    v.replace(',', ".").parse::<f64>().map(Some).map_err(|_| format!("Enter a number for {field}."))
}

impl Draft {
    fn remove_row(&mut self, n: usize) {
        self.rows.remove(n);
        self.operating = self.operating.and_then(|selected| match selected.cmp(&n) {
            std::cmp::Ordering::Less => Some(selected),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(selected - 1),
        });
    }

    fn value(&self) -> Result<MotorNameplate, String> {
        let mut ratings = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            let tag = |field: &str| format!("rating {} {field}", i + 1);
            ratings.push(MotorRating {
                voltage_v: decimal(&row.voltage, &tag("voltage"))?
                    .ok_or_else(|| format!("Enter {} in volts.", tag("voltage")))?,
                current_a: decimal(&row.current, &tag("current"))?
                    .ok_or_else(|| format!("Enter {} in amps.", tag("current")))?,
                connection: row.connection,
                power_factor: decimal(&row.cos_phi, &tag("cos φ"))?,
                frequency_hz: decimal(&row.frequency, &tag("frequency"))?,
                speed_rpm: if row.speed.trim().is_empty() {
                    None
                } else {
                    Some(
                        row.speed
                            .trim()
                            .parse::<u32>()
                            .map_err(|_| format!("Enter {} as a whole number.", tag("speed")))?,
                    )
                },
            });
        }
        let result =
            MotorNameplate { power_kw: decimal(&self.power, "power (kW)")?, ratings, operating: self.operating };
        result.validate().map_err(|e| e.to_string())?;
        Ok(result)
    }
}

impl App {
    pub(super) fn open_motor_ratings(&mut self, device: DeviceId) {
        let p = self.session.editor().project();
        let Some(d) = p.devices.get(&device) else { return };
        if !p.is_motor_device(device) {
            return;
        }
        let existing = d.motor_nameplate.as_ref();
        self.motor_rating_edit = Some(Draft {
            project: self.session.dir().to_owned(),
            device,
            revision: self.session.editor().revision(),
            title: p.device_selector(device),
            power: opt_display(existing.and_then(|n| n.power_kw)),
            rows: existing.map_or_else(Vec::new, |n| n.ratings.iter().map(RatingDraft::from).collect()),
            operating: existing.and_then(|n| n.operating),
            error: String::new(),
        });
    }

    pub(super) fn motor_rating_editor(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.motor_rating_edit.take() else { return };
        if draft.project != self.session.dir() || !self.session.editor().project().is_motor_device(draft.device) {
            return;
        }
        let mut apply = false;
        let mut cancel = false;
        let mut remove = None;
        egui::Modal::new(egui::Id::unique("machine-motor-ratings")).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.heading(format!("Motor ratings · {}", draft.title));
            ui.label("Enter the nameplate ratings. Select one whole row to use for this project.");
            ui.horizontal(|ui| {
                ui.label("Nameplate power (kW)");
                ui.add(egui::TextEdit::singleline(&mut draft.power).desired_width(86.0).hint_text("Optional"));
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("motor-ratings-table").max_height(280.0).show(ui, |ui| {
                if draft.rows.is_empty() {
                    ui.label("No voltage and current ratings entered.");
                } else {
                    egui::Grid::new("motor-ratings-grid").striped(true).show(ui, |ui| {
                        for heading in ["Use", "Volts (V)", "Current (A)", "Connection", "cos φ", "Hz", "rpm", ""] {
                            ui.strong(heading);
                        }
                        ui.end_row();
                        for (i, row) in draft.rows.iter_mut().enumerate() {
                            ui.radio_value(&mut draft.operating, Some(i), "")
                                .on_hover_text("Select this whole rating to use in the project");
                            ui.add(egui::TextEdit::singleline(&mut row.voltage).desired_width(52.0));
                            ui.add(egui::TextEdit::singleline(&mut row.current).desired_width(52.0));
                            egui::ComboBox::from_id_salt(("motor-connection", i))
                                .selected_text(row.connection.label())
                                .show_ui(ui, |ui| {
                                    for choice in
                                        [MotorConnection::Unspecified, MotorConnection::Star, MotorConnection::Delta]
                                    {
                                        ui.selectable_value(&mut row.connection, choice, choice.label());
                                    }
                                });
                            ui.add(egui::TextEdit::singleline(&mut row.cos_phi).desired_width(48.0));
                            ui.add(egui::TextEdit::singleline(&mut row.frequency).desired_width(48.0));
                            ui.add(egui::TextEdit::singleline(&mut row.speed).desired_width(52.0));
                            if ui.small_button("Remove").clicked() {
                                remove = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(draft.rows.len() < MAX_MOTOR_RATINGS, egui::Button::new("Add nameplate rating"))
                    .clicked()
                {
                    draft.rows.push(RatingDraft::default());
                }
                ui.radio_value(&mut draft.operating, None, "No operating rating selected");
            });
            ui.small(
                "Voltage and current are required for each row. This does not rewire the motor or verify the rating.",
            );
            if !draft.error.is_empty() {
                ui.colored_label(ERROR, &draft.error);
            }
            ui.horizontal(|ui| {
                apply = ui.button("Apply").clicked();
                cancel = ui.button("Cancel").clicked() || ui.input(|input| input.key_pressed(egui::Key::Escape));
            });
        });
        if cancel {
            return;
        }
        if let Some(n) = remove {
            draft.remove_row(n);
        }
        if apply {
            match draft.value() {
                Ok(nameplate) => {
                    let before = self.session.editor().project().devices[&draft.device].motor_nameplate.as_ref();
                    if (nameplate.is_empty() && before.is_none()) || before == Some(&nameplate) {
                        return;
                    }
                    self.send(UiEvent::EditMotorNameplate {
                        device: draft.device,
                        revision: draft.revision,
                        nameplate,
                    });
                    let status = self.panels_frame();
                    if self.session.editor().revision() != draft.revision || status.structure_change.is_some() {
                        return;
                    }
                    draft.error = status.status;
                }
                Err(error) => draft.error = error,
            }
        }
        self.motor_rating_edit = Some(draft);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_row_never_switches_the_operating_choice_to_a_different_rating() {
        let row = |v: &str, a: &str, connection| RatingDraft {
            voltage: v.into(),
            current: a.into(),
            connection,
            cos_phi: "0,82".into(),
            ..Default::default()
        };
        let mut draft = Draft {
            project: PathBuf::new(),
            device: DeviceId::new(),
            revision: 1,
            title: "Test motor".into(),
            power: "2,2".into(),
            rows: vec![row("230", "8,2", MotorConnection::Delta), row("400", "4,7", MotorConnection::Star)],
            operating: Some(1),
            error: String::new(),
        };
        let stored = draft.value().unwrap();
        assert_eq!(stored.power_kw, Some(2.2));
        let chosen = stored.operating_rating().unwrap();
        assert_eq!((chosen.voltage_v, chosen.current_a, chosen.connection), (400.0, 4.7, MotorConnection::Star));
        draft.remove_row(0);
        assert_eq!(draft.value().unwrap().operating_rating(), Some(chosen));
        draft.remove_row(0);
        assert!(draft.value().unwrap().operating_rating().is_none());
    }
}
