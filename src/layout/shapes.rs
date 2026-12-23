//! Local, unpaginated flows for inline boxes and drawing primitives. Keep
//! measurement and painting together: even a deeply nested box only needs
//! one layout pass to find its natural width and its first baseline.
use super::*;
use std::f64::consts::FRAC_1_SQRT_2;

#[derive(Default)]
pub(super) struct Measure {
    pub width: f64,
    pub baseline: Option<f64>,
    aligned: Vec<(std::ops::Range<usize>, HAlign)>,
}

#[derive(Default)]
pub(super) struct Frame {
    pub width: f64,
    pub height: f64,
    pub baseline: f64,
    pub items: Vec<DrawItem>,
    pub bookmarks: Vec<Bookmark>,
    pub error: Option<&'static str>,
}

impl Frame {
    pub fn emit(&self, items: &mut Vec<DrawItem>, x: f64, baseline: f64) {
        let start = items.len();
        items.extend_from_slice(&self.items);
        translate(&mut items[start..], x, baseline - self.baseline);
    }
}

/// Invert the relative insets to obtain an auto-sized frame. In an ellipse
/// the largest inscribed rectangle occupies 1/sqrt(2) of each dimension.
fn fit(content: f64, available: f64, a: Rel, b: Rel, scale: f64) -> f64 {
    let fixed = a.resolve(0.) + b.resolve(0.);
    let ratio = a.resolve(1.) + b.resolve(1.) - fixed;
    if scale <= ratio {
        available
    } else {
        ((content + fixed) / (scale - ratio)).max(0.)
    }
}

impl<'a, M: FontMetrics> Lx<'a, M> {
    pub(super) fn include_box(&mut self, frame: &Frame, baseline: f64) {
        self.error = self.error.or(frame.error);
        self.bookmarks
            .extend(frame.bookmarks.iter().cloned().map(|mut mark| {
                mark.y += baseline - frame.baseline;
                mark
            }));
    }

    pub(super) fn height(&self) -> f64 {
        self.region_height
            .unwrap_or(self.st.page_height - self.st.margin_top - self.st.margin_bottom)
            .max(0.)
    }

    // The base-14 text path counts leading in its baseline advance. Frames
    // use the gap from the bottom of one frame to the top of the next.
    pub(super) fn block_gap(&self) -> f64 {
        if self.st.font_family.is_some() || self.heading.is_some() {
            self.st.par_spacing
        } else {
            self.st.par_spacing + self.st.line_height
                - self.st.font_size * self.m.cap_height(FontId::Regular) / 1000.
        }
    }

    pub(super) fn measure_width(&mut self, start: usize, width: f64, align: HAlign) {
        if let Some(measure) = &mut self.measure {
            measure.width = measure.width.max(width);
            if align != HAlign::Left {
                measure.aligned.push((start..self.items.len(), align));
            }
        }
    }

    pub(super) fn frame(&self, s: &'a Shape, width: f64) -> Box<Frame> {
        let height = self.height();
        if let ShapeKind::Transform(t) = &s.kind {
            return self
                .transformed(s, t, width, height)
                .unwrap_or_else(|error| {
                    Box::new(Frame {
                        error: Some(error),
                        ..Frame::default()
                    })
                });
        }
        let mut frame = self.frame_in(s, width, height);
        if let ShapeKind::Repeat { gap, justify } = s.kind {
            let piece = std::mem::replace(&mut frame.width, width);
            let advance = piece + gap;
            let items = std::mem::take(&mut frame.items);
            if !frame.bookmarks.is_empty() || !width.is_finite() || advance < 0. {
                frame.error = Some("unbounded repeat or repeated heading");
            } else if piece > 0. && advance > 0. && piece <= width {
                // There is no gap after the last copy. Measure the body once,
                // then spread the residual space over the intervening gaps.
                let count = ((width + gap) / advance).floor();
                let slack = width - piece - (count - 1.) * advance;
                let (start, step) = if justify && count > 1. {
                    (0., (width - piece) / (count - 1.))
                } else {
                    (offset(s.align, slack), advance)
                };
                let copies = (count as usize).min(1000);
                if items.len().saturating_mul(copies) > 100_000 {
                    frame.error = Some("too many repeated drawing items");
                    return frame;
                }
                for i in 0..copies {
                    let first = frame.items.len();
                    frame.items.extend_from_slice(&items);
                    translate(&mut frame.items[first..], start + i as f64 * step, 0.);
                }
            }
        }
        frame
    }

