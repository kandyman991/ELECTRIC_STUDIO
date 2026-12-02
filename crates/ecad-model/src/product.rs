//! The canonical product schema (M9, D7, D37, D39): one neutral, extensible definition for
//! every product, whoever made it and whichever file it came from. A source format maps into
//! it and never shapes it.
//!
//! Everything here extends [`Part`] additively: a product saved before M9 reads as an
//! ordinary commercial product, writes the same bytes, and claims no verification.
//!
//! - **Kind and completeness.** Generic products are maker-independent definitions, always
//!   placeholders; a device using one is an unresolved selection. Custom products are
//!   placeholders until a person marks them complete. Commercial products are complete with
//!   an order number; a missing manufacturer is a warning, never a placeholder.
//! - **Fields, provenance and verification.** Every field has a key ([`Part::field_keys`]);
//!   where its value came from ([`Provenance`]) and whether a person checked it
//!   ([`Verification`]) are kept per key and separately. A verification records the hash of
//!   the value checked, so a changed value is unverified again by construction.
//! - **Nothing fabricated.** A technical value that can't be parsed stays as the source wrote
//!   it ([`Spec::raw`]) and is flagged; a column nothing maps keeps its source name
//!   ([`Spec::unknown`]). Missing data stays missing.

use crate::{ProductId, SymbolId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub use crate::project::{LibraryId, ManufacturerId};

/// What a product is (D39).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProductKind {
    /// A manufacturer's orderable product.
    #[default]
    Commercial,
    /// A maker-independent definition, to design with before a selection; never orderable.
    Generic,
    /// Made in-house or to the company's own design; complete when a person says so.
    Custom,
}

impl ProductKind {
    pub fn is_commercial(&self) -> bool {
        *self == ProductKind::Commercial
    }
    pub fn name(self) -> &'static str {
        match self {
            ProductKind::Commercial => "commercial",
            ProductKind::Generic => "generic",
            ProductKind::Custom => "custom",
        }
    }
    pub fn parse(text: &str) -> Option<ProductKind> {
        match text.trim().to_lowercase().as_str() {
            "commercial" => Some(ProductKind::Commercial),
            "generic" => Some(ProductKind::Generic),
            "custom" => Some(ProductKind::Custom),
            _ => None,
        }
    }
}

/// Where a value came from (section 11.4). Kept apart from [`Verification`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Typed by a person.
    Entered,
    /// Read from a file (a price list, a package).
    Imported,
    /// Assigned automatically (a class default, a match): never authoritative.
    Suggested,
    /// Computed from other values.
    Derived,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub origin: Origin,
    /// Who: as trusted code names the actor (`person engineer`, `import`, `CLI automation`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// From what: a file's name and SHA-256, a library revision, a source row.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
}

impl Provenance {
    pub fn new(origin: Origin, by: &str, source: &str, at: &str) -> Self {
        Provenance { origin, by: by.to_owned(), source: source.to_owned(), at: at.to_owned() }
    }
}

/// A person's check of a value: only a person makes one (11.4). It names the hash of the value
/// it checked: once the value changes it no longer applies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verification {
    pub by: String,
    pub on: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// SHA-256 of the canonical value checked ([`Part::field_hash`]).
    pub value: String,
}

/// Another name a product is found by on import: never its identity (D7).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Alias {
    pub kind: AliasKind,
    pub value: String,
    /// The source it belongs to, for a source's own key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AliasKind {
    /// Another current order number (an EAN, a second catalogue's number).
    OrderNumber,
    /// A number the product had before.
    OldNumber,
    /// A source's own stable key for the product (an article id in a supplier's list).
    SourceKey,
}

/// One line of technical data: value, unit, raw text (section 5.1 item 4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spec {
    /// A canonical key (`rated_current`, see [`SPECS`]) or, for an unknown property, the
    /// source's own title.
    pub name: String,
    /// Kept under its source name, not interpreted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unknown: bool,
    /// As the source wrote it.
    pub raw: String,
    /// The parsed value; `None` when it couldn't be parsed (flagged, never guessed) or for an
    /// unknown property.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<SpecValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SpecValue {
    Quantity { value: f64, unit: String },
    Text { text: String },
}

impl Spec {
    /// Whether it was meant to be parsed and couldn't be.
    pub fn unparsed(&self) -> bool {
        !self.unknown && self.value.is_none() && !self.raw.trim().is_empty()
    }
}

/// A known kind of technical value and the unit it is kept in.
#[derive(Clone, Copy, Debug)]
pub struct SpecDef {
    pub key: &'static str,
    /// The canonical unit; empty for text.
    pub unit: &'static str,
    /// Column titles meaning it (normalised), in English, Italian, German and French.
    pub titles: &'static [&'static str],
}

