//! Maker-independent equipment requirements (M11, D12/D14/D39).
//!
//! A requirement describes engineering intent independently of the selected product
//! and the installed device.

use crate::product::{Provenance, Verification};
use crate::{LocationId, SectionId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

mod contract;
pub mod field_devices;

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
        let (_, source_dimension, source_factor) = crate::product::exact_unit(unit)?;
        let (_, target_dimension, target_factor) = crate::product::exact_unit(target)?;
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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "unique_map")]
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
    #[error("requirement id does not match its map key")]
    IdentityMismatch,
    #[error("missing requirement or parameter: {0:?}")]
    MissingParameter(ParameterRef),
    #[error("dependency cycle at {0:?}")]
    DependencyCycle(ParameterRef),
    #[error("dependency chain exceeds 256 parameters")]
    DependencyDepth,
    #[error("parameter has both a literal and a dependency: {0:?}")]
    ConflictingSource(ParameterRef),
    #[error("unknown requirement structure or device reference")]
    UnknownReference,
    #[error("no equipment requirement {0:?}")]
    UnknownRequirement(RequirementId),
    #[error("cannot verify unresolved parameter {0:?}")]
    UnresolvedVerification(ParameterRef),
    #[error("{0} is linked to an equipment requirement: unlink it before removing it")]
    LinkedDevice(String),
    #[error("cannot fingerprint parameter inputs: {0}")]
    Fingerprint(String),
    #[error("no requirement is linked to this device")]
    UnlinkedDevice,
    #[error("a selection assessment requires at least one explicit constraint")]
    MissingConstraints,
    #[error("replacement preview failed: {0}")]
    Replacement(String),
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

/// A collection of independent requirements and explicit device links. It can be
/// validated before admission into a project. No product or drawing is mutated.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirements {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "unique_map")]
    pub items: BTreeMap<RequirementId, Requirement>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "unique_map")]
    pub device_links: BTreeMap<crate::DeviceId, RequirementId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "unique_map")]
    pub plc_reservations: BTreeMap<crate::DeviceId, PlcReservations>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlcReservations {
    pub digital_inputs: u32,
    pub digital_outputs: u32,
}

fn unique_map<'de, D, K, V>(deserializer: D) -> Result<BTreeMap<K, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    K: Ord + Deserialize<'de>,
    V: Deserialize<'de>,
{
    struct UniqueMap<K, V>(std::marker::PhantomData<(K, V)>);

    impl<'de, K: Ord + Deserialize<'de>, V: Deserialize<'de>> serde::de::Visitor<'de> for UniqueMap<K, V> {
        type Value = BTreeMap<K, V>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map with unique keys")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut source: A) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = source.next_entry()? {
                if entries.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate equipment requirement map key"));
                }
            }
            Ok(entries)
        }
    }

    deserializer.deserialize_map(UniqueMap(std::marker::PhantomData))
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedParameter {
    pub value: Option<ParameterValue>,
    /// Fingerprint of the complete dependency path, including the input values and
    /// provenance. A verification of an old input cannot verify a new input.
    pub fingerprint: String,
}

