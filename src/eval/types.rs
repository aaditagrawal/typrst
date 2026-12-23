//! Direction, alignment and version values. Layout itself is still LTR-only.
use super::*;
use Direction::{Btt, Ltr, Rtl, Ttb};
use VAlign::{Bottom, Horizon, Top};
use Value::{Alignment, Int};
use XAlign::{Center, End, Left, Right, Start};

type Output = Result<Value, &'static str>;

impl Direction {
    pub(super) fn name(self) -> &'static str {
        match self {
            Ltr => "ltr",
            Rtl => "rtl",
            Ttb => "ttb",
            Btt => "btt",
        }
    }

    fn inv(self) -> Self {
        match self {
            Ltr => Rtl,
            Rtl => Ltr,
            Ttb => Btt,
            Btt => Ttb,
        }
    }

    fn start(self) -> Value {
        match self {
            Ltr => Alignment(Some(Left), None),
            Rtl => Alignment(Some(Right), None),
            Ttb => Alignment(None, Some(Top)),
            Btt => Alignment(None, Some(Bottom)),
        }
    }
}

impl XAlign {
    pub(super) fn resolve(self) -> HAlign {
        match self {
            Start | Left => HAlign::Left,
            Center => HAlign::Center,
            End | Right => HAlign::Right,
        }
    }

    fn inv(self) -> Self {
        match self {
            Start => End,
            Left => Right,
            Center => Center,
            Right => Left,
            End => Start,
        }
    }
}

impl VAlign {
    fn inv(self) -> Self {
        match self {
            Top => Bottom,
            Horizon => Horizon,
            Bottom => Top,
        }
    }
}

pub(super) fn alignment(x: Option<XAlign>, y: Option<VAlign>) -> String {
    let x = x.map(|x| match x {
        Start => "start",
        Left => "left",
        Center => "center",
        Right => "right",
        End => "end",
    });
    let y = y.map(|y| match y {
        Top => "top",
        Horizon => "horizon",
        Bottom => "bottom",
    });
    match (x, y) {
        (Some(x), Some(y)) => format!("{x} + {y}"),
        (x, y) => x.or(y).unwrap_or_default().into(),
    }
}

pub(super) fn direction(name: &str) -> Option<Value> {
    Some(Value::Direction(match name {
        "ltr" => Ltr,
        "rtl" => Rtl,
        "ttb" => Ttb,
        "btt" => Btt,
        _ => return None,
    }))
}

pub(super) fn side(name: &str) -> Option<Value> {
    Some(match name {
        "start" => Alignment(Some(Start), None),
        "left" => Alignment(Some(Left), None),
        "center" => Alignment(Some(Center), None),
        "right" => Alignment(Some(Right), None),
        "end" => Alignment(Some(End), None),
        "top" => Alignment(None, Some(Top)),
        "horizon" => Alignment(None, Some(Horizon)),
        "bottom" => Alignment(None, Some(Bottom)),
        _ => return None,
    })
}

pub(super) fn version(args: &[Arg]) -> Output {
    let mut parts = Vec::new();
    for arg in args {
        if arg.name.is_some() {
            return Err("expected positional version components");
        }
        let items = match &arg.value {
            Value::Array(items) => items.as_slice(),
            other => std::slice::from_ref(other),
        };
        for item in items {
            let Int(n) = item else {
                return Err("expected an integer version component");
            };
            parts.push(u32::try_from(*n).map_err(|_| "version component out of range")?);
        }
    }
    Ok(Value::Version(Version(parts.into())))
}

pub(super) fn stored_field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Dict(ps) => Some(&ps.iter().find(|(k, _)| k == name)?.1),
        Value::Arguments(args) => template::named(args, name),
        Value::Element(e) if name == "body" => Some(&e.body),
        Value::Element(e) if name == "level" => e.level.as_ref(),
        _ => None,
    }
}

/// Traverse stored fields by reference, materializing only the result or a
/// computed field such as the `x` in `options.align.x`.
pub(super) fn fields(mut value: &Value, path: &str) -> Option<Value> {
    let mut fields = path.split('.');
    while let Some(name) = fields.next() {
        if let Some(next) = stored_field(value, name) {
            value = next;
        } else {
            return fields.try_fold(field(value, name)?, |v, name| field(&v, name));
        }
    }
    Some(value.clone())
}

