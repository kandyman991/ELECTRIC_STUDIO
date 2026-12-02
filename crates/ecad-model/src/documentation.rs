//! The documentation set (M14): generated pages derived from the canonical model, kept on
//! ordinary pages of the project with their own stable identities.
//!
//! A documentation page is a [`Page`] (id, number, order, title in two lines) plus a
//! [`DocPage`] record: which document it is ([`DocKey`]: kind, scope, sheet), the content the
//! generator last produced ([`Content`], the base of a three-way merge, D10 and section 6.3),
//! and the cells a person overrode. The engineering model stays the only source of truth:
//! contents are regenerated from it, never edited into it, and nothing here can change a
//! device, terminal, wire, channel or identifier.
//!
//! - **Regeneration** ([`plan`]) is an explicit, scoped operation. For each document in scope
//!   it compares what was generated last time (base), what is on the page now (ours: the
//!   person's title and cell overrides) and what the generator produces now (theirs):
//!   - unchanged → nothing; repeated generation with unchanged inputs is an empty plan;
//!   - changed → the stored content is replaced; a person's cell or title kept and listed
//!     when the generator now proposes something else;
//!   - no longer produced → removed if untouched, otherwise kept and listed as orphaned;
//!   - deleted by a person → a persistent override ([`Documentation::suppressed`]), never
//!     recreated until a person lifts it;
//!   - new → a page inserted with an S0 page name, without renaming, reordering or touching
//!     any other page.
//! - **Placement:** the cover and contents before the first page; every other document after
//!   the last non-documentation page, in document order, its sheets together. Page ids are
//!   derived from the document key, so generation is deterministic.
//! - **Languages** ([`Languages`]): a primary and an optional secondary language for
//!   descriptive texts and fixed labels. Engineering identifiers, PLC addresses, manufacturer
//!   codes and technical values are never translated. Second-language texts live in
//!   [`Documentation::translations`], keyed by the entity they describe: changing one can't
//!   change connectivity or identities.
//! - **Persistence:** `documentation.json` (project format 7), written only when the project
//!   has documentation settings, pages or translations; older projects are unchanged.

use crate::{CableId, Command, DeviceId, LocationId, ModelError, Page, PageId, Project, SectionId, TerminalId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// A kind of generated document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DocKind {
    Cover,
    Contents,
    Bom,
    Terminals,
    Cables,
    PlcIo,
    Legend,
    ChangeReport,
    Consistency,
}

impl DocKind {
    /// Document order.
    pub const ALL: [DocKind; 9] = [
        DocKind::Cover,
        DocKind::Contents,
        DocKind::Bom,
        DocKind::Terminals,
        DocKind::Cables,
        DocKind::PlcIo,
        DocKind::Legend,
        DocKind::ChangeReport,
        DocKind::Consistency,
    ];

    /// The name used by the CLI, the registry and MCP.
    pub fn name(self) -> &'static str {
        match self {
            DocKind::Cover => "cover",
            DocKind::Contents => "contents",
            DocKind::Bom => "bom",
            DocKind::Terminals => "terminals",
            DocKind::Cables => "cables",
            DocKind::PlcIo => "plc-io",
            DocKind::Legend => "legend",
            DocKind::ChangeReport => "change-report",
            DocKind::Consistency => "consistency",
        }
    }

    /// The English title.
    pub fn title(self) -> &'static str {
        match self {
            DocKind::Cover => "Cover",
            DocKind::Contents => "Table of contents",
            DocKind::Bom => "Bill of materials",
            DocKind::Terminals => "Terminal strip",
            DocKind::Cables => "Cable list",
            DocKind::PlcIo => "PLC I/O list",
            DocKind::Legend => "Symbol legend",
            DocKind::ChangeReport => "Engineering change report",
            DocKind::Consistency => "Documentation consistency report",
        }
    }

    /// Front matter, placed before the first page.
    pub fn front(self) -> bool {
        matches!(self, DocKind::Cover | DocKind::Contents)
    }

    pub fn parse(s: &str) -> Option<DocKind> {
        DocKind::ALL.into_iter().find(|k| k.name() == s.trim())
    }
}

/// Which document a page holds: its kind, its scope (a terminal strip's tag) and its sheet
/// (from 1) when the document runs over several pages.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocKey {
    pub kind: DocKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope: String,
    pub sheet: u32,
}

impl DocKey {
    pub fn new(kind: DocKind, scope: &str, sheet: u32) -> DocKey {
        DocKey { kind, scope: scope.to_owned(), sheet }
    }

    /// The page id a document sheet gets: derived from its key, so generation is deterministic
    /// and a document keeps its page across regenerations.
    pub fn page_id(&self) -> PageId {
        const NAMESPACE: Uuid = Uuid::from_u128(0x6d0c_7a51_2e94_4b1f_9a63_c0de_d0c5_e714);
        PageId(Uuid::new_v5(&NAMESPACE, format!("doc/{}/{}/{}", self.kind.name(), self.scope, self.sheet).as_bytes()))
    }

    pub fn label(&self) -> String {
        let mut s = self.kind.name().to_owned();
        if !self.scope.is_empty() {
            s.push(' ');
            s.push_str(&self.scope);
        }
        format!("{s} sheet {}", self.sheet)
    }
}

/// A table column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub key: String,
    pub label: String,
    /// Relative width.
    pub width: f64,
    /// The cells name pages (`3, 5a`): checked as page references.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pages: bool,
}

/// A table row, with a key stable across regenerations (an id or an identifier).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub key: String,
    pub cells: Vec<String>,
}

