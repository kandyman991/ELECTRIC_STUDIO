//! Reusable functional modules (M16): a machine unit made of functional sections, equipment
//! requirements and pinned circuit templates, joined by explicit bindings.
//!
//! A module adds no connectivity model of its own. Instantiation plans the canonical structure,
//! requirement and template commands on a scratch copy of the project and returns them as one
//! undo step, like [`crate::templates::instantiate`]. Every identity it creates is derived from
//! the instance identity, so a replayed instantiation stores exactly what was reviewed. Tags,
//! wire numbers and PLC addresses come from the project's numbering in the target section; no
//! existing identifier is touched.
//!
//! An instance keeps the complete definition and every template it depends on, so a project
//! stays self-contained without the library. Changing a definition never changes an instance:
//! a parameter change or revision update is planned explicitly ([`plan_update`]) and anything
//! that would regenerate a circuit, discard a manual refinement or alter existing connectivity
//! is reported as a conflict instead of applied.

use crate::connectivity::Bridge;
use crate::product::{Origin, Provenance};
use crate::requirements::{Parameter as RequirementParameter, ParameterRef, ParameterValue, Requirement};
use crate::requirements::{RequirementId, RequirementKind};
use crate::structure::Section;
use crate::templates::{self, PortKind, Template, Value, derived, enabled};
use crate::{Command, Endpoint, LocationId, PageId, Project, SectionId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

type Map<T> = BTreeMap<String, T>;

#[derive(Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct ModuleError(String);

pub(crate) fn invalid(reason: impl Into<String>) -> ModuleError {
    ModuleError(reason.into())
}

type Result<T> = std::result::Result<T, ModuleError>;

impl From<templates::TemplateError> for ModuleError {
    fn from(error: templates::TemplateError) -> Self {
        ModuleError(error.to_string())
    }
}

/// A typed module parameter: the default fixes the type (and, for a quantity, the unit
/// dimension); optional bounds are compared in the default's unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub default: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// A pinned circuit template revision, by name, revision and content digest.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateRef {
    pub name: String,
    pub revision: u32,
    pub digest: String,
}

impl TemplateRef {
    pub fn key(&self) -> String {
        format!("{}@{}", self.name, self.revision)
    }

    pub fn to(template: &Template) -> Result<Self> {
        Ok(TemplateRef { name: template.name.clone(), revision: template.revision, digest: template.digest()? })
    }
}

/// An external interface: bound at instantiation to an existing terminal or node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interface {
    pub kind: PortKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// A functional section the module creates below its own root section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionDecl {
    /// One designation level, e.g. `DRV`.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Another declared section; `None`: directly below the module's root section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub safety_related: bool,
}

/// Where a circuit parameter's value comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Source {
    Parameter { name: String },
    Fixed { value: Value },
}

/// Where a requirement parameter's value comes from. A derived parameter names another
/// declared requirement's parameter and stays unresolved until that one has a value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum RequirementSource {
    Parameter { name: String },
    Fixed { value: ParameterValue },
    Derived { requirement: String, parameter: String },
}

fn one() -> u32 {
    1
}

fn is_one(value: &u32) -> bool {
    *value == 1
}

/// An equipment requirement the module declares (M11), before any product is selected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementDecl {
    pub kind: RequirementKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub quantity: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: Map<RequirementSource>,
}

/// What a circuit port is bound to: an external interface, or a terminal or node of another
/// circuit of the same module.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Binding {
    Interface { name: String },
    Terminal { circuit: String, device: String, terminal: String },
    Node { circuit: String, node: String },
}

/// One circuit of the module: a pinned template, its section, parameter mapping and bindings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Circuit {
    pub template: TemplateRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: Map<Source>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ports: Map<Binding>,
    /// Local device key to a declared requirement it realises.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requirements: Map<String>,
}

/// An immutable module revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub name: String,
    pub revision: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: Map<Parameter>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub interfaces: Map<Interface>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sections: Map<SectionDecl>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requirements: Map<RequirementDecl>,
    pub circuits: Map<Circuit>,
}

/// A definition with the templates it pins: what a library entry holds and what an instance
/// retains in the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolved {
    pub definition: Definition,
    /// Keyed `name@revision`.
    pub templates: Map<Template>,
}

/// What an instance is configured with: where it goes and the effective parameter values.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    /// The existing section the module's root section is created in (`None`: at the top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SectionId>,
    /// The root section's designation level, e.g. `Z1`.
    pub designation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationId>,
    /// Context for page-based tag and wire formats. No drawing is created there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numbering_page: Option<PageId>,
    #[serde(default)]
    pub parameters: Map<Value>,
    /// Every interface, bound to an existing terminal or node.
    #[serde(default)]
    pub bindings: Map<Endpoint>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub id: Uuid,
    /// The definition's content digest (which pins every template digest).
    pub digest: String,
    pub definition: Definition,
    pub templates: Map<Template>,
    /// Contains the effective parameters, including defaults.
    pub configuration: Configuration,
}

pub type Instances = BTreeMap<Uuid, Instance>;

fn key(value: &str) -> bool {
    templates::key(value)
}

fn quantity(value: &Value, unit: &str) -> Option<f64> {
    match value {
        Value::Quantity { value, unit: source } => {
            ParameterValue::Quantity { value: *value, unit: source.clone() }.quantity_in(unit)
        }
        Value::Count { value } => Some(f64::from(*value)),
        _ => None,
    }
}

impl Parameter {
    fn accepts(&self, value: &Value) -> bool {
        if !self.default.accepts(value, &self.choices) {
            return false;
        }
        let unit = match &self.default {
            Value::Quantity { unit, .. } => unit.as_str(),
            _ => "",
        };
        let Some(magnitude) = quantity(value, unit) else {
            return self.minimum.is_none() && self.maximum.is_none();
        };
        magnitude.is_finite()
            && self.minimum.is_none_or(|minimum| magnitude >= minimum)
            && self.maximum.is_none_or(|maximum| magnitude <= maximum)
    }

    fn validate(&self, name: &str) -> Result<()> {
        let bounded = self.minimum.is_some() || self.maximum.is_some();
        if bounded && !matches!(self.default, Value::Quantity { .. } | Value::Count { .. }) {
            return Err(invalid(format!("module parameter {name}: only quantities and counts have bounds")));
        }
        if self.minimum.is_some_and(|m| !m.is_finite())
            || self.maximum.is_some_and(|m| !m.is_finite())
            || matches!((self.minimum, self.maximum), (Some(a), Some(b)) if a > b)
        {
            return Err(invalid(format!("module parameter {name}: invalid bounds")));
        }
        if matches!(self.default, Value::Choice { .. }) == self.choices.is_empty() {
            return Err(invalid(format!("module parameter {name}: choices are for choice parameters only")));
        }
        if !self.accepts(&self.default) {
            return Err(invalid(format!("module parameter {name}: the default is not a valid value")));
        }
        Ok(())
    }
}

