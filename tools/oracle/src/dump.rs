//! Writes documents in the text format of FORMAT.md.

use std::fmt::Write;
use std::sync::Arc;

use rustc_hash::FxHashMap;
use typst::diag::{Severity, SourceDiagnostic, Tracepoint};
use typst::foundations::{Repr, Smart};
use typst::introspection::{Introspector, Location, Tag};
use typst::layout::{Abs, Frame, FrameItem, Point, Size, Transform};
use typst::model::{Destination, DocumentInfo, Numbering};
use typst::syntax::{DiagSpan, DiagSpanKind, FileId, VirtualRoot};
use typst::text::TextItem;
use typst::visualize::{
    Color, ColorSpace, Curve, CurveItem, ExchangeFormat, FillRule, FixedStroke, Geometry,
    Gradient, Image, ImageKind, ImageScaling, LineCap, LineJoin, Paint, PixelEncoding,
    ProcessColor, ProcessColorSpace, RasterFormat, RelativeTo, Shape, SpotColorant,
    SpotColorantName, Tiling,
};
use typst::{World, WorldExt};
use typst_layout::Page;

pub fn json(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

fn json_opt(s: Option<&str>) -> String {
    s.map(json).unwrap_or_else(|| "-".into())
}

pub fn num(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf" } else { "-inf" }.into();
    }
    let mut s = format!("{v:.4}");
    let len = s.trim_end_matches('0').trim_end_matches('.').len();
    s.truncate(len);
    if s == "-0" { "0".into() } else { s }
}

fn pt(v: Abs) -> String {
    num(v.to_pt())
}

fn nums<const N: usize>(vs: [f32; N]) -> String {
    vs.map(|v| num(v.into())).join(",")
}

fn hue(deg: f32) -> f32 {
    deg.rem_euclid(360.0)
}

pub fn fnv(data: &[u8]) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for &b in data {
        h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn process_color(c: &ProcessColor) -> String {
    match *c {
        ProcessColor::Luma(c) => format!("luma({})", nums([c.luma, c.alpha])),
        ProcessColor::Oklab(c) => format!("oklab({})", nums([c.l, c.a, c.b, c.alpha])),
        ProcessColor::Oklch(c) => {
            format!("oklch({})", nums([c.l, c.chroma, hue(c.hue.into_degrees()), c.alpha]))
        }
        ProcessColor::Rgb(c) => {
            format!("rgb({})", nums([c.red, c.green, c.blue, c.alpha]))
        }
        ProcessColor::LinearRgb(c) => {
            format!("linear-rgb({})", nums([c.red, c.green, c.blue, c.alpha]))
        }
        ProcessColor::Cmyk(c) => format!("cmyk({})", nums([c.c, c.m, c.y, c.k])),
        ProcessColor::Hsl(c) => format!(
            "hsl({})",
            nums([hue(c.hue.into_degrees()), c.saturation, c.lightness, c.alpha])
        ),
        ProcessColor::Hsv(c) => format!(
            "hsv({})",
            nums([hue(c.hue.into_degrees()), c.saturation, c.value, c.alpha])
        ),
    }
}

fn spot(colorant: &SpotColorant, tint: f64) -> String {
    let name = match &colorant.name {
        None => "-".into(),
        Some(SpotColorantName::All) => "all".into(),
        Some(SpotColorantName::Custom(name)) => json(name),
    };
    format!("spot({name},{},{})", num(tint), process_color(&colorant.fallback))
}

fn color(c: &Color) -> String {
    match c {
        Color::Process(c) => process_color(c),
        Color::Spot(c) => spot(&c.colorant, c.tint.get()),
    }
}

fn space(s: &ColorSpace) -> String {
    match s {
        ColorSpace::Process(s) => match s {
            ProcessColorSpace::Oklab => "oklab",
            ProcessColorSpace::Oklch => "oklch",
            ProcessColorSpace::Srgb => "rgb",
            ProcessColorSpace::D65Gray => "luma",
            ProcessColorSpace::LinearRgb => "linear-rgb",
            ProcessColorSpace::Hsl => "hsl",
            ProcessColorSpace::Hsv => "hsv",
            ProcessColorSpace::Cmyk => "cmyk",
        }
        .into(),
        ColorSpace::Spot(s) => spot(s, 1.0),
    }
}

fn relative(r: Smart<RelativeTo>) -> &'static str {
    match r {
        Smart::Auto => "auto",
        Smart::Custom(RelativeTo::Self_) => "self",
        Smart::Custom(RelativeTo::Parent) => "parent",
    }
}

