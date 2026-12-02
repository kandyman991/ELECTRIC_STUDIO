//! M15 layout geometry and checks: item sizes from product data, clearances, rail mounting,
//! door cut-outs, which layout each device belongs on ("not placed yet"), free space for an
//! explicit placement, cable route ends and lengths, and the deterministic layout findings
//! (`plate-full`, `rail-full`, overlaps, clearances, mounting, bounds, cut-outs, missing
//! geometry, unplaced equipment, incomplete routes).
//!
//! Nothing here moves anything: placing equipment is a person's edit or the explicit, previewed
//! and globally confirmed [`Project::placement_plan`]. Sizes come from product data only; a
//! missing size or cut-out is a finding, never a guess.

use crate::geometry::Point;
use crate::panel::{CableRoute, LayoutKind, Panel, PanelItem, PanelItemKind, RAIL_WIDTH};
use crate::product::{Clearances, Cutout, Mounting};
use crate::project::{CableId, Command, DeviceId, LocationId, PageId, PanelItemId, Project};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Coordinates compare within this, mm.
const EPS: f64 = 0.01;
/// How far a route's end may lie outside the outline it starts or ends at, mm.
pub const ROUTE_REACH: f64 = 1.0;
/// Placement positions are whole millimetres.
const PLACE_STEP: f64 = 1.0;

/// An axis-aligned rectangle, mm.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub fn new(min: Point, max: Point) -> Self {
        Rect { min, max }
    }
    pub fn width(&self) -> f64 {
        self.max.x - self.min.x
    }
    pub fn height(&self) -> f64 {
        self.max.y - self.min.y
    }
    pub fn centre(&self) -> Point {
        Point::new((self.min.x + self.max.x) / 2.0, (self.min.y + self.max.y) / 2.0)
    }
    /// Interiors intersect (touching edges don't).
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.min.x + EPS < o.max.x
            && o.min.x + EPS < self.max.x
            && self.min.y + EPS < o.max.y
            && o.min.y + EPS < self.max.y
    }
    pub fn contains(&self, o: &Rect) -> bool {
        o.min.x >= self.min.x - EPS
            && o.min.y >= self.min.y - EPS
            && o.max.x <= self.max.x + EPS
            && o.max.y <= self.max.y + EPS
    }
    pub fn holds(&self, p: Point, reach: f64) -> bool {
        p.x >= self.min.x - reach && p.x <= self.max.x + reach && p.y >= self.min.y - reach && p.y <= self.max.y + reach
    }
    fn grown(&self, c: &Sides) -> Rect {
        Rect::new(
            Point::new(self.min.x - c.left, self.min.y - c.bottom),
            Point::new(self.max.x + c.right, self.max.y + c.top),
        )
    }
}

/// Clearances resolved to numbers (an unknown side is 0), mm, on the page's axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Sides {
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

impl Sides {
    fn max(self, c: &Clearances) -> Sides {
        Sides {
            top: self.top.max(c.top.unwrap_or(0.0)),
            bottom: self.bottom.max(c.bottom.unwrap_or(0.0)),
            left: self.left.max(c.left.unwrap_or(0.0)),
            right: self.right.max(c.right.unwrap_or(0.0)),
        }
    }
    /// Turned `degrees` counter-clockwise: what faced up faces left after a quarter turn.
    fn rotated(self, degrees: u16) -> Sides {
        match degrees % 360 {
            90 => Sides { left: self.top, bottom: self.left, right: self.bottom, top: self.right },
            180 => Sides { top: self.bottom, bottom: self.top, left: self.right, right: self.left },
            270 => Sides { right: self.top, top: self.left, left: self.bottom, bottom: self.right },
            _ => self,
        }
    }
    fn is_zero(&self) -> bool {
        self.top == 0.0 && self.bottom == 0.0 && self.left == 0.0 && self.right == 0.0
    }
}

/// One layout finding.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LayoutFinding {
    pub rule: &'static str,
    /// Blocks a production release (an error) or not (a warning).
    pub blocking: bool,
    pub page: PageId,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<PanelItemId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<DeviceId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cable: Option<CableId>,
    pub message: String,
}

/// The layout rules: name, blocking, what it means.
pub const RULES: [(&str, bool, &str); 12] = [
    ("plate-full", true, "Equipment for a plate fits nowhere on it without moving what is placed"),
    ("rail-full", true, "The devices on a DIN rail need more length than the rail has"),
    // The M5 rules keep their severity (warnings), so no project released before M15 changes
    // status; see M15_REVIEW.md for promoting them.
    ("panel-overlap", false, "Two devices, components or locations overlap on a layout"),
    ("panel-off-plate", false, "Something sticks out of its layout or into its margin"),
    ("layout-clearance", false, "A device or component lies inside another's product clearance"),
    (
        "invalid-mounting",
        true,
        "A device is mounted in a way its product doesn't allow (off a rail, a door device on a plate)",
    ),
    (
        "invalid-cutout",
        true,
        "A door cut-out leaves the usable door area, overlaps another or is larger than its front",
    ),
    (
        "missing-geometry",
        false,
        "A placed device, component or location has no product size (or a door device no cut-out)",
    ),
    ("unplaced", false, "Equipment that belongs on a layout is not placed yet"),
    (
        "route-incomplete",
        false,
        "A cable to equipment on a machine layout has no complete route: its length is unknown",
    ),
    (
        "mechanical-not-in-bom",
        false,
        "More mechanical components are shown than are listed among the layout location's products",
    ),
    ("layout-location", false, "A layout or a location item names no location, or one that doesn't fit"),
];

fn blocking(rule: &str) -> bool {
    RULES.iter().find(|(r, _, _)| *r == rule).is_some_and(|(_, b, _)| *b)
}

/// One cable's lengths (M15), mm.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CableLength {
    pub cable: CableId,
    pub tag: String,
    /// `calculated`, `incomplete`, `no route` or `not routed` (no machine layout involved).
    pub state: &'static str,
    /// Along the route, when the route is complete.
    pub route: Option<f64>,
    pub allowance: f64,
    /// Route plus allowance, when the route is complete.
    pub total: Option<f64>,
    /// Entered by a person, never calculated.
    pub installed: Option<f64>,
    pub why: String,
}

/// A planned placement (the explicit operation).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Placement {
    pub device: DeviceId,
    pub page: PageId,
    pub at: Point,
}

impl PanelItemKind {
    /// Devices, components and locations: things with an outline that can't overlap.
    pub fn is_solid(&self) -> bool {
        matches!(self, PanelItemKind::Device { .. } | PanelItemKind::Product { .. } | PanelItemKind::Location { .. })
    }
}

impl Project {
    fn layout_kind(&self, page: PageId) -> LayoutKind {
        self.panels.get(&page).map(|p| p.kind).unwrap_or_default()
    }

    /// The product a door device shows its front and cut-out from: its first product with a
    /// cut-out, else its first door-mounted one.
    pub fn door_product(&self, device: DeviceId) -> Option<&crate::Part> {
        let d = self.device(device).ok()?;
        let parts: Vec<&crate::Part> = d.parts.iter().filter_map(|r| self.parts.get(&r.product)).collect();
        parts
            .iter()
            .find(|p| p.cutout.is_some())
            .or_else(|| parts.iter().find(|p| p.mounting == Some(Mounting::DoorCutout)))
            .copied()
    }

    /// Authored door geometry uses the same product as the canonical door information.
    pub fn door_component_geometry(&self, device: DeviceId) -> Option<crate::component::ComponentGeometry> {
        if let Some(part) = self.door_product(device) {
            return self.product_geometry(part.id).ok().flatten();
        }
        self.device_geometry(device)
    }

    /// The device's cut-out, if its door product has one.
    pub fn device_cutout(&self, device: DeviceId) -> Option<&Cutout> {
        self.door_product(device).and_then(|p| p.cutout.as_ref())
    }

    /// How a device is mounted: its products' mounting (the first set), if any says.
    pub fn device_mounting(&self, device: DeviceId) -> Option<Mounting> {
        let d = self.device(device).ok()?;
        d.parts.iter().filter_map(|r| self.parts.get(&r.product)).find_map(|p| p.mounting.clone())
    }

