//! Functional modules (M16) in the registry: the same queries and operations for the app, the
//! CLI and MCP. A module definition arrives complete (definition plus its pinned templates, as
//! a library entry holds it) or names a definition the project already retains; nothing reads
//! a library behind the caller's back. Instantiation is an ordinary engineering edit lowered to
//! canonical commands; an update or removal of an existing instance is a global operation
//! (reviewed change set only) and is refused while it has conflicts.

use super::{Arg, Class, Def, Kind, req, s, text};
use ecad_model::modules::{self, Configuration, Instance, Plan, Refined, Resolved};
use ecad_model::templates::Value as Parameter;
use ecad_model::{Endpoint, Project};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

const RECORD: &str = r#"{
    "type": "object",
    "properties": {
        "module": {"type": "object", "additionalProperties": {}},
        "retained": {"type": "string"},
        "id": {"type": "string"},
        "configuration": {"type": "object", "additionalProperties": {}},
        "parameters": {"type": "object", "additionalProperties": {}},
        "refined": {"type": "string", "enum": ["conflict", "keep"]}
    }
}"#;

const fn record(description: &'static str) -> Arg {
    Arg { name: "record", kind: Kind::Structured(RECORD), required: true, description }
}

pub(super) const DEFS: &[Def] = &[
    Def {
        name: "list_module_definitions",
        title: "List retained module definitions",
        description: "List the functional module definitions this project retains (name, revision, title, digest, pinned templates, instances).",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "get_module_definition",
        title: "Read a module definition",
        description: "Read a retained module definition with its parameters, interfaces, sections, requirements, circuits and pinned templates.",
        class: Class::Query,
        args: &[text("name", "Namespaced module name"), text("revision", "Revision number")],
        mcp: true,
    },
    Def {
        name: "validate_module_parameters",
        title: "Validate module parameters",
        description: "Check a definition (complete, or retained by name@revision) and parameter values: the effective values, or why they are refused. Changes nothing.",
        class: Class::Query,
        args: &[record("A module (definition and templates) or a retained name@revision, and parameters")],
        mcp: true,
    },
    Def {
        name: "list_module_instances",
        title: "List module instances",
        description: "List functional module instances with their revision, digest, designation, parameters and circuit instances.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "get_module_instance",
        title: "Inspect a module instance",
        description: "One instance: its sections, requirements, circuits with their devices and tags, and its interface bindings.",
        class: Class::Query,
        args: &[text("id", "Module instance UUID")],
        mcp: true,
    },
    Def {
        name: "module_dependencies",
        title: "Report module dependencies and conflicts",
        description: "The pinned templates of every retained definition, whether each is present with its digest, and any conflicting or ambiguous revisions in the project.",
        class: Class::Query,
        args: &[],
        mcp: true,
    },
    Def {
        name: "preview_module_change",
        title: "Preview a module change",
        description: "Preview a parameter change, revision update or removal of an instance: what would change and every conflict that needs a decision. Changes nothing.",
        class: Class::Query,
        args: &[
            text("id", "Module instance UUID"),
            Arg {
                name: "change",
                kind: Kind::OneOf(&["update", "remove"]),
                required: true,
                description: "update (parameters and/or revision) or remove",
            },
            Arg {
                name: "record",
                kind: Kind::Structured(RECORD),
                required: false,
                description: "For update: the module (or retained name@revision; default the instance's own), parameters and how to treat refined requirements",
            },
        ],
        mcp: true,
    },
    Def {
        name: "instantiate_module",
        title: "Instantiate a functional module",
        description: "Create the module's sections, requirements and circuits in one step. Bind every interface to an existing terminal or node (UUID endpoint, `node:<name>` or `terminal:<device>:<designation>`).",
        class: Class::Edit,
        args: &[record(
            "A module (definition and pinned templates) or a retained name@revision, an optional instance UUID, and the configuration (designation, parent, location, parameters, bindings)",
        )],
        mcp: true,
    },
    Def {
        name: "update_module",
        title: "Update a module instance",
        description: "Change an instance's parameters or revision where nothing is regenerated: refused with the conflicts otherwise.",
        class: Class::Global,
        args: &[
            text("id", "Module instance UUID"),
            record("The module (or retained name@revision), parameters and refined: conflict or keep"),
        ],
        mcp: true,
    },
    Def {
        name: "remove_module",
        title: "Remove a module instance",
        description: "Remove an instance and what it created, only if nothing was built on it since: refused with the conflicts otherwise.",
        class: Class::Global,
        args: &[text("id", "Module instance UUID")],
        mcp: true,
    },
];