/// Order keys so that every key comes after the keys it depends on, otherwise in key order
/// (depth first); a cycle is an error.
fn ordered(
    keys: impl Iterator<Item = String>,
    depends: impl Fn(&str) -> Vec<String>,
    what: &str,
) -> Result<Vec<String>> {
    // Explicit stack: untrusted library data may contain a very deep dependency graph.
    let mut order = Vec::new();
    let mut visiting = BTreeSet::new();
    let mut completed = BTreeSet::new();
    for key in keys {
        let mut stack = vec![(key, false)];
        while let Some((key, exiting)) = stack.pop() {
            if exiting {
                visiting.remove(&key);
                completed.insert(key.clone());
                order.push(key);
            } else if !completed.contains(&key) {
                if !visiting.insert(key.clone()) {
                    return Err(invalid(format!("the module's {what} depend on each other in a cycle")));
                }
                let dependencies = depends(&key);
                stack.push((key, true));
                stack.extend(dependencies.into_iter().rev().map(|dependency| (dependency, false)));
            }
        }
    }
    Ok(order)
}

impl Circuit {
    fn dependencies(&self) -> Vec<String> {
        let set: BTreeSet<String> = self
            .ports
            .values()
            .filter_map(|binding| match binding {
                Binding::Terminal { circuit, .. } | Binding::Node { circuit, .. } => Some(circuit.clone()),
                Binding::Interface { .. } => None,
            })
            .collect();
        set.into_iter().collect()
    }
}

impl Definition {
    pub fn digest(&self) -> Result<String> {
        crate::content_hash::sha256_json(self).map_err(|error| invalid(error.to_string()))
    }

    pub fn key(&self) -> String {
        format!("{}@{}", self.name, self.revision)
    }

    /// The structural checks that need no templates.
    pub fn validate(&self) -> Result<()> {
        if !templates::revision_name(&self.name) || self.revision == 0 || self.title.trim().is_empty() {
            return Err(invalid("a module requires a namespaced name, positive revision and title"));
        }
        if self.name.starts_with("iec.") {
            return Err(invalid("the iec. namespace is reserved for built-in circuits"));
        }
        if self.description.len() > 4096 || self.title.len() > 256 {
            return Err(invalid("module title or description is too long"));
        }
        let keys = self
            .parameters
            .keys()
            .chain(self.interfaces.keys())
            .chain(self.sections.keys())
            .chain(self.requirements.keys())
            .chain(self.circuits.keys());
        if let Some(bad) = keys.clone().find(|k| !key(k)) {
            return Err(invalid(format!("invalid module key {bad}")));
        }
        for (name, parameter) in &self.parameters {
            parameter.validate(name)?;
        }
        let mut siblings = BTreeSet::new();
        for (name, section) in &self.sections {
            crate::structure::check_name(&section.name)
                .map_err(|_| invalid(format!("section {name}: invalid designation {}", section.name)))?;
            if section.parent.as_ref().is_some_and(|parent| !self.sections.contains_key(parent)) {
                return Err(invalid(format!("section {name}: unknown parent section")));
            }
            if !siblings.insert((section.parent.clone(), section.name.trim().to_ascii_uppercase())) {
                return Err(invalid(format!("section {name}: designation {} is used twice", section.name)));
            }
        }
        ordered(self.sections.keys().cloned(), |k| self.sections[k].parent.iter().cloned().collect(), "sections")?;
        let section = |name: &Option<String>| name.as_ref().is_none_or(|n| self.sections.contains_key(n));
        for (name, requirement) in &self.requirements {
            if !section(&requirement.section) || requirement.quantity == 0 || requirement.description.len() > 4096 {
                return Err(invalid(format!("requirement {name}: unknown section or invalid quantity")));
            }
            for (parameter, source) in &requirement.parameters {
                let ok = match source {
                    RequirementSource::Parameter { name } => self.parameters.contains_key(name),
                    RequirementSource::Fixed { value } => crate::requirements::Requirement::valid_value(value),
                    RequirementSource::Derived { requirement: other, parameter: p } => {
                        other != name && self.requirements.get(other).is_some_and(|r| r.parameters.contains_key(p))
                    }
                };
                if !ok || !key(parameter) {
                    return Err(invalid(format!("requirement {name}: invalid source for parameter {parameter}")));
                }
            }
        }
        ordered(self.requirements.keys().cloned(), |k| self.requirement_dependencies(k), "requirements")?;
        if self.circuits.is_empty() {
            return Err(invalid("a module needs at least one circuit"));
        }
        let mut used_interfaces = BTreeSet::new();
        let mut realised = BTreeSet::new();
        for (name, circuit) in &self.circuits {
            let reference = &circuit.template;
            if !templates::revision_name(&reference.name)
                || reference.revision == 0
                || reference.digest.len() != 64
                || !reference.digest.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err(invalid(format!("circuit {name}: invalid pinned template reference")));
            }
            if !section(&circuit.section) {
                return Err(invalid(format!("circuit {name}: unknown section")));
            }
            for (parameter, source) in &circuit.parameters {
                if let Source::Parameter { name: source } = source
                    && !self.parameters.contains_key(source)
                {
                    return Err(invalid(format!("circuit {name}: parameter {parameter} maps an unknown parameter")));
                }
            }
            for (port, binding) in &circuit.ports {
                match binding {
                    Binding::Interface { name: interface } => {
                        if !self.interfaces.contains_key(interface) {
                            return Err(invalid(format!("circuit {name}: port {port} binds an unknown interface")));
                        }
                        used_interfaces.insert(interface.clone());
                    }
                    Binding::Terminal { circuit: other, .. } | Binding::Node { circuit: other, .. } => {
                        if other == name || !self.circuits.contains_key(other) {
                            return Err(invalid(format!("circuit {name}: port {port} binds an unknown circuit")));
                        }
                    }
                }
            }
            for requirement in circuit.requirements.values() {
                if !self.requirements.contains_key(requirement) || !realised.insert(requirement.clone()) {
                    return Err(invalid(format!(
                        "circuit {name}: unknown requirement {requirement}, or one realised twice"
                    )));
                }
            }
        }
        if let Some(unused) = self.interfaces.keys().find(|k| !used_interfaces.contains(*k)) {
            return Err(invalid(format!("interface {unused} is bound by no circuit port")));
        }
        self.circuit_order()?;
        Ok(())
    }

    fn requirement_dependencies(&self, key: &str) -> Vec<String> {
        let set: BTreeSet<String> = self.requirements[key]
            .parameters
            .values()
            .filter_map(|source| match source {
                RequirementSource::Derived { requirement, .. } => Some(requirement.clone()),
                _ => None,
            })
            .collect();
        set.into_iter().collect()
    }

    /// Circuits in instantiation order: each after the circuits its ports bind to.
    pub fn circuit_order(&self) -> Result<Vec<String>> {
        ordered(self.circuits.keys().cloned(), |k| self.circuits[k].dependencies(), "circuits")
    }

    /// Effective values: supplied values checked against types, units, choices and bounds;
    /// defaults for the rest.
    pub fn values(&self, supplied: &Map<Value>) -> Result<Map<Value>> {
        if let Some(name) = supplied.keys().find(|name| !self.parameters.contains_key(*name)) {
            return Err(invalid(format!("unknown module parameter {name}")));
        }
        self.parameters
            .iter()
            .map(|(name, parameter)| {
                let value = supplied.get(name).unwrap_or(&parameter.default);
                if parameter.accepts(value) {
                    Ok((name.clone(), value.clone()))
                } else {
                    Err(invalid(format!("invalid type, unit or value for module parameter {name}")))
                }
            })
            .collect()
    }

    fn circuit_values(&self, circuit: &Circuit, values: &Map<Value>) -> Map<Value> {
        circuit
            .parameters
            .iter()
            .map(|(name, source)| {
                let value = match source {
                    Source::Parameter { name } => values[name].clone(),
                    Source::Fixed { value } => value.clone(),
                };
                (name.clone(), value)
            })
            .collect()
    }
}

