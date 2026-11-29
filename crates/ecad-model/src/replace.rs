//! Replacement, distinct from removal (S0, D23): a device keeps its identity (id, tag,
//! terminals, drawings, wires, layout position) and takes other products. Terminal
//! reconciliation is explicit: the caller gives each terminal whose designation changes;
//! every other terminal keeps its own, and nothing is dropped or reconnected. Nothing is
//! retired, since nothing is removed.

use crate::connectivity::TerminalId;
use crate::numbering::Identifier;
use crate::parts::PartRef;
use crate::project::{Command, DeviceId, ModelError, Project, Result};
use std::collections::{BTreeMap, BTreeSet};

impl Project {
    pub(crate) fn apply_replace(
        &mut self,
        id: DeviceId,
        parts: Vec<PartRef>,
        designations: BTreeMap<TerminalId, String>,
    ) -> Result<Command> {
        let tag = self.device(id)?.tag.clone();
        self.check_part_refs(&parts)?;
        let mut next: BTreeMap<TerminalId, String> = BTreeMap::new();
        for (t, d) in &designations {
            let entry = self.terminals.get(t).ok_or(ModelError::NoTerminal(t.0))?;
            if entry.device != id {
                return Err(ModelError::TerminalOfOtherDevice);
            }
            let d = d.trim();
            if d.is_empty() {
                return Err(ModelError::EmptyNumber);
            }
            if d != entry.designation {
                self.check_slot(id, d, entry.channel.is_some())?;
                self.check_available(&Identifier::Terminal { device: id, designation: d.to_owned() })?;
                next.insert(*t, d.to_owned());
            }
        }
        // A physical group keeps one designation: renamed whole or not at all.
        let touched: BTreeSet<_> = next.keys().filter_map(|t| self.terminals.get(t).map(|e| e.group)).collect();
        let after = |t: &crate::TerminalEntry| next.get(&t.id).cloned().unwrap_or_else(|| t.designation.clone());
        for g in &touched {
            let members: BTreeSet<String> =
                self.terminals.values().filter(|t| t.device == id && t.group == *g).map(after).collect();
            if members.len() != 1 {
                return Err(ModelError::InvalidReconciliation(tag));
            }
        }
        // Strip terminals: one group per designation.
        let mut seen: BTreeMap<String, crate::connectivity::GroupId> = BTreeMap::new();
        for t in self.terminals.values().filter(|t| t.device == id && (!t.point.is_empty() || t.channel.is_some())) {
            let d = after(t);
            if seen.insert(d.clone(), t.group).is_some_and(|g| g != t.group) {
                return Err(ModelError::DuplicateNumber(tag, d));
            }
        }
        let mut undo = BTreeMap::new();
        for (t, d) in next {
            if let Some(entry) = self.terminals.get_mut(&t) {
                undo.insert(t, std::mem::replace(&mut entry.designation, d));
            }
        }
        let d = self.devices.get_mut(&id).ok_or(ModelError::NoDevice(id))?;
        let old = std::mem::replace(&mut d.parts, parts);
        Ok(Command::ReplaceDevice { id, parts: old, designations: undo })
    }
}

/// How one existing terminal fares in a product replacement (12.6).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct TerminalMatch {
    pub terminal: TerminalId,
    pub designation: String,
    /// The new product's terminal it becomes (`None`: no match, flagged until reconciled).
    pub to: Option<String>,
    /// How it was matched: `designation`, `function`, `person` or `none`.
    pub by: &'static str,
    /// Wires at it, drawn or not.
    pub wires: usize,
    pub drawn: bool,
    /// It carries a PLC channel's address.
    pub plc: bool,
}

/// A previewed replacement of one of a device's products: the proposed terminal mapping, what
/// has no match, and the compatibility findings. A person confirms or edits the mapping.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ReplacementPlan {
    pub device: DeviceId,
    pub designation: String,
    /// The product replaced; `None` for a device that had none yet (a first selection).
    pub from: Option<crate::ProductId>,
    pub to: crate::ProductId,
    /// The design definition the selection is checked against, recorded with it.
    pub definition: Option<crate::ProductId>,
    pub matches: Vec<TerminalMatch>,
    /// Terminals of the new product no terminal maps to: the drawings don't show them yet.
    pub new_terminals: Vec<String>,
    /// Compatibility findings: not realising the generic definition, a lower rating, another
    /// coil voltage, a larger footprint, a mechanical product on an electrical device.
    pub issues: Vec<String>,
    /// Compatible products the library or project offers instead (5.1 item 7).
    pub alternatives: Vec<crate::ProductId>,
    /// The device would no longer be safety-related through its product (a person's act only).
    pub weakens_safety: bool,
}