pub(super) fn contains(name: &str) -> bool {
    DEFS.iter().any(|d| d.name == name)
}

fn instance_id(args: &Value) -> Result<Uuid, String> {
    Uuid::parse_str(req(args, "id")?).map_err(|e| e.to_string())
}

/// The module a record names: complete, or retained by the project (`name@revision`).
fn module(project: &Project, record: &Value, default: Option<&Instance>) -> Result<Resolved, String> {
    match (record.get("module"), record.get("retained").and_then(Value::as_str)) {
        (Some(module), None) => {
            let resolved: Resolved = serde_json::from_value(module.clone()).map_err(|e| format!("module: {e}"))?;
            resolved.validate().map_err(|e| e.to_string())?;
            Ok(resolved)
        }
        (None, Some(key)) => modules::retained(project)
            .remove(key)
            .ok_or_else(|| format!("the project retains no module definition {key}")),
        (None, None) => {
            default.map(Instance::resolved).ok_or_else(|| "supply a module or a retained name@revision".into())
        }
        _ => Err("supply either a module or a retained name@revision, not both".into()),
    }
}

fn parameters(record: &Value) -> Result<BTreeMap<String, Parameter>, String> {
    match record.get("parameters") {
        None => Ok(BTreeMap::new()),
        Some(value) => serde_json::from_value(value.clone()).map_err(|e| format!("parameters: {e}")),
    }
}

/// An interface binding: a canonical endpoint, `node:<name>` (a unique node name), or
/// `terminal:<device>:<designation>` (a device reference and a designation unique on it).
fn endpoint(project: &Project, name: &str, value: &Value) -> Result<Endpoint, String> {
    let Some(text) = value.as_str() else {
        return serde_json::from_value(value.clone()).map_err(|e| format!("binding {name}: {e}"));
    };
    if let Some(node) = text.strip_prefix("node:") {
        let found: Vec<_> = project.nodes.values().filter(|n| n.name == node).collect();
        return match found.as_slice() {
            [one] => Ok(Endpoint::Node(one.id)),
            [] => Err(format!("binding {name}: no node named {node}")),
            _ => Err(format!("binding {name}: {} nodes are named {node}: bind by UUID", found.len())),
        };
    }
    if let Some(rest) = text.strip_prefix("terminal:") {
        let (device, designation) =
            rest.rsplit_once(':').ok_or_else(|| format!("binding {name}: expected terminal:<device>:<designation>"))?;
        let device = crate::script::find_device(project, device)?;
        let found: Vec<_> =
            project.terminals.values().filter(|t| t.device == device && t.designation == designation).collect();
        return match found.as_slice() {
            [one] => Ok(Endpoint::Terminal(one.id)),
            [] => Err(format!("binding {name}: no terminal {designation} on that device")),
            _ => Err(format!("binding {name}: designation {designation} is ambiguous: bind by UUID")),
        };
    }
    Err(format!("binding {name}: expected an endpoint, node:<name> or terminal:<device>:<designation>"))
}

fn configuration(project: &Project, record: &Value) -> Result<Configuration, String> {
    let mut value = record.get("configuration").cloned().unwrap_or_else(|| json!({}));
    let raw = value.as_object_mut().ok_or("configuration must be an object")?.remove("bindings");
    if let Some(parent) = value.get("parent").and_then(Value::as_str)
        && parent.starts_with('=')
    {
        let id = project.section_by_designation(parent).ok_or_else(|| format!("unknown section {parent}"))?;
        value["parent"] = json!(id);
    }
    if let Some(location) = value.get("location").and_then(Value::as_str)
        && location.starts_with('+')
    {
        let id = project.location_by_designation(location).ok_or_else(|| format!("unknown location {location}"))?;
        value["location"] = json!(id);
    }
    let mut configuration: Configuration = serde_json::from_value(value).map_err(|e| format!("configuration: {e}"))?;
    if let Some(raw) = raw {
        let map = raw.as_object().ok_or("bindings must be an object")?;
        for (name, value) in map {
            configuration.bindings.insert(name.clone(), endpoint(project, name, value)?);
        }
    }
    Ok(configuration)
}

