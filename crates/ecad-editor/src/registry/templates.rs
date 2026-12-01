use super::{Arg, Class, Def, Kind, opt, req, s, text};
use ecad_model::templates::{Configuration, Template, instantiate, standard};
use ecad_model::{ConnectionId, FunctionId, Project};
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
    Def {
        name: "generate_circuit_schematic",
        title: "Generate a circuit schematic",
        description: "Preview new schematic pages for one pinned circuit instance or the instances in a functional section.",
        class: Class::Global,
        args: &[
            opt("instance", "Circuit instance UUID"),
            opt("device", "Standalone device designation or ID"),
            opt("section", "Functional section designation, e.g. =CONV.DRV"),
            opt(
                "after",
                "Insert after this page name. Defaults to the last schematic in the section, then the last schematic in the project.",
            ),
        ],
        mcp: true,
    },
    Def {
        name: "regenerate_circuit_schematic",
        title: "Regenerate a circuit schematic",
        description: "Preview a refresh scoped to an instance, generated page or functional section.",
        class: Class::Global,
        args: &[
            opt("instance", "Circuit instance UUID"),
            opt("device", "Standalone device designation or ID"),
            opt("section", "Functional section designation, e.g. =CONV.DRV"),
            opt("page", "Generated page name"),
        ],
        mcp: true,
    },
    Def {
        name: "edit_schematic_override",
        title: "Edit a generated drawing override",
        description: "Detach a live drawing from generation or restore a deleted representation in a reviewed change.",
        class: Class::Global,
        args: &[
            opt("instance", "Circuit instance UUID"),
            opt("device", "Standalone device designation or ID"),
            text("item", "Generated drawing or wire UUID"),
            Arg {
                name: "kind",
                kind: Kind::OneOf(&["drawing", "wire"]),
                required: true,
                description: "Kind of representation",
            },
            Arg {
                name: "action",
                kind: Kind::OneOf(&["detach", "restore"]),
                required: true,
                description: "Action to preview",
            },
        ],
        mcp: true,
    },
    Def {
        name: "draw_undrawn_wires",
        title: "Draw existing wires on a schematic",
        description: "Preview drawing undrawn wires with available endpoint drawings on the specified schematic.",
        class: Class::Global,
        args: &[text("page", "Schematic page name")],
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

pub(super) fn lower(project: &Project, name: &str, args: &Value) -> Result<super::Lowered, String> {
    if name == "draw_undrawn_wires" {
        let page = crate::script::find_page(project, req(args, "page")?)?;
        let plan = ecad_model::generation::plan_undrawn_on_page(project, page).map_err(|error| error.to_string())?;
        let notes: Vec<_> = plan.undrawn_wires.iter().map(|id| format!("Wire {} remains undrawn", id.0)).collect();
        return Ok(super::Lowered {
            label: "Draw existing wires".into(),
            result: json!({"undrawn_wires": plan.undrawn_wires, "notes": notes}),
            commands: plan.commands,
        });
    }
    if name == "edit_schematic_override" {
        use ecad_model::generation::OverrideTarget;
        let item = Uuid::parse_str(req(args, "item")?).map_err(|error| error.to_string())?;
        let target = match req(args, "kind")? {
            "drawing" => OverrideTarget::Drawing(FunctionId(item)),
            _ => OverrideTarget::Wire(ConnectionId(item)),
        };
        let detach = req(args, "action")? == "detach";
        let plan = match (s(args, "instance"), s(args, "device")) {
            (Some(id), None) => {
                let id = Uuid::parse_str(id).map_err(|error| error.to_string())?;
                ecad_model::generation::plan_override(project, id, target, detach)
            }
            (None, Some(device)) => ecad_model::generation::plan_device_override(
                project,
                crate::script::find_device(project, device)?,
                target,
                detach,
            ),
            _ => return Err("select one circuit instance or standalone device".into()),
        }
        .map_err(|error| error.to_string())?;
        return Ok(super::Lowered {
            label: "Edit schematic override".into(),
            result: json!({"notes": plan.notes}),
            commands: plan.commands,
        });
    }
    if matches!(name, "regenerate_circuit_schematic" | "generate_circuit_schematic") {
        return lower_schematic(project, args, name == "regenerate_circuit_schematic");
    }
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

fn lower_schematic(project: &Project, args: &Value, regenerate: bool) -> Result<super::Lowered, String> {
    use ecad_model::Command;
    use ecad_model::generation::{
        plan_device_page, plan_device_regeneration, plan_regeneration, plan_template_page, section_anchor, section_page,
    };
    let lookup = |page| crate::script::find_page(project, page);
    let mut after = s(args, "after").map(lookup).transpose()?;
    let label = if regenerate { "Regenerate schematic" } else { "Generate schematic" };
    if let Some(device) = s(args, "device") {
        if ["instance", "page", "section"].into_iter().any(|key| s(args, key).is_some()) {
            return Err("select exactly one circuit instance, device, functional section or generated page".into());
        }
        let id = crate::script::find_device(project, device)?;
        let (commands, notes, undrawn) = if regenerate {
            let plan = plan_device_regeneration(project, id).map_err(|error| error.to_string())?;
            (plan.commands, plan.notes, Vec::new())
        } else {
            let after = after
                .or_else(|| project.device(id).ok()?.section.and_then(|section| section_page(project, section)))
                .or_else(|| last_schematic_page(project));
            let plan = plan_device_page(project, id, after).map_err(|error| error.to_string())?;
            let mut notes = plan.notes;
            notes.extend(plan.undrawn_wires.iter().map(|id| format!("Wire {} remains undrawn", id.0)));
            (plan.commands, notes, plan.undrawn_wires)
        };
        return Ok(super::Lowered {
            label: label.into(),
            result: json!({"undrawn_wires": undrawn, "notes": notes}),
            commands,
        });
    }
    let ids = match (s(args, "instance"), s(args, "section"), s(args, "page")) {
        (Some(id), None, None) => vec![Uuid::parse_str(id).map_err(|error| error.to_string())?],
        (None, None, Some(page)) => {
            let page = lookup(page)?;
            project
                .template_instances
                .values()
                .filter(|instance| instance.generation.as_ref().is_some_and(|generation| generation.page.id == page))
                .map(|instance| instance.id)
                .collect()
        }
        (None, Some(section), None) => {
            let root = project.section_by_designation(section).ok_or_else(|| format!("unknown section {section}"))?;
            let descendants = project.sections_in_order().into_iter().skip_while(|(_, section)| section.id != root);
            let mut ids = Vec::new();
            let mut root_depth = None;
            for (depth, section) in descendants {
                if root_depth.is_some_and(|root_depth| depth <= root_depth) {
                    break;
                }
                root_depth.get_or_insert(depth);
                ids.extend(
                    project
                        .template_instances
                        .values()
                        .filter(|instance| instance.configuration.section == Some(section.id))
                        .filter(|instance| !regenerate || instance.generation.is_some())
                        .map(|instance| instance.id),
                );
            }
            ids
        }
        _ => return Err("select exactly one circuit instance, functional section or generated page".into()),
    };
    if ids.is_empty() {
        return Err("the selected scope has no applicable circuit instances".into());
    }

    let many = ids.len() > 1;
    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut notes = Vec::new();
    let mut undrawn = Vec::new();
    for id in ids {
        let output = if regenerate {
            plan_regeneration(&scratch, id).map(|plan| (plan.commands, plan.notes))
        } else {
            let insert_after = after.or_else(|| section_anchor(&scratch, id)).or_else(|| last_schematic_page(&scratch));
            plan_template_page(&scratch, id, insert_after).map(|plan| {
                let mut notes = plan.notes;
                notes.extend(plan.undrawn_wires.iter().map(|id| format!("Wire {} remains undrawn", id.0)));
                undrawn.extend(plan.undrawn_wires);
                (plan.commands, notes)
            })
        };
        let (batch, findings) = match output {
            Ok(output) => output,
            Err(error) if many => {
                notes.push(format!("Circuit instance {id}: {error}"));
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        notes.extend(findings);
        if after.is_some()
            && let Some(Command::AddPage(page)) = batch.first()
        {
            after = Some(page.id);
        }
        scratch.apply(Command::Batch(batch.clone())).map_err(|error| error.to_string())?;
        commands.extend(batch);
    }
    Ok(super::Lowered { label: label.into(), result: json!({"undrawn_wires": undrawn, "notes": notes}), commands })
}

fn last_schematic_page(project: &Project) -> Option<ecad_model::PageId> {
    project
        .pages_in_order()
        .into_iter()
        .rev()
        .find(|page| !project.panels.contains_key(&page.id) && !project.is_document_page(page.id))
        .map(|page| page.id)
}