/// What one documentation sheet shows, as the generator produced it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Content {
    /// The page title (the title block's first line) and its second-language line.
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
    /// The heading printed above the table.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub heading: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// Lines printed under the table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// How many sheets the document has (this one is its key's sheet).
    pub sheets: u32,
}

impl Content {
    /// The value of a cell by row and column key.
    pub fn cell(&self, row: &str, column: &str) -> Option<&str> {
        let c = self.columns.iter().position(|col| col.key == column)?;
        self.rows.iter().find(|r| r.key == row).and_then(|r| r.cells.get(c)).map(String::as_str)
    }
}

/// A cell named by its row and column keys, as overrides store it.
pub fn cell_key(row: &str, column: &str) -> String {
    format!("{row}\t{column}")
}

/// A documentation page's record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocPage {
    pub key: DocKey,
    /// What the generator produced last time: the base of the three-way merge.
    pub generated: Content,
    /// Cells a person changed (by [`cell_key`]), kept across regenerations.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, String>,
}

impl DocPage {
    /// The cell as printed: a person's override, or the generated value.
    pub fn shown(&self, row: &str, column: &str) -> Option<String> {
        self.overrides
            .get(&cell_key(row, column))
            .cloned()
            .or_else(|| self.generated.cell(row, column).map(str::to_owned))
    }
}

/// Which language generated documents print in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Print {
    #[default]
    Primary,
    Secondary,
    Both,
}

/// The documentation languages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Languages {
    /// A language code (`en`, `de`, `it`, `fr`): the language of descriptive texts as entered.
    pub primary: String,
    /// The second language, if any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub secondary: String,
    pub print: Print,
}

impl Default for Languages {
    fn default() -> Self {
        Languages { primary: "en".into(), secondary: String::new(), print: Print::Primary }
    }
}

/// Documentation settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub languages: Languages,
    /// Documents the set must contain for a production release. Set when the set is first
    /// generated; a project that never generated documentation requires none.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub required: BTreeSet<DocKind>,
    /// Show each device's description and ordered product on schematic drawings.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub device_data: bool,
    /// The baseline the change report compares with (empty: the latest release).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub change_report_since: String,
    /// Second-language texts for fixed labels (column headings, titles), by English text;
    /// built-in tables cover `de`, `fr` and `it`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
}

impl Settings {
    pub fn is_default(&self) -> bool {
        *self == Settings::default()
    }
}

/// What a second-language text describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TranslationKey {
    /// A device's description.
    Device(DeviceId),
    /// A PLC channel's comment (on its terminal).
    Channel(TerminalId),
    /// A section's description.
    Section(SectionId),
    /// A location's description.
    Location(LocationId),
    /// A cable's description.
    Cable(CableId),
}

impl std::fmt::Display for TranslationKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TranslationKey::Device(id) => write!(f, "device:{}", id.0),
            TranslationKey::Channel(id) => write!(f, "channel:{}", id.0),
            TranslationKey::Section(id) => write!(f, "section:{}", id.0),
            TranslationKey::Location(id) => write!(f, "location:{}", id.0),
            TranslationKey::Cable(id) => write!(f, "cable:{}", id.0),
        }
    }
}

impl std::str::FromStr for TranslationKey {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (kind, id) = s.split_once(':').ok_or_else(|| format!("`{s}` is not a translation key"))?;
        let id = Uuid::parse_str(id).map_err(|_| format!("`{s}` has no valid id"))?;
        Ok(match kind {
            "device" => TranslationKey::Device(DeviceId(id)),
            "channel" => TranslationKey::Channel(TerminalId(id)),
            "section" => TranslationKey::Section(SectionId(id)),
            "location" => TranslationKey::Location(LocationId(id)),
            "cable" => TranslationKey::Cable(CableId(id)),
            other => return Err(format!("`{other}` texts aren't translated")),
        })
    }
}

impl Serialize for TranslationKey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for TranslationKey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// The project's documentation set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Documentation {
    #[serde(skip_serializing_if = "Settings::is_default")]
    pub settings: Settings,
    /// Documentation pages, by their page.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pages: BTreeMap<PageId, DocPage>,
    /// Documents a person deleted: never recreated by regeneration until lifted.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub suppressed: BTreeSet<DocKey>,
    /// Second-language texts.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<TranslationKey, String>,
}

impl Documentation {
    pub fn is_empty(&self) -> bool {
        *self == Documentation::default()
    }

    /// The page holding a document sheet.
    pub fn page_of(&self, key: &DocKey) -> Option<PageId> {
        self.pages.iter().find(|(_, d)| d.key == *key).map(|(id, _)| *id)
    }
}

fn invalid(why: impl Into<String>) -> ModelError {
    ModelError::Documentation(why.into())
}

impl Project {
    /// Whether a page is a documentation page.
    pub fn is_document_page(&self, page: PageId) -> bool {
        self.documentation.pages.contains_key(&page)
    }

    /// Whether translation targets exist.
    pub fn translation_target_exists(&self, key: &TranslationKey) -> bool {
        match key {
            TranslationKey::Device(id) => self.devices.contains_key(id),
            TranslationKey::Channel(id) => self.terminals.get(id).is_some_and(|t| t.channel.is_some()),
            TranslationKey::Section(id) => self.structure.sections.contains_key(id),
            TranslationKey::Location(id) => self.structure.locations.contains_key(id),
            TranslationKey::Cable(id) => self.cables.contains_key(id),
        }
    }