impl Requirements {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.device_links.is_empty() && self.plc_reservations.is_empty()
    }

    fn parameter(&self, reference: &ParameterRef) -> Result<&Parameter, RequirementError> {
        self.items
            .get(&reference.requirement)
            .and_then(|req| req.parameters.get(&reference.parameter))
            .ok_or_else(|| RequirementError::MissingParameter(reference.clone()))
    }

    /// Resolve a direct reference or a chain of references, without recursion or
    /// substituting a default for missing engineering data. A dependency is the
    /// source of a value, not a second value competing with a stored literal.
    pub fn resolve(&self, reference: &ParameterRef) -> Result<ResolvedParameter, RequirementError> {
        let mut current = reference.clone();
        let mut seen = BTreeSet::new();
        let mut inputs = Vec::new();
        let value = loop {
            if !seen.insert(current.clone()) {
                return Err(RequirementError::DependencyCycle(current));
            }
            if seen.len() > 256 {
                return Err(RequirementError::DependencyDepth);
            }
            let p = self.parameter(&current)?;
            if p.value.as_ref().is_some_and(|v| !v.valid()) {
                return Err(RequirementError::InvalidValue(current.parameter));
            }
            inputs.push((current.clone(), &p.value, &p.derived_from, &p.provenance, &p.etim_feature));
            match &p.derived_from {
                Some(next) => {
                    if p.value.is_some() {
                        return Err(RequirementError::ConflictingSource(current));
                    }
                    current = next.clone();
                }
                None => break p.value.clone(),
            }
        };
        let fingerprint =
            crate::content_hash::sha256_json(&inputs).map_err(|e| RequirementError::Fingerprint(e.to_string()))?;
        Ok(ResolvedParameter { value, fingerprint })
    }

    /// A hash match is only evidence that the checked inputs have not changed.
    /// The caller must enforce trusted person-only issuance of verification records.
    pub fn verification_matches(&self, reference: &ParameterRef) -> Result<bool, RequirementError> {
        let resolved = self.resolve(reference)?;
        Ok(resolved.value.is_some()
            && self.parameter(reference)?.verification.as_ref().is_some_and(|v| v.value == resolved.fingerprint))
    }

    /// Structural and dependency integrity, including all references, not only
    /// those a selected product happens to use. An unresolved literal is allowed
    /// in a draft; it is not a compatible or verified value.
    pub fn validate(&self, project: &crate::Project) -> Result<(), RequirementError> {
        for (id, req) in &self.items {
            if *id != req.id {
                return Err(RequirementError::IdentityMismatch);
            }
            req.validate_shape()?;
            if !project.structure.sections.contains_key(&req.section)
                || req.location.is_some_and(|id| !project.structure.locations.contains_key(&id))
            {
                return Err(RequirementError::UnknownReference);
            }
            for key in req.parameters.keys() {
                self.resolve(&ParameterRef { requirement: *id, parameter: key.clone() })?;
            }
        }
        for (device, requirement) in &self.device_links {
            if !project.devices.contains_key(device) || !self.items.contains_key(requirement) {
                return Err(RequirementError::UnknownReference);
            }
        }
        for device in self.plc_reservations.keys() {
            if !self
                .device_links
                .get(device)
                .and_then(|id| self.items.get(id))
                .is_some_and(|r| matches!(r.kind, RequirementKind::Plc | RequirementKind::RemoteIo))
            {
                return Err(RequirementError::UnknownReference);
            }
        }
        Ok(())
    }
}

/// A constraint explicitly names catalogue keys; names are never inferred from
/// free text. Exact and minimum constraints use one key; a range uses two.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ProductConstraint {
    Exact { spec: String },
    AtLeast { spec: String },
    Covers { minimum: String, maximum: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstraintFinding {
    UnresolvedInput,
    MissingSpec(String),
    AmbiguousSpec(String),
    InvalidSpec(String),
    Incompatible,
}

impl std::fmt::Display for ConstraintFinding {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnresolvedInput => out.write_str("requirement input is unresolved"),
            Self::MissingSpec(key) => write!(out, "product has no {key} specification"),
            Self::AmbiguousSpec(key) => write!(out, "product lists {key} more than once"),
            Self::InvalidSpec(key) => write!(out, "product has an invalid {key} specification"),
            Self::Incompatible => out.write_str("product does not meet the requirement"),
        }
    }
}

fn catalogue_value<'a>(part: &'a crate::Part, key: &str) -> Result<&'a crate::product::SpecValue, ConstraintFinding> {
    let mut matches = part.specs.iter().filter(|s| s.name == key);
    let first = matches.next().ok_or_else(|| ConstraintFinding::MissingSpec(key.into()))?;
    if matches.next().is_some() {
        return Err(ConstraintFinding::AmbiguousSpec(key.into()));
    }
    if first.unknown {
        return Err(ConstraintFinding::InvalidSpec(key.into()));
    }
    first.value.as_ref().ok_or_else(|| ConstraintFinding::InvalidSpec(key.into()))
}

