//! A whole editing session as the UI sees it: the editor, the viewport, the project folder,
//! input in screen pixels, and the decisions around it (open, new, close, unsaved changes).
//! The UI only forwards [`UiEvent`]s, paints the [`Frame`] it gets back, and shows the
//! [`Frame::prompt`] when there is one. Both types are serialisable, for a future MCP server.

use crate::view::Viewport;
use crate::{Editor, Key, Overlay, Primitive, Selected, Tool};
use ecad_model::{DeviceId, Page, PageId, Part, PartRef, Point, ProductId, Project, Role, SymbolId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Hit tolerance in screen pixels; converted to millimetres at the current zoom.
const HIT_PX: f64 = 7.0;
/// Margin around the page when fitting it to the window.
const FIT_MARGIN_PX: f64 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Primary,
    /// Middle button drags pan the view.
    Middle,
}

/// The answer to an unsaved-changes prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Save,
    Discard,
    Cancel,
}

/// Input from the UI, in screen pixels relative to the canvas's top-left corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiEvent {
    Resize {
        width: f64,
        height: f64,
    },
    PointerMove {
        x: f64,
        y: f64,
    },
    /// Right-click target selection, without the side effects of a primary click.
    SelectSchematicContext {
        x: f64,
        y: f64,
    },
    SelectMachineContext {
        x: f64,
        y: f64,
    },
    EditMotorNameplate {
        device: DeviceId,
        revision: u64,
        nameplate: ecad_model::motor_ratings::MotorNameplate,
    },
    EditMachineBlock {
        item: ecad_model::PanelItemId,
        revision: u64,
        name: String,
        tag: String,
        size: Option<ecad_model::panel::MachineBlockSize>,
    },
    PointerDown {
        x: f64,
        y: f64,
        button: Button,
    },
    PointerUp {
        x: f64,
        y: f64,
        button: Button,
    },
    /// Mouse wheel: positive `delta` zooms in.
    Wheel {
        x: f64,
        y: f64,
        delta: f64,
    },
    Key {
        key: KeyName,
    },
    /// `select`, `wire`, or a symbol id to place.
    Tool {
        tool: String,
    },
    /// Destination for ordinary new-device placement. An empty designation selects the root.
    PlacementSection {
        designation: String,
    },
    /// New tag for the selected symbol's device.
    Rename {
        tag: String,
    },
    /// New description for the selected symbol's device.
    Describe {
        text: String,
    },
    /// The selected box's label.
    LabelBox {
        text: String,
    },
    /// The selected wire's cross-section, colour, and cable (by tag, empty for none) and core.
    WireSpec {
        cross_section: String,
        colour: String,
        cable: String,
        core: String,
    },
    /// A new cable.
    AddCable {
        tag: String,
        kind: String,
        cores: u32,
        shielded: bool,
        #[serde(default)]
        core_size: Option<String>,
    },
    UpdateCable {
        id: ecad_model::CableId,
        tag: String,
        kind: String,
        cores: u32,
        shielded: bool,
        #[serde(default)]
        core_size: Option<String>,
    },
    /// Remove a cable no wire runs in.
    RemoveCable {
        id: ecad_model::CableId,
    },
    /// New number for the selected wire; blank clears it.
    NumberWire {
        number: String,
    },
    Save,
    Fit,
    /// Open the project in this folder (asks first when there are unsaved changes).
    Open {
        path: PathBuf,
    },
    /// Create an empty project in this folder and open it.
    New {
        path: PathBuf,
    },
    /// The window wants to close (asks first when there are unsaved changes).
    CloseRequested,
    /// The answer to [`Frame::prompt`].
    Confirm {
        choice: Choice,
    },
    /// Show this page.
    ShowPage {
        id: PageId,
    },
    /// A layout edit (M15) named as the registry names it (`place_on_layout`, `move_layout_item`,
    /// `set_cable_route` …); `place_unplaced` is previewed and confirmed with
    /// [`UiEvent::ConfirmStructureChange`].
    LayoutOp {
        op: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// Create and open a machine layout for equipment planning.
    AddMachineOverview,
    /// Add a row before anything is drawn.
    AddEquipmentRow {
        kind: ecad_model::requirements::RequirementKind,
        description: String,
        quantity: u32,
        section: Option<ecad_model::SectionId>,
    },
    AddFieldEquipmentRow {
        field: ecad_model::requirements::field_devices::FieldDevice,
        description: String,
        quantity: u32,
        section: Option<ecad_model::SectionId>,
    },
    /// Edit only the basic cells, preserving parameters, provenance and links.
    EditEquipmentRow {
        id: ecad_model::requirements::RequirementId,
        description: String,
        quantity: u32,
    },
    /// Arm one placement on the current machine layout.
    PlanEquipment {
        source: EquipmentSource,
    },
    /// Start a planning-only path on the current machine layout.
    PlanCablePath,
    OpenMachineWorkspace,
    MachineWorkspace {
        enabled: bool,
    },
    MachineWiring {
        enabled: bool,
    },
    MachineAddStrip {
        block: ecad_model::PanelItemId,
        tag: String,
        first_terminal: String,
    },
    MachineAddTerminal {
        device: DeviceId,
        designation: String,
    },
    MachineAddPins {
        device: DeviceId,
        labels: Vec<String>,
    },
    MachineRenameStrip {
        device: DeviceId,
        tag: String,
    },
    MachineRenameTerminal {
        id: ecad_model::TerminalId,
        designation: String,
    },
    MachineContextWireFrom {
        block: ecad_model::PanelItemId,
        pin: ecad_model::TerminalId,
    },
    MachineWireFrom {
        id: ecad_model::TerminalId,
    },
    MachineCancelWire,
    MachineConnectWire {
        to: ecad_model::TerminalId,
        number: String,
        cable: Option<ecad_model::CableId>,
        core: String,
        #[serde(default)]
        cross_section: Option<String>,
    },
    MachineEditWire {
        id: ecad_model::ConnectionId,
        number: String,
        cable: Option<ecad_model::CableId>,
        core: String,
        #[serde(default)]
        cross_section: Option<String>,
    },
    MachineRemoveWire {
        id: ecad_model::ConnectionId,
    },
    ToggleMachineZone {
        section: ecad_model::SectionId,
    },
    ExportMachineArea {
        path: PathBuf,
    },
    CenterMachineWorkspace {
        at: Point,
    },
    FocusMachineBlock {
        item: ecad_model::PanelItemId,
    },
    SelectPlannedCablePath {
        id: ecad_model::PlannedPathId,
    },
    EditPlannedCableSpec {
        id: ecad_model::PlannedPathId,
        spec: ecad_model::PlannedCableSpec,
    },
    SetMachineBlockSymbol {
        item: ecad_model::PanelItemId,
        symbol: Option<SymbolId>,
    },
    RemovePlannedCablePath {
        id: ecad_model::PlannedPathId,
    },
    /// A native CAD edit (C0) named as the registry names it (`put_cad_layer`,
    /// `add_annotation`, `transform_annotations` …): one undo step.
    CadOp {
        op: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// The CAD tools' settings (C1): snaps, ortho, active layer, text, hatch, dimension and
    /// block defaults, the image file chosen to place.
    CadSettings {
        settings: crate::cad::Settings,
    },
    /// A typed coordinate or value for the active CAD tool: `x;y`, `@dx;dy`,
    /// `@distance<angle`, or a number (a distance, radius, angle or factor).
    CadInput {
        text: String,
    },
    /// Open the symbol editor (C2): `mode` edit (`symbol`), new (an empty symbol called `id`)
    /// or duplicate (`symbol` copied as `id`). The project is out of reach until saved or
    /// cancelled.
    OpenSymbolEditor {
        #[serde(default)]
        symbol: String,
        mode: String,
        #[serde(default)]
        id: String,
    },
    /// Open the component geometry editor (C2) on a product.
    OpenComponentEditor {
        product: String,
    },
    /// Import a DXF or SVG file into the open editor, read in the contained worker; `scale` is
    /// a factor on the units as read (needed when they are unknown); `layers` maps source layers to
    /// the editor's layers by name (others land on new layers).
    WorkspaceImport {
        file: String,
        #[serde(default)]
        scale: Option<f64>,
        /// Only read and report (digest, units, bounds, losses, what was disabled).
        #[serde(default)]
        preview: bool,
        #[serde(default)]
        layers: BTreeMap<String, String>,
    },
    /// The open editor's properties: a symbol's (description, tag prefix, role, bridges …) or a
    /// component's (mounting kind, depth, rotations, notes).
    WorkspaceMeta {
        record: serde_json::Value,
    },
    /// Add a named connection point whose wire leaves in `leaves`.
    WorkspaceAddPoint {
        name: String,
        x: f64,
        y: f64,
        leaves: ecad_model::Direction,
    },
    /// Make this point the origin (insertion point): everything moves, one undo step.
    WorkspaceSetOrigin {
        x: f64,
        y: f64,
    },
    /// Preview saving: a symbol change's impact, or what saving the component geometry does.
    WorkspacePreview {
        #[serde(default)]
        remap: BTreeMap<String, String>,
    },
    /// Save the open editor through the registry (`add_symbol_definition`, `update_symbol` with
    /// the previewed digest as `confirm`, `set_product_geometry` with `fields`): one undo step
    /// in the project.
    WorkspaceSave {
        #[serde(default)]
        remap: BTreeMap<String, String>,
        #[serde(default)]
        confirm: Option<String>,
        #[serde(default)]
        fields: bool,
    },
    /// Close the open editor without changing the project.
    WorkspaceCancel,
    /// Select these annotations on the shown page (empty: none).
    CadSelect {
        ids: Vec<uuid::Uuid>,
    },
    /// The keyboard modifiers held: shift adds to a CAD selection, the command key makes a
    /// drag copy.
    Modifiers {
        shift: bool,
        command: bool,
    },
    /// Open a functional module library folder (M16): its revisions become selectable.
    OpenModuleLibrary {
        path: PathBuf,
    },
    /// A functional module change (M16) named as the registry names it (`instantiate_module`,
    /// `update_module`, `remove_module`); `record.library` may name an entry of the open
    /// library by `name@revision`. Previewed, then confirmed with
    /// [`UiEvent::ConfirmStructureChange`].
    ModuleOp {
        op: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// Cross-probing (M15): show a device's place on its layout, selected.
    ShowOnLayout {
        device: ecad_model::DeviceId,
    },
    /// Cross-probing (M15): show a device's first schematic drawing, selected.
    ShowInSchematic {
        device: ecad_model::DeviceId,
    },
    /// Show the page of [`Frame::checks`]`[index]` and select what it points at.
    ShowCheck {
        index: usize,
    },
    /// Add a page after the current one and show it.
    AddPage,
    /// Delete the current page and everything on it (undoable).
    DeletePage,
    RenamePage {
        name: String,
    },
    DescribePage {
        text: String,
    },
    /// The current page title's second line (e.g. in a second language).
    SubtitlePage {
        text: String,
    },
    /// Apply the page number and both title lines in one undoable edit.
    ApplyPageDetails {
        page: PageId,
        name: String,
        description: String,
        subtitle: String,
    },
    /// The project name and title-block fields, as the project settings show them.
    ProjectInfo {
        name: String,
        info: ecad_model::ProjectInfo,
    },
    /// Make a black-box symbol (a box with named terminals) and pick it for placing.
    CreateBlackBox {
        spec: ecad_model::library::BlackBox,
    },
    /// How new tags and wire numbers are formed.
    WireLengths {
        settings: ecad_model::WireLengthSettings,
    },
    /// Put a DXF or DWG drawing behind the shown page, to redraw over. `units` overrides the
    /// file's own (or the millimetres assumed when it gives none).
    ImportUnderlay {
        path: PathBuf,
        #[serde(default)]
        units: Option<ecad_model::underlay::Units>,
    },
    /// Show or hide the shown page's underlay.
    ShowUnderlay {
        visible: bool,
    },
    /// Place the shown page's underlay: lower-left corner at `x`, `y` mm, `scale` mm per unit.
    PlaceUnderlay {
        x: f64,
        y: f64,
        scale: f64,
    },
    RemoveUnderlay,
    Naming {
        naming: ecad_model::Naming,
    },
    /// Preview an explicit global renumbering (S0): nothing changes until confirmed.
    PreviewRenumbering {
        scope: RenumberScope,
    },
    /// Read the proposals in the project folder again (AI0).
    RefreshProposals,
    /// Open a proposal in the review panel: its preview against the project as open.
    ReviewProposal {
        id: String,
    },
    CloseReview,
    /// Approve the proposal under review and apply it, as one transaction and one undo step.
    /// The separate confirmations it needs (safety impact, global operation) are given here.
    ApproveProposal {
        confirm_safety: bool,
        confirm_global: bool,
    },
    /// Approve the proposal under review for `ecad apply` (trusted automation's proposals).
    ApproveForCli {
        confirm_safety: bool,
        confirm_global: bool,
    },
    RejectProposal,
    /// Accept changes made outside Electric Studio as a new revision (D43).
    AcceptOutsideChanges {
        acknowledge_incomplete: bool,
    },
    /// Put the last committed files back.
    RestoreCommitted,
    /// Verify the folder against its committed manifest, in the background.
    VerifyProject,
    CancelTask,
    /// Run the shared release validation.
    ReleaseCheck,
    /// Read the folder's engineering states again (S1).
    RefreshLifecycle,
    /// Open the one modification package: title and reason, one step (D40).
    OpenPackage {
        title: String,
        #[serde(default)]
        reason: String,
    },
    /// A draft baseline of the saved project, optionally with its documents issued.
    CreateBaseline {
        #[serde(default)]
        name: String,
        #[serde(default)]
        issue: bool,
    },
    /// Review the open package's comparison with its base, for approval.
    ReviewPackage,
    /// Review a release (the shared gate, what it releases).
    ReviewRelease {
        #[serde(default)]
        name: String,
    },
    /// Review installation of a released baseline with commissioning deviations (a JSON array
    /// of `{"op", "args"}`; empty for none).
    ReviewInstallation {
        baseline: String,
        #[serde(default)]
        deviations: String,
        #[serde(default)]
        name: String,
    },
    /// Review cancelling the open package (an explicit global operation).
    ReviewCancelPackage,
    /// Review reopening a cancelled or released package: its conflicts and changes.
    ReviewReopenPackage {
        package: String,
    },
    /// Work out the documentation set's state (M14): current, stale, missing, orphaned.
    RefreshDocumentation,
    /// Preview generating or regenerating the documentation set (comma-separated kinds, a
    /// terminal strip; empty for everything). Confirm with [`UiEvent::ConfirmStructureChange`].
    GenerateDocumentation {
        #[serde(default)]
        kinds: String,
        #[serde(default)]
        strip: String,
    },
    /// A documentation edit named as the registry names it (`set_documentation_language`,
    /// `set_translation`, `set_document_cell`, `remove_document_page`, `restore_document`).
    Documentation {
        op: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// Export the working documentation (a draft) to a folder.
    ExportDocumentation {
        dir: PathBuf,
    },
    /// List a baseline's issued documents, or write them to `dir` exactly as issued.
    IssuedDocuments {
        baseline: String,
        #[serde(default)]
        dir: Option<PathBuf>,
    },
    /// Confirm the engineering-state review waiting (approve, release, install, cancel, reopen).
    ConfirmLifecycle,
    DismissLifecycle,
    /// The change report against a baseline.
    ShowChangeReport {
        since: String,
    },
    /// Archive the saved project into one file, outside the project folder.
    ArchiveProject {
        file: String,
    },
    /// Restore an archive into a new folder, verified before it is put in place.
    RestoreArchive {
        file: String,
        folder: String,
    },
    /// Verify every object the project and its baselines need; `repair` quarantines damaged ones.
    VerifyObjects {
        #[serde(default)]
        repair: bool,
    },
    /// Set the project's automation scope (D42): which classes trusted automation may apply.
    SetAutomation {
        classes: Vec<ecad_model::policy::AutomationClass>,
    },
    /// Mark the selected device safety-related, or unmark it.
    SetSafetyRelated {
        related: bool,
    },
    /// A machine structure edit (M8), named as the registry names it (`add_section`,
    /// `rename_section`, `assign_device`, …) with its arguments. One that relabels devices, a
    /// proposal from tags and one that takes something out of safety are previewed first.
    Structure {
        op: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// Apply the structure edit being previewed, as one undo step.
    ConfirmStructureChange,
    CancelStructureChange,
    /// Preview schematic generation or regeneration for a circuit or standalone device.
    GenerateSchematic {
        target: SchematicTarget,
        regenerate: bool,
    },
    /// Apply the renumbering being previewed, as one undo step.
    ConfirmRenumbering,
    CancelRenumbering,
    /// Add a layout page with a mounting plate of this size (mm) after the current page.
    AddLayoutPage {
        width: f64,
        height: f64,
    },
    /// The current layout page's plate size, mm.
    PanelSize {
        width: f64,
        height: f64,
    },
    /// The selected rail's or duct's length, a duct's width and depth, and the part number.
    PanelItem {
        length: f64,
        width: f64,
        depth: f64,
        part: String,
    },
    /// Move the page's wires off each other and out of symbols where a nearby route is clear.
    TidyWires,
    /// Put the selected wire's middle run back halfway.
    StraightenWire,
    /// The sheet's columns (numbered from `first_column`, 0 or 1) and lettered rows (0: none).
    SheetGrid {
        columns: u32,
        first_column: u32,
        rows: u32,
    },
    /// Move the current page earlier (negative) or later (positive).
    MovePage {
        delta: i32,
    },
    /// Place one more contact of the selected symbol's device, drawn with this symbol.
    AddContact {
        symbol: String,
    },
    /// Make the selected symbol part of the device with this tag.
    AssignTo {
        tag: String,
    },
    /// Add a part to the catalogue.
    AddPart {
        part: Part,
    },
    /// Replace the catalogue entry with this part's id.
    UpdatePart {
        part: Part,
    },
    /// A part's size, as typed: `45 x 90` or `45 x 90 x 75` (mm), empty to clear.
    PartSize {
        product: ProductId,
        size: String,
    },
    /// A part's contact blocks, as typed: `13-14 21-22` or `11-12-14`.
    PartContacts {
        product: ProductId,
        contacts: String,
    },
    RemovePart {
        product: ProductId,
    },
    /// Import a product list (CSV or Excel) into the project's catalogue: previewed (matched by
    /// manufacturer and number, conflicts listed), applied when confirmed (M9).
    ImportParts {
        path: PathBuf,
    },
    /// Search the project's components libraries (M9).
    LibrarySearch {
        query: String,
    },
    /// A product operation of the registry (`take_product`, `refresh_product`,
    /// `replace_product`, `reconcile_terminal`, `verify_product`, `create_product`, …).
    /// Replacements, reconciliations, verifications and takes are previewed first.
    Product {
        op: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// Create a components library (M9, F09) and list it for the project.
    CreateLibrary {
        path: PathBuf,
        name: String,
    },
    /// A library product change, previewed (F09): `op` is `create` (create_product's
    /// arguments), `edit` (`product`, `field`, `value`) or `verify` (`product`, `fields`).
    LibraryProduct {
        library: String,
        op: String,
        #[serde(default)]
        args: serde_json::Value,
    },
    /// Import a list into a library with its source's saved profile, previewed (F09).
    LibraryImport {
        library: String,
        path: PathBuf,
        source: String,
    },
    /// Decide an import conflict (`<product id>/<field>`): keep the project's value
    /// (`project`) or take the list's (`incoming`).
    DecideImport {
        key: String,
        take_incoming: bool,
    },
    /// Apply the previewed product change or import, exactly as previewed, as one undo step;
    /// one that touches safety needs `confirm_safety`.
    ConfirmProductChange {
        #[serde(default)]
        confirm_safety: bool,
    },
    CancelProductChange,
    /// Take PLC symbols and comments from a TIA Portal tag table (.xlsx), by address.
    ImportTiaTags {
        path: PathBuf,
    },
    /// Give the selected symbol's device one of this part (or one more).
    AddDevicePart {
        product: ProductId,
    },
    RemoveDevicePart {
        product: ProductId,
    },
    SetDevicePartQuantity {
        product: ProductId,
        quantity: u32,
    },
    /// On a terminal strip, how a part counts: `terminal` once per terminal, `strip` once for
    /// the strip (end plates, brackets), or a terminal symbol's id once per terminal drawn with
    /// it (PE terminals with `iec.terminal_pe`). See [`DevicePart::count`].
    SetDevicePartCount {
        product: ProductId,
        count: String,
    },
    /// Write every report as CSV into this folder.
    ExportReports {
        path: PathBuf,
    },
    /// Write the drawings (one PDF with every page, plus DXF, DWG and PNG per page) into a folder.
    ExportDrawings {
        path: PathBuf,
    },
    /// Give the selected terminal or PLC channel another number.
    RenumberTerminal {
        number: String,
    },
    /// Set the selected PLC channel's `address`, `symbol` or `comment`; blank clears it.
    SetPlcProperty {
        key: String,
        value: String,
    },
}

/// Keys the UI maps from its own key events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyName {
    Escape,
    Delete,
    Rotate,
    Mirror,
    Undo,
    Redo,
    /// Finish a CAD polyline or hatch, end a line chain.
    Enter,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PaletteItem {
    pub id: String,
    pub description: String,
    /// The library group, e.g. "Contacts".
    pub category: String,
}

/// One finding of the checks, for the checks panel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckInfo {
    /// `error` or `warning`.
    pub severity: String,
    pub rule: String,
    pub message: String,
    /// Page and column, e.g. `2.4`.
    pub location: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PageInfo {
    pub id: PageId,
    pub name: String,
    pub description: String,
    pub subtitle: String,
}

/// The sheet's grid, for the project settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct SheetGrid {
    pub columns: u32,
    pub first_column: u32,
    pub rows: u32,
}

/// What is selected, with the fields the side panel shows and edits.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SelectionInfo {
    Device {
        device_id: DeviceId,
        tag: String,
        description: String,
        symbol: String,
        /// `main` (a coil), `contact`, or `single`.
        role: String,
        /// For a coil: its contacts. For a contact: its coil. Each can be shown with
        /// [`UiEvent::ShowPage`].
        references: Vec<Reference>,
        /// Catalogue parts the device is built from.
        parts: Vec<DevicePart>,
        /// For a terminal strip: the kinds of terminal drawn on it, as (symbol id, description),
        /// for counting a part per terminal of one kind.
        terminal_kinds: Vec<(String, String)>,
        /// For a terminal, its number on the strip.
        terminal: Option<String>,
        /// For a PLC channel: its kind, number, address, symbol and comment.
        plc: Option<PlcInfo>,
        /// The labels of the boxes around this drawing, outermost first (`+A101 -XCPR1`).
        location: String,
        /// Marked safety-related (D19).
        safety_related: bool,
        /// Safety-related because its section is (M8).
        section_safety_related: bool,
        /// Its full designation (`=CONV.DRV+CAB.P-K1`).
        designation: String,
        /// Its section's and location's designations, empty for none (M8).
        section: String,
        installed_at: String,
    },
    Wire {
        number: Option<String>,
        from: String,
        to: String,
        /// The potential's name (`L+`), if it has one.
        potential: Option<String>,
        /// Set when differently named potentials are connected on this wire's potential.
        warning: Option<String>,
        cross_section: String,
        colour: String,
        /// The cable's tag and the core, empty when the wire isn't in a cable.
        cable: String,
        core: String,
        /// Whether its middle run was moved (it can be straightened).
        bent: bool,
        /// The estimated length from the panel layout (`650 mm along ducts`), if both ends are
        /// on a plate.
        length: Option<String>,
    },
    /// A location box: its label, the location it shows (empty if none, M8), and the devices
    /// drawn inside it.
    Box { id: String, label: String, location: String, devices: Vec<String> },
    /// A rail, duct or device footprint on a layout page.
    PanelItem {
        /// `rail`, `duct` or `device`.
        kind: String,
        /// The device's tag and description, for a footprint.
        tag: String,
        description: String,
        /// Length of a rail or duct; a duct's width and depth (mm).
        length: f64,
        width: f64,
        depth: f64,
        part: String,
        vertical: bool,
        /// A footprint's size, `45 x 77 mm`, or why it is a guess.
        size: String,
        /// The device it places, for cross-probing (M15).
        device_id: Option<DeviceId>,
        /// Rotation in degrees counter-clockwise (M15).
        rotation: u16,
    },
}

/// A cable, for the cables window and the wire panel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CableInfo {
    pub id: ecad_model::CableId,
    pub tag: String,
    pub kind: String,
    pub cores: u32,
    pub shielded: bool,
    pub core_size: String,
    /// How many wires run in it.
    pub used: usize,
}

/// The selected PLC channel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlcInfo {
    /// `DI`, `DO`, `AI` or `AO`.
    pub kind: String,
    pub channel: String,
    pub address: String,
    pub symbol: String,
    pub comment: String,
}

/// A part of the selected device, with its catalogue description.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DevicePart {
    pub product: ProductId,
    pub number: String,
    pub quantity: u32,
    /// On a strip: `terminal`, `strip` or a terminal symbol's id (see
    /// [`UiEvent::SetDevicePartCount`]).
    pub count: String,
    pub description: String,
}