    /// Check the documentation set against the project: every record on an existing page with
    /// nothing else on it, one page per document sheet, overrides naming generated cells.
    /// No symbol, box, layout or underlay on a documentation page.
    pub(crate) fn check_document_pages_empty(&self) -> Result<(), ModelError> {
        if self.documentation.pages.is_empty() {
            return Ok(());
        }
        let docs = &self.documentation.pages;
        if self.functions.values().any(|f| docs.contains_key(&f.page))
            || self.boxes.values().any(|b| docs.contains_key(&b.page))
            || self.panels.keys().any(|p| docs.contains_key(p))
            || self.underlays.keys().any(|p| docs.contains_key(p))
            || self.annotations.values().any(|a| docs.contains_key(&a.page))
        {
            return Err(invalid("a documentation page holds nothing else: draw on a schematic page"));
        }
        Ok(())
    }

    pub fn validate_documentation(&self) -> Result<(), ModelError> {
        validate_settings(&self.documentation.settings)?;
        let mut keys = BTreeSet::new();
        for (page, d) in &self.documentation.pages {
            validate_page(self, *page, d)?;
            if !keys.insert(&d.key) {
                return Err(invalid(format!("{} is on two pages", d.key.label())));
            }
        }
        Ok(())
    }

    pub(crate) fn apply_documentation(&mut self, cmd: Command) -> Result<Command, ModelError> {
        match cmd {
            Command::PutDocumentPage { page, document } => {
                if let Some(d) = &document {
                    validate_page(self, page, d)?;
                    if self.documentation.pages.iter().any(|(p, other)| *p != page && other.key == d.key) {
                        return Err(invalid(format!("{} already has a page", d.key.label())));
                    }
                }
                let previous = match document {
                    Some(d) => self.documentation.pages.insert(page, *d),
                    None => self.documentation.pages.remove(&page),
                };
                Ok(Command::PutDocumentPage { page, document: previous.map(Box::new) })
            }
            Command::SetDocumentationSettings(settings) => {
                validate_settings(&settings)?;
                let old = std::mem::replace(&mut self.documentation.settings, *settings);
                Ok(Command::SetDocumentationSettings(Box::new(old)))
            }
            Command::SetTranslation { key, text } => {
                let text = text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
                if let Some(t) = &text {
                    if !self.translation_target_exists(&key) {
                        return Err(invalid(format!("{key} names nothing that has a description")));
                    }
                    if t.chars().count() > 500 || t.chars().any(char::is_control) {
                        return Err(invalid("a translation is one line of at most 500 characters"));
                    }
                }
                let old = match text {
                    Some(t) => self.documentation.translations.insert(key, t),
                    None => self.documentation.translations.remove(&key),
                };
                Ok(Command::SetTranslation { key, text: old })
            }
            Command::SetDocumentCell { page, cell, text } => {
                let d = self.documentation.pages.get_mut(&page).ok_or_else(|| invalid("not a documentation page"))?;
                let (row, column) =
                    cell.split_once('\t').ok_or_else(|| invalid("a cell is named by row and column"))?;
                if text.is_some() && d.generated.cell(row, column).is_none() {
                    return Err(invalid(format!("the page has no cell {row}/{column}")));
                }
                if let Some(t) = &text
                    && (t.chars().count() > 500 || t.chars().any(char::is_control))
                {
                    return Err(invalid("a cell is one line of at most 500 characters"));
                }
                let old = match text {
                    Some(t) => d.overrides.insert(cell.clone(), t),
                    None => d.overrides.remove(&cell),
                };
                Ok(Command::SetDocumentCell { page, cell, text: old })
            }
            Command::SuppressDocument { key, suppressed } => {
                let changed = if suppressed {
                    self.documentation.suppressed.insert(key.clone())
                } else {
                    self.documentation.suppressed.remove(&key)
                };
                if !changed {
                    return Err(invalid(format!(
                        "{} is {} deleted by a person",
                        key.label(),
                        if suppressed { "already" } else { "not" }
                    )));
                }
                Ok(Command::SuppressDocument { key, suppressed: !suppressed })
            }
            other => Err(invalid(format!("not a documentation command: {other:?}"))),
        }
    }
}

fn validate_settings(s: &Settings) -> Result<(), ModelError> {
    let code = |c: &str| c.len() <= 8 && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-');
    if !code(&s.languages.primary) || s.languages.primary.is_empty() || !code(&s.languages.secondary) {
        return Err(invalid("a language is a short code like en, de or it"));
    }
    if s.languages.print != Print::Primary && s.languages.secondary.is_empty() {
        return Err(invalid("printing the second language needs a second language"));
    }
    if s.labels.len() > 500 || s.labels.iter().any(|(k, v)| k.len() > 200 || v.len() > 200) {
        return Err(invalid("label translations are short texts"));
    }
    Ok(())
}

