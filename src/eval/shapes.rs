//! Shape properties are folded at the call site so that a length in em
//! inherits the local text size and a stroke only overrides specified fields.
use super::*;

impl Default for Stroke {
    fn default() -> Self {
        Self {
            width: 1.,
            paint: Fill::Solid([0; 3]),
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 4.,
            dash: vec![],
        }
    }
}

fn length(v: &Value, em: f64) -> Option<f64> {
    match v {
        Value::Length(l) => Some(l.pt(em)).filter(|p| p.is_finite()),
        _ => None,
    }
}

/// Sample after interpolation, not before: clipping the endpoints first
/// changes the result for colors outside the sRGB gamut. Duplicate offsets
/// produce hard stops. Both exporters consume the same color ramp.
pub(super) fn linear_gradient(args: &[Arg]) -> Result<Value, &'static str> {
    let mut angle = None;
    let mut space = None;
    let mut stops = Vec::new();
    for arg in args {
        match (arg.name.as_deref(), &arg.value) {
            (Some("angle"), Value::Angle(a)) if angle.is_none() && a.is_finite() => {
                angle = Some(*a)
            }
            (Some("space"), Value::ColorSpace(s)) if space.is_none() => space = Some(*s),
            (None, Value::Array(pair)) => {
                let [v, Value::Percent(offset)] = pair.as_slice() else {
                    return Err("expected (color, ratio)");
                };
                stops.push((v, Some(*offset)));
            }
            (None, v) => stops.push((v, None)),
            _ => return Err("unsupported linear gradient argument"),
        }
    }
    let angle = angle.unwrap_or(0.);
    let space = space.unwrap_or(ColorSpace::Oklab);
    if space == ColorSpace::Cmyk {
        // Preserve the ink endpoints, including black. No RGB ramp is needed
        // for a PDF, and a mixed-space gradient would need a color profile.
        let [(a, None | Some(0.)), (b, None | Some(1.))] = stops.as_slice() else {
            return Err("expected two CMYK stops at 0% and 100%");
        };
        let inks = |v| colors::convert(v, space).map(colors::cmyk_inks);
        return Ok(Value::Gradient(Rc::new(Gradient {
            angle,
            colors: GradientColors::Cmyk([inks(a)?, inks(b)?]),
        })));
    }
    if stops.len() < 2 {
        return Err("expected at least two gradient stops");
    }
    let last = stops.len() - 1;
    stops[0].1.get_or_insert(0.);
    stops[last].1.get_or_insert(1.);
    let mut prev = 0;
    for i in 0..=last {
        if let Some(end) = stops[i].1 {
            let start = stops[prev].1.unwrap();
            if !(start..=1.).contains(&end) || end < 0. {
                return Err("invalid gradient offsets");
            }
            for (j, stop) in stops[prev..i].iter_mut().enumerate().skip(1) {
                stop.1 = Some(start + (end - start) * j as f64 / (i - prev) as f64);
            }
            prev = i;
        }
    }
    let stops = stops
        .into_iter()
        .map(|(v, pos)| Ok((colors::convert(v, space)?, pos.unwrap())))
        .collect::<Result<Vec<_>, &'static str>>()?;
    let steps = if stops.windows(2).any(|pair| pair[0].1 == pair[1].1) {
        1024
    } else {
        256
    };
    let mut samples = Vec::with_capacity(steps + 1);
    let mut i = 0;
    for n in 0..=steps {
        let t = n as f64 / steps as f64;
        while i < last && t >= stops[i + 1].1 {
            i += 1;
        }
        let (mut channels, start) = stops[i];
        if i < last && t > start {
            let (other, end) = stops[i + 1];
            let ratio = ((t - start) / (end - start)) as f32;
            for (a, b) in channels.iter_mut().zip(other) {
                *a += (b - *a) * ratio;
            }
        }
        samples.push(colors::paint(&Value::Channels(space, channels))?);
    }
    Ok(Value::Gradient(Rc::new(Gradient {
        angle,
        colors: GradientColors::Rgb(samples),
    })))
}

