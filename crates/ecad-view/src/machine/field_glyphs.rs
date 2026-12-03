//! Compact vector pictograms for the machine overview, not schematic symbols.
use super::*;

pub(super) fn draw(d: &mut Drawing, centre: Point, half: f64, glyph: FieldGlyph) -> Result<()> {
    use FieldGlyph::*;
    let ink = on(LAYER_PANEL);
    let at = |x: f64, y: f64| Point::new(centre.x + half * x, centre.y + half * y);
    let line = |d: &mut Drawing, a: (f64, f64), b: (f64, f64)| add_line(d, &ink, at(a.0, a.1), at(b.0, b.1));
    let rect = |d: &mut Drawing, a: (f64, f64), b: (f64, f64)| add_rect(d, &ink, at(a.0, a.1), at(b.0, b.1));
    let circle = |d: &mut Drawing, a: (f64, f64), r| add_circle(d, &ink, at(a.0, a.1), r * half);
    let label = |d: &mut Drawing, a: (f64, f64), h: f64, text| {
        add_text(d, &ink, justified(at(a.0, a.1), h * half, text, HAlign::Center, VAlign::Middle))
    };
    match glyph {
        Motor | BrakeMotor | Servo | Encoder => {
            circle(d, (0.0, 0.0), 0.65)?;
            label(
                d,
                (0.0, 0.0),
                0.65,
                match glyph {
                    Servo => "S",
                    Encoder => "E",
                    _ => "M",
                },
            )?;
            if glyph == BrakeMotor {
                rect(d, (0.66, -0.43), (0.86, 0.43))?;
            } else if glyph == Encoder {
                for x in [-0.38, 0.0, 0.38] {
                    line(d, (x, -0.66), (x, -0.88))?;
                }
            } else {
                line(d, (-0.91, 0.0), (-0.65, 0.0))?;
                line(d, (0.65, 0.0), (0.91, 0.0))?;
            }
        }
        Inductive | Capacitive | Optical => {
            rect(d, (-0.78, -0.40), (0.22, 0.40))?;
            if glyph == Optical {
                for y in [-0.25, 0.0, 0.25] {
                    line(d, (0.28, 0.0), (0.88, y))?;
                }
            } else if glyph == Capacitive {
                for x in [0.40, 0.62] {
                    line(d, (x, -0.37), (x, 0.37))?;
                }
            } else {
                for x in [0.34, 0.54, 0.74] {
                    line(d, (x, -0.30), (x + 0.16, 0.28))?;
                }
            }
        }
        Switch => {
            rect(d, (-0.72, -0.46), (0.72, 0.23))?;
            line(d, (-0.59, 0.23), (0.46, 0.65))?;
            circle(d, (0.57, 0.69), 0.14)?;
        }
        Cylinder | CylinderSensor | ElectricActuator => {
            rect(d, (-0.84, -0.42), (0.40, 0.42))?;
            line(d, (-0.10, -0.42), (-0.10, 0.42))?;
            line(d, (-0.10, 0.0), (0.90, 0.0))?;
            if glyph == CylinderSensor {
                rect(d, (-0.61, 0.44), (-0.19, 0.71))?;
                line(d, (-0.61, 0.58), (-0.83, 0.58))?;
            } else if glyph == ElectricActuator {
                label(d, (-0.46, 0.0), 0.37, "M")?;
            }
        }
        Coil | ValveIsland => {
            if glyph == Coil {
                rect(d, (-0.50, -0.49), (0.50, 0.49))?;
                line(d, (-0.47, -0.45), (0.47, 0.45))?;
                line(d, (-0.90, 0.0), (-0.50, 0.0))?;
                line(d, (0.50, 0.0), (0.90, 0.0))?;
            } else {
                for x in [-0.82, -0.25, 0.32] {
                    rect(d, (x, -0.35), (x + 0.50, 0.42))?;
                    line(d, (x + 0.04, -0.31), (x + 0.46, 0.39))?;
                    line(d, (x + 0.25, -0.35), (x + 0.25, -0.66))?;
                }
            }
        }
        Button | Selector | Emergency | Lamp => {
            circle(d, (0.0, 0.0), 0.65)?;
            match glyph {
                Button => circle(d, (0.0, 0.0), 0.34)?,
                Selector | Lamp => {
                    line(d, (-0.35, -0.35), (0.35, 0.35))?;
                    if glyph == Lamp {
                        line(d, (-0.35, 0.35), (0.35, -0.35))?;
                    }
                }
                Emergency => {
                    rect(d, (-0.48, 0.05), (0.48, 0.29))?;
                    rect(d, (-0.14, -0.39), (0.14, 0.05))?;
                }
                _ => unreachable!(),
            }
        }
        Stack => {
            for y in [-0.45, -0.03, 0.39] {
                rect(d, (-0.31, y), (0.31, y + 0.38))?;
            }
            line(d, (0.0, -0.45), (0.0, -0.69))?;
            line(d, (-0.50, -0.69), (0.50, -0.69))?;
        }
        Station | Distributor | RemoteIo => {
            rect(d, (-0.76, -0.57), (0.76, 0.57))?;
            if glyph == Station {
                for x in [-0.40, 0.0, 0.40] {
                    circle(d, (x, 0.08), 0.11)?;
                }
            } else if glyph == Distributor {
                for x in [-0.45, 0.0, 0.45] {
                    for y in [-0.29, 0.28] {
                        circle(d, (x, y), 0.10)?;
                    }
                }
            } else {
                label(d, (0.0, 0.06), 0.42, "I/O")?;
                for x in [-0.43, 0.0, 0.43] {
                    line(d, (x, -0.57), (x, -0.82))?;
                }
            }
        }
        Connector => {
            rect(d, (-0.63, -0.48), (-0.09, 0.48))?;
            rect(d, (0.26, -0.48), (0.73, 0.48))?;
            for y in [-0.25, 0.25] {
                line(d, (-0.09, y), (0.13, y))?;
            }
        }
    }
    Ok(())
}