impl crate::requirements::Requirement {
    pub(crate) fn valid_value(value: &ParameterValue) -> bool {
        match value {
            ParameterValue::Quantity { unit, .. } => value.quantity_in(unit).is_some(),
            ParameterValue::Text { text } => !text.trim().is_empty() && text.len() <= 4096,
            ParameterValue::Count { .. } | ParameterValue::Boolean { .. } => true,
        }
    }
}

fn port_accepts(port: PortKind, interface: PortKind) -> bool {
    port == PortKind::Either || port == interface
}

impl Resolved {
    pub fn digest(&self) -> Result<String> {
        self.definition.digest()
    }

    /// Admission: the definition is valid, every pinned template is present with its digest,
    /// no template is unreferenced, and every mapping and binding matches the template's
    /// parameters, ports, devices, terminals and nodes.
    pub fn validate(&self) -> Result<()> {
        let definition = &self.definition;
        definition.validate()?;
        let referenced: BTreeSet<String> = definition.circuits.values().map(|c| c.template.key()).collect();
        if let Some(extra) = self.templates.keys().find(|k| !referenced.contains(*k)) {
            return Err(invalid(format!("template {extra} is not used by the module")));
        }
        for (key, template) in &self.templates {
            template.validate()?;
            if *key != format!("{}@{}", template.name, template.revision) {
                return Err(invalid(format!("template {key} is stored under the wrong key")));
            }
        }
        let defaults = definition.values(&Map::new())?;
        for (name, circuit) in &definition.circuits {
            let reference = &circuit.template;
            let template = self.templates.get(&reference.key()).ok_or_else(|| {
                invalid(format!("missing dependency: circuit {name} needs template {}", reference.key()))
            })?;
            if template.digest()? != reference.digest {
                return Err(invalid(format!(
                    "incompatible dependency: template {} does not have the pinned digest",
                    reference.key()
                )));
            }
            for (parameter, source) in &circuit.parameters {
                let target = template.parameters.get(parameter).ok_or_else(|| {
                    invalid(format!("circuit {name}: template {} has no parameter {parameter}", reference.key()))
                })?;
                let sample = match source {
                    Source::Parameter { name } => &definition.parameters[name].default,
                    Source::Fixed { value } => value,
                };
                if !target.default.accepts(sample, &target.choices) {
                    return Err(invalid(format!("circuit {name}: parameter {parameter} has an incompatible type")));
                }
            }
            let values = template.values(&definition.circuit_values(circuit, &defaults))?;
            for (port, declaration) in &template.ports {
                if enabled(&declaration.option, &values) && !circuit.ports.contains_key(port) {
                    return Err(invalid(format!("circuit {name}: required port {port} is not bound by the module")));
                }
            }
            for (port, binding) in &circuit.ports {
                let target = template.ports.get(port).ok_or_else(|| {
                    invalid(format!("circuit {name}: template {} has no port {port}", reference.key()))
                })?;
                let kind = match binding {
                    Binding::Interface { name } => definition.interfaces[name].kind,
                    Binding::Terminal { circuit: other, device, terminal } => {
                        let other_key = definition.circuits[other].template.key();
                        let other_template = self.templates.get(&other_key).ok_or_else(|| {
                            invalid(format!("missing dependency: circuit {other} needs template {other_key}"))
                        })?;
                        if !other_template.devices.get(device).is_some_and(|d| d.terminals.contains_key(terminal)) {
                            return Err(invalid(format!("circuit {name}: port {port} binds an unknown terminal")));
                        }
                        PortKind::Terminal
                    }
                    Binding::Node { circuit: other, node } => {
                        let other_key = definition.circuits[other].template.key();
                        let other_template = self.templates.get(&other_key).ok_or_else(|| {
                            invalid(format!("missing dependency: circuit {other} needs template {other_key}"))
                        })?;
                        if !other_template.nodes.contains_key(node) {
                            return Err(invalid(format!("circuit {name}: port {port} binds an unknown node")));
                        }
                        PortKind::Node
                    }
                };
                if !port_accepts(target.kind, kind) {
                    return Err(invalid(format!("circuit {name}: port {port} binding has the wrong endpoint kind")));
                }
            }
            for device in circuit.requirements.keys() {
                let equipment = template
                    .devices
                    .get(device)
                    .ok_or_else(|| invalid(format!("circuit {name}: requirement link to unknown device {device}")))?;
                if equipment.requirement.is_some() {
                    return Err(invalid(format!(
                        "circuit {name}: device {device} already drafts its own requirement in the template"
                    )));
                }
            }
        }
        for (name, interface) in &definition.interfaces {
            for circuit in definition.circuits.values() {
                for (port, binding) in &circuit.ports {
                    if *binding == (Binding::Interface { name: name.clone() })
                        && !port_accepts(self.templates[&circuit.template.key()].ports[port].kind, interface.kind)
                    {
                        return Err(invalid(format!("interface {name} has the wrong kind for port {port}")));
                    }
                }
            }
        }
        crate::finite::check(&self.definition.parameters)
            .map_err(|e| invalid(format!("invalid module quantity at {}", e.0)))?;
        Ok(())
    }
}

