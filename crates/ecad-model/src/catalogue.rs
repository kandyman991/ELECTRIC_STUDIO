//! Components libraries in memory and the pure logic of bringing data into them (M9, section
//! 5.1): identities, import profiles, import plans with three-way conflicts against each
//! source's last import, and the library-to-project take and refresh.
//!
//! Nothing here reads or writes files: `ecad-project` stores libraries, `ecad-exchange` parses
//! source files into [`Candidate`]s, `ecad-editor` runs the plans through change sets. Plans are
//! deterministic (new ids are derived from the library, the source file and the row), so the
//! plan a person reviewed is exactly the plan applied, and its hash says so.

use crate::Part;
use crate::ProductId;
use crate::product::{
    Alias, AliasKind, Choice, Conflict, Decimal, LibraryId, Manufacturer, ManufacturerId, Merge, Origin, Pin,
    ProductKind, Provenance, merge3, normalise_number, resolve, value_hash,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Namespace of ids a plan gives new manufacturers and products.
const PLAN_IDS: Uuid = Uuid::from_u128(0x6563_6164_2d6c_6962_7261_7279_2d69_6400);

/// What a column of a source is mapped to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "to", content = "key", rename_all = "camelCase")]
pub enum Target {
    /// A product field: `number`, `manufacturer`, `description`, `code`, `contacts`, `width`,
    /// `height`, `depth`, `size`, `class`, `kind`, `mounting`, `mechanical`, `safety`.
    Field(String),
    /// A known technical value ([`crate::product::SPECS`]).
    Spec(String),
    /// The source's own stable key for the product (an article id).
    SourceKey,
    /// A number the product had before (renumbering).
    OldNumber,
    /// Another current number (an EAN).
    OrderNumber,
    /// Not read.
    Ignore,
}

/// The product fields a column can name.
pub const FIELDS: [&str; 14] = [
    "number",
    "manufacturer",
    "description",
    "code",
    "contacts",
    "width",
    "height",
    "depth",
    "size",
    "class",
    "kind",
    "mounting",
    "mechanical",
    "safety",
];

/// How to read one source, saved with the library and reused for its next file (section 5.1:
/// reusable column mappings). Columns are named by their titles as normalised by
/// [`normalise_title`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProfile {
    /// The source's name: `Example price list`. Each source has its own last-import base.
    pub source: String,
    /// The manufacturer of rows that don't name one (a maker's own price list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    /// The worksheet to read; the first with a header when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// The header row, 1-based; found when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_row: Option<usize>,
    /// Columns by normalised title, over the titles recognised.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub map: BTreeMap<String, Target>,
    #[serde(default)]
    pub decimal: Decimal,
    /// The kind of products the source lists.
    #[serde(default, skip_serializing_if = "ProductKind::is_commercial")]
    pub kind: ProductKind,
    /// Columns nothing maps are dropped instead of kept as unknown properties.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drop_unknown: bool,
}

/// Why a product reference names no single product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    NotFound(String),
    Ambiguous(String),
}

impl std::fmt::Display for Lookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Lookup::NotFound(m) | Lookup::Ambiguous(m) => f.write_str(m),
        }
    }
}

/// The selector of a product by id, collision-safe: `id:<UUID>`.
pub const ID_SELECTOR: &str = "id:";

/// The one product `reference` names among `parts` (M9, F01; the M8 resolver's rules): every
/// reading is collected — its id (`id:<UUID>` or bare), its order number, company code, label
/// (`Example EX-CT-9`: manufacturer-qualified) or another number it is known by — and the
/// matches deduplicated. More than one product is refused, naming each by `id:<UUID>`; so is an
/// `id:` selector that is also some product's literal number. An `id:` naming no product is
/// not found, never guessed.
pub fn resolve_product<'a>(
    parts: impl Iterator<Item = &'a Part>,
    reference: &str,
) -> std::result::Result<ProductId, Lookup> {
    let r = reference.trim();
    if r.is_empty() {
        return Err(Lookup::NotFound("an empty product reference".into()));
    }
    let id_text = r.strip_prefix(ID_SELECTOR).unwrap_or(r);
    let uuid = Uuid::parse_str(id_text.trim()).ok();
    let mut hits: Vec<&Part> = parts
        .filter(|p| {
            uuid.is_some_and(|u| p.id.0 == u)
                || (!p.number.is_empty() && p.number == r)
                || (!p.code.is_empty() && p.code == r)
                || p.label() == r
                || p.aliases
                    .iter()
                    .any(|a| matches!(a.kind, AliasKind::OrderNumber | AliasKind::OldNumber) && a.value == r)
        })
        .collect();
    hits.sort_by_key(|p| p.id);
    hits.dedup_by_key(|p| p.id);
    match hits.as_slice() {
        [one] => Ok(one.id),
        [] if r.starts_with(ID_SELECTOR) => Err(Lookup::NotFound(format!("`{r}`: no product has that id"))),
        [] => Err(Lookup::NotFound(format!("no product `{r}`"))),
        many => {
            let list: Vec<String> = many.iter().map(|p| format!("{} ({ID_SELECTOR}{})", p.label(), p.id.0)).collect();
            Err(Lookup::Ambiguous(format!(
                "`{r}` names {} products: {}; name one by {ID_SELECTOR}<UUID> or with its manufacturer",
                many.len(),
                list.join(", ")
            )))
        }
    }
}

