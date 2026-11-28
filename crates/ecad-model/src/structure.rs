//! Machine structure (M8, docs/PLATFORM-ARCHITECTURE.md section 3): functional sections (IEC
//! 81346 function aspect, `=CONV.DRV`) and installation locations (location aspect, `+CAB.P`),
//! each a tree of named levels with an identity of its own.
//!
//! - A section or location is identified by its id. Its name is one level (`DRV`); its
//!   designation (`=CONV.DRV`) is computed from the names up the tree, so renaming or moving it
//!   changes the designation of everything below it, and nothing else.
//! - A device refers to its section and location by id. Its full designation
//!   (`=CONV.DRV+CAB.P-K1`) is computed from them, its tag and the project's convention (D3,
//!   D4). A device in neither keeps its tag as its designation, so a project without structure
//!   prints exactly what it printed before.
//! - A section can be marked safety-related; everything in it, and in the sections below it, is
//!   then safety-related (D19, section 11.5).
//! - Existing tags that embed `=` and `+` keep working as text; [`Project::propose_structure`]
//!   turns them into sections, locations and assignments, without changing any printed
//!   designation.

use crate::project::{Command, DeviceId, LocationId, ModelError, Project, Result, SectionId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// A functional section: a function the machine performs, independent of where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub id: SectionId,
    /// One level of the designation: `DRV` in `=CONV.DRV`.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The section it is part of; `None` at the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SectionId>,
    /// Sort key among its siblings (then by name).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub order: u64,
    /// Everything in it is safety-related (`=SAF`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub safety_related: bool,
}

impl Section {
    pub fn new(id: SectionId, name: &str, parent: Option<SectionId>) -> Self {
        Section { id, name: name.to_owned(), description: String::new(), parent, order: 0, safety_related: false }
    }
}

/// What kind of place a location is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocationKind {
    Cabinet,
    Plate,
    Door,
    Field,
    JunctionBox,
    #[default]
    Other,
}

impl LocationKind {
    pub const ALL: [LocationKind; 6] = [
        LocationKind::Cabinet,
        LocationKind::Plate,
        LocationKind::Door,
        LocationKind::Field,
        LocationKind::JunctionBox,
        LocationKind::Other,
    ];
    pub const NAMES: [&'static str; 6] = ["cabinet", "plate", "door", "field", "junction-box", "other"];

    pub fn label(self) -> &'static str {
        LocationKind::NAMES[LocationKind::ALL.iter().position(|k| *k == self).unwrap_or(5)]
    }
    pub fn parse(s: &str) -> Option<LocationKind> {
        LocationKind::NAMES.iter().position(|n| *n == s).map(|i| LocationKind::ALL[i])
    }
}

/// An installation location: where things are, independent of what they do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub id: LocationId,
    /// One level of the designation: `P` in `+CAB.P`.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<LocationId>,
    #[serde(default)]
    pub kind: LocationKind,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub order: u64,
}

impl Location {
    pub fn new(id: LocationId, name: &str, parent: Option<LocationId>, kind: LocationKind) -> Self {
        Location { id, name: name.to_owned(), description: String::new(), parent, kind, order: 0 }
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// How the levels of one aspect are joined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Levels {
    /// `=CONV.DRV`
    #[default]
    Dot,
    /// `=CONV=DRV`: the aspect's sign before every level.
    Prefix,
}

/// Which aspect comes first in a full designation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Order {
    /// `=CONV.DRV+CAB.P-K1`
    #[default]
    FunctionFirst,
    /// `+CAB.P=CONV.DRV-K1`
    LocationFirst,
}

/// The project's designation convention (D4). The default is the IEC 81346 form,
/// `=CONV.DRV+CAB.P-K1`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Convention {
    #[serde(default)]
    pub levels: Levels,
    #[serde(default)]
    pub order: Order,
    /// Print the function aspect.
    #[serde(default = "yes")]
    pub section: bool,
    /// Print the location aspect.
    #[serde(default = "yes")]
    pub location: bool,
}

fn yes() -> bool {
    true
}

