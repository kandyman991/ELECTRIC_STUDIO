//! How new devices and wires are named, as a project setting.
//!
//! Tags come from a format such as `-{letters}{n}` (`-K1`) or `{page}{letters}{n}` (`A2SB1`,
//! page A2, letter code SB). Wire numbers are either one per wire (`W1`, `W2`…) or one per
//! potential: every wire of a potential carries the potential's name (`+A100`, `L1`) or a number
//! from a format such as `{page}{n:02}` (`P201` on page P2).

use crate::project::{Command, ConnectionId, ConnectionRef, PageId, Project};
use crate::symbol::{Role, SymbolId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WireNumbering {
    /// Every wire its own number.
    #[default]
    PerWire,
    /// All wires of a potential share one number: its name, or one from the format.
    PerPotential,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Naming {
    /// New device tags. `{page}` the page name, `{letters}` the symbol's letter code (its tag
    /// prefix without the leading `-`), `{n}` the first free number.
    pub tag_format: String,
    pub wire_numbering: WireNumbering,
    /// New wire numbers. `{page}`, and `{n}` or `{n:02}` (zero-padded to two digits).
    pub wire_format: String,
    /// Wires on a PLC channel take their number from its address, e.g. `{io}{byte}{bit:02}`
    /// gives `I005` for I0.5 and `O306` for Q3.6: `{io}` is I for inputs and O for outputs,
    /// `{byte}`, `{bit}` (or `{bit:02}`) the address's parts, `{address}` the whole. Empty: off.
    pub plc_wire_format: String,
}

impl Default for Naming {
    fn default() -> Self {
        Naming {
            tag_format: "-{letters}{n}".into(),
            wire_numbering: WireNumbering::PerWire,
            wire_format: "W{n}".into(),
            plc_wire_format: String::new(),
        }
    }
}

impl Naming {
    /// The style of the reference project: `A2SB1`, and `P201` per potential.
    pub fn by_page() -> Self {
        Naming {
            tag_format: "{page}{letters}{n}".into(),
            wire_numbering: WireNumbering::PerPotential,
            wire_format: "{page}{n:02}".into(),
            plc_wire_format: "{io}{byte}{bit:02}".into(),
        }
    }

    /// Whether the formats can produce names: each needs `{n}` (or `{n:0W}`) once, and only
    /// known placeholders.
    pub fn is_valid(&self) -> bool {
        valid(&self.tag_format, &["page", "letters"])
            && valid(&self.wire_format, &["page"])
            && valid_plc(&self.plc_wire_format)
    }

    /// The number the PLC wire format gives a channel's address (`I0.5`, `%Q3.6`), if it is on
    /// and the address has a byte and a bit.
    pub fn plc_wire_number(&self, address: &str) -> Option<String> {
        if self.plc_wire_format.is_empty() {
            return None;
        }
        let a = address.trim().trim_start_matches('%');
        let letters: String = a.chars().take_while(char::is_ascii_alphabetic).collect();
        let (byte, bit) = a[letters.len()..].split_once('.')?;
        let (byte, bit): (u32, u32) = (byte.parse().ok()?, bit.parse().ok()?);
        // Inputs I (E in German), outputs Q (A in German).
        let io = match letters.to_ascii_uppercase().chars().next()? {
            'I' | 'E' => "I",
            'Q' | 'A' => "O",
            _ => return None,
        };
        Some(
            self.plc_wire_format
                .replace("{io}", io)
                .replace("{byte}", &byte.to_string())
                .replace("{bit:02}", &format!("{bit:02}"))
                .replace("{bit}", &bit.to_string())
                .replace("{address}", address.trim()),
        )
    }
}

/// A PLC wire format is empty or uses only its own placeholders, and at least one.
fn valid_plc(format: &str) -> bool {
    if format.is_empty() {
        return true;
    }
    let mut rest = format;
    let mut found = 0;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { return false };
        if !["io", "byte", "bit", "bit:02", "address"].contains(&&rest[i + 1..i + j]) {
            return false;
        }
        found += 1;
        rest = &rest[i + j + 1..];
    }
    found > 0
}

/// Split a format at its counter: (text before, zero-pad width, text after), with the other
/// placeholders filled in.
fn split(format: &str, page: &str, letters: &str) -> Option<(String, usize, String)> {
    let filled = format.replace("{page}", page).replace("{letters}", letters);
    let start = filled.find("{n")?;
    let end = start + filled[start..].find('}')?;
    let width = match &filled[start + 2..end] {
        "" => 0,
        spec => spec.strip_prefix(':')?.parse().ok()?,
    };
    Some((filled[..start].to_owned(), width, filled[end + 1..].to_owned()))
}

fn valid(format: &str, allowed: &[&str]) -> bool {
    let mut rest = format;
    let mut counters = 0;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { return false };
        let name = &rest[i + 1..i + j];
        if name == "n" || name.strip_prefix("n:0").is_some_and(|w| w.parse::<u8>().is_ok_and(|w| w <= 6)) {
            counters += 1;
        } else if !allowed.contains(&name) {
            return false;
        }
        rest = &rest[i + j + 1..];
    }
    counters == 1
}