impl ReplacementPlan {
    pub fn unmatched(&self) -> Vec<&TerminalMatch> {
        self.matches.iter().filter(|m| m.to.is_none()).collect()
    }
    pub fn compatible(&self) -> bool {
        self.issues.is_empty()
    }
}

/// Specs where the replacement's value must be at least the definition's.
const AT_LEAST: [&str; 3] = ["rated_current", "power", "rated_voltage"];
/// Specs that must be equal.
const EQUAL: [&str; 1] = ["coil_voltage"];

/// How `new` falls short of the design definition `g` (D39): not realising it nor declared
/// compatible; a required value (one the definition states) missing, unreadable, below it or,
/// for a coil voltage, different. Missing data is never taken as compatible (F02).
pub fn definition_issues(g: &crate::Part, new: &crate::Part) -> Vec<String> {
    let mut issues = Vec::new();
    if new.id == g.id {
        return issues;
    }
    let declared = new.realises == Some(g.id)
        || new.relations.iter().any(|r| {
            r.product == g.id
                && matches!(r.kind, crate::product::RelationKind::Compatible | crate::product::RelationKind::Replaces)
        });
    if !declared {
        issues.push(format!("{} doesn't realise {} and isn't declared compatible with it", new.label(), g.label()));
    }
    for key in AT_LEAST.iter().chain(EQUAL.iter()) {
        let Some((want, unit)) = quantity(g, key) else { continue };
        match quantity(new, key) {
            None => {
                let why = if new.spec(key).is_some_and(crate::product::Spec::unparsed) {
                    "can't be read"
                } else {
                    "is missing"
                };
                issues.push(format!("{key} {why} on {}: the definition needs {want} {unit}", new.label()));
            }
            Some((have, _)) if AT_LEAST.contains(key) && have < want => {
                issues.push(format!("{key} {have} {unit} is below the definition's {want} {unit}"));
            }
            Some((have, _)) if EQUAL.contains(key) && (have - want).abs() > 1e-9 => {
                issues.push(format!("{key} {have} {unit} differs from the definition's {want} {unit}"));
            }
            Some(_) => {}
        }
    }
    issues
}

/// The role of a designation in a product: its function kind.
fn role(p: &crate::Part, designation: &str) -> Option<crate::product::FunctionKind> {
    p.functions.iter().find(|f| f.terminals.iter().any(|t| t == designation)).map(|f| f.kind)
}

fn quantity(p: &crate::Part, key: &str) -> Option<(f64, String)> {
    match p.spec(key)?.value.as_ref()? {
        crate::product::SpecValue::Quantity { value, unit } => Some((*value, unit.clone())),
        crate::product::SpecValue::Text { .. } => None,
    }
}