/// A column title as compared: lowercase, `_ - . / : ( ) [ ]` and repeated spaces as one
/// space (`Width [mm]` is `width mm`).
pub fn normalise_title(title: &str) -> String {
    let t: String = title
        .to_lowercase()
        .chars()
        .map(|c| if matches!(c, '_' | '-' | '.' | '/' | ':' | '(' | ')' | '[' | ']') { ' ' } else { c })
        .collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One row of a source, as a parser read it: nothing authoritative yet, no id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// The row as the source numbers it (1-based).
    pub row: usize,
    /// Field values present in the source, by field key ([`Part::fields`]), typed. A blank
    /// cell is absent: it never erases.
    pub fields: BTreeMap<String, Value>,
    /// The manufacturer as the row (or the profile) names it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manufacturer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_key: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub old_numbers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order_numbers: Vec<String>,
    /// Values read but not understood (kept, flagged): `field: raw`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unparsed: Vec<String>,
    /// Notes on the row (a number read from a numeric cell, a formula's cached value).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Candidate {
    pub fn number(&self) -> String {
        self.fields.get("number").and_then(Value::as_str).unwrap_or_default().trim().to_owned()
    }
}

/// What a parser read from a file, before any matching.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Parsed {
    /// Structured manufacturer catalogues supply exact manufacturer order numbers.
    /// Their trade identifiers and historical aliases cannot establish identity.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manufacturer_catalogue: bool,
    pub candidates: Vec<Candidate>,
    /// Rows left out by the parser, with why.
    pub rejected: Vec<Rejected>,
    /// Each column's title and what it became.
    pub columns: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub header_row: usize,
    pub rows_read: usize,
    /// Decoding and format notes (text decoded as Windows-1252, characters replaced).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rejected {
    pub row: usize,
    pub why: String,
}

/// One source's state in a library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceState {
    pub profile: ImportProfile,
    /// The source's own keys, by key: stable across renumbering.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, ProductId>,
    /// What this source last said of each product: the snapshot object, the base of the next
    /// import's three-way comparison.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub imported: BTreeMap<ProductId, String>,
}

/// A library's contents in memory (its store is `ecad_project::library`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalogue {
    pub id: LibraryId,
    pub name: String,
    /// Advances with every committed change: a plan made against another generation is stale.
    pub generation: u64,
    /// SHA-256 of the manifest as read: a plan is bound to it, so a same-generation change
    /// outside Electric Studio, or another library in the folder, is refused (F05).
    pub digest: String,
    pub manufacturers: BTreeMap<ManufacturerId, Manufacturer>,
    /// Current revision of each product.
    pub products: BTreeMap<ProductId, Part>,
    pub sources: BTreeMap<String, SourceState>,
    /// Source snapshots loaded from objects, by object name.
    pub snapshots: BTreeMap<String, BTreeMap<String, Value>>,
}

/// A source snapshot as stored: what one source said of one product, as an object.
pub fn snapshot_bytes(source: &str, product: ProductId, fields: &BTreeMap<String, Value>) -> Vec<u8> {
    let value = json!({ "kind": "source-snapshot", "source": source, "product": product, "fields": fields });
    let mut bytes = serde_json::to_vec_pretty(&value).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

pub fn snapshot_from(bytes: &[u8]) -> std::result::Result<BTreeMap<String, Value>, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not a snapshot: {e}"))?;
    if v.get("kind").and_then(Value::as_str) != Some("source-snapshot") {
        return Err("not a source snapshot".into());
    }
    serde_json::from_value(v.get("fields").cloned().unwrap_or(Value::Null)).map_err(|e| format!("not a snapshot: {e}"))
}

impl Catalogue {
    /// Manufacturers answering to `name` (by name or alias).
    pub fn makers_named(&self, name: &str) -> Vec<&Manufacturer> {
        self.manufacturers.values().filter(|m| m.answers_to(name)).collect()
    }

    /// Products of `maker` (`None`: of no manufacturer) numbered `number` or with it as an alias.
    pub fn numbered(&self, maker: Option<ManufacturerId>, number: &str) -> Vec<ProductId> {
        let n = number.trim();
        if n.is_empty() {
            return Vec::new();
        }
        self.products
            .values()
            .filter(|p| p.manufacturer_id == maker)
            .filter(|p| {
                p.number == n
                    || p.aliases
                        .iter()
                        .any(|a| matches!(a.kind, AliasKind::OrderNumber | AliasKind::OldNumber) && a.value == n)
            })
            .map(|p| p.id)
            .collect()
    }

    /// Search by number, alias, description, class, manufacturer, code: products whose text
    /// contains every word, best first (exact number, then number prefix, then anything).
    pub fn search(&self, query: &str, limit: usize) -> Vec<&Part> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let mut hits: Vec<(u8, &Part)> = self
            .products
            .values()
            .filter_map(|p| {
                let maker = p.manufacturer_id.and_then(|m| self.manufacturers.get(&m)).map(|m| m.name.as_str());
                let text = [
                    p.number.as_str(),
                    p.description.as_str(),
                    p.class.as_str(),
                    p.code.as_str(),
                    p.manufacturer.as_str(),
                    maker.unwrap_or(""),
                    p.kind.name(),
                ]
                .join(" ")
                .to_lowercase()
                    + &p.aliases.iter().map(|a| format!(" {}", a.value.to_lowercase())).collect::<String>();
                if !words.iter().all(|w| text.contains(w.as_str())) {
                    return None;
                }
                let q = query.trim().to_lowercase();
                let rank = if p.number.to_lowercase() == q {
                    0
                } else if p.number.to_lowercase().starts_with(&q) {
                    1
                } else {
                    2
                };
                Some((rank, p))
            })
            .collect();
        hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.number.cmp(&b.1.number)).then(a.1.id.cmp(&b.1.id)));
        hits.into_iter().take(limit).map(|(_, p)| p).collect()
    }
}

/// What an import does with one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Add,
    Update,
    Unchanged,
}

