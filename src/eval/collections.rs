//! Collection operations on already evaluated values.
use super::*;
use Value::{Array, Bool, Bytes, Dict, Int, Str};

pub(super) const LIMIT: usize = 100_000;
pub(super) const MAX_BYTES: usize = 16 * 1024 * 1024;
const TOO_LARGE: &str = "collection result too large";
const UNSUPPORTED: &str = "unsupported collection method or arguments";

pub(super) fn array(items: impl Iterator<Item = Value>) -> Result<Value, &'static str> {
    let items: Vec<_> = items.take(LIMIT + 1).collect();
    if items.len() > LIMIT {
        return Err(TOO_LARGE);
    }
    Ok(Array(items))
}

pub(super) fn range(args: &[Arg]) -> Result<Value, &'static str> {
    use std::cmp::Ordering::*;

    let mut bounds = Vec::new();
    let (mut step, mut inclusive) = (None, None);
    for arg in args {
        match (arg.name.as_deref(), &arg.value) {
            (None, Int(n)) if bounds.len() < 2 => bounds.push(*n),
            (Some("step"), Int(n)) if step.is_none() && *n != 0 => step = Some(*n),
            (Some("inclusive"), Bool(b)) if inclusive.is_none() => inclusive = Some(*b),
            _ => return Err("invalid range arguments"),
        }
    }
    let (start, end) = match *bounds.as_slice() {
        [end] => (0, end),
        [start, end] => (start, end),
        _ => return Err("expected one or two range bounds"),
    };
    let step = step.unwrap_or(1);
    let values = std::iter::successors(Some(start), |n| n.checked_add(step));
    array(
        values
            .take_while(|n| match n.cmp(&end) {
                Less => step > 0,
                Greater => step < 0,
                Equal => inclusive.unwrap_or(false),
            })
            .map(Int),
    )
}

// Arrays, strings and bytes use signed offsets, including the end for slicing.
fn index(len: usize, n: i64) -> Option<usize> {
    let offset = if n < 0 { len as i64 + n } else { n };
    usize::try_from(offset).ok().filter(|&i| i <= len)
}

fn slice(
    len: usize,
    args: &[&Value],
    count: Option<&Value>,
) -> Result<(usize, usize), &'static str> {
    let [Int(start), rest @ ..] = args else {
        return Err(UNSUPPORTED);
    };
    let start = index(len, *start).ok_or("slice start out of bounds")?;
    let end = match (rest, count) {
        ([], None) | ([Value::None], None) => return Ok((start, len)),
        ([Int(n)], None) => *n,
        ([] | [Value::None], Some(Int(n))) => (start as i64)
            .checked_add(*n)
            .ok_or("slice count overflow")?,
        _ => return Err(UNSUPPORTED),
    };
    Ok((start, index(len, end).ok_or("slice end out of bounds")?))
}

// Overlapping windows and repeated separators can amplify even a tiny array
// of large nested values. Charge owned data, but not shared Rc captures.
fn copy_size(value: &Value, depth: usize) -> usize {
    if depth == 0 {
        return MAX_BYTES + 1;
    }
    std::mem::size_of::<Value>()
        + match value {
            Str(s) | Value::Label(s) => s.len(),
            Array(v) => v.iter().map(|v| copy_size(v, depth - 1)).sum(),
            Dict(d) => d
                .iter()
                .map(|(k, v)| k.len() + copy_size(v, depth - 1))
                .sum(),
            Value::Arguments(args) => args
                .iter()
                .map(|a| {
                    std::mem::size_of::<Option<String>>()
                        + a.name.as_ref().map_or(0, String::len)
                        + copy_size(&a.value, depth - 1)
                })
                .sum(),
            Value::Expr(_) | Value::Content(_) => MAX_BYTES + 1,
            _ => 0,
        }
}

/// Count the data copied by repeated callbacks, not just the outer array.
pub(super) fn charge(used: &mut usize, value: &Value) -> bool {
    *used += copy_size(value, 64);
    *used <= MAX_BYTES
}

fn boolean(option: Option<&Value>, default: bool) -> Result<bool, &'static str> {
    match option {
        None => Ok(default),
        Some(Bool(b)) => Ok(*b),
        _ => Err("expected boolean"),
    }
}

