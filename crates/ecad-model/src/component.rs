//! Component geometry (C2.3): a product's physical drawing — footprint on the plate, front
//! view on the door, mounting reference, DIN-rail axis, screw and door drilling, cut-outs and the
//! clearance envelope — in millimetres, as native CAD shapes.
//!
//! **Where it lives.** A geometry is a canonical JSON document stored as an immutable object
//! (SHA-256 named, like every product asset) and referenced from the product's `assets` with the
//! role [`ROLE`]. So it is versioned and pinned exactly like the product's other data: a project
//! keeps the revision it took; a library publishes a new product revision; nothing updates a
//! project or moves installed equipment until someone refreshes it explicitly (M9). No project
//! format change: `assets` and `objects/` exist since M9.
//!
//! **What it is not.** Equipment geometry (the body), mounting geometry, drilling, cut-outs and
//! clearances are kept apart and never derived from each other. Nothing missing is invented: a
//! dimension, hole or clearance not drawn stays absent and is listed by [`ComponentGeometry::unresolved`].
//! Product fields (width, height, clearances, cut-out) are set from the geometry only by the
//! explicit [`ComponentGeometry::product_fields`] mapping, recorded as entered data, unverified.

use crate::cad::{Item, Shape, Transform};
use crate::geometry::Point;
use crate::product::{Asset, Clearances, Cutout, CutoutShape, Hole, Mounting};
use serde::{Deserialize, Serialize};

/// The asset role of a product's component geometry.
pub const ROLE: &str = "geometry";
/// The schema written.
pub const SCHEMA: &str = "ecad.component-geometry/1";
/// Limits of one geometry.
pub const MAX_ITEMS: usize = 20_000;
pub const MAX_HOLES: usize = 512;
/// Physical sizes, mm: nothing larger than a cabinet door.
pub const MAX_SIZE: f64 = 5_000.0;

/// A drilled hole, mm.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drill {
    pub at: Point,
    pub diameter: f64,
}

/// A view's equipment geometry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

/// How the component mounts, in footprint coordinates (origin = insertion point).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MountingGeometry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Mounting>,
    /// A DIN rail's centre line: its y in footprint coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rail_axis: Option<f64>,
    /// Screw mounting holes in the plate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Drill>,
}

/// A rectangular clearance envelope around the body, footprint coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub min: Point,
    pub max: Point,
}

/// A product's component geometry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentGeometry {
    pub schema: String,
    /// The body seen from the front of the plate (what occupies the plate).
    #[serde(default)]
    pub footprint: View,
    /// The body seen on the door (what shows through it).
    #[serde(default)]
    pub front: View,
    #[serde(default)]
    pub mounting: MountingGeometry,
    /// Door or panel cut-out outlines, front coordinates: rectangles, circles or closed polylines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutouts: Vec<Shape>,
    /// Holes drilled in the door around the cut-out, front coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub door_holes: Vec<Drill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<Envelope>,
    /// Depth from the plate, mm, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
    /// Turns the component may be placed at, degrees (0, 90, 180, 270).
    #[serde(default = "upright", skip_serializing_if = "is_upright")]
    pub rotations: Vec<u16>,
    /// What the author marked as missing on purpose (e.g. "front view not available").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn upright() -> Vec<u16> {
    vec![0]
}
fn is_upright(v: &[u16]) -> bool {
    v == [0]
}

impl Default for ComponentGeometry {
    fn default() -> Self {
        ComponentGeometry {
            schema: SCHEMA.into(),
            footprint: View::default(),
            front: View::default(),
            mounting: MountingGeometry::default(),
            cutouts: Vec::new(),
            door_holes: Vec::new(),
            clearance: None,
            depth: None,
            rotations: upright(),
            notes: Vec::new(),
        }
    }
}

fn extent_of(items: &[Item]) -> Option<(Point, Point)> {
    let cad = crate::cad::Cad::default();
    let mut ext: Option<(Point, Point)> = None;
    for i in items {
        if let Some((lo, hi)) = cad.bounds(&i.shape, &Transform::IDENTITY) {
            ext = Some(match ext {
                None => (lo, hi),
                Some((a, b)) => (Point::new(a.x.min(lo.x), a.y.min(lo.y)), Point::new(b.x.max(hi.x), b.y.max(hi.y))),
            });
        }
    }
    ext
}

fn finite(p: Point) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.x.abs() <= MAX_SIZE && p.y.abs() <= MAX_SIZE
}