impl Instance {
    pub fn root_section(&self) -> SectionId {
        SectionId(derived(self.id, "module-section", ""))
    }

    pub fn section_id(&self, key: &str) -> SectionId {
        SectionId(derived(self.id, "module-section", &format!("/{key}")))
    }

    pub fn requirement_id(&self, key: &str) -> RequirementId {
        RequirementId(derived(self.id, "module-requirement", key))
    }

    pub fn circuit_id(&self, key: &str) -> Uuid {
        derived(self.id, "module-circuit", key)
    }

    fn section_of(&self, key: &Option<String>) -> SectionId {
        key.as_deref().map_or_else(|| self.root_section(), |key| self.section_id(key))
    }

    pub fn resolved(&self) -> Resolved {
        Resolved { definition: self.definition.clone(), templates: self.templates.clone() }
    }

    pub fn template(&self, circuit: &str) -> &Template {
        &self.templates[&self.definition.circuits[circuit].template.key()]
    }

    /// The effective template parameter values of one circuit.
    pub fn circuit_values(&self, circuit: &str) -> Map<Value> {
        self.definition.circuit_values(&self.definition.circuits[circuit], &self.configuration.parameters)
    }

    /// The requirement as this instance's definition and parameters specify it.
    pub fn expected_requirement(&self, key: &str) -> Requirement {
        let declaration = &self.definition.requirements[key];
        let source = format!("{} ({})", self.definition.key(), self.digest);
        let parameters = declaration
            .parameters
            .iter()
            .map(|(name, origin)| {
                let (value, derived_from) = match origin {
                    RequirementSource::Parameter { name } => {
                        (Some(self.configuration.parameters[name].requirement_value()), None)
                    }
                    RequirementSource::Fixed { value } => (Some(value.clone()), None),
                    RequirementSource::Derived { requirement, parameter } => (
                        None,
                        Some(ParameterRef {
                            requirement: self.requirement_id(requirement),
                            parameter: parameter.clone(),
                        }),
                    ),
                };
                let provenance = Provenance::new(Origin::Suggested, "functional module", &source, "");
                (
                    name.clone(),
                    RequirementParameter {
                        value,
                        derived_from,
                        etim_feature: None,
                        provenance: Some(provenance),
                        verification: None,
                    },
                )
            })
            .collect();
        Requirement {
            id: self.requirement_id(key),
            kind: declaration.kind,
            section: self.section_of(&declaration.section),
            location: self.configuration.location,
            description: declaration.description.clone(),
            quantity: declaration.quantity,
            etim_class: None,
            parameters,
        }
    }

    pub fn validate(&self) -> Result<()> {
        let resolved = self.resolved();
        resolved.validate()?;
        if self.id.is_nil() || self.digest != resolved.digest()? {
            return Err(invalid("invalid module instance identity or definition digest"));
        }
        crate::structure::check_name(&self.configuration.designation)
            .map_err(|_| invalid("invalid module designation"))?;
        let values = self.definition.values(&self.configuration.parameters)?;
        if values != self.configuration.parameters {
            return Err(invalid("module instance is missing effective parameters"));
        }
        let bound: BTreeSet<&String> = self.configuration.bindings.keys().collect();
        if !bound.eq(&self.definition.interfaces.keys().collect()) {
            return Err(invalid("every module interface needs exactly one binding"));
        }
        for (name, endpoint) in &self.configuration.bindings {
            let ok = matches!(
                (self.definition.interfaces[name].kind, endpoint),
                (PortKind::Either, _)
                    | (PortKind::Terminal, Endpoint::Terminal(_))
                    | (PortKind::Node, Endpoint::Node(_))
            );
            if !ok {
                return Err(invalid(format!("interface {name} is bound to the wrong kind of endpoint")));
            }
        }
        Ok(())
    }

    /// One identity per name and revision: a second, different definition is ambiguous.
    pub(crate) fn check_revision(&self, instances: &Instances) -> Result<()> {
        if instances.values().any(|existing| {
            existing.id != self.id
                && existing.definition.name == self.definition.name
                && existing.definition.revision == self.definition.revision
                && existing.digest != self.digest
        }) {
            return Err(invalid(format!("conflicting module definitions for {}", self.definition.key())));
        }
        Ok(())
    }

    /// The project-side identities this instance owns: its sections, requirements and circuits.
    pub(crate) fn check_in(&self, project: &Project) -> Result<()> {
        if !project.structure.sections.contains_key(&self.root_section())
            || self.definition.sections.keys().any(|k| !project.structure.sections.contains_key(&self.section_id(k)))
        {
            return Err(invalid(format!("module instance {} is missing its sections", self.id)));
        }
        for (key, declaration) in &self.definition.circuits {
            let circuit = project
                .template_instances
                .get(&self.circuit_id(key))
                .ok_or_else(|| invalid(format!("module instance {} is missing its circuit {key}", self.id)))?;
            let template = self.template(key);
            if circuit.digest != declaration.template.digest || circuit.template != *template {
                return Err(invalid(format!(
                    "module instance {} circuit {key} has a different pinned template",
                    self.id
                )));
            }
            let values = template.values(&self.circuit_values(key))?;
            if circuit.configuration.parameters != values
                || circuit.configuration.section != Some(self.section_of(&declaration.section))
                || circuit.configuration.location != self.configuration.location
                || circuit.configuration.numbering_page != self.configuration.numbering_page
                || !circuit.configuration.products.is_empty()
            {
                return Err(invalid(format!(
                    "module instance {} circuit {key} has a different pinned configuration",
                    self.id
                )));
            }
            let mut ports = Map::new();
            for (port, entry) in &template.ports {
                if !enabled(&entry.option, &values) {
                    continue;
                }
                let binding = declaration
                    .ports
                    .get(port)
                    .ok_or_else(|| invalid(format!("circuit {key}: unbound port {port}")))?;
                let endpoint = match binding {
                    Binding::Interface { name } => self.configuration.bindings[name],
                    Binding::Terminal { circuit: other, device, terminal } => {
                        let other = project
                            .template_instances
                            .get(&self.circuit_id(other))
                            .ok_or_else(|| invalid("missing bound circuit"))?;
                        Endpoint::Terminal(other.terminal_id(device, terminal))
                    }
                    Binding::Node { circuit: other, node } => {
                        let other = project
                            .template_instances
                            .get(&self.circuit_id(other))
                            .ok_or_else(|| invalid("missing bound circuit"))?;
                        Endpoint::Node(other.node_id(node))
                    }
                };
                ports.insert(port.clone(), endpoint);
            }
            if circuit.configuration.ports != ports {
                return Err(invalid(format!(
                    "module instance {} circuit {key} has different pinned bindings",
                    self.id
                )));
            }
        }
        Ok(())
    }
}

