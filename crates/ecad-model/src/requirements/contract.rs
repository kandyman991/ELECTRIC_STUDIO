//! Required engineering inputs and catalogue comparisons for equipment selection.

use super::field_devices::{FieldDevice, KEY as FIELD_PRESET_KEY};
use super::{ParameterRef, ParameterValue, ProductConstraint, Requirement, RequirementKind};
use crate::product::{SpecValue, VerificationPolicy};
use crate::{DeviceId, Part, ProductId, Project, TerminalEntry};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
enum Input {
    Quantity(&'static str),
    Count,
    Flag,
    Text(&'static [&'static str]),
}

#[derive(Clone, Copy)]
enum Match {
    Exact,
    Minimum,
    Range(&'static str, &'static str),
    Reservation,
}

#[derive(Clone, Copy)]
struct Field(&'static str, Input, Match);

use Input::{Count, Flag, Quantity, Text};
use Match::{Exact, Minimum, Range, Reservation};

const SWITCH: &[Field] = &[
    Field("line_voltage", Quantity("V"), Exact),
    Field("phase_voltage", Quantity("V"), Exact),
    Field("frequency", Quantity("Hz"), Exact),
    Field("phases", Count, Exact),
    Field("current_type", Text(&["AC"]), Exact),
    Field("neutral", Flag, Exact),
    Field("protective_earth", Flag, Exact),
    Field("lockable", Flag, Exact),
    Field("rated_current", Quantity("A"), Minimum),
];
const POWER: &[Field] = &[
    Field("input_voltage", Quantity("V"), Exact),
    Field("input_current_type", Text(&["AC", "DC"]), Exact),
    Field("output_voltage", Quantity("V"), Exact),
    Field("output_current_type", Text(&["AC", "DC"]), Exact),
    Field("output_current", Quantity("A"), Minimum),
    Field("input_protected", Flag, Exact),
    Field("output_protected", Flag, Exact),
];
const IO: &[Field] = &[
    Field("supply_voltage", Quantity("V"), Exact),
    Field("supply_current_type", Text(&["AC", "DC"]), Exact),
    Field("digital_inputs", Count, Minimum),
    Field("digital_outputs", Count, Minimum),
    Field("reserved_inputs", Count, Reservation),
    Field("reserved_outputs", Count, Reservation),
];
const MOTOR: &[Field] = &[
    Field("power", Quantity("W"), Exact),
    Field("rated_voltage", Quantity("V"), Exact),
    Field("current_type", Text(&["AC", "DC"]), Exact),
    Field("phases", Count, Exact),
    Field("rated_current", Quantity("A"), Exact),
    Field("poles", Count, Exact),
    Field("reversing", Flag, Exact),
    Field("starting", Text(&["direct_on_line", "drive", "soft_starter", "star_delta"]), Exact),
];
const PROTECTION: &[Field] =
    &[Field("motor_current", Quantity("A"), Range("trip_min", "trip_max")), Field("auxiliary_contact", Flag, Exact)];
const SENSOR: &[Field] = &[
    Field("sensing_method", Text(&[]), Exact),
    Field("output_type", Text(&["PNP", "NPN", "relay", "analog"]), Exact),
    Field("contact", Text(&["NO", "NC", "none"]), Exact),
    Field("supply_voltage", Quantity("V"), Exact),
    Field("supply_current_type", Text(&["AC", "DC"]), Exact),
    Field("connector", Text(&[]), Exact),
];
const PUSHBUTTON: &[Field] = &[
    Field("role", Text(&["pushbutton"]), Exact),
    Field("color", Text(&[]), Exact),
    Field("contact", Text(&["NO", "NC"]), Exact),
];
const LAMP: &[Field] = &[
    Field("role", Text(&["indicator"]), Exact),
    Field("color", Text(&[]), Exact),
    Field("supply_voltage", Quantity("V"), Exact),
    Field("supply_current_type", Text(&["AC", "DC"]), Exact),
];
const STOP: &[Field] = &[Field("role", Text(&["emergency_stop"]), Exact), Field("nc_contacts", Count, Minimum)];
const RELAY: &[Field] = &[
    Field("role", Text(&["safety_relay"]), Exact),
    Field("input_channels", Count, Minimum),
    Field("contactor_outputs", Count, Minimum),
];
const VALVE: &[Field] = &[
    Field("coil_voltage", Quantity("V"), Exact),
    Field("coil_current_type", Text(&["AC", "DC"]), Exact),
    Field("configuration", Text(&[]), Exact),
];
const ACTUATOR: &[Field] = &[
    Field("supply_voltage", Quantity("V"), Exact),
    Field("supply_current_type", Text(&["AC", "DC"]), Exact),
    Field("actuation", Text(&[]), Exact),
];
const DRIVE: &[Field] = &[
    Field("supply_voltage", Quantity("V"), Exact),
    Field("phases", Count, Exact),
    Field("motor_power", Quantity("W"), Minimum),
    Field("motor_current", Quantity("A"), Minimum),
];

impl Input {
    fn accepts(self, value: &ParameterValue) -> bool {
        match (self, value) {
            (Self::Quantity(unit), v) => v.quantity_in(unit).is_some_and(|n| n > 0.0),
            (Self::Count, ParameterValue::Count { .. }) | (Self::Flag, ParameterValue::Boolean { .. }) => true,
            (Self::Text(values), ParameterValue::Text { text }) => values.is_empty() || values.contains(&text.as_str()),
            _ => false,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Quantity(unit) => unit,
            Self::Count => "a whole count",
            Self::Flag => "a boolean",
            Self::Text(_) => "a supported text value",
        }
    }
}

fn plc_capacity(part: &Part, key: &str) -> Option<u32> {
    let SpecValue::Quantity { value, unit } = super::catalogue_value(part, key).ok()? else { return None };
    (unit == "1" && *value >= 0.0 && *value <= f64::from(u32::MAX) && value.fract() == 0.0).then_some(*value as u32)
}

impl Project {
    fn requirement_value(&self, requirement: &Requirement, key: &str) -> Option<ParameterValue> {
        self.requirements.resolve(&ParameterRef { requirement: requirement.id, parameter: key.into() }).ok()?.value
    }

    fn requirement_contract(&self, requirement: &Requirement) -> Result<&'static [Field], &'static str> {
        use RequirementKind::*;
        let role = || match self.requirement_value(requirement, "role") {
            Some(ParameterValue::Text { text }) => text,
            _ => String::new(),
        };
        let field = FieldDevice::from_requirement(requirement);
        if field.is_some_and(|f| f.preset().group == 6) {
            return Err("this Machine safety preset is planning only; it has no validated product contract");
        }
        if field == Some(FieldDevice::LocalDisconnect) && role() != "main_switch" {
            return Err("local disconnect needs an explicit switch contract");
        }
        Ok(match requirement.kind {
            Motor => MOTOR,
            Sensor => SENSOR,
            Valve => VALVE,
            Actuator => ACTUATOR,
            PowerSupply => POWER,
            Plc | RemoteIo => IO,
            Drive => DRIVE,
            ProtectionDevice if role() == "main_switch" => SWITCH,
            ProtectionDevice => PROTECTION,
            OperatorDevice => match role().as_str() {
                "pushbutton" => PUSHBUTTON,
                "indicator" => LAMP,
                _ => return Err("role must be pushbutton or indicator"),
            },
            SafetyEquipment => match role().as_str() {
                "emergency_stop" => STOP,
                "safety_relay" => RELAY,
                _ => return Err("role must be emergency_stop or safety_relay"),
            },
            Generic if requirement.parameters.keys().any(|key| key != FIELD_PRESET_KEY) => &[],
            Generic => return Err("at least one compatibility parameter is required"),
        })
    }

    pub fn requirement_input_issues(&self, requirement: &Requirement) -> Vec<String> {
        let fields = match self.requirement_contract(requirement) {
            Ok(fields) => fields,
            Err(error) => return vec![error.into()],
        };
        let mut issues = Vec::new();
        for &Field(key, input, _) in fields {
            match self.requirement_value(requirement, key) {
                Some(value) if input.accepts(&value) => {}
                Some(_) => issues.push(format!("{key} needs {}", input.label())),
                None => issues.push(format!("{key} is missing or unresolved")),
            }
        }
        // The current contracts model conventional AC motors and mains equipment.
        // Unsupported electrical configurations are draft findings, not matches,
        // even if an equally invalid catalogue record declares the same values.
        let count = |key| match self.requirement_value(requirement, key) {
            Some(ParameterValue::Count { value }) => Some(value),
            _ => None,
        };
        let text = |key| match self.requirement_value(requirement, key) {
            Some(ParameterValue::Text { text }) => Some(text),
            _ => None,
        };
        if fields.iter().any(|field| field.0 == "phases") && count("phases").is_some_and(|n| !matches!(n, 1 | 3)) {
            issues.push("phases must be 1 or 3 for the supported AC configuration".into());
        }
        if requirement.kind == RequirementKind::Motor {
            if text("current_type").as_deref() == Some("DC") {
                issues.push("DC motor configuration is not supported by this AC motor contract".into());
            }
            if count("poles").is_some_and(|n| n < 2 || n % 2 != 0) {
                issues.push("motor poles must be a positive even count".into());
            }
            if text("starting").as_deref() == Some("star_delta") && count("phases").is_some_and(|n| n != 3) {
                issues.push("star_delta starting requires three phases".into());
            }
        }
        for key in ["nc_contacts", "input_channels", "contactor_outputs"] {
            if fields.iter().any(|field| field.0 == key) && count(key) == Some(0) {
                issues.push(format!("{key} must be greater than zero"));
            }
        }
        if requirement.kind == RequirementKind::Sensor
            && matches!(text("output_type").as_deref(), Some("PNP" | "NPN"))
            && text("supply_current_type").as_deref() == Some("AC")
        {
            issues.push("PNP/NPN sensor outputs require a supported DC supply".into());
        }
        if requirement.kind == RequirementKind::ProtectionDevice
            && fields.iter().any(|field| field.0 == "motor_current")
            && !requirement.parameters.get("motor_current").and_then(|p| p.derived_from.as_ref()).is_some_and(|r| {
                r.parameter == "rated_current"
                    && self
                        .requirements
                        .items
                        .get(&r.requirement)
                        .is_some_and(|source| source.kind == RequirementKind::Motor)
            })
        {
            issues.push("motor_current must reference a motor's rated_current".into());
        }
        for key in requirement
            .parameters
            .keys()
            .filter(|key| key.as_str() != FIELD_PRESET_KEY && !fields.iter().any(|field| field.0 == key.as_str()))
        {
            if self.requirement_value(requirement, key).is_none() {
                issues.push(format!("{key} is unresolved"));
            }
        }
        issues
    }

    /// Check a project or library candidate through the same contract used for release.
    pub fn requirement_product_issues(&self, device: DeviceId, product: ProductId) -> Vec<String> {
        let Some(requirement) =
            self.requirements.device_links.get(&device).and_then(|id| self.requirements.items.get(id))
        else {
            return Vec::new();
        };
        let mut issues = self.requirement_input_issues(requirement);
        let Some(part) = self.parts.get(&product) else {
            issues.push("selected product is missing".into());
            return issues;
        };
        if part.is_placeholder() {
            issues.push("selected product is a placeholder".into());
        }
        if requirement.kind == RequirementKind::SafetyEquipment && !part.is_safety_component() {
            issues.push("selected product needs a safety classification".into());
        }
        let Ok(fields) = self.requirement_contract(requirement) else { return issues };
        for &Field(key, input, comparison) in fields {
            let Ok(resolved) =
                self.requirements.resolve(&ParameterRef { requirement: requirement.id, parameter: key.into() })
            else {
                continue;
            };
            let Some(value) = resolved.value.as_ref().filter(|value| input.accepts(value)) else { continue };
            let spec = key.to_owned();
            let constraint = match comparison {
                Match::Exact => ProductConstraint::Exact { spec },
                Match::Minimum => ProductConstraint::AtLeast { spec },
                Match::Range(min, max) => ProductConstraint::Covers { minimum: min.into(), maximum: max.into() },
                Match::Reservation => {
                    if let ParameterValue::Count { value } = value {
                        issues.extend(self.requirement_reservation_issues(requirement, device, part, key, *value));
                    }
                    continue;
                }
            };
            if let Err(finding) = constraint.check(&resolved, part) {
                issues.push(format!("{key}: {finding}"));
            }
        }
        for key in requirement
            .parameters
            .keys()
            .filter(|key| key.as_str() != FIELD_PRESET_KEY && !fields.iter().any(|field| field.0 == key.as_str()))
        {
            if let Ok(resolved) =
                self.requirements.resolve(&ParameterRef { requirement: requirement.id, parameter: key.clone() })
                && resolved.value.is_some()
                && let Err(finding) = (ProductConstraint::Exact { spec: key.clone() }).check(&resolved, part)
            {
                issues.push(format!("{key}: {finding}"));
            }
        }
        issues
    }

    fn requirement_reservation_issues(
        &self,
        requirement: &Requirement,
        device: DeviceId,
        product: &Part,
        key: &str,
        required: u32,
    ) -> Vec<String> {
        use crate::symbol::IoKind;
        let (kind, capacity_key, prefix) = if key == "reserved_inputs" {
            (IoKind::DigitalIn, "digital_inputs", "DI")
        } else {
            (IoKind::DigitalOut, "digital_outputs", "DO")
        };
        // Reserve capacity by channel kind. Concrete PLC addresses still use S0 numbering.
        let Some(capacity) = plc_capacity(product, capacity_key) else {
            return vec![format!("{capacity_key}: invalid PLC capacity")];
        };
        let minimum = match self.requirement_value(requirement, capacity_key) {
            Some(ParameterValue::Count { value }) => value,
            _ => return Vec::new(),
        };
        let used = self
            .terminals
            .values()
            .filter(|t| t.device == device && t.channel.as_ref().is_some_and(|channel| channel.kind == kind))
            .count();
        let reserved = self
            .requirements
            .plc_reservations
            .get(&device)
            .map_or(0, |slots| if key == "reserved_inputs" { slots.digital_inputs } else { slots.digital_outputs });
        let mut issues = Vec::new();
        if reserved < required {
            issues.push(format!("{key}: {required} {prefix} reservations required, {reserved} recorded"));
        }
        if required > minimum
            || capacity < minimum
            || reserved > capacity
            || usize::try_from(capacity.saturating_sub(reserved)).is_ok_and(|free| used > free)
        {
            issues.push(format!(
                "{key}: {used} used and {reserved} reserved cannot fit the required and rated {prefix} capacity"
            ));
        }
        issues
    }

    pub(crate) fn check_requirement_channel_reservation(&self, terminal: &TerminalEntry) -> crate::Result<()> {
        use crate::symbol::IoKind;
        let Some(slots) = self.requirements.plc_reservations.get(&terminal.device) else { return Ok(()) };
        let Some(channel) = &terminal.channel else { return Ok(()) };
        let (key, reserved) = match channel.kind {
            IoKind::DigitalIn => ("digital_inputs", slots.digital_inputs),
            IoKind::DigitalOut => ("digital_outputs", slots.digital_outputs),
            _ => return Ok(()),
        };
        if reserved == 0 {
            return Ok(());
        }
        let Some(capacity) = self
            .device(terminal.device)?
            .selection
            .as_ref()
            .and_then(|selection| self.parts.get(&selection.product))
            .and_then(|part| plc_capacity(part, key))
        else {
            return Ok(());
        };
        let used = self
            .terminals
            .values()
            .filter(|entry| {
                entry.device == terminal.device
                    && entry.id != terminal.id
                    && entry.channel.as_ref().is_some_and(|existing| existing.kind == channel.kind)
            })
            .count();
        if used >= capacity.saturating_sub(reserved) as usize {
            return Err(crate::ModelError::Exhausted(format!(
                "{} has no unreserved {} channels",
                self.device_selector(terminal.device),
                channel.kind.short()
            )));
        }
        Ok(())
    }

    /// Requirements that specify safety equipment, govern a safety-related device, or supply
    /// an upstream input to one of those requirements.
    pub fn safety_requirements(&self) -> BTreeSet<super::RequirementId> {
        let mut safety: BTreeSet<_> = self
            .requirements
            .items
            .values()
            .filter(|r| r.kind == RequirementKind::SafetyEquipment || self.section_safety_related(r.section))
            .map(|r| r.id)
            .collect();
        safety.extend(
            self.requirements
                .device_links
                .iter()
                .filter(|(device, _)| self.is_safety_related(**device))
                .map(|(_, requirement)| *requirement),
        );
        let mut queue: Vec<_> = safety.iter().copied().collect();
        while let Some(id) = queue.pop() {
            let Some(requirement) = self.requirements.items.get(&id) else { continue };
            for input in requirement.parameters.values().filter_map(|p| p.derived_from.as_ref()) {
                if safety.insert(input.requirement) {
                    queue.push(input.requirement);
                }
            }
        }
        safety
    }
}

impl super::Parameter {
    pub fn needs_verification(&self, policy: &VerificationPolicy, safety_related: bool) -> bool {
        safety_related || self.derived_from.is_some() || policy.requires(self.provenance.as_ref().map(|p| p.origin))
    }
}