/// The first name `before{n}after`, n from 1, for which `taken` is false.
#[cfg(test)]
fn first_free(before: &str, width: usize, after: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..).map(|n| format!("{before}{n:0width$}{after}")).find(|s| !taken(s)).unwrap_or_default()
}

impl Project {
    /// The tag for a new device drawn with `symbol` on `page`. Potential and interruption points
    /// and junctions are names, not device tags: they keep their own prefix (`L+1`, `I1`, `J1`).
    pub fn new_tag(&self, symbol: &SymbolId, page: PageId) -> String {
        self.new_tag_in_section(symbol, page, None)
    }

    /// Allocate for an exact destination; a missing section is refused by placement.
    pub fn new_tag_in_section(&self, symbol: &SymbolId, page: PageId, section: Option<crate::SectionId>) -> String {
        let (prefix, role) = match self.symbol(symbol) {
            Ok(s) => (s.tag_prefix.clone(), s.role),
            Err(_) => ("-".to_owned(), Role::Single),
        };
        if self.node_kind_of(symbol).is_some() && (!prefix.starts_with('-') || role.joins_drawings()) {
            return self.next_tag(if prefix.is_empty() { "-" } else { &prefix });
        }
        self.tag_from_prefix(&prefix, page, section, None, !role.joins_drawings())
    }

    /// Allocate a tag without requiring a schematic symbol, for equipment planned in the layout.
    pub fn new_device_tag(
        &self,
        prefix: &str,
        page: PageId,
        section: Option<crate::SectionId>,
        location: Option<crate::LocationId>,
    ) -> String {
        self.tag_from_prefix(prefix, page, section, location, true)
    }

    fn tag_from_prefix(
        &self,
        prefix: &str,
        page: PageId,
        section: Option<crate::SectionId>,
        location: Option<crate::LocationId>,
        device: bool,
    ) -> String {
        let is_device = prefix.starts_with('-') && device;
        let page = self.page(page).map(|p| p.name.clone()).unwrap_or_default();
        let parts = if is_device { split(&self.naming.tag_format, &page, &prefix[1..]) } else { None };
        match parts {
            // Sequential by default (D22): after the highest tag ever given in this series.
            Some((before, width, after)) => self.next_in_series(
                crate::numbering::Kind::Tag,
                (&before, width, &after),
                |t| {
                    self.tag_name_conflict(t, section, location, None).is_some()
                        || self.nodes.values().any(|n| n.name == t)
                        || !self.available(&crate::Identifier::Tag { tag: t.to_owned() })
                },
                self.devices
                    .values()
                    .filter(|d| self.tag_scope.is_project() || d.section == section)
                    .map(|d| d.tag.clone()),
                |tag| self.tag_key(section, tag),
            ),
            None => {
                let prefix = if prefix.is_empty() { "-" } else { prefix };
                (1..)
                    .map(|n| format!("{prefix}{n}"))
                    .find(|t| {
                        self.tag_name_conflict(t, section, location, None).is_none()
                            && !self.nodes.values().any(|n| n.name == *t)
                            && self.check_tag_available(section, t).is_ok()
                    })
                    .unwrap_or_default()
            }
        }
    }

    /// The number the PLC wire format gives wires on these points: from the address of the first
    /// PLC channel among them that has one.
    fn plc_number_of(&self, points: &[ConnectionRef]) -> Option<String> {
        points.iter().find_map(|r| {
            let f = self.function(r.function).ok()?;
            matches!(self.role(f.id).ok()?, Role::PlcChannel { .. })
                .then(|| self.naming.plc_wire_number(self.property(f, crate::ADDRESS)))?
        })
    }

