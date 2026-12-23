//! Date-only Gregorian datetimes and whole-second durations.
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};
use Value::{Date, Duration, Float, Int, Str};

type Output = Result<Value, &'static str>;
const DAY: i64 = 86_400;
const OVERFLOW: &str = "duration is out of range";
const INVALID: &str = "date is invalid";
const PATTERN: &str = "unsupported date display pattern";

fn unit(name: &str) -> Result<i64, &'static str> {
    match name {
        "seconds" => Ok(1),
        "minutes" => Ok(60),
        "hours" => Ok(3600),
        "days" => Ok(DAY),
        "weeks" => Ok(7 * DAY),
        _ => Err("unknown duration unit"),
    }
}

pub(super) fn call(name: &str, args: &[Arg]) -> Output {
    if name == "datetime.today" {
        return today(args);
    }
    let (mut year, mut month, mut day) = (None, None, None);
    let mut seconds = 0_i64;
    for (i, arg) in args.iter().enumerate() {
        let key = arg.name.as_deref().ok_or("expected named arguments")?;
        if args[..i].iter().any(|a| a.name == arg.name) {
            return Err("duplicate argument");
        }
        let Int(n) = arg.value else {
            return Err("expected an integer");
        };
        match (name, key) {
            ("datetime", "year") => year = Some(n),
            ("datetime", "month") => month = Some(n),
            ("datetime", "day") => day = Some(n),
            ("duration", _) => {
                let part = n.checked_mul(unit(key)?).ok_or(OVERFLOW)?;
                seconds = seconds.checked_add(part).ok_or(OVERFLOW)?;
            }
            _ => return Err("only date components year, month and day are supported"),
        }
    }
    if name == "duration" {
        return Ok(Duration(seconds));
    }
    let (Some(y), Some(m), Some(d)) = (year, month, day) else {
        return Err("date is incomplete");
    };
    if !(-9999..=9999).contains(&y) || !(1..=12).contains(&m) {
        return Err(INVALID);
    }
    let lengths = months(y as i32);
    let i = m as usize - 1;
    if !(1..=i64::from(lengths[i])).contains(&d) {
        return Err(INVALID);
    }
    Ok(Date(
        jan1(y as i32) + lengths[..i].iter().sum::<i32>() + d as i32 - 1,
    ))
}

fn today(args: &[Arg]) -> Output {
    let offset = match args {
        [] => 0,
        [arg] if arg.name.as_deref() == Some("offset") => match arg.value {
            Int(h @ -23..=23) => h * 3600,
            Duration(s) if -DAY < s && s < DAY => s,
            _ => return Err("expected a UTC offset of less than 24 hours"),
        },
        _ => return Err("unexpected argument"),
    };
    let epoch: i64 = match std::env::var("SOURCE_DATE_EPOCH") {
        Ok(s) => s.parse().map_err(|_| "invalid SOURCE_DATE_EPOCH")?,
        Err(std::env::VarError::NotPresent) => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "unable to get the current date")?
            .as_secs() as i64,
        Err(_) => return Err("invalid SOURCE_DATE_EPOCH"),
    };
    date(epoch.checked_add(offset).ok_or(INVALID)?.div_euclid(DAY))
}

fn date(days: i64) -> Output {
    let days = i32::try_from(days).map_err(|_| INVALID)?;
    if !(jan1(-9999)..jan1(10000)).contains(&days) {
        return Err(INVALID);
    }
    Ok(Date(days))
}

pub(super) fn arith(l: &Value, op: ArithOp, r: &Value) -> Output {
    use ArithOp::*;
    match (l, op, r) {
        (Date(a), Sub, Date(b)) => Ok(Duration((i64::from(*a) - i64::from(*b)) * DAY)),
        (Date(d), Add | Sub, Duration(s)) | (Duration(s), Add, Date(d)) => {
            // A remainder would promote the date to a datetime with a time of day.
            if s % DAY != 0 {
                return Err("date arithmetic requires a whole number of days");
            }
            let delta = s / DAY;
            date(i64::from(*d) + if op == Sub { -delta } else { delta })
        }
        (Duration(a), Add, Duration(b)) => a.checked_add(*b).map(Duration).ok_or(OVERFLOW),
        (Duration(a), Sub, Duration(b)) => a.checked_sub(*b).map(Duration).ok_or(OVERFLOW),
        (Duration(_), Div, Duration(0) | Int(0) | Float(0.0)) => Err("cannot divide by zero"),
        (Duration(a), Div, Duration(b)) => Ok(Float(*a as f64 / *b as f64)),
        (Duration(a), Mul | Div, b) | (b, Mul, Duration(a)) => {
            let n = scalar(b)
                .filter(|x| x.is_finite())
                .ok_or("expected a finite number")?;
            let s = if op == Mul {
                *a as f64 * n
            } else {
                *a as f64 / n
            };
            if !(i64::MIN as f64..-(i64::MIN as f64)).contains(&s) {
                return Err(OVERFLOW);
            }
            if s.fract() != 0.0 {
                return Err("fractional seconds are not supported");
            }
            Ok(Duration(s as i64))
        }
        _ => Err("unsupported date or duration arithmetic"),
    }
}