fn paint(v: &Value) -> Option<Fill> {
    match v {
        Value::Gradient(g) => Some(Fill::Linear(g.clone())),
        Value::Channels(ColorSpace::Cmyk, c) => Some(Fill::Cmyk(colors::cmyk_inks(*c))),
        _ => colors::paint(v).ok().map(Fill::Solid),
    }
}

fn stroke(s: &mut Stroke, value: &Value, em: f64) -> Option<()> {
    match value {
        Value::Length(_) => s.width = length(value, em)?,
        Value::Stroke(l, c) => {
            s.width = l.pt(em);
            s.paint = Fill::Solid(*c);
        }
        Value::GradientStroke(stroke) => {
            s.width = stroke.0.pt(em);
            s.paint = Fill::Linear(stroke.1.clone());
        }
        Value::Dict(entries) => {
            for (k, v) in entries {
                match (k.as_str(), v) {
                    ("paint", v) => s.paint = paint(v)?,
                    ("thickness", _) => s.width = length(v, em)?,
                    ("join", Value::Str(j)) => {
                        s.join = match j.as_str() {
                            "miter" => LineJoin::Miter,
                            "round" => LineJoin::Round,
                            "bevel" => LineJoin::Bevel,
                            _ => return None,
                        }
                    }
                    ("miter-limit", Value::Int(n)) if *n >= 1 => s.miter_limit = *n as f64,
                    ("miter-limit", Value::Float(n)) if n.is_finite() && *n >= 1. => {
                        s.miter_limit = *n
                    }
                    ("cap", Value::Str(c)) => {
                        s.cap = match c.as_str() {
                            "butt" => LineCap::Butt,
                            "round" => LineCap::Round,
                            "square" => LineCap::Square,
                            _ => return None,
                        }
                    }
                    ("dash", Value::None) => s.dash.clear(),
                    ("dash", Value::Str(d)) if d == "dashed" => s.dash = vec![Some(3.); 2],
                    ("dash", Value::Str(d)) if d == "dotted" => s.dash = vec![None, Some(2.)],
                    ("dash", Value::Array(d)) if !d.is_empty() => {
                        s.dash.clear();
                        for part in d {
                            s.dash.push(match part {
                                Value::Str(t) if t == "dot" => None,
                                _ => Some(length(part, em).filter(|p| *p > 0.)?),
                            });
                        }
                    }
                    _ => return None,
                }
            }
        }
        v => s.paint = paint(v)?,
    }
    (s.width.is_finite() && s.width >= 0.).then_some(())
}

fn point(v: &Value) -> Option<[Coordinate; 2]> {
    let Value::Array(p) = v else { return None };
    let [x, y] = p.as_slice() else { return None };
    let coordinate = |v: &Value| match *v {
        Value::Length(l) if l.pt(1.).is_finite() => Some(Coordinate::Length(l)),
        Value::Percent(r) if r.is_finite() => Some(Coordinate::Ratio(r)),
        _ => None,
    };
    Some([coordinate(x)?, coordinate(y)?])
}

/// Segment constructors are values: they can be bound, reused, and spread.
pub(super) fn curve_step(op: &str, args: &[Arg]) -> Result<Value, &'static str> {
    let mut relative = false;
    let mut smooth = true;
    let mut count = 0;
    for a in args {
        match (a.name.as_deref(), &a.value) {
            (None, _) => count += 1,
            (Some("relative"), Value::Bool(b)) if op != "close" => relative = *b,
            (Some("mode"), Value::Str(s)) if op == "close" => {
                smooth = match s.as_str() {
                    "smooth" => true,
                    "straight" => false,
                    _ => return Err("unsupported closing mode"),
                }
            }
            _ => return Err("unsupported curve segment argument"),
        }
    }
    let pos = |i| template::pos(args, i);
    let p = |i| {
        pos(i)
            .and_then(point)
            .ok_or("expected a pair of lengths or ratios")
    };
    let control = || {
        Ok::<_, &'static str>(match pos(0) {
            Some(Value::Auto) => Control::Auto,
            Some(Value::None) => Control::None,
            _ => Control::Point(p(0)?),
        })
    };
    let step = match (op, count) {
        ("move", 1) => CurveStep::Move(p(0)?, relative),
        ("line", 1) => CurveStep::Line(p(0)?, relative),
        ("quad", 2) => CurveStep::Quad(control()?, p(1)?, relative),
        ("cubic", 3) => {
            let end = if pos(1) == Some(&Value::None) {
                None
            } else {
                Some(p(1)?)
            };
            CurveStep::Cubic(control()?, end, p(2)?, relative)
        }
        ("close", 0) => CurveStep::Close { smooth },
        _ => return Err("unsupported curve segment or wrong number of points"),
    };
    Ok(Value::CurveStep(Rc::new(step)))
}

