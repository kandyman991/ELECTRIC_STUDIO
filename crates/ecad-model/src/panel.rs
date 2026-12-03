//! Layouts: a page can show a cabinet mounting plate, a cabinet door or a machine at scale
//! instead of a schematic (M5, extended in M15): DIN rails, cable ducts, mechanical
//! components, the devices drawn as their real footprints or front views, locations (a cabinet,
//! a junction box) on a machine, and cable routes.
//!
//! Coordinates on a layout are millimetres from its lower-left corner. A device's footprint comes
//! from the sizes of its catalogue parts (see [`Project::device_size`]); a missing size is
//! reported, never invented (the drawing marks a placeholder).

use crate::geometry::Point;
use crate::project::{CableId, DeviceId, LocationId, PageId, PanelItemId, Project};
use crate::symbol::Role;
use serde::{Deserialize, Serialize};

/// Width of a TS 35 DIN rail, in mm.
pub const RAIL_WIDTH: f64 = 35.0;
/// The footprint drawn for a device whose parts have no size, in mm (one module wide).
pub const UNKNOWN_SIZE: (f64, f64) = (18.0, 45.0);

/// What a layout page shows (M15). A page saved before M15 is a plate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayoutKind {
    /// A cabinet mounting plate: rails, ducts, device footprints.
    #[default]
    Plate,
    /// A cabinet door: device front views, cut-outs and mounting holes, dimensions.
    Door,
    /// A machine: field devices, junction boxes and cabinets as locations, cable routes, over an
    /// underlay of the machine drawing.
    Machine,
}

impl LayoutKind {
    pub const ALL: [LayoutKind; 3] = [LayoutKind::Plate, LayoutKind::Door, LayoutKind::Machine];
    pub fn is_plate(&self) -> bool {
        *self == LayoutKind::Plate
    }
    pub fn name(self) -> &'static str {
        match self {
            LayoutKind::Plate => "plate",
            LayoutKind::Door => "door",
            LayoutKind::Machine => "machine",
        }
    }
    pub fn parse(s: &str) -> Option<LayoutKind> {
        LayoutKind::ALL.into_iter().find(|k| k.name() == s.trim())
    }
}

/// The layout shown on a layout page: its outline, what it is and where it is installed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    /// Plate, door or machine area width and height in mm.
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "LayoutKind::is_plate")]
    pub kind: LayoutKind,
    /// The canonical location the layout shows (`+CAB.P`, `+CAB.D`, `+CONV`): devices installed
    /// there or below it, not yet placed, are its "not placed yet" equipment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationId>,
    /// The band along every edge that can't take equipment or cut-outs, mm: the usable
    /// mounting area is the outline less this margin.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub margin: f64,
}