pub(super) fn assign(
    receiver: Option<&mut Value>,
    key: Value,
    value: Value,
    insert: bool,
) -> Result<Value, &'static str> {
    match (receiver, key) {
        (Some(Array(v)), Int(n)) => {
            let i = index(v.len(), n)
                .filter(|&i| i < v.len())
                .ok_or("array index out of bounds")?;
            v[i] = value;
        }
        (Some(Dict(d)), Str(k)) => {
            if let Some((_, item)) = d.iter_mut().find(|(name, _)| name == &k) {
                *item = value;
            } else if insert {
                d.push((k, value));
            } else {
                return Err("key not found in dictionary");
            }
        }
        _ => return Err("expected local collection and a valid index or key"),
    }
    Ok(Value::None)
}

pub(super) fn dictionary(pairs: impl IntoIterator<Item = (String, Value)>) -> Value {
    let mut indices = std::collections::HashMap::new();
    let mut out = Vec::new();
    for (k, value) in pairs {
        let i = *indices.entry(k.clone()).or_insert(out.len());
        if i == out.len() {
            out.push((k, value));
        } else {
            out[i] = (k, value);
        }
    }
    Dict(out)
}

fn zip(v: Vec<Value>, args: &[Arg]) -> Result<Value, &'static str> {
    let mut columns = Vec::new();
    let mut exact = None;
    let mut len = v.len();
    for arg in args {
        match (arg.name.as_deref(), &arg.value) {
            (None, Array(col)) => {
                len = len.min(col.len());
                columns.push(col);
            }
            (Some("exact"), Bool(b)) if exact.is_none() => exact = Some(*b),
            _ => return Err(UNSUPPORTED),
        }
    }
    if exact == Some(true) && columns.iter().any(|col| col.len() != v.len()) {
        return Err("zip requires arrays of equal length with exact: true");
    }
    if len > LIMIT || len > MAX_BYTES / std::mem::size_of::<Value>() / (columns.len() + 1) {
        return Err(TOO_LARGE);
    }
    array(v.into_iter().take(len).enumerate().map(|(i, x)| {
        let mut row = Vec::with_capacity(1 + columns.len());
        row.push(x);
        row.extend(columns.iter().map(|c| c[i].clone()));
        Array(row)
    }))
}

pub(super) fn dedup(v: Vec<Value>, keys: Option<&[Value]>) -> Result<Value, &'static str> {
    let (mut ints, mut strings) = (HashSet::new(), HashSet::new());
    let mut out = Vec::new();
    for (i, x) in v.into_iter().enumerate() {
        let fresh = match keys.map_or(&x, |keys| &keys[i]) {
            Int(n) => ints.insert(*n),
            Str(s) => strings.insert(s.clone()),
            _ => return Err(UNSUPPORTED),
        };
        if fresh {
            out.push(x);
        }
    }
    Ok(Array(out))
}

// Merge indices, not whole nested values. Unlike slice::sort_by this can
// stop on callback errors and cannot panic on inconsistent user orderings.
pub(super) fn sorted(
    mut v: Vec<Value>,
    keys: Option<&[Value]>,
    mut le: impl FnMut(&Value, &Value) -> Option<bool>,
) -> Option<Value> {
    let keys = keys.unwrap_or(&v);
    let mut order: Vec<_> = (0..v.len()).collect();
    let mut scratch = vec![0; v.len()];
    let mut width = 1;
    while width < v.len() {
        for (source, target) in order.chunks(2 * width).zip(scratch.chunks_mut(2 * width)) {
            let (mut a, mut b) = source.split_at(width.min(source.len()));
            for slot in target {
                let next = if b.is_empty() || !a.is_empty() && le(&keys[a[0]], &keys[b[0]])? {
                    &mut a
                } else {
                    &mut b
                };
                *slot = next[0];
                *next = &next[1..];
            }
        }
        std::mem::swap(&mut order, &mut scratch);
        width *= 2;
    }
    Some(Array(
        order
            .into_iter()
            .map(|i| std::mem::replace(&mut v[i], Value::None))
            .collect(),
    ))
}