    pub fn wire_number(&self, id: ConnectionId) -> Option<&str> {
        self.connections
            .get(&id)
            .and_then(|c| c.wire_number.as_deref())
            .or_else(|| self.undrawn.get(&id).and_then(|w| w.wire_number.as_deref()))
    }

    fn wire_number_taken(&self, number: &str) -> bool {
        self.wire_number_in_use(number)
            || !self.available(&crate::numbering::Identifier::Wire { number: number.to_owned() })
    }

    /// The next number from the wire format on `page`, by the wire numbering policy
    /// (sequential by default, D22), skipping reserved and retired numbers.
    pub fn next_wire_number(&self, page: PageId) -> String {
        let page = self.page(page).map(|p| p.name.clone()).unwrap_or_default();
        let (before, width, after) =
            split(&self.naming.wire_format, &page, "").unwrap_or(("W".into(), 0, String::new()));
        let numbers = self
            .connections
            .values()
            .filter_map(|c| c.wire_number.clone())
            .chain(self.undrawn.values().filter_map(|w| w.wire_number.clone()));
        self.next_in_series(
            crate::numbering::Kind::Wire,
            (&before, width, &after),
            |n| self.wire_number_in_use(n),
            numbers,
            |number| crate::numbering::Identifier::Wire { number },
        )
    }

    /// The number for a new wire from `from` to `to`. Per wire: the next number (or the PLC
    /// channel's). Per potential: the name of the potential the wire joins, or the number its
    /// wires already carry, the `from` side first, or a new one. Joining two numbered
    /// potentials renumbers neither (S0, D22): the wire takes the `from` side's number and the
    /// `wire-numbers-differ` check reports the mismatch until someone reconciles them
    /// explicitly ([`Self::set_wire_number_commands`]).
    pub fn number_for_new_wire(&self, from: &ConnectionRef, to: &ConnectionRef) -> String {
        let page = self.function(from.function).map(|f| f.page).unwrap_or_default();
        if self.naming.wire_numbering == WireNumbering::PerWire {
            let plc = self.plc_number_of(&[from.clone(), to.clone()]).filter(|n| !self.wire_number_taken(n));
            return plc.unwrap_or_else(|| self.next_wire_number(page));
        }
        let potentials = self.potentials();
        let find = |r: &ConnectionRef| potentials.iter().find(|p| p.points.contains(r));
        let endpoints = [find(from), find(to)];
        if let [Some(start), Some(end)] = endpoints
            && !std::ptr::eq(start, end)
        {
            let number = |p: &crate::Potential| p.connections.iter().find_map(|c| self.wire_number(*c));
            if let (Some(origin), Some(_)) = (number(start), number(end)) {
                return origin.to_owned();
            }
        }
        let sides: Vec<_> = endpoints.into_iter().flatten().collect();
        let name = sides.iter().find_map(|p| p.name());
        // A channel's own end may not be on a potential yet (no wire): count it too.
        let mut points: Vec<ConnectionRef> = sides.iter().flat_map(|p| p.points.iter().cloned()).collect();
        points.extend([from.clone(), to.clone()]);
        let name = name
            .or_else(|| self.plc_number_of(&points))
            .filter(|n| self.available(&crate::Identifier::Wire { number: n.clone() }));
        let existing =
            sides.iter().find_map(|p| p.connections.iter().find_map(|c| self.wire_number(*c).map(str::to_owned)));
        name.or(existing).unwrap_or_else(|| self.next_wire_number(page))
    }