fn summary(resolved: &Resolved, project: &Project) -> Value {
    let key = resolved.definition.key();
    let instances: Vec<Uuid> =
        project.module_instances.values().filter(|i| i.definition.key() == key).map(|i| i.id).collect();
    json!({
        "name": resolved.definition.name,
        "revision": resolved.definition.revision,
        "title": resolved.definition.title,
        "digest": resolved.digest().ok(),
        "templates": resolved.templates.keys().collect::<Vec<_>>(),
        "instances": instances,
    })
}

fn plan_json(plan: &Plan) -> Value {
    json!({ "notes": plan.notes, "conflicts": plan.conflicts, "commands": plan.commands.len() })
}

fn describe(project: &Project, instance: &Instance) -> Value {
    let circuits: Vec<Value> = instance
        .definition
        .circuits
        .keys()
        .map(|key| {
            let id = instance.circuit_id(key);
            let devices: Vec<Value> = project.template_instances.get(&id).map_or_else(Vec::new, |circuit| {
                circuit
                    .template
                    .devices
                    .keys()
                    .filter_map(|local| {
                        let device = circuit.device_id(local);
                        project.devices.get(&device).map(
                            |_| json!({"local": local, "id": device, "designation": project.full_designation(device)}),
                        )
                    })
                    .collect()
            });
            json!({
                "key": key,
                "instance": id,
                "template": instance.definition.circuits[key].template.key(),
                "devices": devices,
            })
        })
        .collect();
    let section = |id| project.section_path(id).join(".");
    let sections: Vec<Value> = std::iter::once(("".to_owned(), instance.root_section()))
        .chain(instance.definition.sections.keys().map(|k| (k.clone(), instance.section_id(k))))
        .map(|(key, id)| json!({"key": key, "id": id, "designation": format!("={}", section(id))}))
        .collect();
    let requirements: Vec<Value> = instance
        .definition
        .requirements
        .keys()
        .map(|k| json!({"key": k, "id": instance.requirement_id(k), "present": project.requirements.items.contains_key(&instance.requirement_id(k))}))
        .collect();
    json!({
        "id": instance.id,
        "module": instance.definition.key(),
        "title": instance.definition.title,
        "digest": instance.digest,
        "designation": instance.configuration.designation,
        "parameters": instance.configuration.parameters,
        "bindings": instance.configuration.bindings,
        "sections": sections,
        "requirements": requirements,
        "circuits": circuits,
    })
}

