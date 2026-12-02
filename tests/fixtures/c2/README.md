# C2 import fixtures

Synthetic files written for Electric Studio's tests (no manufacturer data):

- `motor-protector.dxf` — a 45 × 90 mm body, front circle and arc, a bulged polyline, text, two
  drilling-hole block references (one turned 90°), plus an unsupported spline and ellipse.
- `unitless.dxf` — no `$INSUNITS`: units unknown until a person gives a scale.
- `block-loop.dxf` — a block that inserts itself: refused.
- `safety-relay.svg` — a 40 × 60 mm outline in millimetres with nested transforms.
- `malicious.svg` — scripts, event handlers, external and `file:` references, a gradient and
  text on a path: all disabled or reported, the safe geometry kept.
- `entity-bomb.svg` — entity expansion and an external entity: refused.
- `pixels.svg` — pixel units: never taken as millimetres.
