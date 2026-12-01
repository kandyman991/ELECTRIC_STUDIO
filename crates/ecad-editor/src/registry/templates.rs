use super::{Arg, Class, Def, Kind, opt, req, s, text};
use ecad_model::Project;
use ecad_model::templates::{Configuration, Template, instantiate, standard};
use serde_json::{Value, json};
use uuid::Uuid;

const REQUEST: &str = r#"{
    "type": "object",
    "properties": {
        "builtin": {"type": "string"},
        "revision": {"type": "integer"},
        "template": {"type": "object", "additionalProperties": {}},
        "configuration": {"type": "object", "additionalProperties": {}},
        "id": {"type": "string"}
    }
}"#;

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "list_circuit_templates",
        title: "List built-in circuit templates",
        description: "List the names, revisions and titles available for circuit instantiation.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "get_circuit_template",
        title: "Read a built-in circuit template",
        description: "Read the pinned definition, typed parameters and ports of a built-in circuit.",
        class: Class::Query,
        args: &[text("name", "Namespaced circuit name")],
        mcp: true,
    },
    Def {
        name: "list_circuit_instances",
        title: "List circuit template instances",
        description: "List instances with their revision, digest and identity. Paginate with the last instance UUID.",
        class: Class::Query,
        args: &[opt("after", "Show instances after this UUID")],
        mcp: true,
    },
    Def {
        name: "instantiate_circuit",
        title: "Instantiate a circuit template",
        description: "Create undrawn equipment and connectivity. Bind every active port to an existing terminal or node by ID.",
        class: Class::Edit,
        args: &[Arg {
            name: "record",
            kind: Kind::Structured(REQUEST),
            required: true,
            description: "Supply a builtin and revision or a complete template definition, with configuration and optional instance UUID.",
        }],
        mcp: true,
    },
];

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    builtin: Option<String>,
    revision: Option<u32>,
    template: Option<Template>,
    #[serde(default)]
    configuration: Configuration,
    id: Option<Uuid>,
}

pub(super) fn query(project: &Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_circuit_templates" => {
            let entries = standard::NAMES
                .iter()
                .map(|name| {
                    standard::get(name, 1)
                        .map(|t| json!({"name": t.name, "revision": t.revision, "title": t.title}))
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!(entries))
        }
        "get_circuit_template" => {
            let template = standard::get(req(args, "name")?, 1).map_err(|e| e.to_string())?;
            serde_json::to_value(template).map_err(|e| e.to_string())
        }
        "list_circuit_instances" => {
            let start = s(args, "after").map(Uuid::parse_str).transpose().map_err(|e| e.to_string())?;
            let mut rows =
                project.template_instances.values().filter(|instance| start.is_none_or(|id| instance.id > id));
            let entries: Vec<_> = rows
                .by_ref()
                .take(100)
                .map(|instance| {
                    json!({
                        "id": instance.id,
                        "name": instance.template.name,
                        "revision": instance.template.revision,
                        "digest": instance.digest,
                    })
                })
                .collect();
            let next = rows.next().and_then(|_| entries.last()).and_then(|row| row.get("id"));
            Ok(json!({ "instances": entries, "next": next }))
        }
        _ => Err(format!("unknown circuit query {name}")),
    }
}

pub(super) fn lower(project: &Project, args: &Value) -> Result<super::Lowered, String> {
    let request: Request = serde_json::from_value(args["record"].clone()).map_err(|e| e.to_string())?;
    let template = match (request.builtin, request.revision, request.template) {
        (Some(name), Some(revision), None) => standard::get(&name, revision).map_err(|e| e.to_string())?,
        (None, None, Some(template)) => template,
        _ => return Err("supply a builtin and its revision, or one complete template".into()),
    };
    let (command, instance) =
        instantiate(project, template, request.id.unwrap_or_else(Uuid::new_v4), request.configuration)
            .map_err(|e| e.to_string())?;
    Ok(super::Lowered {
        label: format!("Instantiate {}", instance.template.title),
        commands: vec![command],
        result: json!({ "id": instance.id, "template": instance.template.name, "revision": instance.template.revision, "digest": instance.digest }),
    })
}