impl Panel {
    /// A plate of this size, no location, no margin: what layouts were before M15.
    pub fn new(width: f64, height: f64) -> Self {
        Panel { width, height, kind: LayoutKind::Plate, location: None, margin: 0.0 }
    }
    /// Whether it uses anything a format 7 reader doesn't know.
    pub fn is_extended(&self) -> bool {
        !self.kind.is_plate() || self.location.is_some() || self.margin != 0.0
    }
    /// The usable area (`min`, `max`), mm.
    pub fn usable(&self) -> (Point, Point) {
        (Point::new(self.margin, self.margin), Point::new(self.width - self.margin, self.height - self.margin))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PanelItemKind {
    /// A DIN rail (TS 35).
    Rail,
    /// A cable duct, `width` across and `depth` deep (`60 x 80`).
    Duct { width: f64, depth: f64 },
    /// A device's footprint (plate, machine) or front view (door).
    Device { device: DeviceId },
    /// A mechanical component or accessory that is no device (an end stop, a bracket, a
    /// terminal marker carrier, a fan grille), drawn with its product's size (M15). Counted in
    /// the BOM through its location's products, never through the layout.
    Product { product: crate::ProductId },
    /// A location shown on a machine layout (a cabinet, a junction box), drawn with the size
    /// of its enclosure product (M15): cable routes start and end at it for the devices inside.
    Location { location: LocationId },
}

/// Something on a mounting plate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelItem {
    pub id: PanelItemId,
    pub page: PageId,
    pub kind: PanelItemKind,
    /// Lower-left corner on the plate, mm.
    pub at: Point,
    /// Length of a rail or duct, mm (devices take theirs from their parts).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub length: f64,
    /// Runs up the plate instead of across (a device is turned a quarter).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vertical: bool,
    /// Turned half a turn (M15): with `vertical`, the four orientations. A turn swaps which
    /// side each clearance is on; the outline is the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turned: bool,
    /// The catalogue part of a rail or duct, for the cut list, by number as people read it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub part: String,
    /// The same product by id (M9): set by an explicit, previewed migration, never guessed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<crate::ProductId>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

impl PanelItem {
    /// Whether it uses anything a format 7 reader doesn't know.
    pub fn is_extended(&self) -> bool {
        self.turned || matches!(self.kind, PanelItemKind::Product { .. } | PanelItemKind::Location { .. })
    }
    /// Its rotation in degrees counter-clockwise: 0, 90, 180 or 270.
    pub fn rotation(&self) -> u16 {
        u16::from(self.vertical) * 90 + u16::from(self.turned) * 180
    }
}

/// A cable's route on a machine layout and its lengths (M15). Lengths are millimetres; reports
/// print metres. The route length is calculated from the points; the allowance and the
/// installed length are entered by a person and always shown apart from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CableRoute {
    pub cable: CableId,
    /// The machine layout the route is drawn on, with its points (layout mm), at least two.
    /// None: no route drawn (only an allowance or installed length entered).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point>,
    /// Added to the route length for terminations, loops and rises in the cabinet, mm.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub allowance: f64,
    /// A length entered by a person (measured on site, specified), mm: never calculated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<f64>,
}

impl CableRoute {
    /// The calculated length along the points, mm.
    pub fn route_length(&self) -> f64 {
        self.points.windows(2).map(|w| ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt()).sum()
    }
}

/// Scales a plate is drawn at, largest drawing first (1:1, 1:2 …).
const SCALES: [f64; 9] = [1.0, 2.0, 2.5, 5.0, 10.0, 15.0, 20.0, 25.0, 50.0];
/// Space kept around the plate on paper, and under it for the note, in mm.
const MARGIN: f64 = 8.0;
pub const NOTE_SPACE: f64 = 8.0;

/// How a layout page's plate sits on the sheet: plate millimetres to paper millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelFrame {
    /// The plate's lower-left corner on paper.
    pub origin: Point,
    /// 10 for 1:10.
    pub scale: f64,
}

impl PanelFrame {
    pub fn to_paper(&self, p: Point) -> Point {
        Point::new(self.origin.x + p.x / self.scale, self.origin.y + p.y / self.scale)
    }
    pub fn to_plate(&self, p: Point) -> Point {
        Point::new((p.x - self.origin.x) * self.scale, (p.y - self.origin.y) * self.scale)
    }
}

/// Snapping grid on a plate, in mm.
pub const PANEL_GRID: f64 = 5.0;
/// How close (plate mm) a device's middle must come to a rail's centre line to sit on it.
pub const RAIL_SNAP: f64 = 30.0;

impl Project {
    /// Where a layout page's plate is drawn: at the largest standard scale that fits the sheet's
    /// drawing area (inside the frame, above the title block, room under it for the note),
    /// centred. `None` for an ordinary page.
    pub fn panel_frame(&self, page: PageId) -> Option<PanelFrame> {
        let panel = self.panels.get(&page)?;
        let (flo, fhi) = self.sheet.frame();
        let (_, tb) = self.sheet.title_block();
        let top = fhi.y - crate::sheet::COLUMN_BAND - MARGIN;
        let bottom = tb.y + MARGIN + NOTE_SPACE;
        let (aw, ah) = (fhi.x - flo.x - 2.0 * MARGIN, top - bottom);
        let scale = SCALES.into_iter().find(|s| panel.width / s <= aw && panel.height / s <= ah).unwrap_or(100.0);
        let (w, h) = (panel.width / scale, panel.height / scale);
        let origin = Point::new((flo.x + fhi.x) / 2.0 - w / 2.0, bottom + (ah - h) / 2.0);
        Some(PanelFrame { origin, scale })
    }