/// One product an import touches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub row: usize,
    pub product: ProductId,
    pub label: String,
    pub action: Action,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<String>,
    /// Fields edited in the library since this source's last import, kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Conflict>,
    /// Decisions made for its conflicts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decided: BTreeMap<String, Choice>,
    /// A number change: old, new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renumbered: Option<(String, String)>,
    /// The product as it will be (conflicts at the decision, or at the library's value).
    pub result: Part,
    /// What this source says now: the next import's base.
    pub snapshot: BTreeMap<String, Value>,
    /// The source key it was found by or registered under.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_key: String,
}

/// A row that looks like an existing product but isn't the same number: listed for a person,
/// never merged (`EX-CT 9` and `EX-CT-9`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LikelyDuplicate {
    pub row: usize,
    pub number: String,
    pub existing: ProductId,
    pub existing_number: String,
    /// The person said they are the same product.
    pub merged: bool,
}

/// A person's decisions for an import plan.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decisions {
    /// Conflict choices, by `<product id>/<field>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, Choice>,
    /// Likely duplicates confirmed as the same product: row → product.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub same: BTreeMap<usize, ProductId>,
}

impl Decisions {
    /// Parse `product/field=ours|theirs` and `row=same:<product id>` lines.
    pub fn parse(lines: &[String]) -> std::result::Result<Decisions, String> {
        let mut d = Decisions::default();
        for line in lines {
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| format!("`{line}`: write <product>/<field>=ours|theirs or <row>=same:<product>"))?;
            if let Some(id) = v.strip_prefix("same:") {
                let row: usize = k.trim().parse().map_err(|_| format!("`{k}` is not a row number"))?;
                let id = Uuid::parse_str(id.trim()).map_err(|_| format!("`{id}` is not a product id"))?;
                d.same.insert(row, ProductId(id));
                continue;
            }
            let choice = match v.trim() {
                "ours" | "library" | "project" => Choice::Ours,
                "theirs" | "incoming" | "source" => Choice::Theirs,
                other => return Err(format!("`{other}`: ours or theirs")),
            };
            d.choices.insert(k.trim().to_owned(), choice);
        }
        Ok(d)
    }
}

/// A previewed import into a library: everything it would do, against one generation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportPlan {
    pub library: LibraryId,
    pub base_generation: u64,
    /// The manifest digest the plan was made against.
    pub base_digest: String,
    pub source: String,
    pub file_name: String,
    pub file_sha256: String,
    pub profile: ImportProfile,
    pub decisions: Decisions,
    pub rows_read: usize,
    pub entries: Vec<Entry>,
    pub new_manufacturers: Vec<Manufacturer>,
    pub rejected: Vec<Rejected>,
    pub likely_duplicates: Vec<LikelyDuplicate>,
    /// Columns and what they became.
    pub columns: Vec<(String, String)>,
    pub unparsed: Vec<String>,
    pub warnings: Vec<String>,
}

impl ImportPlan {
    /// Conflicts with no decision yet.
    pub fn open_conflicts(&self) -> Vec<String> {
        self.entries
            .iter()
            .flat_map(|e| {
                e.conflicts
                    .iter()
                    .filter(|c| !e.decided.contains_key(&c.field))
                    .map(move |c| format!("{}/{}", e.product.0, c.field))
            })
            .collect()
    }

    pub fn count(&self, action: Action) -> usize {
        self.entries.iter().filter(|e| e.action == action).count()
    }

    /// The plan's hash: what a reviewer approves and an apply must match.
    pub fn hash(&self) -> String {
        value_hash(&serde_json::to_value(self).unwrap_or(Value::Null))
    }

    pub fn summary(&self) -> String {
        format!(
            "{} rows read: {} added, {} updated, {} unchanged, {} rejected; {} conflicts ({} open), {} likely duplicates, {} new manufacturers",
            self.rows_read,
            self.count(Action::Add),
            self.count(Action::Update),
            self.count(Action::Unchanged),
            self.rejected.len(),
            self.entries.iter().map(|e| e.conflicts.len()).sum::<usize>(),
            self.open_conflicts().len(),
            self.likely_duplicates.len(),
            self.new_manufacturers.len()
        )
    }
}

fn derived(library: LibraryId, parts: &[&str]) -> Uuid {
    let mut name = library.0.to_string();
    for p in parts {
        name.push('\n');
        name.push_str(p);
    }
    Uuid::new_v5(&PLAN_IDS, name.as_bytes())
}