/// A cross-reference the side panel lists, e.g. `13-14 NO 2.7`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reference {
    pub label: String,
    pub page: PageId,
}

/// A device that isn't on any plate yet, for the layout page's list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UnplacedDevice {
    /// For [`UiEvent::Tool`] `place-on-panel:<id>`.
    pub id: String,
    pub linked_equipment: bool,
    pub tag: String,
    pub description: String,
    /// `45 x 77`, or empty when its parts have no size.
    pub size: String,
    /// The layout it belongs on (M15), by page name; empty when no layout shows its location.
    pub belongs: String,
}

/// A layout finding as the side panel lists it (M15).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayoutFindingInfo {
    pub rule: String,
    pub blocking: bool,
    pub message: String,
}

/// The current layout page: plate size, scale and the devices still to place.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlannedPathRow {
    pub id: ecad_model::PlannedPathId,
    pub from: String,
    pub to: String,
    pub spec: ecad_model::PlannedCableSpec,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MachineLocationRow {
    pub id: ecad_model::LocationId,
    pub designation: String,
    pub kind: ecad_model::structure::LocationKind,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayoutInfo {
    pub width: f64,
    pub height: f64,
    /// 10 for 1:10.
    pub scale: f64,
    pub unplaced: Vec<UnplacedDevice>,
    /// `plate`, `door` or `machine` (M15).
    pub kind: String,
    /// The location it shows, `+CAB.P`, or empty.
    pub location: String,
    pub margin: f64,
    /// This layout's findings: plate-full, rail-full, overlaps, clearances, cut-outs …
    pub findings: Vec<LayoutFindingInfo>,
    /// On a machine layout: each cable's state and length (`-W1 calculated 6.20 m`).
    pub cables: Vec<String>,
    pub planned_paths: Vec<PlannedPathRow>,
    pub machine_canvas: Option<machine::MachineCanvas>,
    pub machine_wiring: Option<machine_wiring::WiringPanel>,
    pub inspected_path: Option<ecad_model::PlannedPathId>,
    pub unplaced_locations: Vec<MachineLocationRow>,
}

/// Everything the UI needs to paint one frame.
/// A page's underlay as the UI shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnderlayInfo {
    /// The file it came from.
    pub source: String,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    /// The drawing's real scale as a ratio, `1:10`, its units counted.
    pub ratio: String,
    /// The drawing's units: `mm`, `inch`…
    pub units: String,
    /// The file gave no units and millimetres were taken.
    pub units_assumed: bool,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub revision: u64,
    /// The page in page millimetres; `None` when the UI already has this revision.
    pub base: Option<Vec<Primitive>>,
    /// The raster images the canvas draws inside their frames (C1), with the base; pixels
    /// from [`Session::image_rgba`].
    pub images: Option<Vec<ecad_view::CanvasImage>>,
    pub overlays: Vec<Overlay>,
    pub view: Viewport,
    pub status: String,
    /// `select`, `wire`, or the symbol id being placed.
    pub tool: String,
    /// Available when the project has sections. An empty string represents the numbering root.
    pub placement_section: Option<String>,
    /// Set on a layout page.
    pub layout: Option<LayoutInfo>,
    pub selection: Option<SelectionInfo>,
    pub undo: Option<String>,
    pub redo: Option<String>,
    pub dirty: bool,
    pub title: String,
    pub project_dir: String,
    pub palette: Vec<PaletteItem>,
    /// Contact symbols, offered for adding contacts to the selected device.
    pub contact_palette: Vec<PaletteItem>,
    /// PLC channel symbols, offered for adding channels to the selected card.
    pub channel_palette: Vec<PaletteItem>,
    /// The parts catalogue, by part number.
    pub parts: Vec<Part>,
    /// All pages in order, and the one shown.
    pub pages: Vec<PageInfo>,
    pub cables: Vec<CableInfo>,
    /// The project name as the settings edit it (the title adds a `*` when unsaved).
    pub project_name: String,
    pub info: ecad_model::ProjectInfo,
    pub naming: ecad_model::Naming,
    pub wire_lengths: ecad_model::WireLengthSettings,
    /// The shown page's underlay, if it has one.
    pub underlay: Option<UnderlayInfo>,
    pub sheet: SheetGrid,
    /// The project's checks, errors first; updated on every change.
    pub checks: Vec<CheckInfo>,
    pub page: PageId,
    /// An unsaved-changes question waiting for [`UiEvent::Confirm`].
    pub prompt: Option<String>,
    /// A renumbering previewed and waiting to be confirmed or cancelled.
    pub renumbering: Option<RenumberingInfo>,
    pub tag_scope: ecad_model::numbering::TagScope,
    /// Sections, locations and the convention (M8).
    pub structure: structure::StructureInfo,
    /// A structure edit previewed and waiting to be confirmed or cancelled.
    pub structure_change: Option<structure::StructureChangeInfo>,
    pub circuit_schematics: Vec<CircuitSchematic>,
    /// The library panel (M9): the project's products and libraries, search hits.
    pub library: products::LibraryInfo,
    pub requirements: Vec<requirements::RequirementRow>,
    pub equipment_enclosures: Vec<requirements::EquipmentEnclosureRow>,
    /// A product change or import previewed and waiting to be confirmed or cancelled.
    pub product_change: Option<products::ProductChangeInfo>,
    /// Proposals in the folder (AI0).
    pub proposals: Vec<review::ProposalRow>,
    /// The proposal open in the review panel.
    pub review: Option<review::ReviewInfo>,
    /// Outside changes waiting to be reconciled.
    pub reconcile: Option<review::ReconcileInfo>,
    /// A long operation running, with its progress.
    pub task: Option<review::TaskInfo>,
    /// The last release check.
    pub release: Option<ecad_rules::release::Release>,
    /// The project's automation scope.
    pub automation: Vec<ecad_model::policy::AutomationClass>,
    /// The committed revision, as `ecad apply --expect` takes it.
    pub committed: String,
    /// Baselines, the modification package and reviews waiting (S1).
    pub lifecycle: lifecycle::LifecycleInfo,
    /// The documentation set (M14).
    pub documentation: documentation::DocumentationInfo,
    /// The functional module panel (M16).
    pub modules: modules::ModulesInfo,
    /// The native CAD panel (C0).
    pub cad: cad::CadInfo,
    /// The open symbol or component editor (C2), if any.
    pub workspace: Option<geometry::WorkspaceInfo>,
    /// The window may close now.
    pub close: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct CircuitSchematic {
    pub target: SchematicTarget,
    pub label: String,
    pub generated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SchematicTarget {
    Instance(uuid::Uuid),
    Device(ecad_model::DeviceId),
}

/// What a global renumbering covers, as the UI names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RenumberScope {
    TagScope(ecad_model::numbering::TagScope),
    Wires,
    Devices,
    Pages,
    /// The terminals of the selected strip.
    SelectedStrip,
}

/// A renumbering waiting to be confirmed: every change it makes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RenumberingInfo {
    pub title: String,
    /// What, from, to.
    pub changes: Vec<(String, String, String)>,
    /// Devices whose full designation changes: tag, before, after (F06).
    pub relabelled: Vec<(String, String, String)>,
    /// Safety-related items it touches, directly or indirectly.
    pub safety: Vec<String>,
}

/// An action waiting for the unsaved-changes answer.
#[derive(Clone, Debug, PartialEq)]
enum Pending {
    Open(PathBuf),
    New(PathBuf),
    Close,
}

#[derive(Debug)]
pub struct Session {
    editor: Editor,
    view: Viewport,
    dir: PathBuf,
    panning: Option<(f64, f64)>,
    fitted: bool,
    inspected_path: Option<ecad_model::PlannedPathId>,
    machine_wire_from: Option<ecad_model::TerminalId>,
    message: Option<String>,
    pending: Option<Pending>,
    closing: bool,
    /// The folder as last loaded or saved, so a save over someone else's (the MCP server's,
    /// another window's) is refused rather than lost.
    seen: Option<ecad_project::Fingerprint>,
    /// Ambiguous mappings found converting a format 1 project (section 9, D33): until saved
    /// once knowingly, a save says what they are and asks to be repeated.
    conversion: Vec<String>,
    /// A previewed renumbering waiting for confirmation (S0).
    renumbering: Option<ecad_model::renumber::Renumbering>,
    /// The committed revision loaded or last saved, and the editor's revision then (AI0).
    committed: ecad_project::Revision,
    committed_at: u64,
    review: Option<review::Review>,
    proposals: Vec<review::ProposalRow>,
    reconcile: Option<review::Reconcile>,
    task: Option<review::Running>,
    release: Option<ecad_rules::release::Release>,
    structure_change: Option<structure::Pending>,
    product_change: Option<products::Pending>,
    /// Workflow records waiting for the next save (import reports, F06).
    records: Vec<crate::change::ChangeRecord>,
    library_hits: Vec<products::LibraryHit>,
    library_problems: Vec<String>,
    /// What the renumbering being previewed relabels, and its safety effects.
    renumbering_effects: (Vec<(String, String, String)>, Vec<String>),
    /// Engineering states (S1).
    lifecycle: lifecycle::State,
    /// The documentation window (M14).
    documentation: documentation::State,
    modules: modules::State,
    /// The open symbol or component editor (C2).
    workspace: Option<Box<geometry::Open>>,
}