    fn transformed(
        &self,
        s: &'a Shape,
        t: &Transform,
        width: f64,
        height: f64,
    ) -> Result<Box<Frame>, &'static str> {
        let body = s.body.as_deref().unwrap_or_default();
        for block in body {
            match block {
                Block::Style(st) if !st.same_page(self.st) => {
                    return Err("page settings in a transform")
                }
                Block::Equation(_) => return Err("display equation in a transform"),
                _ => (),
            }
        }
        let mut natural = None;
        let [a, b, c, d] = match t.op {
            TransformOp::Move(_) => [1., 0., 0., 1.],
            TransformOp::Rotate(angle) => {
                let (sin, cos) = angle.sin_cos();
                // Keep exact quarter turns from growing a frame by a few
                // ulps and pushing an otherwise fitting frame to a new page.
                [cos, sin, -sin, cos].map(|v| if v.abs() < 1e-14 { 0. } else { v })
            }
            TransformOp::Skew([ax, ay]) => {
                if ax.cos().abs() < 1e-12 || ay.cos().abs() < 1e-12 {
                    return Err("undefined skew angle");
                }
                [1., ay.tan(), ax.tan(), 1.]
            }
            TransformOp::Scale([x, y]) => {
                // Absolute targets need an intrinsic measurement. Ratio-only
                // scaling knows the available region before laying out text.
                let mut factor = |axis: Option<Rel>, horizontal| match axis {
                    Some(Rel::Ratio(r)) => Some(r),
                    Some(Rel::Pt(pt)) => {
                        let f = natural.get_or_insert_with(|| self.frame_in(s, width, height));
                        Some(pt / if horizontal { f.width } else { f.height })
                    }
                    Some(Rel::Mixed { .. }) => unreachable!("scale takes a length or a ratio"),
                    None => None,
                };
                let (x, y) = (factor(x, true), factor(y, false));
                let x = x.or(y).ok_or("scale requires at least one non-auto axis")?;
                [x, 0., 0., y.unwrap_or(x)]
            }
        };
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return Err("singular or non-finite frame transform");
        }
        let bounds = |w: f64, h: f64| (a.abs() * w + c.abs() * h, b.abs() * w + d.abs() * h);
        let mut frame = if t.reflow {
            // First wrap in the region available before the transform. For
            // rotations and skews this is the enclosing pre-rotation/shear
            // rectangle; for scaling it is the inverse-scaled region.
            let (w, h) = if matches!(t.op, TransformOp::Scale(_)) {
                (width / a.abs(), height / d.abs())
            } else {
                bounds(width, height)
            };
            let mut f = self.frame_in(s, w, h);
            // Relative sizes and offsets are painted against the measured
            // frame, not the larger wrapping region. A plain text flow has
            // already been aligned to its natural width by frame_in.
            let plain = body.iter().all(|b| {
                matches!(b, Block::Paragraph { content, .. }
                if content.iter().all(|i| matches!(i, Inline::Text { .. } | Inline::LineBreak)))
            });
            if !plain && (w != f.width || h != f.height) {
                let paint = self.frame_in(s, f.width, f.height);
                f.items = paint.items;
                f.bookmarks = paint.bookmarks;
                f.error = f.error.or(paint.error);
            }
            f
        } else {
            natural.unwrap_or_else(|| self.frame_in(s, width, height))
        };
        let (w, h) = (frame.width, frame.height);
        let (dx, dy) = if let TransformOp::Move([dx, dy]) = t.op {
            (dx.resolve(width), dy.resolve(height))
        } else if t.reflow {
            // The minimum of a linear form on the rectangle is the sum
            // of its negative contributions. Moving that corner to zero
            // cancels the pivot and also handles reflections.
            (frame.width, frame.height) = bounds(w, h);
            (
                -(a * w).min(0.) - (c * h).min(0.),
                -(b * w).min(0.) - (d * h).min(0.),
            )
        } else {
            let x = offset(t.origin.0, w);
            let y = match t.origin.1 {
                VAlign::Top => 0.,
                VAlign::Horizon => h / 2.,
                VAlign::Bottom => h,
            };
            (x - a * x - c * y, y - b * x - d * y)
        };
        if ![frame.width, frame.height, dx, dy]
            .into_iter()
            .all(f64::is_finite)
        {
            return Err("non-finite transformed frame");
        }
        if b != 0. && !frame.bookmarks.is_empty() {
            return Err("rotated or vertically skewed heading destination");
        }
        for mark in &mut frame.bookmarks {
            mark.y = d * mark.y + dy;
        }
        frame.baseline = frame.height;
        if !frame.items.is_empty() {
            frame.items.insert(
                0,
                DrawItem::Transform {
                    x: 0.,
                    y: 0.,
                    w: frame.width,
                    matrix: Box::new(Affine([a, b, c, d, dx, dy])),
                },
            );
            frame.items.push(DrawItem::Restore);
        }
        Ok(frame)
    }

    fn frame_in(&self, s: &'a Shape, width: f64, height: f64) -> Box<Frame> {
        let mut frame = Box::<Frame>::default();
        let square = matches!(s.kind, ShapeKind::Square | ShapeKind::Circle);
        let round = matches!(s.kind, ShapeKind::Ellipse | ShapeKind::Circle);
        let mut w = s.width.map(|l| l.resolve(width).max(0.));
        let mut h = s.height.map(|l| l.resolve(height).max(0.));
        if s.fraction > 0. {
            w = Some(width);
        }
        if square {
            let side = match (w, h) {
                (Some(a), Some(b)) => Some(a.min(b)),
                _ => w.or(h),
            };
            w = side;
            h = side;
        }
        if s.body.is_none() && !matches!(s.kind, ShapeKind::Block | ShapeKind::Box) {
            let side = 30f64.min(height).min(width);
            frame.width = w.unwrap_or(if square { side } else { 45f64.min(width) });
            frame.height = h.unwrap_or(if square { side } else { 30f64.min(height) });
            paint(s, frame.width, frame.height, &mut frame.items);
            return frame;
        }
        let [top, right, bottom, left] = s.inset;
        let scale = if round { FRAC_1_SQRT_2 } else { 1. };
        let inner_w = |w| (w * scale - left.resolve(w) - right.resolve(w)).max(0.);
        let inner_h = |h| (h * scale - top.resolve(h) - bottom.resolve(h)).max(0.);
        let available = inner_w(w.unwrap_or(width));
        let mut inner = Self::new(self.st, self.m, self.paints);
        inner.cell = Some((available, HAlign::Left));
        inner.region_height = Some(inner_h(h.unwrap_or(height)));
        inner.placed = true;
        inner.y = 0.;
        inner.measure = Some(Box::default());
        inner.blocks(s.body.as_deref().unwrap_or_default(), [0.; 2]);
        let m = inner.measure.take().unwrap();
        frame.width = w.unwrap_or_else(|| fit(m.width, width, left, right, scale));
        frame.height = h.unwrap_or_else(|| fit(inner.y, height, top, bottom, scale));
        if square && w.is_none() {
            frame.width = frame.width.max(frame.height).min(width);
            frame.height = frame.width;
        }
        let (fw, fh) = (frame.width, frame.height);
        let dx = left.resolve(fw) + fw * (1. - scale) / 2.;
        let dy = top.resolve(fh) + fh * (1. - scale) / 2.;
        // Correct center/right alignment for the width actually occupied,
        // not the (usually much wider) space initially available for wraps.
        let diff = inner_w(fw) - available;
        if diff != 0. {
            for (range, align) in m.aligned {
                translate(&mut inner.items[range], diff * offset(align, 1.), 0.);
            }
        }
        inner.distribute_height(inner_h(fh));
        frame.baseline = m.baseline.map_or(fh, |b| b + dy) - s.baseline.resolve(fh);
        frame.error = inner.error;
        paint(s, fw, fh, &mut frame.items);
        translate(&mut inner.items, dx, dy);
        frame.items.append(&mut inner.items);
        for mark in &mut inner.bookmarks {
            mark.y += dy;
        }
        frame.bookmarks = inner.bookmarks;
        frame
    }

    fn frame_gap(&mut self, above: Option<f64>) {
        // An explicit above replaces the implicit gap after a paragraph,
        // including a paragraph ending in inline boxes.
        let implicit = if self.after_frame {
            self.block_gap()
        } else {
            self.st.par_spacing
        };
        if self.after == implicit {
            self.after = 0.;
        }
        self.gap(above.unwrap_or_else(|| self.block_gap()));
    }

    pub(super) fn put_shape(&mut self, s: &'a Shape, ml: f64, width: f64, align: HAlign) {
        let mut frame = self.frame(s, width);
        self.error = self.error.or(frame.error);
        self.frame_gap(s.above);
        let x = ml + offset(align, width - frame.width);
        // Empty, fixed-height blocks can span pages. Don't loop indefinitely
        // on degenerate page regions or hostile heights.
        if s.breakable && !self.placed && frame.height > self.height() + 1e-6 {
            let full = self.height();
            if full <= 0.
                || frame.height > full * 4096.
                || s.body.as_ref().is_some_and(|b| !b.is_empty())
            {
                self.error = Some("oversized breakable block with content or too many pages");
                return;
            }
            let mut remaining = frame.height;
            while remaining > 1e-6 {
                let top = self.next_y(0., 0., 0.);
                let h = (self.st.page_height - self.st.margin_bottom - top)
                    .max(0.)
                    .min(remaining);
                let start = self.items.len();
                paint(s, frame.width, h, &mut self.items);
                translate(&mut self.items[start..], x, top);
                self.y = top + h;
                self.fresh = false;
                remaining -= h;
                if remaining > 1e-6 {
                    self.finish_page();
                }
            }
        } else {
            let top = self.next_y(0., 0., frame.height);
            let start = self.items.len();
            self.bookmark(top);
            if matches!(s.kind, ShapeKind::Repeat { .. }) {
                if let Some(m) = &mut self.measure {
                    m.baseline.get_or_insert(top + frame.baseline);
                }
            }
            translate(&mut frame.items, x, top);
            self.items.append(&mut frame.items);
            for mark in &mut frame.bookmarks {
                mark.y += top;
            }
            self.bookmarks.append(&mut frame.bookmarks);
            self.measure_width(start, ml + frame.width, align);
            self.y = top + frame.height;
            self.fresh = false;
        }
        self.after_frame = true;
        self.after = s.below.unwrap_or_else(|| self.block_gap());
    }

    pub(super) fn put_segment(&mut self, line: &Segment, ml: f64, width: f64, align: HAlign) {
        let point = |[x, y]: [Rel; 2]| [x.resolve(width), y.resolve(self.height())];
        let start = point(line.start);
        let end = line.end.map(point).unwrap_or_else(|| {
            let len = line.length.resolve(width);
            [
                start[0] + len * line.angle.cos(),
                start[1] + len * line.angle.sin(),
            ]
        });
        let w = start[0].max(end[0]).max(0.);
        let h = start[1].max(end[1]).max(0.);
        let path = Path {
            start,
            edges: vec![Edge::Line(end)],
            closed: false,
            even_odd: false,
            fill: None,
            stroke: (line.stroke.width > 0.).then(|| line.stroke.clone()),
        };
        self.put_path(path, [w, h], [line.above, line.below], ml, width, align);
    }

    pub(super) fn put_path(
        &mut self,
        path: Path,
        [w, h]: [f64; 2],
        [above, below]: [Option<f64>; 2],
        ml: f64,
        width: f64,
        align: HAlign,
    ) {
        if !w.is_finite() || !h.is_finite() {
            self.error = Some("non-finite path dimensions");
            return;
        }
        self.frame_gap(above);
        let y = self.next_y(0., 0., h);
        let first = self.items.len();
        if !path.edges.is_empty() && (path.stroke.is_some() || path.fill.is_some()) {
            self.items.push(DrawItem::Path {
                x: ml + offset(align, width - w),
                y,
                w,
                h,
                path: Box::new(path),
            });
        }
        self.measure_width(first, ml + w, align);
        self.y = y + h;
        self.fresh = false;
        self.after_frame = true;
        self.after = below.unwrap_or_else(|| self.block_gap());
    }
}