    /// Where a device placed at `at` (lower-left, plate mm) ends up: on the grid, and with its
    /// middle on the centre line of a rail across the plate that it is near and overlaps.
    pub fn snap_on_panel(&self, page: PageId, device: DeviceId, at: Point, vertical: bool) -> Point {
        let g = |v: f64| (v / PANEL_GRID).round() * PANEL_GRID;
        let at = Point::new(g(at.x), g(at.y));
        let (w, h) = self.device_size(device).0;
        let (w, h) = if vertical { (h, w) } else { (w, h) };
        let middle = at.y + h / 2.0;
        let rail = self
            .panel_items_on(page)
            .into_iter()
            .filter(|i| i.kind == PanelItemKind::Rail && !i.vertical)
            .map(|i| (i, i.at.y + RAIL_WIDTH / 2.0))
            .filter(|(i, centre)| (centre - middle).abs() <= RAIL_SNAP && at.x < i.at.x + i.length && i.at.x < at.x + w)
            .min_by(|a, b| (a.1 - middle).abs().total_cmp(&(b.1 - middle).abs()));
        match rail {
            Some((_, centre)) => Point::new(at.x, centre - h / 2.0),
            None => at,
        }
    }

    /// The items on a layout page: ducts first, then rails, then devices (the order they are
    /// drawn in, each kind by position).
    pub fn panel_items_on(&self, page: PageId) -> Vec<&PanelItem> {
        let mut items: Vec<&PanelItem> = self.panel_items.values().filter(|i| i.page == page).collect();
        let rank = |i: &PanelItem| match i.kind {
            PanelItemKind::Duct { .. } => 0,
            PanelItemKind::Rail => 1,
            PanelItemKind::Location { .. } | PanelItemKind::Product { .. } => 2,
            PanelItemKind::Device { .. } => 3,
        };
        items.sort_by(|a, b| {
            (rank(a), -a.at.y, a.at.x).partial_cmp(&(rank(b), -b.at.y, b.at.x)).unwrap_or(std::cmp::Ordering::Equal)
        });
        items
    }

    /// A device's footprint, width × height in mm, and whether it is known: the widths of its
    /// parts that have a size, each counted as the BOM counts it (a strip's terminal once per
    /// terminal), side by side, as high as the highest. Without sized parts, [`UNKNOWN_SIZE`].
    pub fn device_size(&self, device: DeviceId) -> ((f64, f64), bool) {
        let Ok(d) = self.device(device) else { return (UNKNOWN_SIZE, false) };
        let terminals: Vec<_> =
            self.functions_of(device).filter(|f| self.role(f.id).is_ok_and(|r| r == Role::Terminal)).collect();
        let (mut width, mut height) = (0.0, 0.0f64);
        for r in &d.parts {
            let Some(part) = self.parts.get(&r.product) else { continue };
            let (Some(w), Some(h)) = (part.width, part.height) else { continue };
            let per = match (&r.only, r.per_strip) {
                (_, true) => 1,
                (Some(symbol), false) => terminals.iter().filter(|f| f.symbol == *symbol).count(),
                (None, false) => terminals.len().max(1),
            };
            width += w * f64::from(r.quantity) * per as f64;
            height = height.max(h);
        }
        if width > 0.0 && height > 0.0 { ((width, height), true) } else { (UNKNOWN_SIZE, false) }
    }

    /// An item's box on its plate (`min`, `max`), in mm. An item whose size is unknown gets
    /// [`UNKNOWN_SIZE`] for drawing; [`Project::layout_item_size`] says whether it is known.
    pub fn panel_item_rect(&self, item: &PanelItem) -> (Point, Point) {
        let (along, across) = self
            .machine_block_sizes
            .get(&item.id)
            .map(|s| (s.width, s.height))
            .or_else(|| self.layout_item_size(item))
            .unwrap_or(UNKNOWN_SIZE);
        let (w, h) = if item.vertical { (across, along) } else { (along, across) };
        (item.at, Point::new(item.at.x + w, item.at.y + h))
    }

    /// The layout item that places a device, if it is on a plate.
    pub fn panel_item_of(&self, device: DeviceId) -> Option<&PanelItem> {
        self.panel_items.values().find(|i| i.kind == PanelItemKind::Device { device })
    }