/// The technical values Electric Studio understands. Anything else is kept as unknown.
pub const SPECS: &[SpecDef] = &[
    SpecDef {
        key: "rated_current",
        unit: "A",
        titles: &["rated current", "current", "ie", "in", "corrente nominale", "bemessungsstrom", "courant nominal"],
    },
    SpecDef {
        key: "rated_voltage",
        unit: "V",
        titles: &["rated voltage", "voltage", "ue", "tensione nominale", "bemessungsspannung", "tension nominale"],
    },
    SpecDef {
        key: "coil_voltage",
        unit: "V",
        titles: &["coil voltage", "control voltage", "tensione bobina", "spulenspannung", "tension bobine"],
    },
    SpecDef { key: "power", unit: "kW", titles: &["power", "rated power", "potenza", "leistung", "puissance"] },
    SpecDef {
        key: "power_loss",
        unit: "W",
        titles: &["power loss", "dissipation", "potenza dissipata", "verlustleistung", "puissance dissipée"],
    },
    SpecDef { key: "weight", unit: "kg", titles: &["weight", "peso", "gewicht", "poids"] },
    SpecDef {
        key: "cross_section",
        unit: "mm²",
        titles: &["cross section", "conductor cross section", "sezione", "querschnitt", "section"],
    },
    SpecDef {
        key: "ip_rating",
        unit: "",
        titles: &["ip", "ip rating", "protection degree", "grado di protezione", "schutzart", "indice de protection"],
    },
    SpecDef { key: "role", unit: "", titles: &["role"] },
    SpecDef { key: "line_voltage", unit: "V", titles: &["line voltage"] },
    SpecDef { key: "phase_voltage", unit: "V", titles: &["phase voltage"] },
    SpecDef { key: "frequency", unit: "Hz", titles: &["frequency"] },
    SpecDef { key: "phases", unit: "1", titles: &["phases"] },
    SpecDef { key: "current_type", unit: "", titles: &["current type"] },
    SpecDef { key: "neutral", unit: "", titles: &["neutral"] },
    SpecDef { key: "protective_earth", unit: "", titles: &["protective earth"] },
    SpecDef { key: "lockable", unit: "", titles: &["lockable"] },
    SpecDef { key: "input_voltage", unit: "V", titles: &["input voltage"] },
    SpecDef { key: "input_current_type", unit: "", titles: &["input current type"] },
    SpecDef { key: "output_voltage", unit: "V", titles: &["output voltage"] },
    SpecDef { key: "output_current_type", unit: "", titles: &["output current type"] },
    SpecDef { key: "output_current", unit: "A", titles: &["output current"] },
    SpecDef { key: "input_protected", unit: "", titles: &["input protected"] },
    SpecDef { key: "output_protected", unit: "", titles: &["output protected"] },
    SpecDef { key: "supply_voltage", unit: "V", titles: &["supply voltage"] },
    SpecDef { key: "supply_current_type", unit: "", titles: &["supply current type"] },
    SpecDef { key: "digital_inputs", unit: "1", titles: &["digital inputs"] },
    SpecDef { key: "digital_outputs", unit: "1", titles: &["digital outputs"] },
    SpecDef { key: "poles", unit: "1", titles: &["poles"] },
    SpecDef { key: "reversing", unit: "", titles: &["reversing"] },
    SpecDef { key: "starting", unit: "", titles: &["starting"] },
    SpecDef { key: "trip_min", unit: "A", titles: &["trip min"] },
    SpecDef { key: "trip_max", unit: "A", titles: &["trip max"] },
    SpecDef { key: "auxiliary_contact", unit: "", titles: &["auxiliary contact"] },
    SpecDef { key: "sensing_method", unit: "", titles: &["sensing method"] },
    SpecDef { key: "output_type", unit: "", titles: &["output type"] },
    SpecDef { key: "contact", unit: "", titles: &["contact"] },
    SpecDef { key: "connector", unit: "", titles: &["connector"] },
    SpecDef { key: "color", unit: "", titles: &["color"] },
    SpecDef { key: "nc_contacts", unit: "1", titles: &["nc contacts"] },
    SpecDef { key: "input_channels", unit: "1", titles: &["input channels"] },
    SpecDef { key: "contactor_outputs", unit: "1", titles: &["contactor outputs"] },
    SpecDef { key: "coil_current_type", unit: "", titles: &["coil current type"] },
    SpecDef { key: "configuration", unit: "", titles: &["configuration"] },
    SpecDef { key: "actuation", unit: "", titles: &["actuation"] },
    SpecDef { key: "motor_power", unit: "kW", titles: &["motor power"] },
    SpecDef { key: "motor_current", unit: "A", titles: &["motor current"] },
];

pub fn spec_def(key: &str) -> Option<&'static SpecDef> {
    SPECS.iter().find(|d| d.key == key)
}

/// Units and their factor to a base unit, by dimension.
const UNITS: &[(&str, &str, f64)] = &[
    ("1", "1", 1.0),
    ("A", "A", 1.0),
    ("mA", "A", 1e-3),
    ("kA", "A", 1e3),
    ("V", "V", 1.0),
    ("mV", "V", 1e-3),
    ("kV", "V", 1e3),
    ("W", "W", 1.0),
    ("kW", "W", 1e3),
    ("MW", "W", 1e6),
    ("mm", "m", 1e-3),
    ("cm", "m", 1e-2),
    ("m", "m", 1.0),
    ("g", "kg", 1e-3),
    ("kg", "kg", 1.0),
    ("mm²", "m²", 1e-6),
    ("mm2", "m²", 1e-6),
    ("Hz", "Hz", 1.0),
    ("kHz", "Hz", 1e3),
    ("°C", "°C", 1.0),
    ("Nm", "Nm", 1.0),
];

/// Strict SI spelling for typed engineering data. Do not silently interpret
/// an unknown prefix (for example, MA as mA) using a case-insensitive match.
pub(crate) fn exact_unit(name: &str) -> Option<(&'static str, &'static str, f64)> {
    UNITS.iter().find(|(u, _, _)| *u == name).copied()
}

fn unit(name: &str) -> Option<(&'static str, &'static str, f64)> {
    let n = name.trim();
    UNITS.iter().find(|(u, _, _)| *u == n).or_else(|| UNITS.iter().find(|(u, _, _)| u.eq_ignore_ascii_case(n))).copied()
}

/// How decimals are written in a source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decimal {
    /// `,` when it is the only separator or the last one; else `.`.
    #[default]
    Auto,
    /// `1.234,5`: `.` groups thousands.
    Comma,
    /// `1,234.5`: `,` groups thousands.
    Point,
}

/// A number as a source writes it; `None` if it isn't one. Never guesses beyond `decimal`.
pub fn parse_number(text: &str, decimal: Decimal) -> Option<f64> {
    let t: String = text.trim().chars().filter(|c| !matches!(c, ' ' | '\u{a0}' | '\'')).collect();
    if t.is_empty() {
        return None;
    }
    let (comma, point) = (t.matches(',').count(), t.matches('.').count());
    let normal = match decimal {
        Decimal::Comma => t.replace('.', "").replace(',', "."),
        Decimal::Point => t.replace(',', ""),
        Decimal::Auto => match (comma, point) {
            (0, _) => t,
            (_, 0) if comma == 1 => t.replace(',', "."),
            (_, 0) => return None,
            _ => {
                let (last_comma, last_point) = (t.rfind(',').unwrap_or(0), t.rfind('.').unwrap_or(0));
                if last_comma > last_point { t.replace('.', "").replace(',', ".") } else { t.replace(',', "") }
            }
        },
    };
    normal.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A source's text for a known value, typed and in the canonical unit; the raw text is kept
/// either way. `None` for text that isn't a value in a compatible unit.
pub fn parse_spec(def: &SpecDef, raw: &str, decimal: Decimal) -> Option<SpecValue> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if def.unit.is_empty() {
        return Some(SpecValue::Text { text: raw.to_owned() });
    }
    // The number, then its unit (`9 A`, `9A`, `24 V DC`, `0,5 mm²`).
    let split = raw
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '-' | '+' | '\'')))
        .unwrap_or(raw.len());
    let (number, rest) = raw.split_at(split);
    let value = parse_number(number, decimal)?;
    let rest = rest.trim();
    let unit_text = rest.split_whitespace().next().unwrap_or("");
    let (_, target_base, target_factor) = unit(def.unit)?;
    let factor = if unit_text.is_empty() {
        target_factor
    } else {
        let (_, base, factor) = unit(unit_text)?;
        if base != target_base {
            return None;
        }
        factor
    };
    let converted = value * factor / target_factor;
    // Rounded to what the source can mean (no float noise from the conversion).
    let rounded = (converted * 1e9).round() / 1e9;
    Some(SpecValue::Quantity { value: rounded, unit: def.unit.to_owned() })
}