fn paint(p: &Paint) -> String {
    match p {
        Paint::Solid(c) => color(c),
        Paint::Gradient(g) => {
            let r = |v: typst::layout::Ratio| num(v.get());
            let (head, angle) = match g {
                Gradient::Linear(g) => ("linear(".to_string(), Some(g.angle)),
                Gradient::Radial(g) => (
                    format!(
                        "radial({},{},{},{},{},{}",
                        r(g.center.x),
                        r(g.center.y),
                        r(g.radius),
                        r(g.focal_center.x),
                        r(g.focal_center.y),
                        r(g.focal_radius)
                    ),
                    None,
                ),
                Gradient::Conic(g) => ("conic(".to_string(), Some(g.angle)),
            };
            let mut s = head;
            if let Some(angle) = angle {
                s.push_str(&num(angle.to_deg()));
            }
            if let Gradient::Conic(g) = g {
                let _ = write!(s, ",{},{}", r(g.center.x), r(g.center.y));
            }
            let _ = write!(
                s,
                ",{},{},{}",
                space(&g.space()),
                relative(g.relative()),
                g.anti_alias()
            );
            for (c, offset) in g.stops_ref() {
                let _ = write!(s, ";{}@{}", color(c), r(*offset));
            }
            s.push(')');
            s
        }
        Paint::Tiling(t) => format!(
            "tiling({},{},{},{},{},{},{})",
            pt(t.size().x),
            pt(t.size().y),
            pt(t.spacing().x),
            pt(t.spacing().y),
            relative(t.relative()),
            pt(t.offset().x),
            pt(t.offset().y)
        ),
    }
}

fn paint_opt(p: Option<&Paint>) -> String {
    p.map(paint).unwrap_or_else(|| "-".into())
}

fn stroke(s: Option<&FixedStroke>) -> String {
    let Some(s) = s else { return "-".into() };
    let cap = match s.cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Square => "square",
    };
    let join = match s.join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    };
    let dash = match &s.dash {
        None => "-".into(),
        Some(d) => format!(
            "{}:{}",
            pt(d.phase),
            d.array.iter().map(|&v| pt(v)).collect::<Vec<_>>().join(",")
        ),
    };
    format!(
        "st({};{};{cap};{join};{};{dash})",
        paint(&s.paint),
        pt(s.thickness),
        num(s.miter_limit.get())
    )
}

fn matrix(t: Transform) -> String {
    format!("{} {} {}", linear(t), pt(t.tx), pt(t.ty))
}

fn linear(t: Transform) -> String {
    [t.sx, t.ky, t.kx, t.sy].map(|v| num(v.get())).join(" ")
}

fn point(out: &mut String, t: Transform, p: Point) {
    let x = t.sx.of(p.x) + t.kx.of(p.y) + t.tx;
    let y = t.ky.of(p.x) + t.sy.of(p.y) + t.ty;
    let _ = write!(out, " {} {}", pt(x), pt(y));
}

fn curve(c: &Curve, t: Transform) -> String {
    let mut s = String::new();
    for item in &c.0 {
        if !s.is_empty() {
            s.push(' ');
        }
        match *item {
            CurveItem::Move(p) => {
                s.push('M');
                point(&mut s, t, p);
            }
            CurveItem::Line(p) => {
                s.push('L');
                point(&mut s, t, p);
            }
            CurveItem::Cubic(a, b, c) => {
                s.push('C');
                point(&mut s, t, a);
                point(&mut s, t, b);
                point(&mut s, t, c);
            }
            CurveItem::Close => s.push('Z'),
        }
    }
    if s.is_empty() { "-".into() } else { s }
}

fn file_name(id: FileId) -> String {
    let path = id.vpath().get_without_slash();
    match id.root() {
        VirtualRoot::Project => path.into(),
        VirtualRoot::Package(spec) => format!("{spec}/{path}"),
    }
}

