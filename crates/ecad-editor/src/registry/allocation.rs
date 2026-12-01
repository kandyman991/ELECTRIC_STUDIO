//! Reviewed engineering-only resource allocation on existing equipment.
use super::{Arg, Class, Def, Kind, Lowered, opt, req, s, text};
use ecad_model::connectivity::{Bridge, GroupId};
use ecad_model::{ChannelData, Command, Identifier, IoKind, Project, TerminalEntry, TerminalId};
use serde_json::{Value, json};
use uuid::Uuid;

const YES_NO: Kind = Kind::OneOf(&["yes", "no"]);

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "allocate_terminal_group",
        title: "Allocate undrawn terminal group",
        description: "Add a two-sided bridged feed-through terminal to an existing strip. Does not draw or renumber anything. A reserved designation requires explicit consumption.",
        class: Class::Global,
        args: &[
            text("strip", "Existing terminal strip designation or ID"),
            text("id", "Stable UUID for the new group and first point"),
            opt("designation", "Specific terminal number; omit for next free slot"),
            Arg {
                name: "consume_reserved",
                kind: YES_NO,
                required: true,
                description: "Consume the explicitly reserved terminal number",
            },
        ],
        mcp: true,
    },
    Def {
        name: "allocate_plc_channel",
        title: "Allocate undrawn PLC channel",
        description: "Add a channel to an existing PLC card without drawing. Explicitly consume a reserved address if needed; requirement capacity reservations must also be respected.",
        class: Class::Global,
        args: &[
            text("card", "Existing PLC card designation or ID"),
            text("id", "Stable UUID of the new terminal and group"),
            Arg {
                name: "kind",
                kind: Kind::OneOf(&["DI", "DO", "AI", "AO"]),
                required: true,
                description: "PLC channel kind",
            },
            text("address", "PLC I/O address"),
            opt("symbol", "PLC tag"),
            opt("comment", "PLC comment"),
            Arg {
                name: "consume_reserved",
                kind: YES_NO,
                required: true,
                description: "Consume the explicitly reserved address",
            },
        ],
        mcp: true,
    },
];