/// What part of a product does (section 5.1 item 5): mapped to the symbol roles drawings use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FunctionKind {
    Coil,
    NormallyOpen,
    NormallyClosed,
    Changeover,
    MainPole,
    Protection,
    PlcInput,
    PlcOutput,
    Supply,
    Other,
}

impl FunctionKind {
    pub fn parse(text: &str) -> Option<FunctionKind> {
        Some(match text.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
            "coil" => FunctionKind::Coil,
            "no" | "normally_open" => FunctionKind::NormallyOpen,
            "nc" | "normally_closed" => FunctionKind::NormallyClosed,
            "co" | "changeover" => FunctionKind::Changeover,
            "main" | "main_pole" | "pole" => FunctionKind::MainPole,
            "protection" => FunctionKind::Protection,
            "di" | "plc_input" => FunctionKind::PlcInput,
            "do" | "plc_output" => FunctionKind::PlcOutput,
            "supply" => FunctionKind::Supply,
            "other" => FunctionKind::Other,
            _ => return None,
        })
    }
}

/// One function and its physical terminals: the terminal pattern (`A1`, `A2`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductFunction {
    pub kind: FunctionKind,
    pub terminals: Vec<String>,
    /// The symbol that draws it (the symbol mapping).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<SymbolId>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// The functions, terminal pattern and symbol mapping a product class usually has: class
/// defaults (section 5.1). Whatever uses them marks them [`Origin::Suggested`] and unverified;
/// they are never authoritative manufacturer data.
pub fn class_defaults(class: &str) -> Option<Vec<ProductFunction>> {
    let c = class.trim().to_lowercase();
    let f = |kind, terminals: &[&str], symbol: &str| ProductFunction {
        kind,
        terminals: terminals.iter().map(|t| (*t).to_owned()).collect(),
        symbol: Some(SymbolId::new(symbol)),
        description: String::new(),
    };
    let any = |words: &[&str]| words.iter().any(|w| c.contains(w));
    if any(&["contactor", "contattore", "schütz", "contacteur", "ec000066"]) {
        return Some(vec![
            f(FunctionKind::Coil, &["A1", "A2"], "iec.coil_contactor"),
            f(FunctionKind::MainPole, &["1", "2", "3", "4", "5", "6"], "iec.contact_main_3"),
        ]);
    }
    if any(&["relay", "relè", "relais", "ec001437"]) {
        return Some(vec![
            f(FunctionKind::Coil, &["A1", "A2"], "iec.coil_relay"),
            f(FunctionKind::Changeover, &["11", "12", "14"], "iec.contact_co"),
        ]);
    }
    if any(&["pushbutton", "pulsante", "drucktaster", "bouton"]) {
        return Some(vec![f(FunctionKind::NormallyOpen, &["13", "14"], "iec.pushbutton_no")]);
    }
    if any(&["pilot lamp", "pilot light", "indicator light", "spia", "leuchtmelder", "voyant"]) {
        return Some(vec![f(FunctionKind::Other, &["X1", "X2"], "iec.lamp")]);
    }
    None
}

/// How a product is mounted (section 5.1 item 6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mounting {
    DinRail35,
    Screw,
    DoorCutout,
    Other(String),
}

impl Mounting {
    pub fn parse(text: &str) -> Option<Mounting> {
        let t = text.trim().to_lowercase();
        if t.is_empty() {
            return None;
        }
        Some(match t.as_str() {
            "din" | "din rail" | "din rail 35" | "din rail 35 mm" | "ts35" | "guida din" | "hutschiene" => {
                Mounting::DinRail35
            }
            "screw" | "screws" | "a vite" | "schraube" => Mounting::Screw,
            "door" | "door cutout" | "door cut-out" | "cut-out" => Mounting::DoorCutout,
            _ => Mounting::Other(text.trim().to_owned()),
        })
    }
}

/// Minimum free space around a product, mm, for heat, arcing and wiring.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clearances {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<f64>,
}

/// The door cut-out a door-mounted product needs (M15), centred on its front view, and its
/// mounting holes relative to that centre, mm. Entered or imported product data, verified like
/// any other field; never derived from a front size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cutout {
    pub shape: CutoutShape,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Hole>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CutoutShape {
    Rectangle { width: f64, height: f64 },
    Round { diameter: f64 },
}

/// A mounting hole: its centre from the cut-out's centre, and its diameter, mm.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hole {
    pub x: f64,
    pub y: f64,
    pub diameter: f64,
}

impl Cutout {
    /// Read `round 22.5`, `rect 45x45` or `rect 92x92 holes 40,40,4 -40,-40,4`: a shape, then
    /// optional holes as `x,y,diameter`.
    pub fn parse(text: &str) -> std::result::Result<Cutout, String> {
        let mut words = text.split_whitespace();
        let num = |s: &str| -> std::result::Result<f64, String> {
            let v: f64 = s.trim().replace(',', ".").parse().map_err(|_| format!("`{s}` isn't a number of mm"))?;
            if v > 0.0 && v.is_finite() { Ok(v) } else { Err(format!("`{s}`: above 0 mm")) }
        };
        let shape = match (words.next(), words.next()) {
            (Some("round"), Some(d)) => CutoutShape::Round { diameter: num(d)? },
            (Some("rect" | "rectangle"), Some(size)) => {
                let (w, h) = size.split_once(['x', 'X']).ok_or_else(|| format!("`{size}`: write 45x45"))?;
                CutoutShape::Rectangle { width: num(w)?, height: num(h)? }
            }
            _ => return Err("write `round 22.5` or `rect 45x45`, then optional `holes x,y,d …`".into()),
        };
        let mut holes = Vec::new();
        match words.next() {
            None => {}
            Some("holes") => {
                for h in words {
                    let parts: Vec<&str> = h.split(',').collect();
                    let [x, y, d] = parts[..] else { return Err(format!("`{h}`: a hole is x,y,diameter")) };
                    let coord = |s: &str| -> std::result::Result<f64, String> {
                        let v: f64 = s.parse().map_err(|_| format!("`{s}` isn't a number of mm"))?;
                        if v.is_finite() && v.abs() < 10_000.0 { Ok(v) } else { Err(format!("`{s}`: out of range")) }
                    };
                    holes.push(Hole { x: coord(x)?, y: coord(y)?, diameter: num(d)? });
                }
            }
            Some(w) => return Err(format!("`{w}`: expected `holes`")),
        }
        Ok(Cutout { shape, holes })
    }

    /// The cut-out's outline size, width and height, mm.
    pub fn size(&self) -> (f64, f64) {
        match self.shape {
            CutoutShape::Rectangle { width, height } => (width, height),
            CutoutShape::Round { diameter } => (diameter, diameter),
        }
    }