pub mod cad;
mod geometry;
pub use geometry::WorkspaceInfo;
mod documentation;
mod layouts;
mod library;
mod lifecycle;
mod machine;
pub use machine::MachineBlockProperties;
pub mod machine_wiring;
mod modules;
mod products;
mod requirements;
mod review;
mod structure;
pub use documentation::{DocumentPageRow, DocumentationInfo, StatusView as DocumentationStatus};
pub use lifecycle::{LifecycleInfo, LifecycleReview};
pub use products::{LibraryHit, LibraryInfo, ProductChangeInfo, ProductRow};
pub use requirements::{EquipmentSource, RequirementRow};
pub use review::{ProposalRow, ReconcileInfo, ReviewInfo, TaskInfo};
pub use structure::{StructureChangeInfo, StructureInfo, StructureRow, is_structure_operation};

fn first_page_editor(project: Project) -> Result<Editor, String> {
    let page = *project.pages.keys().next().ok_or("the project has no pages")?;
    Editor::new(project, page).map_err(|e| e.to_string())
}

/// Load a project for editing: its first page shown, and library symbols it was made before
/// added.
pub fn load_editor(dir: &Path) -> Result<Editor, String> {
    load_editor_checked(dir).map(|(editor, _)| editor)
}

/// [`load_editor`], and the folder's fingerprint as loaded, to refuse a later save over
/// someone else's.
pub fn load_editor_checked(dir: &Path) -> Result<(Editor, ecad_project::Fingerprint), String> {
    let (mut project, seen) = ecad_project::load_checked(dir).map_err(|e| e.to_string())?;
    // Projects made before a library symbol existed get it; the project's own copies win.
    for s in ecad_model::library::iec() {
        if !project.symbols.contains_key(&s.id) {
            project.add_symbol(s);
        }
    }
    Ok((first_page_editor(project)?, seen))
}

/// An empty project with one page and the starter symbols, named after its folder.
fn blank_project(dir: &Path) -> Project {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("New project");
    let mut p = Project::new(name);
    for s in ecad_model::library::iec() {
        p.add_symbol(s);
    }
    p.add_page(Page::new("1", 0));
    p
}

