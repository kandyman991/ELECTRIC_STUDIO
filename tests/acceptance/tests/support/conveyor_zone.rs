//! The M16 conveyor zone module, derived mechanically from the accepted M12 conveyor circuits
//! (`conveyor-circuits.json`) and the M11 requirements: no circuit, connection, terminal or
//! value is invented. Two accepted circuits are partitioned, never altered:
//!
//! - `example.conveyor_distribution` loses the six junctions only the drive uses, which become
//!   `example.conveyor_zone_junctions` (with their junction drawings): each zone owns its own;
//! - `example.conveyor_interconnections` is split into the zone's signals (supply to the motor
//!   protection, zone feedback to the PLC) and the operator signals that stay with control.
//!
//! The zone is drive + sensors + its junctions and signals. Supply and control (distribution,
//! PLC, safety, operator station, operator signals) stay ordinary circuit instances.
//! `fixture()` is compared with the committed `conveyor-zone-module.json` and
//! `conveyor-supply-control.json` (regenerate with `ECAD_UPDATE_FIXTURES=1`).

#![allow(dead_code)]

use ecad_model::modules::{Resolved, TemplateRef};
use ecad_model::templates::{End, Template};
use serde_json::json;
use std::collections::BTreeMap;

pub const ZONE_JUNCTIONS: [&str; 6] = ["node_02", "node_09", "node_12", "node_13", "node_24", "node_29"];
pub const ZONE_SIGNALS: [&str; 7] = ["w010", "w011", "w084", "w090", "w092", "w095", "w097"];

pub fn circuits() -> Vec<Template> {
    serde_json::from_str(include_str!("../../fixtures/conveyor-circuits.json")).unwrap()
}

fn empty(name: &str, title: &str) -> Template {
    serde_json::from_value(json!({"name":name,"title":title,"revision":1})).unwrap()
}

fn key(template: &Template) -> String {
    format!("{}@{}", template.name, template.revision)
}

/// The partitioned circuits: (zone junctions, zone signals, supply, control signals).
pub fn partition() -> [Template; 4] {
    let by_name: BTreeMap<String, Template> = circuits().into_iter().map(|t| (t.name.clone(), t)).collect();
    let mut supply = by_name["example.conveyor_distribution"].clone();
    supply.name = "example.conveyor_supply".into();
    supply.title = "Conveyor supply (distribution without the zone junctions)".into();
    let mut junctions = empty("example.conveyor_zone_junctions", "Conveyor zone junctions");
    for node in ZONE_JUNCTIONS {
        junctions.nodes.insert(node.into(), supply.nodes.remove(node).unwrap());
    }
    let moved: Vec<String> = supply
        .drawings
        .iter()
        .filter(|(_, d)| {
            d.points.values().all(|e| matches!(e, End::Node { key } if ZONE_JUNCTIONS.contains(&key.as_str())))
        })
        .map(|(k, _)| k.clone())
        .collect();
    for name in moved {
        let drawing = supply.drawings.remove(&name).unwrap();
        junctions.symbols.insert(drawing.symbol.0.clone(), supply.symbols[&drawing.symbol.0].clone());
        junctions.drawings.insert(name, drawing);
    }
    let interconnections = &by_name["example.conveyor_interconnections"];
    let mut signals = empty("example.conveyor_zone_signals", "Conveyor zone signals");
    let mut control = empty("example.conveyor_control_signals", "Conveyor operator signals");
    for (name, wire) in &interconnections.wires {
        let target = if ZONE_SIGNALS.contains(&name.as_str()) { &mut signals } else { &mut control };
        for end in [&wire.from, &wire.to] {
            if let End::Port { key } = end {
                target.ports.insert(key.clone(), interconnections.ports[key].clone());
            }
        }
        target.wires.insert(name.clone(), wire.clone());
        if let Some(route) = interconnections.routes.get(name) {
            target.routes.insert(name.clone(), route.clone());
        }
    }
    [junctions, signals, supply, control]
}

/// Supply and control: every accepted circuit outside the zone, in instantiation order.
pub fn supply_and_control() -> Vec<Template> {
    let by_name: BTreeMap<String, Template> = circuits().into_iter().map(|t| (t.name.clone(), t)).collect();
    let [_, _, supply, control_signals] = partition();
    vec![
        supply,
        by_name["example.conveyor_control"].clone(),
        by_name["example.conveyor_safety"].clone(),
        by_name["example.conveyor_operator"].clone(),
        control_signals,
    ]
}

fn quantity(value: f64, unit: &str) -> serde_json::Value {
    json!({"type":"quantity","value":value,"unit":unit})
}

