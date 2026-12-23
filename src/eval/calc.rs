//! Native `int` and `calc` functions on evaluated arguments. Keep integer arithmetic exact.
use super::*;
use std::f64::consts::{FRAC_2_SQRT_PI, LN_2, LOG2_E};
use Length::{Em, Pt};
use Value::{Float, Int};

const OVERFLOW: &str = "the result is too large";
type Output = Result<Value, &'static str>;

fn integer(v: &Value) -> Result<i64, &'static str> {
    match v {
        Int(n) => Ok(*n),
        _ => Err("expected an integer"),
    }
}

fn number(v: &Value) -> Result<f64, &'static str> {
    scalar(v)
        .filter(|x| x.is_finite())
        .ok_or("expected a finite number")
}

fn int(x: i128) -> Output {
    i64::try_from(x).map(Int).map_err(|_| OVERFLOW)
}

// Typst rejects both endpoints ±2^63 before casting, but lets NaN cast to 0.
fn float_to_int(x: f64) -> Output {
    if x.abs() >= i64::MAX as f64 {
        Err(OVERFLOW)
    } else {
        Ok(Int(x as i64))
    }
}

pub(super) fn construct_int(args: &[Arg]) -> Output {
    let value = template::pos(args, 0).ok_or("expected a value")?;
    let base = template::named(args, "base");
    if args.len() != 1 + usize::from(base.is_some()) {
        return Err("unexpected argument");
    }
    match value {
        Value::Str(s) => {
            let radix = match base {
                None => 10,
                Some(Int(n @ 2..=36)) => *n as u32,
                _ => return Err("base must be an integer between 2 and 36"),
            };
            // Parse an unsigned magnitude so either minus sign can introduce i64::MIN.
            let negative = s.strip_prefix(['-', '−']);
            let magnitude = u64::from_str_radix(negative.unwrap_or(s), radix).map_err(|err| {
                use std::num::IntErrorKind;
                match err.kind() {
                    IntErrorKind::Empty => "string must not be empty",
                    IntErrorKind::PosOverflow => OVERFLOW,
                    _ => "string contains invalid digits",
                }
            })?;
            let n = i128::from(magnitude);
            int(if negative.is_some() { -n } else { n })
        }
        _ if base.is_some() => Err("base is only supported for strings"),
        Int(n) => Ok(Int(*n)),
        Value::Bool(b) => Ok(Int(i64::from(*b))),
        Float(f) => float_to_int(*f),
        _ => Err("expected an integer, boolean, float or string"),
    }
}

/// `int.bit-and(x, y)` and `x.bit-and(y)` differ only in where x comes from.
pub(super) fn int_method(mut receiver: Option<i64>, name: &str, args: &[Arg]) -> Output {
    let mut rhs = None;
    let mut logical = None;
    for arg in args {
        match (arg.name.as_deref(), &arg.value) {
            (None, Int(n)) if receiver.is_none() => receiver = Some(*n),
            (None, Int(n)) if rhs.is_none() => rhs = Some(*n),
            (Some("logical"), Value::Bool(b)) if name == "bit-rshift" && logical.is_none() => {
                logical = Some(*b);
            }
            _ => return Err("invalid integer method argument"),
        }
    }
    let x = receiver.ok_or("expected an integer")?;
    Ok(Int(match (name, rhs) {
        ("signum", None) => x.signum(),
        ("bit-not", None) => !x,
        ("bit-and", Some(y)) => x & y,
        ("bit-or", Some(y)) => x | y,
        ("bit-xor", Some(y)) => x ^ y,
        ("bit-lshift" | "bit-rshift", Some(n)) => {
            let shift = u32::try_from(n).map_err(|_| "expected a non-negative 32-bit shift")?;
            if name == "bit-lshift" {
                x.checked_shl(shift).ok_or(OVERFLOW)?
            } else if logical == Some(true) {
                (x as u64).checked_shr(shift).unwrap_or(0) as i64
            } else {
                x >> shift.min(i64::BITS - 1)
            }
        }
        _ => return Err("unsupported integer method or arguments"),
    }))
}

fn float(x: f64) -> Output {
    if x.is_nan() {
        Err("the result is not a real number")
    } else if x.is_infinite() {
        Err(OVERFLOW)
    } else {
        Ok(Float(x))
    }
}