/// Plan an import of `parsed` from `profile.source` into `cat` (section 5.1).
///
/// - Manufacturers resolve through names and aliases; an unknown one is created (listed), an
///   ambiguous one rejects the row. A row without one stays without one.
/// - Identity: the source's own key, else the exact number or an alias of that maker, else a
///   previous number (a renumbering keeps the id). Never by a normalised number: those are
///   likely duplicates, listed.
/// - Each existing product is compared three ways against this source's last snapshot of it:
///   fields only the file changed update, fields edited in the library since are kept, both
///   changed is a conflict. Without a snapshot, any difference is a conflict (fail closed).
/// - A missing value says nothing. Nothing is invented.
pub fn plan_import(
    cat: &Catalogue,
    profile: &ImportProfile,
    parsed: &Parsed,
    file_name: &str,
    file_sha256: &str,
    decisions: &Decisions,
    provenance: &Provenance,
) -> ImportPlan {
    let source = profile.source.trim().to_owned();
    let state = cat.sources.get(&source);
    let mut plan = ImportPlan {
        library: cat.id,
        base_generation: cat.generation,
        base_digest: cat.digest.clone(),
        source: source.clone(),
        file_name: file_name.to_owned(),
        file_sha256: file_sha256.to_owned(),
        profile: profile.clone(),
        decisions: decisions.clone(),
        rows_read: parsed.rows_read,
        entries: Vec::new(),
        new_manufacturers: Vec::new(),
        rejected: parsed.rejected.clone(),
        likely_duplicates: Vec::new(),
        columns: parsed.columns.clone(),
        unparsed: Vec::new(),
        warnings: parsed.notes.clone(),
    };
    let mut claimed: BTreeMap<ProductId, usize> = BTreeMap::new();
    let mut exact_numbers = BTreeMap::<_, Vec<_>>::new();
    let mut order_aliases = BTreeMap::<_, Vec<_>>::new();
    let mut exact_rows = BTreeMap::<ProductId, usize>::new();
    let mut similar_numbers = BTreeMap::<_, Vec<_>>::new();
    let mut named_makers = BTreeMap::<String, BTreeSet<_>>::new();
    let mut new_maker_positions = BTreeMap::new();
    if parsed.manufacturer_catalogue {
        for maker in cat.manufacturers.values() {
            for name in std::iter::once(&maker.name).chain(&maker.aliases) {
                named_makers.entry(crate::product::normalise_maker(name)).or_default().insert(maker.id);
            }
        }
        for p in cat.products.values() {
            exact_numbers.entry((p.manufacturer_id, p.number.as_str())).or_default().push(p.id);
            for alias in p.aliases.iter().filter(|a| a.kind == AliasKind::OrderNumber) {
                order_aliases.entry((p.manufacturer_id, alias.value.as_str())).or_default().push(p.id);
            }
            similar_numbers.entry((p.manufacturer_id, normalise_number(&p.number))).or_default().push(p);
        }
    }
    let mut duplicates = BTreeSet::new();
    if parsed.manufacturer_catalogue {
        let mut first = BTreeMap::new();
        for c in &parsed.candidates {
            let maker = crate::product::normalise_maker(&c.manufacturer);
            if let Some(matches) = named_makers.get(&maker)
                && matches.len() == 1
                && let Some(id) = matches.first()
            {
                let number = c.number();
                if let Some(previous) = first.insert((*id, number.clone()), c.row) {
                    duplicates.extend([previous, c.row]);
                }
                if let Some(products) = exact_numbers.get(&(Some(*id), number.as_str())) {
                    for product in products {
                        exact_rows.insert(*product, c.row);
                    }
                }
            }
        }
    }
    for c in &parsed.candidates {
        let reject = |plan: &mut ImportPlan, why: String| plan.rejected.push(Rejected { row: c.row, why });
        if duplicates.contains(&c.row) {
            reject(&mut plan, "duplicate manufacturer order number after manufacturer alias resolution".into());
            continue;
        }
        let number = c.number();
        let maker_text = if c.manufacturer.trim().is_empty() {
            profile.manufacturer.clone().unwrap_or_default()
        } else {
            c.manufacturer.clone()
        };
        // The manufacturer.
        let maker: Option<Manufacturer> = if maker_text.trim().is_empty() {
            None
        } else {
            let normalized = crate::product::normalise_maker(&maker_text);
            let known: Vec<&Manufacturer> = if parsed.manufacturer_catalogue {
                named_makers
                    .get(&normalized)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| {
                        cat.manufacturers.get(id).or_else(|| {
                            let position = new_maker_positions.get(id)?;
                            plan.new_manufacturers.get(*position)
                        })
                    })
                    .collect()
            } else {
                cat.makers_named(&maker_text)
                    .into_iter()
                    .chain(plan.new_manufacturers.iter().filter(|m| m.answers_to(&maker_text)))
                    .collect()
            };
            match known.as_slice() {
                [one] => Some((*one).clone()),
                [] => {
                    let m = Manufacturer {
                        id: ManufacturerId(derived(cat.id, &["manufacturer", &normalized])),
                        name: maker_text.trim().to_owned(),
                        aliases: Vec::new(),
                    };
                    if parsed.manufacturer_catalogue {
                        named_makers.entry(normalized).or_default().insert(m.id);
                        new_maker_positions.insert(m.id, plan.new_manufacturers.len());
                    }
                    plan.new_manufacturers.push(m.clone());
                    Some(m)
                }
                many => {
                    let names: Vec<String> = many.iter().map(|m| m.name.clone()).collect();
                    let why = format!(
                        "manufacturer `{maker_text}` matches {}: record which one with an alias",
                        names.join(", ")
                    );
                    reject(&mut plan, why);
                    continue;
                }
            }
        };
        let maker_id = maker.as_ref().map(|m| m.id);
        if number.is_empty() && profile.kind.is_commercial() {
            reject(&mut plan, "no order number".into());
            continue;
        }
        // The product's identity.
        let by_key =
            (!c.source_key.is_empty()).then(|| state.and_then(|s| s.keys.get(&c.source_key)).copied()).flatten();
        let mut found: Vec<ProductId> = Vec::new();
        let mut renumbered = None;
        if parsed.manufacturer_catalogue {
            found.extend(exact_numbers.get(&(maker_id, number.as_str())).into_iter().flatten().copied());
        } else if let Some(id) = by_key {
            if cat.products.contains_key(&id) {
                found.push(id);
            } else {
                reject(&mut plan, format!("source key `{}` names a product the library no longer has", c.source_key));
                continue;
            }
        } else {
            found = cat.numbered(maker_id, &number);
            if found.is_empty() {
                for old in &c.old_numbers {
                    found.extend(cat.numbered(maker_id, old));
                }
            }
            for alias in &c.order_numbers {
                found.extend(cat.numbered(maker_id, alias));
            }
            found.sort();
            found.dedup();
        }
        if let Some(same) = decisions.same.get(&c.row) {
            if parsed.manufacturer_catalogue {
                // A manual renumbering can only reconcile an existing commercial
                // product of this maker. It cannot redirect an exact current identity.
                let Some(target) = cat.products.get(same) else {
                    reject(&mut plan, "the selected product does not exist".into());
                    continue;
                };
                if !target.kind.is_commercial()
                    || target.manufacturer_id != maker_id
                    || (!found.is_empty() && found.as_slice() != [*same])
                    || exact_rows.get(same).is_some_and(|row| *row != c.row)
                {
                    reject(&mut plan, "the selected product conflicts with the exact manufacturer identity".into());
                    continue;
                }
            }
            found = vec![*same];
        }
        let id = match found.as_slice() {
            [one] => Some(*one),
            [] => None,
            many => {
                let names: Vec<String> = many.iter().filter_map(|id| cat.products.get(id)).map(Part::label).collect();
                reject(
                    &mut plan,
                    format!("`{number}` matches {}: give the source key or reconcile the numbers", names.join(", ")),
                );
                continue;
            }
        };
        if parsed.manufacturer_catalogue {
            // The library enforces uniqueness across current numbers and explicit
            // order-number aliases. Don't promise an impossible commit, and don't
            // silently use an alias as identity. The engineer can reconcile it.
            if order_aliases
                .get(&(maker_id, number.as_str()))
                .is_some_and(|owners| owners.iter().any(|owner| Some(*owner) != id))
            {
                reject(
                    &mut plan,
                    format!(
                        "manufacturer order number `{number}` conflicts with an existing order-number alias; reconcile the alias explicitly"
                    ),
                );
                continue;
            }
            if id.and_then(|id| cat.products.get(&id)).is_some_and(|p| !p.kind.is_commercial()) {
                reject(&mut plan, "the exact manufacturer order number belongs to a non-commercial product".into());
                continue;
            }
        }
        if let Some(id) = id
            && let Some(first) = claimed.get(&id)
        {
            reject(&mut plan, format!("the same product as row {first}, left out"));
            continue;
        }
        // What the source says now.
        let mut theirs = c.fields.clone();
        if let Some(m) = &maker {
            theirs.insert("manufacturer".into(), json!(m.name));
            theirs.insert("manufacturer_id".into(), json!(m.id));
        }
        if !profile.kind.is_commercial() {
            theirs.insert("kind".into(), json!(profile.kind));
        }
        plan.unparsed.extend(c.unparsed.iter().map(|u| format!("row {}: {u}", c.row)));
        plan.warnings.extend(c.notes.iter().map(|n| format!("row {}: {n}", c.row)));
        let stamp = |p: &mut Part, keys: &[String]| {
            for k in keys {
                p.provenance.insert(k.clone(), provenance.clone());
            }
        };
        let entry = match id {
            None => {
                // Likely duplicates: the same maker's number written differently.
                let norm = normalise_number(&number);
                if !norm.is_empty() {
                    let similar: Vec<&Part> = if parsed.manufacturer_catalogue {
                        similar_numbers.get(&(maker_id, norm)).into_iter().flatten().take(10).copied().collect()
                    } else {
                        cat.products
                            .values()
                            .filter(|p| p.manufacturer_id == maker_id && normalise_number(&p.number) == norm)
                            .collect()
                    };
                    for p in similar {
                        if p.number != number {
                            plan.likely_duplicates.push(LikelyDuplicate {
                                row: c.row,
                                number: number.clone(),
                                existing: p.id,
                                existing_number: p.number.clone(),
                                merged: false,
                            });
                        }
                    }
                }
                let new_id = ProductId(derived(cat.id, &["product", &source, file_sha256, &c.row.to_string()]));
                let mut part = Part::fresh(profile.kind, &number);
                part.id = new_id;
                let mut part = match part.with_fields(&theirs) {
                    Ok(p) => p,
                    Err(e) => {
                        reject(&mut plan, e);
                        continue;
                    }
                };
                part.id = new_id;
                add_aliases(&mut part, c, &source);
                let keys = part.field_keys();
                stamp(&mut part, &keys);
                suggest(&mut part, provenance, &mut plan.warnings, c.row);
                Entry {
                    row: c.row,
                    product: new_id,
                    label: part.label(),
                    action: Action::Add,
                    taken: Vec::new(),
                    kept: Vec::new(),
                    added: keys,
                    conflicts: Vec::new(),
                    decided: BTreeMap::new(),
                    renumbered: None,
                    result: part,
                    snapshot: theirs,
                    source_key: c.source_key.clone(),
                }
            }
            Some(id) => {
                let Some(ours_part) = cat.products.get(&id) else { continue };
                if let Some(ld) = plan.likely_duplicates.iter_mut().find(|l| l.row == c.row) {
                    ld.merged = true;
                }
                if !number.is_empty() && number != ours_part.number {
                    renumbered = Some((ours_part.number.clone(), number.clone()));
                }
                let base = state.and_then(|s| s.imported.get(&id)).and_then(|o| cat.snapshots.get(o));
                let ours = ours_part.fields();
                let mut merge = merge3(base, &ours, &theirs, true);
                if parsed.manufacturer_catalogue {
                    // Verification can be added without editing the value against the last
                    // import. A changed verified field still requires an explicit decision.
                    merge.taken.retain(|key| {
                        if !ours_part.is_verified(key) {
                            return true;
                        }
                        let previous = ours.get(key).cloned();
                        merge.fields.extend(previous.clone().map(|value| (key.clone(), value)));
                        merge.conflicts.push(crate::product::Conflict {
                            field: key.clone(),
                            base: base.and_then(|b| b.get(key)).cloned(),
                            ours: previous,
                            theirs: theirs.get(key).cloned(),
                        });
                        false
                    });
                    merge.conflicts.sort_by(|a, b| a.field.cmp(&b.field));
                }
                let choices: BTreeMap<String, Choice> = merge
                    .conflicts
                    .iter()
                    .filter_map(|cf| {
                        decisions.choices.get(&format!("{}/{}", id.0, cf.field)).map(|ch| (cf.field.clone(), *ch))
                    })
                    .collect();
                let decided_fields = resolve_partial(&merge, &choices);
                let mut part = match ours_part.with_fields(&decided_fields) {
                    Ok(p) => p,
                    Err(e) => {
                        reject(&mut plan, e);
                        continue;
                    }
                };
                if parsed.manufacturer_catalogue && part.number == ours_part.number {
                    // Keeping our order number does not create a renumbering or
                    // an old-number alias for the still-current identifier.
                    renumbered = None;
                }
                if let Some((old, _)) = &renumbered {
                    let old = Alias { kind: AliasKind::OldNumber, value: old.clone(), source: String::new() };
                    if !part.aliases.contains(&old) {
                        part.aliases.push(old);
                    }
                }
                add_aliases(&mut part, c, &source);
                let mut changed: Vec<String> = merge.taken.iter().chain(&merge.added).cloned().collect();
                changed.extend(choices.iter().filter(|(_, ch)| **ch == Choice::Theirs).map(|(f, _)| f.clone()));
                stamp(&mut part, &changed);
                suggest(&mut part, provenance, &mut plan.warnings, c.row);
                part.tidy();
                let action = if part == *ours_part { Action::Unchanged } else { Action::Update };
                Entry {
                    row: c.row,
                    product: id,
                    label: part.label(),
                    action,
                    taken: merge.taken.clone(),
                    kept: merge.kept.clone(),
                    added: merge.added.clone(),
                    conflicts: merge.conflicts.clone(),
                    decided: choices,
                    renumbered: renumbered.clone(),
                    result: part,
                    snapshot: theirs,
                    source_key: c.source_key.clone(),
                }
            }
        };
        claimed.insert(entry.product, c.row);
        plan.entries.push(entry);
    }
    plan
}

