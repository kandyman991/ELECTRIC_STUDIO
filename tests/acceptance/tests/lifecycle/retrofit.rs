use ecad_editor::change::OpCall;
use ecad_editor::registry;
use ecad_model::numbering::Record;
use ecad_model::requirements::RequirementKind;
use ecad_model::templates::{
    CableDefinition, Configuration, Drawing, End, Instance, LocalCore, Parameter, Port, PortKind, RequirementDraft,
    Template, Value, standard,
};
use ecad_model::{
    Command, DeviceId, Endpoint, Identifier, IoKind, Point, Project, Rotation, SectionId, SymbolId, TerminalId,
};
use serde_json::{Value as Json, json};

pub const ADDRESSES: [&str; 3] = ["Q2.0", "I2.0", "I2.1"];

pub fn reservations() -> Vec<Record> {
    ADDRESSES
        .into_iter()
        .map(|address| Record {
            id: Identifier::Address { address: address.into() },
            note: "Conveyor extension".into(),
        })
        .collect()
}

fn port(key: &str) -> End {
    End::Port { key: key.into() }
}

fn bind_terminal(template: &mut Template, configuration: &mut Configuration, key: &str, id: TerminalId) {
    template.ports.insert(key.into(), Port { kind: PortKind::Terminal, option: None });
    configuration.ports.insert(key.into(), Endpoint::Terminal(id));
}

fn supply(project: &Project, pairs: &[(&str, &str)], section: SectionId) -> Configuration {
    let ports = pairs
        .iter()
        .map(|&(key, name)| {
            let node = project.nodes.values().find(|node| node.name == name).unwrap();
            (key.into(), Endpoint::Node(node.id))
        })
        .collect();
    Configuration { section: Some(section), ports, ..Default::default() }
}

fn drawing(template: &mut Template, key: &str, symbol: &str, at: Point, rotation: Rotation, points: &[(&str, &str)]) {
    let symbol_id = SymbolId::new(symbol);
    let definition = ecad_model::library::iec().into_iter().find(|definition| definition.id == symbol_id).unwrap();
    template.symbols.insert(symbol.into(), definition);
    template.drawings.insert(
        key.into(),
        Drawing {
            symbol: symbol_id,
            at,
            rotation,
            mirrored: false,
            option: None,
            points: points.iter().map(|&(point, key)| (point.into(), port(key))).collect(),
        },
    );
}

/// Assemble the exact registry call list using a disposable planning copy. Only
/// the eventual prepared/approved change set writes the working project.
pub fn operation(project: &mut Project, ops: &mut Vec<OpCall>, op: &str, args: Json) -> Json {
    let lowered = registry::lower(project, op, &args).unwrap_or_else(|e| panic!("{op}: {e}"));
    project.apply(Command::Batch(lowered.commands)).unwrap();
    ops.push(OpCall { op: op.into(), args });
    lowered.result
}

fn channel(project: &mut Project, ops: &mut Vec<OpCall>, slot: usize, kind: IoKind, symbol: &str) -> TerminalId {
    let id = TerminalId(DeviceId::from_u128(0x1400 + slot as u128).0);
    let result = operation(
        project,
        ops,
        "allocate_plc_channel",
        json!({
            "card":"-A1", "id":id, "kind":kind.short(), "address":ADDRESSES[slot],
            "symbol":symbol, "consume_reserved":"yes"
        }),
    );
    assert_eq!(result["terminals"], json!([id]));
    id
}

fn strip(project: &mut Project, ops: &mut Vec<OpCall>, tag: &str, slot: usize) -> [TerminalId; 2] {
    let result = operation(
        project,
        ops,
        "allocate_terminal_group",
        json!({
            "strip":tag, "id":TerminalId(DeviceId::from_u128(0x1500 + slot as u128).0), "consume_reserved":"no"
        }),
    );
    serde_json::from_value(result["terminals"].clone()).unwrap()
}

fn cable(template: &mut Template, keys: &[&str]) {
    template.cables.insert(
        "field".into(),
        CableDefinition {
            kind: "Field cable".into(),
            cores: keys.len().try_into().unwrap(),
            shielded: false,
            option: None,
        },
    );
    for (index, key) in keys.iter().enumerate() {
        template.wires.get_mut(*key).unwrap().cable_core =
            Some(LocalCore { cable: "field".into(), core: (index + 1).to_string() });
    }
}

fn add(
    project: &mut Project,
    ops: &mut Vec<OpCall>,
    template: Template,
    configuration: Configuration,
    id: u128,
) -> Instance {
    let id = DeviceId::from_u128(id).0;
    operation(
        project,
        ops,
        "instantiate_circuit",
        json!({
            "record":{"id":id,"template":template,"configuration":configuration}
        }),
    );
    project.template_instances[&id].clone()
}