pub(super) fn call(name: &str, args: &[Arg]) -> Result<Value, &'static str> {
    let mut option = None;
    for arg in args {
        if let Some(key) = arg.name.as_deref() {
            if option.is_some()
                || !matches!(
                    (name, key),
                    ("round", "digits") | ("log", "base") | ("norm", "p")
                )
            {
                return Err("unexpected named argument");
            }
            option = Some(&arg.value);
        }
    }
    let mut values = args.iter().filter(|a| a.name.is_none()).map(|a| &a.value);
    if name == "norm" {
        let p = scalar(option.unwrap_or(&Int(2))).ok_or("expected a number")?;
        if p <= 0.0 || p.is_nan() {
            return Err("p must be greater than zero");
        }
        // Scale first, so squaring a large (or tiny) coordinate doesn't lose the norm.
        let mut scale = 0.0_f64;
        for v in values.clone() {
            scale = scale.max(number(v)?.abs());
        }
        if scale == 0.0 || p.is_infinite() {
            return Ok(Float(scale));
        }
        let mut sum = 0.0;
        for v in values {
            sum += (number(v)?.abs() / scale).powf(p);
        }
        return float(scale * sum.powf(1.0 / p));
    }

    let mut a = values.next().ok_or("expected at least one value")?;
    if matches!(name, "min" | "max") {
        for b in values {
            let order = match (a, b) {
                (Int(x), Int(y)) => x.partial_cmp(y),
                (Value::Str(x), Value::Str(y)) => x.partial_cmp(y),
                (Value::Bool(x), Value::Bool(y)) => x.partial_cmp(y),
                (Value::Version(x), Value::Version(y)) => x.partial_cmp(y),
                (Value::Fraction(x), Value::Fraction(y))
                | (Value::Percent(x), Value::Percent(y))
                | (Value::Length(Pt(x)), Value::Length(Pt(y)))
                | (Value::Length(Em(x)), Value::Length(Em(y))) => x.partial_cmp(y),
                (Value::Length(Pt(x)), Value::Length(Em(y)))
                | (Value::Length(Em(x)), Value::Length(Pt(y)))
                    if *x == 0.0 || *y == 0.0 =>
                {
                    x.partial_cmp(y)
                }
                _ => scalar(a).and_then(|x| x.partial_cmp(&scalar(b)?)),
            }
            .ok_or("cannot compare these values")?;
            if (name == "max" && order.is_lt()) || (name == "min" && order.is_gt()) {
                a = b;
            }
        }
        return Ok(a.clone());
    }

    match (values.next(), values.next()) {
        (None, None) => unary(name, a, option),
        (Some(b), None) => binary(name, a, b),
        (Some(b), Some(c)) if name == "clamp" && values.next().is_none() => {
            if let (Int(x), Int(lo), Int(hi)) = (a, b, c) {
                if lo <= hi {
                    return Ok(Int(*x.clamp(lo, hi)));
                }
            } else {
                let (x, lo, hi) = (number(a)?, number(b)?, number(c)?);
                if lo <= hi {
                    return Ok(Float(x.clamp(lo, hi)));
                }
            }
            Err("max must be greater than or equal to min")
        }
        _ => Err("unexpected argument"),
    }
}