    /// The extent of the cut-out and its holes around the centre: (min, max) offsets, mm.
    pub fn extent(&self) -> ((f64, f64), (f64, f64)) {
        let (w, h) = self.size();
        let (mut lo, mut hi) = ((-w / 2.0, -h / 2.0), (w / 2.0, h / 2.0));
        for hole in &self.holes {
            let r = hole.diameter / 2.0;
            lo = (lo.0.min(hole.x - r), lo.1.min(hole.y - r));
            hi = (hi.0.max(hole.x + r), hi.1.max(hole.y + r));
        }
        (lo, hi)
    }

    pub fn describe(&self) -> String {
        let shape = match self.shape {
            CutoutShape::Rectangle { width, height } => format!("rect {width}x{height}"),
            CutoutShape::Round { diameter } => format!("round {diameter}"),
        };
        if self.holes.is_empty() {
            return shape;
        }
        let holes: Vec<String> = self.holes.iter().map(|h| format!("{},{},{}", h.x, h.y, h.diameter)).collect();
        format!("{shape} holes {}", holes.join(" "))
    }
}

/// A file a product depends on (a data sheet, a footprint outline), by content: its bytes are
/// an immutable object named by their SHA-256 (section 4.4).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Asset {
    /// What it is: `datasheet`, `footprint`, `front`, `cutout`, `symbol`, `image`.
    pub role: String,
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

/// A link to another product by id (section 5.1 item 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Relation {
    pub kind: RelationKind,
    pub product: ProductId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RelationKind {
    /// Can be added to it (an auxiliary block, a marker).
    Accessory,
    /// Fits with it.
    Compatible,
    /// Can replace it.
    Replaces,
    /// Another variant of its family (another coil voltage, size).
    VariantOf,
}

impl RelationKind {
    pub fn parse(text: &str) -> Option<RelationKind> {
        Some(match text.trim().to_lowercase().replace(['-', ' '], "_").as_str() {
            "accessory" => RelationKind::Accessory,
            "compatible" => RelationKind::Compatible,
            "replaces" => RelationKind::Replaces,
            "variant" | "variant_of" => RelationKind::VariantOf,
            _ => return None,
        })
    }
}

/// Where a project's copy of a product came from: the library, and the exact immutable revision
/// it was taken or last refreshed at (the base of the next refresh, read from `objects/`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub library: LibraryId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub library_name: String,
    /// SHA-256 of the revision object.
    pub revision: String,
}

/// A library a project uses: its id, name and folder (as given: relative to the project folder
/// or absolute). Listed in order of preference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryRef {
    pub id: LibraryId,
    pub name: String,
    pub path: String,
}

/// Whether a product can be ordered as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completeness {
    Complete,
    /// Why not.
    Placeholder(String),
}

/// Keys never compared by a merge: identity and bookkeeping.
const META: [&str; 5] = ["id", "provenance", "verified", "pin", "completed"];

/// Whether text is a lowercase hex SHA-256: an object's name.
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Hex SHA-256 of bytes: an object's name.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Hex SHA-256 of a value's canonical JSON.
pub fn value_hash(value: &Value) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl crate::Part {
    pub fn is_placeholder(&self) -> bool {
        self.completeness() != Completeness::Complete
    }

    pub fn completeness(&self) -> Completeness {
        match self.kind {
            ProductKind::Generic => {
                Completeness::Placeholder("a generic product: select a commercial or custom one".into())
            }
            ProductKind::Custom if self.completed.as_ref().is_none_or(|c| c.value != self.definition_hash()) => {
                Completeness::Placeholder("a custom product not marked complete as it stands".into())
            }
            ProductKind::Custom if self.code.trim().is_empty() && self.number.trim().is_empty() => {
                Completeness::Placeholder("a custom product without an article code".into())
            }
            ProductKind::Commercial if self.number.trim().is_empty() => {
                Completeness::Placeholder("a commercial product without an order number".into())
            }
            _ => Completeness::Complete,
        }
    }

    /// Warnings that don't make it a placeholder.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.kind.is_commercial() && self.manufacturer.trim().is_empty() && self.manufacturer_id.is_none() {
            out.push("no manufacturer".to_owned());
        }
        for s in self.specs.iter().filter(|s| s.unparsed()) {
            out.push(format!("`{}` could not be read: `{}` kept as written", s.name, s.raw));
        }
        out
    }

    /// The terminal pattern: every function's terminals, then the contact blocks' points, in
    /// order, each once.
    pub fn terminal_pattern(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let blocks = self.contacts.iter().flat_map(|b| crate::parts::block_points(b));
        for t in self.functions.iter().flat_map(|f| f.terminals.iter().cloned()).chain(blocks) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// Whether its class marks it a safety component (an emergency stop, a safety relay).
    pub fn is_safety_component(&self) -> bool {
        self.safety
    }

    /// The product's fields by key, as JSON: every serialised field except identity and
    /// bookkeeping, with each technical value as `spec/<name>`. What merges compare.
    pub fn fields(&self) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        let Ok(Value::Object(map)) = serde_json::to_value(self) else { return out };
        for (k, v) in map {
            if META.contains(&k.as_str()) {
                continue;
            }
            if k == "specs" {
                for s in v.as_array().into_iter().flatten() {
                    if let Some(name) = s.get("name").and_then(Value::as_str) {
                        out.insert(format!("spec/{name}"), s.clone());
                    }
                }
                continue;
            }
            out.insert(k, v);
        }
        out
    }

    /// A product from fields ([`Part::fields`]) and this one's identity and bookkeeping.
    pub fn with_fields(&self, fields: &BTreeMap<String, Value>) -> std::result::Result<crate::Part, String> {
        let Ok(Value::Object(base)) = serde_json::to_value(self) else { return Err("unserialisable product".into()) };
        let mut map = serde_json::Map::new();
        for k in META {
            if let Some(v) = base.get(k) {
                map.insert(k.to_owned(), v.clone());
            }
        }
        let mut specs = Vec::new();
        for (k, v) in fields {
            if k.starts_with("spec/") {
                specs.push(v.clone());
            } else {
                map.insert(k.clone(), v.clone());
            }
        }
        if !specs.is_empty() {
            map.insert("specs".into(), Value::Array(specs));
        }
        serde_json::from_value(Value::Object(map)).map_err(|e| format!("not a product: {e}"))
    }

    /// Every field key it has values for.
    pub fn field_keys(&self) -> Vec<String> {
        self.fields().into_keys().collect()
    }

    /// The hash of every field's value: what a custom product's completion is bound to, so a
    /// later change makes it a placeholder again.
    pub fn definition_hash(&self) -> String {
        value_hash(&serde_json::to_value(self.fields()).unwrap_or(Value::Null))
    }

    /// The hash of a field's current value, as a verification records it.
    pub fn field_hash(&self, key: &str) -> String {
        value_hash(self.fields().get(key).unwrap_or(&Value::Null))
    }

    /// Whether a person verified the field's current value.
    pub fn is_verified(&self, key: &str) -> bool {
        self.verified.get(key).is_some_and(|v| v.value == self.field_hash(key))
    }

    /// Fields with a provenance (data from a library, an import or an entry since M9) that no
    /// person verified as they stand, with their origin.
    pub fn unverified(&self) -> Vec<(String, Origin)> {
        let fields = self.fields();
        self.provenance
            .iter()
            .filter(|(k, _)| fields.contains_key(*k))
            .filter(|(k, _)| !self.is_verified(k))
            .map(|(k, p)| (k.clone(), p.origin))
            .collect()
    }

    /// Drop verifications that no longer match their value, and provenance of fields that are
    /// gone: what an edit leaves.
    pub fn tidy(&mut self) {
        let fields = self.fields();
        let hash = |k: &str| value_hash(fields.get(k).unwrap_or(&Value::Null));
        self.verified.retain(|k, v| fields.contains_key(k) && v.value == hash(k));
        self.provenance.retain(|k, _| fields.contains_key(k));
    }

    /// Give every field without a provenance this one.
    pub fn stamp(&mut self, provenance: &Provenance) {
        for k in self.field_keys() {
            self.provenance.entry(k).or_insert_with(|| provenance.clone());
        }
    }

    /// The spec named `name`.
    pub fn spec(&self, name: &str) -> Option<&Spec> {
        self.specs.iter().find(|s| s.name == name)
    }
}

