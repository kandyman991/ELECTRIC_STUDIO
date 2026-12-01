//! Shared synthetic R1–R10 engineering requirements for M11 and M13.
use ecad_model::requirements::RequirementId;
use serde_json::{Value, json};

fn quantity(value: f64, unit: &str) -> Value {
    json!({"value":{"type":"quantity","value":value,"unit":unit}})
}
fn count(value: u32) -> Value {
    json!({"value":{"type":"count","value":value}})
}
fn text(text: &str) -> Value {
    json!({"value":{"type":"text","text":text}})
}
fn flag(value: bool) -> Value {
    json!({"value":{"type":"boolean","value":value}})
}

pub fn engineering() -> [(u128, &'static str, &'static str, Value); 14] {
    let r4 = RequirementId::from_u128(4);
    let sensor = json!({
        "sensing_method": text("photoelectric"), "output_type": text("PNP"), "contact": text("NO"),
        "supply_voltage": quantity(24.0, "V"), "supply_current_type": text("DC"), "connector": text("M12")
    });
    let pb = |color: &str, contact: &str| json!({"role": text("pushbutton"), "color": text(color), "contact": text(contact)});
    let lamp = |color: &str| {
        json!({
            "role": text("indicator"), "color": text(color), "supply_voltage": quantity(24.0, "V"),
            "supply_current_type": text("DC")
        })
    };
    [
        (
            1,
            "-Q0",
            "protectionDevice",
            json!({
                "role": text("main_switch"), "line_voltage": quantity(400.0, "V"), "phase_voltage": quantity(230.0, "V"),
                "frequency": quantity(50.0, "Hz"), "phases": count(3), "current_type": text("AC"), "neutral": flag(true),
                "protective_earth": flag(true), "lockable": flag(true), "rated_current": quantity(16.0, "A")
            }),
        ),
        (
            2,
            "-T1",
            "powerSupply",
            json!({
                "input_voltage": quantity(230.0, "V"), "input_current_type": text("AC"),
                "output_voltage": quantity(24.0, "V"), "output_current_type": text("DC"),
                "output_current": quantity(5.0, "A"), "input_protected": flag(true), "output_protected": flag(true)
            }),
        ),
        (
            3,
            "-A1",
            "plc",
            json!({
                "supply_voltage": quantity(24.0, "V"), "supply_current_type": text("DC"),
                "digital_inputs": count(8), "digital_outputs": count(6), "reserved_inputs": count(4), "reserved_outputs": count(2)
            }),
        ),
        (
            4,
            "-M1",
            "motor",
            json!({
                "power": quantity(0.55, "kW"), "rated_voltage": quantity(400.0, "V"), "current_type": text("AC"), "phases": count(3),
                "rated_current": quantity(1.5, "A"), "poles": count(4), "reversing": flag(true), "starting": text("direct_on_line")
            }),
        ),
        (
            5,
            "-Q1",
            "protectionDevice",
            json!({
                "motor_current": {"derived_from": {"requirement": r4, "parameter": "rated_current"}},
                "auxiliary_contact": flag(true)
            }),
        ),
        (6, "-B1", "sensor", sensor.clone()),
        (7, "-B2", "sensor", sensor),
        (81, "-S1", "operatorDevice", pb("green", "NO")),
        (82, "-S2", "operatorDevice", pb("red", "NC")),
        (83, "-S3", "operatorDevice", pb("black", "NO")),
        (91, "-H1", "operatorDevice", lamp("green")),
        (92, "-H2", "operatorDevice", lamp("red")),
        (101, "-S0", "safetyEquipment", json!({"role": text("emergency_stop"), "nc_contacts": count(2)})),
        (
            102,
            "-K3",
            "safetyEquipment",
            json!({"role": text("safety_relay"), "input_channels": count(2),
                "contactor_outputs": count(2), "supply_voltage": quantity(24.0, "V"), "supply_current_type": text("DC")
            }),
        ),
    ]
}