    /// Devices that belong in the cabinet's BOM (they have parts and a real symbol) but are on
    /// no plate yet, by tag. Field devices are among them until placed or left out on purpose:
    /// the list is for the layout editor, not a check.
    pub fn unplaced_devices(&self) -> Vec<DeviceId> {
        let mut out: Vec<&crate::Device> = self
            .devices
            .values()
            .filter(|d| {
                // Drawn devices that need a product, and (M15) devices not drawn yet that have
                // one: a template instance's or a retrofit's equipment before generation.
                let candidate = self.needs_part(d.id) || self.functions_of(d.id).next().is_none();
                !d.parts.is_empty() && candidate && self.panel_item_of(d.id).is_none()
            })
            .collect();
        out.sort_by(|a, b| a.tag.cmp(&b.tag));
        out.into_iter().map(|d| d.id).collect()
    }

    /// Pairs of device, component or location outlines on a page that overlap (touching is
    /// fine).
    pub fn panel_overlaps(&self, page: PageId) -> Vec<(PanelItemId, PanelItemId)> {
        let devices: Vec<(PanelItemId, (Point, Point))> = self
            .panel_items_on(page)
            .into_iter()
            .filter(|i| i.kind.is_solid())
            .map(|i| (i.id, self.panel_item_rect(i)))
            .collect();
        let mut out = Vec::new();
        for (k, (a, (alo, ahi))) in devices.iter().enumerate() {
            for (b, (blo, bhi)) in &devices[k + 1..] {
                let eps = 0.01;
                if alo.x + eps < bhi.x && blo.x + eps < ahi.x && alo.y + eps < bhi.y && blo.y + eps < ahi.y {
                    out.push((*a, *b));
                }
            }
        }
        out
    }

    /// Items on a page that stick out of its plate, or (M15) of its usable area: devices,
    /// components and locations inside the margin, rails and ducts outside the outline.
    pub fn panel_off_plate(&self, page: PageId) -> Vec<PanelItemId> {
        let Some(panel) = self.panels.get(&page) else { return Vec::new() };
        self.panel_items_on(page)
            .into_iter()
            .filter(|i| {
                let (lo, hi) = self.panel_item_rect(i);
                let eps = 0.01;
                let m = if i.kind.is_solid() { panel.margin } else { 0.0 };
                lo.x < m - eps || lo.y < m - eps || hi.x > panel.width - m + eps || hi.y > panel.height - m + eps
            })
            .map(|i| i.id)
            .collect()
    }
}

/// Maximum number of interior corners on one planning path.
pub const MAX_PLAN_WAYPOINTS: usize = 64;

/// User-entered planning details, never a cable or termination assignment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedCableSpec {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cable_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cores: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_mm2: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shielded: Option<bool>,
}

impl PlannedCableSpec {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub(crate) fn validate(&self) -> crate::Result<()> {
        if self.cable_type.len() > 160 || self.cable_type.chars().any(char::is_control) {
            return Err(crate::ModelError::Layout("Enter a single-line cable type of at most 160 bytes.".into()));
        }
        if self.cores == Some(0) || self.area_mm2.is_some_and(|v| !v.is_finite() || v <= 0.0) {
            return Err(crate::ModelError::Layout(
                "Enter positive core count and conductor area, or leave them blank.".into(),
            ));
        }
        Ok(())
    }
}

/// A user-entered outline on a machine overview, not catalogue product geometry.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineBlockSize {
    pub width: f64,
    pub height: f64,
}

impl MachineBlockSize {
    pub fn validate(self) -> crate::Result<()> {
        if [self.width, self.height].iter().all(|v| v.is_finite() && *v > 0.0 && *v <= 1_000_000.0) {
            Ok(())
        } else {
            Err(crate::ModelError::Layout("Enter positive block dimensions, at most 1,000,000 mm.".into()))
        }
    }
}

/// A collapsed functional section in the desktop workspace (not saved in the project).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MachineGroup {
    pub min: Point,
    pub max: Point,
    pub count: usize,
}

/// An intended cable path between two placed blocks. Not a real cable or wire. Endpoint
/// coordinates are derived from the blocks, so a move does not disconnect the path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedCablePath {
    pub id: crate::PlannedPathId,
    pub page: PageId,
    pub from: PanelItemId,
    pub to: PanelItemId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waypoints: Vec<Point>,
    #[serde(default, skip_serializing_if = "PlannedCableSpec::is_empty")]
    pub spec: PlannedCableSpec,
}