impl Session {
    /// Open the project in `dir`, or create the sample project there when the folder has none.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let mut unloadable = None;
        let (editor, seen) = if dir.join("project.json").exists() {
            match load_editor_checked(dir) {
                Ok(loaded) => loaded,
                // Damaged or invalid files with a committed manifest: open the last commit, to
                // restore it (D43); the files on disk are never overwritten in place.
                Err(e) if ecad_project::state::committed(dir).is_ok_and(|r| r.generation > 0) => {
                    let p =
                        ecad_project::state::load_committed(dir).map_err(|c| format!("{e}; the last commit: {c}"))?;
                    unloadable = Some(e);
                    (first_page_editor(p)?, ecad_project::fingerprint(dir).map_err(|e| e.to_string())?)
                }
                Err(e) => return Err(e),
            }
        } else {
            let p = ecad_model::sample::start_circuit().map_err(|e| e.to_string())?;
            let seen = ecad_project::save_checked(&p, dir, None).map_err(|e| e.to_string())?;
            (first_page_editor(p)?, seen)
        };
        let mut session = Session {
            editor,
            view: Viewport::default(),
            dir: dir.to_owned(),
            panning: None,
            fitted: false,
            inspected_path: None,
            machine_wire_from: None,
            message: None,
            pending: None,
            closing: false,
            seen: Some(seen),
            conversion: Vec::new(),
            renumbering: None,
            committed: ecad_project::Revision { project: String::new(), generation: 0, content: String::new() },
            committed_at: 0,
            review: None,
            proposals: Vec::new(),
            reconcile: None,
            task: None,
            release: None,
            structure_change: None,
            product_change: None,
            records: Vec::new(),
            library_hits: Vec::new(),
            library_problems: Vec::new(),
            renumbering_effects: Default::default(),
            lifecycle: Default::default(),
            documentation: Default::default(),
            modules: Default::default(),
            workspace: None,
        };
        session.after_open();
        if let Some(e) = unloadable {
            let v = ecad_project::state::verify(dir, &ecad_project::state::Quiet).unwrap_or_default();
            session.note_outside_changes(&v, Some(e));
        }
        session.note_conversion();
        Ok(session)
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// An image's pixels for the canvas (C1): width, height and RGBA rows from the top.
    pub fn image_rgba(&self, object: &str, pixels: [u32; 2]) -> Option<(u32, u32, Vec<u8>)> {
        ecad_view::image_rgba(self.editor.project(), object, pixels)
    }
    pub fn view(&self) -> &Viewport {
        &self.view
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// Whether the window may close without asking.
    pub fn can_close(&self) -> bool {
        self.closing || !self.editor.is_dirty()
    }

    fn page_point(&mut self, x: f64, y: f64) -> Point {
        self.editor.hit_tolerance = HIT_PX / self.view.scale;
        self.editor.set_pixel_size(1.0 / self.view.scale);
        self.view.to_page(x, y)
    }

    fn fit(&mut self) {
        match self.editor.extents() {
            Some((lo, hi)) => self.view.fit_with_minimum(lo, hi, FIT_MARGIN_PX, self.view_minimum()),
            None => self.view.center = Point::ZERO,
        }
    }

    fn report<E: std::fmt::Display>(&mut self, r: Result<(), E>) {
        if let Err(e) = r {
            self.message = Some(e.to_string());
        }
    }

    pub fn handle(&mut self, ev: UiEvent) {
        self.message = None;
        self.poll_task();
        // While a question is open, only the answer and view changes are accepted.
        if self.pending.is_some()
            && !matches!(ev, UiEvent::Confirm { .. } | UiEvent::Resize { .. } | UiEvent::CloseRequested)
        {
            return;
        }
        if self.workspace_open() && !geometry::allowed(&ev) {
            self.message = Some("A symbol or component editor is open: save or cancel it first".into());
            return;
        }
        match ev {
            UiEvent::OpenSymbolEditor { symbol, mode, id } => self.open_symbol_editor(&symbol, &mode, &id),
            UiEvent::OpenComponentEditor { product } => self.open_component_editor(&product),
            ev @ (UiEvent::WorkspaceImport { .. }
            | UiEvent::WorkspaceMeta { .. }
            | UiEvent::WorkspaceAddPoint { .. }
            | UiEvent::WorkspaceSetOrigin { .. }
            | UiEvent::WorkspacePreview { .. }
            | UiEvent::WorkspaceSave { .. }
            | UiEvent::WorkspaceCancel) => self.workspace_event(ev),
            UiEvent::Resize { width, height } => {
                self.view.width = width.max(1.0);
                self.view.height = height.max(1.0);
                if !self.fitted {
                    self.fit();
                    self.fitted = true;
                }
            }
            UiEvent::PointerMove { x, y } => {
                if let Some((px, py)) = self.panning {
                    self.view.pan(x - px, y - py);
                    self.panning = Some((x, y));
                } else {
                    let p = self.page_point(x, y);
                    self.editor.pointer_move(p);
                }
            }
            UiEvent::SelectSchematicContext { x, y } => {
                let p = self.page_point(x, y);
                self.editor.select_schematic_context(p);
            }
            UiEvent::SelectMachineContext { x, y } => {
                let p = self.page_point(x, y);
                self.select_machine_context(p);
            }
            UiEvent::EditMotorNameplate { device, revision, nameplate } => {
                self.edit_motor_nameplate(device, revision, nameplate);
            }
            UiEvent::EditMachineBlock { item, revision, name, tag, size } => {
                self.edit_machine_block(item, revision, &name, &tag, size);
            }
            UiEvent::PointerDown { x, y, button: Button::Middle } => self.panning = Some((x, y)),
            UiEvent::PointerUp { button: Button::Middle, .. } => self.panning = None,
            UiEvent::PointerDown { x, y, button: Button::Primary } => {
                let p = self.page_point(x, y);
                match self.editor.tool().clone() {
                    Tool::PlanEquipment(source) => self.place_equipment(source, p),
                    Tool::PlanPath { from, waypoints } => self.plan_path_click(from, waypoints, p),
                    _ => {
                        if !(self.pick_machine_group(p) || self.pick_planned_path(p)) {
                            self.inspected_path = None;
                            self.editor.pointer_down(p);
                        }
                    }
                }
            }
            UiEvent::PointerUp { x, y, button: Button::Primary } => {
                let p = self.page_point(x, y);
                self.editor.pointer_up(p);
            }
            UiEvent::Wheel { x, y, delta } => {
                self.view.zoom_with_minimum(x, y, 1.15_f64.powf(delta.clamp(-10.0, 10.0)), self.view_minimum());
            }
            UiEvent::Key { key } => self.editor.key(match key {
                KeyName::Escape => Key::Escape,
                KeyName::Delete => Key::Delete,
                KeyName::Rotate => Key::Rotate,
                KeyName::Mirror => Key::Mirror,
                KeyName::Undo => Key::Undo,
                KeyName::Redo => Key::Redo,
                KeyName::Enter => Key::Enter,
            }),
            UiEvent::Tool { tool } if tool.starts_with("place-linked:") => {
                if let Ok(id) = tool["place-linked:".len()..].parse() {
                    self.plan_equipment(EquipmentSource::Linked { device: DeviceId(id) });
                }
            }
            UiEvent::Tool { tool } => self.editor.set_tool(match tool.as_str() {
                "select" => Tool::Select,
                "wire" => Tool::Wire,
                "box" => Tool::Box,
                "rail" => Tool::Rail,
                "duct" => Tool::Duct,
                t if t.starts_with("cad:") => match crate::cad::CadTool::parse(t, self.editor.project()) {
                    Some(tool) => Tool::Cad(tool),
                    None => {
                        self.message = Some(format!("No CAD tool `{t}`"));
                        return;
                    }
                },
                t if t.starts_with("place-on-panel:") => {
                    let id = &t["place-on-panel:".len()..];
                    match self.editor.project().devices.keys().find(|d| d.0.to_string() == id) {
                        Some(d) => Tool::PlaceOnPanel(*d),
                        None => Tool::Select,
                    }
                }
                symbol => Tool::Place(SymbolId::new(symbol)),
            }),
            UiEvent::PlacementSection { designation } => {
                let section = if designation.is_empty() {
                    Ok(None)
                } else {
                    self.editor
                        .project()
                        .section_by_designation(&designation)
                        .map(Some)
                        .ok_or_else(|| format!("no section `{designation}`"))
                };
                match section {
                    Ok(section) => {
                        let result = self.editor.set_placement_section(section);
                        self.report(result);
                    }
                    Err(error) => self.message = Some(error),
                }
            }
            UiEvent::AddLayoutPage { width, height } => {
                let r = self.editor.add_layout_page(width, height);
                self.report(r);
            }
            UiEvent::PanelSize { width, height } => {
                let r = self.editor.set_panel_size(width, height);
                self.report(r);
            }
            UiEvent::PanelItem { length, width, depth, part } => {
                let r = self.editor.set_selected_panel_item(length, width, depth, &part);
                self.report(r);
            }
            UiEvent::Rename { tag } => self.rename_device(tag.trim()),
            UiEvent::Describe { text } => {
                let r = self.editor.describe_selected(&text);
                self.report(r);
            }
            UiEvent::LabelBox { text } => {
                let r = self.editor.label_selected_box(&text);
                self.report(r);
            }
            UiEvent::WireSpec { cross_section, colour, cable, core } => {
                let r = self.editor.set_selected_wire_spec(&cross_section, &colour, &cable, &core);
                self.report(r);
            }
            UiEvent::AddCable { tag, kind, cores, shielded, core_size } => {
                let cable = ecad_model::Cable {
                    id: ecad_model::CableId::new(),
                    tag,
                    kind,
                    cores,
                    shielded,
                    core_size: core_size.unwrap_or_default(),
                };
                let r = self.editor.add_cable(cable);
                self.report(r);
            }
            UiEvent::UpdateCable { id, tag, kind, cores, shielded, core_size } => {
                let core_size = core_size.unwrap_or_else(|| {
                    self.editor.project().cables.get(&id).map(|c| c.core_size.clone()).unwrap_or_default()
                });
                let r = self.editor.update_cable(ecad_model::Cable { id, tag, kind, cores, shielded, core_size });
                self.report(r);
            }
            UiEvent::RemoveCable { id } => {
                let r = self.editor.remove_cable(id);
                self.report(r);
            }
            UiEvent::NumberWire { number } => {
                let r = self.editor.number_selected_wire(&number);
                self.report(r);
            }
            UiEvent::Save => self.save(),
            UiEvent::RefreshProposals => self.refresh_proposals(),
            UiEvent::ReviewProposal { id } => self.review_proposal(&id),
            UiEvent::CloseReview => self.review = None,
            UiEvent::ApproveProposal { confirm_safety, confirm_global } => {
                self.approve_and_apply(crate::change::Confirmations { safety: confirm_safety, global: confirm_global });
            }
            UiEvent::ApproveForCli { confirm_safety, confirm_global } => {
                self.approve_for_cli(crate::change::Confirmations { safety: confirm_safety, global: confirm_global });
            }
            UiEvent::RejectProposal => self.reject_proposal(),
            UiEvent::AcceptOutsideChanges { acknowledge_incomplete } => {
                self.accept_outside_changes(acknowledge_incomplete)
            }
            UiEvent::RestoreCommitted => self.restore_committed(),
            UiEvent::VerifyProject => self.start_verify(),
            UiEvent::CancelTask => self.cancel_task(),
            UiEvent::ReleaseCheck => self.release_check(),
            UiEvent::RefreshLifecycle => self.refresh_lifecycle(),
            UiEvent::OpenPackage { title, reason } => self.open_package(&title, &reason),
            UiEvent::CreateBaseline { name, issue } => self.create_baseline(&name, issue),
            UiEvent::ReviewPackage => self.review_package(),
            UiEvent::ReviewRelease { name } => self.review_release(&name),
            UiEvent::ReviewInstallation { baseline, deviations, name } => {
                self.review_installation(&baseline, &deviations, &name)
            }
            UiEvent::ReviewCancelPackage => self.review_cancel(),
            UiEvent::ReviewReopenPackage { package } => self.review_reopen(&package),
            UiEvent::ConfirmLifecycle => self.confirm_lifecycle(),
            UiEvent::RefreshDocumentation => self.refresh_documentation(),
            UiEvent::GenerateDocumentation { kinds, strip } => self.generate_documentation(&kinds, &strip),
            UiEvent::Documentation { op, args } => self.documentation_edit(&op, &args),
            UiEvent::ExportDocumentation { dir } => self.export_documentation(&dir),
            UiEvent::IssuedDocuments { baseline, dir } => self.issued_documents(&baseline, dir.as_deref()),
            UiEvent::DismissLifecycle => self.dismiss_lifecycle(),
            UiEvent::ShowChangeReport { since } => self.show_change_report(&since),
            UiEvent::ArchiveProject { file } => self.archive_project(&file),
            UiEvent::RestoreArchive { file, folder } => self.restore_archive(&file, &folder),
            UiEvent::VerifyObjects { repair } => self.verify_objects(repair),
            UiEvent::SetAutomation { classes } => {
                let a = ecad_model::policy::Automation { allowed: classes.into_iter().collect() };
                let r = self.editor.run("Set automation scope", vec![ecad_model::Command::SetAutomation(a)]);
                self.report(r);
            }
            UiEvent::SetSafetyRelated { related } => match self.selected_device() {
                Some(device) => {
                    let label = if related { "Mark safety-related" } else { "Unmark safety-related" };
                    let r = self.editor.run(label, vec![ecad_model::Command::SetSafetyRelated { device, related }]);
                    self.report(r);
                }
                None => self.message = Some("Select a device first".into()),
            },
            UiEvent::Fit => self.fit(),
            UiEvent::Open { path } => self.request(Pending::Open(path)),
            UiEvent::New { path } => self.request(Pending::New(path)),
            UiEvent::CloseRequested => {
                if self.pending.is_none() {
                    self.request(Pending::Close);
                }
            }
            UiEvent::ShowCheck { index } => {
                let checks = self.editor.checks();
                if let Some(check) = checks.get(index) {
                    self.message = Some(match self.editor.show_check(check) {
                        Ok(()) => format!("{} {}", check.location, check.message),
                        Err(e) => e.to_string(),
                    });
                }
            }
            UiEvent::LayoutOp { op, args } => self.layout_op(&op, &args),
            UiEvent::AddMachineOverview => self.add_machine_overview(),
            UiEvent::AddFieldEquipmentRow { field, description, quantity, section } => {
                self.add_field_equipment_row(field, &description, quantity, section);
            }
            UiEvent::AddEquipmentRow { kind, description, quantity, section } => {
                self.add_equipment_row(kind, &description, quantity, section);
            }
            UiEvent::EditEquipmentRow { id, description, quantity } => {
                self.edit_equipment_row(id, &description, quantity);
            }
            UiEvent::PlanEquipment { source } => self.plan_equipment(source),
            UiEvent::PlanCablePath => self.start_planned_path(),
            UiEvent::OpenMachineWorkspace => self.open_machine_workspace(),
            UiEvent::MachineWorkspace { enabled } => self.toggle_machine_workspace(enabled),
            UiEvent::CenterMachineWorkspace { at } => self.center_machine_workspace(at),
            UiEvent::ExportMachineArea { path } => self.export_machine_area(&path),
            UiEvent::MachineWiring { enabled } => self.toggle_machine_wiring(enabled),
            UiEvent::MachineAddStrip { block, tag, first_terminal } => {
                self.machine_add_strip(block, &tag, &first_terminal)
            }
            UiEvent::MachineAddTerminal { device, designation } => self.machine_add_terminal(device, &designation),
            UiEvent::MachineAddPins { device, labels } => self.machine_add_pins(device, &labels),
            UiEvent::MachineRenameStrip { device, tag } => self.machine_rename_strip(device, &tag),
            UiEvent::MachineRenameTerminal { id, designation } => self.machine_rename_terminal(id, &designation),
            UiEvent::MachineContextWireFrom { block, pin } => self.machine_context_wire_from(block, pin),
            UiEvent::MachineWireFrom { id } => self.machine_start_wire(id),
            UiEvent::MachineCancelWire => self.machine_wire_from = None,
            UiEvent::MachineConnectWire { to, number, cable, core, cross_section } => {
                self.machine_connect(to, &number, cable, &core, cross_section.as_deref())
            }
            UiEvent::MachineEditWire { id, number, cable, core, cross_section } => {
                self.machine_edit_wire(id, &number, cable, &core, cross_section.as_deref())
            }
            UiEvent::MachineRemoveWire { id } => self.machine_remove_wire(id),
            UiEvent::ToggleMachineZone { section } => self.toggle_machine_zone(section),
            UiEvent::FocusMachineBlock { item } => self.focus_machine_block(item),
            UiEvent::SelectPlannedCablePath { id } => self.inspect_planned_path(id),
            UiEvent::EditPlannedCableSpec { id, spec } => self.edit_planned_cable_spec(id, spec),
            UiEvent::SetMachineBlockSymbol { item, symbol } => self.set_machine_block_symbol(item, symbol),
            UiEvent::RemovePlannedCablePath { id } => self.remove_planned_path(id),
            UiEvent::OpenModuleLibrary { path } => self.open_module_library(&path),
            UiEvent::CadOp { op, args } => self.cad_op(&op, &args),
            UiEvent::CadSettings { settings } => {
                if let Err(e) = self.editor.set_cad_settings(settings) {
                    self.message = Some(e);
                }
            }
            UiEvent::CadInput { text } => self.editor.cad_input(&text),
            UiEvent::CadSelect { ids } => {
                let ids: Vec<ecad_model::cad::AnnotationId> =
                    ids.into_iter().map(ecad_model::cad::AnnotationId).collect();
                self.editor.select_annotations(&ids);
            }
            UiEvent::Modifiers { shift, command } => self.editor.set_modifiers(shift, command),
            UiEvent::ModuleOp { op, args } => self.module_op(&op, &args),
            UiEvent::ShowOnLayout { device } => self.show_on_layout(device),
            UiEvent::ShowInSchematic { device } => self.show_in_schematic(device),
            UiEvent::ShowPage { id } => {
                let was_workspace = self.editor.machine_workspace();
                let r = self.editor.set_page(id);
                if was_workspace && !self.editor.machine_workspace() {
                    self.fit();
                }
                self.inspected_path = None;
                self.machine_wire_from = None;
                self.report(r);
            }
            UiEvent::AddPage => {
                let r = self.editor.add_page();
                self.report(r);
            }
            UiEvent::DeletePage => {
                let r = self.editor.delete_page();
                self.report(r);
            }
            UiEvent::RenamePage { name } => {
                let r = self.editor.rename_page(&name);
                self.report(r);
            }
            UiEvent::DescribePage { text } => {
                let r = self.editor.describe_page(&text);
                self.report(r);
            }
            UiEvent::SubtitlePage { text } => {
                let r = self.editor.subtitle_page(&text);
                self.report(r);
            }
            UiEvent::ApplyPageDetails { page, name, description, subtitle } => {
                if self.editor.page() != page {
                    self.message = Some("The displayed page changed. Apply the details on the original page.".into());
                } else {
                    let result = self.editor.apply_page_details(page, &name, &description, &subtitle);
                    self.message = Some(match result {
                        Ok(()) => "Page details applied. Save to keep the changes.".into(),
                        Err(error) => error.to_string(),
                    });
                }
            }
            UiEvent::ProjectInfo { name, info } => {
                let r = self.editor.set_project_info(&name, info);
                self.report(r);
            }
            UiEvent::CreateBlackBox { spec } => {
                let r = self.editor.create_black_box(&spec);
                self.report(r);
            }
            UiEvent::ImportUnderlay { path, units } => {
                let page = self.editor.page();
                let result = self.editor.import_underlay_file(page, &path, units);
                self.message = Some(result.unwrap_or_else(|e| format!("Import failed: {e}")));
            }
            UiEvent::ShowUnderlay { visible } => {
                let page = self.editor.page();
                if let Err(e) = self.editor.show_underlay(page, visible) {
                    self.message = Some(e);
                }
            }
            UiEvent::PlaceUnderlay { x, y, scale } => {
                let page = self.editor.page();
                if let Err(e) = self.editor.place_underlay(page, ecad_model::geometry::Point::new(x, y), scale) {
                    self.message = Some(e);
                }
            }
            UiEvent::RemoveUnderlay => {
                let page = self.editor.page();
                if let Err(e) = self.editor.remove_underlay(page) {
                    self.message = Some(e);
                }
            }
            UiEvent::WireLengths { settings } => {
                let r = self.editor.set_wire_lengths(settings);
                self.report(r);
            }
            UiEvent::Naming { naming } => {
                let r = self.editor.set_naming(naming);
                self.report(r);
            }
            UiEvent::TidyWires => match self.editor.tidy_wires() {
                Ok(0) => self.message = Some("No wire needed moving".into()),
                Ok(1) => self.message = Some("Moved 1 wire".into()),
                Ok(n) => self.message = Some(format!("Moved {n} wires")),
                Err(e) => self.report(Err(e)),
            },
            UiEvent::StraightenWire => {
                let r = self.editor.straighten_selected_wire();
                self.report(r);
            }
            UiEvent::PreviewRenumbering { scope } => {
                self.renumbering = None;
                let scope = match scope {
                    RenumberScope::TagScope(target) => Some(ecad_model::renumber::Scope::TagScope(target)),
                    RenumberScope::Wires => Some(ecad_model::renumber::Scope::Wires),
                    RenumberScope::Devices => Some(ecad_model::renumber::Scope::Devices),
                    RenumberScope::Pages => Some(ecad_model::renumber::Scope::Pages),
                    RenumberScope::SelectedStrip => match self.editor.selection() {
                        Some(crate::Selected::Function(f)) => self
                            .editor
                            .project()
                            .function(f)
                            .ok()
                            .map(|f| ecad_model::renumber::Scope::Terminals(f.device)),
                        _ => None,
                    },
                };
                match scope.map(|s| self.editor.preview_renumbering(s)) {
                    Some(Ok(r)) if r.changes.is_empty() => {
                        self.renumbering = None;
                        self.message = Some("Nothing to renumber".into());
                    }
                    Some(Ok(r)) => {
                        self.message = Some(format!("{} changes to confirm", r.changes.len()));
                        // Computed once per preview: full designations and safety (F06).
                        self.renumbering_effects = self.renumbering_effects(&r);
                        self.renumbering = Some(r);
                    }
                    Some(Err(e)) => self.report(Err(e)),
                    None => self.message = Some("Select a terminal of the strip first".into()),
                }
            }
            UiEvent::ConfirmRenumbering => {
                if let Some(r) = self.renumbering.take() {
                    let n = r.changes.len();
                    let result = self.editor.apply_renumbering(&r);
                    self.report(result);
                    if self.message.is_none() {
                        self.message = Some(format!("Renumbered {n}"));
                    }
                }
            }
            UiEvent::CancelRenumbering => self.renumbering = None,
            UiEvent::Structure { op, args } => {
                let args = if args.is_null() { serde_json::json!({}) } else { args };
                self.structure_edit(&op, &args);
            }
            UiEvent::ConfirmStructureChange => self.confirm_structure_change(),
            UiEvent::GenerateSchematic { target, regenerate } => self.generate_schematic(target, regenerate),
            UiEvent::LibrarySearch { query } => self.library_search(&query),
            UiEvent::Product { op, args } => {
                let args = if args.is_null() { serde_json::json!({}) } else { args };
                self.product_operation(&op, &args);
            }
            UiEvent::DecideImport { key, take_incoming } => {
                let choice =
                    if take_incoming { ecad_model::product::Choice::Theirs } else { ecad_model::product::Choice::Ours };
                self.decide_import(&key, choice);
            }
            UiEvent::CreateLibrary { path, name } => self.create_library(&path, &name),
            UiEvent::LibraryProduct { library, op, args } => self.library_product(&library, &op, &args),
            UiEvent::LibraryImport { library, path, source } => self.library_import(&library, &path, &source),
            UiEvent::ConfirmProductChange { confirm_safety } => self.confirm_product_change(confirm_safety),
            UiEvent::CancelProductChange => self.cancel_product_change(),
            UiEvent::CancelStructureChange => self.structure_change = None,
            UiEvent::SheetGrid { columns, first_column, rows } => {
                let r = self.editor.set_sheet_grid(columns, first_column, rows);
                self.report(r);
            }
            UiEvent::MovePage { delta } => {
                let r = self.editor.move_page(delta);
                self.report(r);
            }
            UiEvent::AddContact { symbol } => match self.selected_device() {
                Some(device) => {
                    self.editor.set_tool(Tool::PlaceFor { symbol: SymbolId::new(&symbol), device });
                    self.message = Some("Click where the contact goes; switch pages first if needed".into());
                }
                None => self.message = Some("Select the device first".into()),
            },
            UiEvent::AssignTo { tag } => {
                let r = self.editor.reassign_selected(&tag);
                self.report(r);
            }
            // The app's part controls go through the shared product path (F03): ordinary edits
            // apply at once, consequential ones are previewed.
            UiEvent::AddPart { part } => {
                let title = format!("Add part {}", part.number.trim());
                self.product_commands(
                    &title,
                    vec![ecad_model::Command::AddPart(part)],
                    false,
                    &serde_json::Value::Null,
                );
            }
            UiEvent::UpdatePart { part } => {
                let title = format!("Edit part {}", part.number);
                self.product_commands(
                    &title,
                    vec![ecad_model::Command::UpdatePart(part)],
                    false,
                    &serde_json::Value::Null,
                );
            }
            UiEvent::PartSize { product, size } => match ecad_model::parts::parse_size(&size) {
                Err(bad) => {
                    self.message = Some(format!("`{bad}` isn't a size: write width x height, e.g. 45 x 90 (mm)"))
                }
                Ok((width, height, depth)) => {
                    if let Some(mut part) = self.editor.project().parts.get(&product).cloned()
                        && (part.width, part.height, part.depth) != (width, height, depth)
                    {
                        (part.width, part.height, part.depth) = (width, height, depth);
                        let title = format!("Edit part {}", part.number);
                        self.product_commands(
                            &title,
                            vec![ecad_model::Command::UpdatePart(part)],
                            false,
                            &serde_json::Value::Null,
                        );
                    }
                }
            },
            UiEvent::PartContacts { product, contacts } => match ecad_model::parts::parse_blocks(&contacts) {
                Err(bad) => {
                    self.message =
                        Some(format!("`{bad}` isn't a contact: write 13-14 (NO), 21-22 (NC) or 11-12-14 (CO)"));
                }
                Ok(blocks) => {
                    if let Some(mut part) = self.editor.project().parts.get(&product).cloned()
                        && part.contacts != blocks
                    {
                        part.contacts = blocks;
                        let title = format!("Edit part {}", part.number);
                        self.product_commands(
                            &title,
                            vec![ecad_model::Command::UpdatePart(part)],
                            false,
                            &serde_json::Value::Null,
                        );
                    }
                }
            },
            UiEvent::RemovePart { product } => {
                let name = self.editor.project().parts.get(&product).map(ecad_model::Part::label).unwrap_or_default();
                self.product_commands(
                    &format!("Remove part {name}"),
                    vec![ecad_model::Command::RemovePart(product)],
                    false,
                    &serde_json::Value::Null,
                );
            }
            UiEvent::ImportParts { path } => self.import_parts(&path),
            UiEvent::ImportTiaTags { path } => self.import_tia_tags(&path),
            UiEvent::AddDevicePart { product } => {
                self.edit_device_parts(|parts| match parts.iter_mut().find(|p| p.product == product) {
                    Some(p) => p.quantity += 1,
                    None => parts.push(PartRef::to(product, 1)),
                })
            }
            UiEvent::RemoveDevicePart { product } => {
                self.edit_device_parts(|parts| parts.retain(|p| p.product != product))
            }
            UiEvent::SetDevicePartQuantity { product, quantity } => self.edit_device_parts(|parts| {
                if let Some(p) = parts.iter_mut().find(|p| p.product == product) {
                    p.quantity = quantity;
                }
            }),
            UiEvent::SetDevicePartCount { product, count } => self.edit_device_parts(|parts| {
                if let Some(p) = parts.iter_mut().find(|p| p.product == product) {
                    (p.per_strip, p.only) = match count.as_str() {
                        "terminal" => (false, None),
                        "strip" => (true, None),
                        symbol => (false, Some(ecad_model::SymbolId::new(symbol))),
                    };
                }
            }),
            UiEvent::ExportReports { path } => self.export_reports(&path),
            UiEvent::ExportDrawings { path } => self.export_drawings(&path),
            UiEvent::SetPlcProperty { key, value } => {
                let r = self.editor.set_selected_property(&key, &value);
                self.report(r);
            }
            UiEvent::RenumberTerminal { number } => {
                let r = self.editor.renumber_selected(&number);
                self.report(r);
            }
            UiEvent::Confirm { choice } => {
                let Some(action) = self.pending.take() else { return };
                match choice {
                    Choice::Cancel => {}
                    Choice::Discard => self.perform(action),
                    Choice::Save => {
                        self.save();
                        // A failed save leaves the changes in place: don't throw them away.
                        if !self.editor.is_dirty() {
                            self.perform(action);
                        }
                    }
                }
            }
        }
    }

    fn request(&mut self, action: Pending) {
        if self.editor.is_dirty() {
            self.pending = Some(action);
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Pending) {
        let result = match action {
            Pending::Close => {
                self.closing = true;
                Ok(())
            }
            Pending::Open(path) => load_editor_checked(&path).map(|(e, seen)| self.replace(e, path, seen)),
            Pending::New(path) => {
                if path.join("project.json").exists() {
                    Err(format!("{} already contains a project; use Open", path.display()))
                } else {
                    let p = blank_project(&path);
                    ecad_project::save_checked(&p, &path, None)
                        .map_err(|e| e.to_string())
                        .and_then(|seen| Ok((first_page_editor(p)?, seen)))
                        .map(|(e, seen)| self.replace(e, path, seen))
                }
            }
        };
        self.report(result);
    }

    fn replace(&mut self, editor: Editor, dir: PathBuf, seen: ecad_project::Fingerprint) {
        self.message = Some(format!("Opened {}", dir.display()));
        self.editor = editor;
        self.seen = Some(seen);
        self.dir = dir;
        self.panning = None;
        self.inspected_path = None;
        self.machine_wire_from = None;
        self.inspected_path = None;
        self.lifecycle = Default::default();
        self.documentation = Default::default();
        self.after_open();
        self.note_conversion();
        self.fit();
    }

    /// What converting the folder's format 1 project found ambiguous, said on opening.
    fn note_conversion(&mut self) {
        self.conversion = ecad_project::conversion_findings(&self.dir)
            .map(|f| f.iter().map(ToString::to_string).collect())
            .unwrap_or_default();
        if !self.conversion.is_empty() {
            self.message =
                Some(format!("Converted from format 1; kept apart, nothing merged: {}", self.conversion.join("; ")));
        }
    }

    pub fn save(&mut self) {
        // Ambiguous conversions: say what they are; the next save is the knowing one.
        if !self.conversion.is_empty() {
            self.message = Some(format!(
                "Not saved yet: converting from format 1 kept these apart without merging them: {}. Save again to save it so",
                std::mem::take(&mut self.conversion).join("; ")
            ));
            return;
        }
        if self.reconcile.is_some() {
            self.message = Some("Not saved: the folder changed outside Electric Studio; restore the committed files or accept the changes first".into());
            return;
        }
        // A format change is said first (D45): format 3 when M9 data is saved for the first
        // time, with the original kept recoverable.
        let upgrade = ecad_project::upgrade_note(&self.dir)
            .or_else(|| ecad_project::format_3_note(self.editor.project(), &self.dir));
        // The person's edits since the last save, undo steps included, as a change record.
        let mut extras = ecad_project::state::Extras::default();
        if !self.editor.actions().is_empty() {
            let mut r = crate::change::ChangeRecord::new(
                crate::change::Actor::person(),
                crate::change::RecordKind::Edits,
                "Edits in the app",
                "applied",
            );
            r.steps = self.editor.actions().to_vec();
            r.base = Some(self.committed.clone());
            r.result = self.editor.project().content_hash().ok();
            extras.workflow.push(r.file());
        }
        let queued = self.records.len();
        for r in &self.records {
            extras.workflow.push(r.file());
        }
        self.message = Some(match ecad_project::save_with(self.editor.project(), &self.dir, self.seen, extras) {
            Ok((seen, revision)) => {
                self.records.drain(..queued);
                self.seen = Some(seen);
                self.committed = revision;
                self.editor.mark_saved();
                self.committed_at = self.editor.revision();
                self.refresh_lifecycle();
                match upgrade {
                    Some(note) => format!("Saved to {}: {note}", self.dir.display()),
                    None => format!("Saved to {}", self.dir.display()),
                }
            }
            Err(e @ ecad_project::ProjectError::External { .. }) => {
                format!("Save failed: {e}. Your changes are still open here")
            }
            Err(e @ ecad_project::ProjectError::Changed(_)) => {
                format!(
                    "Save failed: {e}. Your changes are still open here: save them to another folder, or reopen to see the other version"
                )
            }
            Err(e) => format!("Save failed: {e}"),
        });
    }

    fn edit_device_parts(&mut self, change: impl FnOnce(&mut Vec<PartRef>)) {
        let Some(device) = self.selected_device() else { return };
        let Ok(d) = self.editor.project().device(device) else { return };
        let mut parts = d.parts.clone();
        change(&mut parts);
        if parts != d.parts {
            // The device's selection follows its product: removed with it (F03).
            let mut cmds = Vec::new();
            if d.selection.as_ref().is_some_and(|s| !parts.iter().any(|r| r.product == s.product)) {
                cmds.push(ecad_model::Command::SetSelection { device, selection: None });
            }
            cmds.insert(0, ecad_model::Command::SetDeviceParts { id: device, parts });
            let title = format!("Parts of {}", self.editor.project().full_designation(device));
            self.product_commands(&title, cmds, false, &serde_json::Value::Null);
        }
    }

    fn import_tia_tags(&mut self, path: &Path) {
        let result = std::fs::read(path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|bytes| ecad_exchange::tia::read_xlsx(&bytes).map_err(|e| format!("{}: {e}", path.display())))
            .and_then(|table| {
                let import = self.editor.import_tia_tags(&table.tags).map_err(|e| e.to_string())?;
                Ok((import, table.ignored))
            });
        self.message = Some(match result {
            Ok((i, ignored)) => {
                let mut text = match i.updated {
                    0 => "Nothing to change: the PLC channels already match".to_owned(),
                    1 => "Updated 1 PLC channel".to_owned(),
                    n => format!("Updated {n} PLC channels"),
                };
                if !i.unknown.is_empty() {
                    text += &format!("; {} tags at addresses no channel has", i.unknown.len());
                }
                let notes = [
                    (&i.mismatched, "at a channel of another kind, not applied"),
                    (&i.conflicts, "given different names or comments, not applied"),
                    (&ignored, "without a name or address"),
                ];
                for (list, what) in notes {
                    if !list.is_empty() {
                        text += &format!("; {} {what}: {}", list.len(), first_few(list));
                    }
                }
                text
            }
            Err(e) => format!("Import failed: {e}"),
        });
    }

    fn export_drawings(&mut self, dir: &Path) {
        let result = ecad_view::drawing_files(self.editor.project(), ecad_view::Formats::ALL)
            .map_err(|e| e.to_string())
            .and_then(|files| {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                for (name, bytes) in &files {
                    let path = dir.join(name);
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
                    }
                    std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                }
                Ok(files.len())
            });
        self.message = Some(match result {
            Ok(n) => format!("Wrote drawings.pdf and {} page files to {}", n - 1, dir.display()),
            Err(e) => format!("Export failed: {e}"),
        });
    }

    fn export_reports(&mut self, dir: &Path) {
        let result = ecad_reports::all_csv(self.editor.project()).map_err(|e| e.to_string()).and_then(|files| {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for (name, text) in &files {
                std::fs::write(dir.join(name), text).map_err(|e| format!("{}: {e}", dir.join(name).display()))?;
            }
            let tia = ecad_exchange::tia::export_to(self.editor.project(), dir).map_err(|e| e.to_string())?;
            Ok((files.len() + usize::from(tia.file.is_some()), tia))
        });
        let missing = ecad_reports::devices_without_parts(self.editor.project()).len();
        self.message = Some(match result {
            Ok((n, tia)) => {
                let mut text = format!("Wrote {n} reports to {}", dir.display());
                if missing > 0 {
                    text += &format!("; {missing} devices have no part yet");
                }
                if !tia.skipped.is_empty() {
                    let skipped: Vec<String> =
                        tia.skipped.iter().map(|s| format!("{} ({})", s.channel, s.reason)).collect();
                    text +=
                        &format!("; {} PLC channels not in the TIA tag table: {}", skipped.len(), first_few(&skipped));
                }
                if tia.removed {
                    text += &format!(
                        "; removed the older {}: the project has no PLC channels",
                        ecad_exchange::tia::FILE_NAME
                    );
                }
                text
            }
            Err(e) => format!("Export failed: {e}"),
        });
    }

    fn selected_device(&self) -> Option<ecad_model::DeviceId> {
        match self.editor.selection()? {
            Selected::Function(f) => self.editor.project().function(f).ok().map(|f| f.device),
            Selected::PanelItem(i) => match self.editor.project().panel_items.get(&i)?.kind {
                ecad_model::PanelItemKind::Device { device } => Some(device),
                _ => None,
            },
            Selected::Connection(_) | Selected::Box(_) => None,
        }
    }

    fn layout_info(&self) -> Option<LayoutInfo> {
        let project = self.editor.project();
        let page = self.editor.page();
        let panel = project.panels.get(&page)?;
        let fmt = |v: f64| format!("{}", (v * 10.0).round() / 10.0).replace('.', ",");
        let mut unplaced = project.unplaced_devices();
        if panel.kind == ecad_model::LayoutKind::Machine {
            let present: std::collections::BTreeSet<_> = unplaced.iter().copied().collect();
            unplaced.extend(
                project
                    .requirements
                    .device_links
                    .keys()
                    .copied()
                    .filter(|id| !present.contains(id) && project.panel_item_of(*id).is_none()),
            );
        }
        let (planned_paths, unplaced_locations) = self.machine_plan_rows(page);
        Some(LayoutInfo {
            inspected_path: self.inspected_path.filter(|id| planned_paths.iter().any(|r| r.id == *id)),
            planned_paths,
            unplaced_locations,
            machine_canvas: self.machine_canvas(),
            machine_wiring: self.machine_wiring_panel(),
            width: panel.width,
            height: panel.height,
            scale: project.panel_frame(page).map_or(1.0, |f| f.scale),
            unplaced: unplaced
                .into_iter()
                .filter_map(|id| {
                    let d = project.device(id).ok()?;
                    let ((w, h), known) = project.device_size(id);
                    let belongs = project
                        .target_layout(id)
                        .and_then(|p| project.pages.get(&p))
                        .map(|p| p.name.clone())
                        .unwrap_or_default();
                    Some(UnplacedDevice {
                        id: id.0.to_string(),
                        linked_equipment: panel.kind == ecad_model::LayoutKind::Machine
                            && project.requirements.device_links.contains_key(&id),
                        tag: project.device_selector(id),
                        description: d.description.clone(),
                        size: if known { format!("{} x {}", fmt(w), fmt(h)) } else { String::new() },
                        belongs,
                    })
                })
                .collect(),
            kind: panel.kind.name().into(),
            location: panel.location.map(|l| project.location_designation(l)).unwrap_or_default(),
            margin: panel.margin,
            findings: project
                .layout_findings()
                .into_iter()
                .filter(|f| f.page == page)
                .map(|f| LayoutFindingInfo { rule: f.rule.into(), blocking: f.blocking, message: f.message })
                .collect(),
            cables: if panel.kind == ecad_model::LayoutKind::Machine {
                project
                    .cable_lengths()
                    .into_iter()
                    .filter(|l| l.state != "not routed")
                    .map(|l| match l.total {
                        Some(t) => format!("{} {} {:.2} m", l.tag, l.state, t / 1000.0),
                        None => format!("{} {}: {}", l.tag, l.state, l.why),
                    })
                    .collect()
            } else {
                Vec::new()
            },
        })
    }

    fn selection_info(&self) -> Option<SelectionInfo> {
        let project = self.editor.project();
        match self.editor.selection()? {
            Selected::PanelItem(id) => {
                let item = project.panel_items.get(&id)?;
                let fmt = |v: f64| format!("{}", (v * 10.0).round() / 10.0).replace('.', ",");
                let (kind, tag, description, width, depth, size) = match &item.kind {
                    ecad_model::PanelItemKind::Rail => ("rail", String::new(), String::new(), 35.0, 0.0, String::new()),
                    ecad_model::PanelItemKind::Duct { width, depth } => {
                        ("duct", String::new(), String::new(), *width, *depth, String::new())
                    }
                    ecad_model::PanelItemKind::Device { device } => {
                        let d = project.device(*device).ok()?;
                        let ((w, h), known) = project.device_size(*device);
                        let size = if known {
                            format!("{} x {} mm", fmt(w), fmt(h))
                        } else {
                            "unknown: give its parts a size in the parts catalogue".into()
                        };
                        ("device", project.device_selector(*device), d.description.clone(), w, h, size)
                    }
                    ecad_model::PanelItemKind::Product { product } => {
                        let p = project.parts.get(product)?;
                        let (size, w, h) = match project.layout_item_size(item) {
                            Some((w, h)) => (format!("{} x {} mm", fmt(w), fmt(h)), w, h),
                            None => ("unknown: give the product a size".into(), 0.0, 0.0),
                        };
                        ("component", p.number.clone(), p.description.clone(), w, h, size)
                    }
                    ecad_model::PanelItemKind::Location { location } => {
                        let (size, w, h) = match project.layout_item_size(item) {
                            Some((w, h)) => (format!("{} x {} mm", fmt(w), fmt(h)), w, h),
                            None => ("unknown: give the location an enclosure product with a size".into(), 0.0, 0.0),
                        };
                        let loc = project.structure.locations.get(location)?;
                        let name = match loc.kind {
                            ecad_model::structure::LocationKind::Cabinet => "Cabinet",
                            ecad_model::structure::LocationKind::JunctionBox => "Junction box",
                            _ => "Location",
                        };
                        let description = if loc.description.is_empty() || loc.description == name {
                            name.to_owned()
                        } else {
                            format!("{name}: {}", loc.description)
                        };
                        ("location", project.location_designation(*location), description, w, h, size)
                    }
                };
                Some(SelectionInfo::PanelItem {
                    kind: kind.into(),
                    tag,
                    description,
                    length: item.length,
                    width,
                    depth,
                    part: item.part.clone(),
                    vertical: item.vertical,
                    size,
                    device_id: match item.kind {
                        ecad_model::PanelItemKind::Device { device } => Some(device),
                        _ => None,
                    },
                    rotation: item.rotation(),
                })
            }
            Selected::Function(f) => {
                let f = project.function(f).ok()?;
                // A node drawing shows its node as the "device": its name and description.
                let stand_in;
                let d = match f.node {
                    Some(n) => {
                        let node = project.nodes.get(&n)?;
                        stand_in = ecad_model::Device::new(DeviceId::NONE, &node.name, &node.description);
                        &stand_in
                    }
                    None => project.device(f.device).ok()?,
                };
                let role = project.role(f.id).ok()?;
                let references = match role {
                    Role::Main => project
                        .contacts_of(d.id)
                        .into_iter()
                        .map(|c| Reference {
                            label: format!("{} {} {}", c.terminals, c.kind.short(), c.location),
                            page: c.page,
                        })
                        .collect(),
                    Role::Contact { .. } => project
                        .main_function(d.id)
                        .and_then(|m| {
                            let at = project.function_location(m.id).ok()?;
                            Some(vec![Reference { label: format!("Coil at {at}"), page: m.page }])
                        })
                        .unwrap_or_default(),
                    // Potential and interruption points: the device's other drawings.
                    Role::Potential | Role::Interruption => project
                        .drawings_of_node(f.node?)
                        .filter(|g| g.id != f.id)
                        .filter_map(|g| {
                            let at = project.function_location(g.id).ok()?;
                            Some(Reference { label: format!("Also at {at}"), page: g.page })
                        })
                        .collect(),
                    // A terminal: the strip's other terminals.
                    Role::Terminal => project
                        .terminals_of(d.id)
                        .into_iter()
                        .filter(|t| t.function != f.id)
                        .map(|t| Reference { label: format!("Terminal {} at {}", t.number, t.location), page: t.page })
                        .collect(),
                    // A PLC channel: the card's other channels.
                    Role::PlcChannel { .. } => project
                        .plc_channels_of(d.id)
                        .into_iter()
                        .filter(|c| c.function != f.id)
                        .map(|c| Reference {
                            label: format!(
                                "{} {} {}at {}",
                                c.kind.short(),
                                c.channel,
                                if c.address.is_empty() { String::new() } else { format!("{} ", c.address) },
                                c.location
                            ),
                            page: c.page,
                        })
                        .collect(),
                    Role::Single => Vec::new(),
                };
                Some(SelectionInfo::Device {
                    device_id: d.id,
                    safety_related: project.safety_related.contains(&d.id),
                    section_safety_related: d.section.is_some_and(|s| project.section_safety_related(s)),
                    designation: project.full_designation(d.id),
                    section: d.section.map(|s| project.section_designation(s)).unwrap_or_default(),
                    installed_at: d.location.map(|l| project.location_designation(l)).unwrap_or_default(),
                    tag: d.tag.clone(),
                    description: d.description.clone(),
                    symbol: f.symbol.0.clone(),
                    role: match role {
                        Role::Main => "main",
                        Role::Contact { .. } => "contact",
                        Role::Potential => "potential",
                        Role::Interruption => "interruption",
                        Role::Terminal => "terminal",
                        Role::PlcChannel { .. } => "plc",
                        Role::Single => "single",
                    }
                    .into(),
                    references,
                    terminal_kinds: {
                        let mut kinds: Vec<(String, String)> = project
                            .functions_of(d.id)
                            .filter(|g| matches!(project.role(g.id), Ok(Role::Terminal)))
                            .filter_map(|g| {
                                project.symbol(&g.symbol).ok().map(|s| (s.id.0.clone(), s.description.clone()))
                            })
                            .collect();
                        kinds.sort();
                        kinds.dedup();
                        kinds
                    },
                    terminal: project.terminal_number(f.id),
                    location: project.box_labels(f.id).join(" "),
                    plc: match role {
                        Role::PlcChannel { kind } => Some(PlcInfo {
                            kind: kind.short().into(),
                            channel: project.drawing_number(f.id).unwrap_or_default(),
                            address: project.property(f, ecad_model::ADDRESS).to_owned(),
                            symbol: project.property(f, ecad_model::SYMBOL).to_owned(),
                            comment: project.property(f, ecad_model::COMMENT).to_owned(),
                        }),
                        _ => None,
                    },
                    parts: d
                        .parts
                        .iter()
                        .map(|r| DevicePart {
                            product: r.product,
                            number: project.parts.get(&r.product).map(|p| p.number.clone()).unwrap_or_default(),
                            quantity: r.quantity,
                            count: match (&r.only, r.per_strip) {
                                (_, true) => "strip".into(),
                                (Some(s), false) => s.0.clone(),
                                (None, false) => "terminal".into(),
                            },
                            description: project
                                .parts
                                .get(&r.product)
                                .map(|p| p.description.clone())
                                .unwrap_or_default(),
                        })
                        .collect(),
                })
            }
            Selected::Box(b) => {
                let b = project.boxes.get(&b)?;
                let mut devices: Vec<String> = project
                    .functions_on(b.page)
                    .filter(|f| b.contains(f.position))
                    .filter_map(|f| project.device(f.device).ok().map(|d| project.device_selector(d.id)))
                    .collect();
                devices.sort();
                devices.dedup();
                Some(SelectionInfo::Box {
                    id: b.id.0.to_string(),
                    label: project.box_label(b),
                    location: b.location.map(|l| project.location_designation(l)).unwrap_or_default(),
                    devices,
                })
            }
            Selected::Connection(c) => {
                let c = project.connection(c).ok()?;
                let end = |r| project.describe(r).map(|(t, p)| format!("{t}:{p}")).unwrap_or_default();
                let potential = self.editor.potential_of(c.id);
                Some(SelectionInfo::Wire {
                    number: c.wire_number.clone(),
                    from: end(&c.from),
                    to: end(&c.to),
                    potential: potential.as_ref().and_then(|p| p.name()),
                    warning: potential.as_ref().and_then(|p| p.conflict()),
                    cross_section: c.spec.cross_section.clone(),
                    colour: c.spec.colour.clone(),
                    cable: c
                        .spec
                        .cable
                        .as_ref()
                        .and_then(|k| project.cables.get(&k.cable))
                        .map(|k| k.tag.clone())
                        .unwrap_or_default(),
                    core: c.spec.cable.as_ref().map(|k| k.core.clone()).unwrap_or_default(),
                    bent: c.bend.is_some(),
                    length: project.wire_lengths().get(&c.id).map(|l| {
                        let route = if l.direct { "measured straight" } else { "along ducts" };
                        let basis = if l.inferred { ", an end inferred from its potential" } else { "" };
                        format!("{} mm {route}{basis}", (l.mm * 10.0).round() / 10.0)
                    }),
                })
            }
        }
    }

    /// The frame to paint. `known_revision` is the revision whose base the UI already holds.
    pub fn frame(&self, known_revision: Option<u64>, background: [u8; 3]) -> Frame {
        let editor = &self.editor;
        let revision = editor.scene_revision();
        let (base, base_error) = if known_revision == Some(revision) {
            (None, None)
        } else {
            match editor.base(background) {
                Ok(b) => (Some(b), None),
                Err(e) => (Some(Vec::new()), Some(e.to_string())),
            }
        };
        let images = base.as_ref().map(|_| {
            if editor.machine_workspace() {
                Vec::new()
            } else {
                ecad_view::canvas_images(editor.project(), editor.page()).unwrap_or_default()
            }
        });
        let project = editor.project();
        let status = base_error.or_else(|| self.message.clone()).unwrap_or_else(|| editor.status().to_owned());
        let prompt = self.pending.as_ref().map(|p| match p {
            Pending::Close => format!("Save changes to {} before closing?", project.name),
            Pending::Open(_) | Pending::New(_) => {
                format!("Save changes to {} before opening another project?", project.name)
            }
        });
        Frame {
            revision,
            base,
            images,
            overlays: self.machine_overlays(editor.overlays()),
            view: self.view,
            status,
            tool: match editor.tool() {
                Tool::Select => "select".into(),
                Tool::Wire => "wire".into(),
                Tool::Box => "box".into(),
                Tool::Place(s) => s.0.clone(),
                Tool::PlaceFor { symbol, .. } => format!("contact:{}", symbol.0),
                Tool::PlanEquipment(_) => "plan-equipment".into(),
                Tool::PlanPath { from: None, .. } => "plan-path-start".into(),
                Tool::PlanPath { from: Some(_), .. } => "plan-path-end".into(),
                Tool::PlaceOnPanel(d) => format!("place-on-panel:{}", d.0),
                Tool::Rail => "rail".into(),
                Tool::Duct => "duct".into(),
                Tool::Cad(t) => t.name(),
            },
            placement_section: (!project.tag_scope.is_project())
                .then(|| editor.placement_section().map(|id| project.section_designation(id)).unwrap_or_default()),
            layout: self.layout_info(),
            selection: self.selection_info(),
            undo: editor.undo_label().map(str::to_owned),
            redo: editor.redo_label().map(str::to_owned),
            dirty: editor.is_dirty(),
            title: format!("{}{}", project.name, if editor.is_dirty() { " *" } else { "" }),
            project_dir: self.dir.display().to_string(),
            palette: {
                let mut items: Vec<PaletteItem> = project
                    .symbols
                    .values()
                    .map(|s| PaletteItem {
                        id: s.id.0.clone(),
                        description: s.description.clone(),
                        category: if s.category.is_empty() { "Other".into() } else { s.category.clone() },
                    })
                    .collect();
                items.sort_by(|a, b| (&a.category, &a.description).cmp(&(&b.category, &b.description)));
                items
            },
            parts: {
                let mut parts: Vec<Part> = project.parts.values().cloned().collect();
                parts.sort_by(|a, b| a.number.cmp(&b.number).then_with(|| a.key().cmp(&b.key())));
                parts
            },
            contact_palette: project
                .symbols
                .values()
                // Plain contacts for coils and breakers; operator and sensor contacts are
                // devices of their own.
                .filter(|s| {
                    matches!(s.role, Role::Contact { .. }) && (s.category == "Contacts" || s.category.is_empty())
                })
                .map(|s| PaletteItem {
                    id: s.id.0.clone(),
                    description: s.description.clone(),
                    category: s.category.clone(),
                })
                .collect(),
            channel_palette: project
                .symbols
                .values()
                .filter(|s| matches!(s.role, Role::PlcChannel { .. }))
                .map(|s| PaletteItem {
                    id: s.id.0.clone(),
                    description: s.description.clone(),
                    category: s.category.clone(),
                })
                .collect(),
            pages: project
                .pages_in_order()
                .into_iter()
                .map(|p| PageInfo {
                    id: p.id,
                    name: p.name.clone(),
                    description: p.description.clone(),
                    subtitle: p.subtitle.clone(),
                })
                .collect(),
            page: editor.page(),
            cables: {
                let mut cables: Vec<CableInfo> = project
                    .cables
                    .values()
                    .map(|c| CableInfo {
                        id: c.id,
                        tag: c.tag.clone(),
                        kind: c.kind.clone(),
                        cores: c.cores,
                        shielded: c.shielded,
                        core_size: c.core_size.clone(),
                        used: project
                            .connections
                            .values()
                            .filter(|w| w.spec.cable.as_ref().is_some_and(|k| k.cable == c.id))
                            .count()
                            + project
                                .undrawn
                                .values()
                                .filter(|w| w.spec.cable.as_ref().is_some_and(|k| k.cable == c.id))
                                .count(),
                    })
                    .collect();
                cables.sort_by(|a, b| a.tag.cmp(&b.tag));
                cables
            },
            project_name: project.name.clone(),
            info: project.info.clone(),
            naming: project.naming.clone(),
            wire_lengths: project.wire_length_settings,
            underlay: project.underlays.get(&self.editor.page()).map(|u| UnderlayInfo {
                source: u.source.clone(),
                x: u.at.x,
                y: u.at.y,
                scale: u.scale,
                ratio: crate::ratio(u.real_scale()),
                units: u.units.name().to_owned(),
                units_assumed: u.units_from == ecad_model::underlay::UnitsFrom::Assumed,
                visible: u.visible,
            }),
            sheet: SheetGrid {
                columns: project.sheet.columns,
                first_column: project.sheet.first_column,
                rows: project.sheet.rows,
            },
            checks: editor
                .checks()
                .into_iter()
                .map(|c| CheckInfo {
                    severity: c.severity.as_str().into(),
                    rule: c.rule.into(),
                    message: c.message,
                    location: c.location,
                })
                .collect(),
            prompt,
            proposals: self.proposals.clone(),
            review: self.review_info(),
            reconcile: self.reconcile_info(),
            task: self.task_info(),
            release: self.release.clone(),
            structure: self.structure_info(),
            structure_change: self.structure_change_info(),
            circuit_schematics: project
                .template_instances
                .values()
                .map(|instance| {
                    let context = instance
                        .generation
                        .as_ref()
                        .and_then(|record| project.pages.get(&record.page.id))
                        .map(|page| format!("Page {}", page.name))
                        .or_else(|| instance.configuration.section.map(|id| project.section_designation(id)))
                        .unwrap_or_else(|| instance.id.to_string());
                    CircuitSchematic {
                        target: SchematicTarget::Instance(instance.id),
                        label: format!("{} · {context}", instance.template.title),
                        generated: instance.generation.is_some(),
                    }
                })
                .chain(ecad_model::generation::standalone_devices(project).map(|device| CircuitSchematic {
                    target: SchematicTarget::Device(device.id),
                    label: project.device_selector(device.id),
                    generated: project.device_schematics.contains_key(&device.id),
                }))
                .collect(),
            library: self.library_info(),
            requirements: self.requirement_rows(),
            equipment_enclosures: self.equipment_enclosures(),
            product_change: self.product_change_info(),
            automation: project.automation.allowed.iter().copied().collect(),
            committed: self.committed.to_string(),
            lifecycle: self.lifecycle_info(),
            documentation: self.documentation_info(),
            modules: self.modules_info(),
            cad: self.cad_info(),
            workspace: self.workspace_info(),
            tag_scope: project.tag_scope,
            renumbering: self.renumbering.as_ref().map(|r| RenumberingInfo {
                relabelled: self.renumbering_effects.0.clone(),
                safety: self.renumbering_effects.1.clone(),
                title: match r.scope {
                    ecad_model::renumber::Scope::TagScope(_) => "Change device numbering scope".into(),
                    ecad_model::renumber::Scope::Wires => "Renumber all wires".into(),
                    ecad_model::renumber::Scope::Devices => "Renumber all devices".into(),
                    ecad_model::renumber::Scope::Pages => "Renumber all pages".into(),
                    ecad_model::renumber::Scope::Terminals(d) => {
                        format!("Renumber {}", project.device_selector(d))
                    }
                },
                changes: r.changes.iter().map(|c| (c.what.clone(), c.from.clone(), c.to.clone())).collect(),
            }),
            close: self.closing,
        }
    }
}

/// The first three items, and how many more (`a, b, c and 4 more`).
fn first_few(items: &[String]) -> String {
    let shown = items.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    match items.len() {
        0..=3 => shown,
        n => format!("{shown} and {} more", n - 3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        s.handle(UiEvent::Resize { width: 800.0, height: 600.0 });
        (dir, s)
    }

    fn place_coil(s: &mut Session) {
        s.handle(UiEvent::Tool { tool: "iec.coil".into() });
        let (x, y) = s.view().to_screen(Point::new(40.0, 40.0));
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
    }

    #[test]
    fn a_new_folder_gets_the_sample_and_the_view_fits_it() {
        let (dir, s) = session();
        assert!(dir.path().join("project.json").exists());
        let (lo, hi) = s.editor().extents().unwrap();
        let (x0, y0) = s.view().to_screen(lo);
        let (x1, y1) = s.view().to_screen(hi);
        assert!(x0 >= 0.0 && x1 <= 800.0 && y1 >= 0.0 && y0 <= 600.0, "whole page visible");
    }

    #[test]
    fn frames_carry_the_base_only_when_it_changed() {
        let (_dir, mut s) = session();
        let f = s.frame(None, [0, 0, 0]);
        assert!(f.base.as_ref().is_some_and(|b| !b.is_empty()));
        assert!(s.frame(Some(f.revision), [0, 0, 0]).base.is_none());
        place_coil(&mut s);
        let g = s.frame(Some(f.revision), [0, 0, 0]);
        assert!(g.base.is_some() && g.dirty && g.title.ends_with('*'));
        assert!(matches!(&g.selection, Some(SelectionInfo::Device { tag, .. }) if tag == "-K2"));
    }

    #[test]
    fn save_writes_the_folder_and_clears_dirty() {
        let (dir, mut s) = session();
        place_coil(&mut s);
        s.handle(UiEvent::Save);
        assert!(!s.frame(None, [0, 0, 0]).dirty);
        assert!(ecad_project::load(dir.path()).unwrap().device_by_tag("-K2").is_some());
    }

    #[test]
    fn a_save_over_another_programs_save_is_refused_and_keeps_the_changes() {
        let (dir, mut s) = session();
        place_coil(&mut s);
        // Another program (the MCP server) saves the folder meanwhile.
        let mut theirs = ecad_project::load(dir.path()).unwrap();
        theirs.name = "Saved elsewhere".into();
        ecad_project::save(&theirs, dir.path()).unwrap();
        s.handle(UiEvent::Save);
        let f = s.frame(None, [0, 0, 0]);
        assert!(f.status.contains("changed on disk"), "{}", f.status);
        assert!(f.dirty, "the changes are still here");
        assert_eq!(ecad_project::load(dir.path()).unwrap().name, "Saved elsewhere");
        // Saving twice from here, with nobody else in between, works.
        let (dir2, mut s2) = session();
        place_coil(&mut s2);
        s2.handle(UiEvent::Save);
        place_coil(&mut s2);
        s2.handle(UiEvent::Save);
        assert!(!s2.frame(None, [0, 0, 0]).dirty);
        assert!(ecad_project::load(dir2.path()).unwrap().device_by_tag("-K3").is_some());
    }

    #[test]
    fn an_underlay_is_imported_shown_placed_removed_and_saved() {
        let (dir, mut s) = session();
        let p = ecad_model::reference::reference_project().unwrap();
        let file = dir.path().join("old.dxf");
        std::fs::write(&file, ecad_view::page_dxf(&p, p.pages_in_order()[2].id).unwrap()).unwrap();
        s.handle(UiEvent::ImportUnderlay { path: file, units: None });
        let f = s.frame(None, [0, 0, 0]);
        assert!(f.status.starts_with("Underlay old.dxf"), "{}", f.status);
        let u = f.underlay.clone().unwrap();
        assert_eq!((u.source.as_str(), u.ratio.as_str(), u.visible), ("old.dxf", "1:1", true));
        s.handle(UiEvent::ShowUnderlay { visible: false });
        s.handle(UiEvent::PlaceUnderlay { x: 10.0, y: 20.0, scale: 0.5 });
        let u = s.frame(None, [0, 0, 0]).underlay.unwrap();
        assert_eq!((u.x, u.y, u.ratio.as_str(), u.visible), (10.0, 20.0, "1:2", false));
        s.handle(UiEvent::Save);
        assert_eq!(ecad_project::load(dir.path()).unwrap().underlays.len(), 1);
        s.handle(UiEvent::RemoveUnderlay);
        assert!(s.frame(None, [0, 0, 0]).underlay.is_none());
        s.handle(UiEvent::ImportUnderlay { path: dir.path().join("missing.dxf"), units: None });
        assert!(s.frame(None, [0, 0, 0]).status.starts_with("Import failed:"));
        // A page with an underlay can still be deleted, and undeleted with it.
        s.handle(UiEvent::Key { key: KeyName::Undo });
        let with = s.frame(None, [0, 0, 0]).page;
        s.handle(UiEvent::AddPage);
        s.handle(UiEvent::ShowPage { id: with });
        assert!(s.frame(None, [0, 0, 0]).underlay.is_some());
        s.handle(UiEvent::DeletePage);
        let f = s.frame(None, [0, 0, 0]);
        assert!(f.pages.iter().all(|p| p.id != with), "{}", f.status);
        assert!(s.editor().project().underlays.is_empty());
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert!(s.editor().project().underlays.contains_key(&with));
    }

    #[test]
    fn middle_drag_pans_and_wheel_zooms_without_editing() {
        let (_dir, mut s) = session();
        let before = *s.view();
        s.handle(UiEvent::PointerDown { x: 100.0, y: 100.0, button: Button::Middle });
        s.handle(UiEvent::PointerMove { x: 140.0, y: 100.0 });
        s.handle(UiEvent::PointerUp { x: 140.0, y: 100.0, button: Button::Middle });
        assert!((s.view().center.x - (before.center.x - 40.0 / before.scale)).abs() < 1e-9);
        s.handle(UiEvent::Wheel { x: 400.0, y: 300.0, delta: 1.0 });
        assert!(s.view().scale > before.scale);
        assert!(!s.editor().is_dirty());
    }

    #[test]
    fn closing_a_clean_project_needs_no_question() {
        let (_dir, mut s) = session();
        assert!(s.can_close());
        s.handle(UiEvent::CloseRequested);
        assert!(s.frame(None, [0, 0, 0]).close);
    }

    #[test]
    fn closing_with_changes_asks_and_each_answer_does_what_it_says() {
        let (dir, mut s) = session();
        place_coil(&mut s);
        assert!(!s.can_close());

        s.handle(UiEvent::CloseRequested);
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!(f.prompt.as_deref(), Some("Save changes to Sample: start circuit before closing?"));
        assert!(!f.close);
        // Other input is ignored while the question is open.
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert!(s.editor().is_dirty());

        s.handle(UiEvent::Confirm { choice: Choice::Cancel });
        let f = s.frame(None, [0, 0, 0]);
        assert!(f.prompt.is_none() && !f.close && f.dirty);

        s.handle(UiEvent::CloseRequested);
        s.handle(UiEvent::Confirm { choice: Choice::Save });
        assert!(s.frame(None, [0, 0, 0]).close);
        assert!(ecad_project::load(dir.path()).unwrap().device_by_tag("-K2").is_some());
    }

    #[test]
    fn discarding_on_close_leaves_the_folder_as_it_was() {
        let (dir, mut s) = session();
        place_coil(&mut s);
        s.handle(UiEvent::CloseRequested);
        s.handle(UiEvent::Confirm { choice: Choice::Discard });
        assert!(s.can_close() && s.frame(None, [0, 0, 0]).close);
        assert!(ecad_project::load(dir.path()).unwrap().device_by_tag("-K2").is_none());
    }

    #[test]
    fn new_creates_an_empty_project_and_open_switches_back() {
        let (first, mut s) = session();
        let other = tempfile::tempdir().unwrap();
        let path = other.path().join("Panel A");
        s.handle(UiEvent::New { path: path.clone() });
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!(f.title, "Panel A");
        assert_eq!(s.editor().project().functions.len(), 0);
        assert_eq!(f.palette.len(), ecad_model::library::iec().len(), "starter symbols are available");
        assert!(path.join("project.json").exists());

        // New into a folder that already has a project is refused.
        s.handle(UiEvent::New { path: first.path().to_owned() });
        assert!(s.frame(None, [0, 0, 0]).status.contains("already contains a project"));

        s.handle(UiEvent::Open { path: first.path().to_owned() });
        assert_eq!(s.editor().project().name, "Sample: start circuit");
        assert_eq!(s.dir(), first.path());
    }

    #[test]
    fn opening_with_unsaved_changes_asks_first() {
        let (_first, mut s) = session();
        let other = tempfile::tempdir().unwrap();
        s.handle(UiEvent::New { path: other.path().join("B") });
        place_coil(&mut s);
        s.handle(UiEvent::Open { path: other.path().join("missing") });
        assert!(s.frame(None, [0, 0, 0]).prompt.is_some());
        s.handle(UiEvent::Confirm { choice: Choice::Discard });
        let f = s.frame(None, [0, 0, 0]);
        assert!(f.status.contains("project.json"), "a failed open says why: {}", f.status);
        assert_eq!(s.editor().project().name, "B", "and keeps the current project open");
    }

    #[test]
    fn the_side_panel_shows_and_edits_the_selection() {
        let (_dir, mut s) = session();
        let (x, y) = s.view().to_screen(Point::new(0.2, 26.0));
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        assert_eq!(
            s.frame(None, [0, 0, 0]).selection,
            Some(SelectionInfo::Wire {
                number: Some("W2".into()),
                from: "-S1:14".into(),
                to: "-K1:A1".into(),
                potential: None,
                warning: None,
                cross_section: String::new(),
                colour: String::new(),
                cable: String::new(),
                core: String::new(),
                bent: false,
                length: None,
            })
        );
        s.handle(UiEvent::TidyWires);
        assert_eq!(s.frame(None, [0, 0, 0]).status, "No wire needed moving");
        s.handle(UiEvent::NumberWire { number: "W1".into() });
        assert_eq!(s.frame(None, [0, 0, 0]).status, "wire number `W1` is already used");
        s.handle(UiEvent::NumberWire { number: "102".into() });
        assert!(
            matches!(s.frame(None, [0, 0, 0]).selection, Some(SelectionInfo::Wire { number: Some(n), .. }) if n == "102")
        );
    }

    #[test]
    fn pages_are_added_shown_renamed_moved_and_deleted() {
        let (_dir, mut s) = session();
        let first = s.frame(None, [0, 0, 0]);
        let page1 = first.page;
        s.handle(UiEvent::AddPage);
        let f = s.frame(Some(first.revision), [0, 0, 0]);
        assert_eq!(f.pages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["1", "2"]);
        assert_ne!(f.page, page1, "the new page is shown");
        assert!(f.base.is_some(), "switching pages redraws");
        assert_eq!(s.editor().project().functions_on(f.page).count(), 0);

        s.handle(UiEvent::RenamePage { name: "1".into() });
        assert_eq!(s.frame(None, [0, 0, 0]).status, "page `1` already exists");
        s.handle(UiEvent::RenamePage { name: "2a".into() });
        s.handle(UiEvent::DescribePage { text: "Motor".into() });
        s.handle(UiEvent::MovePage { delta: -1 });
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!(f.pages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["2a", "1"]);
        assert_eq!(f.pages[0].description, "Motor");

        // Place something on page 2a, then delete the page: it all goes, and undo brings it back.
        place_coil(&mut s);
        s.handle(UiEvent::DeletePage);
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!(f.pages.len(), 1);
        assert_eq!(f.page, page1);
        assert!(s.editor().project().device_by_tag("-K2").is_none());
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.editor().project().pages.len(), 2);
        assert!(s.editor().project().device_by_tag("-K2").is_some());

        // Undo everything; then the last page can't be deleted.
        for _ in 0..5 {
            s.handle(UiEvent::Key { key: KeyName::Undo });
        }
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!(f.pages.len(), 1);
        assert_eq!(f.page, page1, "undoing 'Add page' while it was shown went back to page 1");
        assert!(!f.dirty, "back where we started");
        s.handle(UiEvent::DeletePage);
        assert_eq!(s.frame(None, [0, 0, 0]).status, "A project needs at least one page");
    }

    #[test]
    fn switching_pages_does_not_count_as_a_change() {
        let (_dir, mut s) = session();
        s.handle(UiEvent::AddPage);
        s.handle(UiEvent::Save);
        let pages = s.frame(None, [0, 0, 0]).pages;
        s.handle(UiEvent::ShowPage { id: pages[0].id });
        s.handle(UiEvent::ShowPage { id: pages[1].id });
        assert!(!s.frame(None, [0, 0, 0]).dirty);
    }

    #[test]
    fn a_layout_page_lists_unplaced_devices_and_places_one() {
        let dir = tempfile::tempdir().unwrap();
        ecad_project::save(&ecad_model::reference::reference_project().unwrap(), dir.path()).unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        s.handle(UiEvent::Resize { width: 1200.0, height: 800.0 });
        assert!(s.frame(None, [0, 0, 0]).layout.is_none(), "the first page is a schematic");
        let l7 = s.editor().project().pages.values().find(|p| p.name == "L7").unwrap().id;
        s.handle(UiEvent::ShowPage { id: l7 });
        let f = s.frame(None, [0, 0, 0]);
        let layout = f.layout.unwrap();
        assert_eq!((layout.width, layout.height, layout.scale), (895.0, 1870.0, 10.0));
        let fan = layout.unplaced.iter().find(|d| d.tag == "P3MS1").unwrap();
        assert_eq!(fan.size, "", "its parts have no size");
        assert!(!layout.unplaced.iter().any(|d| d.tag == "P2QF1"), "already placed");

        // Pick it from the list and click on the plate.
        s.handle(UiEvent::Tool { tool: format!("place-on-panel:{}", fan.id) });
        assert_eq!(s.frame(None, [0, 0, 0]).tool, format!("place-on-panel:{}", fan.id));
        let frame = s.editor().project().panel_frame(l7).unwrap();
        let (x, y) = s.view().to_screen(frame.to_paper(Point::new(700.0, 1510.0)));
        s.handle(UiEvent::PointerMove { x, y });
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        let f = s.frame(None, [0, 0, 0]);
        assert!(!f.layout.unwrap().unplaced.iter().any(|d| d.tag == "P3MS1"));
        let Some(SelectionInfo::PanelItem { kind, tag, size, .. }) = f.selection else {
            panic!("the footprint is selected")
        };
        assert_eq!((kind.as_str(), tag.as_str()), ("device", "P3MS1"));
        assert!(size.starts_with("unknown"), "{size}");

        // A new layout page, then its plate made bigger.
        s.handle(UiEvent::AddLayoutPage { width: 600.0, height: 800.0 });
        s.handle(UiEvent::PanelSize { width: 800.0, height: 1200.0 });
        let layout = s.frame(None, [0, 0, 0]).layout.unwrap();
        assert_eq!((layout.width, layout.height), (800.0, 1200.0));
    }

    #[test]
    fn a_coil_lists_its_contacts_and_a_contact_its_coil() {
        let dir = tempfile::tempdir().unwrap();
        ecad_project::save(&ecad_model::sample::with_contacts().unwrap(), dir.path()).unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        s.handle(UiEvent::Resize { width: 800.0, height: 600.0 });
        let click = |s: &mut Session, p: Point| {
            let (x, y) = s.view().to_screen(p);
            s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
            s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        };
        click(&mut s, Point::new(2.0, 12.0)); // the coil -K1
        let f = s.frame(None, [0, 0, 0]);
        let Some(SelectionInfo::Device { role, references, .. }) = f.selection else { panic!("coil selected") };
        assert_eq!(role, "main");
        let labels: Vec<&str> = references.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels.len(), 2);
        assert!(labels[0].starts_with("13-14 NO 2.") && labels[1].starts_with("21-22 NC 2."), "{labels:?}");
        assert_eq!(f.contact_palette.len(), 3, "NO, NC and 3-pole main contacts");

        // Add a third contact on page 2 from the side panel.
        s.handle(UiEvent::AddContact { symbol: "iec.contact_no".into() });
        assert_eq!(s.frame(None, [0, 0, 0]).tool, "contact:iec.contact_no");
        s.handle(UiEvent::ShowPage { id: references[0].page });
        click(&mut s, Point::new(0.0, 60.0));
        let f = s.frame(None, [0, 0, 0]);
        let Some(SelectionInfo::Device { role, references, tag, .. }) = f.selection else { panic!("contact selected") };
        assert_eq!((role.as_str(), tag.as_str()), ("contact", "-K1"));
        assert!(references[0].label.starts_with("Coil at 1."), "{references:?}");
    }