pub(super) fn query(project: &Project, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_module_definitions" => {
            Ok(json!(modules::retained(project).values().map(|r| summary(r, project)).collect::<Vec<_>>()))
        }
        "get_module_definition" => {
            let key = format!("{}@{}", req(args, "name")?, req(args, "revision")?);
            let resolved = modules::retained(project)
                .remove(&key)
                .ok_or_else(|| format!("the project retains no module definition {key}"))?;
            serde_json::to_value(resolved).map_err(|e| e.to_string())
        }
        "validate_module_parameters" => {
            let record = &args["record"];
            let resolved = module(project, record, None)?;
            let values = resolved.definition.values(&parameters(record)?).map_err(|e| e.to_string())?;
            Ok(json!({ "module": resolved.definition.key(), "parameters": values }))
        }
        "list_module_instances" => Ok(json!(
            project
                .module_instances
                .values()
                .map(|i| json!({
                    "id": i.id,
                    "module": i.definition.key(),
                    "digest": i.digest,
                    "designation": i.configuration.designation,
                    "section": format!("={}", project.section_path(i.root_section()).join(".")),
                    "parameters": i.configuration.parameters,
                    "circuits": i.definition.circuits.keys().map(|k| json!({"key": k, "instance": i.circuit_id(k)})).collect::<Vec<_>>(),
                }))
                .collect::<Vec<_>>()
        )),
        "get_module_instance" => {
            let id = instance_id(args)?;
            let instance =
                project.module_instances.get(&id).ok_or_else(|| format!("unknown module instance {id}"))?;
            Ok(describe(project, instance))
        }
        "module_dependencies" => {
            let mut entries = Vec::new();
            let mut conflicts = Vec::new();
            for resolved in modules::retained(project).values() {
                for circuit in resolved.definition.circuits.values() {
                    let reference = &circuit.template;
                    let held = resolved.templates.get(&reference.key());
                    let present = held.and_then(|t| t.digest().ok()).is_some_and(|d| d == reference.digest);
                    let others: Vec<&String> = project
                        .template_instances
                        .values()
                        .filter(|i| {
                            i.template.name == reference.name
                                && i.template.revision == reference.revision
                                && i.digest != reference.digest
                        })
                        .map(|i| &i.digest)
                        .collect();
                    if !others.is_empty() {
                        conflicts.push(format!(
                            "{} pins {} with digest {}, the project also has {}",
                            resolved.definition.key(),
                            reference.key(),
                            reference.digest,
                            others.iter().map(|d| d.as_str()).collect::<Vec<_>>().join(", ")
                        ));
                    }
                    entries.push(json!({
                        "module": resolved.definition.key(),
                        "template": reference.key(),
                        "digest": reference.digest,
                        "present": present,
                    }));
                }
            }
            if let Err(e) = modules::validate_instances(&project.module_instances) {
                conflicts.push(e.to_string());
            }
            if let Err(e) = modules::check_project(project) {
                conflicts.push(e.to_string());
            }
            entries.sort_by_key(|e| e.to_string());
            entries.dedup();
            Ok(json!({ "dependencies": entries, "conflicts": conflicts }))
        }
        "preview_module_change" => {
            let id = instance_id(args)?;
            let plan = plan(project, id, req(args, "change")?, args.get("record").unwrap_or(&json!({})))?;
            Ok(plan_json(&plan))
        }
        _ => Err(format!("unknown module query {name}")),
    }
}

fn plan(project: &Project, id: Uuid, change: &str, record: &Value) -> Result<Plan, String> {
    if change == "remove" {
        return modules::plan_removal(project, id).map_err(|e| e.to_string());
    }
    let instance = project.module_instances.get(&id).ok_or_else(|| format!("unknown module instance {id}"))?;
    let resolved = module(project, record, Some(instance))?;
    let values = match record.get("parameters") {
        Some(_) => parameters(record)?,
        None => instance.configuration.parameters.clone(),
    };
    let refined = match record.get("refined").and_then(Value::as_str) {
        Some("keep") => Refined::Keep,
        _ => Refined::Conflict,
    };
    modules::plan_update(project, id, resolved, &values, refined).map_err(|e| e.to_string())
}

pub(super) fn lower(project: &Project, name: &str, args: &Value) -> Result<super::Lowered, String> {
    match name {
        "instantiate_module" => {
            let record = &args["record"];
            let resolved = module(project, record, None)?;
            let configuration = configuration(project, record)?;
            let id = match s(record, "id") {
                Some(id) => Uuid::parse_str(id).map_err(|e| e.to_string())?,
                None => Uuid::new_v4(),
            };
            let (command, instance) =
                modules::instantiate(project, resolved, id, configuration).map_err(|e| e.to_string())?;
            let mut after = project.clone();
            after.apply(command.clone()).map_err(|e| e.to_string())?;
            Ok(super::Lowered {
                label: format!("Instantiate {} as {}", instance.definition.title, instance.configuration.designation),
                commands: vec![command],
                result: describe(&after, &instance),
            })
        }
        "update_module" | "remove_module" => {
            let id = instance_id(args)?;
            let change = if name == "remove_module" { "remove" } else { "update" };
            let plan = plan(project, id, change, args.get("record").unwrap_or(&json!({})))?;
            if !plan.conflicts.is_empty() {
                return Err(format!(
                    "the module change needs an engineering decision first:\n- {}",
                    plan.conflicts.join("\n- ")
                ));
            }
            let label = if name == "remove_module" { "Remove module instance" } else { "Update module instance" };
            Ok(super::Lowered { label: label.into(), commands: plan.commands.clone(), result: plan_json(&plan) })
        }
        _ => Err(format!("unknown module operation {name}")),
    }
}