impl ComponentGeometry {
    /// Refuse what is invalid: wrong schema, non-finite or out-of-range values, shapes a component
    /// can't hold (block inserts, images), open cut-outs, a clearance that doesn't contain the
    /// body, non-positive holes or depth.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema != SCHEMA {
            return Err(format!("unknown component geometry schema `{}`", self.schema));
        }
        let items = self.footprint.items.len() + self.front.items.len() + self.cutouts.len();
        if items > MAX_ITEMS || self.mounting.holes.len() + self.door_holes.len() > MAX_HOLES {
            return Err(format!("too large: at most {MAX_ITEMS} shapes and {MAX_HOLES} holes"));
        }
        for (view, list) in [("footprint", &self.footprint.items), ("front", &self.front.items)] {
            for i in list {
                i.shape.validate().map_err(|e| format!("{view}: {e}"))?;
                if matches!(i.shape, Shape::Insert { .. } | Shape::Image { .. }) {
                    return Err(format!("{view}: a component can't hold a {}", i.shape.kind_name()));
                }
            }
        }
        for c in &self.cutouts {
            c.validate().map_err(|e| format!("cut-out: {e}"))?;
            let closed =
                matches!(c, Shape::Rectangle { .. } | Shape::Circle { .. } | Shape::Polyline { closed: true, .. });
            if !closed {
                return Err(format!("a cut-out must be a closed outline, not a {}", c.kind_name()));
            }
        }
        for (what, holes) in [("mounting", &self.mounting.holes), ("door", &self.door_holes)] {
            for h in holes {
                if !finite(h.at) || !(h.diameter > 0.0 && h.diameter <= 100.0) {
                    return Err(format!("{what} hole at ({}, {}): diameter must be 0–100 mm", h.at.x, h.at.y));
                }
            }
        }
        if let Some(a) = self.mounting.rail_axis
            && !(a.is_finite() && a.abs() <= MAX_SIZE)
        {
            return Err("the rail axis is out of range".into());
        }
        if let Some(d) = self.depth
            && !(d > 0.0 && d <= MAX_SIZE)
        {
            return Err("the depth must be above 0 mm".into());
        }
        if self.rotations.is_empty() || self.rotations.iter().any(|r| !matches!(r, 0 | 90 | 180 | 270)) {
            return Err("rotations are 0, 90, 180 or 270 degrees".into());
        }
        if let Some(e) = self.clearance {
            if !(finite(e.min) && finite(e.max) && e.min.x < e.max.x && e.min.y < e.max.y) {
                return Err("the clearance envelope is empty or out of range".into());
            }
            if let Some((lo, hi)) = self.body() {
                let eps = 1e-6;
                if lo.x < e.min.x - eps || lo.y < e.min.y - eps || hi.x > e.max.x + eps || hi.y > e.max.y + eps {
                    return Err("the clearance envelope must contain the footprint".into());
                }
            }
        }
        Ok(())
    }

    /// The footprint's extent (equipment only), if drawn.
    pub fn body(&self) -> Option<(Point, Point)> {
        extent_of(&self.footprint.items)
    }

    /// The front view's extent, if drawn.
    pub fn front_extent(&self) -> Option<(Point, Point)> {
        extent_of(&self.front.items)
    }

    /// Alignment point of the authored door view; if only machining geometry is present,
    /// centre its cut-out bounds. Drawing and layout validation use the same reference.
    pub fn door_origin(&self) -> Point {
        let cad = crate::cad::Cad::default();
        self.front_extent()
            .or_else(|| {
                self.cutouts.iter().filter_map(|shape| cad.bounds(shape, &Transform::IDENTITY)).reduce(
                    |(a, b), (c, e)| (Point::new(a.x.min(c.x), a.y.min(c.y)), Point::new(b.x.max(e.x), b.y.max(e.y))),
                )
            })
            .map_or(Point::ZERO, |(lo, hi)| Point::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0))
    }

    /// What is still missing: never filled in by a guess.
    pub fn unresolved(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.footprint.items.is_empty() {
            out.push("no footprint drawn: width and height stay unknown".into());
        }
        if self.mounting.kind.is_none() {
            out.push("mounting kind not set".into());
        }
        if self.mounting.kind == Some(Mounting::DinRail35) && self.mounting.rail_axis.is_none() {
            out.push("DIN-rail mounting without a rail axis".into());
        }
        if self.mounting.kind == Some(Mounting::Screw) && self.mounting.holes.is_empty() {
            out.push("screw mounting without drilling positions".into());
        }
        if self.mounting.kind == Some(Mounting::DoorCutout) && self.cutouts.is_empty() {
            out.push("door mounting without a cut-out".into());
        }
        if self.clearance.is_none() {
            out.push("no clearance envelope: clearances stay unknown".into());
        }
        if self.depth.is_none() {
            out.push("depth not entered".into());
        }
        out.extend(self.notes.iter().cloned());
        out
    }

    /// The canonical bytes stored as the asset object (sorted keys, two-space indent, newline).
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let v = serde_json::to_value(self).map_err(|e| e.to_string())?;
        let mut bytes = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Read and validate a stored geometry.
    pub fn from_bytes(bytes: &[u8]) -> Result<ComponentGeometry, String> {
        if bytes.len() > 32 << 20 {
            return Err("component geometry over 32 MB".into());
        }
        let g: ComponentGeometry = serde_json::from_slice(bytes).map_err(|e| format!("component geometry: {e}"))?;
        g.validate()?;
        Ok(g)
    }

    /// The product fields this geometry determines, by the explicit mapping: width and height
    /// from the footprint's extent, clearances from the envelope around it, the cut-out from a
    /// single rectangular or round cut-out (holes relative to its centre), mounting, depth. A
    /// field the geometry doesn't determine is `None` and left as it is, with why in the notes.
    pub fn product_fields(&self) -> ProductFields {
        let mut f = ProductFields::default();
        match self.body() {
            Some((lo, hi)) => {
                f.width = Some(round(hi.x - lo.x));
                f.height = Some(round(hi.y - lo.y));
                if let Some(e) = self.clearance {
                    f.clearances = Some(Clearances {
                        left: Some(round(lo.x - e.min.x)),
                        right: Some(round(e.max.x - hi.x)),
                        bottom: Some(round(lo.y - e.min.y)),
                        top: Some(round(e.max.y - hi.y)),
                        front: None,
                    });
                }
            }
            None => f.notes.push("width, height and clearances: no footprint".into()),
        }
        match self.cutouts.as_slice() {
            [] => {}
            [one] => {
                let (shape, centre) = match one {
                    Shape::Rectangle { min, max } => (
                        Some(CutoutShape::Rectangle { width: round(max.x - min.x), height: round(max.y - min.y) }),
                        Point::new((min.x + max.x) / 2.0, (min.y + max.y) / 2.0),
                    ),
                    Shape::Circle { center, radius } => {
                        (Some(CutoutShape::Round { diameter: round(radius * 2.0) }), *center)
                    }
                    _ => (None, Point::ZERO),
                };
                match shape {
                    Some(shape) => {
                        let holes = self
                            .door_holes
                            .iter()
                            .map(|h| Hole {
                                x: round(h.at.x - centre.x),
                                y: round(h.at.y - centre.y),
                                diameter: h.diameter,
                            })
                            .collect();
                        f.cutout = Some(Cutout { shape, holes });
                    }
                    None => f.notes.push("cut-out: not a rectangle or circle, the product field stays as it is".into()),
                }
            }
            _ => f.notes.push("cut-out: several outlines, the product field stays as it is".into()),
        }
        f.mounting = self.mounting.kind.clone();
        f.depth = self.depth;
        f
    }
}