    #[test]
    fn wires_show_their_potential_and_points_list_their_other_drawings() {
        let dir = tempfile::tempdir().unwrap();
        ecad_project::save(&ecad_model::sample::with_potentials().unwrap(), dir.path()).unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        s.handle(UiEvent::Resize { width: 800.0, height: 600.0 });
        let click = |s: &mut Session, p: Point| {
            let (x, y) = s.view().to_screen(p);
            s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
            s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        };
        click(&mut s, Point::new(0.2, 56.0)); // W1, from L+
        let Some(SelectionInfo::Wire { potential, warning, .. }) = s.frame(None, [0, 0, 0]).selection else {
            panic!("wire selected")
        };
        assert_eq!((potential.as_deref(), warning), (Some("L+"), None));

        click(&mut s, Point::new(0.0, 64.0)); // the L+ point itself
        let Some(SelectionInfo::Device { role, references, .. }) = s.frame(None, [0, 0, 0]).selection else {
            panic!("point selected")
        };
        assert_eq!(role, "potential");
        assert_eq!(references.len(), 1, "L+ is also drawn on page 2");
        assert!(references[0].label.starts_with("Also at 2."), "{references:?}");
    }

    #[test]
    fn parts_are_imported_assigned_and_exported() {
        let (dir, mut s) = session();
        let csv = dir.path().join("vendor.csv");
        std::fs::write(&csv, "Part number;Manufacturer;Description\nEX-PB-GRN;Example;Pushbutton, green, 1 NO\nEX-LAMP;Example;Pilot lamp\n")
            .unwrap();
        s.handle(UiEvent::ImportParts { path: csv.clone() });
        // M9: previewed first, nothing changed until confirmed.
        assert!(
            s.frame(None, [0, 0, 0]).status.starts_with("Import preview: 2 rows read: 1 added"),
            "{}",
            s.frame(None, [0, 0, 0]).status
        );
        assert_eq!(s.frame(None, [0, 0, 0]).parts.len(), 3);
        s.handle(UiEvent::ConfirmProductChange { confirm_safety: false });
        assert_eq!(s.frame(None, [0, 0, 0]).status, "Imported 1 new parts, updated 0");
        assert_eq!(s.frame(None, [0, 0, 0]).parts.len(), 4);
        s.handle(UiEvent::ImportParts { path: csv });
        assert!(s.frame(None, [0, 0, 0]).status.starts_with("Nothing new"));

        // Select -K1 and give it two auxiliary blocks.
        let aux = s.editor.project().part_by_number("EX-AUX-1NO1NC").unwrap().id;
        let (x, y) = s.view().to_screen(Point::new(2.0, 12.0));
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        s.handle(UiEvent::AddDevicePart { product: aux });
        s.handle(UiEvent::AddDevicePart { product: aux });
        let Some(SelectionInfo::Device { parts, .. }) = s.frame(None, [0, 0, 0]).selection else { panic!() };
        let summary: Vec<(String, u32)> = parts.iter().map(|p| (p.number.clone(), p.quantity)).collect();
        assert_eq!(summary, [("EX-CT-24DC".to_owned(), 1), ("EX-AUX-1NO1NC".to_owned(), 2)]);
        s.handle(UiEvent::SetDevicePartQuantity { product: aux, quantity: 1 });
        s.handle(UiEvent::RemovePart { product: aux });
        assert_eq!(s.frame(None, [0, 0, 0]).status, "part `Example EX-AUX-1NO1NC` is used by -K1");

        let out = dir.path().join("reports");
        s.handle(UiEvent::ExportReports { path: out.clone() });
        assert_eq!(s.frame(None, [0, 0, 0]).status, format!("Wrote 3 reports to {}", out.display()));
        let bom = std::fs::read_to_string(out.join("bom.csv")).unwrap();
        assert!(bom.contains("EX-AUX-1NO1NC,Example,Auxiliary contact block 1 NO + 1 NC,1,-K1"), "{bom}");
    }