impl Default for Convention {
    fn default() -> Self {
        Convention { levels: Levels::Dot, order: Order::FunctionFirst, section: true, location: true }
    }
}

/// Sections, locations and the convention (`structure.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Structure {
    #[serde(default)]
    pub sections: BTreeMap<SectionId, Section>,
    #[serde(default)]
    pub locations: BTreeMap<LocationId, Location>,
    #[serde(default)]
    pub convention: Convention,
}

impl Structure {
    /// No sections, no locations and the default convention: nothing to save.
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty() && self.locations.is_empty() && self.convention == Convention::default()
    }
}

/// A level name: letters, digits and `_`, at most 32.
pub fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(ModelError::BadStructureName(name.to_owned()));
    }
    Ok(name.to_owned())
}

/// The namespace of the ids [`Project::propose_structure`] gives: the same tags propose the
/// same ids.
const PROPOSED: Uuid = Uuid::from_u128(0x6563_6164_2d73_7472_7563_7475_7265_0001);

impl SectionId {
    /// The id a proposal gives the section at `path` (`["CONV", "DRV"]`).
    pub fn for_path(path: &[String]) -> Self {
        SectionId(Uuid::new_v5(&PROPOSED, format!("section/{}", path.join(".").to_uppercase()).as_bytes()))
    }
}

impl LocationId {
    pub fn for_path(path: &[String]) -> Self {
        LocationId(Uuid::new_v5(&PROPOSED, format!("location/{}", path.join(".").to_uppercase()).as_bytes()))
    }
}

/// One tag split into its aspects: `=CONV.DRV+CAB.P-K1` → (`CONV`, `DRV`), (`CAB`, `P`), `-K1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedTag {
    pub section: Vec<String>,
    pub location: Vec<String>,
    pub product: String,
}

/// Split a tag that embeds `=` and `+` (text, as older projects and hand-drawn schematics have
/// them). `None` when it has no structure prefix or isn't in the form `[=…][+…]-…`.
pub fn parse_tag(tag: &str) -> Option<ParsedTag> {
    let tag = tag.trim();
    if !tag.starts_with(['=', '+']) {
        return None;
    }
    let dash = tag.find('-')?;
    let (head, product) = tag.split_at(dash);
    if product.len() < 2 || product.contains(['=', '+']) {
        return None;
    }
    let (mut section, mut location) = (Vec::new(), Vec::new());
    // Each aspect in one run of blocks (`=CONV=DRV` is two levels), in either order.
    let mut runs: Vec<char> = Vec::new();
    let mut rest = head;
    while let Some(sign) = rest.chars().next() {
        let body = &rest[1..];
        let end = body.find(['=', '+']).unwrap_or(body.len());
        let levels = body[..end].split('.').map(str::to_owned);
        if runs.last() != Some(&sign) {
            if runs.contains(&sign) {
                return None;
            }
            runs.push(sign);
        }
        match sign {
            '=' => section.extend(levels),
            _ => location.extend(levels),
        }
        rest = &body[end..];
    }
    if section.iter().chain(&location).any(|l| check_name(l).is_err()) {
        return None;
    }
    Some(ParsedTag { section, location, product: product.to_owned() })
}

/// What [`Project::propose_structure`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proposal {
    /// The commands that make it: sections and locations first, then each device's
    /// assignment and its tag without the prefixes.
    pub commands: Vec<Command>,
    /// Devices it assigns: (old tag, new tag, section designation, location designation).
    pub assignments: Vec<(String, String, String, String)>,
    /// Tags left as they are, and why.
    pub skipped: Vec<String>,
}

impl Project {
    pub fn section(&self, id: SectionId) -> Result<&Section> {
        self.structure.sections.get(&id).ok_or(ModelError::NoSection(id))
    }

    pub fn location_entry(&self, id: LocationId) -> Result<&Location> {
        self.structure.locations.get(&id).ok_or(ModelError::NoLocation(id))
    }