/// One field both sides changed differently: a person decides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conflict {
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ours: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theirs: Option<Value>,
}

/// Which side a person chose for a conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    Ours,
    Theirs,
}

/// A three-way comparison's outcome.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Merge {
    /// Fields taken from theirs.
    pub taken: Vec<String>,
    /// Fields only ours changed, kept.
    pub kept: Vec<String>,
    /// Fields ours didn't have and theirs adds, without a base to compare (fail closed means
    /// they are listed, never that they override).
    pub added: Vec<String>,
    pub conflicts: Vec<Conflict>,
    /// The merged fields, with conflicts left at ours until resolved.
    #[serde(skip)]
    pub fields: BTreeMap<String, Value>,
}

impl Merge {
    pub fn changes(&self) -> bool {
        !self.taken.is_empty() || !self.added.is_empty() || !self.conflicts.is_empty()
    }
}

/// Three-way field comparison (section 4.4, 5.1):
/// - `base`: what the other side said last time (`None`: unknown, fail closed);
/// - `ours`: the copy being updated (a library product, a project's copy);
/// - `theirs`: what the other side says now. With `partial`, a field theirs doesn't have says
///   nothing (an import's missing value never erases); otherwise it is absent.
///
/// A field only theirs changed is taken; one only ours changed is kept; one both changed
/// differently is a conflict, as is any difference without a base, except a field ours lacks.
pub fn merge3(
    base: Option<&BTreeMap<String, Value>>,
    ours: &BTreeMap<String, Value>,
    theirs: &BTreeMap<String, Value>,
    partial: bool,
) -> Merge {
    let mut m = Merge { fields: ours.clone(), ..Merge::default() };
    let mut keys: Vec<&String> =
        ours.keys().chain(theirs.keys()).chain(base.into_iter().flat_map(|b| b.keys())).collect();
    keys.sort();
    keys.dedup();
    for key in keys {
        let o = ours.get(key);
        let t = match theirs.get(key) {
            Some(v) => Some(v),
            None if partial => continue,
            None => None,
        };
        if o == t {
            continue;
        }
        let Some(base) = base else {
            if o.is_none() {
                if let Some(t) = t {
                    m.fields.insert(key.clone(), t.clone());
                    m.added.push(key.clone());
                }
            } else {
                m.conflicts.push(Conflict { field: key.clone(), base: None, ours: o.cloned(), theirs: t.cloned() });
            }
            continue;
        };
        let b = base.get(key);
        if b == t {
            if b != o {
                m.kept.push(key.clone());
            }
        } else if b == o {
            match t {
                Some(t) => m.fields.insert(key.clone(), t.clone()),
                None => m.fields.remove(key),
            };
            m.taken.push(key.clone());
        } else {
            m.conflicts.push(Conflict { field: key.clone(), base: b.cloned(), ours: o.cloned(), theirs: t.cloned() });
        }
    }
    m
}

/// Apply a person's choices to a merge: every conflict must be decided.
pub fn resolve(
    merge: &Merge,
    choices: &BTreeMap<String, Choice>,
) -> std::result::Result<BTreeMap<String, Value>, String> {
    let mut fields = merge.fields.clone();
    let mut open = Vec::new();
    for c in &merge.conflicts {
        match choices.get(&c.field) {
            Some(Choice::Ours) => {}
            Some(Choice::Theirs) => match &c.theirs {
                Some(v) => {
                    fields.insert(c.field.clone(), v.clone());
                }
                None => {
                    fields.remove(&c.field);
                }
            },
            None => open.push(c.field.clone()),
        }
    }
    if open.is_empty() { Ok(fields) } else { Err(format!("unresolved conflicts: {}", open.join(", "))) }
}

/// An order number as compared for likely duplicates: case, spaces, dashes, dots, slashes and
/// underscores ignored (`EX-CT 9` and `ex-ct-9`).
pub fn normalise_number(number: &str) -> String {
    number
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '.' | '/' | '_' | '\u{a0}'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A manufacturer name as matched against names and aliases: case and surrounding spaces
/// ignored, inner spaces collapsed. Never fuzzier: `ABB` and `ABB S.p.A.` match only through
/// an alias a person recorded.
pub fn normalise_maker(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// A manufacturer (D7): id, name and the other names it is found by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manufacturer {
    pub id: ManufacturerId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}

impl Manufacturer {
    pub fn answers_to(&self, name: &str) -> bool {
        let n = normalise_maker(name);
        !n.is_empty() && (normalise_maker(&self.name) == n || self.aliases.iter().any(|a| normalise_maker(a) == n))
    }
}

/// Base64 (standard alphabet, padded): object bytes inside JSON change sets.
pub mod base64 {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let bytes = text.as_bytes();
        if !bytes.len().is_multiple_of(4) {
            return None;
        }
        let value = |c: u8| ALPHABET.iter().position(|a| *a == c).map(|p| p as u32);
        let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
        for (i, chunk) in bytes.chunks(4).enumerate() {
            let last = i + 1 == bytes.len() / 4;
            let pad = chunk.iter().rev().take_while(|c| **c == b'=').count();
            if pad > 2 || (pad > 0 && !last) {
                return None;
            }
            let mut n = 0u32;
            for (j, c) in chunk.iter().enumerate() {
                let v = if j >= 4 - pad { 0 } else { value(*c)? };
                n = (n << 6) | v;
            }
            let decoded = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
            out.extend_from_slice(&decoded[..3 - pad]);
        }
        Some(out)
    }
}