pub fn validate_instances(instances: &Instances) -> Result<()> {
    let mut revisions = BTreeMap::new();
    for (&id, instance) in instances {
        if id != instance.id {
            return Err(invalid("module instance key does not match its identity"));
        }
        instance.validate()?;
        let key = instance.definition.key();
        if revisions.insert(key.clone(), &instance.digest).is_some_and(|digest| digest != &instance.digest) {
            return Err(invalid(format!("conflicting module definitions for {key}")));
        }
    }
    Ok(())
}

/// Every instance's sections and circuits are in the project (after loading).
pub fn check_project(project: &Project) -> Result<()> {
    project.module_instances.values().try_for_each(|instance| instance.check_in(project))
}

/// The module definitions a project retains, by `name@revision` (one per key: the instances
/// guarantee there is no ambiguity).
pub fn retained(project: &Project) -> BTreeMap<String, Resolved> {
    project.module_instances.values().map(|instance| (instance.definition.key(), instance.resolved())).collect()
}

fn apply(project: &mut Project, commands: &mut Vec<Command>, command: Command) -> Result<()> {
    project.apply(command.clone()).map_err(|error| invalid(error.to_string()))?;
    commands.push(command);
    Ok(())
}

/// Plan an instantiation on a scratch project: validate everything first, then the canonical
/// section, requirement and template commands. The returned command is one undo step; the
/// caller supplies the identity so a replay stores exactly what was reviewed.
pub fn instantiate(
    project: &Project,
    resolved: Resolved,
    id: Uuid,
    mut configuration: Configuration,
) -> Result<(Command, Instance)> {
    if id.is_nil() || project.module_instances.contains_key(&id) {
        return Err(invalid("missing or duplicate module instance identity"));
    }
    resolved.validate()?;
    configuration.parameters = resolved.definition.values(&configuration.parameters)?;
    configuration.designation = crate::structure::check_name(&configuration.designation)
        .map_err(|_| invalid("the module needs a designation of letters, digits and _ (up to 32)"))?;
    let instance = Instance {
        id,
        digest: resolved.digest()?,
        definition: resolved.definition,
        templates: resolved.templates,
        configuration,
    };
    instance.validate()?;
    instance.check_revision(&project.module_instances)?;
    let configuration = &instance.configuration;
    if configuration.parent.is_some_and(|id| !project.structure.sections.contains_key(&id))
        || configuration.location.is_some_and(|id| !project.structure.locations.contains_key(&id))
    {
        return Err(invalid("unknown parent section or location for the module"));
    }
    if let Some(page) = configuration.numbering_page {
        project.page(page).map_err(|error| invalid(error.to_string()))?;
    }
    if project
        .structure
        .sections
        .values()
        .any(|s| s.parent == configuration.parent && s.name.eq_ignore_ascii_case(&configuration.designation))
    {
        return Err(invalid(format!("a section {} already exists there", configuration.designation)));
    }
    for (name, endpoint) in &configuration.bindings {
        let exists = match endpoint {
            Endpoint::Terminal(id) => project.terminals.contains_key(id),
            Endpoint::Node(id) => project.nodes.contains_key(id),
        };
        if !exists {
            return Err(invalid(format!("interface {name} must bind to an existing terminal or node")));
        }
    }
    // Every derived identity is new: a collision is refused before anything is planned.
    let mut identities: Vec<Uuid> = vec![instance.root_section().0];
    identities.extend(instance.definition.sections.keys().map(|k| instance.section_id(k).0));
    identities.extend(instance.definition.requirements.keys().map(|k| instance.requirement_id(k).0));
    identities.extend(instance.definition.circuits.keys().map(|k| instance.circuit_id(k)));
    if identities.iter().any(|id| {
        project.structure.sections.contains_key(&SectionId(*id))
            || project.structure.retired.contains(id)
            || project.requirements.items.contains_key(&RequirementId(*id))
            || project.template_instances.contains_key(id)
    }) {
        return Err(invalid("a module identity is already in use; choose another instance identity"));
    }

    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let mut root = Section::new(instance.root_section(), &configuration.designation, configuration.parent);
    root.description.clone_from(&instance.definition.title);
    apply(&mut scratch, &mut commands, Command::AddSection(root))?;
    let definition = &instance.definition;
    let order = ordered(
        definition.sections.keys().cloned(),
        |k| definition.sections[k].parent.iter().cloned().collect(),
        "sections",
    )?;
    for key in order {
        let declaration = &definition.sections[&key];
        let parent = Some(instance.section_of(&declaration.parent));
        let mut section = Section::new(instance.section_id(&key), declaration.name.trim(), parent);
        section.description.clone_from(&declaration.description);
        section.safety_related = declaration.safety_related;
        apply(&mut scratch, &mut commands, Command::AddSection(section))?;
    }
    for key in
        ordered(definition.requirements.keys().cloned(), |k| definition.requirement_dependencies(k), "requirements")?
    {
        apply(&mut scratch, &mut commands, Command::PutRequirement(instance.expected_requirement(&key)))?;
    }
    for key in definition.circuit_order()? {
        let circuit = &definition.circuits[&key];
        let template = instance.template(&key).clone();
        let values = template.values(&instance.circuit_values(&key))?;
        let mut ports = BTreeMap::new();
        for (port, entry) in &template.ports {
            if !enabled(&entry.option, &values) {
                continue;
            }
            let binding = circuit
                .ports
                .get(port)
                .ok_or_else(|| invalid(format!("circuit {key}: port {port} is not bound by the module")))?;
            let endpoint = match binding {
                Binding::Interface { name } => configuration.bindings[name],
                Binding::Terminal { circuit: other, device, terminal } => {
                    let id = scratch.template_instances[&instance.circuit_id(other)].terminal_id(device, terminal);
                    if !scratch.terminals.contains_key(&id) {
                        return Err(invalid(format!("circuit {key}: port {port} binds a disabled terminal")));
                    }
                    Endpoint::Terminal(id)
                }
                Binding::Node { circuit: other, node } => {
                    let id = scratch.template_instances[&instance.circuit_id(other)].node_id(node);
                    if !scratch.nodes.contains_key(&id) {
                        return Err(invalid(format!("circuit {key}: port {port} binds a disabled node")));
                    }
                    Endpoint::Node(id)
                }
            };
            ports.insert(port.clone(), endpoint);
        }
        let circuit_configuration = templates::Configuration {
            section: Some(instance.section_of(&circuit.section)),
            location: configuration.location,
            numbering_page: configuration.numbering_page,
            parameters: instance.circuit_values(&key),
            ports,
            products: BTreeMap::new(),
        };
        let (command, created) =
            templates::instantiate(&scratch, template, instance.circuit_id(&key), circuit_configuration)
                .map_err(|error| invalid(format!("circuit {key}: {error}")))?;
        apply(&mut scratch, &mut commands, command)?;
        for (device, requirement) in &circuit.requirements {
            let device = created.device_id(device);
            if scratch.devices.contains_key(&device) {
                let link = Command::LinkRequirement { device, requirement: Some(instance.requirement_id(requirement)) };
                apply(&mut scratch, &mut commands, link)?;
            }
        }
    }
    apply(&mut scratch, &mut commands, Command::AddModuleInstance(Box::new(instance.clone())))?;
    Ok((Command::Batch(commands), instance))
}

