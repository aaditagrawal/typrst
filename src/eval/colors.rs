//! Color expressions keep their original space and alpha until painted.
use super::*;
use ColorSpace::*;
use Value::{Angle, Channels, Color, Int, Percent};

type Result<T> = std::result::Result<T, &'static str>;
type Components = [f32; 4]; // Last channel is alpha except in CMYK, where it is black.
const UNSUPPORTED: &str = "unsupported color operation or arguments";

impl ColorSpace {
    pub(super) fn name(self) -> &'static str {
        match self {
            Rgb => "rgb",
            Luma => "luma",
            Cmyk => "cmyk",
            LinearRgb => "linear-rgb",
            Hsl => "hsl",
            Hsv => "hsv",
            Oklab => "oklab",
            Oklch => "oklch",
        }
    }
}

pub(super) fn space(name: &str) -> Option<ColorSpace> {
    let spaces: &[ColorSpace] = if name.starts_with("color.") {
        &[Rgb, Luma, Cmyk, Oklab, Oklch, Hsl, Hsv, LinearRgb]
    } else {
        &[Rgb, Luma, Cmyk, Oklab, Oklch]
    };
    let name = name.strip_prefix("color.").unwrap_or(name);
    spaces.iter().copied().find(|s| s.name() == name)
}

pub(super) fn constant(name: &str) -> Option<Value> {
    // Typst defines its palette as fractional channels, not hex literals. This
    // matters at rounding boundaries in e.g. a 50/50 RGB mix.
    Some(match name.strip_prefix("color.").unwrap_or(name) {
        "black" => Channels(Luma, [0., 0., 0., 1.]),
        "gray" => Channels(Luma, [0.66666663, 0., 0., 1.]),
        "silver" => Channels(Luma, [13. / 15., 0., 0., 1.]),
        "white" => Channels(Luma, [1., 0., 0., 1.]),
        "blue" => Channels(Rgb, [0., 0.454902, 0.85098, 1.]),
        "red" => Channels(Rgb, [1., 0.254902, 0.211765, 1.]),
        "green" => Channels(Rgb, [0.1803922, 0.8, 0.2509804, 1.]),
        "aqua" => Channels(Rgb, [0.4980392, 0.858823, 1., 1.]),
        "eastern" => Channels(Rgb, [0.13725, 0.615686, 0.678431, 1.]),
        "fuchsia" => Channels(Rgb, [0.941177, 0.070588, 0.745098, 1.]),
        "lime" => Channels(Rgb, [0.0039216, 1., 0.4392157, 1.]),
        "maroon" => Channels(Rgb, [0.521569, 0.078431, 0.294118, 1.]),
        "navy" => Channels(Rgb, [0., 0.121569, 0.247059, 1.]),
        "olive" => Channels(Rgb, [0.239216, 0.6, 0.4392157, 1.]),
        "orange" => Channels(Rgb, [1., 0.521569, 0.105882, 1.]),
        "purple" => Channels(Rgb, [0.694118, 0.05098, 0.788235, 1.]),
        "teal" => Channels(Rgb, [0.223529, 0.8, 0.8, 1.]),
        "yellow" => Channels(Rgb, [1., 0.8627451, 0., 1.]),
        _ => Value::ColorSpace(space(name)?),
    })
}

fn parts(v: &Value) -> Result<(ColorSpace, Components)> {
    match *v {
        Color([r, g, b]) => Ok((Rgb, [r, g, b, 255].map(|n| n as f32 / 255.))),
        Channels(s, c) => Ok((s, c)),
        _ => Err("expected a color"),
    }
}

pub(super) fn equal(lhs: &Value, rhs: &Value) -> bool {
    match (parts(lhs), parts(rhs)) {
        (Ok((s, a)), Ok((t, b))) if s == t && matches!(s, Rgb | Luma) => {
            // Equality rounds half up; Typst's hex/paint conversion rounds ties to even.
            let quantize = |x: f32| (x * 255.).round();
            a.map(quantize) == b.map(quantize)
        }
        _ => lhs == rhs,
    }
}

fn byte(x: f32) -> u8 {
    (x * 255.).round_ties_even() as u8
}