    #[test]
    fn drawings_are_exported_as_pdf_dxf_dwg_png_and_svg() {
        let (dir, mut s) = session();
        let out = dir.path().join("drawings");
        s.handle(UiEvent::ExportDrawings { path: out.clone() });
        assert_eq!(
            s.frame(None, [0, 0, 0]).status,
            format!("Wrote drawings.pdf and 4 page files to {}", out.display())
        );
        for name in ["drawings.pdf", "page-1.dxf", "page-1.dwg", "page-1.png", "page-1.svg"] {
            assert!(std::fs::metadata(out.join(name)).is_ok_and(|m| m.len() > 1000), "{name}");
        }
    }

    #[test]
    fn terminals_are_numbered_per_strip_and_renumbered() {
        let (_dir, mut s) = session();
        let click = |s: &mut Session, p: Point| {
            let (x, y) = s.view().to_screen(p);
            s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
            s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        };
        // A new strip from the toolbar starts at terminal 1.
        s.handle(UiEvent::Tool { tool: "iec.terminal".into() });
        click(&mut s, Point::new(40.0, 40.0));
        let device = |s: &Session| match s.frame(None, [0, 0, 0]).selection {
            Some(SelectionInfo::Device { tag, terminal, references, role, .. }) => (tag, terminal, references, role),
            other => panic!("{other:?}"),
        };
        let (tag, terminal, _, role) = device(&s);
        assert_eq!((tag.as_str(), terminal.as_deref(), role.as_str()), ("-X1", Some("1"), "terminal"));
        // "Add terminal" from the side panel gives the next number.
        s.handle(UiEvent::AddContact { symbol: "iec.terminal".into() });
        click(&mut s, Point::new(60.0, 40.0));
        let (_, terminal, references, _) = device(&s);
        assert_eq!(terminal.as_deref(), Some("2"));
        assert!(references[0].label.starts_with("Terminal 1 at 1."), "{references:?}");
        // Numbers are unique on the strip.
        s.handle(UiEvent::RenumberTerminal { number: "1".into() });
        assert_eq!(s.frame(None, [0, 0, 0]).status, "-X1:1 already exists");
        s.handle(UiEvent::RenumberTerminal { number: "10".into() });
        assert_eq!(device(&s).1.as_deref(), Some("10"));
        assert_eq!(s.editor().undo_label(), Some("Renumber -X1:2 to 10"));
    }

