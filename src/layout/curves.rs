//! Resolve curve coordinates once the containing region is known. Quadratic
//! controls are elevated to cubics so both exporters paint the same path.
use super::*;

type Point = [f64; 2];

fn lerp(a: Point, b: Point, t: f64) -> Point {
    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
}

/// Frames are anchored at (0, 0). Only the furthest positive x/y of the
/// curve contributes to the advance, not the extent of its control polygon.
fn cubic_extent(p: f64, q: f64, r: f64, s: f64) -> f64 {
    let mut max = p.max(s);
    if q <= max && r <= max {
        return max;
    }
    // Roots of the derivative divided by three.
    let c = q - p;
    let b = 2. * (r - q - c);
    let a = (s - r) - 2. * (r - q) + c;
    let disc = b * b - 4. * a * c;
    if disc < 0. {
        return max;
    }
    let roots = if a == 0. {
        [-c / b, 0.]
    } else {
        // Degree-elevated quadratics can have a tiny nonzero cubic term.
        // Use the product of the roots to avoid cancellation in that case.
        let d = -0.5 * (b + disc.sqrt().copysign(b));
        [d / a, c / d]
    };
    for t in roots {
        if t > 0. && t < 1. {
            let u = 1. - t;
            max = max.max(u * u * u * p + 3. * u * u * t * q + 3. * u * t * t * r + t * t * t * s);
        }
    }
    max
}

impl Curve {
    pub(super) fn resolve(&self, width: f64, height: f64) -> (Path, Point) {
        let mut path = Path {
            start: [0.; 2],
            edges: Vec::with_capacity(self.steps.len()),
            closed: false,
            fill: self.fill.clone(),
            even_odd: self.even_odd,
            stroke: self.stroke.clone(),
        };
        let mut extent = [0f64; 2];
        let mut current = [0.; 2];
        let mut origin = current;
        let mut first = 0;
        for &step in &self.steps {
            // Relative controls and endpoints share the same initial cursor.
            let point = |[x, y]: [Coordinate; 2], relative: bool| {
                let base = if relative { current } else { [0.; 2] };
                [
                    base[0] + x.at(self.em).resolve(width),
                    base[1] + y.at(self.em).resolve(height),
                ]
            };
            let previous = match path.edges.last() {
                Some(Edge::Cubic(_, b, _)) => *b,
                _ => current,
            };
            let edge = match step {
                CurveStep::Move(p, rel) => Edge::Move(point(p, rel)),
                CurveStep::Line(p, rel) => Edge::Line(point(p, rel)),
                CurveStep::Quad(control, p, rel) => {
                    let end = point(p, rel);
                    let q = match control {
                        Control::Point(p) => point(p, rel),
                        Control::None => end,
                        // Undo the 2/3 degree elevation before reflecting.
                        Control::Auto => lerp(current, previous, -1.5),
                    };
                    Edge::Cubic(lerp(current, q, 2. / 3.), lerp(end, q, 2. / 3.), end)
                }
                CurveStep::Cubic(a, b, p, rel) => {
                    let end = point(p, rel);
                    let a = match a {
                        Control::Auto => lerp(current, previous, -1.),
                        Control::None => current,
                        Control::Point(p) => point(p, rel),
                    };
                    Edge::Cubic(a, b.map_or(end, |p| point(p, rel)), end)
                }
                CurveStep::Close { smooth } => {
                    if first == path.edges.len() {
                        continue;
                    }
                    if smooth {
                        let next = match path.edges[first] {
                            Edge::Cubic(a, _, _) => a,
                            _ => origin,
                        };
                        let a = lerp(current, previous, -1.);
                        let b = lerp(origin, next, -1.);
                        for i in 0..2 {
                            extent[i] =
                                extent[i].max(cubic_extent(current[i], a[i], b[i], origin[i]));
                        }
                        path.edges.push(Edge::Cubic(a, b, origin));
                    }
                    Edge::Close
                }
            };
            current = match edge {
                Edge::Move(p) => {
                    origin = p;
                    first = path.edges.len() + 1;
                    p
                }
                Edge::Line(p) => p,
                Edge::Cubic(a, b, p) => {
                    for i in 0..2 {
                        extent[i] = extent[i].max(cubic_extent(current[i], a[i], b[i], p[i]));
                    }
                    p
                }
                Edge::Close => {
                    first = path.edges.len() + 1;
                    origin
                }
            };
            for i in 0..2 {
                extent[i] = extent[i].max(current[i]);
            }
            if matches!(edge, Edge::Move(_)) && path.edges.is_empty() {
                path.start = current;
                first = 0;
            } else {
                path.edges.push(edge);
            }
        }
        (path, extent)
    }
}