fn comparable(want: &ParameterValue, part: &crate::Part, key: &str) -> Result<std::cmp::Ordering, ConstraintFinding> {
    use crate::product::SpecValue;
    let invalid = || ConstraintFinding::InvalidSpec(key.into());
    match (want, catalogue_value(part, key)?) {
        (ParameterValue::Quantity { value, unit }, SpecValue::Quantity { value: have, unit: source }) => {
            let have = ParameterValue::Quantity { value: *have, unit: source.clone() };
            let converted = have.quantity_in(unit).ok_or_else(invalid)?;
            converted.partial_cmp(value).ok_or_else(invalid)
        }
        (ParameterValue::Count { value }, SpecValue::Quantity { value: have, unit }) => {
            if unit != "1" || !have.is_finite() || *have < 0.0 || have.fract() != 0.0 {
                return Err(invalid());
            }
            have.partial_cmp(&f64::from(*value)).ok_or_else(invalid)
        }
        (ParameterValue::Text { text }, SpecValue::Text { text: have }) => Ok(have.cmp(text)),
        (ParameterValue::Boolean { value }, SpecValue::Text { text }) => {
            let have = match text.as_str() {
                "true" => true,
                "false" => false,
                _ => return Err(invalid()),
            };
            Ok(have.cmp(value))
        }
        _ => Err(invalid()),
    }
}

impl ProductConstraint {
    /// Evaluate a selected catalogue product against a resolved engineering value.
    /// This does not approve the product, its provenance or terminal mapping.
    pub fn check(&self, input: &ResolvedParameter, part: &crate::Part) -> Result<(), ConstraintFinding> {
        use std::cmp::Ordering;
        let want = input.value.as_ref().ok_or(ConstraintFinding::UnresolvedInput)?;
        if !want.valid() {
            return Err(ConstraintFinding::UnresolvedInput);
        }
        let numeric = matches!(want, ParameterValue::Quantity { .. } | ParameterValue::Count { .. });
        let compatible = match self {
            Self::Exact { spec } => comparable(want, part, spec)? == Ordering::Equal,
            Self::AtLeast { spec } => numeric && comparable(want, part, spec)? != Ordering::Less,
            Self::Covers { minimum, maximum } => {
                numeric
                    && minimum != maximum
                    && comparable(want, part, minimum)? != Ordering::Greater
                    && comparable(want, part, maximum)? != Ordering::Less
            }
        };
        if compatible { Ok(()) } else { Err(ConstraintFinding::Incompatible) }
    }
}

/// A constraint for a parameter of the requirement linked to the device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterConstraint {
    pub parameter: String,
    pub constraint: ProductConstraint,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterFinding {
    pub parameter: String,
    pub finding: ConstraintFinding,
}

/// Read-only assessment using both requirement constraints and the existing M9
/// replacement planner. This is not an approval or a release result: the caller
/// must supply the complete kind contract and enforce verification/authority.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionAssessment {
    pub requirement: RequirementId,
    pub findings: Vec<ParameterFinding>,
    pub replacement: crate::replace::ReplacementPlan,
}