// Count leap days before January 1, using floor division even for years BCE.
fn jan1(year: i32) -> i32 {
    let before = |y: i32| 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400);
    before(year - 1) - before(1969)
}

fn months(year: i32) -> [i32; 12] {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let feb = if leap { 29 } else { 28 };
    [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
}

struct Parts {
    year: i32,
    month: i32,
    day: i32,
    ordinal: i32,
    weekday: i32,
    iso_year: i32,
    iso_week: i32,
}

fn parts(days: i32) -> Parts {
    let (mut year, mut end) = (-9999_i32, 10000);
    while year + 1 < end {
        let mid = (year + end).div_euclid(2);
        if jan1(mid) <= days {
            year = mid;
        } else {
            end = mid;
        }
    }
    let ordinal = days - jan1(year) + 1;
    let mut day = ordinal;
    let mut month = 1;
    for len in months(year) {
        if day <= len {
            break;
        }
        day -= len;
        month += 1;
    }
    // 1970-01-01 was Thursday. Monday is weekday 1.
    let weekday = (days + 3).rem_euclid(7) + 1;
    // An ISO week belongs to the calendar year of its Thursday.
    let thursday = days + 4 - weekday;
    let iso_year = if thursday < jan1(year) {
        year - 1
    } else if thursday >= jan1(year + 1) {
        year + 1
    } else {
        year
    };
    Parts {
        year,
        month,
        day,
        ordinal,
        weekday,
        iso_year,
        iso_week: (thursday - jan1(iso_year)) / 7 + 1,
    }
}

pub(super) fn pdf_date(days: i32) -> Option<String> {
    let Parts {
        year, month, day, ..
    } = parts(days);
    (year >= 0).then(|| format!("D:{year:04}{month:02}{day:02}000000Z"))
}

pub(super) fn method(v: &Value, name: &str, args: &[Arg]) -> Output {
    match v {
        Duration(s) if args.is_empty() => Ok(Float(*s as f64 / unit(name)? as f64)),
        Date(d) if name == "display" => {
            let pattern = match args {
                [] => "[year]-[month]-[day]",
                [Arg {
                    name: None,
                    value: Str(s),
                }] => s,
                _ => return Err("expected a date display pattern"),
            };
            display(&parts(*d), pattern)
        }
        Date(d) if args.is_empty() => {
            let p = parts(*d);
            Ok(Int(i64::from(match name {
                "year" => p.year,
                "month" => p.month,
                "day" => p.day,
                "ordinal" => p.ordinal,
                "weekday" => p.weekday,
                "hour" | "minute" | "second" => return Ok(Value::None),
                _ => return Err("unsupported datetime method"),
            })))
        }
        _ => Err("unexpected argument"),
    }
}

fn display(p: &Parts, pattern: &str) -> Output {
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(c @ ('[' | ']' | '\\')) => out.push(c),
                _ => return Err(PATTERN),
            },
            '[' => {
                let (field, rest) = chars.as_str().split_once(']').ok_or(PATTERN)?;
                component(p, &field.to_ascii_lowercase(), &mut out)?;
                chars = rest.chars();
            }
            _ => out.push(c),
        }
    }
    Ok(Str(out))
}