/// The `example.conveyor_zone@1` module with its four pinned templates.
pub fn module() -> Resolved {
    let by_name: BTreeMap<String, Template> = circuits().into_iter().map(|t| (t.name.clone(), t)).collect();
    let [junctions, signals, _, _] = partition();
    let drive = by_name["example.conveyor_drive"].clone();
    let sensors = by_name["example.conveyor_sensors"].clone();
    let interface = |name: &str| json!({"type":"interface","name":name});
    let junction = |node: &str| json!({"type":"node","circuit":"junctions","node":node});
    let terminal = |circuit: &str, device: &str, t: &str| json!({"type":"terminal","circuit":circuit,"device":device,"terminal":t});
    let mut drive_ports = serde_json::Map::new();
    for (port, binding) in [
        ("node_01", interface("q_rev_safe")),
        ("node_03", interface("q_fwd_safe")),
        ("node_06", interface("pe")),
        ("node_08", interface("l_plus_protector")),
        ("node_17", interface("m")),
        ("node_21", interface("l1")),
        ("node_26", interface("l_plus_contactors")),
    ] {
        drive_ports.insert(port.into(), binding);
    }
    for node in ZONE_JUNCTIONS {
        drive_ports.insert(node.into(), junction(node));
    }
    let text = |t: &str| json!({"type":"fixed","value":{"type":"text","text":t}});
    let count = |n: u32| json!({"type":"fixed","value":{"type":"count","value":n}});
    let flag = |b: bool| json!({"type":"fixed","value":{"type":"boolean","value":b}});
    let fixed_quantity = |v: f64, u: &str| json!({"type":"fixed","value":{"type":"quantity","value":v,"unit":u}});
    let parameter = |n: &str| json!({"type":"parameter","name":n});
    let sensor = |description: &str| {
        json!({"kind":"sensor","section":"sensors","description":description,"parameters":{
            "sensing_method": text("photoelectric"), "output_type": parameter("sensor_output"), "contact": text("NO"),
            "supply_voltage": fixed_quantity(24.0, "V"), "supply_current_type": text("DC"), "connector": text("M12")
        }})
    };
    let definition = json!({
        "name": "example.conveyor_zone",
        "revision": 1,
        "title": "Conveyor zone",
        "description": "One conveyor zone of the accepted conveyor: reversing drive with motor protection, infeed and outfeed sensors, the zone's junctions and its signals to supply and PLC.",
        "parameters": {
            "motor_power": {"default": quantity(0.55, "kW"), "minimum": 0.0, "description": "Motor rated power (requirement R4)"},
            "motor_rated_voltage": {"default": quantity(400.0, "V"), "minimum": 0.0, "description": "Motor rated voltage"},
            "motor_rated_current": {"default": quantity(1.5, "A"), "minimum": 0.0, "description": "Motor rated current; the protection requirement derives from it"},
            "sensor_output": {"default": {"type":"choice","value":"PNP"}, "choices": ["PNP", "NPN"], "description": "Sensor output type"}
        },
        "interfaces": {
            "l1": {"kind":"node","description":"Phase after the main switch (-Q0:2 in the reference), junction node_21"},
            "l2": {"kind":"terminal","description":"Main switch output (-Q0:4 in the reference)"},
            "l3": {"kind":"terminal","description":"Main switch output (-Q0:6 in the reference)"},
            "pe": {"kind":"node","description":"Protective earth potential PE"},
            "m": {"kind":"node","description":"0 V potential M"},
            "l_plus_protector": {"kind":"node","description":"24 V DC (L+) for the motor protector's auxiliary contact, junction node_08"},
            "l_plus_contactors": {"kind":"node","description":"24 V DC (L+) for the contactors' feedback contacts, junction node_26"},
            "l_plus_sensors_1": {"kind":"node","description":"24 V DC (L+) for the sensors, junction node_15"},
            "l_plus_sensors_2": {"kind":"node","description":"24 V DC (L+) for the sensors, junction node_25"},
            "m_sensors": {"kind":"node","description":"0 V (M) for the sensors, junction node_23"},
            "q_fwd_safe": {"kind":"node","description":"Safety-switched forward command Q-FWD-SAFE"},
            "q_rev_safe": {"kind":"node","description":"Safety-switched reverse command Q-REV-SAFE"},
            "plc_forward_on": {"kind":"terminal","description":"PLC input: forward contactor on (I0.7 in the reference)"},
            "plc_reverse_on": {"kind":"terminal","description":"PLC input: reverse contactor on (I1.0 in the reference)"},
            "plc_protector_ok": {"kind":"terminal","description":"PLC input: motor protector OK (I0.5 in the reference)"},
            "plc_infeed": {"kind":"terminal","description":"PLC input: infeed sensor (I0.3 in the reference)"},
            "plc_outfeed": {"kind":"terminal","description":"PLC input: outfeed sensor (I0.4 in the reference)"}
        },
        "sections": {
            "drive": {"name":"DRV","description":"Zone drive"},
            "sensors": {"name":"SNS","description":"Zone sensors"}
        },
        "requirements": {
            "motor": {"kind":"motor","section":"drive","description":"Conveyor motor","parameters":{
                "power": parameter("motor_power"), "rated_voltage": parameter("motor_rated_voltage"),
                "current_type": text("AC"), "phases": count(3), "rated_current": parameter("motor_rated_current"),
                "poles": count(4), "reversing": flag(true), "starting": text("direct_on_line")
            }},
            "motor_protection": {"kind":"protectionDevice","section":"drive","description":"Motor protection","parameters":{
                "motor_current": {"type":"derived","requirement":"motor","parameter":"rated_current"},
                "auxiliary_contact": flag(true)
            }},
            "sensor_b1": sensor("Sensor B1"),
            "sensor_b2": sensor("Sensor B2")
        },
        "circuits": {
            "junctions": {"template": TemplateRef::to(&junctions).unwrap(), "section": "drive"},
            "drive": {"template": TemplateRef::to(&drive).unwrap(), "section": "drive", "ports": drive_ports,
                "requirements": {"M1": "motor", "Q1": "motor_protection"}},
            "sensors": {"template": TemplateRef::to(&sensors).unwrap(), "section": "sensors", "ports": {
                "node_15": interface("l_plus_sensors_1"), "node_23": interface("m_sensors"), "node_25": interface("l_plus_sensors_2")
            }, "requirements": {"B1": "sensor_b1", "B2": "sensor_b2"}},
            "signals": {"template": TemplateRef::to(&signals).unwrap(), "ports": {
                "Q0_t02": interface("l2"), "Q0_t05": interface("l3"),
                "Q1_t04": terminal("drive","Q1","t04"), "Q1_t05": terminal("drive","Q1","t05"), "Q1_t07": terminal("drive","Q1","t07"),
                "K1_t03": terminal("drive","K1","t03"), "K2_t11": terminal("drive","K2","t11"),
                "X3_t01": terminal("sensors","X3","t01"), "X3_t02": terminal("sensors","X3","t02"),
                "A1_t07": interface("plc_forward_on"), "A1_t08": interface("plc_infeed"), "A1_t10": interface("plc_reverse_on"),
                "A1_t12": interface("plc_protector_ok"), "A1_t13": interface("plc_outfeed")
            }}
        }
    });
    let templates = [junctions, drive, sensors, signals].into_iter().map(|t| (key(&t), t)).collect();
    Resolved { definition: serde_json::from_value(definition).unwrap(), templates }
}