/// A regular polygon rests on a horizontal edge. `size` is the circumscribed
/// diameter, but the frame begins at the actual minimum x and y of the vertices.
fn regular(vertices: usize, size: f64) -> Vec<CurveStep> {
    let angle = std::f64::consts::PI / vertices as f64;
    let mut min = [f64::INFINITY; 2];
    let mut points = Vec::with_capacity(vertices);
    for i in 0..vertices {
        let (sin, cos) = ((2. * i as f64 - 1.) * angle).sin_cos();
        let p = [-sin * size / 2., cos * size / 2.];
        for j in 0..2 {
            min[j] = min[j].min(p[j]);
        }
        points.push(p);
    }
    let vertex =
        |[x, y]: [f64; 2]| [x - min[0], y - min[1]].map(|n| Coordinate::Length(Length::Pt(n)));
    let first = vertex(points[0]);
    let mut steps = Vec::with_capacity(vertices + 2);
    steps.push(CurveStep::Move(first, false));
    steps.extend(
        points
            .into_iter()
            .skip(1)
            .map(|p| CurveStep::Line(vertex(p), false)),
    );
    steps.push(CurveStep::Line(first, false));
    steps.push(CurveStep::Close { smooth: false });
    steps
}

/// Apply a scalar or a dictionary, from least to most specific. A partial
/// dictionary leaves unspecified sides at their inherited values.
fn sides<T>(
    out: &mut [T; 4],
    v: &Value,
    corners: bool,
    set: impl Fn(&mut T, &Value) -> Option<()>,
) -> Option<()> {
    let Value::Dict(entries) = v else {
        for side in out {
            set(side, v)?;
        }
        return Some(());
    };
    for specificity in 0..3 {
        for (key, value) in entries {
            let indices: &[usize] = match (corners, key.as_str()) {
                (_, "rest") => &[0, 1, 2, 3],
                (false, "x") => &[1, 3],
                (false, "y") => &[0, 2],
                (false, "top") | (true, "top-left") => &[0],
                (false, "right") | (true, "top-right") => &[1],
                (false, "bottom") | (true, "bottom-right") => &[2],
                (false, "left") | (true, "bottom-left") => &[3],
                (true, "top") => &[0, 1],
                (true, "right") => &[1, 2],
                (true, "bottom") => &[2, 3],
                (true, "left") => &[0, 3],
                _ => return None,
            };
            if indices.len() == 4 >> specificity {
                for &i in indices {
                    set(&mut out[i], value)?;
                }
            }
        }
    }
    Some(())
}

/// Rotation and uniform scale take an optional positional property before
/// their content. A set rule can supply just that property without a body.
fn body_index(name: &str, args: &[Arg]) -> usize {
    match name {
        "rotate" if matches!(template::pos(args, 0), Some(Value::Angle(_))) => 1,
        "scale"
            if matches!(
                template::pos(args, 0),
                Some(Value::Percent(_) | Value::Length(_) | Value::Auto)
            ) =>
        {
            1
        }
        _ => 0,
    }
}

