//! Maker-independent equipment requirements (M11, D12/D14/D39).
//!
//! A requirement describes engineering intent, not the selected product or the installed
//! device. This first model slice is deliberately independent of project persistence,
//! selection, commands and UI. Those paths must share the same validation before admission.

use crate::product::{Provenance, Verification};
use crate::{LocationId, SectionId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequirementId(pub Uuid);

impl RequirementId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub const fn from_u128(value: u128) -> Self {
        Self(Uuid::from_u128(value))
    }
}

impl Default for RequirementId {
    fn default() -> Self {
        Self::new()
    }
}

/// The kinds approved in D12. Specific parameter contracts are defined separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RequirementKind {
    Motor,
    Sensor,
    Valve,
    Actuator,
    OperatorDevice,
    PowerSupply,
    Plc,
    RemoteIo,
    Drive,
    ProtectionDevice,
    SafetyEquipment,
    Generic,
}

/// A typed parameter, with units on physical quantities rather than on free text.
/// Counts (such as PLC channels) are non-negative integers, not rounded quantities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ParameterValue {
    Quantity { value: f64, unit: String },
    Count { value: u32 },
    Boolean { value: bool },
    Text { text: String },
}

impl ParameterValue {
    /// Convert a quantity using the same unit table as the product catalogue.
    /// A dimension mismatch, unknown unit, or non-finite result is not a match.
    pub fn quantity_in(&self, target: &str) -> Option<f64> {
        let Self::Quantity { value, unit } = self else { return None };
        let (_, source_dimension, source_factor) = crate::product::unit(unit)?;
        let (_, target_dimension, target_factor) = crate::product::unit(target)?;
        if source_dimension != target_dimension || !value.is_finite() {
            return None;
        }
        let converted = value * (source_factor / target_factor);
        converted.is_finite().then_some(converted)
    }

    fn valid(&self) -> bool {
        match self {
            Self::Quantity { unit, .. } => self.quantity_in(unit).is_some(),
            Self::Text { text } => !text.trim().is_empty(),
            Self::Count { .. } | Self::Boolean { .. } => true,
        }
    }
}

/// A dependency names another requirement's parameter by stable identity, not by its label.
/// No default or guessed value is substituted when that input is absent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterRef {
    pub requirement: RequirementId,
    pub parameter: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    /// An absent value is unresolved engineering data, not a zero or a default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<ParameterValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived_from: Option<ParameterRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etim_feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
    /// A stored record is not proof of verification. Later admission and release checks
    /// must validate its value hash and the authority of the actor that issued it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<Verification>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub id: RequirementId,
    pub kind: RequirementKind,
    pub section: SectionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationId>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub quantity: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etim_class: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, Parameter>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RequirementError {
    #[error("requirement or structure identity is nil")]
    NilIdentity,
    #[error("requirement quantity must be greater than zero")]
    ZeroQuantity,
    #[error("invalid parameter key: {0}")]
    InvalidKey(String),
    #[error("invalid typed value for parameter {0}")]
    InvalidValue(String),
    #[error("invalid dependency for parameter {0}")]
    InvalidDependency(String),
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 128 && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

impl Requirement {
    /// Validate local invariants. Project admission must additionally check the section and
    /// location, reference existence, dependency cycles, kind contracts and verification.
    pub fn validate_shape(&self) -> Result<(), RequirementError> {
        if self.id.0.is_nil() || self.section.0.is_nil() || self.location.is_some_and(|id| id.0.is_nil()) {
            return Err(RequirementError::NilIdentity);
        }
        if self.quantity == 0 {
            return Err(RequirementError::ZeroQuantity);
        }
        for (key, parameter) in &self.parameters {
            if !valid_key(key) {
                return Err(RequirementError::InvalidKey(key.clone()));
            }
            if parameter.value.as_ref().is_some_and(|value| !value.valid()) {
                return Err(RequirementError::InvalidValue(key.clone()));
            }
            if let Some(source) = &parameter.derived_from
                && (source.requirement.0.is_nil()
                    || !valid_key(&source.parameter)
                    || (source.requirement == self.id && source.parameter == *key))
            {
                return Err(RequirementError::InvalidDependency(key.clone()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn motor() -> Requirement {
        Requirement {
            id: RequirementId::from_u128(1),
            kind: RequirementKind::Motor,
            section: SectionId::from_u128(2),
            location: None,
            description: "Conveyor drive".into(),
            quantity: 1,
            etim_class: None,
            parameters: BTreeMap::from([(
                "power".into(),
                Parameter {
                    value: Some(ParameterValue::Quantity { value: 550.0, unit: "W".into() }),
                    derived_from: None,
                    etim_feature: None,
                    provenance: None,
                    verification: None,
                },
            )]),
        }
    }

    #[test]
    fn typed_quantities_use_catalogue_units_and_refuse_wrong_dimensions() {
        let req = motor();
        let value = req.parameters["power"].value.as_ref().unwrap();
        assert_eq!(value.quantity_in("kW"), Some(0.55));
        assert_eq!(value.quantity_in("A"), None);
        assert_eq!(value.quantity_in("unknown"), None);
        let invalid = ParameterValue::Quantity { value: f64::INFINITY, unit: "W".into() };
        assert_eq!(invalid.quantity_in("kW"), None);
        assert!(req.validate_shape().is_ok());
    }

    #[test]
    fn requirement_identity_and_typed_values_round_trip_without_product_selection() {
        let req = motor();
        let bytes = serde_json::to_vec(&req).unwrap();
        let restored: Requirement = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(restored, req);
        assert!(restored.validate_shape().is_ok());
    }

    #[test]
    fn invalid_quantities_and_direct_dependency_cycles_are_refused() {
        let mut req = motor();
        req.quantity = 0;
        assert_eq!(req.validate_shape(), Err(RequirementError::ZeroQuantity));
        req.quantity = 1;
        let power = req.parameters.get_mut("power").unwrap();
        power.value = Some(ParameterValue::Quantity { value: f64::NAN, unit: "W".into() });
        assert_eq!(req.validate_shape(), Err(RequirementError::InvalidValue("power".into())));
        let power = req.parameters.get_mut("power").unwrap();
        power.value = None;
        power.derived_from = Some(ParameterRef { requirement: req.id, parameter: "power".into() });
        assert_eq!(req.validate_shape(), Err(RequirementError::InvalidDependency("power".into())));
    }
}