pub(super) fn lower(p: &Project, name: &str, args: &Value) -> Result<Lowered, String> {
    let plc = name == "allocate_plc_channel";
    let device = super::find_device(p, req(args, if plc { "card" } else { "strip" })?)?;
    let id = Uuid::parse_str(req(args, "id")?).map_err(|_| "id must be a UUID")?;
    if id.is_nil() || p.terminals.values().any(|t| t.id.0 == id || t.group.0 == id) {
        return Err("terminal/group UUID is already in use or nil".into());
    }
    let existing = p.terminals.values().filter(|t| t.device == device);
    if plc {
        if !existing.clone().any(|t| t.channel.is_some()) {
            return Err("the selected device has no PLC channels".into());
        }
    } else if (p.functions_of(device).next().is_some()
        && !p.functions_of(device).any(|f| matches!(p.role(f.id), Ok(ecad_model::Role::Terminal))))
        || !existing.clone().any(|t| {
            t.channel.is_none()
                && p.bridges.iter().any(|b| {
                    let other = if b.a == t.id {
                        b.b
                    } else if b.b == t.id {
                        b.a
                    } else {
                        return false;
                    };
                    p.terminals
                        .get(&other)
                        .is_some_and(|o| o.device == device && o.group == t.group && o.channel.is_none())
                })
        })
    {
        return Err("the selected device has no bridged terminal groups".into());
    }
    let mut commands = Vec::new();
    let (designation, channel, reservation) = if plc {
        let kind = match req(args, "kind")? {
            "DI" => IoKind::DigitalIn,
            "DO" => IoKind::DigitalOut,
            "AI" => IoKind::AnalogIn,
            "AO" => IoKind::AnalogOut,
            _ => return Err("unknown PLC channel kind".into()),
        };
        // Do not infer an unsupported I/O kind merely from a free address.
        if !existing.clone().any(|t| t.channel.as_ref().is_some_and(|c| c.kind == kind)) {
            return Err(
                "the card has no existing channel of this kind; physical compatibility is not established".into()
            );
        }
        let address = ecad_model::plc_address::canonical(req(args, "address")?).ok_or("invalid PLC address")?;
        if !ecad_model::plc_address::fits(kind, &address) {
            return Err("address does not match PLC channel kind".into());
        }
        // A selected product's known per-kind capacity also applies when no
        // requirement reservations remain. The model enforces the reserved
        // capacity and numbered slot checks when adding the terminal below.
        if let Some(key) = match kind {
            IoKind::DigitalIn => Some("digital_inputs"),
            IoKind::DigitalOut => Some("digital_outputs"),
            _ => None,
        } && let Some(part) = p
            .device(device)
            .ok()
            .and_then(|d| d.selection.as_ref())
            .and_then(|selection| p.parts.get(&selection.product))
            && let Some(spec) = part.spec(key)
        {
            use ecad_model::product::SpecValue;
            let Some(SpecValue::Quantity { value, unit }) = &spec.value else {
                return Err("selected PLC has invalid rated capacity".into());
            };
            if spec.unknown || unit != "1" || !value.is_finite() || *value < 0.0 || value.fract() != 0.0 {
                return Err("selected PLC has invalid rated capacity".into());
            }
            let used = existing.clone().filter(|t| t.channel.as_ref().is_some_and(|c| c.kind == kind)).count();
            if used as f64 >= *value {
                return Err("selected PLC has no remaining rated channels of this kind".into());
            }
        }
        let designation = p.allocate_channel(device).map_err(|e| e.to_string())?;
        let reservation = Identifier::Address { address: address.clone() };
        (
            designation,
            Some(ChannelData {
                kind,
                address,
                symbol: s(args, "symbol").unwrap_or_default().into(),
                comment: s(args, "comment").unwrap_or_default().into(),
            }),
            reservation,
        )
    } else {
        let designation = match s(args, "designation") {
            Some(value) => {
                let number = value.parse::<u64>().map_err(|_| "terminal designation must be a positive integer")?;
                if number == 0 || number.to_string() != value {
                    return Err("terminal designation must be a canonical positive integer".into());
                }
                value.to_owned()
            }
            None => p.allocate_terminal_number(device).map_err(|e| e.to_string())?,
        };
        let reservation = Identifier::Terminal { device, designation: designation.clone() };
        (designation, None, reservation)
    };
    if existing.clone().any(|t| t.designation == designation) {
        return Err("terminal designation already in use".into());
    }
    let consume = req(args, "consume_reserved")? == "yes";
    if consume != p.numbering.reserved.contains_key(&reservation) {
        return Err("reservation consumption must explicitly match an existing reservation".into());
    }
    if consume {
        commands.push(Command::Unreserve(vec![reservation]));
    }
    let first = TerminalId(id);
    let mut ids = vec![first];
    commands.push(Command::AddTerminal(TerminalEntry {
        id: first,
        device,
        group: GroupId(id),
        designation: designation.clone(),
        point: "1".into(),
        channel,
        unreconciled: false,
    }));
    if !plc {
        let second = TerminalId(Uuid::new_v5(&id, b"terminal-point-2"));
        if p.terminals.values().any(|t| t.id == second || t.group.0 == second.0) {
            return Err("second terminal UUID already in use".into());
        }
        ids.push(second);
        commands.push(Command::AddTerminal(TerminalEntry {
            id: second,
            device,
            group: GroupId(id),
            designation: designation.clone(),
            point: "2".into(),
            channel: None,
            unreconciled: false,
        }));
        commands.push(Command::AddBridge(Bridge::new(first, second)));
    }
    let mut scratch = p.clone();
    scratch.apply(Command::Batch(commands.clone())).map_err(|e| e.to_string())?;
    Ok(Lowered {
        label: if plc { "Allocate PLC channel" } else { "Allocate terminal group" }.into(),
        result: json!({"device":device, "designation":designation, "terminals":ids}),
        commands,
    })
}