fn hex(c: Components) -> String {
    let [r, g, b, a] = c.map(byte);
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn from_hex(s: &str) -> Result<Value> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if !matches!(s.len(), 3 | 4 | 6 | 8) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected 3, 4, 6 or 8 hex digits");
    }
    let mut rgba = [255; 4];
    let width = if s.len() <= 4 { 1 } else { 2 };
    for (i, channel) in rgba.iter_mut().take(s.len() / width).enumerate() {
        let n = u8::from_str_radix(&s[i * width..(i + 1) * width], 16).unwrap();
        *channel = if width == 1 { n * 17 } else { n };
    }
    let [r, g, b, a] = rgba;
    Ok(if a == 255 {
        Color([r, g, b])
    } else {
        Channels(Rgb, rgba.map(|x| x as f32 / 255.))
    })
}

pub(super) fn construct(s: ColorSpace, args: &[Arg]) -> Result<Value> {
    if args.iter().any(|a| a.name.is_some()) {
        return Err(UNSUPPORTED);
    }
    if let [arg] = args {
        match &arg.value {
            Value::Str(text) if s == Rgb => return from_hex(text),
            v @ (Channels(..) | Color(_)) => return Ok(Channels(s, convert(v, s)?)),
            _ => (),
        }
    }
    let n = if s == Luma { 1 } else { 3 };
    if !(n..=n + 1).contains(&args.len()) || (s == Cmyk && args.len() != 4) {
        return Err(UNSUPPORTED);
    }
    let mut c = [0., 0., 0., 1.];
    for (i, arg) in args.iter().enumerate() {
        let k = if i == n { 3 } else { i };
        c[k] = match (s, k, &arg.value) {
            (Hsl | Hsv, 0, Angle(a)) | (Oklch, 2, Angle(a)) => {
                a.to_degrees().rem_euclid(360.) as f32
            }
            (Hsl | Hsv, 0, _) | (Oklch, 2, _) => return Err("expected a hue angle"),
            (Oklab | Oklch, 1, v) | (Oklab, 2, v) => match v {
                Percent(p) => (p * 0.4) as f32,
                _ => scalar(v).ok_or(UNSUPPORTED)? as f32,
            },
            (_, 3, Percent(p)) if s != Cmyk && *p < 1. && *p as f32 == 1. => {
                return Err("opacity too close to 100%")
            }
            (_, _, Percent(p)) if (0.0..=1.0).contains(p) => *p as f32,
            (Rgb | Hsl | Hsv | LinearRgb, _, Int(x @ 0..=255)) | (Luma, 0, Int(x @ 0..=255)) => {
                *x as f32 / 255.
            }
            _ => return Err("invalid color component"),
        };
        if !c[k].is_finite() {
            return Err("expected finite color components");
        }
    }
    if s == Rgb && c[3] == 1. && c[..3].iter().all(|&x| byte(x) as f32 / 255. == x) {
        let [r, g, b, _] = c.map(byte);
        return Ok(Color([r, g, b]));
    }
    Ok(Channels(s, c))
}

fn components(s: ColorSpace, c: Components, alpha: bool) -> Vec<Value> {
    let mut out = Vec::with_capacity(4);
    for (i, x) in c.into_iter().enumerate() {
        if (s == Luma && matches!(i, 1 | 2)) || (s != Cmyk && i == 3 && !alpha) {
            continue;
        }
        out.push(match (s, i) {
            (Hsl | Hsv, 0) | (Oklch, 2) => Angle((x as f64).to_radians()),
            (Oklab | Oklch, 1) | (Oklab, 2) => Value::Float(x as f64),
            _ => Percent(x as f64),
        });
    }
    out
}

pub(super) fn display(s: ColorSpace, c: Components) -> String {
    if s == Rgb {
        return format!("rgb(\"{}\")", hex(c));
    }
    let prefix = if matches!(s, Hsl | Hsv | LinearRgb) {
        "color."
    } else {
        ""
    };
    let values = components(s, c, c[3] != 1.)
        .iter()
        .map(|v| match v {
            Value::Float(x) => ((x * 1000.).round() / 1000.).to_string(),
            _ => value_str(v),
        })
        .collect::<Vec<_>>();
    format!("{prefix}{}({})", s.name(), values.join(", "))
}