impl Ev<'_, '_> {
    pub(super) fn set_shape(&mut self, name: &str, args: &[Arg]) {
        if template::pos(args, body_index(name, args)).is_some()
            || self.shape_style(name, args, self.text.size).is_none()
        {
            self.diag(
                Severity::NotImplemented,
                format!("unsupported set {name} argument"),
            );
            return;
        }
        self.shape_rules.push((name.to_owned(), args.to_vec()));
    }

    pub(super) fn shape(&mut self, name: &str, args: &[Arg], st: TextStyle, out: &mut Vec<Inline>) {
        if st.paint != 0 && self.paints[st.paint as usize - 1].hidden {
            self.diag(Severity::NotImplemented, "hidden shape");
            return;
        }
        if self.in_margin && self.context.is_some() && template::pos(args, 0).is_some() {
            self.diag(
                Severity::NotImplemented,
                "shape body in contextual page margin",
            );
            return;
        }
        let index = body_index(name, args);
        let body = template::pos(args, index);
        if !matches!(name, "curve" | "polygon")
            && (template::pos(args, index + 1).is_some()
                || (matches!(name, "line" | "polygon.regular") && body.is_some()))
        {
            self.diag(
                Severity::Error,
                format!("unexpected positional argument to #{name}"),
            );
            return;
        }
        let Some(mut block) = self.shape_style(name, args, st.size) else {
            self.diag(
                Severity::NotImplemented,
                format!("unsupported #{name} argument or paint"),
            );
            return;
        };
        if name != "box" {
            self.flush(out);
        }
        if let Block::Shape(shape) = &mut block {
            let mut st = st;
            let mut reflow = false;
            if matches!(
                shape.kind,
                ShapeKind::Transform(_) | ShapeKind::Repeat { .. }
            ) {
                if !matches!(
                    body,
                    Some(
                        Value::Bound(_)
                            | Value::Content(_)
                            | Value::Element(_)
                            | Value::Str(_)
                            | Value::Symbol(_)
                            | Value::None
                    )
                ) {
                    self.diag(Severity::Error, format!("#{name} expects a content body"));
                    return;
                }
                // A reflow can require three layouts (intrinsic, wrapped,
                // painted). Bound their product independently of call depth.
                reflow = matches!(&shape.kind, ShapeKind::Transform(t) if t.reflow);
                if reflow && self.reflow_depth >= 4 {
                    self.diag(
                        Severity::NotImplemented,
                        "transforms with reflow nested too deeply",
                    );
                    return;
                }
                // As for #place, accurate advances matter for the pivot. Do
                // not request a font scan when evaluating ordinary prose.
                if self.cur_fam.is_none() && st.font == FontId::Regular {
                    let family = self.fam_index("Libertinus Serif");
                    st.font = self
                        .try_face(family, false, false, false)
                        .unwrap_or(st.font);
                }
            }
            if let Some(v) = body {
                let old = std::mem::replace(&mut self.text, st);
                self.reflow_depth += u8::from(reflow);
                let children = self.blocks_for(v);
                self.reflow_depth -= u8::from(reflow);
                self.text = old;
                if children
                    .iter()
                    .any(|b| matches!(b, Block::PageBreak { .. }))
                    && !shape.breakable
                {
                    self.diag(
                        Severity::NotImplemented,
                        "page break in an unbreakable frame",
                    );
                }
                shape.body = Some(children);
            }
            if shape.kind == ShapeKind::Box {
                if let Block::Shape(frame) = block {
                    out.push(Inline::Box(frame));
                }
                return;
            }
            // Retain the streaming, page-breakable flow for ordinary blocks.
            if shape.breakable
                && shape.height.is_none()
                && shape.fill.is_none()
                && shape.stroke.iter().all(Option::is_none)
                && shape.align == HAlign::Left
                && matches!(shape.width, None | Some(Rel::Ratio(1.)))
                && shape.body.is_some()
            {
                block = Block::Frame {
                    inset: Box::new(shape.inset),
                    auto_width: shape.width.is_none(),
                    above: shape.above,
                    below: shape.below,
                    body: shape.body.take().unwrap(),
                };
            }
        }
        self.blocks.push(block);
    }