/// Product fields determined by a geometry ([`ComponentGeometry::product_fields`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ProductFields {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub depth: Option<f64>,
    pub clearances: Option<Clearances>,
    pub cutout: Option<Cutout>,
    pub mounting: Option<Mounting>,
    pub notes: Vec<String>,
}

fn round(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

impl crate::Part {
    /// The asset holding this product's component geometry, if it has one.
    pub fn geometry_asset(&self) -> Option<&Asset> {
        self.assets.iter().find(|a| a.role == ROLE)
    }
}

impl crate::Project {
    /// A product's component geometry, read from its pinned object; `None` without one,
    /// an error if its object is missing or invalid.
    pub fn product_geometry(&self, product: crate::ProductId) -> Result<Option<ComponentGeometry>, String> {
        let Some(part) = self.parts.get(&product) else { return Ok(None) };
        let Some(asset) = part.geometry_asset() else { return Ok(None) };
        let object =
            self.objects.get(&asset.sha256).ok_or_else(|| format!("{}: geometry object missing", part.label()))?;
        ComponentGeometry::from_bytes(object.bytes()).map(Some)
    }

    /// The component geometry of a device's selected (or only) product.
    pub fn device_geometry(&self, device: crate::DeviceId) -> Option<ComponentGeometry> {
        let d = self.device(device).ok()?;
        let product = d.selection.as_ref().map(|s| s.product).or_else(|| d.parts.first().map(|r| r.product))?;
        self.product_geometry(product).ok().flatten()
    }
}

#[cfg(test)]
mod tests;
