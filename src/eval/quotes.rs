//! Smart quotes use the language and surrounding text at each placement.
use super::*;

type Pair = [String; 2];

#[derive(Default, Clone)]
pub(super) struct Settings {
    disabled: bool,
    alternative: bool,
    // The markup syntax supplies its own `double`, unlike #smartquote().
    single: bool,
    custom: Option<Rc<[Option<Pair>; 2]>>,
}

fn pair(value: &Value) -> Result<Option<Pair>, &'static str> {
    match value {
        Value::Auto => return Ok(None),
        Value::Str(s) => {
            let mut chars = s.chars();
            if let (Some(a), Some(b), None) = (chars.next(), chars.next(), chars.next()) {
                return Ok(Some([a.to_string(), b.to_string()]));
            }
        }
        Value::Array(items) => {
            if let [Value::Str(a), Value::Str(b)] = items.as_slice() {
                return Ok(Some([a.clone(), b.clone()]));
            }
        }
        _ => (),
    }
    Err("expected auto, two characters, or a pair of strings")
}

impl Settings {
    pub(super) fn with(&self, args: &[Arg]) -> Result<Self, &'static str> {
        let mut next = self.clone();
        for (i, arg) in args.iter().enumerate() {
            let Some(key) = arg.name.as_deref() else {
                return Err("expected named arguments");
            };
            if template::named(&args[..i], key).is_some() {
                return Err("duplicate argument");
            }
            match (key, &arg.value) {
                ("enabled", Value::Bool(b)) => next.disabled = !b,
                ("alternative", Value::Bool(b)) => next.alternative = *b,
                ("double", Value::Bool(b)) => next.single = !b,
                ("quotes", Value::Auto) => next.custom = None,
                ("quotes", Value::Dict(items)) => {
                    // The dictionary replaces both pairs. Omitted sides are auto.
                    let mut pairs = [None, None];
                    for (i, (name, value)) in items.iter().enumerate() {
                        if items[..i].iter().any(|(key, _)| key == name) {
                            return Err("duplicate quote pair");
                        }
                        match name.as_str() {
                            "single" => pairs[0] = pair(value)?,
                            "double" => pairs[1] = pair(value)?,
                            _ => return Err("expected single or double"),
                        }
                    }
                    next.custom = Some(Rc::new(pairs));
                }
                ("quotes", v) => next.custom = Some(Rc::new([None, pair(v)?])),
                _ => return Err("unsupported smartquote argument"),
            }
        }
        Ok(next)
    }

    fn mark(&self, lang: &str, double: bool, prev: char, stack: &mut Vec<bool>) -> &str {
        if self.disabled {
            return if double { "\"" } else { "'" };
        }
        // A matching close takes precedence over a measurement or possessive.
        let close = stack.last() == Some(&double)
            && !prev.is_whitespace()
            && !matches!(prev, '(' | '[' | '{');
        if close {
            stack.pop();
        } else if prev.is_numeric() {
            return if double { "″" } else { "′" };
        } else if !double && (prev.is_alphabetic() || prev == '\u{fffc}') {
            return "’";
        } else {
            stack.push(double);
        }
        if let Some(pair) = self
            .custom
            .as_ref()
            .and_then(|p| p[double as usize].as_ref())
        {
            return &pair[close as usize];
        }
        let pair = match (lang, self.alternative, double) {
            ("de", false, true) => ["„", "“"],
            ("de", false, false) => ["‚", "‘"],
            ("de", true, true) => ["»", "«"],
            ("de", true, false) => ["›", "‹"],
            ("fr", false, true) => ["«\u{202f}", "\u{202f}»"],
            ("es", _, true) => ["«", "»"],
            ("fr", false, false) | ("es", _, false) | (_, _, true) => ["“", "”"],
            _ => ["‘", "’"],
        };
        pair[close as usize]
    }
}

fn previous(out: &[Inline]) -> char {
    match out.last() {
        Some(Inline::Text { text, .. }) => text.chars().next_back().unwrap_or(' '),
        Some(Inline::Box(_) | Inline::Equation(_)) => '\u{fffc}',
        _ => ' ',
    }
}

impl Ev<'_, '_> {
    pub(super) fn quoted(
        &mut self,
        src: &str,
        marks: &[usize],
        style: TextStyle,
        out: &mut Vec<Inline>,
    ) {
        if self.quotes.disabled {
            out.push(Inline::Text {
                text: src.into(),
                style,
            });
            return;
        }
        let lang = self.language(style);
        let mut text = String::with_capacity(src.len() + 2 * marks.len());
        let mut start = 0;
        for &i in marks {
            text.push_str(&src[start..i]);
            let prev = text.chars().next_back().unwrap_or_else(|| previous(out));
            let double = src.as_bytes()[i] == b'"';
            text.push_str(self.quotes.mark(lang, double, prev, &mut self.open_quotes));
            start = i + 1;
        }
        text.push_str(&src[start..]);
        if let Some(plain) = &mut self.heading_quotes {
            plain.push((out.len(), src.to_owned()));
        }
        if !text.is_empty() || self.heading_quotes.is_some() {
            out.push(Inline::Text { text, style });
        }
    }

    pub(super) fn smart_quote(&mut self, args: &[Arg], style: TextStyle, out: &mut Vec<Inline>) {
        let Some(settings) = self.builtin("smartquote", self.quotes.with(args)) else {
            return;
        };
        let mark = settings.mark(
            self.language(style),
            !settings.single,
            previous(out),
            &mut self.open_quotes,
        );
        if let Some(plain) = &mut self.heading_quotes {
            plain.push((out.len(), if settings.single { "'" } else { "\"" }.into()));
        }
        if !mark.is_empty() || self.heading_quotes.is_some() {
            out.push(Inline::Text {
                text: mark.into(),
                style,
            });
        }
    }
}