/// A synthetic five-input expansion card for a second zone (test data, no product): its
/// channels take the next free addresses when instantiated.
pub fn io_card() -> Template {
    let symbols = ["Zone2_Forward_On", "Zone2_Reverse_On", "Zone2_Protector_OK", "Zone2_Infeed", "Zone2_Outfeed"];
    let terminals: serde_json::Map<String, serde_json::Value> = (1..=5)
        .map(|n| {
            let channel = json!({"kind":"DigitalIn","address":"","symbol":symbols[n - 1]});
            (format!("t{n:02}"), json!({"designation": format!("{n}"), "channel": channel}))
        })
        .collect();
    // One PLC input symbol per channel, so the channels are drawn when generated (M13).
    let symbol = ecad_model::library::iec().into_iter().find(|d| d.id.0 == "iec.plc_di").unwrap();
    let drawings: serde_json::Map<String, serde_json::Value> = (1..=5)
        .map(|n| {
            let point = json!({"type":"terminal","device":"A","terminal":format!("t{n:02}")});
            (format!("d{n}"), json!({"symbol":"iec.plc_di","at":{"x":40.0 * n as f64,"y":60.0},"points":{"1":point}}))
        })
        .collect();
    serde_json::from_value(json!({
        "name":"example.zone_io","revision":1,"title":"Zone input card (synthetic)",
        "devices":{"A":{"role":"io","tag_prefix":"-A","product_class":"plc_io","description":"Zone inputs","terminals":terminals}},
        "drawings": drawings,
        "symbols": {"iec.plc_di": symbol}
    }))
    .unwrap()
}

/// The committed fixtures, checked against the derivation (or rewritten on request).
pub fn fixture() -> (Resolved, Vec<Template>) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let (zone, rest) = (module(), supply_and_control());
    if std::env::var_os("ECAD_UPDATE_FIXTURES").is_some() {
        let write = |name: &str, value: String| std::fs::write(dir.join(name), value + "\n").unwrap();
        write("conveyor-zone-module.json", serde_json::to_string_pretty(&zone).unwrap());
        write("conveyor-supply-control.json", serde_json::to_string_pretty(&rest).unwrap());
    }
    let committed: Resolved =
        serde_json::from_str(&std::fs::read_to_string(dir.join("conveyor-zone-module.json")).unwrap()).unwrap();
    let committed_rest: Vec<Template> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("conveyor-supply-control.json")).unwrap()).unwrap();
    assert_eq!(committed, zone, "conveyor-zone-module.json is the derivation (ECAD_UPDATE_FIXTURES=1)");
    assert_eq!(committed_rest, rest, "conveyor-supply-control.json is the derivation");
    (zone, rest)
}