/// The merge's fields with the decisions made so far (undecided conflicts at ours).
fn resolve_partial(merge: &Merge, choices: &BTreeMap<String, Choice>) -> BTreeMap<String, Value> {
    let mut all = choices.clone();
    for c in &merge.conflicts {
        all.entry(c.field.clone()).or_insert(Choice::Ours);
    }
    resolve(merge, &all).unwrap_or_else(|_| merge.fields.clone())
}

/// Class defaults for a product with no functions of its own: Suggested, unverified (5.1).
fn suggest(part: &mut Part, provenance: &Provenance, warnings: &mut Vec<String>, row: usize) {
    if !part.functions.is_empty() || part.mechanical || !part.contacts.is_empty() {
        return;
    }
    if let Some(functions) = crate::product::class_defaults(&part.class) {
        part.functions = functions;
        let mut p = provenance.clone();
        p.origin = Origin::Suggested;
        p.source = format!("class default for `{}`", part.class);
        part.provenance.insert("functions".into(), p);
        warnings.push(format!("row {row}: functions and symbols suggested from class `{}` (unverified)", part.class));
    }
}

fn add_aliases(part: &mut Part, c: &Candidate, source: &str) {
    let mut add = |a: Alias| {
        if !part.aliases.contains(&a) {
            part.aliases.push(a);
        }
    };
    if !c.source_key.is_empty() {
        add(Alias { kind: AliasKind::SourceKey, value: c.source_key.clone(), source: source.to_owned() });
    }
    for n in &c.old_numbers {
        add(Alias { kind: AliasKind::OldNumber, value: n.clone(), source: String::new() });
    }
    for n in &c.order_numbers {
        add(Alias { kind: AliasKind::OrderNumber, value: n.clone(), source: String::new() });
    }
    part.aliases.sort();
}