pub fn equip(project: &mut Project, ops: &mut Vec<OpCall>, section: SectionId) -> [Instance; 3] {
    let mut template = standard::get("iec.dol", 1).unwrap();
    template.name = "example.retrofit_drive".into();
    for (name, default) in [
        ("rated_voltage", Value::Quantity { value: 400.0, unit: "V".into() }),
        ("rated_current", Value::Quantity { value: 1.5, unit: "A".into() }),
        ("current_type", Value::Text { value: "AC".into() }),
        ("phases", Value::Count { value: 3 }),
        ("poles", Value::Count { value: 4 }),
        ("reversing", Value::Boolean { value: false }),
        ("starting", Value::Text { value: "direct_on_line".into() }),
    ] {
        template.parameters.insert(name.into(), Parameter { default, choices: Vec::new() });
    }
    template.devices.get_mut("motor").unwrap().requirement = Some(RequirementDraft {
        kind: RequirementKind::Motor,
        parameters: template.parameters.keys().map(|name| (name.clone(), name.clone())).collect(),
    });
    let mut configuration =
        supply(project, &[("L1", "L1"), ("L2", "L2"), ("L3", "L3"), ("PE", "PE"), ("M", "M")], section);
    let output = channel(project, ops, 0, IoKind::DigitalOut, "Conveyor2_Run");
    bind_terminal(&mut template, &mut configuration, "forward_command", output);
    drawing(&mut template, "output", "iec.plc_do", Point::new(72.0, 40.0), Rotation::R0, &[("1", "forward_command")]);
    let [to_motor, to_bus] = strip(project, ops, "-X2", 0);
    bind_terminal(&mut template, &mut configuration, "pe_motor", to_motor);
    bind_terminal(&mut template, &mut configuration, "pe_bus", to_bus);
    drawing(
        &mut template,
        "pe_terminal",
        "iec.terminal",
        Point::new(44.0, -8.0),
        Rotation::R90,
        &[("1", "pe_motor"), ("2", "pe_bus")],
    );
    let original = template.wires["w001"].clone();
    template.wires.get_mut("w001").unwrap().to = port("pe_bus");
    template.wires.insert("w013".into(), ecad_model::templates::Conductor { from: port("pe_motor"), ..original });
    cable(&mut template, &["w006", "w009", "w012", "w013"]);
    let drive = add(project, ops, template, configuration, 130);

    let mut sensor = |slot: usize, name: &str| {
        let mut template = standard::get("iec.sensor", 1).unwrap();
        template.name = "example.retrofit_sensor".into();
        for (key, default) in [
            ("sensing_method", Value::Text { value: "photoelectric".into() }),
            ("output_type", Value::Text { value: "PNP".into() }),
            ("contact", Value::Text { value: "NO".into() }),
            ("supply_voltage", Value::Quantity { value: 24.0, unit: "V".into() }),
            ("supply_current_type", Value::Text { value: "DC".into() }),
            ("connector", Value::Text { value: "M12".into() }),
        ] {
            template.parameters.insert(key.into(), Parameter { default, choices: Vec::new() });
        }
        let equipment = template.devices.get_mut("sensor").unwrap();
        equipment.description = "Photoelectric sensor".into();
        equipment.requirement = Some(RequirementDraft {
            kind: RequirementKind::Sensor,
            parameters: template.parameters.keys().map(|name| (name.clone(), name.clone())).collect(),
        });
        let mut configuration = supply(project, &[("L_plus", "L+"), ("M", "M")], section);
        let input = channel(project, ops, slot, IoKind::DigitalIn, name);
        let [field, cabinet] = strip(project, ops, "-X3", slot);
        bind_terminal(&mut template, &mut configuration, "signal", field);
        bind_terminal(&mut template, &mut configuration, "cabinet", cabinet);
        bind_terminal(&mut template, &mut configuration, "input", input);
        drawing(
            &mut template,
            "terminal",
            "iec.terminal",
            Point::new(16.0, -48.0),
            Rotation::R0,
            &[("1", "signal"), ("2", "cabinet")],
        );
        drawing(&mut template, "input", "iec.plc_di", Point::new(16.0, -74.0), Rotation::R0, &[("1", "input")]);
        let signal = template.wires["w003"].clone();
        template.wires.insert(
            "w004".into(),
            ecad_model::templates::Conductor { from: port("cabinet"), to: port("input"), ..signal },
        );
        cable(&mut template, &["w001", "w002", "w003"]);
        add(project, ops, template, configuration, 130 + slot as u128)
    };
    [drive, sensor(1, "Conveyor2_Infeed"), sensor(2, "Conveyor2_Outfeed")]
}