/// An immutable object's bytes, shared between copies of a project (cheap to clone). In a
/// change set it travels as base64.
#[derive(Clone, PartialEq, Eq)]
pub struct Object(std::sync::Arc<Vec<u8>>);

impl Object {
    pub fn new(bytes: Vec<u8>) -> Self {
        Object(std::sync::Arc::new(bytes))
    }
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
    /// Its name: the SHA-256 of its bytes.
    pub fn name(&self) -> String {
        sha256_hex(&self.0)
    }
}

impl std::fmt::Debug for Object {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Object({} bytes)", self.0.len())
    }
}

impl Serialize for Object {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&base64::encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Object {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        base64::decode(&text).map(Object::new).ok_or_else(|| serde::de::Error::custom("not base64"))
    }
}

/// A product revision as stored: the immutable object a library's revision and a project's
/// pin name (canonical JSON of the product, its id included).
pub fn revision_bytes(part: &crate::Part) -> std::result::Result<Vec<u8>, String> {
    let mut p = part.clone();
    p.pin = None;
    let value = serde_json::to_value(&p).map_err(|e| e.to_string())?;
    let mut bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// A revision object read back (checked against its name by whoever loaded it).
pub fn revision_from(bytes: &[u8]) -> std::result::Result<crate::Part, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("not a product revision: {e}"))
}

/// What a device was designed and selected with (M9, D39): the design definition (the generic
/// product it was designed with) and the product selected, with the compatibility findings a
/// person accepted for a draft. Kept so compatibility is re-evaluated after every edit,
/// refresh and reopen; an accepted finding never makes a selection releasable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub product: ProductId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<ProductId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepted: Vec<String>,
}

/// Which data a release needs a person to have verified, besides everything a safety-related
/// device's products carry, which is always required and can't be disabled (11.4, F08).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VerificationPolicy {
    pub imported: bool,
    pub suggested: bool,
    /// Typed by a person, or of unknown origin (no provenance: never taken as verified).
    pub entered: bool,
}

impl Default for VerificationPolicy {
    fn default() -> Self {
        VerificationPolicy { imported: true, suggested: true, entered: false }
    }
}

impl VerificationPolicy {
    pub fn is_default(&self) -> bool {
        *self == VerificationPolicy::default()
    }
    pub(crate) fn requires(&self, origin: Option<Origin>) -> bool {
        match origin {
            Some(Origin::Imported) => self.imported,
            Some(Origin::Suggested) => self.suggested,
            Some(Origin::Derived) => true,
            Some(Origin::Entered) | None => self.entered,
        }
    }
}

/// A device or a location whose product is a placeholder: an unresolved selection (D39).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unresolved {
    /// The device; [`crate::DeviceId::NONE`] for a product in a location or on a layout.
    pub device: crate::DeviceId,
    pub designation: String,
    pub product: crate::ProductId,
    pub why: String,
}

impl crate::Project {
    /// The canonical object closure the products reference (F08): each pinned revision, its
    /// assets (even those the current copy no longer names), and the current copy's assets,
    /// with what needs each. Retained objects nothing references are not in it.
    pub fn object_closure(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for p in self.parts.values() {
            if let Some(pin) = &p.pin {
                out.entry(pin.revision.clone()).or_insert_with(|| format!("{}: pinned revision", p.label()));
                if let Some(o) = self.objects.get(&pin.revision)
                    && let Ok(rev) = revision_from(o.bytes())
                    && rev.id == p.id
                {
                    for a in &rev.assets {
                        out.entry(a.sha256.clone()).or_insert_with(|| {
                            format!("{}: {} `{}` of its pinned revision", p.label(), a.role, a.name)
                        });
                    }
                }
            }
            for a in &p.assets {
                out.entry(a.sha256.clone()).or_insert_with(|| format!("{}: {} `{}`", p.label(), a.role, a.name));
            }
        }
        // Native CAD images (C0) live in the same object store.
        for name in self.cad.image_objects(&self.annotations) {
            out.entry(name).or_insert_with(|| "CAD: image".to_owned());
        }
        out
    }

    /// Every object a product references ([`Project::object_closure`]).
    pub fn referenced_objects(&self) -> std::collections::BTreeSet<String> {
        self.object_closure().into_keys().collect()
    }

    /// Referenced objects missing or not what they claim (a pinned revision of another
    /// product), with what needs each.
    pub fn missing_objects(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (name, what) in self.object_closure() {
            let (product, what) =
                what.split_once(": ").map(|(a, b)| (a.to_owned(), b.to_owned())).unwrap_or((what, String::new()));
            match self.objects.get(&name) {
                None => out.push((product, format!("{what} ({})", short(&name)))),
                Some(o) if o.name() != name => out.push((product, format!("{what} ({}): damaged", short(&name)))),
                Some(_) => {}
            }
        }
        // A correctly hashed object may still not be a valid PNG of the declared size.
        // Missing and damaged objects have already been reported above.
        let mut bad_images = BTreeSet::new();
        for shape in self
            .annotations
            .values()
            .map(|a| &a.shape)
            .chain(self.cad.blocks.values().flat_map(|b| b.items.iter().map(|i| &i.shape)))
        {
            if let crate::cad::Shape::Image { object, pixels, .. } = shape
                && let Some(bytes) = self.objects.get(object)
                && crate::cad::png_size(bytes.bytes()) != Some(*pixels)
                && bad_images.insert(object)
            {
                out.push(("CAD".into(), format!("image ({}) has invalid PNG metadata or size", short(object))));
            }
        }
        for p in self.parts.values() {
            if let Some(pin) = &p.pin
                && let Some(o) = self.objects.get(&pin.revision)
                && !revision_from(o.bytes()).is_ok_and(|r| r.id == p.id)
            {
                out.push((p.label(), format!("pinned revision ({}) is not a revision of it", short(&pin.revision))));
            }
        }
        out
    }

    /// The pinned revision of a project's copy, read from its object and checked to be a
    /// revision of the same product (the base of a refresh).
    pub fn pinned_revision(&self, product: crate::ProductId) -> std::result::Result<crate::Part, String> {
        let part = self.parts.get(&product).ok_or("no such product")?;
        let pin = part.pin.as_ref().ok_or_else(|| format!("{} was not taken from a library", part.label()))?;
        let object = self
            .objects
            .get(&pin.revision)
            .ok_or_else(|| format!("{}: its pinned revision {} is missing", part.label(), short(&pin.revision)))?;
        let rev = revision_from(object.bytes())?;
        if rev.id != product || object.name() != pin.revision {
            return Err(format!("{}: its pinned revision {} is damaged", part.label(), short(&pin.revision)));
        }
        Ok(rev)
    }