fn linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(x: f32) -> f32 {
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    }
    .clamp(0., 1.)
}

// Ottosson's D65 Oklab transforms, operating on linear sRGB.
fn lab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}

fn from_lab(l: f32, a: f32, b: f32) -> [f32; 3] {
    let x = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
    let y = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
    let z = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
    [
        4.0767417 * x - 3.3077116 * y + 0.23096994 * z,
        -1.268438 * x + 2.6097574 * y - 0.34131938 * z,
        -0.0041960863 * x - 0.7034186 * y + 1.7076147 * z,
    ]
    .map(srgb)
}

pub(super) fn convert(v: &Value, target: ColorSpace) -> Result<Components> {
    let (s, c @ [x, y, z, a]) = parts(v)?;
    if s == target {
        return Ok(c);
    }
    if s == Oklch && target == Oklab {
        return Ok([x, y * z.to_radians().cos(), y * z.to_radians().sin(), a]);
    }
    let rgb = match s {
        Rgb => [x, y, z],
        Luma => [x; 3],
        LinearRgb => [x, y, z].map(srgb),
        Hsl | Hsv => {
            let chroma = if s == Hsl {
                (1. - (2. * z - 1.).abs()) * y
            } else {
                z * y
            };
            let min = z - if s == Hsl { chroma / 2. } else { chroma };
            let h = x / 60.;
            let mid = chroma * (1. - (h % 2. - 1.).abs());
            match h as u8 {
                0 | 6 => [chroma, mid, 0.],
                1 => [mid, chroma, 0.],
                2 => [0., chroma, mid],
                3 => [0., mid, chroma],
                4 => [mid, 0., chroma],
                _ => [chroma, 0., mid],
            }
            .map(|x| x + min)
        }
        Oklab => from_lab(x, y, z),
        Oklch => from_lab(x, y * z.to_radians().cos(), y * z.to_radians().sin()),
        Cmyk => return Err("CMYK conversion requires a color profile"),
    };
    if !rgb.iter().all(|x| x.is_finite()) {
        return Err(UNSUPPORTED);
    }
    let [r, g, b] = match target {
        Rgb => rgb,
        Hsl | Hsv => {
            let [r, g, b] = rgb;
            let hi = r.max(g).max(b);
            let lo = r.min(g).min(b);
            let d = hi - lo;
            let hue = if d == 0. {
                0.
            } else if hi == r {
                (g - b) / d
            } else if hi == g {
                (b - r) / d + 2.
            } else {
                (r - g) / d + 4.
            };
            let value = if target == Hsl { (hi + lo) / 2. } else { hi };
            let base = if target == Hsl {
                1. - (2. * value - 1.).abs()
            } else {
                hi
            };
            [
                (hue * 60.).rem_euclid(360.),
                if base == 0. { 0. } else { d / base },
                value,
            ]
        }
        LinearRgb => rgb.map(linear),
        Oklab => lab(rgb.map(linear)),
        Luma if a == 1. => {
            let [r, g, b] = rgb.map(linear);
            [srgb(0.21267286 * r + 0.71515214 * g + 0.072175 * b), 0., 0.]
        }
        _ => return Err("unsupported color conversion"),
    };
    Ok([r, g, b, a])
}

/// Typst's PDF ink components round half up, unlike sRGB hex values.
pub(super) fn cmyk_inks(channels: Components) -> [u8; 4] {
    channels.map(|x| (x * 255.).round() as u8)
}

pub(super) fn paint(v: &Value) -> Result<[u8; 3]> {
    if let Color(bytes) = v {
        return Ok(*bytes);
    }
    let [r, g, b, a] = convert(v, Rgb)?;
    if a != 1. {
        return Err("translucent paint is not implemented");
    }
    Ok([r, g, b].map(byte))
}

fn adjust(x: f32, amount: f32) -> f32 {
    (x + amount * if amount < 0. { x } else { 1. - x }).clamp(0., 1.)
}

