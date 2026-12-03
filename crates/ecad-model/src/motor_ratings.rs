//! Nameplate data entered by a person. A selected rating is an operating choice,
//! not a wiring command, product verification, or a recommendation about installation.
use crate::{DeviceId, ModelError, Project, Result, requirements::RequirementKind};
use serde::{Deserialize, Serialize};

pub const MAX_MOTOR_RATINGS: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotorConnection {
    #[default]
    Unspecified,
    Star,
    Delta,
}

impl MotorConnection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unspecified => "Unspecified",
            Self::Star => "Star (Y)",
            Self::Delta => "Delta (Δ)",
        }
    }

    fn short(self) -> &'static str {
        match self {
            Self::Unspecified => "",
            Self::Star => " Y",
            Self::Delta => " Δ",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotorRating {
    pub voltage_v: f64,
    pub current_a: f64,
    pub connection: MotorConnection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_factor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_hz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_rpm: Option<u32>,
}

impl MotorRating {
    pub fn summary(&self) -> String {
        let mut text = format!("{} V{} · {} A", self.voltage_v, self.connection.short(), self.current_a);
        if let Some(hz) = self.frequency_hz {
            text.push_str(&format!(" · {hz} Hz"));
        }
        if let Some(pf) = self.power_factor {
            text.push_str(&format!(" · cos φ {pf}"));
        }
        text
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotorNameplate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_kw: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ratings: Vec<MotorRating>,
    /// Index into this record's own list, edited and validated as one atomic record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operating: Option<usize>,
}

impl MotorNameplate {
    pub fn is_empty(&self) -> bool {
        self.power_kw.is_none() && self.ratings.is_empty() && self.operating.is_none()
    }

    pub fn operating_rating(&self) -> Option<&MotorRating> {
        self.operating.and_then(|n| self.ratings.get(n))
    }

    pub fn summary(&self) -> String {
        let power = self.power_kw.map(|kw| format!("{kw} kW"));
        match (power, self.operating_rating()) {
            (Some(power), Some(rating)) => format!("{power} · {}", rating.summary()),
            (None, Some(rating)) => rating.summary(),
            (Some(power), None) => format!("{power} · no operating rating selected"),
            (None, None) => "No operating rating selected".into(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        if self.power_kw.is_some_and(|v| !positive(v)) {
            return Err(ModelError::MotorRating("Power must be greater than zero in kW.".into()));
        }
        if self.ratings.len() > MAX_MOTOR_RATINGS {
            return Err(ModelError::MotorRating(format!("Use at most {MAX_MOTOR_RATINGS} nameplate ratings.")));
        }
        if self.operating.is_some_and(|n| n >= self.ratings.len()) {
            return Err(ModelError::MotorRating(
                "Select an existing nameplate rating or clear the operating choice.".into(),
            ));
        }
        for (i, row) in self.ratings.iter().enumerate() {
            if !positive(row.voltage_v) || !positive(row.current_a) {
                return Err(ModelError::MotorRating(format!(
                    "Rating {} needs positive voltage (V) and current (A).",
                    i + 1
                )));
            }
            if row.power_factor.is_some_and(|v| !positive(v) || v > 1.0) {
                return Err(ModelError::MotorRating(format!(
                    "Rating {}: cos φ must be greater than 0 and at most 1.",
                    i + 1
                )));
            }
            if row.frequency_hz.is_some_and(|v| !positive(v)) || row.speed_rpm == Some(0) {
                return Err(ModelError::MotorRating(format!(
                    "Rating {}: frequency and speed must be positive when entered.",
                    i + 1
                )));
            }
            if self.ratings[..i].contains(row) {
                return Err(ModelError::MotorRating(format!("Rating {} duplicates an earlier rating.", i + 1)));
            }
        }
        Ok(())
    }
}

impl Project {
    /// Use explicit type information, not a tag-prefix heuristic or a nearby symbol.
    pub fn is_motor_device(&self, id: DeviceId) -> bool {
        self.devices.get(&id).is_some_and(|dev| dev.motor_nameplate.is_some())
            || self
                .requirements
                .device_links
                .get(&id)
                .and_then(|req| self.requirements.items.get(req))
                .is_some_and(|r| r.kind == RequirementKind::Motor)
            || self.functions_of(id).any(|f| matches!(f.symbol.0.as_str(), "iec.motor_3" | "iec.motor_1"))
    }
}