    fn transform_style(&self, name: &str, args: &[Arg], em: f64) -> Option<Transform> {
        use TransformOp::*;
        let mut op = match name {
            "move" => Move([Rel::Pt(0.); 2]),
            "rotate" => Rotate(0.),
            "scale" => Scale([Some(Rel::Ratio(1.)); 2]),
            "skew" => Skew([0.; 2]),
            _ => return None,
        };
        let mut origin = (HAlign::Center, VAlign::Horizon);
        let mut reflow = false;
        let factor = |v: &Value| match v {
            Value::Auto => Some(None),
            Value::Relative { .. } => None,
            _ => Some(Some(relative(v, em)?)),
        };
        for rule in self
            .shape_rules
            .iter()
            .filter(|(target, _)| target == name)
            .map(|(_, args)| args.as_slice())
            .chain([args])
        {
            // A uniform scale sets both axes before named overrides,
            // regardless of the order of arguments in the call.
            if body_index(name, rule) == 1 {
                match (&mut op, template::pos(rule, 0)?) {
                    (Rotate(angle), Value::Angle(a)) if a.is_finite() => *angle = *a,
                    (Scale(axes), v) => *axes = [factor(v)?; 2],
                    _ => return None,
                }
            }
            for (i, arg) in rule.iter().enumerate() {
                let Some(k) = arg.name.as_deref() else {
                    continue;
                };
                if template::named(&rule[..i], k).is_some() {
                    return None;
                }
                match (&mut op, k, &arg.value) {
                    (Move(axes), "dx" | "dy", v) => axes[usize::from(k == "dy")] = relative(v, em)?,
                    (Move(_), _, _) => return None,
                    (Scale(axes), "x" | "y", v) => axes[usize::from(k == "y")] = factor(v)?,
                    (Skew(axes), "ax" | "ay", Value::Angle(a)) if a.is_finite() => {
                        axes[usize::from(k == "ay")] = *a
                    }
                    (_, "origin", Value::Alignment(x, y)) => {
                        origin = (
                            x.map_or(HAlign::Center, XAlign::resolve),
                            y.unwrap_or(VAlign::Horizon),
                        );
                    }
                    (_, "reflow", Value::Bool(b)) => reflow = *b,
                    _ => return None,
                }
            }
        }
        if matches!(op, Scale([None, None])) {
            return None;
        }
        Some(Transform { op, origin, reflow })
    }