impl Panel {
    pub fn contains_plan_point(&self, point: Point) -> bool {
        point.x >= 0.0 && point.x <= self.width && point.y >= 0.0 && point.y <= self.height
    }
}

impl Project {
    pub fn planned_paths_on(&self, page: PageId) -> impl Iterator<Item = &PlannedCablePath> {
        self.planned_paths.values().filter(move |r| r.page == page)
    }

    pub fn planned_path_anchor(&self, page: PageId, item: PanelItemId) -> Option<(Point, Point)> {
        self.panel_items
            .get(&item)
            .filter(|i| {
                i.page == page && matches!(i.kind, PanelItemKind::Device { .. } | PanelItemKind::Location { .. })
            })
            .map(|i| self.panel_item_rect(i))
    }

    pub(crate) fn check_planned_path(&self, path: &PlannedCablePath) -> crate::Result<()> {
        self.check_plan_shape(path)?;
        if self.planned_paths.contains_key(&path.id)
            || self
                .planned_paths_on(path.page)
                .any(|p| (p.from, p.to) == (path.from, path.to) || (p.from, p.to) == (path.to, path.from))
        {
            return Err(crate::ModelError::Layout(
                "A planned path already joins these blocks or uses that identity.".into(),
            ));
        }
        Ok(())
    }

    pub fn machine_device_caption(&self, device: DeviceId) -> Option<String> {
        let d = self.devices.get(&device)?;
        if !d.description.is_empty() {
            return Some(d.description.clone());
        }
        let row = self.requirements.device_links.get(&device).and_then(|id| self.requirements.items.get(id))?;
        Some(if row.description.is_empty() { format!("{:?}", row.kind) } else { row.description.clone() })
    }

    pub fn check_machine_block_size(&self, id: PanelItemId, size: MachineBlockSize) -> crate::Result<()> {
        let item = self.panel_items.get(&id).ok_or(crate::ModelError::NoPanelItem(id))?;
        if self.panels.get(&item.page).map(|p| p.kind) != Some(LayoutKind::Machine)
            || !matches!(item.kind, PanelItemKind::Device { .. } | PanelItemKind::Location { .. })
        {
            return Err(crate::ModelError::Layout(
                "This outline applies only to a machine component or enclosure.".into(),
            ));
        }
        size.validate()
    }

    pub fn check_layout_symbol(&self, id: PanelItemId, symbol: &crate::SymbolId) -> crate::Result<()> {
        let item = self.panel_items.get(&id).ok_or(crate::ModelError::NoPanelItem(id))?;
        if self.panels.get(&item.page).map(|p| p.kind) != Some(LayoutKind::Machine)
            || self.planned_path_anchor(item.page, id).is_none()
        {
            return Err(crate::ModelError::Layout(
                "A workspace symbol applies only to equipment or locations on a machine layout.".into(),
            ));
        }
        let symbol = self.symbol(symbol)?;
        if !symbol.graphics.iter().any(|g| !matches!(g, crate::Graphic::Field { .. })) {
            return Err(crate::ModelError::Layout("Choose a symbol that has visible geometry.".into()));
        }
        Ok(())
    }

    /// Check canonical output as well as command admission.
    pub fn validate_planned_paths(&self) -> crate::Result<()> {
        let mut endpoints = std::collections::BTreeSet::new();
        for (id, path) in &self.planned_paths {
            self.check_plan_shape(path)?;
            if *id != path.id || !endpoints.insert((path.page, path.from.min(path.to), path.from.max(path.to))) {
                return Err(crate::ModelError::Layout("Invalid or duplicate planned cable path.".into()));
            }
        }
        Ok(())
    }

    fn check_plan_shape(&self, path: &PlannedCablePath) -> crate::Result<()> {
        path.spec.validate()?;
        let invalid = |message: &str| crate::ModelError::Layout(message.into());
        let Some(panel) = self.panels.get(&path.page).filter(|p| p.kind == LayoutKind::Machine) else {
            return Err(invalid("Planned cable paths belong on a machine layout."));
        };
        if path.id.0.is_nil()
            || path.from == path.to
            || self.planned_path_anchor(path.page, path.from).is_none()
            || self.planned_path_anchor(path.page, path.to).is_none()
        {
            return Err(invalid("Choose two different blocks on this machine layout."));
        }
        if path.waypoints.len() > MAX_PLAN_WAYPOINTS
            || !path.waypoints.iter().all(|&p| panel.contains_plan_point(p))
            || path.waypoints.windows(2).any(|p| p[0] == p[1])
        {
            return Err(invalid(
                "Planned cable path corners must be finite and inside the layout, with no repeated adjacent corners.",
            ));
        }
        Ok(())
    }