    /// The size of a location's enclosure: its largest sized product (width × height), mm.
    pub fn location_size(&self, location: LocationId) -> Option<(f64, f64)> {
        let l = self.structure.locations.get(&location)?;
        l.products
            .iter()
            .filter_map(|r| self.parts.get(&r.product))
            .filter_map(|p| Some((p.width?, p.height?)))
            .max_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)))
    }

    /// An item's size along and across (before turning), mm, from product data; `None` when
    /// the products don't say (never guessed).
    pub fn layout_item_size(&self, item: &PanelItem) -> Option<(f64, f64)> {
        match &item.kind {
            PanelItemKind::Rail => Some((item.length, RAIL_WIDTH)),
            PanelItemKind::Duct { width, .. } => Some((item.length, *width)),
            PanelItemKind::Device { device } => {
                if self.layout_kind(item.page) == LayoutKind::Door
                    && let Some(p) = self.door_product(*device)
                {
                    return Some((p.width?, p.height?));
                }
                let (size, known) = self.device_size(*device);
                known.then_some(size)
            }
            PanelItemKind::Product { product } => {
                let p = self.parts.get(product)?;
                Some((p.width?, p.height?))
            }
            PanelItemKind::Location { location } => self.location_size(*location),
        }
    }

    /// An item's outline on its layout.
    pub fn layout_rect(&self, item: &PanelItem) -> Rect {
        let (min, max) = self.panel_item_rect(item);
        Rect::new(min, max)
    }

    /// An item's clearances on the page's axes (its products' widest per side, turned with it).
    pub fn layout_clearances(&self, item: &PanelItem) -> Sides {
        let base = match &item.kind {
            PanelItemKind::Device { device } => {
                let Ok(d) = self.device(*device) else { return Sides::default() };
                d.parts
                    .iter()
                    .filter_map(|r| self.parts.get(&r.product))
                    .filter_map(|p| p.clearances.as_ref())
                    .fold(Sides::default(), |s, c| s.max(c))
            }
            PanelItemKind::Product { product } => self
                .parts
                .get(product)
                .and_then(|p| p.clearances.as_ref())
                .map_or_else(Sides::default, |c| Sides::default().max(c)),
            _ => Sides::default(),
        };
        base.rotated(item.rotation())
    }

    /// The rail an item is mounted on: a rail on the same page whose centre line crosses the
    /// item along the rail's direction.
    pub fn mounting_rail(&self, item: &PanelItem) -> Option<&PanelItem> {
        let r = self.layout_rect(item);
        self.panel_items_on(item.page).into_iter().filter(|i| i.kind == PanelItemKind::Rail).find(|rail| {
            let rr = self.layout_rect(rail);
            if rail.vertical {
                let c = rr.centre().x;
                r.min.x + EPS < c && c < r.max.x - EPS && r.min.y + EPS < rr.max.y && rr.min.y + EPS < r.max.y
            } else {
                let c = rr.centre().y;
                r.min.y + EPS < c && c < r.max.y - EPS && r.min.x + EPS < rr.max.x && rr.min.x + EPS < r.max.x
            }
        })
    }

    /// The layout a device belongs on: the one showing its location, or the nearest ancestor
    /// location that has one; with two (a plate and a door of one cabinet), the door for a
    /// door-mounted device, the plate otherwise.
    pub fn target_layout(&self, device: DeviceId) -> Option<PageId> {
        let d = self.device(device).ok()?;
        let door = self.device_mounting(device) == Some(Mounting::DoorCutout) || self.device_cutout(device).is_some();
        let mut at = d.location;
        let mut guard = 0;
        while let Some(l) = at {
            let mut here: Vec<(PageId, &Panel)> =
                self.panels.iter().filter(|(_, p)| p.location == Some(l)).map(|(id, p)| (*id, p)).collect();
            if !here.is_empty() {
                let order = |p: &Panel| match (p.kind, door) {
                    (LayoutKind::Door, true) | (LayoutKind::Plate, false) => 0,
                    (LayoutKind::Machine, _) => 1,
                    _ => 2,
                };
                let pages = self.pages_in_order();
                let rank = |id: &PageId| pages.iter().position(|p| p.id == *id).unwrap_or(usize::MAX);
                here.sort_by_key(|(id, p)| (order(p), rank(id)));
                return Some(here[0].0);
            }
            at = self.structure.locations.get(&l).and_then(|l| l.parent);
            guard += 1;
            if guard > 64 {
                return None;
            }
        }
        None
    }

    /// The "not placed yet" list: devices that need a product (as the BOM counts them) and are
    /// on no layout, by tag, each with the layout it belongs on (if any). Persistent: derived
    /// from the model, so it survives save, reopen, undo and restore.
    pub fn not_placed(&self) -> Vec<(DeviceId, Option<PageId>)> {
        self.unplaced_devices().into_iter().map(|d| (d, self.target_layout(d))).collect()
    }

    /// Obstacles on a page for placing something new: solid outlines with their clearances, and
    /// ducts.
    fn obstacles(&self, page: PageId) -> Vec<(Rect, Sides)> {
        self.panel_items_on(page)
            .into_iter()
            .filter(|i| i.kind.is_solid() || matches!(i.kind, PanelItemKind::Duct { .. }))
            .map(|i| {
                let c = if i.kind.is_solid() { self.layout_clearances(i) } else { Sides::default() };
                (self.layout_rect(i), c)
            })
            .collect()
    }

    /// Whether `r` with clearances `c` is free among `obstacles` within `area`.
    fn free(area: &Rect, obstacles: &[(Rect, Sides)], r: &Rect, c: &Sides) -> bool {
        area.contains(r)
            && obstacles.iter().all(|(o, oc)| !o.overlaps(r) && !o.grown(oc).overlaps(r) && !r.grown(c).overlaps(o))
    }

    /// The first free spot on a horizontal rail of a plate for an outline `w` × `h` with
    /// clearances `c`, centred on the rail, left to right, rails top to bottom: whole
    /// millimetres, deterministic; `None` when nothing fits.
    fn free_spot(&self, page: PageId, obstacles: &[(Rect, Sides)], (w, h): (f64, f64), c: &Sides) -> Option<Point> {
        let panel = self.panels.get(&page)?;
        let (lo, hi) = panel.usable();
        let area = Rect::new(lo, hi);
        let mut rails: Vec<Rect> = self
            .panel_items_on(page)
            .into_iter()
            .filter(|i| i.kind == PanelItemKind::Rail && !i.vertical)
            .map(|i| self.layout_rect(i))
            .collect();
        rails
            .sort_by(|a, b| (-a.min.y, a.min.x).partial_cmp(&(-b.min.y, b.min.x)).unwrap_or(std::cmp::Ordering::Equal));
        for rail in rails {
            let y = rail.centre().y - h / 2.0;
            let mut xs: Vec<f64> = vec![rail.min.x.max(area.min.x)];
            for (o, oc) in obstacles {
                xs.push(o.max.x + oc.right.max(c.left));
                xs.push(o.max.x);
            }
            let snap = |x: f64| (x / PLACE_STEP).ceil() * PLACE_STEP;
            let mut xs: Vec<f64> = xs.into_iter().map(snap).filter(|x| *x >= rail.min.x - EPS).collect();
            xs.sort_by(f64::total_cmp);
            xs.dedup();
            for x in xs {
                let r = Rect::new(Point::new(x, y), Point::new(x + w, y + h));
                if r.max.x > rail.max.x + EPS {
                    break;
                }
                if Self::free(&area, obstacles, &r, c) {
                    return Some(r.min);
                }
            }
        }
        None
    }

    /// What can be placed on plates without moving anything, and what can't (M15E): each
    /// layout's not-placed rail-mountable devices with known sizes, by tag, into the first free
    /// rail position. The result is a proposal: [`Project::placement_commands`] makes it edits.
    pub fn placement_plan(
        &self,
        pages: Option<&BTreeSet<PageId>>,
    ) -> (Vec<Placement>, Vec<(DeviceId, PageId, String)>) {
        let mut placed = Vec::new();
        let mut refused = Vec::new();
        let mut obstacles: BTreeMap<PageId, Vec<(Rect, Sides)>> = BTreeMap::new();
        for (device, target) in self.not_placed() {
            let Some(page) = target else { continue };
            if pages.is_some_and(|p| !p.contains(&page)) || self.layout_kind(page) != LayoutKind::Plate {
                continue;
            }
            if matches!(self.device_mounting(device), Some(Mounting::DoorCutout | Mounting::Screw | Mounting::Other(_)))
            {
                refused.push((device, page, "not rail-mounted: place it by hand".into()));
                continue;
            }
            let (size, known) = self.device_size(device);
            if !known {
                refused.push((device, page, "its products have no size".into()));
                continue;
            }
            let item = PanelItem {
                id: PanelItemId::new(),
                page,
                kind: PanelItemKind::Device { device },
                at: Point::new(0.0, 0.0),
                length: 0.0,
                vertical: false,
                turned: false,
                part: String::new(),
                product: None,
            };
            let c = self.layout_clearances(&item);
            let obs = obstacles.entry(page).or_insert_with(|| self.obstacles(page));
            match self.free_spot(page, obs, size, &c) {
                Some(at) => {
                    obs.push((Rect::new(at, Point::new(at.x + size.0, at.y + size.1)), c));
                    placed.push(Placement { device, page, at });
                }
                None => {
                    let need = size.0 + c.left + c.right;
                    refused.push((device, page, format!("needs {need} mm of free rail, none is left")));
                }
            }
        }
        (placed, refused)
    }

    /// The edits a placement plan makes: one new layout item per device, with an id derived
    /// from the page and device so that the same plan gives the same project.
    pub fn placement_commands(&self, plan: &[Placement]) -> Vec<Command> {
        plan.iter()
            .map(|p| {
                let name = format!("layout/{}/{}", p.page.0, p.device.0);
                let id = PanelItemId(uuid::Uuid::new_v5(&PLACEMENT_NS, name.as_bytes()));
                Command::AddPanelItem(PanelItem {
                    id,
                    page: p.page,
                    kind: PanelItemKind::Device { device: p.device },
                    at: p.at,
                    length: 0.0,
                    vertical: false,
                    turned: false,
                    part: String::new(),
                    product: None,
                })
            })
            .collect()
    }

    /// The devices a cable's wires reach, by id.
    pub fn cable_devices(&self, cable: CableId) -> BTreeSet<DeviceId> {
        let mut out = BTreeSet::new();
        let mut end = |e: &crate::Endpoint| {
            if let crate::Endpoint::Terminal(t) = e
                && let Some(t) = self.terminals.get(t)
                && self.devices.contains_key(&t.device)
            {
                out.insert(t.device);
            }
        };
        for w in self.undrawn.values().filter(|w| w.spec.cable.as_ref().is_some_and(|k| k.cable == cable)) {
            end(&w.from);
            end(&w.to);
        }
        for c in self.connections.values().filter(|c| c.spec.cable.as_ref().is_some_and(|k| k.cable == cable)) {
            for r in [&c.from, &c.to] {
                // A node drawing (a junction) is no device of the cable's ends.
                if let Ok(f) = self.function(r.function)
                    && self.devices.contains_key(&f.device)
                {
                    out.insert(f.device);
                }
            }
        }
        out
    }

    /// Where a device shows on a machine layout: its own outline, or the outline of the
    /// location item of its location or nearest ancestor.
    fn anchor(&self, page: PageId, device: DeviceId) -> Option<(PanelItemId, Rect)> {
        let items = self.panel_items_on(page);
        if let Some(i) = items.iter().find(|i| i.kind == PanelItemKind::Device { device }) {
            return Some((i.id, self.layout_rect(i)));
        }
        let mut at = self.device(device).ok()?.location;
        let mut guard = 0;
        while let Some(l) = at {
            if let Some(i) = items.iter().find(|i| i.kind == PanelItemKind::Location { location: l }) {
                return Some((i.id, self.layout_rect(i)));
            }
            at = self.structure.locations.get(&l).and_then(|l| l.parent);
            guard += 1;
            if guard > 64 {
                break;
            }
        }
        None
    }

    /// Machine layouts that show at least one of a cable's devices (directly or through a
    /// location item).
    fn machine_pages_for(&self, devices: &BTreeSet<DeviceId>) -> Vec<PageId> {
        self.panels
            .iter()
            .filter(|(_, p)| p.kind == LayoutKind::Machine)
            .map(|(id, _)| *id)
            .filter(|page| devices.iter().any(|d| self.anchor(*page, *d).is_some()))
            .collect()
    }

    /// A cable's lengths: the route's when it is complete (it runs from the outline at one end
    /// to the outline at the other, and the cable's devices are at those two places), the
    /// entered allowance and installed length apart. Nothing is guessed: an incomplete or
    /// missing route leaves the length unknown.
    pub fn cable_length(&self, cable: CableId) -> CableLength {
        let tag = self.cables.get(&cable).map(|c| c.tag.clone()).unwrap_or_default();
        let route = self.cable_routes.get(&cable);
        let allowance = route.map_or(0.0, |r| r.allowance);
        let installed = route.and_then(|r| r.installed);
        let mut out = CableLength {
            cable,
            tag,
            state: "not routed",
            route: None,
            allowance,
            total: None,
            installed,
            why: String::new(),
        };
        let devices = self.cable_devices(cable);
        let Some(r) = route.filter(|r| r.page.is_some()) else {
            if !self.machine_pages_for(&devices).is_empty() {
                out.state = "no route";
                out.why = "no route drawn: length unknown".into();
            } else {
                out.why = "no machine layout shows its equipment".into();
            }
            return out;
        };
        match self.route_problem(r, &devices) {
            None => {
                let l = r.route_length();
                out.state = "calculated";
                out.route = Some(l);
                out.total = Some(l + allowance);
            }
            Some(why) => {
                out.state = "incomplete";
                out.why = why;
            }
        }
        out
    }

    /// What keeps a route from giving the cable's length, if anything.
    fn route_problem(&self, r: &CableRoute, devices: &BTreeSet<DeviceId>) -> Option<String> {
        let page = r.page?;
        if devices.is_empty() {
            return Some("the cable carries no wire yet".into());
        }
        let mut anchors: BTreeMap<PanelItemId, Rect> = BTreeMap::new();
        let mut missing = Vec::new();
        for d in devices {
            match self.anchor(page, *d) {
                Some((id, rect)) => {
                    if self.panel_items.get(&id).and_then(|i| self.layout_item_size(i)).is_none() {
                        return Some(format!("{} has no known endpoint geometry", self.full_designation(*d)));
                    }
                    anchors.insert(id, rect);
                }
                None => missing.push(self.full_designation(*d)),
            }
        }
        if !missing.is_empty() {
            return Some(format!("{} not on the machine layout", missing.join(", ")));
        }
        if anchors.len() != 2 {
            return Some(format!("its equipment is at {} places on the layout, not two ends", anchors.len()));
        }
        let (first, last) = (r.points.first()?, r.points.last()?);
        let rects: Vec<Rect> = anchors.values().copied().collect();
        let joins = |a: &Rect, b: &Rect| a.holds(*first, ROUTE_REACH) && b.holds(*last, ROUTE_REACH);
        if !(joins(&rects[0], &rects[1]) || joins(&rects[1], &rects[0])) {
            return Some("the route doesn't run from one end's outline to the other's".into());
        }
        None
    }

    /// Every cable's lengths, by tag.
    pub fn cable_lengths(&self) -> Vec<CableLength> {
        let mut out: Vec<CableLength> = self.cables.keys().map(|c| self.cable_length(*c)).collect();
        out.sort_by(|a, b| a.tag.cmp(&b.tag));
        out
    }

    fn item_name(&self, item: &PanelItem) -> String {
        match &item.kind {
            PanelItemKind::Device { device } => self.device_selector(*device),
            PanelItemKind::Rail => format!("A rail ({} mm)", item.length),
            PanelItemKind::Duct { width, depth } => format!("A duct {width} x {depth} ({} mm)", item.length),
            PanelItemKind::Product { product } => {
                self.parts.get(product).map_or_else(|| "A component".into(), |p| p.label())
            }
            PanelItemKind::Location { location } => self.location_designation(*location),
        }
    }

    /// Every layout finding, deterministic: by page in page order, then rule, then items.
    pub fn layout_findings(&self) -> Vec<LayoutFinding> {
        let mut out = Vec::new();
        let pages: Vec<PageId> =
            self.pages_in_order().into_iter().map(|p| p.id).filter(|id| self.panels.contains_key(id)).collect();
        let f = |rule: &'static str, page: PageId, items: Vec<PanelItemId>, devices: Vec<DeviceId>, message: String| {
            LayoutFinding { rule, blocking: blocking(rule), page, items, devices, cable: None, message }
        };
        let not_placed = self.not_placed();
        let (_, refused) = self.placement_plan(None);
        for page in &pages {
            let page = *page;
            let Some(panel) = self.panels.get(&page) else { continue };
            let items = self.panel_items_on(page);
            let solids: Vec<&PanelItem> = items.iter().copied().filter(|i| i.kind.is_solid()).collect();
            // Overlaps and bounds (existing warning rules).
            for (a, b) in self.panel_overlaps(page) {
                let (na, nb) = (self.panel_items.get(&a), self.panel_items.get(&b));
                let msg = format!(
                    "{} overlaps {}",
                    na.map(|i| self.item_name(i)).unwrap_or_default(),
                    nb.map(|i| self.item_name(i)).unwrap_or_default()
                );
                out.push(f("panel-overlap", page, vec![a, b], Vec::new(), msg));
            }
            for id in self.panel_off_plate(page) {
                let name = self.panel_items.get(&id).map(|i| self.item_name(i)).unwrap_or_default();
                let what = match (panel.margin > 0.0, panel.kind) {
                    (true, _) => "its layout's usable area",
                    (false, LayoutKind::Plate) => "the plate",
                    (false, LayoutKind::Door) => "the door",
                    (false, LayoutKind::Machine) => "the machine layout",
                };
                out.push(f("panel-off-plate", page, vec![id], Vec::new(), format!("{name} sticks out of {what}")));
            }
            // Missing geometry: never guessed.
            for i in &solids {
                if self.layout_item_size(i).is_none() {
                    let devices = match i.kind {
                        PanelItemKind::Device { device } => vec![device],
                        _ => Vec::new(),
                    };
                    out.push(f(
                        "missing-geometry",
                        page,
                        vec![i.id],
                        devices,
                        format!("{} has no product size", self.item_name(i)),
                    ));
                }
            }
            // Clearances: one outline inside another's clearance (and not overlapping it, which
            // is the overlap rule).
            for (k, a) in solids.iter().enumerate() {
                for b in &solids[k + 1..] {
                    let (ra, rb) = (self.layout_rect(a), self.layout_rect(b));
                    if ra.overlaps(&rb) {
                        continue;
                    }
                    let (ca, cb) = (self.layout_clearances(a), self.layout_clearances(b));
                    let into_a = !ca.is_zero() && ra.grown(&ca).overlaps(&rb);
                    let into_b = !cb.is_zero() && rb.grown(&cb).overlaps(&ra);
                    if into_a || into_b {
                        let (owner, other) = if into_a { (a, b) } else { (b, a) };
                        let msg =
                            format!("{} is inside the clearance of {}", self.item_name(other), self.item_name(owner));
                        out.push(f("layout-clearance", page, vec![owner.id, other.id], Vec::new(), msg));
                    }
                }
            }
            // Mounting.
            for i in &solids {
                let PanelItemKind::Device { device } = i.kind else { continue };
                let mounting = self.device_mounting(device);
                let door = mounting == Some(Mounting::DoorCutout) || self.device_cutout(device).is_some();
                let problem = match panel.kind {
                    LayoutKind::Plate if door => Some("is a door device (cut-out mounting) on a plate"),
                    LayoutKind::Plate if mounting == Some(Mounting::DinRail35) && self.mounting_rail(i).is_none() => {
                        Some("is DIN-rail mounted and on no rail")
                    }
                    LayoutKind::Door if !door => {
                        Some("isn't door-mounted (its product has no cut-out or door mounting)")
                    }
                    LayoutKind::Machine if door || mounting == Some(Mounting::DinRail35) => {
                        Some("is cabinet equipment (rail or door mounted) on a machine layout")
                    }
                    _ => None,
                };
                if let Some(p) = problem {
                    out.push(f(
                        "invalid-mounting",
                        page,
                        vec![i.id],
                        vec![device],
                        format!("{} {p}", self.item_name(i)),
                    ));
                }
            }
            // Rails: what is on each needs no more than its length.
            if panel.kind == LayoutKind::Plate {
                for rail in items.iter().filter(|i| i.kind == PanelItemKind::Rail) {
                    let rr = self.layout_rect(rail);
                    let on: Vec<&&PanelItem> =
                        solids.iter().filter(|i| self.mounting_rail(i).map(|r| r.id) == Some(rail.id)).collect();
                    if on.is_empty() {
                        continue;
                    }
                    let along = |r: &Rect| if rail.vertical { (r.min.y, r.max.y) } else { (r.min.x, r.max.x) };
                    let (start, end) = along(&rr);
                    let need: f64 = on
                        .iter()
                        .map(|i| {
                            let (a, b) = along(&self.layout_rect(i));
                            b - a
                        })
                        .sum();
                    let over: Vec<&&&PanelItem> = on
                        .iter()
                        .filter(|i| {
                            let (a, b) = along(&self.layout_rect(i));
                            a < start - EPS || b > end + EPS
                        })
                        .collect();
                    if need > rail.length + EPS || !over.is_empty() {
                        let names: Vec<String> = over.iter().map(|i| self.item_name(i)).collect();
                        let msg = if names.is_empty() {
                            format!("{} carries {need:.1} mm of devices on {:.1} mm", self.item_name(rail), rail.length)
                        } else {
                            format!(
                                "{}: {} extend past its ends ({need:.1} mm of devices on {:.1} mm)",
                                self.item_name(rail),
                                names.join(", "),
                                rail.length
                            )
                        };
                        let mut ids = vec![rail.id];
                        ids.extend(over.iter().map(|i| i.id));
                        out.push(f("rail-full", page, ids, Vec::new(), msg));
                    }
                }
            }
            // Door cut-outs.
            if panel.kind == LayoutKind::Door {
                let (lo, hi) = panel.usable();
                let usable = Rect::new(lo, hi);
                let mut cut: Vec<(PanelItemId, Rect)> = Vec::new();
                for i in &solids {
                    let PanelItemKind::Device { device } = i.kind else { continue };
                    if let Some(g) = self.door_component_geometry(device)
                        && (!g.cutouts.is_empty() || !g.door_holes.is_empty())
                    {
                        let (front, outlines, drilling) = self.authored_door_bounds(i, &g);
                        let mut bounds = outlines;
                        if g.cutouts.is_empty() {
                            if let Some(c) = self.device_cutout(device) {
                                let mut outline = c.clone();
                                outline.holes.clear();
                                bounds.push(self.cutout_rect(i, &outline));
                            } else if self.device_mounting(device) == Some(Mounting::DoorCutout) {
                                out.push(f(
                                    "missing-geometry",
                                    page,
                                    vec![i.id],
                                    vec![device],
                                    format!("{} has no cut-out data", self.item_name(i)),
                                ));
                            }
                        }
                        if bounds.iter().any(|r| !front.contains(r)) {
                            out.push(f(
                                "invalid-cutout",
                                page,
                                vec![i.id],
                                vec![device],
                                format!("{}: an authored cut-out extends outside its front", self.item_name(i)),
                            ));
                        }
                        if bounds.iter().chain(&drilling).any(|r| !usable.contains(r)) {
                            out.push(f(
                                "invalid-cutout",
                                page,
                                vec![i.id],
                                vec![device],
                                format!(
                                    "{}: its authored cut-out or drilling leaves the usable door area",
                                    self.item_name(i)
                                ),
                            ));
                        }
                        // One combined box per device keeps the overlap checks bounded as in M15.
                        if let Some(r) = bounds.into_iter().chain(drilling).reduce(|a, b| {
                            Rect::new(
                                Point::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
                                Point::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
                            )
                        }) {
                            cut.push((i.id, r));
                        }
                        continue;
                    }
                    let Some(c) = self.device_cutout(device) else {
                        if self.device_mounting(device) == Some(Mounting::DoorCutout) {
                            out.push(f(
                                "missing-geometry",
                                page,
                                vec![i.id],
                                vec![device],
                                format!("{} has no cut-out data", self.item_name(i)),
                            ));
                        }
                        continue;
                    };
                    let r = self.cutout_rect(i, c);
                    let front = self.layout_rect(i);
                    let (cw, ch) = c.size();
                    let (cw, ch) = if i.vertical { (ch, cw) } else { (cw, ch) };
                    if cw > front.width() + EPS || ch > front.height() + EPS {
                        out.push(f(
                            "invalid-cutout",
                            page,
                            vec![i.id],
                            vec![device],
                            format!("{}: its cut-out is larger than its front", self.item_name(i)),
                        ));
                    }
                    if !usable.contains(&r) {
                        out.push(f(
                            "invalid-cutout",
                            page,
                            vec![i.id],
                            vec![device],
                            format!("{}: its cut-out leaves the usable door area", self.item_name(i)),
                        ));
                    }
                    cut.push((i.id, r));
                }
                for (k, (a, ra)) in cut.iter().enumerate() {
                    for (b, rb) in &cut[k + 1..] {
                        if ra.overlaps(rb) {
                            let name = |id: &PanelItemId| {
                                self.panel_items.get(id).map(|i| self.item_name(i)).unwrap_or_default()
                            };
                            out.push(f(
                                "invalid-cutout",
                                page,
                                vec![*a, *b],
                                Vec::new(),
                                format!("the cut-outs of {} and {} overlap", name(a), name(b)),
                            ));
                        }
                    }
                }
            }
            // Mechanical components are counted through their location's products, not by
            // the drawing. A page may be another view of the same location, so reconcile the
            // minimum quantity represented by each page without summing across views.
            let mut shown: BTreeMap<crate::ProductId, Vec<PanelItemId>> = BTreeMap::new();
            for i in &solids {
                if let PanelItemKind::Product { product } = i.kind {
                    shown.entry(product).or_default().push(i.id);
                }
            }
            let chain = self.location_chain(panel.location);
            for (product, ids) in shown {
                let quantity: u64 = chain
                    .iter()
                    .filter_map(|l| self.structure.locations.get(l))
                    .flat_map(|l| &l.products)
                    .filter(|r| r.product == product)
                    .map(|r| u64::from(r.quantity))
                    .sum();
                if (ids.len() as u64) > quantity {
                    let name = self.parts.get(&product).map_or_else(|| product.0.to_string(), |p| p.label());
                    out.push(f(
                        "mechanical-not-in-bom",
                        page,
                        ids.clone(),
                        Vec::new(),
                        format!(
                            "{name}: {} shown on the layout, {quantity} listed among its location's products",
                            ids.len()
                        ),
                    ));
                }
            }
            // A plate without a location is how layouts were before M15: no finding. A door or
            // machine layout is new and needs one to know its equipment.
            if panel.location.is_none() && panel.kind != LayoutKind::Plate {
                out.push(f(
                    "layout-location",
                    page,
                    Vec::new(),
                    Vec::new(),
                    "the layout names no location: equipment can't be assigned to it".into(),
                ));
            }
            // Plate full: equipment for this plate that fits nowhere without moving anything.
            let full: Vec<&(DeviceId, PageId, String)> =
                refused.iter().filter(|(_, p, why)| *p == page && why.starts_with("needs")).collect();
            if !full.is_empty() {
                let names: Vec<String> =
                    full.iter().map(|(d, _, why)| format!("{} ({why})", self.full_designation(*d))).collect();
                out.push(f(
                    "plate-full",
                    page,
                    Vec::new(),
                    full.iter().map(|(d, _, _)| *d).collect(),
                    format!("no free space on the plate for {}", names.join(", ")),
                ));
            }
            // Not placed yet, for this layout.
            let pending: Vec<DeviceId> = not_placed.iter().filter(|(_, t)| *t == Some(page)).map(|(d, _)| *d).collect();
            if !pending.is_empty() {
                let names: Vec<String> = pending.iter().map(|d| self.full_designation(*d)).collect();
                out.push(f("unplaced", page, Vec::new(), pending, format!("not placed yet: {}", names.join(", "))));
            }
        }
        // Cable routes.
        for l in self.cable_lengths() {
            if matches!(l.state, "no route" | "incomplete") {
                let page = self
                    .cable_routes
                    .get(&l.cable)
                    .and_then(|r| r.page)
                    .or_else(|| self.machine_pages_for(&self.cable_devices(l.cable)).first().copied());
                if let Some(page) = page {
                    let mut finding =
                        f("route-incomplete", page, Vec::new(), Vec::new(), format!("{}: {}", l.tag, l.why));
                    finding.cable = Some(l.cable);
                    out.push(finding);
                }
            }
        }
        out
    }

    /// A location and its ancestors, nearest first.
    fn location_chain(&self, start: Option<LocationId>) -> Vec<LocationId> {
        let mut out = Vec::new();
        let mut at = start;
        while let Some(l) = at {
            if out.contains(&l) || out.len() > 64 {
                break;
            }
            out.push(l);
            at = self.structure.locations.get(&l).and_then(|l| l.parent);
        }
        out
    }

    /// Conservative bounds in door coordinates for exactly the outlines and holes drawn.
    fn authored_door_bounds(
        &self,
        item: &PanelItem,
        geometry: &crate::component::ComponentGeometry,
    ) -> (Rect, Vec<Rect>, Vec<Rect>) {
        let front = self.layout_rect(item);
        let centre = front.centre();
        let origin = geometry.door_origin();
        let place = |p: Point| {
            let (x, y) = (p.x - origin.x, p.y - origin.y);
            let (x, y) = match item.rotation() % 360 {
                90 => (-y, x),
                180 => (-x, -y),
                270 => (y, -x),
                _ => (x, y),
            };
            Point::new(centre.x + x, centre.y + y)
        };
        let bounds = |(a, b)| {
            let (a, b) = (place(a), place(b));
            Rect::new(Point::new(a.x.min(b.x), a.y.min(b.y)), Point::new(a.x.max(b.x), a.y.max(b.y)))
        };
        let cad = crate::cad::Cad::default();
        let outlines = geometry
            .cutouts
            .iter()
            .filter_map(|shape| cad.bounds(shape, &crate::cad::Transform::IDENTITY))
            .map(bounds)
            .collect();
        let drilling = geometry
            .door_holes
            .iter()
            .map(|hole| {
                let at = place(hole.at);
                let r = hole.diameter / 2.0;
                Rect::new(Point::new(at.x - r, at.y - r), Point::new(at.x + r, at.y + r))
            })
            .collect();
        (geometry.front_extent().map_or(front, bounds), outlines, drilling)
    }

    /// A door item's cut-out extent (with its holes) on the door, centred on its front view.
    pub fn cutout_rect(&self, item: &PanelItem, c: &Cutout) -> Rect {
        let centre = self.layout_rect(item).centre();
        let ((x0, y0), (x1, y1)) = c.extent();
        let ((x0, y0), (x1, y1)) = match item.rotation() % 360 {
            90 => ((-y1, x0), (-y0, x1)),
            180 => ((-x1, -y1), (-x0, -y0)),
            270 => ((y0, -x1), (y1, -x0)),
            _ => ((x0, y0), (x1, y1)),
        };
        Rect::new(Point::new(centre.x + x0, centre.y + y0), Point::new(centre.x + x1, centre.y + y1))
    }

    /// What a product replacement does to a placed device (M15E): the item stays where it is;
    /// this lists what no longer fits (a larger outline, a different mounting, a missing size
    /// or cut-out) for the preview. Nothing is moved.
    pub fn replacement_layout_notes(&self, device: DeviceId, after: &Project) -> Vec<String> {
        let Some(item) = self.panel_item_of(device) else { return Vec::new() };
        let mut notes = Vec::new();
        let page = self.pages.get(&item.page).map(|p| p.name.clone()).unwrap_or_default();
        let (before_size, after_size) = (self.layout_item_size(item), after.layout_item_size(item));
        match (before_size, after_size) {
            (_, None) => {
                notes.push(format!("layout {page}: the new product has no size; the device stays where it is"))
            }
            (Some(a), Some(b)) if (a.0 - b.0).abs() > EPS || (a.1 - b.1).abs() > EPS => notes.push(format!(
                "layout {page}: the outline changes from {}x{} to {}x{} mm; the device keeps its position",
                a.0, a.1, b.0, b.1
            )),
            _ => {}
        }
        if self.device_mounting(device) != after.device_mounting(device) {
            notes.push(format!("layout {page}: the mounting changes; check the device's place"));
        }
        let rule_set = |p: &Project| -> BTreeSet<(String, String)> {
            p.layout_findings()
                .into_iter()
                .filter(|f| {
                    f.items.contains(&item.id)
                        && (f.blocking
                            || matches!(
                                f.rule,
                                "layout-clearance" | "panel-overlap" | "panel-off-plate" | "missing-geometry"
                            ))
                })
                .map(|f| (f.rule.to_owned(), f.message))
                .collect()
        };
        let before = rule_set(self);
        for (rule, message) in rule_set(after).difference(&before) {
            notes.push(format!("layout {page}: {rule}: {message}"));
        }
        notes
    }
}