impl Project {
    /// Plan replacing `from` (one of the device's products; the only or the placeholder one
    /// when `None`) by `to`, a product in the project's catalogue. `person`: a person's edits
    /// of the proposed mapping, by terminal (`None` leaves it unmatched).
    pub fn plan_replacement(
        &self,
        device: DeviceId,
        from: Option<crate::ProductId>,
        to: crate::ProductId,
        person: &BTreeMap<TerminalId, Option<String>>,
    ) -> Result<ReplacementPlan> {
        let d = self.device(device)?;
        let new = self.parts.get(&to).ok_or_else(|| ModelError::UnknownPart(to.0.to_string()))?;
        let from = match from {
            Some(f) => Some(f),
            None => match d.parts.as_slice() {
                [one] => Some(one.product),
                [] => None,
                many => Some(
                    many.iter()
                        .map(|r| r.product)
                        .find(|p| self.parts.get(p).is_some_and(crate::Part::is_placeholder))
                        .ok_or_else(|| {
                            ModelError::InvalidProduct(format!("{} has several products: say which", d.tag))
                        })?,
                ),
            },
        };
        if let Some(f) = from
            && !d.parts.iter().any(|r| r.product == f)
        {
            return Err(ModelError::InvalidProduct(format!("{} doesn't use that product", d.tag)));
        }
        let old: Option<&crate::Part> =
            from.map(|f| self.parts.get(&f).ok_or_else(|| ModelError::UnknownPart(f.0.to_string()))).transpose()?;
        // The device's terminal pattern after the replacement: the new product's and the
        // other products' (an auxiliary block stays).
        let others: Vec<String> = d
            .parts
            .iter()
            .filter(|r| Some(r.product) != from)
            .filter_map(|r| self.parts.get(&r.product))
            .flat_map(crate::Part::terminal_pattern)
            .collect();
        let new_pattern = new.terminal_pattern();
        let mut pattern = new_pattern.clone();
        pattern.extend(others.iter().cloned());
        let mut issues = Vec::new();
        if new_pattern.is_empty() && !new.mechanical {
            issues.push(format!("{} has no terminal pattern: its terminals can't be checked", new.label()));
        }
        // Wires and drawings at each terminal.
        let c = self.connectivity();
        let mut wires: BTreeMap<TerminalId, usize> = BTreeMap::new();
        for conn in self.connections.values() {
            for r in [&conn.from, &conn.to] {
                if let Some(crate::Endpoint::Terminal(t)) = c.endpoint(r) {
                    *wires.entry(t).or_default() += 1;
                }
            }
        }
        for w in self.undrawn.values() {
            for e in [w.from, w.to] {
                if let crate::Endpoint::Terminal(t) = e {
                    *wires.entry(t).or_default() += 1;
                }
            }
        }
        // By function: the n-th terminal of the old product's n-th function of a kind is the
        // same terminal of the new product's.
        let position = |p: &crate::Part, designation: &str| -> Option<(crate::product::FunctionKind, usize, usize)> {
            let mut seen: BTreeMap<crate::product::FunctionKind, usize> = BTreeMap::new();
            for f in &p.functions {
                let n = seen.entry(f.kind).or_default();
                if let Some(i) = f.terminals.iter().position(|t| t == designation) {
                    return Some((f.kind, *n, i));
                }
                *n += 1;
            }
            None
        };
        let at = |p: &crate::Part, (kind, n, i): (crate::product::FunctionKind, usize, usize)| -> Option<String> {
            p.functions.iter().filter(|f| f.kind == kind).nth(n).and_then(|f| f.terminals.get(i)).cloned()
        };
        let mut matches = Vec::new();
        let mut terminals: Vec<&crate::TerminalEntry> =
            self.terminals.values().filter(|t| t.device == device).collect();
        terminals.sort_by(|a, b| (&a.designation, &a.point, a.id).cmp(&(&b.designation, &b.point, b.id)));
        for t in terminals {
            let (to, by) = if let Some(choice) = person.get(&t.id) {
                // A person's target must be a terminal of the device's new pattern, of the same
                // role where both roles are known (F02).
                if let Some(target) = choice {
                    if !pattern.is_empty() && !pattern.contains(target) {
                        return Err(ModelError::InvalidProduct(format!(
                            "{}:{} can't map to `{target}`: not a terminal of {}",
                            d.tag,
                            t.designation,
                            new.label()
                        )));
                    }
                    if let (Some(from), Some(to)) = (old.and_then(|o| role(o, &t.designation)), role(new, target))
                        && from != to
                    {
                        return Err(ModelError::InvalidProduct(format!(
                            "{}:{} ({from:?}) can't map to `{target}` ({to:?}): another role",
                            d.tag, t.designation
                        )));
                    }
                }
                (choice.clone(), if choice.is_some() { "person" } else { "none" })
            } else if pattern.is_empty() || new.mechanical && new_pattern.is_empty() && others.is_empty() {
                // Nothing to check against: kept as it is.
                (Some(t.designation.clone()), "designation")
            } else if pattern.contains(&t.designation) {
                (Some(t.designation.clone()), "designation")
            } else if let Some(m) = old.and_then(|o| position(o, &t.designation)).and_then(|pos| at(new, pos)) {
                (Some(m), "function")
            } else {
                (None, "none")
            };
            matches.push(TerminalMatch {
                terminal: t.id,
                designation: t.designation.clone(),
                to,
                by,
                wires: wires.get(&t.id).copied().unwrap_or(0),
                drawn: c.terminals.get(&t.id).is_some_and(|x| !x.drawings.is_empty()),
                plc: t.channel.is_some(),
            });
        }
        // Each target once (a strip's sides and levels share a designation by group, which
        // the replacement itself checks).
        let mut seen: BTreeMap<&String, crate::connectivity::GroupId> = BTreeMap::new();
        for m in &matches {
            let (Some(to), Some(entry)) = (m.to.as_ref(), self.terminals.get(&m.terminal)) else { continue };
            if let Some(g) = seen.insert(to, entry.group)
                && g != entry.group
            {
                return Err(ModelError::InvalidProduct(format!("{}: two terminals would both be `{to}`", d.tag)));
            }
        }
        let mapped: BTreeSet<&String> = matches.iter().filter_map(|m| m.to.as_ref()).collect();
        let new_terminals = new_pattern.iter().filter(|t| !mapped.contains(t)).cloned().collect();
        // Compatibility, against the definition the device was designed with (D39): the one
        // recorded with its selection, else the generic product it has, or the one that
        // realises.
        let recorded = d.selection.as_ref().and_then(|s| s.definition).and_then(|g| self.parts.get(&g));
        let definition = recorded.or(match old {
            Some(o) if o.kind == crate::product::ProductKind::Generic => Some(o),
            Some(o) => o.realises.and_then(|g| self.parts.get(&g)),
            None => None,
        });
        if let Some(g) = definition {
            issues.extend(definition_issues(g, new));
        } else if let Some(old) = old
            && old.id != new.id
            && !new.relations.iter().any(|r| {
                r.product == old.id
                    && matches!(
                        r.kind,
                        crate::product::RelationKind::Compatible | crate::product::RelationKind::Replaces
                    )
            })
            && !old.relations.iter().any(|r| r.product == new.id && r.kind == crate::product::RelationKind::VariantOf)
            && !new.relations.iter().any(|r| r.product == old.id && r.kind == crate::product::RelationKind::VariantOf)
        {
            issues.push(format!("{} is not declared compatible with {}", new.label(), old.label()));
        }
        if new.mechanical && self.functions_of(device).next().is_some() {
            issues.push(format!("{} is mechanical: it has no terminals for the drawings", new.label()));
        }
        if let Some(old) = old
            && self.panel_item_of(device).is_some()
            && let (Some(w), Some(h)) = (new.width, new.height)
            && (old.width.is_some_and(|ow| w > ow + 1e-9) || old.height.is_some_and(|oh| h > oh + 1e-9))
        {
            issues.push(format!(
                "a larger footprint ({w} x {h} mm against {} x {} mm): check the layout",
                old.width.unwrap_or(0.0),
                old.height.unwrap_or(0.0)
            ));
        }
        if let (Some(nc), Some(oc)) = (new.clearances, old.and_then(|o| o.clearances)) {
            let more = |a: Option<f64>, b: Option<f64>| a.unwrap_or(0.0) > b.unwrap_or(0.0) + 1e-9;
            if more(nc.top, oc.top) || more(nc.bottom, oc.bottom) || more(nc.left, oc.left) || more(nc.right, oc.right)
            {
                issues.push("larger clearances than the product it replaces: check the layout".into());
            }
        }
        let alternatives = self
            .parts
            .values()
            .filter(|p| p.id != new.id && Some(p.id) != from)
            .filter(|p| {
                definition.is_some_and(|g| p.realises == Some(g.id))
                    || p.relations.iter().any(|r| {
                        Some(r.product) == from
                            && matches!(
                                r.kind,
                                crate::product::RelationKind::Compatible | crate::product::RelationKind::Replaces
                            )
                    })
            })
            .map(|p| p.id)
            .collect();
        let safe_before = self.is_safety_related(device);
        let mut after = self.clone();
        if let Some(dev) = after.devices.get_mut(&device) {
            match from {
                Some(f) => {
                    for r in dev.parts.iter_mut().filter(|r| r.product == f) {
                        r.product = to;
                    }
                }
                None => dev.parts.push(PartRef::to(to, 1)),
            }
        }
        Ok(ReplacementPlan {
            device,
            designation: self.full_designation(device),
            from,
            to,
            matches,
            new_terminals,
            issues,
            alternatives,
            weakens_safety: safe_before && !after.is_safety_related(device),
            definition: definition.map(|g| g.id),
        })
    }