    #[test]
    fn plc_channels_get_the_next_number_and_address_and_edit_their_properties() {
        let (_dir, mut s) = session();
        let click = |s: &mut Session, p: Point| {
            let (x, y) = s.view().to_screen(p);
            s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
            s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        };
        let plc = |s: &Session| match s.frame(None, [0, 0, 0]).selection {
            Some(SelectionInfo::Device { tag, role, plc: Some(plc), references, .. }) => (tag, role, plc, references),
            other => panic!("{other:?}"),
        };
        assert_eq!(s.frame(None, [0, 0, 0]).channel_palette.len(), 4);
        s.handle(UiEvent::Tool { tool: "iec.plc_di".into() });
        click(&mut s, Point::new(40.0, 40.0));
        let (tag, role, info, _) = plc(&s);
        assert_eq!((tag.as_str(), role.as_str()), ("-KF1", "plc"));
        assert_eq!((info.kind.as_str(), info.channel.as_str(), info.address.as_str()), ("DI", "0", "I0.0"));
        // "Add digital input" from the side panel: the card's next channel and address.
        s.handle(UiEvent::AddContact { symbol: "iec.plc_di".into() });
        click(&mut s, Point::new(80.0, 40.0));
        let (_, _, info, references) = plc(&s);
        assert_eq!((info.channel.as_str(), info.address.as_str()), ("1", "I0.1"));
        assert_eq!(s.editor().undo_label(), Some("Place -KF1:1"));
        assert!(references[0].label.starts_with("DI 0 I0.0 at 1."), "{references:?}");
        // Symbol and comment are set from the panel; an address in use is refused.
        s.handle(UiEvent::SetPlcProperty { key: "symbol".into(), value: " Door_Closed ".into() });
        assert_eq!(plc(&s).2.symbol, "Door_Closed");
        assert_eq!(s.editor().undo_label(), Some("Set symbol of -KF1:1"));
        s.handle(UiEvent::SetPlcProperty { key: "address".into(), value: "I0.0".into() });
        assert_eq!(s.frame(None, [0, 0, 0]).status, "PLC address I0.0 is already used by -KF1:0");
        assert_eq!(plc(&s).2.address, "I0.1");
        s.handle(UiEvent::RenumberTerminal { number: "7".into() });
        assert_eq!(plc(&s).2.channel, "7");
    }