impl Requirements {
    /// Assess a product already present in the project catalogue, without changing
    /// any device, terminal, wire or drawing. Library candidates must first be
    /// resolved through the existing library/product admission path.
    pub fn assess_selection(
        &self,
        project: &crate::Project,
        device: crate::DeviceId,
        from: Option<crate::ProductId>,
        to: crate::ProductId,
        constraints: &[ParameterConstraint],
        terminal_mapping: &BTreeMap<crate::TerminalId, Option<String>>,
    ) -> Result<SelectionAssessment, RequirementError> {
        self.validate(project)?;
        let requirement = *self.device_links.get(&device).ok_or(RequirementError::UnlinkedDevice)?;
        if constraints.is_empty() {
            return Err(RequirementError::MissingConstraints);
        }
        let product =
            project.parts.get(&to).ok_or_else(|| RequirementError::Replacement(format!("unknown product {}", to.0)))?;
        let mut findings = Vec::new();
        for entry in constraints {
            let reference = ParameterRef { requirement, parameter: entry.parameter.clone() };
            let resolved = self.resolve(&reference)?;
            if let Err(finding) = entry.constraint.check(&resolved, product) {
                findings.push(ParameterFinding { parameter: entry.parameter.clone(), finding });
            }
        }
        let replacement = project
            .plan_replacement(device, from, to, terminal_mapping)
            .map_err(|e| RequirementError::Replacement(e.to_string()))?;
        Ok(SelectionAssessment { requirement, findings, replacement })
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
        assert_eq!(current(1.0, "MA").quantity_in("A"), None);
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
        let id = req.id.0;
        let entry = serde_json::to_string(&req).unwrap();
        let duplicate = format!(r#"{{"items":{{"{id}":{entry},"{id}":{entry}}}}}"#);
        assert!(serde_json::from_str::<Requirements>(&duplicate).unwrap_err().to_string().contains("duplicate"));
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

    #[test]
    fn requirement_edits_are_atomic_undoable_and_keep_references_live() {
        use crate::structure::{Location, Section};
        use crate::{Command, Device, DeviceId, LocationId, Project};

        let (mut requirements, input, _) = dependency_fixture();
        let section = requirements.items[&input.requirement].section;
        let location = LocationId::new();
        let device = DeviceId::new();
        let mut project = Project::new("Requirements");
        project.apply(Command::AddSection(Section::new(section, "A", None))).unwrap();
        project.apply(Command::AddLocation(Location::new(location, "B", None, Default::default()))).unwrap();
        project.apply(Command::AddDevice(Device::new(device, "-M1", "Motor"))).unwrap();
        requirements.items.get_mut(&input.requirement).unwrap().location = Some(location);
        requirements.device_links.insert(device, input.requirement);

        let original = project.clone();
        let undo = project.apply(Command::SetRequirements(requirements.clone())).unwrap();
        let edited = project.clone();
        assert_ne!(original.content_hash().unwrap(), edited.content_hash().unwrap());
        for remove in
            [Command::RemoveDevice(device), Command::RemoveSection(section), Command::RemoveLocation(location)]
        {
            assert!(project.apply(remove).is_err());
            assert_eq!(project, edited);
        }

        requirements.items.remove(&input.requirement);
        assert!(project.apply(Command::SetRequirements(requirements)).is_err());
        assert_eq!(project, edited);
        let redo = project.apply(undo).unwrap();
        assert_eq!(project, original);
        project.apply(redo).unwrap();
        assert_eq!(project, edited);
    }

    fn parameter(value: Option<ParameterValue>, derived_from: Option<ParameterRef>) -> Parameter {
        Parameter { value, derived_from, etim_feature: None, provenance: None, verification: None }
    }

    fn current(value: f64, unit: &str) -> ParameterValue {
        ParameterValue::Quantity { value, unit: unit.into() }
    }

    fn dependency_fixture() -> (Requirements, ParameterRef, ParameterRef) {
        let mut r4 = motor();
        let motor_ref = ParameterRef { requirement: r4.id, parameter: "rated_current".into() };
        r4.parameters.insert(motor_ref.parameter.clone(), parameter(Some(current(1.5, "A")), None));
        let r5_id = RequirementId::from_u128(5);
        let protector_ref = ParameterRef { requirement: r5_id, parameter: "motor_current".into() };
        let r5 = Requirement {
            id: r5_id,
            kind: RequirementKind::ProtectionDevice,
            section: r4.section,
            location: None,
            description: "Motor protector".into(),
            quantity: 1,
            etim_class: None,
            parameters: BTreeMap::from([(protector_ref.parameter.clone(), parameter(None, Some(motor_ref.clone())))]),
        };
        let requirements = Requirements { items: BTreeMap::from([(r4.id, r4), (r5.id, r5)]), ..Default::default() };
        (requirements, motor_ref, protector_ref)
    }

    fn protector(low: f64, high: f64) -> crate::Part {
        let mut part = crate::Part::new("synthetic protector");
        for (name, value) in [("trip_min", low), ("trip_max", high)] {
            part.specs.push(crate::product::Spec {
                name: name.into(),
                unknown: false,
                raw: format!("{value} A"),
                value: Some(crate::product::SpecValue::Quantity { value, unit: "A".into() }),
            });
        }
        part
    }

    #[test]
    fn changing_motor_current_invalidates_protector_match_and_verification() {
        let (mut requirements, motor_ref, protector_ref) = dependency_fixture();
        let range = ProductConstraint::Covers { minimum: "trip_min".into(), maximum: "trip_max".into() };
        let old = protector(1.0, 1.6);
        let resolved = requirements.resolve(&protector_ref).unwrap();
        assert_eq!(range.check(&resolved, &old), Ok(()));
        requirements
            .items
            .get_mut(&protector_ref.requirement)
            .unwrap()
            .parameters
            .get_mut(&protector_ref.parameter)
            .unwrap()
            .verification = Some(Verification {
            by: "test person".into(),
            on: "test".into(),
            note: String::new(),
            value: resolved.fingerprint.clone(),
        });
        assert!(requirements.verification_matches(&protector_ref).unwrap());
        requirements
            .items
            .get_mut(&motor_ref.requirement)
            .unwrap()
            .parameters
            .get_mut(&motor_ref.parameter)
            .unwrap()
            .value = Some(current(2600.0, "mA"));
        let changed = requirements.resolve(&protector_ref).unwrap();
        assert_ne!(changed.fingerprint, resolved.fingerprint);
        assert!(!requirements.verification_matches(&protector_ref).unwrap());
        assert_eq!(range.check(&changed, &old), Err(ConstraintFinding::Incompatible));
        assert_eq!(range.check(&changed, &protector(2.5, 4.0)), Ok(()));
    }

    #[test]
    fn missing_cycles_and_conflicting_literals_are_not_resolved() {
        let (mut requirements, motor_ref, protector_ref) = dependency_fixture();
        requirements
            .items
            .get_mut(&motor_ref.requirement)
            .unwrap()
            .parameters
            .insert(motor_ref.parameter.clone(), parameter(None, Some(protector_ref.clone())));
        assert!(matches!(requirements.resolve(&protector_ref), Err(RequirementError::DependencyCycle(_))));
        requirements
            .items
            .get_mut(&motor_ref.requirement)
            .unwrap()
            .parameters
            .insert(motor_ref.parameter.clone(), parameter(Some(current(1.5, "A")), Some(protector_ref.clone())));
        assert!(matches!(requirements.resolve(&protector_ref), Err(RequirementError::ConflictingSource(_))));
        requirements.items.remove(&motor_ref.requirement);
        assert!(matches!(requirements.resolve(&protector_ref), Err(RequirementError::MissingParameter(_))));
    }

    #[test]
    fn catalogue_ambiguity_missing_data_and_wrong_dimensions_are_not_compatible() {
        let (requirements, _, protector_ref) = dependency_fixture();
        let input = requirements.resolve(&protector_ref).unwrap();
        let range = ProductConstraint::Covers { minimum: "trip_min".into(), maximum: "trip_max".into() };
        let mut part = protector(1.0, 2.0);
        part.specs.push(part.specs[0].clone());
        assert_eq!(range.check(&input, &part), Err(ConstraintFinding::AmbiguousSpec("trip_min".into())));
        part.specs.pop();
        part.specs[0].value = Some(crate::product::SpecValue::Quantity { value: 1.0, unit: "V".into() });
        assert_eq!(range.check(&input, &part), Err(ConstraintFinding::InvalidSpec("trip_min".into())));
        part.specs.remove(0);
        assert_eq!(range.check(&input, &part), Err(ConstraintFinding::MissingSpec("trip_min".into())));
    }

    #[test]
    fn integrity_checks_project_references_and_device_links() {
        let (mut requirements, _, protector_ref) = dependency_fixture();
        let mut project = crate::Project::new("Requirements fixture");
        assert_eq!(requirements.validate(&project), Err(RequirementError::UnknownReference));
        let section = motor().section;
        project.apply(crate::Command::AddSection(crate::structure::Section::new(section, "DRV", None))).unwrap();
        assert_eq!(requirements.validate(&project), Ok(()));
        let device = crate::DeviceId::from_u128(8);
        requirements.device_links.insert(device, protector_ref.requirement);
        assert_eq!(requirements.validate(&project), Err(RequirementError::UnknownReference));
        project.apply(crate::Command::AddDevice(crate::Device::new(device, "-Q1", "Protector"))).unwrap();
        assert_eq!(requirements.validate(&project), Ok(()));
        requirements.device_links.insert(device, RequirementId::from_u128(100));
        assert_eq!(requirements.validate(&project), Err(RequirementError::UnknownReference));
    }

    #[test]
    fn exact_minimum_and_unresolved_constraints() {
        let mut part = protector(1.0, 2.0);
        part.specs.push(crate::product::Spec {
            name: "input_count".into(),
            unknown: false,
            raw: "8".into(),
            value: Some(crate::product::SpecValue::Quantity { value: 8.0, unit: "1".into() }),
        });
        let value = |value| ResolvedParameter { value, fingerprint: String::new() };
        let minimum = ProductConstraint::AtLeast { spec: "input_count".into() };
        assert_eq!(minimum.check(&value(Some(ParameterValue::Count { value: 8 })), &part), Ok(()));
        assert_eq!(
            minimum.check(&value(Some(ParameterValue::Count { value: 9 })), &part),
            Err(ConstraintFinding::Incompatible)
        );
        assert_eq!(minimum.check(&value(None), &part), Err(ConstraintFinding::UnresolvedInput));
        let exact = ProductConstraint::Exact { spec: "trip_min".into() };
        assert_eq!(exact.check(&value(Some(current(1000.0, "mA"))), &part), Ok(()));
        assert_eq!(exact.check(&value(Some(current(1.1, "A"))), &part), Err(ConstraintFinding::Incompatible));
    }

    #[test]
    fn assessment_reuses_replacement_preview_without_mutating_the_project() {
        let (mut requirements, motor_ref, protector_ref) = dependency_fixture();
        let mut project = crate::Project::new("Requirements fixture");
        project
            .apply(crate::Command::AddSection(crate::structure::Section::new(motor().section, "DRV", None)))
            .unwrap();
        let device = crate::DeviceId::from_u128(8);
        let old = protector(1.0, 1.6);
        let old_id = old.id;
        let mut next = protector(2.5, 4.0);
        next.id = crate::ProductId::from_u128(9);
        next.number = "synthetic replacement".into();
        let next_id = next.id;
        project.apply(crate::Command::AddPart(old)).unwrap();
        project.apply(crate::Command::AddPart(next)).unwrap();
        let mut equipment = crate::Device::new(device, "-Q1", "Protector");
        equipment.parts.push(crate::PartRef::to(old_id, 1));
        project.apply(crate::Command::AddDevice(equipment)).unwrap();
        requirements.device_links.insert(device, protector_ref.requirement);
        let constraints = [ParameterConstraint {
            parameter: protector_ref.parameter.clone(),
            constraint: ProductConstraint::Covers { minimum: "trip_min".into(), maximum: "trip_max".into() },
        }];
        let original = project.clone();
        let assess = |requirements: &Requirements, product| {
            requirements.assess_selection(&project, device, Some(old_id), product, &constraints, &BTreeMap::new())
        };
        let before = assess(&requirements, old_id).unwrap();
        assert!(before.findings.is_empty());
        assert_eq!(before.replacement.device, device);
        requirements
            .items
            .get_mut(&motor_ref.requirement)
            .unwrap()
            .parameters
            .get_mut(&motor_ref.parameter)
            .unwrap()
            .value = Some(current(2.6, "A"));
        assert_eq!(assess(&requirements, old_id).unwrap().findings[0].finding, ConstraintFinding::Incompatible);
        let preview = assess(&requirements, next_id).unwrap();
        assert!(preview.findings.is_empty());
        assert_eq!(preview.replacement.from, Some(old_id));
        assert_eq!(preview.replacement.to, next_id);
        assert_eq!(project, original);
        assert!(matches!(
            requirements.assess_selection(&project, device, Some(old_id), next_id, &[], &BTreeMap::new()),
            Err(RequirementError::MissingConstraints)
        ));
    }
}