    /// The commands of a confirmed replacement: one [`Command::ReplaceDevice`] (same device,
    /// mapped terminals keep their ids, wires and drawings) and the unmatched terminals flagged.
    /// Nothing is removed or reconnected.
    pub fn replacement_commands(&self, plan: &ReplacementPlan, accept: bool) -> Result<Vec<Command>> {
        if !plan.compatible() && !accept {
            return Err(ModelError::InvalidProduct(format!("not compatible: {}", plan.issues.join("; "))));
        }
        let d = self.device(plan.device)?;
        let mut parts: Vec<PartRef> = d
            .parts
            .iter()
            .map(|r| if Some(r.product) == plan.from { PartRef { product: plan.to, ..r.clone() } } else { r.clone() })
            .collect();
        if plan.from.is_none() {
            parts.push(PartRef::to(plan.to, 1));
        }
        let designations: BTreeMap<TerminalId, String> = plan
            .matches
            .iter()
            .filter_map(|m| m.to.as_ref().filter(|to| **to != m.designation).map(|to| (m.terminal, to.clone())))
            .collect();
        let mut cmds = vec![Command::ReplaceDevice { id: plan.device, parts, designations }];
        let flags: BTreeMap<TerminalId, bool> = plan
            .matches
            .iter()
            .filter_map(|m| {
                let was = self.terminals.get(&m.terminal).is_some_and(|t| t.unreconciled);
                let now = m.to.is_none();
                (was != now).then_some((m.terminal, now))
            })
            .collect();
        if !flags.is_empty() {
            cmds.push(Command::MarkUnreconciled(flags));
        }
        // The selection is recorded with its definition and the findings accepted for a
        // draft: release evaluates it again, and an accepted finding never makes it releasable.
        let selection =
            crate::product::Selection { product: plan.to, definition: plan.definition, accepted: plan.issues.clone() };
        cmds.push(Command::SetSelection { device: plan.device, selection: Some(selection) });
        Ok(cmds)
    }