pub(super) fn method(receiver: Value, method: &str, args: &[Arg]) -> Result<Value, &'static str> {
    if method == "zip" {
        let Array(v) = receiver else {
            return Err(UNSUPPORTED);
        };
        return zip(v, args);
    }
    let option = match method {
        "first" | "last" | "at" => Some("default"),
        "slice" | "replace" => Some("count"),
        "enumerate" => Some("start"),
        "chunks" => Some("exact"),
        "trim" => Some("repeat"),
        _ => None,
    };
    let mut pos = [&Value::None; 3];
    let mut len = 0;
    let mut opt = None;
    for arg in args {
        match arg.name.as_deref() {
            None if len < pos.len() => {
                pos[len] = &arg.value;
                len += 1;
            }
            Some(key) if option == Some(key) && opt.is_none() => opt = Some(&arg.value),
            _ => return Err(UNSUPPORTED),
        }
    }
    let (receiver, args) = match (receiver, &pos[..len]) {
        (Value::Type("bytes"), [Bytes(data), rest @ ..]) => (Bytes(data.clone()), rest),
        pair => pair,
    };
    match (receiver, method, args) {
        (Bytes(data), "len", []) => Ok(Int(data.len() as i64)),
        (Bytes(data), "at", [Int(n)]) => index(data.len(), *n)
            .and_then(|i| data.get(i))
            .map(|&b| Int(b.into()))
            .or_else(|| opt.cloned())
            .ok_or("byte index out of bounds"),
        (Bytes(data), "slice", _) => {
            // Typst 0.15.1 uses an explicit end in preference to count.
            let count = match (args, opt) {
                ([_, Int(_)], Some(Int(_))) => None,
                _ => opt,
            };
            let (start, end) = slice(data.len(), args, count)?;
            Ok(Bytes(data[start..end.max(start)].into()))
        }
        (Value::Type("str"), "to-unicode", [Str(s)]) => string(s, method, &[], None),
        (Value::Type("str"), "to-unicode", [Value::Symbol(s)]) => string(s, method, &[], None),
        (Value::Type("str"), "from-unicode", [Int(n)]) => u32::try_from(*n)
            .ok()
            .and_then(char::from_u32)
            .map(|c| Str(c.to_string()))
            .ok_or("invalid Unicode code point"),
        (Array(v), "len", []) => Ok(Int(v.len() as i64)),
        (Array(v), "first" | "last", []) => {
            let mut it = v.into_iter();
            let item = if method == "first" {
                it.next()
            } else {
                it.next_back()
            };
            item.or_else(|| opt.cloned()).ok_or("array is empty")
        }
        (Array(mut v), "at", [Int(n)]) => match index(v.len(), *n) {
            Some(i) if i < v.len() => Ok(v.swap_remove(i)),
            _ => opt.cloned().ok_or("array index out of bounds"),
        },
        (Array(mut v), "slice", _) => {
            let (start, end) = slice(v.len(), args, opt)?;
            Ok(Array(v.drain(start..end.max(start)).collect()))
        }
        (Array(mut v), "rev", []) => {
            v.reverse();
            Ok(Array(v))
        }
        (Array(v), "enumerate", []) => {
            let start = match opt {
                Some(Int(n)) => *n,
                None => 0,
                _ => return Err(UNSUPPORTED),
            };
            start
                .checked_add(v.len().saturating_sub(1) as i64)
                .ok_or("array index overflow")?;
            array(
                v.into_iter()
                    .enumerate()
                    .map(|(i, x)| Array(vec![Int(start + i as i64), x])),
            )
        }
        (Array(mut v), "flatten", []) => {
            let mut out = Vec::new();
            while let Some(x) = v.pop() {
                match x {
                    Array(items) => v.extend(items),
                    _ => out.push(x),
                }
                if v.len() + out.len() > LIMIT {
                    return Err(TOO_LARGE);
                }
            }
            out.reverse();
            Ok(Array(out))
        }
        (Array(v), "split" | "contains", [sep]) => {
            if !matches!(
                sep,
                Str(_) | Bytes(_) | Int(_) | Value::Float(_) | Bool(_) | Value::None
            ) {
                return Err(UNSUPPORTED);
            }
            let equal = |x: &Value| match (x, *sep) {
                (Int(n), Value::Float(f)) | (Value::Float(f), Int(n)) => *n as f64 == *f,
                _ => x == *sep,
            };
            if method == "contains" {
                return Ok(Bool(v.iter().any(equal)));
            }
            array(v.split(equal).map(|s| Array(s.to_vec())))
        }
        (Array(v), "intersperse", [sep]) => {
            let copies = v.len().saturating_sub(1);
            if v.len() + copies > LIMIT || (copies > 0 && copy_size(sep, 64) > MAX_BYTES / copies) {
                return Err(TOO_LARGE);
            }
            let mut out = Vec::with_capacity(v.len() + copies);
            for x in v {
                if !out.is_empty() {
                    out.push((*sep).clone());
                }
                out.push(x);
            }
            Ok(Array(out))
        }
        (Array(v), "windows" | "chunks", [Int(n)]) if *n > 0 => {
            let n = usize::try_from(*n).map_err(|_| TOO_LARGE)?;
            if method == "chunks" {
                let exact = boolean(opt, false)?;
                return array(
                    v.chunks(n)
                        .filter(|s| !exact || s.len() == n)
                        .map(|s| Array(s.to_vec())),
                );
            }
            let count = v.windows(n).len();
            if count > LIMIT / n
                || (count > 0
                    && v.iter().map(|x| copy_size(x, 64)).sum::<usize>() > MAX_BYTES / count.min(n))
            {
                return Err(TOO_LARGE);
            }
            array(v.windows(n).map(|s| Array(s.to_vec())))
        }
        (Array(v), "dedup", []) => dedup(v, None),
        (Array(v), "to-dict", []) => {
            let mut out = Vec::new();
            for x in v {
                let Array(pair) = x else {
                    return Err(UNSUPPORTED);
                };
                let [Str(k), value]: [Value; 2] = pair.try_into().map_err(|_| UNSUPPORTED)? else {
                    return Err(UNSUPPORTED);
                };
                out.push((k, value));
            }
            Ok(dictionary(out))
        }
        (Value::Arguments(a), "len", []) => Ok(Int(a.len() as i64)),
        (Value::Arguments(a), "pos", []) => {
            array(a.into_iter().filter(|a| a.name.is_none()).map(|a| a.value))
        }
        (Value::Arguments(a), "named", []) => Ok(dictionary(
            a.into_iter().filter_map(|a| Some((a.name?, a.value))),
        )),
        (Value::Arguments(a), "at", [Str(k)]) => template::named(&a, k)
            .or(opt)
            .cloned()
            .ok_or("argument not found"),
        (Value::Arguments(a), "at", [Int(n)]) => {
            let len = a.iter().filter(|a| a.name.is_none()).count();
            index(len, *n)
                .and_then(|i| template::pos(&a, i))
                .or(opt)
                .cloned()
                .ok_or("argument index out of bounds")
        }
        (Dict(d), "len", []) => Ok(Int(d.len() as i64)),
        (Dict(d), "at", [Str(key)]) => d
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .or_else(|| opt.cloned())
            .ok_or("key not found in dictionary"),
        (Dict(d), "keys" | "values" | "pairs", []) => {
            array(d.into_iter().map(|(k, v)| match method {
                "keys" => Str(k),
                "values" => v,
                _ => Array(vec![Str(k), v]),
            }))
        }
        (Str(s), _, _) => string(&s, method, args, opt),
        _ => Err(UNSUPPORTED),
    }
}