/// A planned lifecycle change: commands to apply as one undo step, or the conflicts that need
/// an explicit engineering decision (no commands are planned while there is a conflict).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub commands: Vec<Command>,
    pub conflicts: Vec<String>,
    pub notes: Vec<String>,
}

/// How a parameter change or revision update treats a requirement a person has refined since
/// the module wrote it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refined {
    /// Report a conflict and plan nothing (the default).
    #[default]
    Conflict,
    /// Keep the person's refinement: the requirement isn't changed, and the plan says so.
    Keep,
}

fn circuit_signature(
    instance: &Instance,
    key: &str,
) -> (TemplateRef, Option<String>, Map<Value>, Map<Binding>, Map<String>) {
    let circuit = &instance.definition.circuits[key];
    (
        circuit.template.clone(),
        circuit.section.clone(),
        instance.circuit_values(key),
        circuit.ports.clone(),
        circuit.requirements.clone(),
    )
}

/// Plan a parameter change or a revision update of an existing instance. Supported without a
/// decision: changes to module requirements the module still owns as it wrote them, and new
/// requirements. Anything that would regenerate a circuit (a different template revision,
/// parameter, binding, section or requirement link), change the sections or interfaces, or
/// remove a requirement is a conflict; nothing is regenerated or rebound automatically.
pub fn plan_update(
    project: &Project,
    id: Uuid,
    resolved: Resolved,
    parameters: &Map<Value>,
    refined: Refined,
) -> Result<Plan> {
    let old = project.module_instances.get(&id).ok_or_else(|| invalid(format!("unknown module instance {id}")))?;
    resolved.validate()?;
    if resolved.definition.name != old.definition.name {
        return Err(invalid("an update keeps the module's name; instantiate a different module instead"));
    }
    let mut new = old.clone();
    new.digest = resolved.digest()?;
    if resolved.definition.revision == old.definition.revision && new.digest != old.digest {
        return Err(invalid("a published module revision is immutable; publish a new revision"));
    }
    new.configuration.parameters = resolved.definition.values(parameters)?;
    new.definition = resolved.definition;
    new.templates = resolved.templates;
    new.validate()?;
    new.check_revision(&project.module_instances)?;
    let mut plan = Plan::default();
    let (a, b) = (&old.definition, &new.definition);
    if a.sections != b.sections {
        plan.conflicts.push("the functional sections differ: restructure them explicitly".into());
    }
    if a.interfaces != b.interfaces {
        plan.conflicts.push("the external interfaces differ: rebind them explicitly".into());
    }
    let keys: BTreeSet<&String> = a.circuits.keys().chain(b.circuits.keys()).collect();
    for key in keys {
        match (a.circuits.contains_key(key), b.circuits.contains_key(key)) {
            (true, false) => plan.conflicts.push(format!("circuit {key} would be removed")),
            (false, true) => plan.conflicts.push(format!("circuit {key} would be added")),
            _ => {
                let (before, after) = (circuit_signature(old, key), circuit_signature(&new, key));
                if before.0 != after.0 {
                    plan.conflicts.push(format!(
                        "circuit {key}: template {} would change to {} (no regeneration)",
                        before.0.key(),
                        after.0.key()
                    ));
                }
                if before.2 != after.2 {
                    for (name, value) in &after.2 {
                        if before.2.get(name) != Some(value) {
                            plan.conflicts.push(format!(
                                "circuit {key}: template parameter {name} would change to {} (no regeneration)",
                                value.text()
                            ));
                        }
                    }
                    if before.2.keys().any(|k| !after.2.contains_key(k)) {
                        plan.conflicts.push(format!("circuit {key}: template parameters would be removed"));
                    }
                }
                if before.1 != after.1 || before.3 != after.3 || before.4 != after.4 {
                    plan.conflicts
                        .push(format!("circuit {key}: its section, bindings or requirement links would change"));
                }
            }
        }
    }
    let mut scratch = project.clone();
    let order = ordered(b.requirements.keys().cloned(), |k| b.requirement_dependencies(k), "requirements")?;
    for key in a.requirements.keys().filter(|k| !b.requirements.contains_key(*k)) {
        plan.conflicts.push(format!("requirement {key} would be removed"));
    }
    for key in order {
        let wanted = new.expected_requirement(&key);
        if !a.requirements.contains_key(&key) {
            if scratch.requirements.items.contains_key(&wanted.id) {
                plan.conflicts.push(format!("requirement {key}: derived identity is already in use"));
                continue;
            }
            plan.notes.push(format!("adds requirement {key}"));
            apply(&mut scratch, &mut plan.commands, Command::PutRequirement(wanted))?;
            continue;
        }
        let written = old.expected_requirement(&key);
        let current = project.requirements.items.get(&written.id);
        let current = current.map(|r| {
            let mut r = r.clone();
            for p in r.parameters.values_mut() {
                p.verification = None;
            }
            r
        });
        let changed = without_source(&wanted) != without_source(&written);
        // A revision change also changes the provenance fingerprint. Keep manually
        // refined requirements intact, but advance the source of untouched requirements
        // so later updates do not mistake our own previous revision for manual edits.
        if !changed && (old.digest == new.digest || current.as_ref() != Some(&written)) {
            continue;
        }
        if current.as_ref() == Some(&written) {
            plan.notes.push(if changed {
                format!("updates requirement {key}")
            } else {
                format!("updates requirement {key} provenance; previous verification must be renewed")
            });
            apply(&mut scratch, &mut plan.commands, Command::PutRequirement(wanted))?;
        } else {
            match refined {
                Refined::Keep => plan.notes.push(format!("keeps the manual refinement of requirement {key}")),
                Refined::Conflict => plan.conflicts.push(format!(
                    "requirement {key} was refined or removed after instantiation: decide to keep it, or edit it yourself"
                )),
            }
        }
    }
    if new == *old {
        return Err(invalid("the module instance already has this revision and these parameters"));
    }
    if !plan.conflicts.is_empty() {
        plan.commands.clear();
        return Ok(plan);
    }
    if old.definition.revision != new.definition.revision {
        plan.notes.push(format!("{} becomes {}", old.definition.key(), new.definition.key()));
    }
    apply(&mut scratch, &mut plan.commands, Command::UpdateModuleInstance(Box::new(new)))?;
    Ok(plan)
}

