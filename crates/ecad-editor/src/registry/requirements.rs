use super::{Arg, Class, Def, Kind, num_opt, opt, req, s, text};
use crate::library::Context;
use ecad_model::product::{Origin, Provenance};
use ecad_model::requirements::{ParameterRef, PlcReservations, Requirement, RequirementId};
use ecad_model::{Command, Project};
use serde_json::{Value, json};

const RECORD: &str = r#"{
    "type": "object",
    "required": ["kind", "section", "quantity"],
    "properties": {
        "id": {"type": "string"},
        "kind": {"type": "string", "enum": ["motor", "sensor", "valve", "actuator", "operatorDevice",
            "powerSupply", "plc", "remoteIo", "drive", "protectionDevice", "safetyEquipment", "generic"]},
        "section": {"type": "string"},
        "location": {"type": "string"},
        "description": {"type": "string"},
        "quantity": {"type": "integer"},
        "etim_class": {"type": "string"},
        "parameters": {
            "type": "object", "additionalProperties": {
                "type": "object", "properties": {
                    "value": {"anyOf": [
                        {"type": "object", "required": ["type", "value", "unit"], "properties": {
                            "type": {"type": "string", "enum": ["quantity"]}, "value": {"type": "number"},
                            "unit": {"type": "string"}}},
                        {"type": "object", "required": ["type", "value"], "properties": {
                            "type": {"type": "string", "enum": ["count"]}, "value": {"type": "integer"}}},
                        {"type": "object", "required": ["type", "value"], "properties": {
                            "type": {"type": "string", "enum": ["boolean"]}, "value": {"type": "boolean"}}},
                        {"type": "object", "required": ["type", "text"], "properties": {
                            "type": {"type": "string", "enum": ["text"]}, "text": {"type": "string"}}}
                    ]},
                    "derived_from": {
                        "type": "object", "required": ["requirement", "parameter"], "properties": {
                            "requirement": {"type": "string"}, "parameter": {"type": "string"}
                        }
                    },
                    "etim_feature": {"type": "string"}
                }
            }
        }
    }
}"#;

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "put_requirement",
        title: "Save equipment requirement",
        description: "Add or update a requirement by UUID. Section and location use UUIDs. Values are typed JSON. A parameter can reference another requirement parameter.",
        class: Class::Edit,
        args: &[Arg {
            name: "record",
            kind: Kind::Structured(RECORD),
            required: true,
            description: "The complete requirement. Provenance and verification are managed by Electric Studio.",
        }],
        mcp: true,
    },
    Def {
        name: "remove_requirement",
        title: "Remove equipment requirement",
        description: "Remove an equipment requirement after clearing its device links and dependencies.",
        class: Class::Edit,
        args: &[text("requirement", "Requirement UUID")],
        mcp: true,
    },
    Def {
        name: "link_requirement",
        title: "Link equipment requirement",
        description: "Link a device to a requirement or clear its current link.",
        class: Class::Edit,
        args: &[text("device", "Device designation or UUID"), opt("requirement", "Requirement UUID. Omit to unlink")],
        mcp: true,
    },
    Def {
        name: "reserve_requirement_io",
        title: "Reserve requirement PLC capacity",
        description: "Set the counts of additional digital channels kept free on a linked PLC or remote I/O device.",
        class: Class::Edit,
        args: &[
            text("device", "Device designation or UUID"),
            super::number("digital_inputs", "Number of reserved digital inputs"),
            super::number("digital_outputs", "Number of reserved digital outputs"),
        ],
        mcp: true,
    },
    Def {
        name: "verify_requirement",
        title: "Verify requirement parameter",
        description: "Record the desktop engineer's verification of the exact parameter and dependency inputs.",
        class: Class::Verify,
        args: &[
            text("requirement", "Requirement UUID"),
            text("parameter", "Parameter key"),
            opt("note", "Verification note"),
        ],
        mcp: false,
    },
];

pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

fn id(value: &str) -> Result<RequirementId, String> {
    uuid::Uuid::parse_str(value).map(RequirementId).map_err(|_| "requirement must be a UUID".into())
}

pub(super) fn command(ctx: &Context, p: &Project, name: &str, args: &Value) -> Result<(Command, Value), String> {
    let command = match name {
        "put_requirement" => {
            let mut input = args["record"].clone();
            if input.get("id").is_none() {
                if !ctx.person {
                    return Err("a proposal must supply a stable requirement UUID".into());
                }
                input["id"] = json!(RequirementId::new());
            }
            let mut record: Requirement = serde_json::from_value(input).map_err(|e| e.to_string())?;
            let old = p.requirements.items.get(&record.id);
            for (key, parameter) in &mut record.parameters {
                let previous = old.and_then(|r| r.parameters.get(key));
                parameter.provenance = if let Some(previous) = previous.filter(|previous| {
                    previous.value == parameter.value
                        && previous.derived_from == parameter.derived_from
                        && previous.etim_feature == parameter.etim_feature
                }) {
                    previous.provenance.clone()
                } else {
                    let origin = if parameter.derived_from.is_some() {
                        Origin::Derived
                    } else if ctx.person {
                        Origin::Entered
                    } else {
                        Origin::Suggested
                    };
                    Some(Provenance::new(origin, &ctx.actor, "", &ctx.at))
                };
            }
            Command::PutRequirement(record)
        }
        "remove_requirement" => Command::RemoveRequirement(id(req(args, "requirement")?)?),
        "link_requirement" => Command::LinkRequirement {
            device: super::find_device(p, req(args, "device")?)?,
            requirement: s(args, "requirement").map(id).transpose()?,
        },
        "reserve_requirement_io" => {
            let count = |key| -> Result<u32, String> {
                let value = num_opt(args, key)?.ok_or_else(|| format!("{key} is required"))?;
                u32::try_from(value).map_err(|_| format!("{key} is too large"))
            };
            let slots = PlcReservations {
                digital_inputs: count("digital_inputs")?,
                digital_outputs: count("digital_outputs")?,
            };
            Command::ReserveRequirementIo {
                device: super::find_device(p, req(args, "device")?)?,
                slots: (slots != PlcReservations::default()).then_some(slots),
            }
        }
        "verify_requirement" => {
            if !ctx.person {
                return Err("only a person in the desktop app can verify a requirement".into());
            }
            let reference = ParameterRef {
                requirement: id(req(args, "requirement")?)?,
                parameter: req(args, "parameter")?.to_owned(),
            };
            let resolved = p.requirements.resolve(&reference).map_err(|e| e.to_string())?;
            let summary = format!(
                "Verify {} at {}",
                reference.parameter,
                serde_json::to_string(&resolved.value).map_err(|e| e.to_string())?
            );
            return Ok((
                Command::VerifyRequirementParameter {
                    reference,
                    by: ctx.actor.clone(),
                    on: ctx.at.clone(),
                    note: s(args, "note").unwrap_or("").into(),
                },
                json!({ "issues": [summary] }),
            ));
        }
        _ => return Err(format!("unknown equipment requirement operation `{name}`")),
    };
    Ok((command, json!({})))
}