/// Select independently specified synthetic commercial parts through the same
/// registry that the desktop, CLI and MCP expose, never raw replacement commands.
pub fn select(project: &mut Project, ops: &mut Vec<OpCall>, device: DeviceId, number: &str, specs: &str, id: u128) {
    use ecad_model::product::FunctionKind;
    let d = &project.devices[&device];
    let old = d.parts[0].product;
    let definition = d.selection.as_ref().and_then(|selection| selection.definition).unwrap_or(old);
    let old_part = &project.parts[&old];
    let functions = old_part
        .functions
        .iter()
        .map(|f| {
            let kind = match f.kind {
                FunctionKind::Coil => "coil",
                FunctionKind::NormallyOpen => "no",
                FunctionKind::NormallyClosed => "nc",
                FunctionKind::Changeover => "co",
                FunctionKind::MainPole => "main",
                FunctionKind::Protection => "protection",
                FunctionKind::PlcInput => "di",
                FunctionKind::PlcOutput => "do",
                FunctionKind::Supply => "supply",
                FunctionKind::Other => "other",
            };
            format!("{kind}:{}", f.terminals.join("-"))
        })
        .collect::<Vec<_>>()
        .join(" ");
    let args = json!({
        "kind":"commercial", "id":ecad_model::ProductId::from_u128(id),
        "number":number,"manufacturer":"Example","description":old_part.description,
        "class":old_part.class,"functions":functions,"specs":specs,
        "realises":format!("id:{}", definition.0)
    });
    operation(project, ops, "create_product", args);
    operation(
        project,
        ops,
        "replace_product",
        json!({
            "device":format!("id:{}",device.0),"product":number,"from":format!("id:{}",old.0)
        }),
    );
}

/// The second conveyor of the M13 retrofit, as reviewed operations: the section, the spare PLC
/// counts, the reserved I/O, the drive and two sensors, the derived protection requirement and
/// the product selections, then schematic generation for `=CONV2`. Shared by the M13 and M14
/// acceptance tests so both exercise exactly the same extension.
pub fn extension(project: &mut Project, ops: &mut Vec<OpCall>) -> [Instance; 3] {
    use ecad_model::requirements::RequirementId;
    let section = SectionId::from_u128(0x130);
    operation(project, ops, "add_section", json!({"designation":"=CONV2","id":section}));
    let plc_requirement = &project.requirements.items[&RequirementId::from_u128(3)];
    let mut updated = serde_json::to_value(plc_requirement).unwrap();
    // Only the remaining spare counts change; the original hardware stays untouched.
    updated["parameters"]["reserved_inputs"]["value"] = json!({"type":"count","value":2});
    updated["parameters"]["reserved_outputs"]["value"] = json!({"type":"count","value":1});
    for parameter in updated["parameters"].as_object_mut().unwrap().values_mut() {
        let p = parameter.as_object_mut().unwrap();
        p.remove("provenance");
        p.remove("verification");
    }
    operation(project, ops, "put_requirement", json!({"record":updated}));
    operation(project, ops, "reserve_requirement_io", json!({"device":"-A1","digital_inputs":2,"digital_outputs":1}));
    let [drive, first_sensor, second_sensor] = equip(project, ops, section);
    let motor = drive.device_id("motor");
    let protector = drive.device_id("protector");
    let motor_requirement = project.requirements.device_links[&motor];
    let protection_requirement = RequirementId::from_u128(112);
    operation(
        project,
        ops,
        "put_requirement",
        json!({"record":{
            "id":protection_requirement,"kind":"protectionDevice","section":section,
            "description":"Second conveyor motor protection","quantity":1,
            "parameters":{
                "motor_current":{"derived_from":{"requirement":motor_requirement,"parameter":"rated_current"}},
                "auxiliary_contact":{"value":{"type":"boolean","value":true}}
            }
        }}),
    );
    operation(
        project,
        ops,
        "link_requirement",
        json!({
            "device":format!("id:{}",protector.0),"requirement":protection_requirement
        }),
    );
    select(
        project,
        ops,
        motor,
        "EX-MOTOR-055",
        "power=0.55 kW rated_voltage=400 V rated_current=1.5 A current_type=AC phases=3 poles=4 reversing=false starting=direct_on_line",
        0x1600,
    );
    select(project, ops, protector, "EX-PROTECTOR-16", "trip_min=1.1 A trip_max=1.6 A auxiliary_contact=true", 0x1601);
    select(project, ops, drive.device_id("forward"), "EX-CONTACTOR-R", "", 0x1602);
    let sensor_specs = "sensing_method=photoelectric output_type=PNP contact=NO supply_voltage=24 V supply_current_type=DC connector=M12";
    select(project, ops, first_sensor.device_id("sensor"), "EX-PHOTOELECTRIC-R", sensor_specs, 0x1603);
    select(project, ops, second_sensor.device_id("sensor"), "EX-PHOTOELECTRIC-R2", sensor_specs, 0x1604);
    [drive, first_sensor, second_sensor]
}