    pub fn machine_section(&self, item: PanelItemId) -> Option<crate::SectionId> {
        let PanelItemKind::Device { device } = self.panel_items.get(&item)?.kind else { return None };
        self.devices.get(&device)?.section
    }

    /// Compact overview blocks centred in the actual extent of each collapsed section.
    pub fn machine_groups(
        &self,
        page: PageId,
        collapsed: &std::collections::BTreeSet<crate::SectionId>,
    ) -> std::collections::BTreeMap<crate::SectionId, MachineGroup> {
        let mut groups = std::collections::BTreeMap::<_, MachineGroup>::new();
        if collapsed.is_empty() {
            return groups;
        }
        for item in self.panel_items_on(page) {
            let Some(section) = self.machine_section(item.id).filter(|id| collapsed.contains(id)) else { continue };
            let Some((lo, hi)) = self.planned_path_anchor(page, item.id) else { continue };
            let g = groups.entry(section).or_insert(MachineGroup { min: lo, max: hi, count: 0 });
            g.min = Point::new(g.min.x.min(lo.x), g.min.y.min(lo.y));
            g.max = Point::new(g.max.x.max(hi.x), g.max.y.max(hi.y));
            g.count += 1;
        }
        for g in groups.values_mut() {
            let at = Point::new(g.min.x / 2.0 + g.max.x / 2.0, g.min.y / 2.0 + g.max.y / 2.0);
            g.min = Point::new(at.x - 31.0, at.y - 12.0);
            g.max = Point::new(at.x + 31.0, at.y + 12.0);
        }
        groups
    }

    /// The drawn path in layout millimetres. Ends stop at the edge facing the next corner.
    pub fn planned_path_points(&self, path: &PlannedCablePath) -> Option<Vec<Point>> {
        self.workspace_path_points(path, &std::collections::BTreeMap::new())
    }