fn component(p: &Parts, field: &str, out: &mut String) -> Result<(), &'static str> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const WEEKDAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let mut words = field.split_ascii_whitespace();
    let name = words.next().ok_or(PATTERN)?;
    let (mut repr, mut padding) = ("", "zero");
    let (mut iso, mut sign, mut one_indexed) = (false, false, true);
    for word in words {
        let (key, value) = word.split_once(':').ok_or(PATTERN)?;
        match (name, key, value) {
            ("year", "repr", "full" | "century" | "last_two")
            | ("month", "repr", "numerical" | "short" | "long")
            | ("weekday", "repr", "short" | "long" | "monday" | "sunday")
            | ("week_number", "repr", "iso" | "monday" | "sunday") => repr = value,
            ("year", "base", "calendar" | "iso_week") => iso = value == "iso_week",
            ("year", "sign", "mandatory" | "automatic") => sign = value == "mandatory",
            ("weekday", "one_indexed", "true" | "false") => one_indexed = value == "true",
            ("month" | "weekday", "case_sensitive", "true" | "false") => (),
            (_, "padding", "zero" | "space" | "none") if name != "weekday" => padding = value,
            _ => return Err(PATTERN),
        }
    }
    let weekday = p.weekday - 1;
    let index = if repr == "sunday" {
        p.weekday % 7
    } else {
        weekday
    };
    let (n, width) = match (name, repr) {
        ("year", _) => {
            let y = if iso { p.iso_year } else { p.year };
            if repr == "last_two" {
                (y.abs() % 100, 2)
            } else {
                if y < 0 {
                    out.push('-');
                } else if sign {
                    out.push('+');
                }
                if repr == "century" {
                    (y.abs() / 100, 2)
                } else {
                    (y.abs(), 4)
                }
            }
        }
        ("month", "short" | "long") | ("weekday", "" | "short" | "long") => {
            let text = if name == "month" {
                MONTHS[p.month as usize - 1]
            } else {
                WEEKDAYS[weekday as usize]
            };
            out.push_str(if repr == "short" { &text[..3] } else { text });
            return Ok(());
        }
        ("month", _) => (p.month, 2),
        ("day", _) => (p.day, 2),
        ("ordinal", _) => (p.ordinal, 3),
        ("weekday", _) => (index + i32::from(one_indexed), 1),
        ("week_number", "monday" | "sunday") => ((p.ordinal + 6 - index) / 7, 2),
        ("week_number", _) => (p.iso_week, 2),
        _ => return Err(PATTERN),
    };
    out.push_str(&match padding {
        "none" => n.to_string(),
        "space" => format!("{n:width$}"),
        _ => format!("{n:0width$}"),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ArithOp::*;

    fn named(key: &str, n: i64) -> Arg {
        Arg {
            name: Some(key.into()),
            value: Int(n),
        }
    }

    fn ymd(y: i64, m: i64, d: i64) -> Output {
        call(
            "datetime",
            &[named("day", d), named("month", m), named("year", y)],
        )
    }

    #[test]
    fn leap_days_and_year_boundaries() {
        assert_eq!(ymd(1970, 1, 1), Ok(Date(0)));
        assert_eq!(ymd(1969, 12, 31), Ok(Date(-1)));
        let march = ymd(2024, 3, 1).unwrap();
        let leap = arith(&march, Sub, &Duration(DAY)).unwrap();
        assert_eq!(method(&leap, "display", &[]), Ok(Str("2024-02-29".into())));
        assert_eq!(method(&leap, "weekday", &[]), Ok(Int(4)));
        assert_eq!(method(&leap, "ordinal", &[]), Ok(Int(60)));
        assert_eq!(method(&leap, "hour", &[]), Ok(Value::None));
        let jan = ymd(2024, 1, 1).unwrap();
        let span = arith(&march, Sub, &jan).unwrap();
        assert_eq!(method(&span, "hours", &[]), Ok(Float(1440.0)));
        assert_eq!(arith(&Duration(-DAY), Add, &jan), ymd(2023, 12, 31));
        assert_eq!(
            arith(&ymd(2000, 2, 28).unwrap(), Add, &Duration(DAY)),
            ymd(2000, 2, 29)
        );
    }

    #[test]
    fn display_patterns() {
        let d = ymd(2021, 1, 3).unwrap();
        let pattern = "[year]-[month]-[day] [weekday repr:short], [month repr:long] [day padding:none] ’[year repr:last_two] [year base:iso_week]-W[week_number]";
        let args = [Arg {
            name: None,
            value: Str(pattern.into()),
        }];
        assert_eq!(
            method(&d, "display", &args),
            Ok(Str("2021-01-03 Sun, January 3 ’21 2020-W53".into()))
        );
        for bad in ["[hour]", "[day", "[month repr:no]", "[day padding:long]"] {
            assert!(display(&parts(0), bad).is_err());
        }
    }

    #[test]
    fn duration_totals_and_scaling() {
        let d = call("duration", &[named("days", 3), named("hours", 12)]).unwrap();
        assert_eq!(method(&d, "hours", &[]), Ok(Float(84.0)));
        assert_eq!(method(&d, "weeks", &[]), Ok(Float(0.5)));
        assert_eq!(arith(&d, Div, &Duration(DAY)), Ok(Float(3.5)));
        assert_eq!(arith(&d, Div, &Int(2)), Ok(Duration(151200)));
        assert_eq!(arith(&Float(0.5), Mul, &d), Ok(Duration(151200)));
    }

    #[test]
    fn rejects_invalid_or_unrepresentable_inputs() {
        for (y, m, d) in [(1900, 2, 29), (2024, 4, 31), (1, 0, 1), (10000, 1, 1)] {
            assert_eq!(ymd(y, m, d), Err(INVALID));
        }
        assert!(call("datetime", &[named("year", 2024)]).is_err());
        assert!(call("datetime", &[named("hour", 1)]).is_err());
        assert!(call("datetime.today", &[named("offset", 24)]).is_err());
        assert!(call("duration", &[named("weeks", i64::MAX)]).is_err());
        assert!(arith(&Date(0), Add, &Duration(1)).is_err());
        assert!(arith(&ymd(9999, 12, 31).unwrap(), Add, &Duration(DAY)).is_err());
        assert!(arith(&Duration(1), Div, &Int(2)).is_err());
        assert!(arith(&Duration(1), Div, &Duration(0)).is_err());
    }
}