/// Plan an import of a portable package's products into `cat` (section 5.1): a package is a
/// library import like any other, compared three ways against what this package source said
/// last time. Products keep their ids (the identity travels with them); manufacturers are
/// matched by id. Nothing is overwritten without a decision.
pub fn plan_package(
    cat: &Catalogue,
    source: &str,
    (file_name, file_sha256): (&str, &str),
    manufacturers: &[Manufacturer],
    products: &[Part],
    decisions: &Decisions,
    provenance: &Provenance,
) -> ImportPlan {
    let state = cat.sources.get(source);
    let profile = ImportProfile { source: source.to_owned(), ..ImportProfile::default() };
    let mut plan = ImportPlan {
        library: cat.id,
        base_generation: cat.generation,
        base_digest: cat.digest.clone(),
        source: source.to_owned(),
        file_name: file_name.to_owned(),
        file_sha256: file_sha256.to_owned(),
        profile,
        decisions: decisions.clone(),
        rows_read: products.len(),
        entries: Vec::new(),
        new_manufacturers: manufacturers.iter().filter(|m| cat.manufacturers.get(&m.id) != Some(*m)).cloned().collect(),
        rejected: Vec::new(),
        likely_duplicates: Vec::new(),
        columns: Vec::new(),
        unparsed: Vec::new(),
        warnings: Vec::new(),
    };
    for (i, theirs_part) in products.iter().enumerate() {
        let row = i + 1;
        let theirs = theirs_part.fields();
        let mut incoming = theirs_part.clone();
        incoming.pin = None;
        // A package's verification and completion records are claims of another library, not
        // a person's check here (F07): they never arrive as verified.
        incoming.verified.clear();
        incoming.completed = None;
        let entry = match cat.products.get(&theirs_part.id) {
            None => {
                let mut part = incoming;
                for k in part.field_keys() {
                    part.provenance.entry(k).or_insert_with(|| provenance.clone());
                }
                Entry {
                    row,
                    product: part.id,
                    label: part.label(),
                    action: Action::Add,
                    taken: Vec::new(),
                    kept: Vec::new(),
                    added: part.field_keys(),
                    conflicts: Vec::new(),
                    decided: BTreeMap::new(),
                    renumbered: None,
                    result: part,
                    snapshot: theirs,
                    source_key: String::new(),
                }
            }
            Some(ours_part) => {
                let base = state.and_then(|s| s.imported.get(&ours_part.id)).and_then(|o| cat.snapshots.get(o));
                let merge = merge3(base, &ours_part.fields(), &theirs, false);
                let choices: BTreeMap<String, Choice> = merge
                    .conflicts
                    .iter()
                    .filter_map(|cf| {
                        decisions
                            .choices
                            .get(&format!("{}/{}", ours_part.id.0, cf.field))
                            .map(|ch| (cf.field.clone(), *ch))
                    })
                    .collect();
                let fields = resolve_partial(&merge, &choices);
                let Ok(mut part) = ours_part.with_fields(&fields) else {
                    plan.rejected.push(Rejected { row, why: format!("{}: not a product", theirs_part.label()) });
                    continue;
                };
                let from: Vec<&String> = merge
                    .taken
                    .iter()
                    .chain(&merge.added)
                    .chain(choices.iter().filter(|(_, c)| **c == Choice::Theirs).map(|(f, _)| f))
                    .collect();
                for f in from {
                    let p = theirs_part.provenance.get(f).cloned().unwrap_or_else(|| provenance.clone());
                    part.provenance.insert(f.clone(), p);
                    part.verified.remove(f);
                }
                for a in &theirs_part.assets {
                    if !part.assets.contains(a) && fields.get("assets") == theirs.get("assets") {
                        part.assets.push(a.clone());
                    }
                }
                part.tidy();
                let action = if part == *ours_part { Action::Unchanged } else { Action::Update };
                Entry {
                    row,
                    product: part.id,
                    label: part.label(),
                    action,
                    taken: merge.taken.clone(),
                    kept: merge.kept.clone(),
                    added: merge.added.clone(),
                    conflicts: merge.conflicts.clone(),
                    decided: choices,
                    renumbered: None,
                    result: part,
                    snapshot: theirs,
                    source_key: String::new(),
                }
            }
        };
        plan.entries.push(entry);
    }
    plan
}

