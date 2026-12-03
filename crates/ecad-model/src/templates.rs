//! Revisioned circuit definitions and drawing-independent instantiation (M12, D8).

use crate::connectivity::{Bridge, GroupId};
use crate::product::{Origin, ProductFunction, ProductKind, Provenance, Selection};
use crate::requirements::{ParameterValue, Requirement, RequirementId, RequirementKind};
use crate::{
    Cable, CableCore, CableId, ChannelData, Command, ConnectionId, Device, DeviceId, Endpoint, LocationId, NodeEntry,
    NodeId, NodeKind, PageId, PartRef, Point, ProductId, Project, Rotation, SectionId, SymbolId, TerminalEntry,
    TerminalId, Wire, WireSpec,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub mod standard;

type Map<T> = BTreeMap<String, T>;

#[derive(Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct TemplateError(String);

type Result<T> = std::result::Result<T, TemplateError>;

pub(crate) fn invalid(reason: impl Into<String>) -> TemplateError {
    TemplateError(reason.into())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Value {
    Boolean { value: bool },
    Count { value: u32 },
    Text { value: String },
    Choice { value: String },
    Quantity { value: f64, unit: String },
}

impl Value {
    pub(crate) fn accepts(&self, value: &Self, choices: &[String]) -> bool {
        match (self, value) {
            (Self::Boolean { .. }, Self::Boolean { .. }) | (Self::Count { .. }, Self::Count { .. }) => true,
            (Self::Text { .. }, Self::Text { value }) => value.len() <= 4096,
            (Self::Choice { .. }, Self::Choice { value }) => choices.contains(value),
            (Self::Quantity { unit, .. }, Self::Quantity { value, unit: source }) => {
                crate::requirements::ParameterValue::Quantity { value: *value, unit: source.clone() }
                    .quantity_in(unit)
                    .is_some()
            }
            _ => false,
        }
    }

    pub(crate) fn requirement_value(&self) -> ParameterValue {
        match self {
            Self::Boolean { value } => ParameterValue::Boolean { value: *value },
            Self::Count { value } => ParameterValue::Count { value: *value },
            Self::Text { value } | Self::Choice { value } => ParameterValue::Text { text: value.clone() },
            Self::Quantity { value, unit } => ParameterValue::Quantity { value: *value, unit: unit.clone() },
        }
    }

    pub(crate) fn text(&self) -> String {
        match self {
            Self::Boolean { value } => value.to_string(),
            Self::Count { value } => value.to_string(),
            Self::Text { value } | Self::Choice { value } => value.clone(),
            Self::Quantity { value, unit } => format!("{value} {unit}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub default: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terminal {
    pub designation: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub point: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<ChannelData>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementDraft {
    pub kind: RequirementKind,
    /// Requirement parameter key to template parameter key.
    pub parameters: Map<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Equipment {
    pub role: String,
    pub tag_prefix: String,
    pub product_class: String,
    pub description: String,
    #[serde(default)]
    pub safety_related: bool,
    #[serde(default)]
    pub terminals: Map<Terminal>,
    #[serde(default)]
    pub bridges: Vec<[String; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirement: Option<RequirementDraft>,
    #[serde(default)]
    pub option: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub kind: NodeKind,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub option: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum End {
    Terminal { device: String, terminal: String },
    Node { key: String },
    Port { key: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conductor {
    pub from: End,
    pub to: End,
    #[serde(default)]
    pub option: Option<String>,
    #[serde(default)]
    pub cross_section: String,
    #[serde(default)]
    pub colour: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cable_core: Option<LocalCore>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalCore {
    pub cable: String,
    pub core: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CableDefinition {
    pub kind: String,
    pub cores: u32,
    #[serde(default)]
    pub shielded: bool,
    #[serde(default)]
    pub option: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    /// A binding may connect to an existing device terminal, a node, or either.
    pub kind: PortKind,
    #[serde(default)]
    pub option: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PortKind {
    Terminal,
    Node,
    Either,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drawing {
    pub symbol: SymbolId,
    pub at: Point,
    #[serde(default)]
    pub rotation: Rotation,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
    /// Symbol point keys mapped to local electrical identities.
    pub points: Map<End>,
    #[serde(default)]
    pub option: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub name: String,
    pub revision: u32,
    pub title: String,
    #[serde(default)]
    pub parameters: Map<Parameter>,
    #[serde(default)]
    pub devices: Map<Equipment>,
    #[serde(default)]
    pub nodes: Map<Node>,
    #[serde(default)]
    pub ports: Map<Port>,
    #[serde(default)]
    pub wires: Map<Conductor>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cables: Map<CableDefinition>,
    #[serde(default)]
    pub drawings: Map<Drawing>,
    /// Optional intermediate points in the relative drawing for each wire.
    #[serde(default)]
    pub routes: Map<Vec<Point>>,
    /// Pinned symbol definitions for the relative drawing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub symbols: Map<crate::SymbolDef>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    #[serde(default)]
    pub section: Option<SectionId>,
    #[serde(default)]
    pub location: Option<LocationId>,
    /// Context for page-based tag and wire formats. No drawing is created there.
    #[serde(default)]
    pub numbering_page: Option<PageId>,
    #[serde(default)]
    pub parameters: Map<Value>,
    #[serde(default)]
    pub ports: Map<Endpoint>,
    /// Products already present in the project, keyed by local device.
    #[serde(default)]
    pub products: Map<ProductId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub id: Uuid,
    pub digest: String,
    pub template: Template,
    /// Contains the effective parameters, including defaults.
    pub configuration: Configuration,
    /// Full last-generated values. Missing drawings with a stored value are deletion overrides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<crate::generation::GeneratedPage>,
}

pub type Instances = BTreeMap<Uuid, Instance>;

pub(crate) fn key(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

pub(crate) fn revision_name(value: &str) -> bool {
    value.len() <= 160 && value.contains('.') && value.split('.').all(key)
}

pub(crate) fn derived(id: Uuid, kind: &str, name: &str) -> Uuid {
    Uuid::new_v5(&id, format!("{kind}/{name}").as_bytes())
}

impl Instance {
    pub(crate) fn endpoint(&self, end: &End) -> Result<Endpoint> {
        match end {
            End::Terminal { device, terminal } => Ok(Endpoint::Terminal(self.terminal_id(device, terminal))),
            End::Node { key } => Ok(Endpoint::Node(self.node_id(key))),
            End::Port { key } => {
                self.configuration.ports.get(key).copied().ok_or_else(|| invalid(format!("unbound port {key}")))
            }
        }
    }

    pub fn device_id(&self, key: &str) -> DeviceId {
        DeviceId(derived(self.id, "device", key))
    }

    pub fn node_id(&self, key: &str) -> NodeId {
        NodeId(derived(self.id, "node", key))
    }

    pub fn terminal_id(&self, device: &str, terminal: &str) -> TerminalId {
        TerminalId(derived(self.id, "terminal", &format!("{device}/{terminal}")))
    }

    pub fn cable_id(&self, key: &str) -> CableId {
        CableId(derived(self.id, "cable", key))
    }

    pub fn wire_id(&self, key: &str) -> ConnectionId {
        ConnectionId(derived(self.id, "wire", key))
    }

    /// The generic product definition created for a local device without a selected product.
    pub fn definition_id(&self, key: &str) -> ProductId {
        ProductId(derived(self.id, "definition", key))
    }

    /// The equipment requirement created from a local device's requirement draft.
    pub fn requirement_id(&self, key: &str) -> RequirementId {
        RequirementId(derived(self.id, "requirement", key))
    }

    /// The effective values of the stored configuration (they include defaults).
    pub fn values(&self) -> &Map<Value> {
        &self.configuration.parameters
    }

    pub(crate) fn check_revision(&self, instances: &Instances) -> Result<()> {
        if instances.values().any(|existing| {
            existing.template.name == self.template.name
                && existing.template.revision == self.template.revision
                && existing.digest != self.digest
        }) {
            return Err(invalid(format!(
                "conflicting definitions for {}@{}",
                self.template.name, self.template.revision
            )));
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<()> {
        self.template.validate()?;
        if self.id.is_nil() || self.digest != self.template.digest()? {
            return Err(invalid("invalid template instance identity or revision digest"));
        }
        let values = self.template.values(&self.configuration.parameters)?;
        if values != self.configuration.parameters {
            return Err(invalid("template instance is missing effective parameters"));
        }
        self.template.check_bindings(&values, &self.configuration)?;
        self.template.check_expansions(&values)?;
        if let Some(generation) = &self.generation {
            generation.validate(self)?;
        }
        Ok(())
    }
}

pub fn validate_instances(instances: &Instances) -> Result<()> {
    let mut revisions = BTreeMap::new();
    for (&id, instance) in instances {
        if id != instance.id {
            return Err(invalid("template instance key does not match its identity"));
        }
        instance.validate()?;
        let key = (&instance.template.name, instance.template.revision);
        if revisions.insert(key, &instance.digest).is_some_and(|digest| digest != &instance.digest) {
            return Err(invalid(format!("conflicting definitions for {}@{}", key.0, key.1)));
        }
    }
    Ok(())
}

pub(crate) fn enabled(option: &Option<String>, values: &Map<Value>) -> bool {
    option.as_ref().is_none_or(|name| matches!(values.get(name), Some(Value::Boolean { value: true })))
}

fn substitute(text: &str, values: &Map<Value>) -> Result<String> {
    fn append(result: &mut String, text: &str) -> Result<()> {
        if text.len() > 4096 - result.len() {
            return Err(invalid("expanded template text exceeds 4096 bytes"));
        }
        result.push_str(text);
        Ok(())
    }
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        let (name, remainder) = after.split_once('}').ok_or_else(|| invalid("unclosed template substitution"))?;
        let value = values.get(name).ok_or_else(|| invalid(format!("unknown template parameter {name}")))?;
        append(&mut result, before)?;
        append(&mut result, &value.text())?;
        rest = remainder;
    }
    append(&mut result, rest)?;
    Ok(result)
}

impl Template {
    pub fn digest(&self) -> Result<String> {
        crate::content_hash::sha256_json(self).map_err(|error| invalid(error.to_string()))
    }

    pub(crate) fn values(&self, supplied: &Map<Value>) -> Result<Map<Value>> {
        if let Some(name) = supplied.keys().find(|name| !self.parameters.contains_key(*name)) {
            return Err(invalid(format!("unknown template parameter {name}")));
        }
        self.parameters
            .iter()
            .map(|(name, parameter)| {
                let value = supplied.get(name).unwrap_or(&parameter.default);
                if parameter.default.accepts(value, &parameter.choices) {
                    Ok((name.clone(), value.clone()))
                } else {
                    Err(invalid(format!("invalid value for template parameter {name}")))
                }
            })
            .collect()
    }

    fn end_option(&self, end: &End) -> Result<&Option<String>> {
        let option = match end {
            End::Terminal { device, terminal } => {
                self.devices.get(device).and_then(|d| d.terminals.get(terminal).map(|_| &d.option))
            }
            End::Node { key } => self.nodes.get(key).map(|n| &n.option),
            End::Port { key } => self.ports.get(key).map(|p| &p.option),
        };
        option.ok_or_else(|| invalid(format!("unknown template endpoint {end:?}")))
    }

    pub fn validate(&self) -> Result<()> {
        if !revision_name(&self.name) || self.revision == 0 || self.title.trim().is_empty() {
            return Err(invalid("template requires a namespaced name, positive revision and title"));
        }
        if self.name.starts_with("iec.") {
            let bytes = standard::definition(&self.name, self.revision)
                .ok_or_else(|| invalid("the iec namespace is reserved for built-in template revisions"))?;
            let canonical: Template = serde_json::from_str(bytes).map_err(|error| invalid(error.to_string()))?;
            if self.digest()? != canonical.digest()? {
                return Err(invalid(format!(
                    "conflicting definitions for {}@{} (built-in revision)",
                    self.name, self.revision
                )));
            }
        }
        let keys = self
            .parameters
            .keys()
            .chain(self.devices.keys())
            .chain(self.nodes.keys())
            .chain(self.ports.keys())
            .chain(self.wires.keys())
            .chain(self.drawings.keys())
            .chain(self.cables.keys());
        if keys.into_iter().any(|name| !key(name)) {
            return Err(invalid("invalid local template key"));
        }
        if self.devices.is_empty() && self.nodes.is_empty() && self.wires.is_empty() {
            return Err(invalid("template circuit is empty"));
        }
        if self.cables.len() > 128
            || self.symbols.len() > 128
            || self.parameters.len() > 64
            || self.devices.len() > 128
            || self.ports.len() > 256
            || self.nodes.len() > 512
            || self.wires.len() > 2048
            || self.drawings.len() > 512
            || self.devices.values().map(|d| d.terminals.len()).sum::<usize>() > 2048
            || self.routes.values().map(Vec::len).sum::<usize>() > 8192
        {
            return Err(invalid("template exceeds circuit size limits"));
        }
        let defaults = self.values(&Map::new())?;
        let check_option = |option: &Option<String>| {
            if let Some(name) = option
                && !matches!(defaults.get(name), Some(Value::Boolean { .. }))
            {
                return Err(invalid(format!("option {name} must name a boolean parameter")));
            }
            Ok(())
        };
        let check_end = |end: &End, option: &Option<String>| {
            let dependency = self.end_option(end)?;
            if dependency.is_some() && dependency != option {
                return Err(invalid(format!("endpoint {end:?} requires its enclosing block to use the same option")));
            }
            Ok(())
        };
        for device in self.devices.values() {
            check_option(&device.option)?;
            if device.role.trim().is_empty()
                || !device.tag_prefix.strip_prefix('-').is_some_and(key)
                || device.product_class.trim().is_empty()
                || device.terminals.is_empty()
            {
                return Err(invalid("template device requires a role, tag prefix, class and terminals"));
            }
            substitute(&device.description, &defaults)?;
            if let Some(requirement) = &device.requirement
                && requirement.parameters.iter().any(|(target, source)| !key(target) || !defaults.contains_key(source))
            {
                return Err(invalid("invalid requirement parameter substitution"));
            }
            let mut points = BTreeSet::new();
            for (name, terminal) in &device.terminals {
                if !key(name)
                    || terminal.designation.trim().is_empty()
                    || (!terminal.group.is_empty() && !key(&terminal.group))
                {
                    return Err(invalid("invalid template terminal"));
                }
                let group = if terminal.group.is_empty() { name } else { &terminal.group };
                if !points.insert((group, &terminal.point)) {
                    return Err(invalid("duplicate point within a template terminal group"));
                }
            }
            let mut bridges = BTreeSet::new();
            for [a, b] in &device.bridges {
                let pair = if a < b { (a, b) } else { (b, a) };
                if a == b
                    || !device.terminals.contains_key(a)
                    || !device.terminals.contains_key(b)
                    || !bridges.insert(pair)
                {
                    return Err(invalid("invalid or duplicate template bridge"));
                }
            }
        }
        for node in self.nodes.values() {
            check_option(&node.option)?;
            let name = substitute(&node.name, &defaults)?;
            if node.kind != NodeKind::Junction && name.trim().is_empty() {
                return Err(invalid("a potential or interruption requires a name"));
            }
        }
        for port in self.ports.values() {
            check_option(&port.option)?;
        }
        for cable in self.cables.values() {
            check_option(&cable.option)?;
            if cable.cores == 0 {
                return Err(invalid("template cables need at least one core"));
            }
        }
        let mut used_cores = BTreeMap::<&str, BTreeSet<&str>>::new();
        for wire in self.wires.values() {
            check_option(&wire.option)?;
            check_end(&wire.from, &wire.option)?;
            check_end(&wire.to, &wire.option)?;
            if let Some(core) = &wire.cable_core {
                let cable = self.cables.get(&core.cable).ok_or_else(|| invalid("wire names an unknown cable"))?;
                let used = used_cores.entry(&core.cable).or_default();
                if (cable.option.is_some() && cable.option != wire.option)
                    || core.core.trim().is_empty()
                    || !used.insert(&core.core)
                    || used.len() > cable.cores as usize
                {
                    return Err(invalid("invalid, duplicate or exhausted cable core"));
                }
            }
            if wire.from == wire.to {
                return Err(invalid("a template wire cannot connect an endpoint to itself"));
            }
        }
        for (name, symbol) in &self.symbols {
            if name != &symbol.id.0 || !revision_name(name) {
                return Err(invalid("invalid template symbol identity"));
            }
            if symbol.connection_points.len() > 256 || symbol.graphics.len() > 4096 {
                return Err(invalid("template symbol exceeds size limits"));
            }
            let mut names = BTreeSet::new();
            if symbol.connection_points.iter().any(|point| point.name.trim().is_empty() || !names.insert(&point.name)) {
                return Err(invalid("template symbol has empty or duplicate connection-point names"));
            }
        }
        for drawing in self.drawings.values() {
            let symbol = self
                .symbols
                .get(&drawing.symbol.0)
                .ok_or_else(|| invalid(format!("missing definition for symbol {}", drawing.symbol.0)))?;
            if !symbol
                .connection_points
                .iter()
                .map(|point| &point.name)
                .collect::<BTreeSet<_>>()
                .eq(&drawing.points.keys().collect())
            {
                return Err(invalid(format!(
                    "symbol {} needs exactly one mapping per connection point",
                    drawing.symbol.0
                )));
            }
            check_option(&drawing.option)?;
            if drawing.points.is_empty() {
                return Err(invalid("a template symbol requires connection point mappings"));
            }
            let node_kind = crate::connectivity::node_kind(symbol);
            let mut local_nodes = BTreeSet::new();
            let mut local_devices = BTreeSet::new();
            let mut local_terminals = BTreeSet::new();
            for end in drawing.points.values() {
                check_end(end, &drawing.option)?;
                match end {
                    End::Terminal { device, terminal } if node_kind.is_none() => {
                        local_devices.insert(device);
                        if !local_terminals.insert((device, terminal)) {
                            return Err(invalid("drawing maps multiple points to one terminal"));
                        }
                    }
                    End::Node { key } if node_kind == Some(self.nodes[key].kind) => {
                        local_nodes.insert(key);
                    }
                    End::Port { key }
                        if match self.ports[key].kind {
                            PortKind::Either => true,
                            PortKind::Terminal => node_kind.is_none(),
                            PortKind::Node => node_kind.is_some(),
                        } => {}
                    _ => return Err(invalid("drawing endpoint is incompatible with its symbol role")),
                }
            }
            if local_devices.len() > 1 || local_nodes.len() > 1 {
                return Err(invalid("drawing must show exactly one device or node"));
            }
        }
        if self.routes.keys().any(|name| !self.wires.contains_key(name)) {
            return Err(invalid("template route does not name a wire"));
        }
        crate::finite::check(self).map_err(|e| invalid(format!("invalid template geometry or quantity at {}", e.0)))
    }

    fn check_expansions(&self, values: &Map<Value>) -> Result<()> {
        for device in self.devices.values().filter(|d| enabled(&d.option, values)) {
            substitute(&device.description, values)?;
        }
        for node in self.nodes.values().filter(|n| enabled(&n.option, values)) {
            let name = substitute(&node.name, values)?;
            if node.kind != NodeKind::Junction && name.trim().is_empty() {
                return Err(invalid("a potential or interruption requires a name"));
            }
        }
        Ok(())
    }

    fn check_bindings(&self, values: &Map<Value>, configuration: &Configuration) -> Result<()> {
        for (name, port) in &self.ports {
            let bound = configuration.ports.get(name);
            if enabled(&port.option, values) {
                match (port.kind, bound) {
                    (PortKind::Either, Some(_))
                    | (PortKind::Terminal, Some(Endpoint::Terminal(_)))
                    | (PortKind::Node, Some(Endpoint::Node(_))) => (),
                    _ => return Err(invalid(format!("missing or wrong endpoint type for port {name}"))),
                }
            } else if bound.is_some() {
                return Err(invalid(format!("cannot bind disabled port {name}")));
            }
        }
        if let Some(name) = configuration.ports.keys().find(|name| !self.ports.contains_key(*name)) {
            return Err(invalid(format!("unknown template port {name}")));
        }
        for name in configuration.products.keys() {
            if !self.devices.get(name).is_some_and(|d| enabled(&d.option, values)) {
                return Err(invalid(format!("product assigned to unknown or disabled device {name}")));
            }
        }
        Ok(())
    }
}

/// Plan on a scratch project using canonical commands and numbering. The returned command is
/// one undo step. The caller supplies the identity so replay stores exactly what was reviewed.
pub fn instantiate(
    project: &Project,
    template: Template,
    id: Uuid,
    mut configuration: Configuration,
) -> Result<(Command, Instance)> {
    if id.is_nil() || project.template_instances.contains_key(&id) {
        return Err(invalid("missing or duplicate template instance identity"));
    }
    template.validate()?;
    configuration.parameters = template.values(&configuration.parameters)?;
    template.check_bindings(&configuration.parameters, &configuration)?;
    template.check_expansions(&configuration.parameters)?;
    if configuration.section.is_some_and(|id| !project.structure.sections.contains_key(&id))
        || configuration.location.is_some_and(|id| !project.structure.locations.contains_key(&id))
    {
        return Err(invalid("unknown section or location for template instance"));
    }
    let page = configuration.numbering_page.unwrap_or(PageId::from_u128(0));
    if configuration.numbering_page.is_some() {
        project.page(page).map_err(|error| invalid(error.to_string()))?;
    } else {
        let values = &configuration.parameters;
        let tags_use_page = project.naming.tag_format.contains("{page}")
            && template.devices.values().any(|device| enabled(&device.option, values));
        let wires_use_page = project.naming.wire_format.contains("{page}")
            && template.wires.values().any(|wire| enabled(&wire.option, values));
        if tags_use_page || wires_use_page {
            return Err(invalid("page-based numbering requires a numbering page"));
        }
    }
    for (name, endpoint) in &configuration.ports {
        let exists = match endpoint {
            Endpoint::Terminal(id) => project.terminals.contains_key(id),
            Endpoint::Node(id) => project.nodes.contains_key(id),
        };
        if !exists {
            return Err(invalid(format!("port {name} must bind to an existing endpoint")));
        }
    }
    let instance = Instance { id, digest: template.digest()?, template, configuration, generation: None };
    let mut scratch = project.clone();
    let mut commands = Vec::new();
    let values = &instance.configuration.parameters;
    let section = instance.configuration.section;
    for (name, entry) in &instance.template.cables {
        if enabled(&entry.option, values) {
            let tag = scratch.new_cable_tag("-W");
            let cable = Cable {
                id: instance.cable_id(name),
                tag,
                kind: entry.kind.clone(),
                cores: entry.cores,
                shielded: entry.shielded,
                core_size: String::new(),
            };
            apply(&mut scratch, &mut commands, Command::AddCable(cable))?;
        }
    }
    for (name, equipment) in &instance.template.devices {
        if !enabled(&equipment.option, values) {
            continue;
        }
        let id = instance.device_id(name);
        let tag = scratch.new_device_tag(&equipment.tag_prefix, page, section, instance.configuration.location);
        let mut device = Device::new(id, &tag, &substitute(&equipment.description, values)?);
        device.section = section;
        device.location = instance.configuration.location;
        device.qualified_label = !scratch.tag_scope.is_project();
        let product_id = if let Some(product_id) = instance.configuration.products.get(name).copied() {
            let product =
                scratch.parts.get(&product_id).ok_or_else(|| invalid(format!("unknown product for {name}")))?;
            if product.mechanical || product.class != equipment.product_class || product.kind != ProductKind::Generic {
                return Err(invalid(format!(
                    "device {name} requires a generic electrical product of class {}",
                    equipment.product_class
                )));
            }
            let pattern = product.terminal_pattern();
            if !pattern.is_empty() && equipment.terminals.values().any(|t| !pattern.contains(&t.designation)) {
                return Err(invalid(format!("product for {name} has an incompatible terminal pattern")));
            }
            product_id
        } else {
            let id = instance.definition_id(name);
            let mut product = crate::Part::new(&format!("template:{}:{name}", instance.id));
            product.id = id;
            product.kind = ProductKind::Generic;
            product.class.clone_from(&equipment.product_class);
            product.description.clone_from(&device.description);
            product.safety = equipment.safety_related;
            let terminals: BTreeSet<_> = equipment.terminals.values().map(|t| t.designation.clone()).collect();
            product.functions.push(ProductFunction {
                kind: crate::product::FunctionKind::Other,
                terminals: terminals.into_iter().collect(),
                symbol: None,
                description: String::new(),
            });
            apply(&mut scratch, &mut commands, Command::AddPart(product))?;
            id
        };
        device.parts.push(PartRef::to(product_id, 1));
        device.selection = Some(Selection { product: product_id, definition: Some(product_id), accepted: Vec::new() });
        let description = device.description.clone();
        apply(&mut scratch, &mut commands, Command::AddDevice(device))?;
        if let Some(draft) = &equipment.requirement {
            let section =
                section.ok_or_else(|| invalid(format!("equipment requirement for {name} needs a section")))?;
            let id_requirement = instance.requirement_id(name);
            if scratch.requirements.items.contains_key(&id_requirement) {
                return Err(invalid(format!("duplicate generated requirement for {name}")));
            }
            let source = format!("{}@{} ({})", instance.template.name, instance.template.revision, instance.digest);
            let parameters = draft
                .parameters
                .iter()
                .map(|(target, source_key)| {
                    let value = values.get(source_key).map(Value::requirement_value);
                    (
                        target.clone(),
                        crate::requirements::Parameter {
                            value,
                            derived_from: None,
                            etim_feature: None,
                            provenance: Some(Provenance::new(Origin::Suggested, "circuit template", &source, "")),
                            verification: None,
                        },
                    )
                })
                .collect();
            let requirement = Requirement {
                id: id_requirement,
                kind: draft.kind,
                section,
                location: instance.configuration.location,
                description,
                quantity: 1,
                etim_class: None,
                parameters,
            };
            apply(&mut scratch, &mut commands, Command::PutRequirement(requirement))?;
            apply(
                &mut scratch,
                &mut commands,
                Command::LinkRequirement { device: id, requirement: Some(id_requirement) },
            )?;
        }
        if equipment.safety_related {
            apply(&mut scratch, &mut commands, Command::SetSafetyRelated { device: id, related: true })?;
        }
        for (local, terminal) in &equipment.terminals {
            let group = if terminal.group.is_empty() { local } else { &terminal.group };
            let mut channel = terminal.channel.clone();
            if let Some(channel) = &mut channel
                && channel.address.is_empty()
            {
                channel.address = scratch.next_address(channel.kind);
            }
            let terminal = TerminalEntry {
                id: instance.terminal_id(name, local),
                device: id,
                group: GroupId(derived(instance.id, "group", &format!("{name}/{group}"))),
                point: terminal.point.clone(),
                designation: terminal.designation.clone(),
                channel,
                unreconciled: false,
            };
            apply(&mut scratch, &mut commands, Command::AddTerminal(terminal))?;
        }
        for [a, b] in &equipment.bridges {
            let bridge = Bridge::new(instance.terminal_id(name, a), instance.terminal_id(name, b));
            apply(&mut scratch, &mut commands, Command::AddBridge(bridge))?;
        }
    }
    for (name, entry) in &instance.template.nodes {
        if enabled(&entry.option, values) {
            let mut node = NodeEntry::new(instance.node_id(name), entry.kind, &substitute(&entry.name, values)?);
            node.scope = instance.id.to_string();
            apply(&mut scratch, &mut commands, Command::AddNode(node))?;
        }
    }
    for (name, conductor) in &instance.template.wires {
        if enabled(&conductor.option, values) {
            let from = instance.endpoint(&conductor.from)?;
            let to = instance.endpoint(&conductor.to)?;
            let wire = Wire {
                id: instance.wire_id(name),
                from,
                to,
                wire_number: Some(scratch.number_for_undrawn_wire(page, from, to)),
                spec: WireSpec {
                    cross_section: conductor.cross_section.clone(),
                    colour: conductor.colour.clone(),
                    cable: conductor
                        .cable_core
                        .as_ref()
                        .map(|core| CableCore { cable: instance.cable_id(&core.cable), core: core.core.clone() }),
                },
            };
            apply(&mut scratch, &mut commands, Command::AddWire(wire))?;
        }
    }
    // Resolve external ports before admitting drawing contracts. M13 must be able to
    // represent these bindings with the canonical single-owner Function model.
    let mut junctions = BTreeSet::new();
    for drawing in instance.template.drawings.values().filter(|d| enabled(&d.option, values)) {
        let symbol = &instance.template.symbols[&drawing.symbol.0];
        let resolved = drawing
            .points
            .iter()
            .map(|(point, end)| Ok((point.clone(), instance.endpoint(end)?)))
            .collect::<Result<Map<Endpoint>>>()?;
        if let Some(kind) = crate::connectivity::node_kind(symbol) {
            let mut nodes = BTreeSet::new();
            for end in resolved.values() {
                match end {
                    Endpoint::Node(id) if scratch.nodes.get(id).is_some_and(|node| node.kind == kind) => {
                        nodes.insert(*id);
                    }
                    _ => return Err(invalid("drawing endpoint is incompatible with its node symbol")),
                }
            }
            if nodes.len() != 1 {
                return Err(invalid("drawing must show exactly one node"));
            }
            if kind == NodeKind::Junction && nodes.iter().any(|id| !junctions.insert(*id)) {
                return Err(invalid("junction cannot be drawn twice"));
            }
        } else {
            let mut terminals = BTreeMap::new();
            let mut ids = BTreeSet::new();
            let mut devices = BTreeSet::new();
            let mut channels = Vec::new();
            for (point, end) in resolved {
                let Endpoint::Terminal(id) = end else {
                    return Err(invalid("device drawing requires terminal bindings"));
                };
                let terminal = scratch.terminals.get(&id).ok_or_else(|| invalid("drawing terminal does not exist"))?;
                if !ids.insert(id) {
                    return Err(invalid("drawing maps multiple points to one terminal"));
                }
                devices.insert(terminal.device);
                if let Some(channel) = &terminal.channel {
                    channels.push(channel.kind);
                }
                terminals.insert(point, id);
            }
            if devices.len() != 1 {
                return Err(invalid("drawing must show exactly one device"));
            }
            match symbol.role {
                crate::symbol::Role::PlcChannel { kind } if channels.as_slice() == [kind] => (),
                crate::symbol::Role::PlcChannel { .. } => {
                    return Err(invalid("drawing has an incompatible PLC channel"));
                }
                _ if !channels.is_empty() => return Err(invalid("PLC channel requires a PLC channel symbol")),
                _ => (),
            }
            if crate::connectivity::symbol_bridges(symbol, &terminals)
                .iter()
                .any(|bridge| !scratch.bridges.contains(bridge))
            {
                return Err(invalid("drawing depicts a bridge absent from the model"));
            }
        }
    }
    if commands.is_empty() {
        return Err(invalid("all template blocks are disabled"));
    }
    apply(&mut scratch, &mut commands, Command::AddTemplateInstance(Box::new(instance.clone())))?;
    Ok((Command::Batch(commands), instance))
}

fn apply(project: &mut Project, commands: &mut Vec<Command>, command: Command) -> Result<()> {
    project.apply(command.clone()).map_err(|error| invalid(error.to_string()))?;
    commands.push(command);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::numbering::{Record, TagScope};
    use crate::structure::Section;
    use crate::{Identifier, Naming, WireNumbering};

    fn bind(project: &mut Project, configuration: &mut Configuration, name: &str) {
        let id = NodeId::new();
        project.apply(Command::AddNode(NodeEntry::new(id, NodeKind::Potential, name))).unwrap();
        configuration.ports.insert(name.into(), Endpoint::Node(id));
    }

    fn destination(template: &Template) -> (Project, Configuration) {
        let mut project = Project::new("Template test");
        let mut configuration = Configuration::default();
        for (name, port) in &template.ports {
            if port.option.is_none() {
                bind(&mut project, &mut configuration, name);
            }
        }
        (project, configuration)
    }

    #[test]
    fn builtins_create_only_canonical_undrawn_entities_and_undo_exactly() {
        for name in standard::NAMES {
            let template = standard::get(name, 1).unwrap_or_else(|e| panic!("{name}: {e}"));
            let (mut project, configuration) = destination(&template);
            let before = project.clone();
            let id = Uuid::from_u128(78);
            let (command, instance) = instantiate(&project, template.clone(), id, configuration.clone())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let undo = project.apply(command.clone()).unwrap();
            assert!(project.functions.is_empty() && project.connections.is_empty());
            assert!(project.netlist().is_complete());
            assert_eq!(project.devices.len(), template.devices.len());
            assert_eq!(project.template_instances.get(&id), Some(&instance));
            assert!(instantiate(&project, template.clone(), id, configuration.clone()).is_err());
            project.apply(undo).unwrap();
            assert_eq!(project, before, "{name}");
            let repeat = instantiate(&project, template, id, configuration).unwrap().0;
            assert_eq!(repeat, command, "{name}");
        }
    }

    #[test]
    fn options_refuse_hidden_ports_and_incomplete_bindings_atomically() {
        let template = standard::get("iec.supply", 1).unwrap();
        let (mut project, mut config) = destination(&template);
        bind(&mut project, &mut config, "N_source");
        let id = Uuid::from_u128(100);
        assert!(
            instantiate(&project, template.clone(), id, config.clone()).unwrap_err().to_string().contains("disabled")
        );
        config.parameters.insert("neutral".into(), Value::Boolean { value: true });
        assert!(
            instantiate(&project, template.clone(), id, config.clone()).unwrap_err().to_string().contains("N_load")
        );
        bind(&mut project, &mut config, "N_load");
        let before = project.clone();
        let (command, _) = instantiate(&project, template, id, config).unwrap();
        assert_eq!(project, before);
        project.apply(command).unwrap();
        assert_eq!(project.undrawn.len(), 7);
    }

    #[test]
    fn scoped_allocation_and_potential_numbering_keep_existing_identifiers() {
        let template = standard::get("iec.lamp", 1).unwrap();
        let (mut project, mut config) = destination(&template);
        let a = SectionId::new();
        let b = SectionId::new();
        project.apply(Command::AddSection(Section::new(a, "A", None))).unwrap();
        project.apply(Command::AddSection(Section::new(b, "B", None))).unwrap();
        project.apply(Command::SetTagScope(TagScope::Section)).unwrap();
        project
            .apply(Command::SetNaming(Naming { wire_numbering: WireNumbering::PerPotential, ..Naming::default() }))
            .unwrap();
        let held = Identifier::SectionTag { section: Some(a), tag: "-H2".into() };
        project.apply(Command::Retire(vec![Record::new(held, "removed")])).unwrap();
        config.section = Some(a);
        let (command, first) = instantiate(&project, template.clone(), Uuid::from_u128(1), config.clone()).unwrap();
        project.apply(command).unwrap();
        config.section = Some(b);
        let before = project.clone();
        let (command, second) = instantiate(&project, template.clone(), Uuid::from_u128(2), config.clone()).unwrap();
        project.apply(command).unwrap();
        assert_eq!(project.devices[&first.device_id("lamp")].tag, "-H3");
        assert_eq!(project.devices[&second.device_id("lamp")].tag, "-H1");
        assert_eq!(project.devices[&first.device_id("lamp")], before.devices[&first.device_id("lamp")]);
        assert!(before.undrawn.iter().all(|(id, wire)| project.undrawn[id] == *wire));
        assert_eq!(project.undrawn.values().filter(|wire| wire.wire_number.as_deref() == Some("M")).count(), 2);

        let c = SectionId::new();
        project.apply(Command::AddSection(Section::new(c, "C", None))).unwrap();
        config.section = Some(c);
        let (command, third) = instantiate(&project, template, Uuid::from_u128(3), config).unwrap();
        project.apply(command).unwrap();
        let second_lamp = second.device_id("lamp");
        let third_lamp = third.device_id("lamp");
        assert_eq!(project.devices[&second_lamp].tag, project.devices[&third_lamp].tag);
        assert_ne!(project.device_label(second_lamp), project.device_label(third_lamp));
    }

    #[test]
    fn builtin_identity_cannot_be_shadowed_in_a_fresh_project() {
        let mut template = standard::get("iec.safety_relay", 1).unwrap();
        let (project, config) = destination(&template);
        template.devices.get_mut("relay").unwrap().safety_related = false;
        assert!(template.validate().unwrap_err().to_string().contains("built-in revision"));
        assert!(instantiate(&project, template.clone(), Uuid::new_v4(), config).is_err());
        template.revision = 2;
        assert!(template.validate().unwrap_err().to_string().contains("reserved"));
        template.name = "custom.safety_relay".into();
        assert!(template.validate().is_ok());
    }

    #[test]
    fn duplicate_symbol_point_names_are_refused() {
        let mut template = standard::get("iec.lamp", 1).unwrap();
        template.name = "test.lamp".into();
        let symbol = template.symbols.values_mut().next().unwrap();
        symbol.connection_points.push(symbol.connection_points[0].clone());
        assert!(template.validate().unwrap_err().to_string().contains("duplicate connection-point"));
    }

    #[test]
    fn drawing_cannot_mix_device_owners_or_resolved_port_types() {
        let mut template = standard::get("iec.lamp", 1).unwrap();
        template.name = "test.lamp".into();
        let other = template.devices["lamp"].clone();
        template.devices.insert("other".into(), other);
        let drawing = template.drawings.values_mut().next().unwrap();
        let point = drawing.points.values_mut().next().unwrap();
        let End::Terminal { device, .. } = point else { panic!("expected terminal") };
        *device = "other".into();
        assert!(template.validate().unwrap_err().to_string().contains("one device"));
        let point = template.drawings.values_mut().next().unwrap().points.values_mut().next().unwrap();
        *point = End::Port { key: "M".into() };
        let (project, config) = destination(&template);
        assert!(template.validate().is_ok());
        assert!(
            instantiate(&project, template, Uuid::new_v4(), config)
                .unwrap_err()
                .to_string()
                .contains("terminal bindings")
        );
    }

    #[test]
    fn drawing_cannot_invent_bridges_or_misrepresent_plc_channels() {
        let mut lamp = standard::get("iec.lamp", 1).unwrap();
        lamp.name = "test.lamp".into();
        let symbol = lamp.symbols.values_mut().next().unwrap();
        symbol.bridges = vec![symbol.connection_points.iter().map(|point| point.name.clone()).collect()];
        let (project, config) = destination(&lamp);
        assert!(instantiate(&project, lamp, Uuid::new_v4(), config).unwrap_err().to_string().contains("bridge absent"));

        let mut plc = standard::get("iec.plc_di", 1).unwrap();
        plc.name = "test.plc".into();
        plc.devices.get_mut("plc").unwrap().terminals.get_mut("t0").unwrap().channel.as_mut().unwrap().kind =
            crate::symbol::IoKind::DigitalOut;
        let (project, config) = destination(&plc);
        assert!(
            instantiate(&project, plc, Uuid::new_v4(), config)
                .unwrap_err()
                .to_string()
                .contains("incompatible PLC channel")
        );
    }

    #[test]
    fn pinned_effective_parameters_must_expand_to_valid_text() {
        let mut template = standard::get("iec.lamp", 1).unwrap();
        template.name = "test.lamp".into();
        template
            .parameters
            .insert("text".into(), Parameter { default: Value::Text { value: "x".into() }, choices: Vec::new() });
        template.devices.get_mut("lamp").unwrap().description = "${text}${text}".into();
        let (project, config) = destination(&template);
        let (_, mut instance) = instantiate(&project, template, Uuid::new_v4(), config).unwrap();
        instance.configuration.parameters.insert("text".into(), Value::Text { value: "x".repeat(4096) });
        assert!(instance.validate().unwrap_err().to_string().contains("4096 bytes"));
    }

    #[test]
    fn substitution_checks_effective_output_size() {
        let values = Map::from([("text".into(), Value::Text { value: "x".repeat(4096) })]);
        assert_eq!(substitute("${text}", &values).unwrap().len(), 4096);
        assert!(substitute("${text}x", &values).is_err());
        assert!(substitute(&"${text}".repeat(8192), &values).is_err());
    }

    #[test]
    fn typed_substitution_uses_m11_requirements_without_verifying_values() {
        let mut template = standard::get("iec.dol", 1).unwrap();
        template.name = "test.dol".into();
        template.devices.get_mut("motor").unwrap().requirement = Some(RequirementDraft {
            kind: RequirementKind::Motor,
            parameters: Map::from([("power".into(), "power".into())]),
        });
        let (mut project, mut config) = destination(&template);
        let section = SectionId::new();
        project.apply(Command::AddSection(Section::new(section, "DRIVE", None))).unwrap();
        config.section = Some(section);
        let id = Uuid::from_u128(80);
        config.parameters.insert("power".into(), Value::Quantity { value: 750.0, unit: "V".into() });
        assert!(instantiate(&project, template.clone(), id, config.clone()).is_err());
        config.parameters.insert("power".into(), Value::Quantity { value: 750.0, unit: "W".into() });
        let (command, instance) = instantiate(&project, template, id, config).unwrap();
        project.apply(command).unwrap();
        let device = instance.device_id("motor");
        assert_eq!(project.devices[&device].description, "Motor 750 W");
        let requirement = project.requirements.device_links[&device];
        let parameter = &project.requirements.items[&requirement].parameters["power"];
        assert_eq!(parameter.value.as_ref().and_then(|v| v.quantity_in("kW")), Some(0.75));
        assert_eq!(parameter.provenance.as_ref().map(|p| p.origin), Some(Origin::Suggested));
        assert!(parameter.verification.is_none());
    }
}