fn field(value: &Value, name: &str) -> Option<Value> {
    match (value, name) {
        (Value::Length(l), "em") => Some(Value::Float(l.parts().1)),
        (Value::Length(l), "abs") => Some(Value::Length(Length::Pt(l.parts().0))),
        (Value::Relative { ratio, .. }, "ratio") => Some(Value::Percent(*ratio)),
        (Value::Relative { pt, em, .. }, "length") => {
            Some(Value::Length(Length::from_parts(*pt, *em)))
        }
        (Value::Type("direction"), _) => direction(name),
        (Value::Type("alignment"), _) => side(name),
        (Alignment(x, _), "x") => Some(x.map_or(Value::None, |x| Alignment(Some(x), None))),
        (Alignment(_, y), "y") => Some(y.map_or(Value::None, |y| Alignment(None, Some(y)))),
        (Value::Version(v), _) => {
            // Unlike .at(), named fields require an explicit component.
            let i = match name {
                "major" => 0,
                "minor" => 1,
                "patch" => 2,
                _ => return None,
            };
            Some(Int(i64::from(*v.0.get(i)?)))
        }
        _ => None,
    }
}

pub(super) fn relative_arith(l: &Value, op: ArithOp, r: &Value) -> Output {
    use Value::{Length, Percent, Relative};
    let components = |v: &Value| match *v {
        Percent(ratio) => Ok([ratio, 0., 0.]),
        Length(l) => Ok([0., l.parts().0, l.parts().1]),
        Relative { ratio, pt, em } => Ok([ratio, pt, em]),
        _ => Err("expected a ratio, length or relative length"),
    };
    let [ratio, pt, em] = match op {
        ArithOp::Add | ArithOp::Sub => {
            let [a, b, c] = components(l)?;
            let [x, y, z] = components(r)?;
            let sign = if op == ArithOp::Add { 1. } else { -1. };
            [a + sign * x, b + sign * y, c + sign * z]
        }
        ArithOp::Mul if scalar(l).is_some() => components(r)?.map(|v| v * scalar(l).unwrap()),
        ArithOp::Mul | ArithOp::Div => {
            let n = scalar(r).ok_or("expected a scalar")?;
            components(l)?.map(|v| if op == ArithOp::Mul { v * n } else { v / n })
        }
    };
    if ![ratio, pt, em].into_iter().all(f64::is_finite) {
        return Err("non-finite relative length");
    }
    if matches!(l, Length(_) | Relative { .. }) || matches!(r, Length(_) | Relative { .. }) {
        Ok(Relative { ratio, pt, em })
    } else {
        Ok(Percent(ratio))
    }
}