    /// The names from the top down to `id` (bounded, so a damaged tree can't loop).
    pub fn section_path(&self, id: SectionId) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = Some(id);
        while let Some(s) = at.and_then(|s| self.structure.sections.get(&s)) {
            if out.len() > self.structure.sections.len() {
                break;
            }
            out.push(s.name.clone());
            at = s.parent;
        }
        out.reverse();
        out
    }

    pub fn location_path(&self, id: LocationId) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = Some(id);
        while let Some(l) = at.and_then(|l| self.structure.locations.get(&l)) {
            if out.len() > self.structure.locations.len() {
                break;
            }
            out.push(l.name.clone());
            at = l.parent;
        }
        out.reverse();
        out
    }

    fn join(&self, sign: char, path: &[String]) -> String {
        match self.structure.convention.levels {
            Levels::Dot => format!("{sign}{}", path.join(".")),
            Levels::Prefix => path.iter().map(|l| format!("{sign}{l}")).collect(),
        }
    }

    /// `=CONV.DRV`
    pub fn section_designation(&self, id: SectionId) -> String {
        self.join('=', &self.section_path(id))
    }

    /// `+CAB.P`
    pub fn location_designation(&self, id: LocationId) -> String {
        self.join('+', &self.location_path(id))
    }

    /// A device's full designation (`=CONV.DRV+CAB.P-K1`), computed from its section, location,
    /// tag and the project's convention (D3, D4). A device in neither is its tag.
    pub fn full_designation(&self, device: DeviceId) -> String {
        let Ok(d) = self.device(device) else { return String::new() };
        let c = &self.structure.convention;
        let function = d.section.filter(|_| c.section).map(|s| self.section_designation(s)).unwrap_or_default();
        let location = d.location.filter(|_| c.location).map(|l| self.location_designation(l)).unwrap_or_default();
        match c.order {
            Order::FunctionFirst => format!("{function}{location}{}", d.tag),
            Order::LocationFirst => format!("{location}{function}{}", d.tag),
        }
    }

    /// The section with this designation (`=CONV.DRV`, or `CONV.DRV`), case-insensitively.
    pub fn section_by_designation(&self, text: &str) -> Option<SectionId> {
        let want = split_designation(text, '=');
        self.structure.sections.keys().copied().find(|s| eq_paths(&self.section_path(*s), &want))
    }

    pub fn location_by_designation(&self, text: &str) -> Option<LocationId> {
        let want = split_designation(text, '+');
        self.structure.locations.keys().copied().find(|l| eq_paths(&self.location_path(*l), &want))
    }

    /// Sections in tree order (parents before children, siblings by order then name), with
    /// their depth.
    pub fn sections_in_order(&self) -> Vec<(usize, &Section)> {
        let mut out = Vec::new();
        self.walk_sections(None, 0, &mut out);
        out
    }

    fn walk_sections<'a>(&'a self, parent: Option<SectionId>, depth: usize, out: &mut Vec<(usize, &'a Section)>) {
        let mut children: Vec<&Section> = self.structure.sections.values().filter(|s| s.parent == parent).collect();
        children.sort_by(|a, b| (a.order, &a.name, a.id).cmp(&(b.order, &b.name, b.id)));
        for s in children {
            if depth > self.structure.sections.len() {
                return;
            }
            out.push((depth, s));
            self.walk_sections(Some(s.id), depth + 1, out);
        }
    }

    pub fn locations_in_order(&self) -> Vec<(usize, &Location)> {
        let mut out = Vec::new();
        self.walk_locations(None, 0, &mut out);
        out
    }

    fn walk_locations<'a>(&'a self, parent: Option<LocationId>, depth: usize, out: &mut Vec<(usize, &'a Location)>) {
        let mut children: Vec<&Location> = self.structure.locations.values().filter(|l| l.parent == parent).collect();
        children.sort_by(|a, b| (a.order, &a.name, a.id).cmp(&(b.order, &b.name, b.id)));
        for l in children {
            if depth > self.structure.locations.len() {
                return;
            }
            out.push((depth, l));
            self.walk_locations(Some(l.id), depth + 1, out);
        }
    }

    /// `ancestor` is `section` or above it.
    pub fn section_within(&self, section: SectionId, ancestor: SectionId) -> bool {
        let mut at = Some(section);
        for _ in 0..=self.structure.sections.len() {
            match at {
                Some(s) if s == ancestor => return true,
                Some(s) => at = self.structure.sections.get(&s).and_then(|s| s.parent),
                None => return false,
            }
        }
        false
    }

    pub fn location_within(&self, location: LocationId, ancestor: LocationId) -> bool {
        let mut at = Some(location);
        for _ in 0..=self.structure.locations.len() {
            match at {
                Some(l) if l == ancestor => return true,
                Some(l) => at = self.structure.locations.get(&l).and_then(|l| l.parent),
                None => return false,
            }
        }
        false
    }

    /// The section, or one above it, is marked safety-related.
    pub fn section_safety_related(&self, id: SectionId) -> bool {
        self.structure.sections.values().any(|s| s.safety_related && self.section_within(id, s.id))
    }

    /// A device is safety-related when a person marked it or when it is in a section marked
    /// safety-related (section 11.5).
    pub fn is_safety_related(&self, device: DeviceId) -> bool {
        self.safety_related.contains(&device)
            || self.devices.get(&device).and_then(|d| d.section).is_some_and(|s| self.section_safety_related(s))
    }

    /// Every safety-related device, by marking or by section.
    pub fn safety_devices(&self) -> BTreeSet<DeviceId> {
        self.devices.keys().copied().filter(|d| self.is_safety_related(*d)).collect()
    }

    pub(crate) fn check_assignment(&self, section: Option<SectionId>, location: Option<LocationId>) -> Result<()> {
        if let Some(s) = section {
            self.section(s)?;
        }
        if let Some(l) = location {
            self.location_entry(l)?;
        }
        Ok(())
    }

    pub(crate) fn apply_structure(&mut self, cmd: Command) -> Result<Command> {
        match cmd {
            Command::AddSection(s) => {
                if self.structure.sections.contains_key(&s.id) {
                    return Err(ModelError::DuplicateId(s.id.0));
                }
                let s = self.checked_section(s)?;
                let id = s.id;
                self.structure.sections.insert(id, s);
                Ok(Command::RemoveSection(id))
            }
            Command::UpdateSection(s) => {
                self.section(s.id)?;
                let s = self.checked_section(s)?;
                let old = self.structure.sections.insert(s.id, s).ok_or(ModelError::NoSection(SectionId::new()))?;
                Ok(Command::UpdateSection(old))
            }
            Command::RemoveSection(id) => {
                let designation = self.section_designation(id);
                self.section(id)?;
                if let Some(child) = self.structure.sections.values().find(|s| s.parent == Some(id)) {
                    let what = format!("it contains {}", self.section_designation(child.id));
                    return Err(ModelError::StructureInUse(designation, what));
                }
                if let Some(d) = self.devices.values().find(|d| d.section == Some(id)) {
                    return Err(ModelError::StructureInUse(designation, format!("{} is in it", d.tag)));
                }
                let s = self.structure.sections.remove(&id).ok_or(ModelError::NoSection(id))?;
                Ok(Command::AddSection(s))
            }
            Command::AddLocation(l) => {
                if self.structure.locations.contains_key(&l.id) {
                    return Err(ModelError::DuplicateId(l.id.0));
                }
                let l = self.checked_location(l)?;
                let id = l.id;
                self.structure.locations.insert(id, l);
                Ok(Command::RemoveLocation(id))
            }
            Command::UpdateLocation(l) => {
                self.location_entry(l.id)?;
                let l = self.checked_location(l)?;
                let old = self.structure.locations.insert(l.id, l).ok_or(ModelError::NoLocation(LocationId::new()))?;
                Ok(Command::UpdateLocation(old))
            }
            Command::RemoveLocation(id) => {
                let designation = self.location_designation(id);
                self.location_entry(id)?;
                if let Some(child) = self.structure.locations.values().find(|l| l.parent == Some(id)) {
                    let what = format!("it contains {}", self.location_designation(child.id));
                    return Err(ModelError::StructureInUse(designation, what));
                }
                if let Some(d) = self.devices.values().find(|d| d.location == Some(id)) {
                    return Err(ModelError::StructureInUse(designation, format!("{} is in it", d.tag)));
                }
                if self.boxes.values().any(|b| b.location == Some(id)) {
                    return Err(ModelError::StructureInUse(designation, "a location box shows it".into()));
                }
                let l = self.structure.locations.remove(&id).ok_or(ModelError::NoLocation(id))?;
                Ok(Command::AddLocation(l))
            }
            Command::AssignDevice { device, section, location } => {
                self.check_assignment(section, location)?;
                let d = self.devices.get_mut(&device).ok_or(ModelError::NoDevice(device))?;
                let old = Command::AssignDevice { device, section: d.section, location: d.location };
                d.section = section;
                d.location = location;
                Ok(old)
            }
            Command::SetConvention(c) => {
                Ok(Command::SetConvention(std::mem::replace(&mut self.structure.convention, c)))
            }
            _ => Err(ModelError::InvalidNaming),
        }
    }

    fn checked_section(&self, s: Section) -> Result<Section> {
        let name = check_name(&s.name)?;
        if let Some(parent) = s.parent {
            self.section(parent)?;
            if self.section_within(parent, s.id) {
                return Err(ModelError::CircularStructure(self.section_designation(s.id)));
            }
        }
        let s = Section { name, description: s.description.trim().to_owned(), ..s };
        if let Some(twin) = self
            .structure
            .sections
            .values()
            .find(|o| o.id != s.id && o.parent == s.parent && o.name.eq_ignore_ascii_case(&s.name))
        {
            return Err(ModelError::DuplicateDesignation(self.section_designation(twin.id)));
        }
        Ok(s)
    }

    fn checked_location(&self, l: Location) -> Result<Location> {
        let name = check_name(&l.name)?;
        if let Some(parent) = l.parent {
            self.location_entry(parent)?;
            if self.location_within(parent, l.id) {
                return Err(ModelError::CircularStructure(self.location_designation(l.id)));
            }
        }
        let l = Location { name, description: l.description.trim().to_owned(), ..l };
        if let Some(twin) = self
            .structure
            .locations
            .values()
            .find(|o| o.id != l.id && o.parent == l.parent && o.name.eq_ignore_ascii_case(&l.name))
        {
            return Err(ModelError::DuplicateDesignation(self.location_designation(twin.id)));
        }
        Ok(l)
    }

    /// Propose sections, locations and assignments from tags that embed `=` and `+`
    /// (`=CONV.DRV+CAB.P-K1`): each such device goes into the section and location its tag
    /// names, created where missing, and keeps the rest of its tag (`-K1`). Under the default
    /// convention no printed designation changes. Nothing is applied: the commands are for a
    /// previewed, confirmed change. A tag is left as it is when the device is already assigned,
    /// when its tag can't be read, or when the shortened tag would clash.
    pub fn propose_structure(&self) -> Proposal {
        let mut out = Proposal::default();
        let mut sections: BTreeMap<Vec<String>, SectionId> = BTreeMap::new();
        let mut locations: BTreeMap<Vec<String>, LocationId> = BTreeMap::new();
        let upper = |p: &[String]| p.iter().map(|l| l.to_uppercase()).collect::<Vec<_>>();
        for s in self.structure.sections.keys() {
            sections.insert(upper(&self.section_path(*s)), *s);
        }
        for l in self.structure.locations.keys() {
            locations.insert(upper(&self.location_path(*l)), *l);
        }
        let mut new_sections = Vec::new();
        let mut new_locations = Vec::new();
        let mut assigns = Vec::new();
        let mut taken: BTreeSet<String> = self.devices.values().map(|d| d.tag.clone()).collect();
        let mut devices: Vec<&crate::Device> = self.devices.values().collect();
        devices.sort_by(|a, b| a.tag.cmp(&b.tag));
        for d in devices {
            let Some(parsed) = parse_tag(&d.tag) else {
                if d.tag.trim_start().starts_with(['=', '+']) {
                    out.skipped.push(format!("{}: not in the form [=…][+…]-…", d.tag));
                }
                continue;
            };
            if d.section.is_some() || d.location.is_some() {
                out.skipped.push(format!("{}: already assigned", d.tag));
                continue;
            }
            if taken.contains(&parsed.product) || self.check_available_tag(&parsed.product).is_err() {
                out.skipped.push(format!("{}: {} is already used", d.tag, parsed.product));
                continue;
            }
            taken.remove(&d.tag);
            taken.insert(parsed.product.clone());
            let mut section = None;
            for depth in 1..=parsed.section.len() {
                let path = parsed.section[..depth].to_vec();
                let key = upper(&path);
                let parent = section;
                let id = *sections.entry(key).or_insert_with(|| {
                    let id = SectionId::for_path(&path);
                    new_sections.push(Section::new(id, &path[depth - 1], parent));
                    id
                });
                section = Some(id);
            }
            let mut location = None;
            for depth in 1..=parsed.location.len() {
                let path = parsed.location[..depth].to_vec();
                let key = upper(&path);
                let parent = location;
                let id = *locations.entry(key).or_insert_with(|| {
                    let id = LocationId::for_path(&path);
                    new_locations.push(Location::new(id, &path[depth - 1], parent, LocationKind::Other));
                    id
                });
                location = Some(id);
            }
            let join =
                |sign: char, p: &[String]| if p.is_empty() { String::new() } else { format!("{sign}{}", p.join(".")) };
            out.assignments.push((
                d.tag.clone(),
                parsed.product.clone(),
                join('=', &parsed.section),
                join('+', &parsed.location),
            ));
            assigns.push(Command::AssignDevice { device: d.id, section, location });
            assigns.push(Command::RenameDevice { id: d.id, tag: parsed.product });
        }
        out.commands.extend(new_sections.into_iter().map(Command::AddSection));
        out.commands.extend(new_locations.into_iter().map(Command::AddLocation));
        out.commands.extend(assigns);
        out
    }

    fn check_available_tag(&self, tag: &str) -> Result<()> {
        self.check_available(&crate::numbering::Identifier::Tag { tag: tag.to_owned() })
    }

    /// Devices whose printed designation differs between `self` and `after` (a relabelling,
    /// D3): (device, before, after), for devices in both.
    pub fn relabelled(&self, after: &Project) -> Vec<(DeviceId, String, String)> {
        self.devices
            .keys()
            .filter(|d| after.devices.contains_key(d))
            .filter_map(|d| {
                let (a, b) = (self.full_designation(*d), after.full_designation(*d));
                (a != b).then_some((*d, a, b))
            })
            .collect()
    }
}