fn mix<'a>(space: ColorSpace, values: impl Iterator<Item = &'a Value>) -> Result<Value> {
    if !matches!(space, Oklab | Rgb | LinearRgb | Luma) {
        return Err(UNSUPPORTED);
    }
    let mut sum = [0.; 4];
    let mut total = 0.;
    for value in values {
        let (v, w) = match value {
            Value::Array(pair) => match pair.as_slice() {
                [v, Percent(w)] => (v, *w as f32),
                [v, w] => (v, scalar(w).ok_or(UNSUPPORTED)? as f32),
                _ => return Err(UNSUPPORTED),
            },
            v => (v, 1.),
        };
        if !w.is_finite() || w < 0. {
            return Err(UNSUPPORTED);
        }
        total += w;
        for (sum, x) in sum.iter_mut().zip(convert(v, space)?) {
            *sum += w * x;
        }
    }
    if !total.is_finite() || total <= 0. || !sum.iter().all(|x| x.is_finite()) {
        return Err("expected a finite mix with a positive sum of weights");
    }
    Ok(Channels(space, sum.map(|x| x / total)))
}

pub(super) fn method(receiver: Option<&Value>, method: &str, args: &[Arg]) -> Result<Value> {
    let mut options = args
        .iter()
        .filter_map(|a| Some((a.name.as_deref()?, &a.value)));
    let mut space = if method == "rotate" { Oklch } else { Oklab };
    let mut alpha = true;
    match (method, options.next()) {
        (_, None) | ("mix" | "negate", Some(("space", Value::Auto))) => (),
        ("negate" | "rotate" | "mix", Some(("space", Value::ColorSpace(s)))) => space = *s,
        ("components", Some(("alpha", Value::Bool(a)))) => alpha = *a,
        _ => return Err(UNSUPPORTED),
    }
    if options.next().is_some() {
        return Err(UNSUPPORTED);
    }
    let mut values = receiver
        .into_iter()
        .chain(args.iter().filter(|a| a.name.is_none()).map(|a| &a.value));
    if method == "mix" {
        return mix(space, values);
    }
    let v = values.next().ok_or(UNSUPPORTED)?;
    let (s, mut c) = parts(v)?;
    let arg = values.next();
    if values.next().is_some() {
        return Err(UNSUPPORTED);
    }
    match (method, arg) {
        ("space", None) => return Ok(Value::ColorSpace(s)),
        ("to-hex", None) => return Ok(Value::Str(hex(convert(v, Rgb)?))),
        ("components", None) => return Ok(Value::Array(components(s, c, alpha))),
        (_, _) if s == Cmyk => return Err(UNSUPPORTED),
        (
            "lighten" | "darken" | "opacify" | "transparentize" | "saturate" | "desaturate",
            Some(Percent(p)),
        ) => {
            let mut amount = *p as f32;
            if matches!(method, "darken" | "transparentize" | "desaturate") {
                amount = -amount;
            }
            let range = match method {
                "opacify" | "transparentize" => 3..4,
                "saturate" | "desaturate" if s == Rgb => {
                    let mut hsv = convert(v, Hsv)?;
                    hsv[1] = adjust(hsv[1], amount);
                    return Ok(Channels(s, convert(&Channels(Hsv, hsv), s)?));
                }
                "saturate" | "desaturate" if matches!(s, Hsl | Hsv) => 1..2,
                "saturate" | "desaturate" => return Err(UNSUPPORTED),
                _ if matches!(s, Rgb | LinearRgb) => 0..3,
                _ if matches!(s, Hsl | Hsv) => 2..3,
                _ => 0..1,
            };
            for x in &mut c[range] {
                *x = adjust(*x, amount);
            }
        }
        ("negate", None) if s == Rgb && space == Rgb => {
            for x in &mut c[..3] {
                *x = 1. - *x;
            }
        }
        ("rotate", Some(Angle(a))) if matches!(space, Hsl | Hsv) && s == Rgb => {
            let mut h = convert(v, space)?;
            h[0] = (h[0] + a.to_degrees() as f32).rem_euclid(360.);
            c = convert(&Channels(space, h), s)?;
        }
        ("negate", None) | ("rotate", Some(Angle(_)))
            if s == Rgb && (space == Oklch || (method == "negate" && space == Oklab)) =>
        {
            let [l, x, y, _] = convert(v, Oklab)?;
            let [r, g, b] = if let Some(Angle(a)) = arg {
                let (sin, cos) = (*a as f32).sin_cos();
                from_lab(l, x * cos - y * sin, x * sin + y * cos)
            } else {
                from_lab(1. - l, -x, -y)
            };
            c[..3].copy_from_slice(&[r, g, b]);
        }
        _ => return Err(UNSUPPORTED),
    }
    Ok(Channels(s, c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> (Document, Vec<Diag>) {
        let (nodes, mut diags) = crate::syntax::parse(src);
        let doc = eval_plain(nodes, &mut diags, Path::new("."));
        (doc, diags)
    }

    #[test]
    fn byte_colors_and_unrounded_components() {
        assert_eq!(from_hex("#aB2f"), Ok(Color([170, 187, 34])));
        assert_eq!(from_hex("010203"), Ok(Color([1, 2, 3])));
        let (doc, d) = run(r##"
            #let c = color.rgb(30%, 50%, 70%, 50%)
            #if c.to-hex() == "#4c80b280" and repr(c.components(alpha: false)) == "(30%, 50%, 70%)" [
              #text(fill: c.opacify(100%))[yes]
            ]
            #if cmyk(5%, 10%, 20%, 75%).space() == cmyk and black.space() == luma [
              #text(fill: rgb("AB43").opacify(100%))[yes]
            ]
        "##);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            doc.paints.iter().map(|p| p.fill).collect::<Vec<_>>(),
            [[76, 128, 178], [170, 187, 68]]
        );
    }

    #[test]
    fn transforms_keep_spaces_and_do_not_round_intermediate_results() {
        for (expr, expected) in [
            ("luma(red)", "#8a8a8a"),
            ("color.hsl(-330deg, 128, 153)", "#cc9966"),
            ("color.linear-rgb(30%, 50%, 10%)", "#95bc59"),
            ("rgb(25%, 13%, 65%).darken(30%)", "#2d1774"),
            ("red.mix(blue, space: rgb)", "#805b87"),
            ("color.mix(red, blue)", "#a37095"),
            ("red.negate()", "#004b74"),
            ("red.transparentize(50%).opacify(-50%)", "#ff413640"),
        ] {
            let src = format!("#if {expr}.to-hex() == \"{expected}\" [ok]");
            let (doc, d) = run(&src);
            assert!(d.is_empty() && !doc.blocks.is_empty(), "{src}: {d:?}");
        }
    }

    #[test]
    fn unsupported_cmyk_gradients_are_diagnostics() {
        for args in [
            "c, c",
            "space: cmyk, c, red",
            "space: cmyk, c, c, c",
            "space: cmyk, c, (c, 80%)",
            "space: cmyk, space: cmyk, c, c",
            "space: cmyk, angle: 0deg, angle: 90deg, c, c",
        ] {
            let src = format!("#let c = cmyk(0%,0%,0%,0%)\n#rect(fill: gradient.linear({args}))");
            assert!(!run(&src).1.is_empty(), "{src}");
        }
    }

    #[test]
    fn unsupported_paint_and_invalid_arguments_are_diagnostics() {
        for src in [
            "#text(fill: rgb(10,20,30,99.99%))[x]",
            "#set page(fill: rgb(\"012345fe\"))",
            "#line(stroke: 1pt + red.transparentize(50%))",
            "#text(fill: cmyk(0%,0%,0%,0%))[x]",
            "#square(fill: cmyk(0%,0%,0%,101%))",
            "#rgb(\"éff\")",
            "#rgb(0,0,256)",
            "#rgb(-1,0,0)",
            "#rgb(101%,0%,0%)",
            "#rgb(255,0,0,alpha: 50%)",
            "#red.lighten(1)",
            "#red.rotate(20deg,space:rgb)",
        ] {
            assert!(!run(src).1.is_empty(), "{src}");
        }
    }
}