fn unary(name: &str, a: &Value, option: Option<&Value>) -> Output {
    match (name, a) {
        ("abs", Int(n)) => return n.checked_abs().map(Int).ok_or(OVERFLOW),
        ("abs", Value::Length(Pt(n))) => return Ok(Value::Length(Pt(n.abs()))),
        ("abs", Value::Length(Em(n))) => return Ok(Value::Length(Em(n.abs()))),
        ("abs", Value::Percent(n)) => return Ok(Value::Percent(n.abs())),
        ("abs", Value::Fraction(n)) => return Ok(Value::Fraction(n.abs())),
        ("abs", Value::Angle(n)) => return Ok(Value::Angle(n.abs())),
        ("floor" | "ceil" | "trunc", Int(_)) => return Ok(a.clone()),
        ("fract", Int(_)) => return Ok(Int(0)),
        ("even", Int(n)) => return Ok(Value::Bool(n % 2 == 0)),
        ("odd", Int(n)) => return Ok(Value::Bool(n % 2 != 0)),
        ("fact", Int(n)) => return combinatoric(*n, *n, false),
        ("round", _) => return round(a, integer(option.unwrap_or(&Int(0)))?),
        _ => {}
    }
    let x = match (name, a) {
        ("sin" | "cos" | "tan", Value::Angle(rad)) => *rad,
        _ => number(a)?,
    };
    float(match name {
        "asin" if x.abs() <= 1. => return Ok(Value::Angle(x.asin())),
        "acos" if x.abs() <= 1. => return Ok(Value::Angle(x.acos())),
        "atan" => return Ok(Value::Angle(x.atan())),
        "abs" => x.abs(),
        "floor" => return float_to_int(x.floor()),
        "ceil" => return float_to_int(x.ceil()),
        "trunc" => return float_to_int(x.trunc()),
        "fract" => x.fract(),
        "sqrt" => x.sqrt(),
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" => x.tan(),
        "sinh" => x.sinh(),
        "cosh" => x.cosh(),
        "tanh" => x.tanh(),
        "asinh" => x.asinh(),
        "acosh" => x.acosh(),
        "atanh" => x.atanh(),
        "erf" => erf(x),
        "exp" => {
            // Reduce by ln(2) (including its low bits) before rounding back to
            // 1 + expm1, matching Typst's rounding near powers of two.
            let k = (x * LOG2_E).round();
            if k.abs() > 1022.0 {
                x.exp()
            } else {
                let r = (-k).mul_add(LN_2, x) - k * 2.3190468138462996e-17;
                k.exp2() * (1.0 + r.exp_m1())
            }
        }
        "ln" => x.ln(),
        "log" => match number(option.unwrap_or(&Int(10)))? {
            2.0 => x.log2(),
            10.0 => x.log10(),
            base if base.is_normal() && base > 0.0 && base != 1.0 => x.log(base),
            _ => return Err("invalid logarithm base"),
        },
        _ => return Err("unsupported calc function or arguments"),
    })
}

fn binary(name: &str, a: &Value, b: &Value) -> Output {
    if let (Int(x), Int(y)) = (a, b) {
        let (m, n) = (i128::from(*x), i128::from(*y));
        match name {
            "perm" | "binom" => return combinatoric(*x, *y, name == "binom"),
            "gcd" | "lcm" => {
                let (mut u, mut v) = (*x, *y);
                while v != 0 {
                    (u, v) = (v, u.checked_rem(v).ok_or(OVERFLOW)?);
                }
                let gcd = u.checked_abs().ok_or(OVERFLOW)?;
                if name == "gcd" || gcd == 0 {
                    return Ok(Int(gcd));
                }
                return int((m * n).abs() / i128::from(gcd));
            }
            "quo" | "rem" | "div-euclid" | "rem-euclid" if n == 0 => {
                return Err("divisor must not be zero")
            }
            // `quo` floors, unlike Euclidean division with a negative divisor.
            "quo" if n < 0 => return int((-m).div_euclid(-n)),
            "quo" | "div-euclid" => return int(m.div_euclid(n)),
            "rem" => return int(m % n),
            "rem-euclid" => return int(m.rem_euclid(n)),
            _ => {}
        }
    }
    let (x, y) = (number(a)?, number(b)?);
    float(match name {
        "atan2" if x != 0. || y != 0. => return Ok(Value::Angle(y.atan2(x))),
        "pow" if x == 0.0 && y == 0.0 => return Err("zero to the power of zero is undefined"),
        "pow" => {
            if let Int(n) = b {
                let n = i32::try_from(*n).map_err(|_| "exponent is too large")?;
                if let Int(m) = a {
                    if n >= 0 {
                        return m.checked_pow(n as u32).map(Int).ok_or(OVERFLOW);
                    }
                }
                x.powi(n)
            } else {
                x.powf(y)
            }
        }
        "root" => {
            let index = integer(b)?;
            if index == 0 || (x < 0.0 && index % 2 == 0) {
                return Err("invalid root");
            }
            x.abs().powf(1.0 / y).copysign(x)
        }
        "quo" | "rem" | "div-euclid" | "rem-euclid" if y == 0.0 => {
            return Err("divisor must not be zero")
        }
        "quo" => return float_to_int((x / y).floor()),
        "rem" => x % y,
        "div-euclid" => x.div_euclid(y),
        "rem-euclid" => x.rem_euclid(y),
        _ => return Err("unsupported calc function or arguments"),
    })
}