/// A requirement without the provenance source (which names the revision and digest).
fn without_source(requirement: &Requirement) -> Requirement {
    let mut r = requirement.clone();
    for p in r.parameters.values_mut() {
        p.provenance = None;
    }
    r
}

/// Plan removing an instance and everything it created. Only an instance nobody has built on
/// is removed: anything drawn, placed, generated, selected, wired from outside, refined or added
/// to its sections is a conflict, reported and left alone.
pub fn plan_removal(project: &Project, id: Uuid) -> Result<Plan> {
    let instance = project.module_instances.get(&id).ok_or_else(|| invalid(format!("unknown module instance {id}")))?;
    let mut plan = Plan::default();
    let mut devices = BTreeSet::new();
    let mut terminals = BTreeSet::new();
    let mut nodes = BTreeSet::new();
    let mut wires = BTreeSet::new();
    let mut cables = BTreeSet::new();
    let mut requirements = BTreeSet::new();
    let circuits: Vec<_> = instance.definition.circuit_order()?.into_iter().rev().collect();
    for key in &circuits {
        let circuit = project
            .template_instances
            .get(&instance.circuit_id(key))
            .ok_or_else(|| invalid(format!("circuit {key} of the module is missing")))?;
        if circuit.generation.is_some() {
            plan.conflicts.push(format!("circuit {key} has a generated schematic: remove the drawing first"));
        }
        for (name, equipment) in &circuit.template.devices {
            let device = circuit.device_id(name);
            let Some(entry) = project.devices.get(&device) else { continue };
            devices.insert(device);
            for terminal in equipment.terminals.keys() {
                terminals.insert(circuit.terminal_id(name, terminal));
            }
            if equipment.requirement.is_some() {
                requirements.insert(circuit.requirement_id(name));
            }
            let tag = project.full_designation(device);
            if project.functions.values().any(|f| f.device == device) {
                plan.conflicts.push(format!("{tag} is drawn on a schematic"));
            }
            if project.panel_item_of(device).is_some() {
                plan.conflicts.push(format!("{tag} is placed on a layout"));
            }
            if entry.selection.as_ref().is_some_and(|s| Some(s.product) != s.definition)
                || entry.parts.iter().any(|p| {
                    p.product != circuit.definition_id(name)
                        && !circuit.configuration.products.values().any(|q| *q == p.product)
                })
            {
                plan.conflicts.push(format!("{tag} has a selected product: clear the selection first"));
            }
            if entry.section != Some(instance.section_of(&instance.definition.circuits[key].section)) {
                plan.conflicts.push(format!("{tag} was moved to another section"));
            }
        }
        for name in circuit.template.nodes.keys() {
            if project.nodes.contains_key(&circuit.node_id(name)) {
                nodes.insert(circuit.node_id(name));
            }
        }
        for (name, declared) in &circuit.template.wires {
            let id = circuit.wire_id(name);
            wires.insert(id);
            if let Some(wire) = project.undrawn.get(&id) {
                let from = circuit.endpoint(&declared.from)?;
                let to = circuit.endpoint(&declared.to)?;
                if !((wire.from == from && wire.to == to) || (wire.from == to && wire.to == from)) {
                    plan.conflicts.push(format!("circuit {key}: wire {name} has been rewired"));
                }
            }
        }
        for name in circuit.template.cables.keys() {
            if project.cables.contains_key(&circuit.cable_id(name)) {
                cables.insert(circuit.cable_id(name));
            }
        }
    }
    let ours = |end: &Endpoint| match end {
        Endpoint::Terminal(t) => terminals.contains(t),
        Endpoint::Node(n) => nodes.contains(n),
    };
    for wire in project.undrawn.values() {
        if !wires.contains(&wire.id) && (ours(&wire.from) || ours(&wire.to)) {
            plan.conflicts.push(format!(
                "wire {} connects to the module from outside",
                wire.wire_number.clone().unwrap_or_else(|| wire.id.0.to_string())
            ));
        }
    }
    if project.connections.keys().any(|id| wires.contains(id)) {
        plan.conflicts.push("a module wire is drawn on a schematic".into());
    }
    for cable in &cables {
        if project.cable_routes.contains_key(cable) {
            plan.conflicts.push(format!("cable {} has a route or entered length", project.cables[cable].tag));
        }
    }
    let sections: BTreeSet<SectionId> = std::iter::once(instance.root_section())
        .chain(instance.definition.sections.keys().map(|k| instance.section_id(k)))
        .collect();
    let module_requirements: BTreeSet<RequirementId> =
        instance.definition.requirements.keys().map(|k| instance.requirement_id(k)).collect();
    if project.devices.values().any(|d| d.section.is_some_and(|s| sections.contains(&s)) && !devices.contains(&d.id)) {
        plan.conflicts.push("devices were added to the module's sections".into());
    }
    if project
        .structure
        .sections
        .values()
        .any(|s| s.parent.is_some_and(|p| sections.contains(&p)) && !sections.contains(&s.id))
    {
        plan.conflicts.push("sections were added below the module's sections".into());
    }
    if project
        .requirements
        .items
        .values()
        .any(|r| sections.contains(&r.section) && !module_requirements.contains(&r.id) && !requirements.contains(&r.id))
    {
        plan.conflicts.push("requirements were added to the module's sections".into());
    }
    for key in instance.definition.requirements.keys() {
        let written = instance.expected_requirement(key);
        let current = project.requirements.items.get(&written.id).map(|r| {
            let mut r = r.clone();
            for p in r.parameters.values_mut() {
                p.verification = None;
            }
            r
        });
        if current.as_ref() != Some(&written) {
            plan.conflicts.push(format!("requirement {key} was refined after instantiation"));
        }
    }
    if !plan.conflicts.is_empty() {
        plan.conflicts.sort();
        plan.conflicts.dedup();
        return Ok(plan);
    }

    let mut scratch = project.clone();
    let commands = &mut plan.commands;
    // The record goes first, so that undoing the removal restores it last, after what it owns.
    apply(&mut scratch, commands, Command::RemoveModuleInstance(id))?;
    for key in &circuits {
        let circuit = scratch.template_instances[&instance.circuit_id(key)].clone();
        for name in circuit.template.wires.keys() {
            if scratch.undrawn.contains_key(&circuit.wire_id(name)) {
                apply(&mut scratch, commands, Command::RemoveWire(circuit.wire_id(name)))?;
            }
        }
        for (name, equipment) in &circuit.template.devices {
            let device = circuit.device_id(name);
            if !scratch.devices.contains_key(&device) {
                continue;
            }
            for [a, b] in &equipment.bridges {
                let bridge = Bridge::new(circuit.terminal_id(name, a), circuit.terminal_id(name, b));
                if scratch.bridges.contains(&bridge) {
                    apply(&mut scratch, commands, Command::RemoveBridge(bridge))?;
                }
            }
            if scratch.requirements.device_links.contains_key(&device) {
                apply(&mut scratch, commands, Command::LinkRequirement { device, requirement: None })?;
            }
            if scratch.requirements.plc_reservations.contains_key(&device) {
                apply(&mut scratch, commands, Command::ReserveRequirementIo { device, slots: None })?;
            }
            if scratch.safety_related.contains(&device) {
                apply(&mut scratch, commands, Command::SetSafetyRelated { device, related: false })?;
            }
            for terminal in equipment.terminals.keys() {
                let id = circuit.terminal_id(name, terminal);
                if scratch.terminals.contains_key(&id) {
                    apply(&mut scratch, commands, Command::RemoveTerminal(id))?;
                }
            }
            apply(&mut scratch, commands, Command::RemoveDevice(device))?;
            if scratch.parts.contains_key(&circuit.definition_id(name)) {
                apply(&mut scratch, commands, Command::RemovePart(circuit.definition_id(name)))?;
            }
            if scratch.requirements.items.contains_key(&circuit.requirement_id(name)) {
                apply(&mut scratch, commands, Command::RemoveRequirement(circuit.requirement_id(name)))?;
            }
        }
        for name in circuit.template.nodes.keys() {
            if scratch.nodes.contains_key(&circuit.node_id(name)) {
                apply(&mut scratch, commands, Command::RemoveNode(circuit.node_id(name)))?;
            }
        }
        for name in circuit.template.cables.keys() {
            if scratch.cables.contains_key(&circuit.cable_id(name)) {
                apply(&mut scratch, commands, Command::RemoveCable(circuit.cable_id(name)))?;
            }
        }
        apply(&mut scratch, commands, Command::RemoveTemplateInstance(circuit.id))?;
    }
    let definition = &instance.definition;
    let order =
        ordered(definition.requirements.keys().cloned(), |k| definition.requirement_dependencies(k), "requirements")?;
    for key in order.iter().rev() {
        apply(&mut scratch, commands, Command::RemoveRequirement(instance.requirement_id(key)))?;
    }
    let order = ordered(
        definition.sections.keys().cloned(),
        |k| definition.sections[k].parent.iter().cloned().collect(),
        "sections",
    )?;
    for key in order.iter().rev() {
        apply(&mut scratch, commands, Command::RemoveSection(instance.section_id(key)))?;
    }
    apply(&mut scratch, commands, Command::RemoveSection(instance.root_section()))?;
    plan.notes.push(format!(
        "removes {} devices, {} wires and {} circuits of {}",
        devices.len(),
        wires.len(),
        circuits.len(),
        instance.configuration.designation
    ));
    Ok(plan)
}