fn validate_page(p: &Project, page: PageId, d: &DocPage) -> Result<(), ModelError> {
    if !p.pages.contains_key(&page) {
        return Err(ModelError::NoPage(page));
    }
    if page != d.key.page_id() {
        return Err(invalid(format!("{}: page identity does not match document key", d.key.label())));
    }
    if p.functions.values().any(|f| f.page == page)
        || p.panels.contains_key(&page)
        || p.boxes.values().any(|b| b.page == page)
        || p.underlays.contains_key(&page)
        || p.annotations.values().any(|a| a.page == page)
    {
        return Err(invalid("a documentation page holds nothing else"));
    }
    if d.key.sheet == 0 || d.generated.sheets < d.key.sheet {
        return Err(invalid(format!("{}: bad sheet number", d.key.label())));
    }
    let width = d.generated.columns.len();
    if width > 32 || d.generated.rows.iter().any(|r| r.cells.len() != width) {
        return Err(invalid(format!("{}: every row has one cell per column", d.key.label())));
    }
    if d.generated.columns.iter().map(|c| &c.key).collect::<BTreeSet<_>>().len() != width
        || d.generated.rows.iter().map(|r| &r.key).collect::<BTreeSet<_>>().len() != d.generated.rows.len()
        || d.generated.columns.iter().any(|c| !c.width.is_finite() || c.width <= 0.0)
    {
        return Err(invalid(format!("{}: duplicate cell keys or invalid column widths", d.key.label())));
    }
    for cell in d.overrides.keys() {
        let Some((row, column)) = cell.split_once('\t') else {
            return Err(invalid("a cell is named by row and column"));
        };
        // A cell whose row is no longer generated is kept (orphaned) and reported.
        if !d.generated.columns.iter().any(|c| c.key == column) {
            return Err(invalid(format!("{}: no column {column} for {row}", d.key.label())));
        }
    }
    Ok(())
}

/// Built-in translations of the fixed labels generated documents print (English → `de`,
/// `fr`, `it`). A project's own label texts take precedence; anything else stays English.
const LABELS: &[(&str, &str, &str, &str)] = &[
    ("Cover", "Deckblatt", "Page de garde", "Copertina"),
    ("Table of contents", "Inhaltsverzeichnis", "Table des matières", "Indice"),
    ("Bill of materials", "Stückliste", "Nomenclature", "Distinta materiali"),
    ("Terminal strip", "Klemmenleiste", "Bornier", "Morsettiera"),
    ("Cable list", "Kabelliste", "Liste des câbles", "Elenco cavi"),
    ("PLC I/O list", "SPS-E/A-Liste", "Liste des E/S API", "Elenco I/O PLC"),
    ("Symbol legend", "Symbollegende", "Légende des symboles", "Legenda simboli"),
    ("Engineering change report", "Änderungsbericht", "Rapport de modification", "Rapporto modifiche"),
    ("Documentation consistency report", "Konsistenzbericht", "Rapport de cohérence", "Rapporto di coerenza"),
    ("Page", "Seite", "Page", "Pagina"),
    ("Description", "Beschreibung", "Description", "Descrizione"),
    ("Kind", "Art", "Type", "Tipo"),
    ("Item", "Pos.", "Pos.", "Pos."),
    ("Quantity", "Menge", "Quantité", "Quantità"),
    ("Order number", "Bestellnummer", "Référence", "Codice ordine"),
    ("Manufacturer", "Hersteller", "Fabricant", "Costruttore"),
    ("Code", "Code", "Code", "Codice"),
    ("Devices", "Betriebsmittel", "Équipements", "Apparecchi"),
    ("Pages", "Seiten", "Pages", "Pagine"),
    ("Terminal", "Klemme", "Borne", "Morsetto"),
    ("Inside", "Innen", "Intérieur", "Interno"),
    ("Outside", "Außen", "Extérieur", "Esterno"),
    ("Potential", "Potenzial", "Potentiel", "Potenziale"),
    ("Bridge", "Brücke", "Pont", "Ponte"),
    ("Drawn at", "Gezeichnet", "Dessiné en", "Disegnato in"),
    ("Cable", "Kabel", "Câble", "Cavo"),
    ("Type", "Typ", "Type", "Tipo"),
    ("Cores", "Adern", "Conducteurs", "Conduttori"),
    ("Shielded", "Geschirmt", "Blindé", "Schermato"),
    ("Core", "Ader", "Conducteur", "Conduttore"),
    ("Wire", "Draht", "Fil", "Filo"),
    ("From", "Von", "De", "Da"),
    ("To", "Nach", "À", "A"),
    ("Card", "Karte", "Carte", "Scheda"),
    ("Channel", "Kanal", "Voie", "Canale"),
    ("Address", "Adresse", "Adresse", "Indirizzo"),
    ("Symbol", "Symbol", "Symbole", "Simbolo"),
    ("Comment", "Kommentar", "Commentaire", "Commento"),
    ("Wired to", "Verdrahtet mit", "Câblé à", "Collegato a"),
    ("Status", "Status", "État", "Stato"),
    ("Count", "Anzahl", "Nombre", "Numero"),
    ("Change", "Änderung", "Modification", "Modifica"),
    ("What", "Was", "Objet", "Oggetto"),
    ("Section", "Abschnitt", "Section", "Sezione"),
    ("Finding", "Befund", "Constat", "Rilievo"),
    ("Severity", "Schwere", "Gravité", "Gravità"),
    ("Field", "Feld", "Champ", "Campo"),
    ("Value", "Wert", "Valeur", "Valore"),
    ("Sheet", "Blatt", "Feuille", "Foglio"),
    ("of", "von", "sur", "di"),
    ("Continued on page", "Fortsetzung auf Seite", "Suite page", "Continua a pagina"),
    ("Continued from page", "Fortsetzung von Seite", "Suite de la page", "Continua da pagina"),
    ("used", "belegt", "utilisée", "usato"),
    ("reserved", "reserviert", "réservée", "riservato"),
    ("to be selected", "auszuwählen", "à sélectionner", "da selezionare"),
];

fn builtin(lang: &str, english: &str) -> Option<&'static str> {
    let row = LABELS.iter().find(|r| r.0 == english)?;
    match lang {
        "en" => Some(row.0),
        "de" => Some(row.1),
        "fr" => Some(row.2),
        "it" => Some(row.3),
        _ => None,
    }
}