fn round(a: &Value, digits: i64) -> Output {
    if let Int(n) = a {
        // Even 10^19 and the offset for ties fit in i128. Beyond 19 places
        // every i64 rounds to zero.
        let unit = 10_i128.pow((-digits.clamp(-20, 0)) as u32);
        let n = i128::from(*n);
        return int((n + n.signum() * (unit / 2)) / unit * unit);
    }
    let x = number(a)?;
    let scale = 10_f64.powf(digits.unsigned_abs() as f64);
    float(if digits < 0 {
        if scale.is_infinite() {
            0.0_f64.copysign(x)
        } else {
            (x / scale).round() * scale
        }
    } else if (x * scale).is_finite() {
        (x * scale).round() / scale
    } else {
        x
    })
}

fn combinatoric(n: i64, k: i64, binom: bool) -> Output {
    if n < 0 || k < 0 {
        return Err("number must be at least zero");
    }
    if k > n {
        return Ok(Int(0));
    }
    let k = if binom { k.min(n - k) } else { k };
    let mut result = 1_u64;
    for i in 1..=k {
        result = result.checked_mul((n - i + 1) as u64).ok_or(OVERFLOW)?;
        if binom {
            result /= i as u64;
        }
    }
    int(result.into())
}

// Stable Rust has no f64::erf. Use the integrated Gaussian series near zero
// and Laplace's continued fraction for erfc in the tail to avoid cancellation.
fn erf(x: f64) -> f64 {
    let t = x.abs();
    let mut s = 0.0;
    if t < 1.5 {
        for n in (0..=30).rev() {
            s = 1.0 / (2 * n + 1) as f64 - t * t * s / (n + 1) as f64;
        }
        return s * FRAC_2_SQRT_PI * x;
    }
    for n in (1..=100).rev() {
        s = 0.5 * n as f64 / (t + s);
    }
    (1.0 - 0.5 * FRAC_2_SQRT_PI * (-t * t).exp() / (t + s)).copysign(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(value: Value) -> Arg {
        Arg { name: None, value }
    }

    fn named(key: &str, n: i64) -> Arg {
        Arg {
            name: Some(key.into()),
            value: Int(n),
        }
    }

    #[test]
    fn integer_expressions_render_like_typst_0151() {
        for (src, expected) in [
            ("#int(false)", "0"),
            ("#int(true)", "1"),
            ("#int(float.nan)", "0"),
            ("#int(9223372036854775800)", "9223372036854775800"),
            ("#int(-2.75e1)", "−27"),
            (r#"#(int(3.8) + int("26"))"#, "29"),
            (r#"#int("-9223372036854775808")"#, "−9223372036854775808"),
            (
                r#"#int("−8000000000000000", base: 16)"#,
                "−9223372036854775808",
            ),
            (r#"#int("beEF", base: 16)"#, "48879"),
            (r#"#int(base: 2, "+101")"#, "5"),
            (r#"#int("Zz", base: 36)"#, "1295"),
            ("#int.min", "−9223372036854775808"),
            ("#int.max", "9223372036854775807"),
            ("#int.min.signum()", "−1"),
            ("#int.signum(0)", "0"),
            ("#int(2.7).signum()", "1"),
            ("#(-2.bit-not())", "3"),
            ("#(-2).bit-not()", "1"),
            ("#let mask = 0xf0\n#mask.bit-and(0xAB)", "160"),
            ("#0xf.bit-or(32).bit-xor(3)", "44"),
            ("#1.bit-lshift(63)", "−9223372036854775808"),
            ("#int.max.bit-lshift(2)", "−4"),
            ("#(-8).bit-rshift(2)", "−2"),
            ("#(-8).bit-rshift(2, logical: true)", "4611686018427387902"),
            ("#int.bit-rshift(logical: true, -1, 0)", "−1"),
            ("#(-1).bit-rshift(63, logical: true)", "1"),
            ("#(-1).bit-rshift(64, logical: true)", "0"),
            ("#(-1).bit-rshift(4294967295)", "−1"),
            ("#1.bit-rshift(64)", "0"),
        ] {
            let (nodes, mut diags) = crate::syntax::parse(src);
            let doc = eval_plain(nodes, &mut diags, Path::new("."));
            assert!(diags.is_empty(), "{src}: {diags:?}");
            let [Block::Paragraph { content, .. }] = doc.blocks.as_slice() else {
                panic!("expected one paragraph: {src}");
            };
            let [Inline::Text { text, .. }] = content.as_slice() else {
                panic!("expected one result: {src}: {content:?}");
            };
            assert_eq!(text, expected, "{src}");
        }
    }

    #[test]
    fn integer_calls_reject_invalid_arguments_and_overflow() {
        for src in [
            "#int()",
            "#int(1, 2)",
            "#int(10pt)",
            "#int(true, base: 10)",
            "#int(9223372036854775808)",
            "#int(-9223372036854775808.0)",
            r#"#int("")"#,
            r#"#int(" 1")"#,
            r#"#int("0xff", base: 16)"#,
            r#"#int("9223372036854775808")"#,
            r#"#int("−9223372036854775809")"#,
            r#"#int("10", base: 1)"#,
            r#"#int("10", base: 37)"#,
            r#"#int("10", base: 2.0)"#,
            r#"#int("10", base: 2, base: 8)"#,
            "#1.signum(0)",
            "#int.bit-not(1.0)",
            "#1.bit-or()",
            "#1.bit-and(1.0)",
            "#1.bit-lshift(-1)",
            "#1.bit-lshift(64)",
            "#1.bit-lshift(2, logical: true)",
            "#1.bit-rshift(-1)",
            "#1.bit-rshift(4294967296)",
            "#1.bit-rshift(1, logical: 1)",
            "#1.bit-rshift(1, logical: false, logical: true)",
            "#1.to-bytes(size: -1)",
        ] {
            let (nodes, mut diags) = crate::syntax::parse(src);
            assert!(diags.is_empty(), "{src}: {diags:?}");
            eval_plain(nodes, &mut diags, Path::new("."));
            assert!(!diags.is_empty(), "{src}");
        }
        for f in [f64::INFINITY, f64::NEG_INFINITY] {
            assert!(construct_int(&[pos(Float(f))]).is_err());
        }
    }

    #[test]
    fn extrema_keep_the_first_winning_value_and_its_type() {
        let words = ["typst", "is", "cool"].map(|s| pos(Value::Str(s.into())));
        assert_eq!(call("min", &words), Ok(Value::Str("cool".into())));
        assert_eq!(call("max", &words), Ok(Value::Str("typst".into())));
        assert_eq!(call("max", &[pos(Int(1)), pos(Float(1.0))]), Ok(Int(1)));
        let top = [i64::MAX, i64::MAX - 1].map(|x| pos(Int(x)));
        assert_eq!(call("min", &top), Ok(Int(i64::MAX - 1)));
        let bounds = [pos(Int(5)), pos(Float(0.0)), pos(Int(4))];
        assert_eq!(call("clamp", &bounds), Ok(Float(4.0)));
        let length = Value::Length(Em(0.2));
        assert_eq!(
            call("abs", &[pos(Value::Length(Em(-0.2)))]),
            Ok(length.clone())
        );
        assert!(call("max", &[pos(length), pos(Value::Length(Pt(3.0)))]).is_err());
    }

    #[test]
    fn rounding_and_integer_conversions() {
        let x = [pos(Float(-3.25))];
        assert_eq!(call("floor", &x), Ok(Int(-4)));
        assert_eq!(call("ceil", &x), Ok(Int(-3)));
        assert_eq!(call("trunc", &x), Ok(Int(-3)));
        assert_eq!(call("fract", &x), Ok(Float(-0.25)));
        assert_eq!(call("round", &[pos(Float(-3.5))]), Ok(Float(-4.0)));
        let args = [pos(Float(2.675)), named("digits", 2)];
        assert_eq!(call("round", &args), Ok(Float(2.68)));
        let args = [pos(Int(-350)), named("digits", -2)];
        assert_eq!(call("round", &args), Ok(Int(-400)));
        let args = [pos(Int(i64::MAX)), named("digits", -1)];
        assert_eq!(call("round", &args), Err(OVERFLOW));
    }

    #[test]
    fn numeric_examples_from_typst_0151() {
        for (name, x, expected) in [
            ("sqrt", 2.5, 1.5811388300841898),
            ("exp", 1.0, 2.7182818284590455),
            ("log", 100.0, 2.0),
            ("sin", 1.5, 0.9974949866040544),
            ("sinh", 1.5, 2.1292794550948173),
            ("acosh", 2.5, 1.566799236972411),
            ("atanh", 0.5, 0.5493061443340548),
            ("erf", 0.2, 0.22270258921047847),
            ("erf", -2.0, -0.9953222650189527),
        ] {
            let Ok(Float(y)) = call(name, &[pos(Float(x))]) else {
                panic!("{name}")
            };
            assert!(
                (y - expected).abs() <= expected.abs() * f64::EPSILON,
                "{name}: {y}"
            );
        }
        let args = [named("p", 3), pos(Int(1)), pos(Int(2))];
        assert_eq!(call("norm", &args), Ok(Float(2.080083823051904)));
        assert_eq!(call("norm", &[pos(Float(-1e200))]), Ok(Float(1e200)));
        let args = [pos(Int(8)), named("base", 2)];
        assert_eq!(call("log", &args), Ok(Float(3.0)));
    }

    #[test]
    fn signed_division_powers_and_counting() {
        for (name, x, y, expected) in [
            ("quo", -7, -3, Int(2)),
            ("div-euclid", -7, -3, Int(3)),
            ("rem", -7, -3, Int(-1)),
            ("rem-euclid", -7, -3, Int(2)),
            ("rem", i64::MIN, -1, Int(0)),
            ("pow", -2, 63, Int(i64::MIN)),
            ("pow", 2, -3, Float(0.125)),
            ("root", -27, 3, Float(-3.0)),
            ("root", 4, -2, Float(0.5)),
            ("gcd", -18, -12, Int(6)),
            ("lcm", -4, 6, Int(12)),
            ("perm", 5, 3, Int(60)),
            ("binom", 10, 5, Int(252)),
            ("binom", 3, 5, Int(0)),
        ] {
            assert_eq!(
                call(name, &[pos(Int(x)), pos(Int(y))]),
                Ok(expected),
                "{name}"
            );
        }
        assert_eq!(call("fact", &[pos(Int(5))]), Ok(Int(120)));
        let args = [pos(Float(1.75)), pos(Float(0.5))];
        assert_eq!(call("div-euclid", &args), Ok(Float(3.0)));
        assert_eq!(call("quo", &args), Ok(Int(3)));
        assert_eq!(call("rem", &args), Ok(Float(0.25)));
    }

    #[test]
    fn rejects_unsupported_domains_overflow_and_bad_arguments() {
        assert_eq!(call("asin", &[pos(Int(0))]), Ok(Value::Angle(0.)));
        for (name, x) in [
            ("abs", Int(i64::MIN)),
            ("floor", Float(1e30)),
            ("trunc", Float(i64::MIN as f64)),
            ("sqrt", Int(-1)),
            ("log", Int(0)),
            ("atanh", Int(1)),
            ("asin", Int(2)),
            ("fact", Int(21)),
            ("exp", Int(1000)),
            ("odd", Float(1.0)),
        ] {
            assert!(call(name, &[pos(x)]).is_err(), "{name}");
        }
        for (name, x, y) in [
            ("quo", i64::MIN, -1),
            ("rem", 1, 0),
            ("pow", 0, 0),
            ("pow", 2, 63),
            ("root", -1, 2),
            ("root", 1, 0),
            ("gcd", i64::MIN, -1),
            ("lcm", i64::MAX, 2),
            ("binom", 67, 33),
        ] {
            assert!(call(name, &[pos(Int(x)), pos(Int(y))]).is_err(), "{name}");
        }
        assert!(call("min", &[]).is_err());
        assert!(call("clamp", &[pos(Int(1)), pos(Int(3)), pos(Int(2))]).is_err());
        assert!(call("norm", &[named("p", 0)]).is_err());
        assert!(call("log", &[pos(Int(10)), named("base", 1)]).is_err());
        assert!(call("round", &[pos(Int(1)), named("base", 2)]).is_err());
    }
}