impl Project {
    /// The module instance commands; out of line to keep the dispatch frame small.
    #[inline(never)]
    pub(crate) fn apply_modules(&mut self, cmd: Command) -> std::result::Result<Command, crate::ModelError> {
        match cmd {
            Command::SetModuleInstances(instances) => {
                validate_instances(&instances)?;
                Ok(Command::SetModuleInstances(std::mem::replace(&mut self.module_instances, instances)))
            }
            Command::AddModuleInstance(instance) => {
                instance.validate()?;
                instance.check_revision(&self.module_instances)?;
                instance.check_in(self)?;
                let id = instance.id;
                if self.module_instances.contains_key(&id) {
                    return Err(crate::ModelError::DuplicateId(id));
                }
                self.module_instances.insert(id, *instance);
                Ok(Command::RemoveModuleInstance(id))
            }
            Command::RemoveModuleInstance(id) => {
                let instance = self
                    .module_instances
                    .remove(&id)
                    .ok_or_else(|| invalid(format!("unknown module instance {id}")))?;
                Ok(Command::AddModuleInstance(Box::new(instance)))
            }
            Command::UpdateModuleInstance(instance) => {
                instance.validate()?;
                instance.check_revision(&self.module_instances)?;
                instance.check_in(self)?;
                let old = self
                    .module_instances
                    .get(&instance.id)
                    .ok_or_else(|| invalid(format!("unknown module instance {}", instance.id)))?;
                if old.definition.name != instance.definition.name
                    || (old.definition.revision == instance.definition.revision && old.digest != instance.digest)
                {
                    return Err(invalid("a published module revision is immutable; publish a new revision").into());
                }
                if old.configuration.bindings != instance.configuration.bindings
                    || old.configuration.designation != instance.configuration.designation
                    || old.configuration.parent != instance.configuration.parent
                    || old.configuration.location != instance.configuration.location
                    || old.configuration.numbering_page != instance.configuration.numbering_page
                {
                    return Err(invalid("an update keeps the module's place and bindings").into());
                }
                let old = self
                    .module_instances
                    .insert(instance.id, *instance)
                    .ok_or_else(|| invalid("unknown module instance"))?;
                Ok(Command::UpdateModuleInstance(Box::new(old)))
            }
            _ => Err(invalid("not a module instance command").into()),
        }
    }
}

#[cfg(test)]
mod tests;
