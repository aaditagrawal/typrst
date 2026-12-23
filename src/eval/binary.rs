//! Native conversions between numbers, byte buffers, strings and arrays.
use super::*;
use Value::{Array, Bool, Bytes, Float, Int, Percent, Str, Type};

type Output = Result<Value, &'static str>;

pub(super) fn construct(name: &str, args: &[Arg]) -> Output {
    let value = template::pos(args, 0).ok_or("expected a value")?;
    let base = template::named(args, "base");
    if args.len() != 1 + usize::from(base.is_some()) {
        return Err("unexpected argument");
    }
    if let Some(base) = base {
        return match (name, value, base) {
            ("str", Int(n), Int(radix @ 2..=36)) => Ok(Str(integer_string(*n, *radix as u64))),
            ("str", Int(_), _) => Err("base must be an integer between 2 and 36"),
            _ => Err("unexpected base argument"),
        };
    }
    match (name, value) {
        ("float", Bool(b)) => Ok(Float(f64::from(*b))),
        ("float", Int(n)) => Ok(Float(*n as f64)),
        ("float", Float(x) | Percent(x)) => Ok(Float(*x)),
        ("float", Str(s)) => s
            .replace('−', "-")
            .parse()
            .map(Float)
            .map_err(|_| "invalid float"),
        ("bytes", Str(s)) if s.len() <= collections::MAX_BYTES => Ok(Bytes(s.as_bytes().into())),
        ("bytes", Value::Symbol(s)) => Ok(Bytes(s.as_bytes().into())),
        ("bytes", Array(items)) if items.len() <= collections::MAX_BYTES => {
            let mut data = Vec::with_capacity(items.len());
            for item in items {
                let Int(n @ 0..=255) = item else {
                    return Err("expected integers between 0 and 255");
                };
                data.push(*n as u8);
            }
            Ok(Bytes(data.into()))
        }
        ("array", Bytes(data)) => collections::array(data.iter().map(|&b| Int(b.into()))),
        ("bytes", Bytes(_)) | ("array", Array(_)) | ("str", Str(_)) => Ok(value.clone()),
        ("str", Bytes(data)) => std::str::from_utf8(data)
            .map(|s| Str(s.to_owned()))
            .map_err(|_| "bytes are not valid UTF-8"),
        ("str", Value::Label(s)) => Ok(Str(s.clone())),
        ("str", Type(ty)) => Ok(Str(match *ty {
            "int" => "integer",
            "str" => "string",
            "bool" => "boolean",
            other => other,
        }
        .into())),
        ("str", Int(n)) if *n < 0 => Ok(Str(format!("−{}", n.unsigned_abs()))),
        ("str", Int(_) | Float(_) | Value::Symbol(_) | Value::Version(_)) => {
            Ok(Str(value_str(value)))
        }
        _ => Err("unsupported conversion"),
    }
}

pub(super) fn join<'a>(
    items: impl IntoIterator<Item = &'a Value>,
    separator: impl Fn(usize) -> Option<&'a Value>,
) -> Output {
    let mut data = Vec::new();
    let mut append = |value: &Value| match value {
        Bytes(bytes) if data.len() + bytes.len() <= collections::MAX_BYTES => {
            data.extend_from_slice(bytes);
            Ok(())
        }
        Bytes(_) => Err("byte buffer too large"),
        Value::None => Ok(()),
        _ => Err("expected bytes"),
    };
    for (i, value) in items.into_iter().enumerate() {
        if i != 0 {
            if let Some(sep) = separator(i) {
                append(sep)?;
            }
        }
        append(value)?;
    }
    Ok(Bytes(data.into()))
}

fn integer_string(n: i64, radix: u64) -> String {
    // Unsigned magnitude also handles i64::MIN. At most 64 digits in base 2.
    let mut magnitude = n.unsigned_abs();
    let mut digits = Vec::new();
    loop {
        digits.push(char::from_digit((magnitude % radix) as u32, radix as u32).unwrap());
        magnitude /= radix;
        if magnitude == 0 {
            break;
        }
    }
    if n < 0 {
        digits.push('−');
    }
    digits.into_iter().rev().collect()
}

pub(super) fn display_float(x: f64) -> String {
    match x {
        f64::INFINITY => "∞".into(),
        f64::NEG_INFINITY => "−∞".into(),
        x if x < 0.0 => format!("−{}", -x),
        _ => x.abs().to_string(), // Display both signed zeros as 0.
    }
}