impl Project {
    /// A fixed label in the printed language(s): built in or the project's own, deterministic.
    /// A label with no second-language text prints in the primary language alone.
    pub fn doc_label(&self, english: &str) -> String {
        let l = &self.documentation.settings.languages;
        let primary = builtin(&l.primary, english).unwrap_or(english).to_owned();
        let second = self
            .documentation
            .settings
            .labels
            .get(english)
            .map(String::as_str)
            .or_else(|| (!l.secondary.is_empty()).then(|| builtin(&l.secondary, english)).flatten())
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        match (l.print, second) {
            (Print::Primary, _) | (_, None) => primary,
            (Print::Secondary, Some(t)) => t,
            (Print::Both, Some(t)) if t == primary => primary,
            (Print::Both, Some(t)) => format!("{primary} / {t}"),
        }
    }

    /// A descriptive text in the printed language(s): the text as entered (primary) and its
    /// second-language translation. A missing translation prints the primary text (and is
    /// listed by the consistency report); identifiers are never passed through here.
    pub fn doc_text(&self, key: TranslationKey, primary: &str) -> String {
        let l = &self.documentation.settings.languages;
        let t = self.documentation.translations.get(&key).filter(|t| !t.is_empty());
        match (l.print, t) {
            (Print::Primary, _) | (_, None) => primary.to_owned(),
            (Print::Secondary, Some(t)) => t.clone(),
            (Print::Both, Some(t)) if primary.is_empty() => t.clone(),
            (Print::Both, Some(t)) => format!("{primary} / {t}"),
        }
    }

    /// Descriptive texts with no second-language translation while a second language is
    /// printed: what the consistency report lists.
    pub fn missing_translations(&self) -> Vec<(TranslationKey, String)> {
        let l = &self.documentation.settings.languages;
        if l.print == Print::Primary || l.secondary.is_empty() {
            return Vec::new();
        }
        let has = |k: &TranslationKey| self.documentation.translations.get(k).is_some_and(|t| !t.is_empty());
        let mut out = Vec::new();
        for d in self.devices.values().filter(|d| !d.description.is_empty()) {
            let k = TranslationKey::Device(d.id);
            if !has(&k) {
                out.push((k, self.full_designation(d.id)));
            }
        }
        for t in self.terminals.values() {
            if let Some(c) = t.channel.as_ref().filter(|c| !c.comment.is_empty()) {
                let k = TranslationKey::Channel(t.id);
                if !has(&k) {
                    out.push((k, c.address.clone()));
                }
            }
        }
        out
    }
}

/// What the generator produced for one document sheet, in document order.
#[derive(Clone, Debug, PartialEq)]
pub struct Produced {
    pub key: DocKey,
    pub content: Content,
}

/// Which documents a regeneration may touch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    /// Only these kinds (all when empty).
    pub kinds: BTreeSet<DocKind>,
    /// Only this scope within them (a terminal strip's tag).
    pub only: Option<String>,
}

impl Scope {
    pub fn all() -> Scope {
        Scope::default()
    }
    pub fn covers(&self, key: &DocKey) -> bool {
        (self.kinds.is_empty() || self.kinds.contains(&key.kind)) && self.only.as_ref().is_none_or(|s| *s == key.scope)
    }
}

/// A regeneration plan: one command batch and what it does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub commands: Vec<Command>,
    pub added: Vec<DocKey>,
    pub updated: Vec<DocKey>,
    pub removed: Vec<DocKey>,
    /// Conflicts, orphans and deletion overrides, for the person to read.
    pub notes: Vec<String>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// The page a new document sheet goes after (`None`: before every page).
fn placement(p: &Project, key: &DocKey) -> Option<Option<PageId>> {
    let docs = |kinds: &dyn Fn(DocKind) -> bool| {
        p.pages_in_order()
            .into_iter()
            .filter(|page| p.documentation.pages.get(&page.id).is_some_and(|d| kinds(d.key.kind)))
            .filter(|page| p.documentation.pages.get(&page.id).is_some_and(|d| d.key <= *key))
            .map(|page| page.id)
            .last()
    };
    if key.kind.front() {
        // After the last front-matter sheet before it, otherwise before every page.
        return Some(docs(&|k: DocKind| k.front()));
    }
    if let Some(prev) = docs(&|k: DocKind| !k.front()) {
        return Some(Some(prev));
    }
    let last_other = p
        .pages_in_order()
        .into_iter()
        .rev()
        .find(|page| !p.documentation.pages.contains_key(&page.id))
        .map(|page| page.id);
    match last_other {
        Some(id) => Some(Some(id)),
        // Only front matter so far.
        None => Some(docs(&|k: DocKind| k.front())),
    }
}

fn page_name(p: &Project, after: Option<PageId>, first_set: bool) -> String {
    match after {
        // After a documentation page: its suffix series (`D4a`), so no other name changes.
        Some(id) if !first_set && p.documentation.pages.contains_key(&id) => {
            let prev = p.pages.get(&id).map_or("D", |page| page.name.as_str());
            // `D3` → `D3a`, `D3a` → `D3b`: the root's letters series, skipping taken names.
            let root = prev.trim_end_matches(|c: char| c.is_ascii_lowercase());
            let start = prev.len() - root.len();
            let first = prev[root.len()..].chars().next().filter(|_| start > 0).map_or(b'a', |c| c as u8 + 1);
            (first..=b'z')
                .map(|c| format!("{root}{}", c as char))
                .find(|n| {
                    !p.pages.values().any(|page| page.name == *n)
                        && p.available(&crate::Identifier::Page { name: n.clone() })
                })
                .unwrap_or_else(|| p.generated_page_name(Some(id)))
        }
        // The first set, or a document with no documentation page before it: `D1`, `D2`...
        _ => (1u32..)
            .map(|n| format!("D{n}"))
            .find(|n| {
                !p.pages.values().any(|page| page.name == *n)
                    && p.available(&crate::Identifier::Page { name: n.clone() })
            })
            .unwrap_or_default(),
    }
}