fn loc(world: &dyn World, span: DiagSpan) -> String {
    let id = match span.get() {
        DiagSpanKind::Detached => return "- -".into(),
        DiagSpanKind::Number { id, .. } | DiagSpanKind::Range { id, .. } => id,
    };
    let name = json(&file_name(id));
    let Some(range) = world.range(span) else { return format!("{name} ?") };
    // As in typst-kit's diagnostics: the file itself may start with a byte order mark, the source does not.
    let lines = match span.get() {
        DiagSpanKind::Number { .. } => world.source(id).ok().map(|s| s.lines().clone()),
        _ => world.file(id).ok().and_then(|bytes| bytes.lines().ok()),
    };
    let pos = lines.and_then(|lines| {
        let (l1, c1) = lines.byte_to_line_column(range.start)?;
        let (l2, c2) = lines.byte_to_line_column(range.end)?;
        Some(format!("{}:{}-{}:{}", l1 + 1, c1 + 1, l2 + 1, c2 + 1))
    });
    match pos {
        Some(pos) => format!("{name} {pos}"),
        None => format!("{name} #{}-{}", range.start, range.end),
    }
}

/// Internal errors name the source line in typst they come from; show it
/// relative to the repository, wherever this binary was built.
fn relocate(message: &str) -> String {
    let parts = message.split_once("(occurred at ").and_then(|(head, tail)| {
        Some(format!("{head}(occurred at {}", &tail[tail.find("crates/typst")?..]))
    });
    parts.unwrap_or_else(|| message.into())
}

/// State while a document is written.
pub struct Dumper<'a> {
    pub out: String,
    world: &'a dyn World,
    introspector: Option<Arc<dyn Introspector>>,
    ordinals: FxHashMap<Location, usize>,
}

#[derive(Copy, Clone)]
struct Container {
    ts: Transform,
    size: Size,
}

impl<'a> Dumper<'a> {
    pub fn new(world: &'a dyn World) -> Self {
        Self {
            out: String::new(),
            world,
            introspector: None,
            ordinals: FxHashMap::default(),
        }
    }