// Without a Unicode grapheme segmenter, restrict cluster operations to
// single scalars and ranges with trivial boundaries (except CRLF).
fn simple_clusters(s: &str) -> bool {
    let simple =
        |c| matches!(c, '\0'..='\u{ff}' | '\u{4e00}'..='\u{9fff}' | '\u{1f600}'..='\u{1f64f}');
    s.chars().nth(1).is_none() || (!s.contains("\r\n") && s.chars().all(simple))
}

fn string(
    s: &str,
    method: &str,
    args: &[&Value],
    opt: Option<&Value>,
) -> Result<Value, &'static str> {
    let text = |s: &str| Str(s.to_owned());
    let character = |c: char| Str(c.to_string());
    match (method, args) {
        ("len", []) => Ok(Int(s.len() as i64)),
        ("slice", _) => {
            let (start, end) = slice(s.len(), args, opt)?;
            if !s.is_char_boundary(start) || !s.is_char_boundary(end) {
                return Err("not a character boundary");
            }
            Ok(text(&s[start..end.max(start)]))
        }
        ("at", [Int(n)]) => {
            let Some(i) = index(s.len(), *n).filter(|&i| i < s.len()) else {
                return opt.cloned().ok_or("string index out of bounds");
            };
            let tail = s.get(i..).ok_or("not a character boundary")?;
            if !simple_clusters(tail) {
                return Err(UNSUPPORTED);
            }
            Ok(character(tail.chars().next().unwrap()))
        }
        ("first" | "last", []) if simple_clusters(s) && matches!(opt, None | Some(Str(_))) => {
            let c = if method == "first" {
                s.chars().next()
            } else {
                s.chars().next_back()
            };
            c.map(character)
                .or_else(|| opt.cloned())
                .ok_or("string is empty")
        }
        ("rev", []) if simple_clusters(s) => Ok(Str(s.chars().rev().collect())),
        ("clusters", []) if simple_clusters(s) => array(s.chars().map(character)),
        ("codepoints", []) => array(s.chars().map(character)),
        ("to-unicode", []) => match (s.chars().next(), s.chars().nth(1)) {
            (Some(c), None) => Ok(Int(c as i64)),
            _ => Err("expected exactly one character"),
        },
        ("split", [] | [Value::None]) => array(s.split_whitespace().map(text)),
        ("split", [Str(p)]) => array(s.split(p).map(text)),
        ("trim", [] | [Value::None]) => {
            boolean(opt, true)?;
            Ok(text(s.trim()))
        }
        ("trim", [Str(p)]) => {
            if boolean(opt, true)? {
                Ok(text(s.trim_start_matches(p).trim_end_matches(p)))
            } else {
                let s = s.strip_prefix(p).unwrap_or(s);
                Ok(text(s.strip_suffix(p).unwrap_or(s)))
            }
        }
        ("contains", [Str(p)]) => Ok(Bool(s.contains(p))),
        ("starts-with", [Str(p)]) => Ok(Bool(s.starts_with(p))),
        ("ends-with", [Str(p)]) => Ok(Bool(s.ends_with(p))),
        ("find", [Str(p)]) => Ok(if s.contains(p) { text(p) } else { Value::None }),
        ("position", [Str(p)]) => Ok(s.find(p).map_or(Value::None, |n| Int(n as i64))),
        ("match" | "matches", [Str(p)]) => {
            let mut matches = s.match_indices(p).map(|(i, m)| {
                Dict(vec![
                    ("start".into(), Int(i as i64)),
                    ("end".into(), Int((i + m.len()) as i64)),
                    ("text".into(), text(m)),
                    ("captures".into(), Array(vec![])),
                ])
            });
            if method == "match" {
                Ok(matches.next().unwrap_or(Value::None))
            } else {
                array(matches)
            }
        }
        ("replace", [Str(p), Str(to)]) => {
            let count = match opt {
                None => usize::MAX,
                Some(Int(n)) => usize::try_from(*n).map_err(|_| "invalid replacement count")?,
                _ => return Err(UNSUPPORTED),
            };
            let growth = to.len().saturating_sub(p.len());
            if growth > 0
                && s.matches(p).take(count).count() > MAX_BYTES.saturating_sub(s.len()) / growth
            {
                return Err(TOO_LARGE);
            }
            Ok(Str(s.replacen(p, to, count)))
        }
        _ => Err(UNSUPPORTED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(value: Value) -> Arg {
        Arg { name: None, value }
    }

    fn named(key: &str, value: Value) -> Arg {
        Arg {
            name: Some(key.into()),
            value,
        }
    }

    fn ints(items: &[i64]) -> Value {
        Array(items.iter().copied().map(Int).collect())
    }

    fn text(s: &str) -> Value {
        Str(s.into())
    }

    #[test]
    fn range_direction_and_endpoints() {
        let inc = named("inclusive", Bool(true));
        assert_eq!(
            range(&[arg(Int(5)), named("step", Int(2))]),
            Ok(ints(&[0, 2, 4]))
        );
        assert_eq!(
            range(&[named("step", Int(-2)), arg(Int(-6)), inc.clone()]),
            Ok(ints(&[0, -2, -4, -6]))
        );
        assert_eq!(
            range(&[arg(Int(2)), arg(Int(1)), inc.clone()]),
            Ok(ints(&[]))
        );
        assert_eq!(range(&[arg(Int(0)), inc.clone()]), Ok(ints(&[0])));
        let n = i64::MAX;
        assert_eq!(
            range(&[arg(Int(n - 1)), arg(Int(n)), inc]),
            Ok(ints(&[n - 1, n]))
        );
        assert_eq!(
            range(&[arg(Int(i64::MIN)), named("step", Int(i64::MIN))]),
            Ok(ints(&[0]))
        );
        assert!(range(&[arg(Int(5)), named("step", Int(0))]).is_err());
        assert!(range(&[arg(Int(1)), arg(Int(2)), arg(Int(1))]).is_err());
        assert!(range(&[arg(Int(1)), named("inclusive", Int(1))]).is_err());
    }

    #[test]
    fn offsets_defaults_and_slices() {
        let a = |m, args: &[Arg]| method(ints(&[1, 2, 3, 4]), m, args);
        assert_eq!(a("first", &[]), Ok(Int(1)));
        assert_eq!(a("last", &[]), Ok(Int(4)));
        assert_eq!(a("at", &[arg(Int(-2))]), Ok(Int(3)));
        assert_eq!(
            a("at", &[arg(Int(4)), named("default", Value::None)]),
            Ok(Value::None)
        );
        assert!(a("at", &[arg(Int(i64::MIN))]).is_err());
        assert!(method(ints(&[]), "last", &[]).is_err());
        assert_eq!(a("slice", &[arg(Int(1)), arg(Int(-1))]), Ok(ints(&[2, 3])));
        assert_eq!(
            a("slice", &[arg(Int(-2)), named("count", Int(2))]),
            Ok(ints(&[3, 4]))
        );
        assert_eq!(a("slice", &[arg(Int(2)), arg(Int(0))]), Ok(ints(&[])));
        assert!(a("slice", &[arg(Int(1)), arg(Int(5))]).is_err());
        assert!(a("slice", &[arg(Int(1)), arg(Int(2)), named("count", Int(1))]).is_err());
    }

    #[test]
    fn ordered_array_transforms() {
        let a = |m, args: &[Arg]| method(ints(&[1, 2, 1]), m, args);
        assert_eq!(
            a("enumerate", &[named("start", Int(-1))]),
            Ok(Array(vec![ints(&[-1, 1]), ints(&[0, 2]), ints(&[1, 1])]))
        );
        assert_eq!(
            a("split", &[arg(Int(1))]),
            Ok(Array(vec![ints(&[]), ints(&[2]), ints(&[])]))
        );
        assert_eq!(
            a("chunks", &[arg(Int(2)), named("exact", Bool(true))]),
            Ok(Array(vec![ints(&[1, 2])]))
        );
        assert_eq!(
            a("windows", &[arg(Int(2))]),
            Ok(Array(vec![ints(&[1, 2]), ints(&[2, 1])]))
        );
        assert_eq!(a("intersperse", &[arg(Int(0))]), Ok(ints(&[1, 0, 2, 0, 1])));
        assert_eq!(a("dedup", &[]), Ok(ints(&[1, 2])));
        assert_eq!(a("contains", &[arg(Value::Float(2.0))]), Ok(Bool(true)));
        let nested = Array(vec![Int(1), Array(vec![ints(&[2, 3])]), Int(4)]);
        let flat = method(nested, "flatten", &[]).unwrap();
        assert_eq!(method(flat, "rev", &[]), Ok(ints(&[4, 3, 2, 1])));
        assert!(a("windows", &[arg(Int(0))]).is_err());
        assert!(a("chunks", &[arg(Int(2)), named("exact", Int(1))]).is_err());
        assert!(a("enumerate", &[named("start", Int(i64::MAX))]).is_err());
        assert!(a("reversed", &[]).is_err());
    }

    #[test]
    fn dictionaries_keep_insertion_order_and_replace_duplicates() {
        let pair = |k, n| Array(vec![text(k), Int(n)]);
        let pairs = Array(vec![pair("z", 1), pair("a", 2), pair("z", 3)]);
        let d = method(pairs, "to-dict", &[]).unwrap();
        assert_eq!(
            method(d.clone(), "keys", &[]),
            Ok(Array(vec![text("z"), text("a")]))
        );
        assert_eq!(method(d.clone(), "values", &[]), Ok(ints(&[3, 2])));
        assert_eq!(
            method(d.clone(), "pairs", &[]),
            Ok(Array(vec![pair("z", 3), pair("a", 2)]))
        );
        assert_eq!(method(d.clone(), "at", &[arg(text("z"))]), Ok(Int(3)));
        assert_eq!(
            method(d, "at", &[arg(text("x")), named("default", Int(1))]),
            Ok(Int(1))
        );
    }

    #[test]
    fn utf8_offsets_and_grapheme_limits() {
        let s = |m, args: &[Arg]| method(text("🙂éy"), m, args);
        assert_eq!(s("len", &[]), Ok(Int(7)));
        assert_eq!(s("at", &[arg(Int(-3))]), Ok(text("é")));
        assert!(s("at", &[arg(Int(5)), named("default", Value::None)]).is_err());
        assert_eq!(s("slice", &[arg(Int(0)), arg(Int(-1))]), Ok(text("🙂é")));
        assert!(s("slice", &[arg(Int(4)), arg(Int(1))]).is_err());
        assert_eq!(s("position", &[arg(text("é"))]), Ok(Int(4)));
        assert_eq!(s("rev", &[]), Ok(text("yé🙂")));
        assert_eq!(method(text("😃"), "to-unicode", &[]), Ok(Int(128515)));
        assert!(method(text("a\u{300}"), "rev", &[]).is_err());
        assert_eq!(
            method(text("a\u{300}"), "codepoints", &[]),
            Ok(Array(vec![text("a"), text("\u{300}")]))
        );
    }

    #[test]
    fn literal_patterns() {
        assert_eq!(
            method(text(" a  b\n"), "split", &[]),
            Ok(Array(vec![text("a"), text("b")]))
        );
        assert_eq!(
            method(text("a,,"), "split", &[arg(text(","))]),
            Ok(Array(vec![text("a"), text(""), text("")]))
        );
        assert_eq!(
            method(
                text("a.a."),
                "replace",
                &[arg(text(".")), arg(text("!")), named("count", Int(1))]
            ),
            Ok(text("a!a."))
        );
        assert_eq!(
            method(
                text("..a.."),
                "trim",
                &[arg(text(".")), named("repeat", Bool(false))]
            ),
            Ok(text(".a."))
        );
        let entry = |i| {
            Dict(vec![
                ("start".into(), Int(i)),
                ("end".into(), Int(i + 1)),
                ("text".into(), text(".")),
                ("captures".into(), ints(&[])),
            ])
        };
        assert_eq!(
            method(text("é.."), "matches", &[arg(text("."))]),
            Ok(Array(vec![entry(2), entry(3)]))
        );
        assert!(method(text("s"), "trim", &[named("at", text("start"))]).is_err());
    }

    #[test]
    fn expansion_limits() {
        assert_eq!(range(&[arg(Int(i64::MAX))]), Err(TOO_LARGE));
        let input = Array(vec![Int(1); 1_000]);
        assert_eq!(
            method(input.clone(), "windows", &[arg(Int(500))]),
            Err(TOO_LARGE)
        );
        let large = Str("x".repeat(20_000));
        assert_eq!(
            method(input, "intersperse", &[arg(large.clone())]),
            Err(TOO_LARGE)
        );
        assert_eq!(
            method(large.clone(), "replace", &[arg(text("x")), arg(large)]),
            Err(TOO_LARGE)
        );
    }
}