    /// Every product in use: on a device, as a device's design definition, in a location, on
    /// a layout.
    pub fn used_products(&self) -> std::collections::BTreeSet<crate::ProductId> {
        let mut out: std::collections::BTreeSet<crate::ProductId> = std::collections::BTreeSet::new();
        for d in self.devices.values() {
            out.extend(d.parts.iter().map(|r| r.product));
            if let Some(s) = &d.selection {
                out.extend(s.definition);
            }
        }
        for l in self.structure.locations.values() {
            out.extend(l.products.iter().map(|r| r.product));
        }
        out.extend(self.panel_items.values().filter_map(|i| i.product));
        out.extend(self.panel_items.values().filter_map(|i| match i.kind {
            crate::panel::PanelItemKind::Product { product } => Some(product),
            _ => None,
        }));
        out
    }

    /// Devices, locations and layout items whose product is a generic or otherwise incomplete
    /// one (D39).
    pub fn unresolved_selections(&self) -> Vec<Unresolved> {
        let mut out = Vec::new();
        let placeholder = |id: &crate::ProductId| match self.parts.get(id).map(crate::Part::completeness) {
            Some(Completeness::Placeholder(why)) => Some(why),
            _ => None,
        };
        for d in self.devices.values() {
            for r in &d.parts {
                if let Some(why) = placeholder(&r.product) {
                    out.push(Unresolved {
                        device: d.id,
                        designation: self.full_designation(d.id),
                        product: r.product,
                        why,
                    });
                }
            }
        }
        for (id, l) in &self.structure.locations {
            for r in &l.products {
                if let Some(why) = placeholder(&r.product) {
                    out.push(Unresolved {
                        device: crate::DeviceId::NONE,
                        designation: self.location_designation(*id),
                        product: r.product,
                        why,
                    });
                }
            }
        }
        for item in self.panel_items.values() {
            let product = match item.kind {
                crate::panel::PanelItemKind::Product { product } => Some(product),
                _ => item.product,
            };
            if let Some(product) = product
                && let Some(why) = placeholder(&product)
            {
                let page = self.page(item.page).map(|p| p.name.clone()).unwrap_or_default();
                out.push(Unresolved {
                    device: crate::DeviceId::NONE,
                    designation: format!(
                        "layout {page} {}",
                        self.parts.get(&product).map_or_else(|| item.part.clone(), crate::Part::label)
                    ),
                    product,
                    why,
                });
            }
        }
        out.sort_by(|a, b| a.designation.cmp(&b.designation));
        out
    }

    /// Terminals waiting for reconciliation: flagged by a replacement, or wired or drawn and
    /// not on the device's known terminal pattern (after a product edit, a refresh, a removal),
    /// by device designation.
    pub fn unreconciled_terminals(&self) -> Vec<(String, crate::TerminalId, String)> {
        // The terminals' use (connectivity) only when some device has a terminal off its
        // known pattern.
        let candidates: Vec<crate::DeviceId> = self
            .devices
            .keys()
            .filter(|d| {
                self.device_pattern(**d).is_some_and(|pattern| {
                    self.terminals.values().any(|t| t.device == **d && !pattern.contains(&t.designation))
                })
            })
            .copied()
            .collect();
        let used = if candidates.is_empty() { TerminalUse::default() } else { self.terminal_use() };
        let unmatched: std::collections::BTreeSet<crate::TerminalId> =
            candidates.iter().flat_map(|d| self.unmatched_with(*d, &used)).collect();
        let mut out: Vec<_> = self
            .terminals
            .values()
            .filter(|t| t.unreconciled || unmatched.contains(&t.id))
            .map(|t| (self.full_designation(t.device), t.id, t.designation.clone()))
            .collect();
        out.sort();
        out
    }

    /// The device's known terminal pattern: when one of its products declares functions, every
    /// product's functions and contact blocks; `None` when no product declares any (a product
    /// saved before M9, a strip terminal, a PLC card), which isn't checked.
    pub fn device_pattern(&self, device: crate::DeviceId) -> Option<Vec<String>> {
        let d = self.devices.get(&device)?;
        let products: Vec<&crate::Part> = d.parts.iter().filter_map(|r| self.parts.get(&r.product)).collect();
        if !products.iter().any(|p| !p.functions.is_empty()) {
            return None;
        }
        let mut out: Vec<String> = Vec::new();
        for t in products.iter().flat_map(|p| p.terminal_pattern()) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        Some(out)
    }

    /// Wires at each terminal (drawn or not) and the terminals some drawing shows.
    pub fn terminal_use(&self) -> TerminalUse {
        let c = self.connectivity();
        let mut wires: BTreeMap<crate::TerminalId, usize> = BTreeMap::new();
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
        let drawn = c.terminals.iter().filter(|(_, t)| !t.drawings.is_empty()).map(|(id, _)| *id).collect();
        (wires, drawn)
    }

    /// The device's wired or drawn terminals that aren't on its known terminal pattern.
    pub fn unmatched_terminals(&self, device: crate::DeviceId) -> Vec<crate::TerminalId> {
        let Some(pattern) = self.device_pattern(device) else { return Vec::new() };
        if !self.terminals.values().any(|t| t.device == device && !pattern.contains(&t.designation)) {
            return Vec::new();
        }
        self.unmatched_with(device, &self.terminal_use())
    }

    /// [`Project::unmatched_terminals`] with the terminals' use computed once.
    pub fn unmatched_with(&self, device: crate::DeviceId, used: &TerminalUse) -> Vec<crate::TerminalId> {
        let Some(pattern) = self.device_pattern(device) else { return Vec::new() };
        let (wires, drawn) = used;
        self.terminals
            .values()
            .filter(|t| t.device == device && !pattern.contains(&t.designation))
            .filter(|t| wires.contains_key(&t.id) || drawn.contains(&t.id))
            .map(|t| t.id)
            .collect()
    }

