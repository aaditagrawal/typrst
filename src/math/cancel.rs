//! Cancellation is an overlay: its overhang never changes the base's box.
use super::{DrawItem, Frame, Kind, Piece};
use crate::ir::{Coordinate, Edge, Fill, Length, Path, Stroke};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Cancel {
    length: Option<Coordinate>,
    inverted: Option<bool>,
    cross: Option<bool>,
    angle: Option<Angle>,
    stroke: Option<Line>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Angle {
    Fixed(f64),
    Offset(f64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Line {
    paint: Option<[u8; 3]>,
    thickness: Option<Length>,
    dash: Option<[Option<f64>; 2]>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Overlay {
    options: Cancel,
    width: f64,
    height: f64,
    scale: f64,
}

impl Cancel {
    pub(super) fn set(&mut self, key: &str, value: &str) -> Result<(), &'static str> {
        let bad = "invalid cancel option";
        match key {
            "length" if self.length.is_none() => {
                self.length = Some(if let Some(n) = value.strip_suffix('%') {
                    Coordinate::Ratio(number(n).ok_or(bad)? / 100.)
                } else {
                    Coordinate::Length(length(value).ok_or(bad)?)
                });
            }
            "inverted" if self.inverted.is_none() => {
                self.inverted = Some(value.parse().map_err(|_| bad)?)
            }
            "cross" if self.cross.is_none() => self.cross = Some(value.parse().map_err(|_| bad)?),
            "angle" if self.angle.is_none() => {
                self.angle = Some(angle(value).ok_or("unsupported cancel angle")?)
            }
            "stroke" if self.stroke.is_none() => {
                self.stroke = Some(stroke(value).ok_or("unsupported cancel stroke")?)
            }
            _ => return Err("unsupported or repeated cancel option"),
        }
        Ok(())
    }

    pub(super) fn apply(self, mut base: Frame, scale: f64) -> Frame {
        base.items.push(Piece {
            x: 0.,
            y: -base.asc,
            kind: Kind::Cancel(Box::new(Overlay {
                options: self,
                width: base.width,
                height: base.asc + base.desc,
                scale,
            })),
        });
        base
    }
}

impl Overlay {
    pub(super) fn emit(&self, out: &mut Vec<DrawItem>, x: f64, y: f64, em: f64, color: [u8; 3]) {
        let options = self.options;
        let (w, h) = (self.width * em, self.height * em);
        let size = self.scale * em;
        let diagonal = w.hypot(h);
        let length = match options.length {
            None => diagonal + 0.3 * size,
            Some(l) => l.at(size).resolve(diagonal),
        };
        // Angles are measured clockwise from the upward vertical.
        let angle = match options.angle {
            None => w.atan2(h),
            Some(Angle::Fixed(a)) => a,
            Some(Angle::Offset(a)) => w.atan2(h) + a,
        };
        let (sin, cos) = angle.sin_cos();
        let line = options.stroke.unwrap_or_default();
        let width = line.thickness.unwrap_or(Length::Em(0.05)).pt(size);
        let cross = options.cross.unwrap_or(false);
        let inverted = options.inverted.unwrap_or(false);
        for reverse in [false, true] {
            if !cross && reverse != inverted {
                continue;
            }
            let dx = if reverse { -sin } else { sin } * length;
            let dy = cos * length;
            out.push(DrawItem::Path {
                x,
                y,
                w,
                h,
                path: Box::new(Path {
                    start: [(w - dx) / 2., (h + dy) / 2.],
                    edges: vec![Edge::Line([(w + dx) / 2., (h - dy) / 2.])],
                    closed: false,
                    even_odd: false,
                    fill: None,
                    stroke: Some(Stroke {
                        width,
                        paint: Fill::Solid(line.paint.unwrap_or(color)),
                        dash: line.dash.map(Vec::from).unwrap_or_default(),
                        ..Stroke::default()
                    }),
                }),
            });
        }
    }
}

fn number(raw: &str) -> Option<f64> {
    let n: f64 = raw.parse().ok()?;
    (n > 0. && (n as f32).is_finite()).then_some(n)
}

fn length(raw: &str) -> Option<Length> {
    let (value, unit) = raw.split_at_checked(raw.len().checked_sub(2)?)?;
    let n = number(value)?;
    Some(match unit {
        "em" => Length::Em(n),
        "pt" => Length::Pt(n),
        "in" => Length::Pt(n * 72.),
        "mm" => Length::Pt(n * 72. / 25.4),
        "cm" => Length::Pt(n * 72. / 2.54),
        _ => return None,
    })
}

fn angle(raw: &str) -> Option<Angle> {
    if raw == "auto" {
        return Some(Angle::Offset(0.));
    }
    let literal = |s: &str| {
        let a = if let Some(n) = s.strip_suffix("deg") {
            n.parse::<f64>().ok()?.to_radians()
        } else {
            s.strip_suffix("rad")?.parse::<f64>().ok()?
        };
        a.is_finite().then_some(a)
    };
    // Recognize only an additive adjustment to the natural angle. Never
    // evaluate arbitrary code or silently discard an unsupported callback.
    if let Some((param, expr)) = raw.split_once("=>") {
        let param = param.trim();
        if param.is_empty() || !param.bytes().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let rest = expr.trim_start().strip_prefix(param)?.trim_start();
        let (sign, delta) = if let Some(s) = rest.strip_prefix('+') {
            (1., s)
        } else {
            (-1., rest.strip_prefix('-')?)
        };
        Some(Angle::Offset(sign * literal(delta.trim())?))
    } else {
        Some(Angle::Fixed(literal(raw)?))
    }
}

fn stroke(raw: &str) -> Option<Line> {
    let paint = |name| {
        Some(match name {
            "black" => [0; 3],
            "white" => [255; 3],
            "red" => [255, 65, 54],
            "green" => [46, 204, 64],
            "blue" => [0, 116, 217],
            _ => return None,
        })
    };
    let mut line = Line::default();
    if let Some(color) = paint(raw) {
        line.paint = Some(color);
    } else if let Some(width) = length(raw) {
        line.thickness = Some(width);
    } else if let Some((a, b)) = raw.split_once('+') {
        let (a, b) = (a.trim(), b.trim());
        let (color, width) = if paint(a).is_some() { (a, b) } else { (b, a) };
        line.paint = Some(paint(color)?);
        line.thickness = Some(length(width)?);
    } else {
        for item in raw.split_terminator(',') {
            let (key, value) = item.split_once(':')?;
            let value = value.trim();
            match key.trim() {
                "paint" if line.paint.is_none() => line.paint = Some(paint(value)?),
                "thickness" if line.thickness.is_none() => line.thickness = Some(length(value)?),
                "dash" if line.dash.is_none() => {
                    line.dash = Some(match value {
                        "\"dashed\"" => [Some(3.); 2],
                        "\"dotted\"" => [None, Some(2.)],
                        _ => return None,
                    })
                }
                _ => return None,
            }
        }
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{parse, Expr};

    // A 4 by 3 pt box gives a 5 pt diagonal. Only the overlay may overhang.
    fn paths(src: &str) -> Vec<Path> {
        let formula = parse(src).unwrap();
        let Expr::Cancel(_, options) = &formula.row[0].1 else {
            panic!()
        };
        let base = Frame {
            width: 0.4,
            asc: 0.25,
            desc: 0.05,
            ..Frame::default()
        };
        let frame = options.apply(base, 0.5);
        assert_eq!((frame.width, frame.asc, frame.desc), (0.4, 0.25, 0.05));
        let item = &frame.items[0];
        assert_eq!(item.y, -frame.asc);
        let Kind::Cancel(overlay) = &item.kind else {
            panic!()
        };
        let mut out = vec![];
        overlay.emit(&mut out, 1., 2., 10., [10, 20, 30]);
        out.into_iter()
            .map(|item| {
                let DrawItem::Path { path, .. } = item else {
                    panic!()
                };
                *path
            })
            .collect()
    }

    #[test]
    fn default_overhang_and_stroke_follow_script_size_and_paint() {
        let paths = paths("cancel(x)");
        assert_eq!(paths.len(), 1);
        let path = &paths[0];
        let stroke = path.stroke.as_ref().unwrap();
        assert_eq!(stroke.paint, Fill::Solid([10, 20, 30]));
        assert_eq!(stroke.width, 0.25);
        let Edge::Line([x, y]) = path.edges[0] else {
            panic!()
        };
        assert!((x - 4.6).abs() < 1e-9 && (y + 0.45).abs() < 1e-9);
        assert!((path.start[0] + x - 4.).abs() < 1e-9);
        assert!((path.start[1] + y - 3.).abs() < 1e-9);
    }

    #[test]
    fn crossed_strokes_and_adjusted_angles_use_the_natural_diagonal() {
        let cross = paths(
            r#"cancel(x, cross: #true, length: #200%,
            stroke: #(paint: red, thickness: 1.5pt, dash: "dashed",),)"#,
        );
        assert_eq!(cross.len(), 2);
        for (path, x) in cross.iter().zip([-2., 6.]) {
            assert!((path.start[0] - x).abs() < 1e-9 && (path.start[1] - 4.5).abs() < 1e-9);
            let stroke = path.stroke.as_ref().unwrap();
            assert_eq!(stroke.width, 1.5);
            assert_eq!(stroke.paint, Fill::Solid([255, 65, 54]));
            assert_eq!(stroke.dash, [Some(3.); 2]);
        }
        let paths = paths("cancel(x, inverted: #true, angle: #(t => t + 90deg), length: #100%)");
        let [x, y] = paths[0].start;
        assert!((x - 3.5).abs() < 1e-9 && (y + 0.5).abs() < 1e-9);
    }
}
