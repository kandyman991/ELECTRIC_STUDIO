//! Machine planning presets. These are not catalogue parts, manufacturer pinouts,
//! default electrical ratings, or safety circuit designs.
use super::{Parameter, ParameterValue, Requirement, RequirementKind};
use serde::{Deserialize, Serialize};

const KEY: &str = "machine_field_device";

pub const GROUPS: &[&str] = &["Motors and motion", "Detection", "Actuators", "Operator stations", "Field wiring"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldGlyph {
    Motor,
    BrakeMotor,
    Servo,
    Encoder,
    Inductive,
    Capacitive,
    Optical,
    Switch,
    CylinderSensor,
    Coil,
    Cylinder,
    ValveIsland,
    ElectricActuator,
    Button,
    Selector,
    Emergency,
    Lamp,
    Stack,
    Station,
    Distributor,
    RemoteIo,
    Connector,
}

pub struct FieldPreset {
    pub key: &'static str,
    pub group: usize,
    pub label: &'static str,
    pub kind: RequirementKind,
    pub glyph: FieldGlyph,
    /// Optional functional labels, deliberately not pin or connector numbers.
    pub pin_variant: &'static str,
    pub pins: &'static [&'static str],
}

macro_rules! presets {
    ($($id:ident, $key:literal, $group:literal, $label:literal, $kind:ident, $glyph:ident, $variant:literal, [$($pin:literal),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum FieldDevice { $($id),* }
        impl FieldDevice {
            pub const ALL: &[Self] = &[$(Self::$id),*];
            pub fn preset(self) -> &'static FieldPreset {
                match self {
                    $(Self::$id => &FieldPreset {
                        key: $key, group: $group, label: $label, kind: RequirementKind::$kind,
                        glyph: FieldGlyph::$glyph, pin_variant: $variant, pins: &[$($pin),*],
                    }),*
                }
            }
        }
    };
}

presets! {
    InductionMotor, "induction_motor", 0, "Three-phase induction motor", Motor, Motor, "Three phase ends + earth", ["U", "V", "W", "PE"];
    BrakeMotor, "brake_motor", 0, "Brake motor", Motor, BrakeMotor, "Motor + separate brake pair", ["U", "V", "W", "PE", "BRAKE A", "BRAKE B"];
    ServoMotor, "servo_motor", 0, "Servo motor", Motor, Servo, "Motor power only", ["U", "V", "W", "PE"];
    Encoder, "encoder", 0, "Encoder", Sensor, Encoder, "A/B/Z signals + supply", ["SUPPLY", "COMMON", "A", "B", "Z"];
    InductiveProximity, "inductive_proximity", 1, "Inductive proximity sensor", Sensor, Inductive, "Three-wire switching sensor", ["SUPPLY", "COMMON", "OUT"];
    CapacitiveProximity, "capacitive_proximity", 1, "Capacitive proximity sensor", Sensor, Capacitive, "Three-wire switching sensor", ["SUPPLY", "COMMON", "OUT"];
    Photoelectric, "photoelectric", 1, "Photoelectric sensor", Sensor, Optical, "Three-wire switching sensor", ["SUPPLY", "COMMON", "OUT"];
    LimitSwitch, "limit_switch", 1, "Limit switch", Sensor, Switch, "Changeover contact", ["COM", "NO", "NC"];
    CylinderPosition, "cylinder_position", 1, "Cylinder position sensor", Sensor, CylinderSensor, "Two-wire sensor", ["LEAD A", "LEAD B"];
    SolenoidValve, "solenoid_valve", 2, "Solenoid valve", Valve, Coil, "One coil", ["COIL A", "COIL B"];
    PneumaticCylinder, "pneumatic_cylinder", 2, "Pneumatic cylinder", Actuator, Cylinder, "", [];
    ValveIsland, "valve_island", 2, "Valve island", Valve, ValveIsland, "Supply only", ["SUPPLY", "COMMON"];
    ElectricActuator, "electric_actuator", 2, "Electric actuator", Actuator, ElectricActuator, "Two power leads", ["POWER A", "POWER B"];
    Pushbutton, "pushbutton", 3, "Pushbutton", OperatorDevice, Button, "One contact pair", ["CONTACT A", "CONTACT B"];
    SelectorSwitch, "selector_switch", 3, "Selector switch", OperatorDevice, Selector, "One contact pair", ["CONTACT A", "CONTACT B"];
    EmergencyStop, "emergency_stop", 3, "Emergency stop", SafetyEquipment, Emergency, "Two separate contact pairs", ["CH1 A", "CH1 B", "CH2 A", "CH2 B"];
    IndicatorLamp, "indicator_lamp", 3, "Indicator lamp", OperatorDevice, Lamp, "Two lamp leads", ["LAMP A", "LAMP B"];
    StackLight, "stack_light", 3, "Stack light", OperatorDevice, Stack, "Three indications + common", ["RED", "AMBER", "GREEN", "COMMON"];
    OperatorBox, "operator_box", 3, "Operator box", OperatorDevice, Station, "", [];
    DistributionBox, "distribution_box", 4, "M8/M12 distribution box", Generic, Distributor, "", [];
    RemoteIo, "remote_io", 4, "Remote I/O block", RemoteIo, RemoteIo, "Supply only", ["SUPPLY", "COMMON"];
    Connector, "connector", 4, "Plug/socket connector", Generic, Connector, "", [];
}

impl FieldDevice {
    pub fn from_requirement(row: &Requirement) -> Option<Self> {
        let param = row.parameters.get(KEY)?;
        let Some(ParameterValue::Text { text }) = &param.value else { return None };
        if param.derived_from.is_some() {
            return None;
        }
        Self::ALL.iter().copied().find(|f| f.preset().key == text && f.preset().kind == row.kind)
    }

    pub fn stamp(self, row: &mut Requirement) {
        debug_assert_eq!(row.kind, self.preset().kind);
        row.parameters.insert(
            KEY.into(),
            Parameter {
                value: Some(ParameterValue::Text { text: self.preset().key.into() }),
                derived_from: None,
                etim_feature: None,
                provenance: None,
                verification: None,
            },
        );
    }

    pub fn for_device(project: &crate::Project, device: crate::DeviceId) -> Option<Self> {
        let req = project.requirements.device_links.get(&device)?;
        Self::from_requirement(project.requirements.items.get(req)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_has_unique_keys_and_no_assigned_numbers_or_bridges() {
        let mut keys = std::collections::BTreeSet::new();
        for f in FieldDevice::ALL {
            let p = f.preset();
            assert!(keys.insert(p.key));
            assert!(p.group < GROUPS.len());
            assert_eq!(p.pins.is_empty(), p.pin_variant.is_empty());
            let mut labels = std::collections::BTreeSet::new();
            for label in p.pins {
                assert!(label.chars().any(|c| c.is_alphabetic()));
                assert!(labels.insert(label));
            }
        }
        assert_eq!(keys.len(), 22);
    }
}