/// Insert a page before every other page: a sort key below the first page's, or (when there
/// is no room) as few new keys as needed.
fn insert_first(p: &Project, mut page: Page) -> Vec<Command> {
    let order = p.pages_in_order();
    match order.first() {
        None => {
            page.order = crate::PAGE_STEP;
            vec![Command::AddPage(page)]
        }
        Some(first) if first.order > 1 => {
            page.order = first.order / 2;
            vec![Command::AddPage(page)]
        }
        Some(_) => {
            let id = page.id;
            let mut ids: Vec<PageId> = order.iter().map(|p| p.id).collect();
            ids.insert(0, id);
            vec![Command::AddPage(page), Command::ReorderPages(ids)]
        }
    }
}

/// Plan a regeneration of the documents in `scope` from what the generator produced now.
/// Runs on a scratch copy, so the plan is exactly what applying it does.
pub fn plan(project: &Project, produced: &[Produced], scope: &Scope) -> Result<Plan, ModelError> {
    let mut scratch = project.clone();
    let mut plan = Plan::default();
    let push = |scratch: &mut Project, plan: &mut Plan, cmd: Command| -> Result<(), ModelError> {
        scratch.apply(cmd.clone())?;
        plan.commands.push(cmd);
        Ok(())
    };
    let mut seen = BTreeSet::new();
    let first_set = project.documentation.pages.is_empty();
    for item in produced.iter().filter(|i| scope.covers(&i.key)) {
        if !seen.insert(item.key.clone()) {
            return Err(invalid(format!("{} produced twice", item.key.label())));
        }
        if project.documentation.suppressed.contains(&item.key) {
            plan.notes.push(format!("{} was deleted by a person: not recreated", item.key.label()));
            continue;
        }
        match project.documentation.page_of(&item.key) {
            Some(page) => {
                let current = &project.documentation.pages[&page];
                let base = &current.generated;
                let theirs = &item.content;
                if base == theirs {
                    continue;
                }
                let name = &project.pages[&page].name;
                for (cell, value) in &current.overrides {
                    let Some((row, column)) = cell.split_once('\t') else { continue };
                    match (base.cell(row, column), theirs.cell(row, column)) {
                        (_, None) => plan.notes.push(format!(
                            "page {name}: {row}/{column} overridden by a person, no longer generated: kept, orphaned"
                        )),
                        (b, Some(t)) if b != Some(t) && t != value => plan.notes.push(format!(
                            "page {name}: {row}/{column} kept as a person wrote it (\"{value}\"); the generator now proposes \"{t}\""
                        )),
                        _ => {}
                    }
                }
                let mut overrides = current.overrides.clone();
                // Overrides whose column is gone can't be kept on the page.
                overrides.retain(|cell, value| {
                    let column = cell.split_once('\t').map(|(_, c)| c).unwrap_or_default();
                    let keep = theirs.columns.iter().any(|c| c.key == column);
                    if !keep {
                        plan.notes.push(format!(
                            "page {name}: override \"{value}\" dropped: its column is no longer generated"
                        ));
                    }
                    keep
                });
                let doc = DocPage { key: item.key.clone(), generated: theirs.clone(), overrides };
                push(&mut scratch, &mut plan, Command::PutDocumentPage { page, document: Some(Box::new(doc)) })?;
                let shown = &project.pages[&page];
                if shown.description != theirs.title {
                    if shown.description == base.title {
                        push(
                            &mut scratch,
                            &mut plan,
                            Command::DescribePage { id: page, description: theirs.title.clone() },
                        )?;
                    } else {
                        plan.notes.push(format!(
                            "page {name}: title kept as a person wrote it; the generator now proposes \"{}\"",
                            theirs.title
                        ));
                    }
                }
                if shown.subtitle != theirs.subtitle && shown.subtitle == base.subtitle {
                    push(
                        &mut scratch,
                        &mut plan,
                        Command::SetPageSubtitle { id: page, subtitle: theirs.subtitle.clone() },
                    )?;
                }
                plan.updated.push(item.key.clone());
            }
            None => {
                let id = item.key.page_id();
                if scratch.pages.contains_key(&id) {
                    return Err(invalid(format!("{}: its page id is taken", item.key.label())));
                }
                let after = placement(&scratch, &item.key).flatten();
                let mut page = Page::new("", 0);
                page.id = id;
                page.description = item.content.title.clone();
                page.subtitle = item.content.subtitle.clone();
                page.name = page_name(&scratch, after, first_set);
                let cmds = match (item.key.kind.front(), after) {
                    (true, None) => insert_first(&scratch, page),
                    (_, after) => scratch.insert_page(after.or_else(|| last_page(&scratch)), page),
                };
                for cmd in cmds {
                    push(&mut scratch, &mut plan, cmd)?;
                }
                let doc =
                    DocPage { key: item.key.clone(), generated: item.content.clone(), overrides: BTreeMap::new() };
                push(&mut scratch, &mut plan, Command::PutDocumentPage { page: id, document: Some(Box::new(doc)) })?;
                plan.added.push(item.key.clone());
            }
        }
    }
    for (page, d) in &project.documentation.pages {
        if !scope.covers(&d.key) || seen.contains(&d.key) {
            continue;
        }
        let shown = &project.pages[page];
        if d.overrides.is_empty() && shown.description == d.generated.title && shown.subtitle == d.generated.subtitle {
            push(&mut scratch, &mut plan, Command::PutDocumentPage { page: *page, document: None })?;
            push(&mut scratch, &mut plan, Command::RemovePage(*page))?;
            plan.removed.push(d.key.clone());
        } else {
            plan.notes.push(format!(
                "page {}: {} is no longer generated but a person changed it: kept, orphaned",
                shown.name,
                d.key.label()
            ));
        }
    }
    Ok(plan)
}

