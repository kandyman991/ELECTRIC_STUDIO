//! Explicit global renumbering (S0, D22): a separate operation, never part of another, always
//! previewed and confirmed. A [`Renumbering`] lists every change and holds the commands that
//! make them; [`Project::apply_renumbering`] applies it only to the project it was previewed
//! on, as one undo step. Canonical ids (devices, terminals, wires, pages) never change: only
//! the names people read.

use crate::numbering::{Identifier, Kind, Policies, Strategy};
use crate::project::{Command, DeviceId, FunctionId, ModelError, PageId, Project, Result};
use std::collections::{BTreeMap, BTreeSet};

/// What a renumbering covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every wire number, from the wire format, page by page.
    Wires,
    TagScope(crate::numbering::TagScope),
    /// Every device tag `<prefix><n>`, per prefix, in drawing order.
    Devices,
    /// The terminal numbers of one strip, in drawing order. Undrawn groups keep theirs.
    Terminals(DeviceId),
    /// The page numbers, in page order; a suffixed page (`3a`) follows its page.
    Pages,
}

/// One name that changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// What it names: `-K3`, `wire -K1:A1 – -S1:14`, `page 4`, `-X1 terminal`.
    pub what: String,
    pub from: String,
    pub to: String,
}

/// A previewed renumbering: what changes, and the commands that change it.
#[derive(Clone, Debug, PartialEq)]
pub struct Renumbering {
    pub scope: Scope,
    pub changes: Vec<Change>,
    commands: Vec<Command>,
    /// The content hash of the project it was previewed on.
    base: String,
}

/// A sortable drawing position: page order, column, top to bottom, left to right.
fn temporary(mut name: String, allowed: impl Fn(&str) -> bool) -> String {
    while !allowed(&name) {
        name.push('~');
    }
    name
}

type Place = (usize, u32, i64, i64);

impl Project {
    fn place_of(&self, f: FunctionId, pages: &BTreeMap<PageId, usize>) -> Option<Place> {
        let f = self.function(f).ok()?;
        let page = pages.get(&f.page).copied().unwrap_or(usize::MAX);
        let mm = |v: f64| (v * 1000.0).round() as i64;
        Some((page, self.sheet.column_of(f.position), mm(f.position.y).saturating_neg(), mm(f.position.x)))
    }

    fn page_index(&self) -> BTreeMap<PageId, usize> {
        self.pages_in_order().iter().enumerate().map(|(i, p)| (p.id, i)).collect()
    }

    /// Preview renumbering `scope`: nothing changes until [`Self::apply_renumbering`].
    pub fn preview_renumbering(&self, scope: Scope) -> Result<Renumbering> {
        let (changes, commands) = match scope {
            Scope::Wires => self.wire_renumbering(),
            Scope::Devices => self.device_renumbering(),
            Scope::TagScope(scope) => self.scope_migration(scope)?,
            Scope::Terminals(strip) => self.terminal_renumbering(strip)?,
            Scope::Pages => self.page_renumbering(),
        };
        Ok(Renumbering { scope, changes, commands, base: self.content_hash()? })
    }

    /// Apply a previewed renumbering, as one transaction; refused if the project changed
    /// since the preview. Returns the command that undoes it.
    pub fn apply_renumbering(&mut self, r: &Renumbering) -> Result<Command> {
        self.apply(self.renumbering_command(r)?)
    }

    pub fn renumbering_command(&self, r: &Renumbering) -> Result<Command> {
        if self.content_hash()? != r.base {
            return Err(ModelError::StalePreview);
        }
        Ok(Command::Batch(r.commands.clone()))
    }

