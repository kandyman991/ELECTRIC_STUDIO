//! Machine planning presets. These are not catalogue parts, manufacturer pinouts,
//! default electrical ratings, or safety circuit designs.
use super::{Parameter, ParameterValue, Requirement, RequirementKind};
use serde::{Deserialize, Serialize};

pub(super) const KEY: &str = "machine_field_device";

pub const GROUPS: &[&str] = &[
    "Motors and motion",
    "Detection",
    "Actuators",
    "Operator stations",
    "Field wiring",
    "Process instruments",
    "Machine safety",
    "Auxiliary equipment",
];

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
    Rtd,
    Thermocouple,
    TemperatureTx,
    PressureTx,
    LevelSwitch,
    FlowMeter,
    LoadCell,
    WeighTx,
    GuardSwitch,
    GuardLock,
    LightCurtain,
    Scanner,
    PullCord,
    Inverter,
    Pump,
    Fan,
    Heater,
    Disconnect,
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
    Rtd, "rtd", 5, "RTD temperature probe", Sensor, Rtd, "Three-lead RTD", ["END A", "END B", "SENSE A"];
    Thermocouple, "thermocouple", 5, "Thermocouple", Sensor, Thermocouple, "Two thermocouple leads", ["TC+", "TC-"];
    TemperatureTransmitter, "temperature_transmitter", 5, "Temperature transmitter", Generic, TemperatureTx, "Loop leads only", ["LOOP+", "LOOP-"];
    PressureTransmitter, "pressure_transmitter", 5, "Pressure transmitter", Sensor, PressureTx, "Loop leads only", ["LOOP+", "LOOP-"];
    LevelSwitch, "level_switch", 5, "Level switch", Sensor, LevelSwitch, "One contact pair", ["CONTACT A", "CONTACT B"];
    FlowMeter, "flow_meter", 5, "Flow meter", Sensor, FlowMeter, "Supply and pulse output", ["SUPPLY", "COMMON", "PULSE"];
    LoadCell, "load_cell", 5, "Load cell", Sensor, LoadCell, "Four-lead bridge", ["EXC+", "EXC-", "SIG+", "SIG-"];
    WeighingTransmitter, "weighing_transmitter", 5, "Weighing transmitter", Generic, WeighTx, "Bridge input only", ["EXC+", "EXC-", "SIG+", "SIG-"];
    GuardSwitch, "guard_switch", 6, "Guard switch", SafetyEquipment, GuardSwitch, "Two contact pairs", ["CH1 A", "CH1 B", "CH2 A", "CH2 B"];
    GuardLock, "guard_lock", 6, "Guard lock", SafetyEquipment, GuardLock, "Lock and feedback labels only", ["LOCK A", "LOCK B", "STATUS A", "STATUS B"];
    LightCurtain, "light_curtain", 6, "Light curtain", SafetyEquipment, LightCurtain, "Receiver labels only", ["SUPPLY", "COMMON", "OSSD A", "OSSD B"];
    SafetyScanner, "safety_scanner", 6, "Safety scanner", SafetyEquipment, Scanner, "Supply and safety output labels", ["SUPPLY", "COMMON", "OSSD A", "OSSD B"];
    PullCordSwitch, "pull_cord_switch", 6, "Pull-cord switch", SafetyEquipment, PullCord, "Two contact pairs", ["CH1 A", "CH1 B", "CH2 A", "CH2 B"];
    FieldInverter, "field_inverter", 7, "Field-mounted inverter", Drive, Inverter, "Power sides only", ["LINE L1", "LINE L2", "LINE L3", "MOTOR U", "MOTOR V", "MOTOR W", "PE"];
    Pump, "pump", 7, "Pump", Motor, Pump, "Three phase ends + earth", ["U", "V", "W", "PE"];
    Fan, "fan", 7, "Fan", Motor, Fan, "Three phase ends + earth", ["U", "V", "W", "PE"];
    Heater, "heater", 7, "Heater", Generic, Heater, "Two heater leads", ["HEAT A", "HEAT B"];
    LocalDisconnect, "local_disconnect", 7, "Local disconnect", ProtectionDevice, Disconnect, "Separate line and load labels", ["LINE L1", "LINE L2", "LINE L3", "LOAD L1", "LOAD L2", "LOAD L3"];
}

/// Alternative editable label sets; selecting one never creates a bridge or assigns a connector pin number.
pub type PinVariant = (&'static str, &'static [&'static str]);

impl FieldDevice {
    pub fn alternate_pin_variants(self) -> &'static [PinVariant] {
        match self {
            Self::Rtd => {
                &[("Two-lead RTD", &["END A", "END B"]), ("Four-lead RTD", &["END A", "END B", "SENSE A", "SENSE B"])]
            }
            Self::LoadCell => &[("Six-lead bridge", &["EXC+", "EXC-", "SIG+", "SIG-", "SENSE+", "SENSE-"])],
            Self::WeighingTransmitter => {
                &[("Six-lead bridge input", &["EXC+", "EXC-", "SIG+", "SIG-", "SENSE+", "SENSE-"])]
            }
            Self::LightCurtain => &[("Emitter labels only", &["SUPPLY", "COMMON"])],
            _ => &[],
        }
    }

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
    fn planning_metadata_neither_completes_nor_blocks_a_product_contract_by_itself() {
        let project = crate::Project::new("Planning fixture");
        let row = |field: FieldDevice| {
            let mut r = Requirement {
                id: super::super::RequirementId::new(),
                kind: field.preset().kind,
                section: crate::SectionId::new(),
                location: None,
                quantity: 1,
                description: field.preset().label.into(),
                etim_class: None,
                parameters: Default::default(),
            };
            field.stamp(&mut r);
            r
        };
        let heater = row(FieldDevice::Heater);
        assert_eq!(project.requirement_input_issues(&heater), ["at least one compatibility parameter is required"]);
        let lock = row(FieldDevice::GuardLock);
        assert!(project.requirement_input_issues(&lock)[0].contains("planning only"));
    }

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
        assert_eq!(keys.len(), 40);
        assert_eq!(FieldDevice::ALL.iter().filter(|x| x.preset().group >= 5).count(), 18);
    }
}