pub(super) fn method(receiver: &Value, name: &str, args: &[Arg]) -> Output {
    if matches!(receiver, Value::Type("direction")) && matches!(name, "from" | "to") {
        let [Arg { name: None, value }] = args else {
            return Err("expected one side");
        };
        let dir = [Ltr, Rtl, Ttb, Btt]
            .into_iter()
            .find(|d| d.start() == *value)
            .ok_or("expected left, right, top or bottom")?;
        return Ok(Value::Direction(if name == "from" {
            dir
        } else {
            dir.inv()
        }));
    }

    // Type methods take the receiver as their first positional argument.
    let (value, args) = match receiver {
        Value::Type(ty) => match args {
            [Arg { name: None, value }, rest @ ..] if kind(value) == *ty => (value, rest),
            _ => return Err("missing or invalid receiver"),
        },
        _ => (receiver, args),
    };
    Ok(match (value, name, args) {
        (Value::Direction(d), "inv", []) => Value::Direction(d.inv()),
        (Value::Direction(d), "start", []) => d.start(),
        (Value::Direction(d), "end", []) => d.inv().start(),
        (Value::Direction(d), "sign", []) => Int(if matches!(d, Ltr | Ttb) { 1 } else { -1 }),
        (Value::Direction(Ltr | Rtl), "axis", []) | (Alignment(Some(_), None), "axis", []) => {
            Value::Str("horizontal".into())
        }
        (Value::Direction(Ttb | Btt), "axis", []) | (Alignment(None, Some(_)), "axis", []) => {
            Value::Str("vertical".into())
        }
        (Alignment(Some(_), Some(_)), "axis", []) => Value::None,
        (Alignment(x, y), "inv", []) => Alignment(x.map(XAlign::inv), y.map(VAlign::inv)),
        (
            Value::Version(v),
            "at",
            [Arg {
                name: None,
                value: Int(i),
            }],
        ) => {
            let index = if *i < 0 { v.0.len() as i64 + i } else { *i };
            let index = usize::try_from(index).map_err(|_| "component index out of bounds")?;
            Int(i64::from(v.0.get(index).copied().unwrap_or(0)))
        }
        _ => return Err("unsupported method or arguments"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(src: &str, expected: &str) {
        let (nodes, mut diags) = crate::syntax::parse(src);
        let doc = eval_plain(nodes, &mut diags, Path::new("."));
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let [Block::Paragraph { content, .. }] = doc.blocks.as_slice() else {
            panic!("expected one paragraph: {src}");
        };
        let [Inline::Text { text, .. }] = content.as_slice() else {
            panic!("expected a single value: {src}: {content:?}");
        };
        assert_eq!(text, expected, "{src}");
    }

    #[test]
    fn mixed_lengths_keep_their_units_until_placement() {
        check("#(20pt).em", "0");
        check("#(3em - 2pt).abs", "-2pt");
        check("#(100% - 2em - 5pt).length.em", "−2");
        check("#((4pt - 25%) * 2).ratio", "-50%");
        check("#(type(1pt + 0%) == relative)", "true");
    }

    #[test]
    fn directions_and_alignments_remain_typed_through_fields_and_calls() {
        check(
            "#(type(direction.rtl) == direction and rtl != \"rtl\")",
            "true",
        );
        check(
            "#(left, right, top, bottom).map(direction.from)",
            "(ltr, rtl, ttb, btt)",
        );
        check("#direction.to(alignment.top)", "btt");
        check("#direction.rtl.sign()", "−1");
        check("#ttb.inv().axis()", "vertical");
        check("#(ltr.start() + btt.end()).inv()", "right + bottom");
        check("#(top + right).x.inv()", "left");
        check("#(alignment.left.x.y == none)", "true");
        check("#((center + horizon).axis() == none)", "true");
        check("#(alignment.start != left and start.inv() == end)", "true");
        check(
            "#let opts = (pos: start + bottom)\n#opts.pos.x.axis()",
            "horizontal",
        );
    }

    #[test]
    fn version_components_preserve_explicit_zeros_but_compare_with_zero_padding() {
        check("#sys.version", "0.15.1");
        check(
            "#(type(sys.version) == version and sys.version.minor == 15)",
            "true",
        );
        check("#let v = version((1, 2), 0, (4,))\n#v", "1.2.0.4");
        check("#version(1, 2, 3).patch", "3");
        check("#version(1, 2, 0).at(-1)", "0");
        check("#version.at(sys.version, -2)", "15");
        check("#version().at(100)", "0");
        check("#repr(version())", "version()");
        check("#repr(version(1, 0))", "version(1, 0)");
        check("#array(version(4294967295, 0))", "(4294967295, 0)");
        check(
            "#(version() == version(0) and version(1) == version(1, 0, 0))",
            "true",
        );
        check(
            "#(sys.version >= version(0, 14) and version(2) < version(2, 0, 1))",
            "true",
        );
        check("#calc.max(version(1, 9), version(1, 10))", "1.10");
        check(
            "#let sys = (version: version(42))\n#sys.version.major",
            "42",
        );
    }

    #[test]
    fn unknown_fields_after_calls_are_diagnosed_on_the_result() {
        let src = "#let items = (true, false)\n#items.filter(x => x).field";
        let (nodes, mut diags) = crate::syntax::parse(src);
        assert!(diags.is_empty(), "{diags:?}");
        let doc = eval_plain(nodes, &mut diags, Path::new("."));
        assert!(doc.blocks.is_empty());
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, Severity::NotImplemented);
        assert!(diags[0].message.contains("field"));
    }

    #[test]
    fn invalid_components_and_non_side_conversions_are_diagnosed() {
        for src in [
            "#version(-1)",
            "#version(4294967296)",
            "#version(1.0)",
            "#version((1, (2,)))",
            "#version(major: 1)",
            "#version(1).minor",
            "#version(1).at(-2)",
            "#version().at(0, default: 1)",
            "#direction.from(center)",
            "#direction.to(start)",
            "#direction.from(left + top)",
            "#direction.to(\"right\")",
            "#ltr.axis(1)",
            "#alignment.inv(ltr)",
            "#str(left)",
            "#align(left)",
            "#align(left, ltr)",
            "#place(rtl)[invalid]",
            "#let sys = (other: 5)\n#sys.version",
        ] {
            let (nodes, mut diags) = crate::syntax::parse(src);
            assert!(diags.is_empty(), "{src}: {diags:?}");
            eval_plain(nodes, &mut diags, Path::new("."));
            assert!(!diags.is_empty(), "{src}");
        }
    }
}