    fn scope_migration(&self, target: crate::numbering::TagScope) -> Result<(Vec<Change>, Vec<Command>)> {
        use crate::numbering::Record;
        if self.tag_scope == target {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut changes = vec![Change {
            what: "Device numbering scope".into(),
            from: self.tag_scope.label().into(),
            to: target.label().into(),
        }];
        let mut commands = Vec::new();
        let mut restore = Vec::new();
        if target.is_project() {
            for (records, reserved) in [(&self.numbering.reserved, true), (&self.numbering.retired, false)] {
                for (id, note) in records {
                    if let Identifier::SectionTag { tag, .. } = id {
                        let global = Identifier::Tag { tag: tag.clone() };
                        changes.push(Change {
                            what: if reserved { "Reserved tag" } else { "Retired tag" }.into(),
                            from: self.describe_identifier(id),
                            to: tag.clone(),
                        });
                        let ids = vec![id.clone()];
                        commands.push(if reserved { Command::Unreserve(ids) } else { Command::Reclaim(ids) });
                        let records = vec![Record::new(global, note)];
                        restore.push(if reserved { Command::Reserve(records) } else { Command::Retire(records) });
                    }
                }
            }
        }
        commands.push(Command::SetTagScope(target));
        commands.extend(restore);
        let mut candidate = self.clone();
        candidate.apply(Command::Batch(commands.clone()))?;
        Ok((changes, commands))
    }

    fn wire_renumbering(&self) -> (Vec<Change>, Vec<Command>) {
        // From scratch: the lowest free numbers, still skipping reserved and retired ones.
        let mut scratch = self.clone();
        scratch.underlays.clear();
        let mut strategies = scratch.numbering.policies.strategies.clone();
        strategies.insert(Kind::Wire, Strategy::LowestFree);
        scratch.numbering.policies = Policies { strategies, ..scratch.numbering.policies.clone() };
        let commands = scratch.renumber_all_wires();
        let mut last: BTreeMap<crate::ConnectionId, Option<String>> = BTreeMap::new();
        for c in &commands {
            if let Command::SetWireNumber { id, number } = c {
                last.insert(*id, number.clone());
            }
        }
        let changes = last
            .into_iter()
            .filter(|(id, n)| self.wire_number(*id) != n.as_deref())
            .map(|(id, n)| Change {
                what: format!("wire {}", self.wire_ends_label(id)),
                from: self.wire_number(id).unwrap_or("").to_owned(),
                to: n.unwrap_or_default(),
            })
            .collect();
        (changes, commands)
    }

    fn wire_ends_label(&self, id: crate::ConnectionId) -> String {
        let label = |tag: String, point: String| if point.is_empty() { tag } else { format!("{tag}:{point}") };
        if let Ok(c) = self.connection(id) {
            let a = self.describe(&c.from).map(|(t, p)| label(t, p)).unwrap_or_default();
            let b = self.describe(&c.to).map(|(t, p)| label(t, p)).unwrap_or_default();
            return format!("{a} – {b}");
        }
        match self.undrawn.get(&id) {
            Some(w) => {
                let (a, b) = (self.describe_end(&w.from), self.describe_end(&w.to));
                format!("{} – {}", label(a.0, a.1), label(b.0, b.1))
            }
            None => String::new(),
        }
    }

    fn device_renumbering(&self) -> (Vec<Change>, Vec<Command>) {
        let pages = self.page_index();
        // Tags `<prefix><n>` by prefix; others keep theirs.
        let mut series: BTreeMap<_, Vec<(Option<Place>, u64, DeviceId)>> = BTreeMap::new();
        for d in self.devices.values() {
            let digits = d.tag.len() - d.tag.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            let (prefix, n) = d.tag.split_at(d.tag.len() - digits);
            if digits == 0 || prefix.is_empty() {
                continue;
            }
            let Ok(n) = n.parse::<u64>() else { continue };
            let first = self.functions_of(d.id).filter_map(|f| self.place_of(f.id, &pages)).min();
            let section = if self.tag_scope.is_project() { None } else { d.section };
            series.entry((section, prefix.to_owned())).or_default().push((first, n, d.id));
        }
        // Fixed names and the proposed names already assigned constrain the next candidate.
        // Old names of devices in the plan are vacated before applying the final names.
        let mut proposed = self.clone();
        for (_, _, id) in series.values().flatten() {
            proposed.devices.remove(id);
        }
        let mut renames = Vec::new();
        for ((section, prefix), mut members) in series {
            // Drawn in drawing order, then undrawn by their number.
            members.sort_by_key(|(place, n, id)| (place.is_none(), *place, *n, *id));
            let mut n = 0u64;
            for (_, _, id) in members {
                let Some(device) = self.devices.get(&id) else { continue };
                let tag = loop {
                    n += 1;
                    let t = format!("{prefix}{n}");
                    if proposed.tag_name_conflict(&t, device.section, device.location, None).is_none()
                        && proposed.check_tag_available(section, &t).is_ok()
                    {
                        break t;
                    }
                };
                if tag != device.tag {
                    renames.push((id, device.tag.clone(), tag.clone()));
                }
                let mut device = device.clone();
                device.tag = tag;
                proposed.devices.insert(id, device);
            }
        }
        // Through temporary names, so no two devices share a tag on the way.
        let mut commands: Vec<Command> = renames
            .iter()
            .map(|(id, _, _)| Command::RenameDevice {
                id: *id,
                tag: temporary(format!("~renumbering~{}", id.0), |tag| {
                    let key = Identifier::Tag { tag: tag.into() };
                    let section = self.devices.get(id).and_then(|d| d.section);
                    let location = self.devices.get(id).and_then(|d| d.location);
                    self.available(&key)
                        && !self.in_use(&key)
                        && self.check_tag_available(section, tag).is_ok()
                        && self.tag_name_conflict(tag, section, location, Some(*id)).is_none()
                        && proposed.tag_name_conflict(tag, section, location, Some(*id)).is_none()
                }),
            })
            .collect();
        commands.extend(renames.iter().map(|(id, _, tag)| Command::RenameDevice { id: *id, tag: tag.clone() }));
        let changes = renames.into_iter().map(|(_, from, to)| Change { what: from.clone(), from, to }).collect();
        (changes, commands)
    }

    fn terminal_renumbering(&self, strip: DeviceId) -> Result<(Vec<Change>, Vec<Command>)> {
        let tag = self.device(strip)?.tag.clone();
        if !self.functions_of(strip).any(|f| matches!(self.role(f.id), Ok(crate::Role::Terminal))) {
            return Err(ModelError::BadIdentifier(format!("{tag} has no drawn strip terminals")));
        }
        let pages = self.page_index();
        // Each numbered group with a drawing that shows it; undrawn groups keep their numbers.
        let mut groups: BTreeMap<crate::connectivity::GroupId, (Place, FunctionId, String)> = BTreeMap::new();
        let mut fixed: BTreeSet<String> = BTreeSet::new();
        for t in self.terminals.values().filter(|t| t.device == strip && !t.point.is_empty() && t.channel.is_none()) {
            let shown = self
                .functions_of(strip)
                .filter(|f| f.terminals.values().any(|id| *id == t.id))
                .filter_map(|f| Some((self.place_of(f.id, &pages)?, f.id)))
                .min();
            match shown {
                Some((place, f)) => {
                    let slot = groups.entry(t.group).or_insert((place, f, t.designation.clone()));
                    if place < slot.0 {
                        *slot = (place, f, t.designation.clone());
                    }
                }
                None => {
                    fixed.insert(t.designation.clone());
                }
            }
        }
        let mut ordered: Vec<_> = groups.into_values().collect();
        ordered.sort();
        let mut renames = Vec::new();
        let mut n = 0u64;
        for (_, f, old) in ordered {
            let number = loop {
                n += 1;
                if self.numbering.capacities.get(&strip).is_some_and(|cap| n > u64::from(*cap)) {
                    return Err(ModelError::Exhausted(format!("{tag} has no free terminal left")));
                }
                let d = n.to_string();
                if !fixed.contains(&d)
                    && self.available(&Identifier::Terminal { device: strip, designation: d.clone() })
                {
                    break d;
                }
            };
            if number != old {
                renames.push((f, old, number));
            }
        }
        let all = |f: FunctionId, d: &str| -> BTreeMap<String, String> {
            self.function(f)
                .map(|f| f.terminals.keys().map(|p| (p.clone(), d.to_owned())).collect())
                .unwrap_or_default()
        };
        let mut commands: Vec<Command> = renames
            .iter()
            .map(|(f, _, _)| Command::SetDesignations {
                id: *f,
                designations: all(
                    *f,
                    &temporary(format!("~{}", f.0), |designation| {
                        let key = Identifier::Terminal { device: strip, designation: designation.into() };
                        self.available(&key) && !self.in_use(&key)
                    }),
                ),
            })
            .collect();
        commands.extend(renames.iter().map(|(f, _, d)| Command::SetDesignations { id: *f, designations: all(*f, d) }));
        let changes =
            renames.into_iter().map(|(_, from, to)| Change { what: format!("{tag}:{from}"), from, to }).collect();
        Ok((changes, commands))
    }

    fn page_renumbering(&self) -> (Vec<Change>, Vec<Command>) {
        let order = self.pages_in_order();
        let numeric: Vec<&crate::Page> = order
            .iter()
            .copied()
            .filter(|p| !p.name.is_empty() && p.name.bytes().all(|b| b.is_ascii_digit()))
            .collect();
        let mut families: BTreeMap<&str, Vec<&str>> = numeric.iter().map(|p| (p.name.as_str(), Vec::new())).collect();
        let mut fixed = BTreeSet::new();
        for p in &order {
            let end = p.name.find(|c: char| !c.is_ascii_digit()).unwrap_or(p.name.len());
            let (root, suffix) = p.name.split_at(end);
            if let Some(suffixes) = families.get_mut(root) {
                suffixes.push(suffix);
            } else {
                fixed.insert(p.name.as_str());
            }
        }
        let mut roots: BTreeMap<String, String> = BTreeMap::new();
        let mut n = 0u64;
        for p in &numeric {
            let name = loop {
                n += 1;
                let s = n.to_string();
                if families[p.name.as_str()].iter().all(|suffix| {
                    let name = format!("{s}{suffix}");
                    !fixed.contains(name.as_str()) && self.available(&Identifier::Page { name })
                }) {
                    break s;
                }
            };
            roots.insert(p.name.clone(), name);
        }
        // A suffixed page follows its page: 3a becomes 4a when 3 becomes 4.
        let mut renames = Vec::new();
        for p in &order {
            let root = &p.name[..p.name.find(|c: char| !c.is_ascii_digit()).unwrap_or(p.name.len())];
            let Some(new_root) = roots.get(root) else { continue };
            let name = format!("{new_root}{}", &p.name[root.len()..]);
            if name != p.name {
                renames.push((p.id, p.name.clone(), name));
            }
        }
        let mut commands: Vec<Command> = renames
            .iter()
            .map(|(id, _, _)| Command::RenamePage {
                id: *id,
                name: temporary(format!("~renumbering~{}", id.0), |name| {
                    let key = Identifier::Page { name: name.into() };
                    self.available(&key) && !self.in_use(&key)
                }),
            })
            .collect();
        commands.extend(renames.iter().map(|(id, _, name)| Command::RenamePage { id: *id, name: name.clone() }));
        let changes =
            renames.into_iter().map(|(_, from, to)| Change { what: format!("page {from}"), from, to }).collect();
        (changes, commands)
    }
}