    /// Number a wire whose endpoints exist independently of any drawing.
    pub(crate) fn number_for_undrawn_wire(&self, page: PageId, from: crate::Endpoint, to: crate::Endpoint) -> String {
        use crate::Endpoint;
        let plc_number = |end: Endpoint| {
            let Endpoint::Terminal(id) = end else { return None };
            let channel = self.terminals.get(&id)?.channel.as_ref()?;
            self.naming.plc_wire_number(&channel.address)
        };
        if self.naming.wire_numbering == WireNumbering::PerWire {
            return [from, to]
                .into_iter()
                .find_map(plc_number)
                .filter(|n| !self.wire_number_taken(n))
                .unwrap_or_else(|| self.next_wire_number(page));
        }
        let netlist = self.netlist();
        let find = |end| netlist.nets.iter().find(|net| net.endpoints.contains(&end));
        let sides = [find(from), find(to)];
        let number = |net: &crate::connectivity::Net| net.wires.iter().find_map(|&id| self.wire_number(id));
        if let [Some(a), Some(b)] = sides
            && !std::ptr::eq(a, b)
            && let (Some(first), Some(_)) = (number(a), number(b))
        {
            return first.to_owned();
        }
        let potential = |end| match end {
            Endpoint::Node(id) => {
                self.nodes.get(&id).filter(|node| node.kind == crate::NodeKind::Potential).map(|node| node.name.clone())
            }
            Endpoint::Terminal(_) => None,
        };
        let name = sides
            .iter()
            .flatten()
            .find_map(|net| net.names.first().cloned())
            .or_else(|| [from, to].into_iter().find_map(potential))
            .or_else(|| {
                sides
                    .iter()
                    .flatten()
                    .flat_map(|net| net.endpoints.iter().copied())
                    .chain([from, to])
                    .find_map(plc_number)
            })
            .filter(|name| self.available(&crate::Identifier::Wire { number: name.clone() }));
        name.or_else(|| sides.into_iter().flatten().find_map(number).map(str::to_owned))
            .unwrap_or_else(|| self.next_wire_number(page))
    }

    /// Commands that give wire `c` the number `number`: per potential, every wire of its
    /// potential.
    pub fn set_wire_number_commands(&self, c: ConnectionId, number: Option<String>) -> Vec<Command> {
        let wires = match self.naming.wire_numbering {
            WireNumbering::PerWire => vec![c],
            WireNumbering::PerPotential => self.potential_of(c).map_or_else(|| vec![c], |p| p.connections),
        };
        wires.into_iter().map(|id| Command::SetWireNumber { id, number: number.clone() }).collect()
    }