    /// Product data a release needs verified that no person verified as it stands (11.4,
    /// F08), for every product in use: everything a safety-related device's products carry,
    /// whatever its provenance (no provenance is never verification), and otherwise what the
    /// project's policy requires by origin.
    pub fn unverified_required(&self) -> Vec<(String, String, Origin)> {
        let mut out = Vec::new();
        let used = self.used_products();
        if used.is_empty() {
            return out;
        }
        let safety = self.safety_devices();
        let on_safety_products: std::collections::BTreeSet<crate::ProductId> = self
            .devices
            .values()
            .filter(|d| safety.contains(&d.id))
            .flat_map(|d| d.parts.iter().map(|r| r.product).chain(d.selection.as_ref().and_then(|s| s.definition)))
            .collect();
        for p in self.parts.values().filter(|p| used.contains(&p.id)) {
            let on_safety = on_safety_products.contains(&p.id);
            for field in p.field_keys() {
                if p.is_verified(&field) {
                    continue;
                }
                let origin = p.provenance.get(&field).map(|v| v.origin);
                if on_safety || self.verification.requires(origin) {
                    out.push((p.label(), field, origin.unwrap_or(Origin::Entered)));
                }
            }
        }
        out
    }
}

/// Wires at each terminal and the terminals some drawing shows ([`Project::terminal_use`]).
pub type TerminalUse = (BTreeMap<crate::TerminalId, usize>, std::collections::BTreeSet<crate::TerminalId>);

/// The first twelve characters of a hash, for messages.
pub fn short(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::Part;
    use serde_json::json;

    #[test]
    fn values_parse_with_units_and_keep_the_raw_text() {
        let current = spec_def("rated_current").unwrap();
        assert_eq!(
            parse_spec(current, "9 A", Decimal::Auto),
            Some(SpecValue::Quantity { value: 9.0, unit: "A".into() })
        );
        assert_eq!(
            parse_spec(current, "500mA", Decimal::Auto),
            Some(SpecValue::Quantity { value: 0.5, unit: "A".into() })
        );
        assert_eq!(parse_spec(current, "9", Decimal::Auto), Some(SpecValue::Quantity { value: 9.0, unit: "A".into() }));
        assert_eq!(parse_spec(current, "9 V", Decimal::Auto), None, "a voltage is never a current");
        assert_eq!(parse_spec(current, "about nine", Decimal::Auto), None);
        let power = spec_def("power").unwrap();
        assert_eq!(
            parse_spec(power, "4000 W", Decimal::Auto),
            Some(SpecValue::Quantity { value: 4.0, unit: "kW".into() })
        );
        assert_eq!(parse_number("1.234,5", Decimal::Comma), Some(1234.5));
        assert_eq!(parse_number("1,234.5", Decimal::Auto), Some(1234.5));
        assert_eq!(parse_number("0,75", Decimal::Auto), Some(0.75));
        assert_eq!(parse_number("1,2,3", Decimal::Auto), None);
        let ip = spec_def("ip_rating").unwrap();
        assert_eq!(parse_spec(ip, "IP20", Decimal::Auto), Some(SpecValue::Text { text: "IP20".into() }));
    }

    #[test]
    fn kinds_decide_completeness() {
        let generic = Part { kind: ProductKind::Generic, ..Part::new("") };
        assert!(generic.is_placeholder());
        let mut custom = Part { kind: ProductKind::Custom, code: "INT-7".into(), ..Part::new("") };
        assert!(custom.is_placeholder());
        let value = custom.definition_hash();
        custom.completed = Some(Verification { by: "a".into(), on: "today".into(), note: String::new(), value });
        assert!(!custom.is_placeholder());
        // A later change makes it a placeholder again (F07).
        custom.description = "changed".into();
        assert!(custom.is_placeholder());
        let commercial = Part::new("EX-1");
        assert!(!commercial.is_placeholder());
        assert_eq!(commercial.warnings(), ["no manufacturer"]);
    }

    #[test]
    fn verification_follows_the_value() {
        let mut p = Part { description: "Contactor".into(), ..Part::new("EX-1") };
        p.provenance.insert("description".into(), Provenance::new(Origin::Imported, "import", "list.csv", ""));
        assert_eq!(p.unverified(), [("description".to_owned(), Origin::Imported)]);
        let hash = p.field_hash("description");
        p.verified.insert(
            "description".into(),
            Verification { by: "a".into(), on: "d".into(), note: String::new(), value: hash },
        );
        assert!(p.is_verified("description") && p.unverified().is_empty());
        p.description = "Changed".into();
        assert!(!p.is_verified("description"), "a changed value is unverified again");
        p.tidy();
        assert!(p.verified.is_empty());
    }

    #[test]
    fn fields_round_trip_and_merge_three_ways() {
        let mut p = Part { description: "A".into(), ..Part::new("EX-1") };
        p.specs.push(Spec { name: "rated_current".into(), unknown: false, raw: "9 A".into(), value: None });
        let f = p.fields();
        assert!(f.contains_key("spec/rated_current") && f.contains_key("number"));
        assert_eq!(p.with_fields(&f).unwrap(), p);
        let base: BTreeMap<String, Value> = [("description".into(), json!("A")), ("code".into(), json!("C1"))].into();
        let ours: BTreeMap<String, Value> = [("description".into(), json!("A")), ("code".into(), json!("mine"))].into();
        let theirs: BTreeMap<String, Value> = [("description".into(), json!("B")), ("code".into(), json!("C2"))].into();
        let m = merge3(Some(&base), &ours, &theirs, true);
        assert_eq!(m.taken, ["description"]);
        assert_eq!(m.conflicts.len(), 1);
        assert_eq!(m.conflicts[0].field, "code");
        let resolved = resolve(&m, &[("code".to_owned(), Choice::Ours)].into()).unwrap();
        assert_eq!(resolved["code"], json!("mine"));
        assert!(resolve(&m, &BTreeMap::new()).is_err());
        // A missing incoming value says nothing.
        let silent: BTreeMap<String, Value> = BTreeMap::new();
        assert!(!merge3(Some(&base), &ours, &silent, true).changes());
        // Without a base, a difference is a conflict; only an addition is taken.
        let none = merge3(None, &ours, &theirs, true);
        assert_eq!(none.conflicts.len(), 2);
        let more: BTreeMap<String, Value> = [("width".into(), json!(45.0))].into();
        assert_eq!(merge3(None, &ours, &more, true).added, ["width"]);
    }

    #[test]
    fn numbers_and_makers_normalise_for_likely_matches_only() {
        assert_eq!(normalise_number("EX-CT 9"), normalise_number("ex-ct-9"));
        let abb = Manufacturer { id: ManufacturerId::new(), name: "ABB".into(), aliases: vec!["ABB S.p.A.".into()] };
        assert!(abb.answers_to(" abb ") && abb.answers_to("abb  s.p.a.") && !abb.answers_to("ABB Ltd"));
    }

    #[test]
    fn base64_round_trips() {
        for bytes in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0, 255, 128, 7, 9]] {
            assert_eq!(base64::decode(&base64::encode(bytes)).unwrap(), bytes);
        }
        assert_eq!(base64::encode(b"Man"), "TWFu");
        assert!(base64::decode("abc").is_none() && base64::decode("a=bc").is_none());
    }
}