    /// Why a device's recorded selection isn't compatible now: evaluated again against its
    /// design definition whenever it can be (after edits, refreshes, reopening); otherwise the
    /// findings a person accepted for a draft, which only a compatible selection clears.
    pub fn selection_issues(&self, device: DeviceId) -> Vec<String> {
        let Some(d) = self.devices.get(&device) else { return Vec::new() };
        let Some(s) = &d.selection else { return Vec::new() };
        if !d.parts.iter().any(|r| r.product == s.product) {
            return vec![format!("{}'s recorded selection is no longer among its products: select again", d.tag)];
        }
        let Some(new) = self.parts.get(&s.product) else { return Vec::new() };
        match s.definition.and_then(|g| self.parts.get(&g)) {
            Some(g) => definition_issues(g, new),
            None => s.accepted.clone(),
        }
    }

    /// What going from `self` to `after` does to product selections that only a person may
    /// settle (M9, F03): the shared test every path applies — the registry's ordinary edits,
    /// change sets, automation and the app's part controls. Each finding names the device or
    /// product:
    /// - a wired or drawn terminal newly without a terminal of the device's products;
    /// - a selection newly incompatible with its definition, or no longer among the products;
    /// - a first product for a device already wired, drawn or safety-related, or a device's
    ///   last product removed (select and remove with `replace_product` and
    ///   `remove_device_product`);
    /// - a used product's kind, class, safety, mechanical or realised definition changed.
    ///
    /// Ordinary accessory and quantity changes that leave every terminal matched find nothing.
    pub fn product_consequences(&self, after: &Project) -> Vec<String> {
        let mut out = Vec::new();
        let changed_parts: std::collections::BTreeSet<crate::ProductId> = self
            .parts
            .keys()
            .chain(after.parts.keys())
            .filter(|id| self.parts.get(id) != after.parts.get(id))
            .copied()
            .collect();
        let used = self.used_products();
        for id in changed_parts.iter().filter(|id| used.contains(id)) {
            let (Some(a), Some(b)) = (self.parts.get(id), after.parts.get(id)) else { continue };
            let mut what = Vec::new();
            if a.kind != b.kind {
                what.push("kind");
            }
            if a.class != b.class {
                what.push("class");
            }
            if a.safety != b.safety {
                what.push("safety");
            }
            if a.mechanical != b.mechanical {
                what.push("mechanical");
            }
            if a.realises != b.realises {
                what.push("realised definition");
            }
            if !what.is_empty() {
                out.push(format!("{} is in use: its {} changes", a.label(), what.join(", ")));
            }
        }
        let devices: Vec<DeviceId> = after
            .devices
            .values()
            .filter(|d| {
                self.devices.get(&d.id).is_some_and(|b| {
                    b.parts != d.parts
                        || b.selection != d.selection
                        || d.parts.iter().chain(&b.parts).any(|r| changed_parts.contains(&r.product))
                        || d.selection.as_ref().and_then(|s| s.definition).is_some_and(|g| changed_parts.contains(&g))
                })
            })
            .map(|d| d.id)
            .collect();
        if devices.is_empty() {
            return out;
        }
        let (use_before, use_after) = (self.terminal_use(), after.terminal_use());
        for id in devices {
            let (Some(b), Some(d)) = (self.devices.get(&id), after.devices.get(&id)) else { continue };
            let tag = after.full_designation(id);
            // A first product for a device already wired, drawn or safety-related is a
            // selection to review (a removal and an addition are a replacement in two steps).
            if b.parts.is_empty()
                && !d.parts.is_empty()
                && (self.is_safety_related(id)
                    || after.is_safety_related(id)
                    || self
                        .terminals
                        .values()
                        .any(|t| t.device == id && (use_before.0.contains_key(&t.id) || use_before.1.contains(&t.id))))
            {
                out.push(format!("{tag} gets its first product: select it with replace_product"));
            }
            if !b.parts.is_empty() && d.parts.is_empty() {
                out.push(format!("{tag} loses its last product"));
            }
            let was: std::collections::BTreeSet<TerminalId> =
                self.unmatched_with(id, &use_before).into_iter().collect();
            for t in after.unmatched_with(id, &use_after).into_iter().filter(|t| !was.contains(t)) {
                let name = after.terminals.get(&t).map(|t| t.designation.clone()).unwrap_or_default();
                out.push(format!("{tag}:{name} is wired or drawn and its products no longer have it"));
            }
            let before_issues = self.selection_issues(id);
            for issue in after.selection_issues(id).into_iter().filter(|i| !before_issues.contains(i)) {
                out.push(format!("{tag}: {issue}"));
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Whether a person may map a terminal waiting for reconciliation to `to` (F02): `to` must
    /// be a terminal of the device's products, not already another terminal's, and of the same
    /// role where the terminal's role is known.
    pub fn check_reconcile_target(&self, device: DeviceId, terminal: TerminalId, to: &str) -> Result<()> {
        let bad = |m: String| Err(ModelError::InvalidProduct(m));
        let d = self.device(device)?;
        let Some(t) = self.terminals.get(&terminal).filter(|t| t.device == device) else {
            return bad("no such terminal on the device".into());
        };
        let Some(pattern) = self.device_pattern(device) else {
            return bad(format!("{}'s products declare no terminals to map {} to", d.tag, t.designation));
        };
        if !pattern.iter().any(|p| p == to) {
            return bad(format!("{} has no terminal {to} (its products have {})", d.tag, pattern.join(" ")));
        }
        if self.terminals.values().any(|o| o.device == device && o.id != terminal && o.designation == to) {
            return bad(format!("{}:{to} is already another terminal: map each target once", d.tag));
        }
        let products: Vec<&crate::Part> = d.parts.iter().filter_map(|r| self.parts.get(&r.product)).collect();
        let target = products.iter().find_map(|p| role(p, to));
        let current = products.iter().find_map(|p| role(p, &t.designation));
        if let (Some(a), Some(b)) = (current, target)
            && a != b
        {
            return bad(format!("{} is a {a:?} terminal and {to} a {b:?} one", t.designation));
        }
        Ok(())
    }

    /// Whether a terminal is wired or drawn (it can't be accepted unmatched: F02).
    pub fn terminal_in_use(&self, terminal: TerminalId) -> bool {
        let (wires, drawn) = self.terminal_use();
        wires.contains_key(&terminal) || drawn.contains(&terminal)
    }
}