    pub fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    pub fn diagnostics<'d>(&mut self, diags: impl IntoIterator<Item = &'d SourceDiagnostic>) {
        for d in diags {
            let severity = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            let at = loc(self.world, d.span);
            self.line(format!("D {severity} {at} {}", json(&relocate(&d.message))));
            for hint in &d.hints {
                let at = loc(self.world, hint.span);
                self.line(format!("H {at} {}", json(&hint.v)));
            }
            for t in &d.trace {
                let at = loc(self.world, t.span.into());
                let (kind, name) = match &t.v {
                    Tracepoint::Call(name) => ("call", name.as_deref()),
                    Tracepoint::Show(name) => ("show", Some(&**name)),
                    Tracepoint::Import(name) => ("import", Some(&**name)),
                    Tracepoint::Include(name) => ("include", Some(&**name)),
                };
                self.line(format!("T0 {at} {kind} {}", json_opt(name)));
            }
        }
    }

    pub fn info(&mut self, info: &DocumentInfo) {
        let list = |v: &Vec<typst::ecow::EcoString>| serde_json::to_string(v).unwrap();
        self.line(format!("N title {}", json_opt(info.title.as_deref())));
        self.line(format!("N author {}", list(&info.author)));
        self.line(format!("N description {}", json_opt(info.description.as_deref())));
        self.line(format!("N keywords {}", list(&info.keywords)));
        let date = match &info.date {
            Smart::Auto => "auto".into(),
            Smart::Custom(None) => "-".into(),
            Smart::Custom(Some(date)) => json(&date.repr()),
        };
        self.line(format!("N date {date}"));
        let locale = match info.locale {
            Smart::Auto => "auto".into(),
            Smart::Custom(l) => l.rfc_3066().to_string(),
        };
        self.line(format!("N locale {locale}"));
    }

    pub fn html(&mut self, html: &str) {
        for line in html.strip_suffix('\n').unwrap_or(html).split('\n') {
            self.line(format!("X {}", json(line)));
        }
    }

    pub fn pages(&mut self, pages: &[Page], introspector: Arc<dyn Introspector>) {
        self.introspector = Some(introspector);
        for page in pages {
            let fill = match &page.fill {
                Smart::Auto => "auto".into(),
                Smart::Custom(p) => paint_opt(p.as_ref()),
            };
            let numbering = match &page.numbering {
                None => "-".into(),
                Some(Numbering::Pattern(p)) => {
                    match typst::foundations::IntoValue::into_value(p.clone()) {
                        typst::foundations::Value::Str(s) => json(&s),
                        _ => "func".into(),
                    }
                }
                Some(Numbering::Func(_)) => "func".into(),
            };
            let size = page.frame.size();
            self.line(format!(
                "P {} {} {fill} {} {} {} {} {} {numbering}",
                pt(size.x),
                pt(size.y),
                pt(page.bleed.left),
                pt(page.bleed.top),
                pt(page.bleed.right),
                pt(page.bleed.bottom),
                page.number
            ));
            if let Smart::Custom(Some(Paint::Tiling(t))) = &page.fill {
                self.tile("fill", t);
            }
            let ts = Transform::identity();
            self.frame(&page.frame, ts, Container { ts, size });
        }
    }

    fn frame(&mut self, frame: &Frame, ts: Transform, ctr: Container) {
        for (pos, item) in frame.items() {
            let at = ts.pre_concat(Transform::translate(pos.x, pos.y));
            match item {
                FrameItem::Group(group) => {
                    let ts = at.pre_concat(group.transform);
                    let ctr = if group.frame.kind().is_hard() {
                        Container { ts, size: group.frame.size() }
                    } else {
                        ctr
                    };
                    if let Some(clip) = &group.clip {
                        self.line(format!("CB {}", curve(clip, ts)));
                    }
                    self.frame(&group.frame, ts, ctr);
                    if group.clip.is_some() {
                        self.line("CE");
                    }
                }
                FrameItem::Text(text) => self.text(text, at, ctr),
                FrameItem::Shape(shape, _) => self.shape(shape, at, ctr),
                FrameItem::Image(image, size, _) => self.image(image, *size, at),
                FrameItem::Link(dest, size) => self.link(dest, *size, at),
                FrameItem::Tag(tag) => self.tag(tag, at),
            }
        }
    }

    fn container(&self, fill: Option<&Paint>, stroke: Option<&FixedStroke>, c: Container) -> String {
        let complex = |p: &Paint| !matches!(p, Paint::Solid(_));
        if fill.is_some_and(complex) || stroke.is_some_and(|s| complex(&s.paint)) {
            format!(
                "ctr({},{},{}) ",
                matrix(c.ts).replace(' ', ","),
                pt(c.size.x),
                pt(c.size.y)
            )
        } else {
            String::new()
        }
    }

    fn tiles(&mut self, fill: Option<&Paint>, stroke: Option<&FixedStroke>) {
        if let Some(Paint::Tiling(t)) = fill {
            self.tile("fill", t);
        }
        if let Some(Paint::Tiling(t)) = stroke.map(|s| &s.paint) {
            self.tile("stroke", t);
        }
    }

    fn tile(&mut self, what: &str, tiling: &Tiling) {
        self.line(format!("TB {what}"));
        let ts = Transform::identity();
        let frame = tiling.frame();
        self.frame(frame, ts, Container { ts, size: frame.size() });
        self.line("TE");
    }

    fn text(&mut self, text: &TextItem, at: Transform, ctr: Container) {
        let font = text.font.font();
        let name = font
            .post_script_name()
            .unwrap_or_else(|| font.info().family.to_string());
        let variations = &text.font.variations().0;
        let variations = if variations.is_empty() {
            "-".into()
        } else {
            variations
                .iter()
                .map(|(tag, v)| format!("{}={}", tag.to_str_lossy(), num(v.0.into())))
                .collect::<Vec<_>>()
                .join(",")
        };
        let lang = typst::text::Locale::new(text.lang, text.region).rfc_3066();
        let line = format!(
            "T {} {variations} {} {} {} {lang} {} {}{}",
            json(&name),
            pt(text.size),
            paint(&text.fill),
            stroke(text.stroke.as_ref()),
            matrix(at),
            self.container(Some(&text.fill), text.stroke.as_ref(), ctr),
            json(&text.text)
        );
        self.line(line);
        let mut x = Abs::zero();
        let mut y = Abs::zero();
        self.out.push('g');
        for g in &text.glyphs {
            let adv = g.x_advance.at(text.size);
            let _ = write!(
                self.out,
                " {},{},{},{},{},{}",
                g.id,
                pt(x + g.x_offset.at(text.size)),
                pt(-(y + g.y_offset.at(text.size))),
                pt(adv),
                g.range.start,
                g.range.end
            );
            x += adv;
            y += g.y_advance.at(text.size);
        }
        self.out.push('\n');
        self.tiles(Some(&text.fill), text.stroke.as_ref());
    }

    fn shape(&mut self, shape: &Shape, at: Transform, ctr: Container) {
        let path = match &shape.geometry {
            Geometry::Line(p) => {
                curve(&Curve(vec![CurveItem::Move(Point::zero()), CurveItem::Line(*p)]), at)
            }
            Geometry::Rect(size) => curve(&Curve::rect(*size), at),
            Geometry::Curve(c) => curve(c, at),
        };
        let rule = match shape.fill_rule {
            FillRule::NonZero => "nz",
            FillRule::EvenOdd => "eo",
        };
        let line = format!(
            "S {} {rule} {} {} {}{path}",
            paint_opt(shape.fill.as_ref()),
            stroke(shape.stroke.as_ref()),
            linear(at),
            self.container(shape.fill.as_ref(), shape.stroke.as_ref(), ctr),
        );
        self.line(line);
        self.tiles(shape.fill.as_ref(), shape.stroke.as_ref());
    }

    fn image(&mut self, image: &Image, size: Size, at: Transform) {
        let (kind, data) = match image.kind() {
            ImageKind::Raster(r) => {
                let kind = match r.format() {
                    RasterFormat::Exchange(ExchangeFormat::Png) => "png",
                    RasterFormat::Exchange(ExchangeFormat::Jpg) => "jpg",
                    RasterFormat::Exchange(ExchangeFormat::Gif) => "gif",
                    RasterFormat::Exchange(ExchangeFormat::Webp) => "webp",
                    RasterFormat::Pixel(p) => match p.encoding {
                        PixelEncoding::Rgb8 => "rgb8",
                        PixelEncoding::Rgba8 => "rgba8",
                        PixelEncoding::Luma8 => "luma8",
                        PixelEncoding::Lumaa8 => "lumaa8",
                    },
                };
                (kind.to_string(), r.data().as_slice())
            }
            ImageKind::Svg(s) => ("svg".to_string(), s.data().as_slice()),
            ImageKind::Pdf(p) => {
                let data: &[u8] = p.document().pdf().data().as_ref();
                (format!("pdf:{}", p.page_index()), data)
            }
        };
        let scaling = match image.scaling() {
            Smart::Auto => "auto",
            Smart::Custom(ImageScaling::Smooth) => "smooth",
            Smart::Custom(ImageScaling::Pixelated) => "pixelated",
        };
        self.line(format!(
            "I {kind} {} {} {} {} {} {scaling} {} {} {}",
            pt(size.x),
            pt(size.y),
            matrix(at),
            num(image.width()),
            num(image.height()),
            data.len(),
            fnv(data),
            json_opt(image.alt())
        ));
    }

    fn link(&mut self, dest: &Destination, size: Size, at: Transform) {
        let at_pos = |kind: &str, p: typst::introspection::PagedPosition| {
            format!("{kind}:{},{},{}", p.page, pt(p.point.x), pt(p.point.y))
        };
        let dest = match dest {
            Destination::Url(url) => format!("url:{}", json(url)),
            Destination::Position(p) => at_pos("pos", *p),
            Destination::Location(l) => self
                .introspector
                .as_ref()
                .and_then(|i| i.position(*l))
                .and_then(|p| p.as_paged())
                .map(|p| at_pos("loc", p))
                .unwrap_or_else(|| "loc:?".into()),
        };
        self.line(format!("L {dest} {} {} {}", pt(size.x), pt(size.y), matrix(at)));
    }

    fn tag(&mut self, tag: &Tag, at: Transform) {
        let next = self.ordinals.len();
        let n = *self.ordinals.entry(tag.location()).or_insert(next);
        let (x, y) = (pt(at.tx), pt(at.ty));
        match tag {
            Tag::Start(elem, flags) => {
                let flags = match (flags.introspectable, flags.tagged) {
                    (true, true) => "it",
                    (true, false) => "i",
                    (false, true) => "t",
                    (false, false) => "-",
                };
                let label = elem.label().map(|l| l.resolve().as_str().to_string());
                self.line(format!(
                    "G + {n} {} {flags} {x} {y} {}",
                    elem.elem().name(),
                    json_opt(label.as_deref())
                ));
            }
            Tag::End(..) => self.line(format!("G - {n} {x} {y}")),
        }
    }
}