fn last_page(p: &Project) -> Option<PageId> {
    p.pages_in_order().last().map(|page| page.id)
}

/// The commands that delete a documentation page as a person: the page goes, and its document
/// sheet is suppressed so regeneration never brings it back until lifted.
pub fn delete_page(p: &Project, page: PageId) -> Result<Vec<Command>, ModelError> {
    let d = p.documentation.pages.get(&page).ok_or_else(|| invalid("not a documentation page"))?;
    let mut cmds = vec![Command::PutDocumentPage { page, document: None }, Command::RemovePage(page)];
    if !p.documentation.suppressed.contains(&d.key) {
        cmds.push(Command::SuppressDocument { key: d.key.clone(), suppressed: true });
    }
    Ok(cmds)
}

/// Rows a table sheet holds on `sheet` (the frame less the column band, the heading, the
/// header row, the notes and the title block), at [`ROW_HEIGHT`].
pub fn rows_per_sheet(sheet: &crate::Sheet) -> usize {
    use crate::sheet::{COLUMN_BAND, TITLE_BLOCK_HEIGHT};
    let (lo, hi) = sheet.frame();
    let usable =
        (hi.y - lo.y) - COLUMN_BAND - TITLE_BLOCK_HEIGHT - HEADING_HEIGHT - ROW_HEIGHT - NOTES_HEIGHT - 2.0 * MARGIN;
    ((usable / ROW_HEIGHT).floor() as usize).max(5)
}