/// What a library takes from an applied import: new manufacturers, the products changed, the
/// source's new state and snapshots.
#[derive(Clone, Debug, PartialEq)]
pub struct Admitted {
    pub manufacturers: Vec<Manufacturer>,
    pub products: Vec<Part>,
    /// Snapshot objects: (product, bytes).
    pub snapshots: Vec<(ProductId, Vec<u8>)>,
    pub source: SourceState,
}

/// The library side of an import plan, once every conflict is decided. Refused with any open
/// conflict.
pub fn admit(cat: &Catalogue, plan: &ImportPlan) -> std::result::Result<Admitted, String> {
    let open = plan.open_conflicts();
    if !open.is_empty() {
        return Err(format!("{} unresolved conflicts: {}", open.len(), open.join(", ")));
    }
    if plan.library != cat.id {
        return Err("the plan is for another library".into());
    }
    if plan.base_generation != cat.generation || plan.base_digest != cat.digest {
        return Err(format!(
            "stale plan: made against generation {}, the library is at {}",
            plan.base_generation, cat.generation
        ));
    }
    let mut source = cat.sources.get(&plan.source).cloned().unwrap_or_default();
    source.profile = plan.profile.clone();
    let mut out =
        Admitted { manufacturers: plan.new_manufacturers.clone(), products: Vec::new(), snapshots: Vec::new(), source };
    for e in &plan.entries {
        if e.action != Action::Unchanged {
            out.products.push(e.result.clone());
        }
        let bytes = snapshot_bytes(&plan.source, e.product, &e.snapshot);
        out.source.imported.insert(e.product, crate::product::sha256_hex(&bytes));
        if !e.source_key.is_empty() {
            out.source.keys.insert(e.source_key.clone(), e.product);
        }
        out.snapshots.push((e.product, bytes));
    }
    Ok(out)
}

/// A library product as a project's copy, pinned to the revision it was taken at (4.4).
pub fn take(library: &Catalogue, product: &Part, revision: &str) -> Part {
    let mut p = product.clone();
    p.pin = Some(Pin { library: library.id, library_name: library.name.clone(), revision: revision.to_owned() });
    p
}

/// A library-to-project refresh (4.4): base is the pinned revision, ours the project's copy,
/// theirs the library's current revision. Fields only the library changed update, fields
/// edited in the project are kept, both is a conflict.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Refresh {
    pub product: ProductId,
    pub label: String,
    pub merge: Merge,
    /// The project's copy after the refresh with these decisions (pinned to the new revision).
    #[serde(skip)]
    pub result: Option<Part>,
    pub from_revision: String,
    pub to_revision: String,
    /// Verifications the refresh drops because their values change.
    pub unverified: Vec<String>,
}

pub fn refresh(
    ours: &Part,
    base: &Part,
    theirs: &Part,
    to_revision: &str,
    choices: &BTreeMap<String, Choice>,
) -> std::result::Result<Refresh, String> {
    let pin = ours.pin.clone().ok_or("not taken from a library")?;
    if base.id != ours.id || theirs.id != ours.id {
        return Err("the revisions are of another product".into());
    }
    let merge = merge3(Some(&base.fields()), &ours.fields(), &theirs.fields(), false);
    let mut r = Refresh {
        product: ours.id,
        label: ours.label(),
        merge: merge.clone(),
        result: None,
        from_revision: pin.revision.clone(),
        to_revision: to_revision.to_owned(),
        unverified: Vec::new(),
    };
    let Ok(fields) = resolve(&merge, choices) else { return Ok(r) };
    let mut p = ours.with_fields(&fields)?;
    let from_theirs: BTreeSet<&String> = merge
        .taken
        .iter()
        .chain(&merge.added)
        .chain(choices.iter().filter(|(_, c)| **c == Choice::Theirs).map(|(f, _)| f))
        .collect();
    for f in &from_theirs {
        match theirs.provenance.get(*f) {
            Some(prov) => p.provenance.insert((*f).clone(), prov.clone()),
            None => p.provenance.remove(*f),
        };
        // The library's verification of the value comes with it; a project verification of the
        // old value no longer applies (tidy drops it).
        match theirs.verified.get(*f) {
            Some(v) => p.verified.insert((*f).clone(), v.clone()),
            None => p.verified.remove(*f),
        };
    }
    let before: BTreeSet<String> = ours.verified.keys().filter(|k| ours.is_verified(k)).cloned().collect();
    p.tidy();
    r.unverified = before.into_iter().filter(|k| !p.is_verified(k)).collect();
    p.pin = Some(Pin { revision: to_revision.to_owned(), ..pin });
    r.result = Some(p);
    Ok(r)
}