    #[test]
    fn checks_follow_every_change_and_lead_to_the_problem() {
        let (_dir, mut s) = session();
        let before = s.frame(None, [0, 0, 0]).checks.len();
        s.handle(UiEvent::Tool { tool: "iec.coil".into() });
        let (x, y) = s.view().to_screen(Point::new(120.0, 40.0));
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        s.handle(UiEvent::Key { key: KeyName::Escape });
        s.handle(UiEvent::PointerDown { x: 1.0, y: 1.0, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x: 1.0, y: 1.0, button: Button::Primary });
        let f = s.frame(None, [0, 0, 0]);
        let new: Vec<&str> = f.checks.iter().map(|c| c.message.as_str()).collect();
        assert_eq!(f.checks.len(), before + 3, "{new:?}");
        let index = f.checks.iter().position(|c| c.message == "-K2:A1 is not connected").unwrap();
        assert_eq!(f.checks[index].severity, "warning");
        assert!(f.selection.is_none());
        s.handle(UiEvent::ShowCheck { index });
        let f = s.frame(None, [0, 0, 0]);
        assert!(matches!(f.selection, Some(SelectionInfo::Device { ref tag, .. }) if tag == "-K2"));
        assert!(f.status.ends_with("-K2:A1 is not connected"), "{}", f.status);
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.frame(None, [0, 0, 0]).checks.len(), before);
    }

    #[test]
    fn schematic_context_selects_the_clicked_object_without_editing() {
        let (_dir, mut s) = session();
        let fingerprint = s.editor().project().content_hash().unwrap();
        let page = s.editor().page();
        let device = s.editor().project().functions_on(page).next().unwrap();
        let device_id = device.id;
        let (x, y) = s.view.to_screen(device.position);
        s.handle(UiEvent::SelectSchematicContext { x, y });
        assert_eq!(s.editor().selection(), Some(Selected::Function(device_id)));

        let connection = s.editor().project().connections_on(page).next().unwrap();
        let id = connection.id;
        let route = s.editor().project().route(connection).unwrap();
        let [a, b] = route
            .windows(2)
            .max_by(|a, b| {
                let length = |p: &[Point]| (p[0].x - p[1].x).hypot(p[0].y - p[1].y);
                length(a).total_cmp(&length(b))
            })
            .unwrap()
        else {
            panic!("expected a wire segment")
        };
        let (x, y) = s.view.to_screen(Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0));
        s.handle(UiEvent::SelectSchematicContext { x, y });
        assert_eq!(s.editor().selection(), Some(Selected::Connection(id)));
        s.handle(UiEvent::SelectSchematicContext { x: -1000.0, y: -1000.0 });
        assert_eq!(s.editor().selection(), None);
        assert_eq!(s.editor().project().content_hash().unwrap(), fingerprint);
        assert!(!s.frame(None, [0, 0, 0]).dirty);
    }

    #[test]
    fn applying_page_details_is_atomic_undoable_and_saved() {
        let (dir, mut s) = session();
        let initial = s.frame(None, [0, 0, 0]);
        s.handle(UiEvent::AddPage);
        let before = s.frame(None, [0, 0, 0]);
        let page = before.page;
        let edit = |page, name: &str| UiEvent::ApplyPageDetails {
            page,
            name: name.into(),
            description: "Motor supply".into(),
            subtitle: "Alimentazione motore".into(),
        };

        s.handle(edit(initial.page, "3"));
        assert_eq!(s.frame(None, [0, 0, 0]).pages, before.pages);
        s.handle(edit(page, "1"));
        assert_eq!(s.frame(None, [0, 0, 0]).status, "page `1` already exists");
        assert_eq!(s.frame(None, [0, 0, 0]).pages, before.pages);

        s.handle(edit(page, "2a"));
        let after = s.frame(None, [0, 0, 0]);
        let updated = after.pages.iter().find(|p| p.id == page).unwrap();
        assert_eq!(updated.name, "2a");
        assert_eq!(updated.description, "Motor supply");
        assert_eq!(updated.subtitle, "Alimentazione motore");
        assert_eq!(after.status, "Page details applied. Save to keep the changes.");
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.frame(None, [0, 0, 0]).pages, before.pages);
        s.handle(UiEvent::Key { key: KeyName::Redo });
        assert_eq!(s.frame(None, [0, 0, 0]).pages, after.pages);
        s.handle(UiEvent::Save);
        let reopened = Session::open(dir.path()).unwrap();
        assert_eq!(reopened.frame(None, [0, 0, 0]).pages, after.pages);
    }

    #[test]
    fn project_settings_page_subtitles_and_the_sheet_grid_are_undoable() {
        let (_dir, mut s) = session();
        let mut info = s.frame(None, [0, 0, 0]).info;
        info.customer = "Example Foods".into();
        info.revisions.push(ecad_model::Revision {
            index: "0".into(),
            change: "First issue".into(),
            ..Default::default()
        });
        s.handle(UiEvent::ProjectInfo { name: "Panel A".into(), info: info.clone() });
        s.handle(UiEvent::SubtitlePage { text: "Circuito di avviamento".into() });
        s.handle(UiEvent::SheetGrid { columns: 8, first_column: 0, rows: 6 });
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!((f.project_name.as_str(), &f.info), ("Panel A", &info));
        assert_eq!(f.pages[0].subtitle, "Circuito di avviamento");
        assert_eq!((f.sheet.columns, f.sheet.first_column, f.sheet.rows), (8, 0, 6));
        assert_eq!(s.editor().undo_label(), Some("Sheet columns and rows"));
        s.handle(UiEvent::SheetGrid { columns: 8, first_column: 0, rows: 30 });
        assert!(s.frame(None, [0, 0, 0]).status.contains("up to 26 rows"));
        for _ in 0..3 {
            s.handle(UiEvent::Key { key: KeyName::Undo });
        }
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!((f.info.customer.as_str(), f.sheet.rows, f.pages[0].subtitle.as_str()), ("", 0, ""));
    }

    #[test]
    fn tia_tags_import_from_a_file_in_one_undo_step_and_go_out_with_the_reports() {
        let dir = tempfile::tempdir().unwrap();
        ecad_project::save(&ecad_model::sample::with_plc().unwrap(), dir.path()).unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        let out = dir.path().join("reports");
        s.handle(UiEvent::ExportReports { path: out.clone() });
        let file = out.join(ecad_exchange::tia::FILE_NAME);
        let mut tags = ecad_exchange::tia::read_xlsx(&std::fs::read(&file).unwrap()).unwrap().tags;
        for t in &mut tags {
            t.name = format!("{}_x", t.name);
        }
        std::fs::write(&file, ecad_exchange::tia::to_xlsx(&tags).unwrap()).unwrap();
        s.handle(UiEvent::ImportTiaTags { path: file.clone() });
        assert_eq!(s.frame(None, [0, 0, 0]).status, format!("Updated {} PLC channels", tags.len()));
        assert_eq!(s.editor().undo_label(), Some("Import TIA Portal tags"));
        let symbols = |s: &Session| {
            let p = s.editor().project();
            let mut v: Vec<String> =
                p.functions.values().map(|f| p.property(f, ecad_model::SYMBOL).to_owned()).collect();
            v.retain(|x| !x.is_empty());
            v.sort();
            v
        };
        assert!(symbols(&s).iter().all(|x| x.ends_with("_x")), "{:?}", symbols(&s));
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert!(symbols(&s).iter().all(|x| !x.ends_with("_x")));
        s.handle(UiEvent::ImportTiaTags { path: out.join("bom.csv") });
        assert!(s.frame(None, [0, 0, 0]).status.starts_with("Import failed:"));
        // Exporting again, from a project whose channels have no addresses: the table is
        // replaced and the reasons shown.
        let mut bare = ecad_model::sample::with_plc().unwrap();
        let ids: Vec<_> = bare
            .functions
            .values()
            .filter(|f| !bare.property(f, ecad_model::ADDRESS).is_empty())
            .map(|f| f.id)
            .collect();
        for id in ids {
            let mut properties = bare.properties_of(bare.function(id).unwrap());
            properties.remove(ecad_model::ADDRESS);
            bare.apply(ecad_model::Command::SetProperties { id, properties }).unwrap();
        }
        let other = tempfile::tempdir().unwrap();
        ecad_project::save(&bare, other.path()).unwrap();
        let mut s = Session::open(other.path()).unwrap();
        s.handle(UiEvent::ExportReports { path: out.clone() });
        let status = s.frame(None, [0, 0, 0]).status;
        assert!(status.contains("PLC channels not in the TIA tag table: -KF1:0 (no address)"), "{status}");
        assert!(ecad_exchange::tia::read_xlsx(&std::fs::read(&file).unwrap()).unwrap().tags.is_empty());
    }

    #[test]
    fn wire_length_settings_are_set_undoably_and_checked() {
        let (_dir, mut s) = session();
        let settings = ecad_model::WireLengthSettings { spare_per_end: 100.0, round_to: 10.0 };
        s.handle(UiEvent::WireLengths { settings });
        assert_eq!(s.frame(None, [0, 0, 0]).wire_lengths, settings);
        assert_eq!(s.editor().undo_label(), Some("Wire lengths"));
        s.handle(UiEvent::WireLengths {
            settings: ecad_model::WireLengthSettings { spare_per_end: -5.0, round_to: 10.0 },
        });
        assert!(s.frame(None, [0, 0, 0]).status.contains("0 to 10000 mm"));
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert_eq!(s.frame(None, [0, 0, 0]).wire_lengths, ecad_model::WireLengthSettings::default());
    }

    #[test]
    fn naming_by_page_tags_new_devices_and_numbers_wires_per_potential() {
        let (_dir, mut s) = session();
        s.handle(UiEvent::Naming { naming: ecad_model::Naming::by_page() });
        assert_eq!(s.frame(None, [0, 0, 0]).naming, ecad_model::Naming::by_page());
        s.handle(UiEvent::PreviewRenumbering { scope: RenumberScope::Wires });
        let preview = s.frame(None, [0, 0, 0]).renumbering.unwrap();
        assert_eq!(preview.changes.len(), 3, "{preview:?}");
        assert!(
            s.editor()
                .project()
                .connections
                .values()
                .all(|c| c.wire_number.as_deref().is_some_and(|n| n.starts_with('W'))),
            "nothing changes before confirming"
        );
        s.handle(UiEvent::ConfirmRenumbering);
        assert_eq!(s.frame(None, [0, 0, 0]).status, "Renumbered 3");
        assert!(s.frame(None, [0, 0, 0]).renumbering.is_none());
        let mut numbers: Vec<String> =
            s.editor().project().connections.values().filter_map(|c| c.wire_number.clone()).collect();
        numbers.sort();
        assert_eq!(numbers, ["101", "L+", "M"]);
        s.handle(UiEvent::Tool { tool: "iec.coil".into() });
        let (x, y) = s.view().to_screen(Point::new(120.0, 40.0));
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        assert!(
            matches!(s.frame(None, [0, 0, 0]).selection, Some(SelectionInfo::Device { ref tag, .. }) if tag == "1K1")
        );
        s.handle(UiEvent::Naming {
            naming: ecad_model::Naming { tag_format: "{page}".into(), ..ecad_model::Naming::by_page() },
        });
        assert!(s.frame(None, [0, 0, 0]).status.contains("needs one {n}"), "{}", s.frame(None, [0, 0, 0]).status);
    }

    #[test]
    fn a_black_box_is_made_placed_and_undone() {
        let (_dir, mut s) = session();
        s.handle(UiEvent::CreateBlackBox { spec: ecad_model::library::BlackBox::default() });
        assert!(s.frame(None, [0, 0, 0]).status.contains("at least one terminal"));
        let spec = ecad_model::library::BlackBox {
            description: "Safety module".into(),
            tag_prefix: "-KF".into(),
            top: vec!["A1".into(), "S11".into(), "S12".into()],
            bottom: vec!["A2".into(), "13".into(), "14".into()],
            ..Default::default()
        };
        s.handle(UiEvent::CreateBlackBox { spec });
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!(f.tool, "box.1");
        assert!(f.palette.iter().any(|i| i.id == "box.1" && i.category == "Black boxes"));
        let (x, y) = s.view().to_screen(Point::new(120.0, 40.0));
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        assert!(
            matches!(s.frame(None, [0, 0, 0]).selection, Some(SelectionInfo::Device { ref tag, .. }) if tag == "-KF1")
        );
        // Undo the placing, then the symbol itself.
        s.handle(UiEvent::Key { key: KeyName::Undo });
        s.handle(UiEvent::Key { key: KeyName::Undo });
        assert!(!s.frame(None, [0, 0, 0]).palette.iter().any(|i| i.id == "box.1"));
    }

    #[test]
    fn wires_get_a_cross_section_colour_and_cable_core() {
        let (_dir, mut s) = session();
        s.handle(UiEvent::AddCable {
            tag: "-W1".into(),
            kind: "3G1,5".into(),
            cores: 3,
            shielded: false,
            core_size: None,
        });
        assert_eq!(s.frame(None, [0, 0, 0]).cables.len(), 1);
        // Select W2 (-S1 to -K1) and put it in the cable.
        let (x, y) = s.view().to_screen(Point::new(0.0, 26.0));
        s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
        s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        let spec = |cable: &str, core: &str| UiEvent::WireSpec {
            cross_section: "1,5".into(),
            colour: "bu".into(),
            cable: cable.into(),
            core: core.into(),
        };
        s.handle(spec("-W9", "1"));
        assert_eq!(s.frame(None, [0, 0, 0]).status, "there is no cable `-W9`");
        s.handle(spec("-W1", "1"));
        let f = s.frame(None, [0, 0, 0]);
        let Some(SelectionInfo::Wire { cross_section, colour, cable, core, .. }) = f.selection else { panic!("wire") };
        assert_eq!((cross_section.as_str(), colour.as_str(), cable.as_str(), core.as_str()), ("1,5", "BU", "-W1", "1"));
        assert_eq!(f.cables[0].used, 1);
        let id = f.cables[0].id;
        s.handle(UiEvent::RemoveCable { id });
        assert_eq!(s.frame(None, [0, 0, 0]).status, "cable -W1 still has wires in it");
        s.handle(UiEvent::UpdateCable {
            id,
            tag: "-W2".into(),
            kind: "3G1,5".into(),
            cores: 3,
            shielded: true,
            core_size: None,
        });
        assert_eq!(s.frame(None, [0, 0, 0]).cables[0].tag, "-W2");
    }

    #[test]
    fn a_box_is_drawn_labelled_moved_and_deleted() {
        let (_dir, mut s) = session();
        s.handle(UiEvent::Tool { tool: "box".into() });
        let drag = |s: &mut Session, a: Point, b: Point| {
            let (x, y) = s.view().to_screen(a);
            s.handle(UiEvent::PointerDown { x, y, button: Button::Primary });
            let (x, y) = s.view().to_screen(b);
            s.handle(UiEvent::PointerMove { x, y });
            s.handle(UiEvent::PointerUp { x, y, button: Button::Primary });
        };
        // Around -K1 (at 0, 12).
        drag(&mut s, Point::new(-12.0, 0.0), Point::new(12.0, 24.0));
        let f = s.frame(None, [0, 0, 0]);
        assert_eq!(f.tool, "select");
        let Some(SelectionInfo::Box { devices, .. }) = f.selection else { panic!("box selected") };
        assert_eq!(devices, ["-K1"]);
        s.handle(UiEvent::LabelBox { text: "+A1".into() });
        assert!(
            matches!(s.frame(None, [0, 0, 0]).selection, Some(SelectionInfo::Box { ref label, .. }) if label == "+A1")
        );
        // -K1 is in +A1 now.
        let k1 = s.editor().project().functions.values().find(|f| f.symbol.0 == "iec.coil").unwrap().id;
        assert_eq!(s.editor().project().box_labels(k1), ["+A1"]);
        // Drag its left edge 8 mm to the left: the box moves, one undo step.
        drag(&mut s, Point::new(-12.0, 8.0), Point::new(-20.0, 8.0));
        let b = s.editor().project().boxes.values().next().unwrap().clone();
        assert_eq!((b.min.x, b.max.x), (-20.0, 4.0));
        assert_eq!(s.editor().undo_label(), Some("Move box +A1"));
        s.handle(UiEvent::Key { key: KeyName::Delete });
        assert!(s.editor().project().boxes.is_empty());
    }

    #[test]
    fn events_round_trip_as_json() {
        let ev: UiEvent = serde_json::from_str(r#"{"type":"pointerDown","x":1,"y":2,"button":"primary"}"#).unwrap();
        assert_eq!(ev, UiEvent::PointerDown { x: 1.0, y: 2.0, button: Button::Primary });
        let ev: UiEvent = serde_json::from_str(r#"{"type":"confirm","choice":"discard"}"#).unwrap();
        assert_eq!(ev, UiEvent::Confirm { choice: Choice::Discard });
        let (_dir, s) = session();
        let json = serde_json::to_value(s.frame(None, [0, 0, 0])).unwrap();
        assert!(json["base"].as_array().is_some_and(|b| !b.is_empty()));
        assert_eq!(json["tool"], "select");
    }
}