/// Both `float.to-bytes(x)` and `x.to-bytes()` accept the same options.
pub(super) fn method(receiver: Value, method: &str, args: &[Arg]) -> Output {
    let float = matches!(receiver, Type("float") | Float(_));
    let mut value = match &receiver {
        Type(_) => None,
        _ if method == "from-bytes" => return Err("expected a type, not a number"),
        v => Some(v),
    };
    let (mut big, mut signed, mut size) = (None, None, None);
    for arg in args {
        match (arg.name.as_deref(), &arg.value) {
            (None, v) if value.is_none() => value = Some(v),
            (Some("endian"), Str(s))
                if big.is_none() && matches!(method, "to-bytes" | "from-bytes") =>
            {
                big = Some(match s.as_str() {
                    "little" => false,
                    "big" => true,
                    _ => return Err("expected little or big endianness"),
                });
            }
            (Some("size"), Int(n)) if method == "to-bytes" && size.is_none() => {
                size = Some(usize::try_from(*n).map_err(|_| "expected a non-negative size")?);
            }
            (Some("signed"), Bool(b)) if !float && method == "from-bytes" && signed.is_none() => {
                signed = Some(*b);
            }
            _ => return Err("unexpected argument"),
        }
    }
    let value = value.ok_or("expected a value")?;
    let big = big.unwrap_or(false);
    if method == "from-bytes" {
        let Bytes(data) = value else {
            return Err("expected bytes");
        };
        let n = data.len();
        if n > 8 {
            return Err("too many bytes for a 64-bit number");
        }
        // Normalize to little-endian before interpreting the sign bit.
        let mut buf = [0; 8];
        buf[..n].copy_from_slice(data);
        if big {
            buf[..n].reverse();
        }
        if float {
            return match n {
                4 => Ok(Float(
                    f32::from_le_bytes(buf[..4].try_into().unwrap()).into(),
                )),
                8 => Ok(Float(f64::from_le_bytes(buf))),
                _ => Err("bytes must have a length of 4 or 8"),
            };
        }
        if signed.unwrap_or(true) && n > 0 && buf[n - 1] >= 128 {
            buf[n..].fill(255);
        }
        return Ok(Int(i64::from_le_bytes(buf)));
    }

    let size = size.unwrap_or(8);
    let mut data = if float {
        let x = scalar(value).ok_or("expected a number")?;
        match method {
            "is-nan" => return Ok(Bool(x.is_nan())),
            "is-infinite" => return Ok(Bool(x.is_infinite())),
            "signum" => return Ok(Float(x.signum())),
            "to-bytes" if size == 8 => x.to_le_bytes().to_vec(),
            "to-bytes" if size == 4 => (x as f32).to_le_bytes().to_vec(),
            "to-bytes" => return Err("size must be either 4 or 8"),
            _ => return Err("unsupported float method"),
        }
    } else {
        let Int(n) = value else {
            return Err("expected an integer");
        };
        if size > collections::MAX_BYTES {
            return Err("byte buffer too large");
        }
        // Typst truncates high bytes or zero-pads (even for negative numbers).
        let mut data = n.to_le_bytes().to_vec();
        data.resize(size, 0);
        data
    };
    if big {
        data.reverse();
    }
    Ok(Bytes(data.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(src: &str, expected: &str) {
        let (nodes, mut diags) = crate::syntax::parse(src);
        let doc = eval_plain(nodes, &mut diags, Path::new("."));
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let [Block::Paragraph { content, .. }] = doc.blocks.as_slice() else {
            panic!("expected a paragraph: {src}");
        };
        let mut text = String::new();
        for item in content {
            let Inline::Text { text: part, .. } = item else {
                panic!("{src}: {item:?}")
            };
            text.push_str(part);
        }
        assert_eq!(text, expected, "{src}");
    }

    #[test]
    fn floats_keep_ieee_values_and_distinguish_display_from_repr() {
        check(
            r#"#(false, true, 3, 12.5%, "−1e−3").map(float)"#,
            "(0.0, 1.0, 3.0, 0.125, -0.001)",
        );
        check("#(-float.inf < -9999999)", "true");
        check("#(float.nan == float.nan)", "false");
        check("#float.is-nan(float.inf - float.inf)", "true");
        check("#float.is-infinite(7)", "false");
        check(r#"#float("-Infinity").is-infinite()"#, "true");
        check("#float.nan.signum()", "NaN");
        check("#(float.signum(0), (-0.0).signum())", "(1.0, -1.0)");
        check("#(-0.0)", "0");
        check("#str(-float.inf)", "−∞");
        check("#(-float.nan).to-bytes().at(-1)", "255");
        check("#(-1 * float.nan).to-bytes().at(-1)", "127");
        check(
            "#(float.nan, -float.inf, float.inf, -0.0)",
            "(float.nan, -float.inf, float.inf, -0.0)",
        );
    }

    #[test]
    fn byte_sequences_are_not_arrays_or_strings() {
        check(r#"#bytes("é😃")"#, "bytes(6)");
        check(r#"#(type(bytes(())) == bytes)"#, "true");
        check(r#"#array(bytes("Aé"))"#, "(65, 195, 169)");
        check(r#"#str(bytes((195,)) + bytes((169,)))"#, "é");
        check(r#"#str((bytes("a"), bytes("b")).join(bytes("*")))"#, "a*b");
        check(
            r#"#str((bytes("a"), bytes("b"), bytes("c")).join(bytes("*"), last: bytes("+")))"#,
            "a*b+c",
        );
        check(r#"#bytes("abc").at(-1)"#, "99");
        check(r#"#bytes.at(default: "!", bytes(()), 0)"#, "!");
        check(r#"#bytes("abc").slice(2, 1).len()"#, "0");
        check(r#"#str(bytes.slice(bytes("wxyz"), -3, -1))"#, "xy");
        check(r#"#str(bytes("wxyz").slice(-2, count: 2))"#, "yz");
        check(r#"#for b in bytes("ab") [#b]"#, "9798");
        check("#str(int.min, base: 16)", "−8000000000000000");
        check("#str(12345, base: 36)", "9ix");
        check("#str(-2.5)", "−2.5");
        check("#str.from-unicode(128515)", "😃");
        check(
            "#(\"a\\u{0300}\"\n.codepoints()\n.map(str.to-unicode))",
            "(97, 768)",
        );
    }

    #[test]
    fn byte_order_size_and_sign_extension() {
        check("#array(1.to-bytes())", "(1, 0, 0, 0, 0, 0, 0, 0)");
        check("#int.from-bytes(1.to-bytes(size: 0))", "0");
        check("#int.from-bytes(bytes((0, 128)))", "−32768");
        check("#int.from-bytes(signed: false, bytes((0, 128)))", "32768");
        check(
            r#"#array(int.to-bytes(0x123456, endian: "big", size: 2))"#,
            "(52, 86)",
        );
        check(r#"#(-1).to-bytes(size: 9, endian: "big").at(0)"#, "0");
        check(
            r#"#int.from-bytes((-1000).to-bytes(size: 5, endian: "big"), endian: "big")"#,
            "−1000",
        );
        check("#array((-0.0).to-bytes())", "(0, 0, 0, 0, 0, 0, 0, 128)");
        check(
            r#"#array(float.to-bytes(1, endian: "big", size: 4))"#,
            "(63, 128, 0, 0)",
        );
        check(
            r#"#float.from-bytes(bytes((64, 32, 0, 0)), endian: "big")"#,
            "2.5",
        );
        check("#float.from-bytes(float.inf.to-bytes())", "∞");
        check(
            "#float.from-bytes(bytes((1, 0, 128, 127))).is-nan()",
            "true",
        );
    }

    #[test]
    fn invalid_conversions_and_nonfinite_dimensions_are_diagnosed() {
        for src in [
            "#float()",
            "#float(1, 2)",
            "#float(10pt)",
            r#"#float("1.2.3")"#,
            "#float.is-nan(true)",
            "#1.0.signum(1)",
            "#float.to-bytes(1.5, size: 3)",
            "#float.from-bytes(bytes(()))",
            "#float.from-bytes(bytes((1, 2, 3, 4)), signed: true)",
            "#int.from-bytes(bytes(range(9)))",
            "#int.from-bytes((1,))",
            "#int.to-bytes(1.0)",
            "#int.to-bytes(1, size: int.max)",
            "#1.to-bytes(size: 1, size: 1)",
            r#"#1.to-bytes(endian: "native")"#,
            "#bytes((-1,))",
            "#bytes((256,))",
            "#bytes((1.0,))",
            "#bytes(()).at(0)",
            "#bytes(()).slice(-1)",
            "#str(bytes((255,)))",
            "#str(1, base: 37)",
            "#str(1.0, base: 10)",
            "#str.from-unicode(0xd800)",
            "#str.from-unicode(0x110000)",
            "#set page(margin: float.inf)",
            "#set text(size: float.nan)",
            "#(float.nan * 1pt)",
        ] {
            let (nodes, mut diags) = crate::syntax::parse(src);
            assert!(diags.is_empty(), "{src}: {diags:?}");
            eval_plain(nodes, &mut diags, Path::new("."));
            assert!(!diags.is_empty(), "{src}");
        }
    }
}