fn split_designation(text: &str, sign: char) -> Vec<String> {
    let text = text.trim();
    let body = text.strip_prefix(sign).unwrap_or(text);
    body.split(['.', sign]).filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

fn eq_paths(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Device;

    fn sec(p: &mut Project, name: &str, parent: Option<SectionId>) -> SectionId {
        let id = SectionId::new();
        p.apply(Command::AddSection(Section::new(id, name, parent))).unwrap();
        id
    }

    fn loc(p: &mut Project, name: &str, parent: Option<LocationId>) -> LocationId {
        let id = LocationId::new();
        p.apply(Command::AddLocation(Location::new(id, name, parent, LocationKind::Other))).unwrap();
        id
    }

    fn device(p: &mut Project, tag: &str) -> DeviceId {
        let id = DeviceId::new();
        p.apply(Command::AddDevice(Device::new(id, tag, ""))).unwrap();
        id
    }

    #[test]
    fn designations_follow_the_tree_and_the_convention() {
        let mut p = Project::new("t");
        let conv = sec(&mut p, "CONV", None);
        let drv = sec(&mut p, "DRV", Some(conv));
        let cab = loc(&mut p, "CAB", None);
        let plate = loc(&mut p, "P", Some(cab));
        let k1 = device(&mut p, "-K1");
        assert_eq!(p.full_designation(k1), "-K1", "unassigned: the tag");
        p.apply(Command::AssignDevice { device: k1, section: Some(drv), location: Some(plate) }).unwrap();
        assert_eq!(p.full_designation(k1), "=CONV.DRV+CAB.P-K1");
        assert_eq!(p.section_by_designation("=conv.drv"), Some(drv));
        assert_eq!(p.location_by_designation("+CAB.P"), Some(plate));
        let c = Convention { levels: Levels::Prefix, order: Order::LocationFirst, ..Convention::default() };
        p.apply(Command::SetConvention(c)).unwrap();
        assert_eq!(p.full_designation(k1), "+CAB+P=CONV=DRV-K1");
        let c = Convention { location: false, ..Convention::default() };
        p.apply(Command::SetConvention(c)).unwrap();
        assert_eq!(p.full_designation(k1), "=CONV.DRV-K1");
    }

    #[test]
    fn renaming_keeps_identity_and_relabels_only_what_is_below() {
        let mut p = Project::new("t");
        let conv = sec(&mut p, "CONV", None);
        let drv = sec(&mut p, "DRV", Some(conv));
        let pwr = sec(&mut p, "PWR", None);
        let k1 = device(&mut p, "-K1");
        let q0 = device(&mut p, "-Q0");
        p.apply(Command::AssignDevice { device: k1, section: Some(drv), location: None }).unwrap();
        p.apply(Command::AssignDevice { device: q0, section: Some(pwr), location: None }).unwrap();
        let before = p.clone();
        let renamed = Section { name: "DRIVE".into(), ..p.section(drv).unwrap().clone() };
        let undo = p.apply(Command::UpdateSection(renamed)).unwrap();
        assert_eq!(p.device(k1).unwrap().section, Some(drv), "same identity");
        let r = before.relabelled(&p);
        assert_eq!(r, vec![(k1, "=CONV.DRV-K1".to_owned(), "=CONV.DRIVE-K1".to_owned())]);
        p.apply(undo).unwrap();
        assert_eq!(p, before);
    }

    #[test]
    fn invalid_trees_and_duplicates_are_refused() {
        let mut p = Project::new("t");
        let a = sec(&mut p, "A", None);
        let b = sec(&mut p, "B", Some(a));
        let c = sec(&mut p, "C", Some(b));
        // Circular: A under C.
        let e = p.apply(Command::UpdateSection(Section { parent: Some(c), ..p.section(a).unwrap().clone() }));
        assert!(matches!(e, Err(ModelError::CircularStructure(_))), "{e:?}");
        let e = p.apply(Command::UpdateSection(Section { parent: Some(a), ..p.section(a).unwrap().clone() }));
        assert!(matches!(e, Err(ModelError::CircularStructure(_))), "itself: {e:?}");
        // Duplicate sibling designation, case-insensitively.
        let e = p.apply(Command::AddSection(Section::new(SectionId::new(), "b", Some(a))));
        assert!(matches!(e, Err(ModelError::DuplicateDesignation(ref d)) if d == "=A.B"), "{e:?}");
        let e = p.apply(Command::UpdateSection(Section { name: "B".into(), ..p.section(c).unwrap().clone() }));
        assert!(e.is_ok(), "B under B is another designation: {e:?}");
        // Bad names and missing parents.
        for bad in ["", "A.B", "=X", "a b", "-K1"] {
            let e = p.apply(Command::AddSection(Section::new(SectionId::new(), bad, None)));
            assert!(matches!(e, Err(ModelError::BadStructureName(_))), "{bad}: {e:?}");
        }
        let e = p.apply(Command::AddSection(Section::new(SectionId::new(), "X", Some(SectionId::new()))));
        assert!(matches!(e, Err(ModelError::NoSection(_))));
        // In use: children and devices.
        assert!(matches!(p.apply(Command::RemoveSection(a)), Err(ModelError::StructureInUse(..))));
        let k1 = device(&mut p, "-K1");
        p.apply(Command::AssignDevice { device: k1, section: Some(c), location: None }).unwrap();
        assert!(matches!(p.apply(Command::RemoveSection(c)), Err(ModelError::StructureInUse(..))));
        let e = p.apply(Command::AssignDevice { device: k1, section: Some(SectionId::new()), location: None });
        assert!(matches!(e, Err(ModelError::NoSection(_))));
        // Locations likewise, and a box showing one keeps it.
        let cab = loc(&mut p, "CAB", None);
        assert!(matches!(
            p.apply(Command::AddLocation(Location::new(LocationId::new(), "cab", None, LocationKind::Cabinet))),
            Err(ModelError::DuplicateDesignation(_))
        ));
        let d = loc(&mut p, "D", Some(cab));
        let e =
            p.apply(Command::UpdateLocation(Location { parent: Some(d), ..p.location_entry(cab).unwrap().clone() }));
        assert!(matches!(e, Err(ModelError::CircularStructure(_))));
    }

    #[test]
    fn section_safety_covers_everything_below_it() {
        let mut p = Project::new("t");
        let saf = sec(&mut p, "SAF", None);
        let estop = sec(&mut p, "ES", Some(saf));
        let other = sec(&mut p, "OP", None);
        let s0 = device(&mut p, "-S0");
        let s1 = device(&mut p, "-S1");
        p.apply(Command::AssignDevice { device: s0, section: Some(estop), location: None }).unwrap();
        p.apply(Command::AssignDevice { device: s1, section: Some(other), location: None }).unwrap();
        assert!(!p.is_safety_related(s0));
        p.apply(Command::UpdateSection(Section { safety_related: true, ..p.section(saf).unwrap().clone() })).unwrap();
        assert!(p.is_safety_related(s0) && !p.is_safety_related(s1));
        assert_eq!(p.safety_devices(), [s0].into());
        // Moving the child out of =SAF takes its devices out too.
        p.apply(Command::UpdateSection(Section { parent: None, ..p.section(estop).unwrap().clone() })).unwrap();
        assert!(!p.is_safety_related(s0));
    }

    #[test]
    fn tags_are_read_into_their_aspects() {
        let t = |s: &str| parse_tag(s).map(|p| (p.section.join("."), p.location.join("."), p.product));
        assert_eq!(t("=CONV.DRV+CAB.P-K1"), Some(("CONV.DRV".into(), "CAB.P".into(), "-K1".into())));
        assert_eq!(t("=CONV=DRV-K1"), Some(("CONV.DRV".into(), "".into(), "-K1".into())));
        assert_eq!(t("+CAB.D-S0"), Some(("".into(), "CAB.D".into(), "-S0".into())));
        assert_eq!(t("-K1"), None);
        assert_eq!(t("=A+B"), None, "no product part");
        assert_eq!(t("=A-K1+B"), None, "aspect after the product");
        assert_eq!(t("=A B-K1"), None);
    }

    #[test]
    fn a_proposal_from_tags_keeps_every_printed_designation() {
        let mut p = Project::new("t");
        let tags = ["=CONV.DRV+CAB.P-K1", "=CONV.DRV+CONV.DRV-M1", "=SAF+CAB.D-S0", "-X9", "=BAD.-K5", "=CONV.SEN-K1"];
        let ids: Vec<DeviceId> = tags.iter().map(|t| device(&mut p, t)).collect();
        let proposal = p.propose_structure();
        let before = p.clone();
        p.apply(Command::Batch(proposal.commands.clone())).unwrap();
        for id in &ids {
            assert_eq!(p.full_designation(*id), before.full_designation(*id));
        }
        assert_eq!(p.device(ids[0]).unwrap().tag, "-K1");
        assert_eq!(p.device(ids[3]).unwrap().tag, "-X9");
        assert_eq!(p.device(ids[5]).unwrap().tag, "=CONV.SEN-K1", "-K1 is taken");
        assert_eq!(proposal.skipped.len(), 2, "{:?}", proposal.skipped);
        let paths: Vec<String> = p.sections_in_order().iter().map(|(_, s)| p.section_designation(s.id)).collect();
        assert_eq!(paths, ["=CONV", "=CONV.DRV", "=SAF"]);
        let locs: Vec<String> = p.locations_in_order().iter().map(|(_, l)| p.location_designation(l.id)).collect();
        assert_eq!(locs, ["+CAB", "+CAB.D", "+CAB.P", "+CONV", "+CONV.DRV"]);
        // The same tags propose the same ids.
        assert_eq!(before.propose_structure(), proposal);
        assert!(before.relabelled(&p).is_empty());
    }
}
