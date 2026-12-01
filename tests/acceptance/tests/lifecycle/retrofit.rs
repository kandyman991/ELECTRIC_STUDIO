use ecad_model::connectivity::{Bridge, GroupId};
use ecad_model::numbering::Record;
use ecad_model::requirements::RequirementKind;
use ecad_model::templates::{
    CableDefinition, Configuration, Drawing, End, Instance, LocalCore, Parameter, Port, PortKind, RequirementDraft,
    Template, Value, instantiate, standard,
};
use ecad_model::{
    ChannelData, Command, DeviceId, Endpoint, Identifier, IoKind, Point, Project, Rotation, SectionId, SymbolId,
    TerminalEntry, TerminalId,
};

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

fn device(project: &Project, tag: &str) -> DeviceId {
    ecad_editor::script::find_device(project, tag).unwrap()
}

fn channel(project: &mut Project, address: &str, kind: IoKind, symbol: &str) -> TerminalId {
    let card = device(project, "-A1");
    let id = TerminalId(DeviceId::new().0);
    let channel = TerminalEntry {
        id,
        device: card,
        group: GroupId(id.0),
        designation: project.allocate_channel(card).unwrap(),
        point: "1".into(),
        channel: Some(ChannelData { kind, address: address.into(), symbol: symbol.into(), comment: String::new() }),
        unreconciled: false,
    };
    assert!(project.apply(Command::AddTerminal(channel.clone())).is_err());
    project.apply(Command::Unreserve(vec![Identifier::Address { address: address.into() }])).unwrap();
    project.apply(Command::AddTerminal(channel)).unwrap();
    id
}

fn strip(project: &mut Project, tag: &str) -> [TerminalId; 2] {
    let device = device(project, tag);
    let designation = project.allocate_terminal_number(device).unwrap();
    let ids = [TerminalId(DeviceId::new().0), TerminalId(DeviceId::new().0)];
    let group = GroupId(ids[0].0);
    for (id, point) in ids.into_iter().zip(["1", "2"]) {
        project
            .apply(Command::AddTerminal(TerminalEntry {
                id,
                device,
                group,
                designation: designation.clone(),
                point: point.into(),
                channel: None,
                unreconciled: false,
            }))
            .unwrap();
    }
    project.apply(Command::AddBridge(Bridge::new(ids[0], ids[1]))).unwrap();
    ids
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

fn add(project: &mut Project, template: Template, configuration: Configuration, id: u128) -> Instance {
    let (commands, instance) = instantiate(project, template, DeviceId::from_u128(id).0, configuration).unwrap();
    project.apply(commands).unwrap();
    instance
}

pub fn equip(project: &mut Project, section: SectionId) -> [Instance; 3] {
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
    let output = channel(project, ADDRESSES[0], IoKind::DigitalOut, "Conveyor2_Run");
    bind_terminal(&mut template, &mut configuration, "forward_command", output);
    drawing(&mut template, "output", "iec.plc_do", Point::new(72.0, 40.0), Rotation::R0, &[("1", "forward_command")]);
    let [to_motor, to_bus] = strip(project, "-X2");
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
    let drive = add(project, template, configuration, 130);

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
        let input = channel(project, ADDRESSES[slot], IoKind::DigitalIn, name);
        let [field, cabinet] = strip(project, "-X3");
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
        add(project, template, configuration, 130 + slot as u128)
    };
    [drive, sensor(1, "Conveyor2_Infeed"), sensor(2, "Conveyor2_Outfeed")]
}