/// Table geometry shared by pagination and rendering, in mm.
pub const ROW_HEIGHT: f64 = 5.0;
pub const HEADING_HEIGHT: f64 = 12.0;
pub const NOTES_HEIGHT: f64 = 15.0;
pub const MARGIN: f64 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn content(title: &str, rows: &[(&str, &str)]) -> Content {
        Content {
            title: title.into(),
            subtitle: String::new(),
            heading: title.into(),
            columns: vec![
                Column { key: "a".into(), label: "A".into(), width: 1.0, pages: false },
                Column { key: "b".into(), label: "B".into(), width: 2.0, pages: false },
            ],
            rows: rows.iter().map(|(k, v)| Row { key: (*k).into(), cells: vec![(*k).into(), (*v).into()] }).collect(),
            notes: Vec::new(),
            sheets: 1,
        }
    }

    fn sample() -> Project {
        crate::sample::start_circuit().unwrap()
    }

    #[test]
    fn generation_is_placed_named_stable_and_repeatable() {
        let mut p = sample();
        let before: Vec<(PageId, Page)> = p.pages.iter().map(|(id, page)| (*id, page.clone())).collect();
        let produced = vec![
            Produced { key: DocKey::new(DocKind::Cover, "", 1), content: content("Cover", &[("x", "1")]) },
            Produced {
                key: DocKey::new(DocKind::Bom, "", 1),
                content: Content { sheets: 2, ..content("Bill of materials", &[("p", "2")]) },
            },
            Produced {
                key: DocKey::new(DocKind::Bom, "", 2),
                content: Content { sheets: 2, ..content("Bill of materials", &[("q", "3")]) },
            },
        ];
        let plan1 = plan(&p, &produced, &Scope::all()).unwrap();
        assert_eq!(plan1.added.len(), 3);
        p.apply(Command::Batch(plan1.commands)).unwrap();
        // Other pages keep name, titles and relative order; only the internal sort key may be
        // respaced when there is no room before the first page (ReorderPages).
        let ranks = |p: &Project| -> Vec<PageId> {
            p.pages_in_order().iter().map(|page| page.id).filter(|id| before.iter().any(|(b, _)| b == id)).collect()
        };
        let mut sorted = before.clone();
        sorted.sort_by_key(|(_, page)| page.order);
        assert_eq!(ranks(&p), sorted.iter().map(|(id, _)| *id).collect::<Vec<_>>(), "no other page reordered");
        for (id, page) in &before {
            assert_eq!(
                Page { order: 0, ..p.pages[id].clone() },
                Page { order: 0, ..page.clone() },
                "no other page renamed"
            );
        }
        let names: Vec<&str> = p.pages_in_order().iter().map(|page| page.name.as_str()).collect();
        assert_eq!(names.first(), Some(&"D1"), "{names:?}");
        assert_eq!(&names[names.len() - 2..], ["D2", "D3"]);
        assert_eq!(p.pages[&DocKey::new(DocKind::Cover, "", 1).page_id()].description, "Cover");
        // Repeated generation with unchanged inputs: an empty plan.
        assert!(plan(&p, &produced, &Scope::all()).unwrap().is_empty());
        // A new strip document goes after the last documentation page, with a suffix name.
        let mut more = produced.clone();
        more.push(Produced {
            key: DocKey::new(DocKind::Terminals, "-X9", 1),
            content: content("Terminal strip -X9", &[]),
        });
        let plan2 = plan(&p, &more, &Scope::all()).unwrap();
        assert_eq!(plan2.added, [DocKey::new(DocKind::Terminals, "-X9", 1)]);
        p.apply(Command::Batch(plan2.commands)).unwrap();
        let names: Vec<String> =
            p.pages_in_order().iter().map(|page| format!("{}:{}", page.name, page.order)).collect();
        assert_eq!(p.pages_in_order().last().unwrap().name, "D3a", "{names:?}");
        p.validate_documentation().unwrap();
    }

    #[test]
    fn native_cad_cannot_bypass_generated_document_page_ownership() {
        use crate::cad::{Annotation, AnnotationId, Shape, Style};
        let mut p = sample();
        let key = DocKey::new(DocKind::Cover, "", 1);
        let produced = vec![Produced { key: key.clone(), content: content("Cover", &[]) }];
        let commands = plan(&p, &produced, &Scope::all()).unwrap().commands;
        p.apply(Command::Batch(commands)).unwrap();
        let page = key.page_id();
        let document = p.documentation.pages[&page].clone();
        let annotation = Annotation {
            id: AnnotationId::from_u128(123),
            page,
            shape: Shape::Line { a: crate::Point::ZERO, b: crate::Point::new(1.0, 0.0) },
            style: Style::default(),
            order: 0,
        };
        let before = p.clone();
        assert!(p.apply(Command::AddAnnotation(Box::new(annotation.clone()))).is_err());
        assert_eq!(p, before);
        p.apply(Command::PutDocumentPage { page, document: None }).unwrap();
        p.apply(Command::AddAnnotation(Box::new(annotation))).unwrap();
        let before = p.clone();
        assert!(p.apply(Command::PutDocumentPage { page, document: Some(Box::new(document)) }).is_err());
        assert_eq!(p, before);
    }

    #[test]
    fn overrides_titles_orphans_and_deletions_follow_the_three_way_rules() {
        let mut p = sample();
        let key = DocKey::new(DocKind::Bom, "", 1);
        let produced =
            vec![Produced { key: key.clone(), content: content("Bill of materials", &[("p", "2"), ("q", "3")]) }];
        let first = plan(&p, &produced, &Scope::all()).unwrap();
        p.apply(Command::Batch(first.commands)).unwrap();
        let page = key.page_id();
        p.apply(Command::SetDocumentCell { page, cell: cell_key("p", "b"), text: Some("hand".into()) }).unwrap();
        p.apply(Command::DescribePage { id: page, description: "Parts".into() }).unwrap();
        assert!(p.apply(Command::SetDocumentCell { page, cell: cell_key("zz", "b"), text: Some("x".into()) }).is_err());
        // The generator changes p's value and the title: both kept and listed.
        let mut changed = produced.clone();
        changed[0].content = content("Bill of materials (rev)", &[("p", "20"), ("q", "3")]);
        let plan2 = plan(&p, &changed, &Scope::all()).unwrap();
        assert_eq!(plan2.updated, std::slice::from_ref(&key));
        assert!(plan2.notes.iter().any(|n| n.contains("p/b kept")), "{:?}", plan2.notes);
        assert!(plan2.notes.iter().any(|n| n.contains("title kept")), "{:?}", plan2.notes);
        p.apply(Command::Batch(plan2.commands)).unwrap();
        assert_eq!(p.documentation.pages[&page].shown("p", "b").as_deref(), Some("hand"));
        assert_eq!(p.pages[&page].description, "Parts");
        // No longer produced but changed by a person: kept, orphaned.
        let plan3 = plan(&p, &[], &Scope::all()).unwrap();
        assert!(plan3.removed.is_empty() && plan3.notes.iter().any(|n| n.contains("orphaned")));
        // Deleted by a person: not recreated.
        let del = delete_page(&p, page).unwrap();
        p.apply(Command::Batch(del)).unwrap();
        let plan4 = plan(&p, &changed, &Scope::all()).unwrap();
        assert!(plan4.is_empty() && plan4.notes.iter().any(|n| n.contains("deleted by a person")));
        // Lifted, it comes back with its id.
        p.apply(Command::SuppressDocument { key: key.clone(), suppressed: false }).unwrap();
        let plan5 = plan(&p, &changed, &Scope::all()).unwrap();
        assert_eq!(plan5.added, [key]);
    }

    #[test]
    fn documentation_commands_are_validated_and_invertible() {
        let mut p = sample();
        let before = p.clone();
        let schematic = *p.pages.keys().next().unwrap();
        let doc = DocPage {
            key: DocKey::new(DocKind::Legend, "", 1),
            generated: content("Legend", &[]),
            overrides: BTreeMap::new(),
        };
        assert!(
            p.apply(Command::PutDocumentPage { page: schematic, document: Some(Box::new(doc.clone())) }).is_err(),
            "a page with drawings never becomes a documentation page"
        );
        let device = *p.devices.keys().next().unwrap();
        let inverse = p
            .apply(Command::SetTranslation { key: TranslationKey::Device(device), text: Some("Motorschütz".into()) })
            .unwrap();
        assert_eq!(p.netlist(), before.netlist(), "connectivity untouched");
        p.apply(inverse).unwrap();
        assert_eq!(p, before);
        assert!(
            p.apply(Command::SetTranslation { key: TranslationKey::Device(DeviceId::new()), text: Some("x".into()) })
                .is_err()
        );
        let mut s = Settings::default();
        s.languages.print = Print::Secondary;
        assert!(p.apply(Command::SetDocumentationSettings(Box::new(s.clone()))).is_err());
        s.languages.secondary = "de".into();
        p.apply(Command::SetDocumentationSettings(Box::new(s))).unwrap();
        let key: TranslationKey = format!("device:{}", device.0).parse().unwrap();
        assert_eq!(key, TranslationKey::Device(device));
    }
}