    /// Commands that renumber every wire from scratch, page by page in page order and down each
    /// page column by column. Per potential, a named potential takes its name, one on a PLC
    /// channel the number from its address (with a PLC wire format), and the others a new
    /// number on the page where they start.
    pub fn renumber_all_wires(&self) -> Vec<Command> {
        let order: Vec<PageId> = self.pages_in_order().iter().map(|p| p.id).collect();
        let place = |c: ConnectionId| {
            let f = self.connection(c).ok().and_then(|c| self.function(c.from.function).ok());
            let page = f.map(|f| f.page).unwrap_or_default();
            let at = f.map_or(crate::Point::ZERO, |f| f.position);
            (order.iter().position(|p| *p == page).unwrap_or(usize::MAX), self.sheet.column_of(at), -at.y, page)
        };
        // Clear first, so new numbers can reuse old ones.
        let mut scratch = self.clone();
        let mut cmds = Vec::new();
        for id in self.connections.keys().chain(self.undrawn.keys()) {
            cmds.push(Command::SetWireNumber { id: *id, number: None });
            if let Some(c) = scratch.connections.get_mut(id) {
                c.wire_number = None;
            } else if let Some(w) = scratch.undrawn.get_mut(id) {
                w.wire_number = None;
            }
        }
        let mut groups: Vec<(Option<String>, Vec<ConnectionId>)> = match self.naming.wire_numbering {
            WireNumbering::PerWire => {
                self.connections.keys().chain(self.undrawn.keys()).map(|c| (None, vec![*c])).collect()
            }
            WireNumbering::PerPotential => self
                .potentials()
                .into_iter()
                .filter(|p| !p.connections.is_empty())
                .map(|p| (p.name().or_else(|| self.plc_number_of(&p.points)), p.connections))
                .collect(),
        };
        let first = |ids: &[ConnectionId]| {
            ids.iter().map(|c| place(*c)).min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        };
        groups.sort_by(|a, b| first(&a.1).partial_cmp(&first(&b.1)).unwrap_or(std::cmp::Ordering::Equal));
        for (name, ids) in groups {
            let page = first(&ids).map(|p| p.3).unwrap_or_default();
            let number = name
                .filter(|n| scratch.available(&crate::Identifier::Wire { number: n.clone() }))
                .unwrap_or_else(|| scratch.next_wire_number(page));
            for id in ids {
                if let Some(c) = scratch.connections.get_mut(&id) {
                    c.wire_number = Some(number.clone());
                } else if let Some(w) = scratch.undrawn.get_mut(&id) {
                    w.wire_number = Some(number.clone());
                }
                cmds.push(Command::SetWireNumber { id, number: Some(number.clone()) });
            }
        }
        cmds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn formats_split_at_the_counter() {
        assert_eq!(split("{page}{n:02}", "P2", ""), Some(("P2".into(), 2, String::new())));
        assert_eq!(split("-{letters}{n}", "1", "KM"), Some(("-KM".into(), 0, String::new())));
        assert_eq!(split("W{n}x", "1", ""), Some(("W".into(), 0, "x".into())));
        assert_eq!(split("no counter", "1", ""), None);
        assert!(Naming::default().is_valid() && Naming::by_page().is_valid());
        assert!(!Naming { tag_format: "{page}{letters}".into(), ..Naming::default() }.is_valid(), "no counter");
        assert!(!Naming { wire_format: "{n}{n}".into(), ..Naming::default() }.is_valid(), "two counters");
        assert!(!Naming { wire_format: "{letters}{n}".into(), ..Naming::default() }.is_valid(), "no letters for wires");
        assert_eq!(first_free("P2", 2, "", |s| s == "P201"), "P202");
    }

    #[test]
    fn plc_wires_are_numbered_from_the_channel_address() {
        let n = Naming::by_page();
        assert_eq!(n.plc_wire_number("I0.5").as_deref(), Some("I005"));
        assert_eq!(n.plc_wire_number("%Q3.6").as_deref(), Some("O306"));
        assert_eq!(n.plc_wire_number("E1.2").as_deref(), Some("I102"), "German inputs");
        assert_eq!(n.plc_wire_number("IW256"), None, "no bit: an analog word");
        assert_eq!(Naming::default().plc_wire_number("I0.5"), None, "off by default");
        assert!(!Naming { plc_wire_format: "{n}".into(), ..Naming::by_page() }.is_valid());
        assert!(Naming { plc_wire_format: "X{address}".into(), ..Naming::by_page() }.is_valid());

        let mut p = crate::sample::with_plc().unwrap();
        p.naming = Naming::by_page();
        for cmd in p.renumber_all_wires() {
            p.apply(cmd).unwrap();
        }
        let numbers: BTreeSet<String> = p.connections.values().filter_map(|c| c.wire_number.clone()).collect();
        // Each wired digital channel's potential carries its address.
        let mut checked = 0;
        for ch in p.plc_channels_of(crate::sample::KF1) {
            let Some(want) = p.naming.plc_wire_number(&ch.address) else { continue };
            let wired = p.connections.values().any(|c| c.from.function == ch.function || c.to.function == ch.function);
            if wired {
                assert!(numbers.contains(&want), "{want} missing from {numbers:?}");
                checked += 1;
            }
        }
        assert!(checked > 0, "the sample has wired digital channels");
    }

    use crate::geometry::{Point, Rotation};
    use crate::project::{Connection, Device, DeviceId, Function, FunctionId};
    use crate::sample::{PAGE_1, start_circuit};

    fn place(p: &mut Project, symbol: &str, tag: Option<&str>, at: (f64, f64)) -> FunctionId {
        let symbol = SymbolId::new(symbol);
        let tag = tag.map_or_else(|| p.new_tag(&symbol, PAGE_1), str::to_owned);
        let device = match p.device_by_tag(&tag) {
            Some(d) => d.id,
            None => {
                let id = DeviceId::new();
                p.add_device(Device::new(id, &tag, "")).unwrap();
                id
            }
        };
        let id = FunctionId::new();
        let designations = p.next_designations(device, &symbol);
        p.place(Function {
            node: None,
            terminals: Default::default(),
            id,
            device,
            symbol,
            page: PAGE_1,
            position: Point::new(at.0, at.1),
            rotation: Rotation::R0,
            designations,
            properties: Default::default(),
            mirrored: false,
        })
        .unwrap();
        id
    }

    fn wire(p: &mut Project, a: (FunctionId, &str), b: (FunctionId, &str)) -> String {
        let (from, to) = (ConnectionRef::new(a.0, a.1), ConnectionRef::new(b.0, b.1));
        let number = p.number_for_new_wire(&from, &to);
        p.connect(Connection {
            bend: None,
            id: ConnectionId::new(),
            from,
            to,
            wire_number: Some(number.clone()),
            spec: Default::default(),
        })
        .unwrap();
        number
    }

    #[test]
    fn tags_follow_the_format_and_potentials_share_one_number() {
        let mut p = start_circuit().unwrap();
        assert_eq!(p.new_tag(&SymbolId::new("iec.coil"), PAGE_1), "-K2", "the default format");
        p.apply(Command::SetNaming(Naming::by_page())).unwrap();
        assert_eq!(p.new_tag(&SymbolId::new("iec.coil"), PAGE_1), "1K1");
        assert_eq!(p.new_tag(&SymbolId::new("iec.junction"), PAGE_1), "J1", "junctions keep their own names");

        // A wire from a named potential takes its name.
        let l_plus = place(&mut p, "iec.supply", Some("L+"), (100.0, 80.0));
        let k2 = place(&mut p, "iec.coil", None, (100.0, 40.0));
        assert_eq!(p.device(p.function(k2).unwrap().device).unwrap().tag, "1K1");
        assert_eq!(wire(&mut p, (l_plus, "1"), (k2, "A1")), "L+");
        // An unnamed potential gets the page's next number.
        let k3 = place(&mut p, "iec.coil", None, (140.0, 40.0));
        assert_eq!(wire(&mut p, (k2, "A2"), (k3, "A1")), "101");

        // Two numbered potentials joined by a new wire: neither is renumbered (S0); the wire
        // takes the from side's number and the mismatch is reported.
        let j = place(&mut p, "iec.junction", None, (140.0, 0.0));
        let k4 = place(&mut p, "iec.coil", None, (180.0, 40.0));
        let w = wire(&mut p, (k3, "A2"), (j, "1"));
        assert_eq!(w, "102");
        let j2 = place(&mut p, "iec.junction", None, (180.0, 0.0));
        p.connect(Connection {
            bend: None,
            id: ConnectionId::new(),
            from: ConnectionRef::new(k4, "A1"),
            to: ConnectionRef::new(j2, "1"),
            wire_number: Some("X9".into()),
            spec: Default::default(),
        })
        .unwrap();
        // Even a named destination cannot override the origin's assigned wire number.
        assert_eq!(p.number_for_new_wire(&ConnectionRef::new(j2, "2"), &ConnectionRef::new(l_plus, "1")), "X9");
        assert_eq!(wire(&mut p, (j, "2"), (j2, "2")), "102");
        let numbers: BTreeSet<String> = p.connections.values().filter_map(|c| c.wire_number.clone()).collect();
        assert!(numbers.contains("X9"), "X9 kept its number: {numbers:?}");

        // Reconciling is explicit: renumbering a wire renumbers its whole potential.
        let any = p.connections.values().find(|c| c.wire_number.as_deref() == Some("102")).unwrap().id;
        let cmds = p.set_wire_number_commands(any, Some("150".into()));
        assert_eq!(cmds.len(), 3, "k3-j, j-j2 and j2-k4");
    }

    #[test]
    fn derived_wire_numbers_skip_reserved_potential_names() {
        let mut p = start_circuit().unwrap();
        p.apply(Command::SetNaming(Naming::by_page())).unwrap();
        p.apply(Command::Reserve(vec![crate::Record::new(crate::Identifier::Wire { number: "L+".into() }, "spare")]))
            .unwrap();
        let supply = place(&mut p, "iec.supply", Some("L+"), (100.0, 80.0));
        let coil = place(&mut p, "iec.coil", None, (100.0, 40.0));
        assert_ne!(wire(&mut p, (supply, "1"), (coil, "A1")), "L+");
        let preview = p.preview_renumbering(crate::renumber::Scope::Wires).unwrap();
        p.apply_renumbering(&preview).unwrap();
        assert!(!p.wire_number_in_use("L+"));
    }

    #[test]
    fn renumbering_all_wires_follows_the_pages() {
        let mut p = start_circuit().unwrap();
        p.apply(Command::SetNaming(Naming::by_page())).unwrap();
        let cmds = p.renumber_all_wires();
        p.apply(Command::Batch(cmds)).unwrap();
        let mut numbers: Vec<String> = p.connections.values().filter_map(|c| c.wire_number.clone()).collect();
        numbers.sort();
        assert_eq!(numbers, ["101", "L+", "M"], "S1 to K1 is the only unnamed potential");
        // Per wire, back to W1… in page order.
        p.apply(Command::SetNaming(Naming::default())).unwrap();
        p.apply(Command::Batch(p.renumber_all_wires())).unwrap();
        let mut numbers: Vec<String> = p.connections.values().filter_map(|c| c.wire_number.clone()).collect();
        numbers.sort();
        assert_eq!(numbers, ["W1", "W2", "W3"]);
    }
}