    /// View-only projected endpoints when zones are collapsed. Internal paths disappear;
    /// external paths end at the zone's overview block without changing their real anchors.
    pub fn workspace_path_points(
        &self,
        path: &PlannedCablePath,
        groups: &std::collections::BTreeMap<crate::SectionId, MachineGroup>,
    ) -> Option<Vec<Point>> {
        let group = |item| self.machine_section(item).filter(|id| groups.contains_key(id));
        let ga = group(path.from);
        let gb = group(path.to);
        if ga.is_some() && ga == gb {
            return None;
        }
        let bounds = |item, g: Option<crate::SectionId>| {
            g.and_then(|id| groups.get(&id).map(|g| (g.min, g.max)))
                .or_else(|| self.planned_path_anchor(path.page, item))
        };
        let from = bounds(path.from, ga)?;
        let to = bounds(path.to, gb)?;
        let centre = |(min, max): (Point, Point)| Point::new(min.x / 2.0 + max.x / 2.0, min.y / 2.0 + max.y / 2.0);
        let edge = |bounds, towards: Point| {
            let at = centre(bounds);
            let (min, max) = bounds;
            let (dx, dy) = (towards.x - at.x, towards.y - at.y);
            let scale = ((max.x - min.x) / (2.0 * dx.abs())).min((max.y - min.y) / (2.0 * dy.abs()));
            let fraction = scale.min(1.0);
            Point::new(at.x + dx * fraction, at.y + dy * fraction)
        };
        let mut points = Vec::with_capacity(path.waypoints.len() + 2);
        points.push(edge(from, path.waypoints.first().copied().unwrap_or_else(|| centre(to))));
        points.extend(path.waypoints.iter().copied());
        points.push(edge(to, path.waypoints.last().copied().unwrap_or_else(|| centre(from))));
        Some(points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Command, ModelError};
    use crate::{Part, PartRef};

    fn part(number: &str, size: Option<(f64, f64)>) -> Part {
        Part { width: size.map(|s| s.0), height: size.map(|s| s.1), ..Part::new(number) }
    }

    #[test]
    fn a_layout_page_holds_rails_ducts_and_device_footprints() {
        let mut p = crate::sample::with_terminals().unwrap();
        let page = crate::sample::PAGE_1;
        let k1 = p.function(crate::sample::K1_COIL).unwrap().device;
        let strip = p.function(crate::sample::X2_1).unwrap().device;
        let item = |kind: PanelItemKind, x: f64, y: f64, length: f64| PanelItem {
            id: PanelItemId::new(),
            page,
            kind,
            at: Point::new(x, y),
            length,
            vertical: false,
            turned: false,
            part: String::new(),
            product: None,
        };
        // Items need the page's plate first.
        assert!(matches!(
            p.apply(Command::AddPanelItem(item(PanelItemKind::Rail, 0.0, 0.0, 100.0))),
            Err(ModelError::NoPanel(_))
        ));
        let undo_panel = p.apply(Command::SetPanel { page, panel: Some(Panel::new(300.0, 200.0)) }).unwrap();
        assert!(matches!(
            p.apply(Command::AddPanelItem(item(PanelItemKind::Rail, 0.0, 0.0, 0.0))),
            Err(ModelError::InvalidPanelSize)
        ));

        // Sizes from the parts: the contactor 45 x 77; the strip's two terminals 5.1 each plus
        // end brackets once for the strip.
        for (n, size) in
            [("CT", Some((45.0, 77.0))), ("TB", Some((5.1, 60.0))), ("EB", Some((8.5, 46.0))), ("NS", None)]
        {
            p.apply(Command::AddPart(part(n, size))).unwrap();
        }
        p.apply(Command::SetDeviceParts { id: k1, parts: vec![PartRef::new("CT", 1), PartRef::new("NS", 1)] }).unwrap();
        p.apply(Command::SetDeviceParts { id: strip, parts: vec![PartRef::new("TB", 1), PartRef::per_strip("EB", 2)] })
            .unwrap();
        assert_eq!(p.device_size(k1), ((45.0, 77.0), true));
        let ((w, h), known) = p.device_size(strip);
        assert!((w - (2.0 * 5.1 + 17.0)).abs() < 1e-9 && h == 60.0 && known);

        let rail = item(PanelItemKind::Rail, 10.0, 80.0, 280.0);
        let k1_item = item(PanelItemKind::Device { device: k1 }, 20.0, 60.0, 0.0);
        let strip_item = item(PanelItemKind::Device { device: strip }, 70.0, 70.0, 0.0);
        for i in [&rail, &k1_item, &strip_item] {
            p.apply(Command::AddPanelItem(i.clone())).unwrap();
        }
        assert_eq!(p.panel_item_rect(&rail), (Point::new(10.0, 80.0), Point::new(290.0, 80.0 + RAIL_WIDTH)));
        assert!(p.panel_overlaps(page).is_empty(), "side by side");
        assert!(p.panel_off_plate(page).is_empty());
        // A device is on one plate position only.
        let twice = item(PanelItemKind::Device { device: k1 }, 200.0, 60.0, 0.0);
        assert!(matches!(p.apply(Command::AddPanelItem(twice)), Err(ModelError::AlreadyOnPanel(_))));
        // Moved onto -K1 and partly off the plate: both found; undo puts it back.
        let undo =
            p.apply(Command::UpdatePanelItem(PanelItem { at: Point::new(30.0, 170.0), ..strip_item.clone() })).unwrap();
        assert!(p.panel_overlaps(page).is_empty(), "above -K1 now");
        assert_eq!(p.panel_off_plate(page), [strip_item.id]);
        p.apply(undo).unwrap();
        p.apply(Command::UpdatePanelItem(PanelItem { at: Point::new(40.0, 60.0), ..strip_item.clone() })).unwrap();
        assert_eq!(p.panel_overlaps(page).len(), 1);

        // Placed devices aren't listed as unplaced; a placed device or a plate with items can't
        // simply go.
        assert!(!p.unplaced_devices().contains(&k1));
        assert!(matches!(p.apply(Command::SetPanel { page, panel: None }), Err(ModelError::PanelNotEmpty(_))));
        for i in [&rail, &k1_item, &strip_item] {
            p.apply(Command::RemovePanelItem(i.id)).unwrap();
        }
        p.apply(undo_panel).unwrap();
        assert!(p.panels.is_empty());
    }
}