/// Provenance for a person's entry now.
pub fn entered(by: &str, at: &str) -> Provenance {
    Provenance::new(Origin::Entered, by, "", at)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn cand(row: usize, maker: &str, number: &str, extra: &[(&str, Value)]) -> Candidate {
        let mut fields: BTreeMap<String, Value> = [("number".to_owned(), json!(number))].into();
        for (k, v) in extra {
            fields.insert((*k).to_owned(), v.clone());
        }
        Candidate { row, fields, manufacturer: maker.into(), ..Candidate::default() }
    }

    fn admitted_into(cat: &mut Catalogue, plan: &ImportPlan) {
        let a = admit(cat, plan).unwrap();
        for m in a.manufacturers {
            cat.manufacturers.insert(m.id, m);
        }
        for p in a.products {
            cat.products.insert(p.id, p);
        }
        for (_, bytes) in a.snapshots {
            cat.snapshots.insert(crate::product::sha256_hex(&bytes), snapshot_from(&bytes).unwrap());
        }
        cat.sources.insert(plan.source.clone(), a.source);
        cat.generation += 1;
    }

    fn import(cat: &mut Catalogue, rows: Vec<Candidate>, d: &Decisions) -> ImportPlan {
        let profile = ImportProfile { source: "list".into(), ..ImportProfile::default() };
        let parsed = Parsed { rows_read: rows.len(), candidates: rows, ..Parsed::default() };
        let prov = Provenance::new(Origin::Imported, "import", "list.csv", "");
        plan_import(cat, &profile, &parsed, "list.csv", &format!("{:064}", cat.generation), d, &prov)
    }

    #[test]
    fn same_number_two_makers_stay_two_products_and_ids_survive_reimport() {
        let mut cat = Catalogue::default();
        let rows = vec![cand(2, "Example", "CT-9", &[]), cand(3, "Other", "CT-9", &[])];
        let plan = import(&mut cat, rows.clone(), &Decisions::default());
        assert_eq!(plan.count(Action::Add), 2);
        assert_eq!(plan.new_manufacturers.len(), 2);
        admitted_into(&mut cat, &plan);
        let ids: Vec<ProductId> = plan.entries.iter().map(|e| e.product).collect();
        let again = import(&mut cat, rows, &Decisions::default());
        assert_eq!(again.count(Action::Unchanged), 2);
        assert_eq!(again.entries.iter().map(|e| e.product).collect::<Vec<_>>(), ids);
        // A likely duplicate is listed, not merged.
        let near = import(&mut cat, vec![cand(2, "Example", "ct 9", &[])], &Decisions::default());
        assert_eq!(near.count(Action::Add), 1);
        assert_eq!(near.likely_duplicates.len(), 1);
    }

    #[test]
    fn three_way_against_the_source_s_last_import() {
        let mut cat = Catalogue::default();
        let first = import(
            &mut cat,
            vec![cand(2, "Ex", "A", &[("description", json!("one")), ("code", json!("c1"))])],
            &Decisions::default(),
        );
        admitted_into(&mut cat, &first);
        let id = first.entries[0].product;
        // A person edits the code in the library.
        cat.products.get_mut(&id).unwrap().code = "mine".into();
        // The next list changes both.
        let rows = vec![cand(2, "Ex", "A", &[("description", json!("two")), ("code", json!("c2"))])];
        let next = import(&mut cat, rows.clone(), &Decisions::default());
        let e = &next.entries[0];
        assert_eq!(e.taken, ["description"]);
        assert_eq!(e.conflicts.len(), 1);
        assert_eq!(next.open_conflicts().len(), 1);
        assert!(admit(&cat, &next).is_err(), "open conflicts block");
        let d = Decisions { choices: [(format!("{}/code", id.0), Choice::Ours)].into(), ..Decisions::default() };
        let decided = import(&mut cat, rows, &d);
        assert!(decided.open_conflicts().is_empty());
        assert_eq!(decided.entries[0].result.code, "mine");
        assert_eq!(decided.entries[0].result.description, "two");
        // Missing values never erase.
        admitted_into(&mut cat, &decided);
        let silent = import(&mut cat, vec![cand(2, "Ex", "A", &[])], &Decisions::default());
        assert_eq!(silent.entries[0].action, Action::Unchanged);
    }

    #[test]
    fn renumbering_keeps_the_id_through_the_source_key() {
        let mut cat = Catalogue::default();
        let mut row = cand(2, "Ex", "A-1", &[]);
        row.source_key = "K77".into();
        let first = import(&mut cat, vec![row.clone()], &Decisions::default());
        admitted_into(&mut cat, &first);
        row.fields.insert("number".into(), json!("A-2"));
        let next = import(&mut cat, vec![row], &Decisions::default());
        assert_eq!(next.entries[0].product, first.entries[0].product);
        assert_eq!(next.entries[0].renumbered, Some(("A-1".into(), "A-2".into())));
        assert!(next.entries[0].result.aliases.iter().any(|a| a.kind == AliasKind::OldNumber && a.value == "A-1"));
        // Stale plans are refused.
        let stale = next.clone();
        admitted_into(&mut cat, &next);
        assert!(admit(&cat, &stale).unwrap_err().contains("stale"));
    }
}