/// The stroke is centered on the boundary. A specified radius describes
/// the outer edge, so subtract half the stroke to find the path radius.
fn paint(s: &Shape, width: f64, height: f64, items: &mut Vec<DrawItem>) {
    if s.fill.is_none() && s.stroke.iter().all(Option::is_none) {
        return;
    }
    let [t, r, b, l] = s.outset;
    let (x, y) = (-l.resolve(width), -t.resolve(height));
    let (w, h) = (width - x + r.resolve(width), height - y + b.resolve(height));
    if w <= 0. || h <= 0. {
        return;
    }
    let uniform = s.stroke.iter().all(|v| *v == s.stroke[0]);
    let stroke = if uniform { s.stroke[0].clone() } else { None };
    let mut push = |path: Path| {
        items.push(DrawItem::Path {
            x,
            y,
            w,
            h,
            path: Box::new(path),
        })
    };
    if matches!(s.kind, ShapeKind::Circle | ShapeKind::Ellipse) {
        let (a, b) = (w / 2., h / 2.);
        // Minimize the radial error of four cubic quadrants.
        let (kx, ky) = (0.551784 * a, 0.551784 * b);
        push(Path {
            start: [0., b],
            edges: vec![
                Edge::Cubic([0., b - ky], [a - kx, 0.], [a, 0.]),
                Edge::Cubic([a + kx, 0.], [w, b - ky], [w, b]),
                Edge::Cubic([w, b + ky], [a + kx, h], [a, h]),
                Edge::Cubic([a - kx, h], [0., b + ky], [0., b]),
            ],
            closed: true,
            even_odd: false,
            fill: s.fill.clone(),
            stroke,
        });
        return;
    }
    let half = s
        .stroke
        .each_ref()
        .map(|v| v.as_ref().map_or(0., |s| s.width / 2.));
    let min = w.min(h);
    let radii: [f64; 4] = std::array::from_fn(|i| {
        let d = half[i].max(half[(i + 3) % 4]);
        (s.radius[i].resolve(min + 2. * d) - d).clamp(0., min / 2.)
    });
    // Local coordinates on each side: u along the edge, v towards the center.
    let point = |i: usize, u: f64, v: f64| match i {
        0 => [u, v],
        1 => [w - v, u],
        2 => [w - u, h - v],
        _ => [v, h - u],
    };
    let lengths = [w, h, w, h];
    if stroke.is_some() || s.fill.is_some() {
        let mut edges = Vec::with_capacity(8);
        let k = 4. / 3. * (2f64.sqrt() - 1.);
        for (i, &len) in lengths.iter().enumerate() {
            let radius = radii[(i + 1) % 4];
            edges.push(Edge::Line(point(i, len - radius, 0.)));
            if radius > 0. {
                let control = radius * (1. - k);
                edges.push(Edge::Cubic(
                    point(i, len - control, 0.),
                    point(i, len, control),
                    point(i, len, radius),
                ));
            }
        }
        push(Path {
            start: [radii[0], 0.],
            edges,
            closed: true,
            even_odd: false,
            fill: s.fill.clone(),
            stroke,
        });
    }
    if uniform {
        return;
    }
    for (i, side) in s.stroke.iter().enumerate() {
        let Some(stroke) = side else { continue };
        let j = (i + 1) % 4;
        let (a, b) = (radii[i], radii[j]);
        let len = lengths[i];
        let p = |u, v| point(i, u, v);
        if a == 0. && b == 0. && stroke.dash.is_empty() {
            // Miter adjacent different colors along the corner diagonal.
            let (left, right, d) = (half[(i + 3) % 4], half[j], half[i]);
            push(Path {
                start: p(left, d),
                edges: vec![
                    Edge::Line(p(-left, -d)),
                    Edge::Line(p(len + right, -d)),
                    Edge::Line(p(len - right, d)),
                ],
                closed: true,
                even_odd: false,
                fill: Some(stroke.paint.clone()),
                stroke: None,
            });
        } else {
            // Split the arcs at 45 degrees between the two neighboring colors.
            let q = 1. - FRAC_1_SQRT_2;
            let k = 4. / 3. * (std::f64::consts::PI / 16.).tan();
            let d = k * FRAC_1_SQRT_2;
            let mut edges = Vec::with_capacity(3);
            if a > 0. {
                edges.push(Edge::Cubic(
                    p(a * (q + d), a * (q - d)),
                    p(a * (1. - k), 0.),
                    p(a, 0.),
                ));
            }
            edges.push(Edge::Line(p(len - b, 0.)));
            if b > 0. {
                edges.push(Edge::Cubic(
                    p(len - b * (1. - k), 0.),
                    p(len - b * (q + d), b * (q - d)),
                    p(len - b * q, b * q),
                ));
            }
            push(Path {
                start: p(a * q, a * q),
                edges,
                closed: false,
                even_odd: false,
                fill: None,
                stroke: Some(stroke.clone()),
            });
        }
    }
}