    fn shape_style(&self, name: &str, args: &[Arg], em: f64) -> Option<Block> {
        let mut above = None;
        let mut below = None;
        // Block spacing also applies to block-level drawing primitives.
        for a in self
            .shape_rules
            .iter()
            .filter(|(target, _)| target == "block")
            .flat_map(|(_, args)| args)
            .chain(args.iter().filter(|_| name == "block"))
        {
            match a.name.as_deref() {
                Some("above") => above = Some(length(&a.value, em)?),
                Some("below") => below = Some(length(&a.value, em)?),
                Some("spacing") => {
                    above = Some(length(&a.value, em)?);
                    below = above;
                }
                _ => (),
            }
        }
        let target = if name == "polygon.regular" {
            "polygon"
        } else {
            name
        };
        let props = self
            .shape_rules
            .iter()
            .filter(|(key, _)| key == target)
            .flat_map(|(_, args)| args)
            .chain(args)
            .filter_map(|a| Some((a.name.as_deref()?, &a.value)));
        if matches!(target, "curve" | "polygon") {
            let mut curve = Curve {
                steps: Vec::new(),
                em,
                fill: None,
                even_odd: false,
                stroke: None,
                align: self.align,
                above,
                below,
            };
            let mut auto = true;
            let mut vertices = 3;
            let mut size = em;
            if name == "polygon.regular" && template::named(args, "fill-rule").is_some() {
                return None;
            }
            for (k, v) in props {
                match (k, v) {
                    ("fill", Value::None) => curve.fill = None,
                    ("fill", _) => curve.fill = Some(paint(v)?),
                    ("fill-rule", Value::Str(rule)) => {
                        curve.even_odd = match rule.as_str() {
                            "even-odd" => true,
                            "non-zero" => false,
                            _ => return None,
                        }
                    }
                    ("stroke", Value::Auto | Value::None) => {
                        auto = *v == Value::Auto;
                        curve.stroke = None;
                    }
                    ("stroke", _) => {
                        auto = false;
                        stroke(curve.stroke.get_or_insert_with(Stroke::default), v, em)?;
                    }
                    ("size", _) if name == "polygon.regular" => size = length(v, em)?,
                    ("vertices", Value::Int(n))
                        if name == "polygon.regular" && (2..=65536).contains(n) =>
                    {
                        vertices = *n as usize
                    }
                    _ => return None,
                }
            }
            if auto && curve.fill.is_none() {
                curve.stroke = Some(Stroke::default());
            }
            if curve.stroke.as_ref().is_some_and(|s| s.width == 0.) {
                curve.stroke = None;
            }
            if name == "polygon.regular" {
                curve.steps = regular(vertices, size);
            } else {
                for a in args.iter().filter(|a| a.name.is_none()) {
                    let step = if name == "polygon" {
                        let p = point(&a.value)?;
                        if curve.steps.is_empty() {
                            CurveStep::Move(p, false)
                        } else {
                            CurveStep::Line(p, false)
                        }
                    } else {
                        let Value::CurveStep(step) = &a.value else {
                            return None;
                        };
                        **step
                    };
                    curve.steps.push(step);
                }
                if name == "polygon" {
                    curve.steps.push(CurveStep::Close { smooth: false });
                }
            }
            return Some(Block::Curve(Box::new(curve)));
        }
        let zero = Rel::Pt(0.);
        if name == "line" {
            let mut line = Segment {
                start: [zero; 2],
                end: None,
                length: Rel::Pt(30.),
                angle: 0.,
                stroke: Stroke::default(),
                align: self.align,
                above,
                below,
            };
            for (k, v) in props {
                match (k, v) {
                    ("start", _) => line.start = point(v)?.map(|p| p.at(em)),
                    ("end", Value::None) => line.end = None,
                    ("end", _) => line.end = Some(point(v)?.map(|p| p.at(em))),
                    ("angle", Value::Angle(a)) => line.angle = *a,
                    ("length", _) => line.length = relative(v, em)?,
                    ("stroke", _) => stroke(&mut line.stroke, v, em)?,
                    _ => return None,
                }
            }
            if line.start == [zero; 2]
                && line.end.is_none()
                && line.angle == 0.
                && line.stroke.dash.is_empty()
                && line.stroke.cap == LineCap::Butt
                && self.align == HAlign::Left
                && above.is_none()
                && below.is_none()
                && !self.shape_rules.iter().any(|(name, _)| name == "line")
                && !matches!(template::named(args, "stroke"), Some(Value::Dict(_)))
            {
                let Fill::Solid(color) = line.stroke.paint else {
                    return Some(Block::Segment(Box::new(line)));
                };
                return Some(Block::Line {
                    length: match line.length {
                        Rel::Pt(w) => ColSpec::Fixed(w),
                        Rel::Ratio(r) => ColSpec::Fr(r),
                        Rel::Mixed { .. } => return Some(Block::Segment(Box::new(line))),
                    },
                    stroke: line.stroke.width,
                    color,
                });
            }
            return Some(Block::Segment(Box::new(line)));
        }
        let kind = match name {
            "rect" => ShapeKind::Rect,
            "square" => ShapeKind::Square,
            "ellipse" => ShapeKind::Ellipse,
            "circle" => ShapeKind::Circle,
            "block" => ShapeKind::Block,
            "box" => ShapeKind::Box,
            "repeat" => ShapeKind::Repeat {
                gap: 0.,
                justify: true,
            },
            _ => ShapeKind::Transform(Box::new(self.transform_style(name, args, em)?)),
        };
        let container = matches!(
            kind,
            ShapeKind::Box | ShapeKind::Block | ShapeKind::Transform(_) | ShapeKind::Repeat { .. }
        );
        let round = matches!(kind, ShapeKind::Circle | ShapeKind::Ellipse);
        let mut shape = Box::new(Shape {
            kind,
            width: None,
            height: None,
            fraction: 0.,
            baseline: zero,
            align: self.align,
            inset: [Rel::Pt(if container { 0. } else { 5. }); 4],
            outset: [zero; 4],
            radius: [zero; 4],
            fill: None,
            stroke: Default::default(),
            above,
            below,
            breakable: name == "block",
            body: None,
        });
        if matches!(shape.kind, ShapeKind::Transform(_)) {
            return Some(Block::Shape(shape));
        }
        if let ShapeKind::Repeat { gap, justify } = &mut shape.kind {
            for (k, v) in props {
                match (k, v) {
                    ("gap", _) => *gap = length(v, em)?,
                    ("justify", Value::Bool(b)) => *justify = *b,
                    _ => return None,
                }
            }
            return Some(Block::Shape(shape));
        }
        let mut auto_stroke = !container;
        let assign = |slot: &mut Rel, v: &Value| {
            *slot = relative(v, em)?;
            Some(())
        };
        let border = |s: &mut Option<Stroke>, v: &Value| {
            if *v == Value::None {
                *s = None;
                return Some(());
            }
            stroke(s.get_or_insert_with(Stroke::default), v, em)
        };
        for (k, v) in props {
            match (k, v) {
                ("width", Value::Fraction(fr)) if name == "box" && *fr > 0. && fr.is_finite() => {
                    shape.width = None;
                    shape.fraction = *fr;
                }
                ("width" | "height", _) => {
                    let size = if *v == Value::Auto {
                        None
                    } else {
                        Some(relative(v, em)?)
                    };
                    if k == "width" {
                        shape.width = size;
                        shape.fraction = 0.;
                    } else {
                        shape.height = size;
                    }
                }
                ("size", _) if name == "square" => {
                    shape.width = if *v == Value::Auto {
                        None
                    } else {
                        Some(Rel::Pt(length(v, em)?))
                    };
                    shape.height = shape.width;
                }
                ("radius", _) if name == "circle" => {
                    shape.width = if *v == Value::Auto {
                        None
                    } else {
                        Some(Rel::Pt(2. * length(v, em)?))
                    };
                    shape.height = shape.width;
                }
                ("radius", _) if !round => sides(&mut shape.radius, v, true, assign)?,
                ("inset", _) => sides(&mut shape.inset, v, false, assign)?,
                ("outset", _) => sides(&mut shape.outset, v, false, assign)?,
                ("fill", Value::None) => shape.fill = None,
                ("fill", v) => shape.fill = Some(paint(v)?),
                ("stroke", Value::Auto) if !container => {
                    shape.stroke = Default::default();
                    auto_stroke = true;
                }
                ("stroke", _) => {
                    auto_stroke = false;
                    let per_side = matches!(v, Value::Dict(entries) if entries.iter().any(|(key, _)|
                        matches!(key.as_str(), "rest" | "x" | "y" | "top" | "bottom" | "left" | "right")));
                    if per_side && !round {
                        sides(&mut shape.stroke, v, false, border)?;
                    } else {
                        for side in &mut shape.stroke {
                            border(side, v)?;
                        }
                    }
                }
                ("baseline", _) if name == "box" => shape.baseline = relative(v, em)?,
                ("breakable", Value::Bool(b)) if name == "block" => shape.breakable = *b,
                ("above" | "below" | "spacing", _) if name == "block" => (),
                ("clip", Value::Bool(false)) if container => (),
                _ => return None,
            }
        }
        if auto_stroke && shape.fill.is_none() {
            shape.stroke = std::array::from_fn(|_| Some(Stroke::default()));
        }
        for side in &mut shape.stroke {
            if side.as_ref().is_some_and(|s| s.width == 0.) {
                *side = None;
            }
        }
        Some(Block::Shape(shape))
    }
}