/// Namespace of placement item ids (UUID v5).
const PLACEMENT_NS: uuid::Uuid = uuid::Uuid::from_u128(0x2f1b_86c4_9a4e_4d1d_b7e5_15aa_70c5_0015);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::{CutoutShape, Hole};
    use crate::{Part, PartRef};

    fn conveyor() -> (Project, PageId) {
        let p = crate::conveyor::conveyor().unwrap();
        let page = p.pages.values().find(|pg| pg.name == "L1").unwrap().id;
        (p, page)
    }

    fn loc(p: &Project, d: &str) -> LocationId {
        p.location_by_designation(d).unwrap()
    }

    fn item(page: PageId, kind: PanelItemKind, x: f64, y: f64) -> PanelItem {
        PanelItem {
            id: PanelItemId::new(),
            page,
            kind,
            at: Point::new(x, y),
            length: 0.0,
            vertical: false,
            turned: false,
            part: String::new(),
            product: None,
        }
    }

    fn page(p: &mut Project, name: &str, panel: Panel) -> PageId {
        let pg = crate::Page::new(name, 0);
        let id = pg.id;
        let mut cmds = p.insert_page(None, pg);
        cmds.push(Command::SetPanel { page: id, panel: Some(panel) });
        p.apply(Command::Batch(cmds)).unwrap();
        id
    }

    #[test]
    fn layouts_take_kinds_locations_and_margins_validated_and_invertible() {
        let (mut p, l1) = conveyor();
        let before = p.clone();
        let plate = loc(&p, "+CAB.P");
        let panel = Panel { location: Some(plate), margin: 10.0, ..p.panels[&l1] };
        let undo = p.apply(Command::SetPanel { page: l1, panel: Some(panel) }).unwrap();
        assert!(p.panels[&l1].is_extended());
        // A machine layout can't hold rails or ducts; a margin must leave an area.
        assert!(
            p.apply(Command::SetPanel { page: l1, panel: Some(Panel { kind: LayoutKind::Machine, ..panel }) }).is_err()
        );
        assert!(p.apply(Command::SetPanel { page: l1, panel: Some(Panel { margin: 300.0, ..panel }) }).is_err());
        assert!(p.apply(Command::SetPanel { page: l1, panel: Some(Panel { margin: f64::NAN, ..panel }) }).is_err());
        // The location a layout shows can't be removed under it.
        assert!(p.apply(Command::RemoveLocation(plate)).is_err());
        p.apply(undo).unwrap();
        assert_eq!(p, before);
        // Rails and ducts only on plates; a location only on a machine.
        let door = page(&mut p, "L2", Panel { kind: LayoutKind::Door, ..Panel::new(500.0, 700.0) });
        let rail = PanelItem { length: 100.0, ..item(door, PanelItemKind::Rail, 0.0, 0.0) };
        assert!(p.apply(Command::AddPanelItem(rail)).is_err());
        let cab = loc(&p, "+CAB");
        assert!(
            p.apply(Command::AddPanelItem(item(door, PanelItemKind::Location { location: cab }, 0.0, 0.0))).is_err()
        );
        let machine = page(&mut p, "M1", Panel { kind: LayoutKind::Machine, ..Panel::new(8000.0, 4000.0) });
        let at = item(machine, PanelItemKind::Location { location: cab }, 0.0, 0.0);
        p.apply(Command::AddPanelItem(at.clone())).unwrap();
        assert!(
            p.apply(Command::AddPanelItem(PanelItem { id: PanelItemId::new(), ..at })).is_err(),
            "once per machine layout"
        );
        // A mechanical item must be a mechanical product.
        let k1 = p.device_by_tag("-K1").unwrap().id;
        let contactor = p.devices[&k1].parts[0].product;
        assert!(
            p.apply(Command::AddPanelItem(item(l1, PanelItemKind::Product { product: contactor }, 0.0, 0.0))).is_err()
        );
    }

    #[test]
    fn placed_mechanical_products_are_referenced_and_cannot_be_deleted_or_reclassified() {
        let (mut p, l1) = conveyor();
        let part = Part { mechanical: true, width: Some(20.0), height: Some(20.0), ..Part::new("EX-STOP") };
        let product = part.id;
        p.apply(Command::AddPart(part.clone())).unwrap();
        let it = item(l1, PanelItemKind::Product { product }, 100.0, 100.0);
        p.apply(Command::AddPanelItem(it.clone())).unwrap();
        assert!(p.used_products().contains(&product));
        let before = p.clone();
        assert!(p.apply(Command::RemovePart(product)).is_err());
        assert!(p.apply(Command::UpdatePart(Part { mechanical: false, ..part })).is_err());
        assert_eq!(p, before);
        p.apply(Command::RemovePanelItem(it.id)).unwrap();
        p.apply(Command::RemovePart(product)).unwrap();
        assert!(!p.used_products().contains(&product));
    }

    #[test]
    fn mechanical_placements_check_bom_quantity_without_counting_twice() {
        let (mut p, l1) = conveyor();
        let loc = loc(&p, "+CAB.P");
        p.apply(Command::SetPanel { page: l1, panel: Some(Panel { location: Some(loc), ..p.panels[&l1] }) }).unwrap();
        let part = Part { mechanical: true, width: Some(20.0), height: Some(20.0), ..Part::new("EX-STOP-QTY") };
        let product = part.id;
        p.apply(Command::AddPart(part)).unwrap();
        let mut location = p.structure.locations[&loc].clone();
        location.products.push(PartRef::to(product, 1));
        p.apply(Command::UpdateLocation(location.clone())).unwrap();
        for x in [100.0, 130.0] {
            p.apply(Command::AddPanelItem(item(l1, PanelItemKind::Product { product }, x, 20.0))).unwrap();
        }
        let findings = p.layout_findings();
        let shortage = findings.iter().find(|f| f.rule == "mechanical-not-in-bom").unwrap();
        assert_eq!(shortage.items.len(), 2);
        assert!(shortage.message.contains("2 shown") && shortage.message.contains("1 listed"));
        location.products.last_mut().unwrap().quantity = 2;
        p.apply(Command::UpdateLocation(location)).unwrap();
        assert!(!p.layout_findings().iter().any(|f| f.rule == "mechanical-not-in-bom"));
    }

    #[test]
    fn typed_cutouts_reject_invalid_dimensions_before_persistence() {
        let (mut p, _) = conveyor();
        let before = p.clone();
        for cutout in [
            Cutout { shape: CutoutShape::Round { diameter: -1.0 }, holes: vec![] },
            Cutout { shape: CutoutShape::Rectangle { width: 0.0, height: 20.0 }, holes: vec![] },
            Cutout {
                shape: CutoutShape::Round { diameter: 22.5 },
                holes: vec![Hole { x: 0.0, y: 0.0, diameter: -1.0 }],
            },
        ] {
            assert!(p.apply(Command::AddPart(Part { cutout: Some(cutout), ..Part::new("EX-BAD-CUTOUT") })).is_err());
            assert_eq!(p, before);
        }
    }

    #[test]
    fn footprints_clearances_and_rotation_are_numerically_exact() {
        let (mut p, l1) = conveyor();
        let k1 = p.device_by_tag("-K1").unwrap().id;
        let mut part = p.parts[&p.devices[&k1].parts[0].product].clone();
        let (w, h) = (part.width.unwrap(), part.height.unwrap());
        part.clearances =
            Some(Clearances { top: Some(30.0), bottom: Some(20.0), left: Some(5.0), right: Some(10.0), front: None });
        p.apply(Command::UpdatePart(part)).unwrap();
        let mut it = p.panel_item_of(k1).unwrap().clone();
        assert_eq!(p.layout_item_size(&it), Some((w, h)));
        let c = p.layout_clearances(&it);
        assert_eq!((c.top, c.bottom, c.left, c.right), (30.0, 20.0, 5.0, 10.0));
        it.vertical = true;
        let r = p.layout_rect(&it);
        assert!((r.width() - h).abs() < 1e-9 && (r.height() - w).abs() < 1e-9, "a quarter turn swaps the outline");
        let c = p.layout_clearances(&it);
        assert_eq!((c.left, c.bottom, c.right, c.top), (30.0, 5.0, 20.0, 10.0), "what faced up faces left");
        it.turned = true;
        assert_eq!(it.rotation(), 270);
        let c = p.layout_clearances(&it);
        assert_eq!((c.right, c.top, c.left, c.bottom), (30.0, 5.0, 20.0, 10.0));
        it.vertical = false;
        let c = p.layout_clearances(&it);
        assert_eq!((c.top, c.bottom, c.left, c.right), (20.0, 30.0, 10.0, 5.0), "half a turn swaps sides");
        // Missing product size: reported, never guessed.
        let m1 = p.device_by_tag("-M1").unwrap().id;
        let guess = item(l1, PanelItemKind::Device { device: m1 }, 300.0, 300.0);
        assert_eq!(p.layout_item_size(&guess), None);
        p.apply(Command::AddPanelItem(guess.clone())).unwrap();
        let f = p.layout_findings();
        assert!(f.iter().any(|f| f.rule == "missing-geometry" && f.items == [guess.id]), "{f:#?}");
    }

    #[test]
    fn rail_full_overlaps_clearances_and_plate_full_are_found_without_moving_anything() {
        let (mut p, l1) = conveyor();
        let plate = loc(&p, "+CAB.P");
        let panel = Panel { location: Some(plate), ..p.panels[&l1] };
        p.apply(Command::SetPanel { page: l1, panel: Some(panel) }).unwrap();
        let clean: Vec<&str> = p
            .layout_findings()
            .iter()
            .map(|f| f.rule)
            .filter(|r| *r != "unplaced")
            .collect::<Vec<_>>()
            .into_iter()
            .collect();
        assert!(clean.is_empty(), "the conveyor plate is clean: {clean:?}");
        let positions: BTreeMap<PanelItemId, Point> = p.panel_items.iter().map(|(id, i)| (*id, i.at)).collect();
        // Rail full: a short rail under two contactors.
        let k1 = p.device_by_tag("-K1").unwrap().id;
        let k2 = p.device_by_tag("-K2").unwrap().id;
        let (i1, i2) = (p.panel_item_of(k1).unwrap().clone(), p.panel_item_of(k2).unwrap().clone());
        let rail = p
            .panel_items_on(l1)
            .into_iter()
            .find(|i| i.kind == PanelItemKind::Rail && p.mounting_rail(&i1).map(|r| r.id) == Some(i.id))
            .unwrap()
            .clone();
        let short = PanelItem { length: i2.at.x - rail.at.x + 10.0, ..rail.clone() };
        p.apply(Command::UpdatePanelItem(short.clone())).unwrap();
        let f = p.layout_findings();
        let full = f.iter().find(|f| f.rule == "rail-full").unwrap_or_else(|| panic!("{f:#?}"));
        assert!(full.items.contains(&rail.id) && full.items.contains(&i2.id) && full.blocking);
        p.apply(Command::UpdatePanelItem(rail.clone())).unwrap();
        // Overlap: -K2 onto -K1; clearance: -K2 just inside -K1's right clearance.
        let mut part = p.parts[&p.devices[&k1].parts[0].product].clone();
        part.clearances = Some(Clearances { right: Some(20.0), ..Default::default() });
        p.apply(Command::UpdatePart(part)).unwrap();
        let r1 = p.layout_rect(&i1);
        let near = PanelItem { at: Point::new(r1.max.x + 10.0, i2.at.y), ..i2.clone() };
        p.apply(Command::UpdatePanelItem(near)).unwrap();
        let f = p.layout_findings();
        let c = f.iter().find(|f| f.rule == "layout-clearance").unwrap_or_else(|| panic!("{f:#?}"));
        assert!(!c.blocking && c.items == [i1.id, i2.id] && c.message.contains("-K2") && c.message.contains("-K1"));
        p.apply(Command::UpdatePanelItem(PanelItem { at: i1.at, ..i2.clone() })).unwrap();
        assert!(p.layout_findings().iter().any(|f| f.rule == "panel-overlap" && !f.blocking));
        p.apply(Command::UpdatePanelItem(i2.clone())).unwrap();
        let before_replacement = p.clone();
        let mut after_replacement = p.clone();
        let (left, right, left_device) = if i1.at.x < i2.at.x { (&i1, &i2, k1) } else { (&i2, &i1, k2) };
        let mut wider = after_replacement.parts[&after_replacement.devices[&left_device].parts[0].product].clone();
        wider.width = Some(right.at.x - left.at.x + 5.0);
        after_replacement.apply(Command::UpdatePart(wider)).unwrap();
        assert_eq!(before_replacement.panel_items, after_replacement.panel_items);
        assert!(
            before_replacement
                .replacement_layout_notes(left_device, &after_replacement)
                .iter()
                .any(|n| n.contains("panel-overlap"))
        );
        // Plate full: a new device that needs more rail than is free.
        let big = Part { width: Some(700.0), height: Some(90.0), ..Part::new("EX-TOO-WIDE") };
        p.apply(Command::AddPart(big)).unwrap();
        let mut d = crate::Device::new(DeviceId::new(), "-K9", "");
        d.location = Some(plate);
        d.parts = vec![PartRef::new("EX-TOO-WIDE", 1)];
        let id = d.id;
        p.apply(Command::AddDevice(d)).unwrap();
        assert_eq!(p.target_layout(id), Some(l1));
        let f = p.layout_findings();
        let pf = f.iter().find(|f| f.rule == "plate-full").unwrap_or_else(|| panic!("{f:#?}"));
        assert_eq!(pf.devices, [id]);
        assert!(f.iter().any(|f| f.rule == "unplaced" && f.devices.contains(&id) && !f.blocking));
        for (i, at) in &positions {
            assert_eq!(p.panel_items[i].at, *at, "nothing was moved");
        }
    }

    #[test]
    fn placement_starts_inside_usable_margin_even_when_rail_starts_outside() {
        let (mut p, _) = conveyor();
        let layout = page(&mut p, "margin", Panel { margin: 20.0, ..Panel::new(200.0, 200.0) });
        let rail = PanelItem { length: 200.0, ..item(layout, PanelItemKind::Rail, 0.0, 80.0) };
        p.apply(Command::AddPanelItem(rail)).unwrap();
        assert_eq!(p.free_spot(layout, &[], (30.0, 40.0), &Sides::default()), Some(Point::new(20.0, 77.5)));
    }

    #[test]
    fn explicit_placement_fills_free_rail_left_to_right_and_is_deterministic() {
        let (mut p, l1) = conveyor();
        let plate = loc(&p, "+CAB.P");
        p.apply(Command::SetPanel { page: l1, panel: Some(Panel { location: Some(plate), ..p.panels[&l1] }) }).unwrap();
        p.apply(Command::AddPart(Part { width: Some(45.0), height: Some(80.0), ..Part::new("EX-NEW-45") })).unwrap();
        let mut ids = Vec::new();
        for tag in ["-K10", "-K11"] {
            let mut d = crate::Device::new(DeviceId::new(), tag, "");
            d.location = Some(plate);
            d.parts = vec![PartRef::new("EX-NEW-45", 1)];
            ids.push(d.id);
            p.apply(Command::AddDevice(d)).unwrap();
        }
        let (plan, refused) = p.placement_plan(None);
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(plan.iter().map(|x| x.device).collect::<Vec<_>>(), ids);
        let before = p.clone();
        let cmds = p.placement_commands(&plan);
        assert_eq!(cmds, before.placement_commands(&plan), "same plan, same ids");
        p.apply(Command::Batch(cmds)).unwrap();
        let (a, b) = (p.layout_rect(p.panel_item_of(ids[0]).unwrap()), p.layout_rect(p.panel_item_of(ids[1]).unwrap()));
        assert!(b.min.x >= a.max.x - EPS || b.min.y != a.min.y, "side by side or on the next rail");
        assert_eq!(a.min.x.fract(), 0.0, "whole millimetres");
        let rail_of = |i: &PanelItem| p.mounting_rail(i).map(|r| r.id);
        assert!(rail_of(p.panel_item_of(ids[0]).unwrap()).is_some(), "placed on a rail");
        let blocking: Vec<&LayoutFinding> = Vec::new();
        let f = p.layout_findings();
        assert!(f.iter().filter(|f| f.blocking).count() == blocking.len(), "{f:#?}");
        for (id, i) in &before.panel_items {
            assert_eq!(&p.panel_items[id], i, "no existing item moved");
        }
    }

    #[test]
    fn door_cutouts_are_validated_against_the_door_and_each_other() {
        let (mut p, _) = conveyor();
        let door_loc = loc(&p, "+CAB.D");
        let door = page(
            &mut p,
            "L2",
            Panel { kind: LayoutKind::Door, location: Some(door_loc), margin: 20.0, ..Panel::new(400.0, 600.0) },
        );
        let s1 = p.device_by_tag("-S1").unwrap().id;
        let s2 = p.device_by_tag("-S2").unwrap().id;
        assert_eq!(p.target_layout(s1), Some(door));
        for tag in ["-S1", "-S2"] {
            let d = p.device_by_tag(tag).unwrap().id;
            let mut part = p.parts[&p.devices[&d].parts[0].product].clone();
            part.width = Some(30.0);
            part.height = Some(30.0);
            part.mounting = Some(Mounting::DoorCutout);
            part.cutout = Some(Cutout {
                shape: CutoutShape::Round { diameter: 22.5 },
                holes: vec![Hole { x: 0.0, y: 12.0, diameter: 3.2 }],
            });
            p.apply(Command::UpdatePart(part)).unwrap();
        }
        let a = item(door, PanelItemKind::Device { device: s1 }, 100.0, 400.0);
        let b = item(door, PanelItemKind::Device { device: s2 }, 160.0, 400.0);
        p.apply(Command::AddPanelItem(a.clone())).unwrap();
        p.apply(Command::AddPanelItem(b.clone())).unwrap();
        let c = p.device_cutout(s1).unwrap();
        let r = p.cutout_rect(&a, c);
        assert!((r.min.x - (115.0 - 11.25)).abs() < 1e-9 && (r.max.y - (415.0 + 13.6)).abs() < 1e-9, "{r:?}");
        let rules: Vec<&str> = p.layout_findings().iter().filter(|f| f.page == door).map(|f| f.rule).collect();
        assert!(!rules.iter().any(|r| *r == "invalid-cutout" || *r == "panel-overlap"), "{rules:?}");
        // An authored asset changes what is checked, even if the canonical fields are kept.
        let mut authored = p.clone();
        let mut part = authored.door_product(s1).unwrap().clone();
        let geometry = crate::component::ComponentGeometry {
            cutouts: vec![crate::cad::Shape::Circle { center: Point::ZERO, radius: 11.25 }],
            door_holes: vec![crate::component::Drill { at: Point::new(-111.0, 0.0), diameter: 3.2 }],
            ..Default::default()
        };
        let object = crate::product::Object::new(geometry.to_bytes().unwrap());
        part.assets.push(crate::product::Asset {
            role: crate::component::ROLE.into(),
            name: "test.geometry.json".into(),
            sha256: object.name(),
            size: geometry.to_bytes().unwrap().len() as u64,
        });
        authored
            .apply(Command::Batch(vec![
                Command::AddObjects(BTreeMap::from([(object.name(), object)])),
                Command::UpdatePart(part),
            ]))
            .unwrap();
        assert_eq!(authored.device_cutout(s1), p.device_cutout(s1));
        assert!(
            authored.layout_findings().iter().any(|f| f.rule == "invalid-cutout"
                && f.items.contains(&a.id)
                && f.message.contains("drilling leaves"))
        );
        // Overlapping cut-outs; then one into the margin.
        p.apply(Command::UpdatePanelItem(PanelItem { at: Point::new(120.0, 405.0), ..b.clone() })).unwrap();
        assert!(p.layout_findings().iter().any(|f| f.rule == "invalid-cutout" && f.message.contains("overlap")));
        p.apply(Command::UpdatePanelItem(PanelItem { at: Point::new(5.0, 400.0), ..b.clone() })).unwrap();
        assert!(
            p.layout_findings().iter().any(|f| f.rule == "invalid-cutout" && f.message.contains("usable door area"))
        );
        // A door device on the plate is invalid mounting.
        p.apply(Command::RemovePanelItem(b.id)).unwrap();
        let l1 = p.pages.values().find(|pg| pg.name == "L1").unwrap().id;
        p.apply(Command::AddPanelItem(item(l1, PanelItemKind::Device { device: s2 }, 250.0, 200.0))).unwrap();
        assert!(p.layout_findings().iter().any(|f| f.rule == "invalid-mounting" && f.devices == [s2]));
    }

    #[test]
    fn cable_lengths_come_from_complete_routes_only() {
        let (mut p, _) = conveyor();
        let field = loc(&p, "+CONV");
        let machine = page(
            &mut p,
            "M1",
            Panel { kind: LayoutKind::Machine, location: Some(field), ..Panel::new(6000.0, 3000.0) },
        );
        let w1 = p.cables.values().find(|c| c.tag == "-W1").unwrap().id;
        let m1 = p.device_by_tag("-M1").unwrap().id;
        assert_eq!(p.cable_length(w1).state, "not routed", "no layout shows its ends yet");
        // The motor needs a size; the cabinet an enclosure product.
        let mut motor = p.parts[&p.devices[&m1].parts[0].product].clone();
        (motor.width, motor.height) = (Some(250.0), Some(200.0));
        p.apply(Command::UpdatePart(motor)).unwrap();
        p.apply(Command::AddPanelItem(item(machine, PanelItemKind::Device { device: m1 }, 5000.0, 1000.0))).unwrap();
        assert_eq!(p.cable_length(w1).state, "no route");
        assert!(p.layout_findings().iter().any(|f| f.rule == "route-incomplete" && f.cable == Some(w1)));
        let cab = loc(&p, "+CAB");
        p.apply(Command::AddPart(Part {
            width: Some(600.0),
            height: Some(800.0),
            mechanical: true,
            ..Part::new("EX-ENC")
        }))
        .unwrap();
        let mut l = p.structure.locations[&cab].clone();
        l.products.push(PartRef::new("EX-ENC", 1));
        p.apply(Command::UpdateLocation(l)).unwrap();
        p.apply(Command::AddPanelItem(item(machine, PanelItemKind::Location { location: cab }, 200.0, 200.0))).unwrap();
        // 800 → 3000 along x, then up 1000: 2200 + 1000 + (5000-3000) = 5200 mm.
        let points = vec![
            Point::new(800.0, 600.0),
            Point::new(3000.0, 600.0),
            Point::new(3000.0, 1100.0),
            Point::new(5000.0, 1100.0),
        ];
        let route = CableRoute { cable: w1, page: Some(machine), points, allowance: 1500.0, installed: Some(9000.0) };
        let undo = p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(route.clone())) }).unwrap();
        let l = p.cable_length(w1);
        assert_eq!(l.state, "calculated");
        assert!((l.route.unwrap() - 4700.0).abs() < 1e-9, "{l:?}");
        assert!((l.total.unwrap() - 6200.0).abs() < 1e-9);
        assert_eq!(l.installed, Some(9000.0), "entered, apart from the calculated length");

        // A drawn placeholder is not engineering evidence of a route endpoint.
        let mut placeholder_route = route.clone();
        *placeholder_route.points.last_mut().unwrap() = Point::new(5000.0, 1020.0);
        p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(placeholder_route)) }).unwrap();
        assert_eq!(p.cable_length(w1).state, "calculated");
        let mut unknown_motor = p.parts[&p.devices[&m1].parts[0].product].clone();
        let known_motor = unknown_motor.clone();
        (unknown_motor.width, unknown_motor.height) = (None, None);
        p.apply(Command::UpdatePart(unknown_motor)).unwrap();
        let unknown = p.cable_length(w1);
        assert_eq!(unknown.state, "incomplete");
        assert_eq!(unknown.total, None);
        assert!(unknown.why.contains("no known endpoint geometry"));
        p.apply(Command::UpdatePart(known_motor)).unwrap();
        assert_eq!(p.cable_length(w1).state, "calculated");
        p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(route.clone())) }).unwrap();

        // Resizing a machine page must not leave a persisted route outside its bounds.
        let before_resize = p.clone();
        let smaller = Panel { width: 4000.0, ..p.panels[&machine] };
        assert!(p.apply(Command::SetPanel { page: machine, panel: Some(smaller) }).is_err());
        assert_eq!(p, before_resize);

        // Editing a segment never changes connectivity.
        let net = p.netlist();
        let mut moved = route.clone();
        moved.points[2] = Point::new(3000.0, 2000.0);
        moved.points[3] = Point::new(4900.0, 2000.0);
        p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(moved)) }).unwrap();
        assert_eq!(p.cable_length(w1).state, "incomplete", "no longer ends at the motor");
        assert_eq!(p.netlist(), net);
        // Invalid routes are refused; the cable can't go while it has one; undo restores.
        let bad = CableRoute { points: vec![Point::new(-1.0, 0.0), Point::new(1.0, 1.0)], ..route.clone() };
        assert!(p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(bad)) }).is_err());
        let one = CableRoute { points: vec![Point::new(1.0, 1.0)], ..route.clone() };
        assert!(p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(one)) }).is_err());
        let neg = CableRoute { allowance: -1.0, ..route.clone() };
        assert!(p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(neg)) }).is_err());
        p.apply(Command::SetCableRoute { cable: w1, route: Some(Box::new(route.clone())) }).unwrap();
        p.apply(undo).unwrap();
        assert!(!p.cable_routes.contains_key(&w1));
    }

    #[test]
    fn cutouts_parse_and_print() {
        let c = Cutout::parse("rect 92x92 holes 40,40,4 -40,-40,4").unwrap();
        assert_eq!(c.size(), (92.0, 92.0));
        assert_eq!(c.holes.len(), 2);
        assert_eq!(Cutout::parse(&c.describe()).unwrap(), c);
        assert_eq!(Cutout::parse("round 22,5").unwrap().size(), (22.5, 22.5));
        for bad in
            ["", "round", "round -3", "rect 10", "rect 10x0", "round 22 holes 1,2", "round 22 nails 1,1,1", "round NaN"]
        {
            assert!(Cutout::parse(bad).is_err(), "{bad}");
        }
    }
}
