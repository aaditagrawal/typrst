//! Math syntax, independent of markup. Juxtaposition builds a row; a slash
//! binds just the neighboring (possibly scripted) atoms, not the whole row.
use super::{Cancel, Expr, Formula, Matrix, MatrixKind, Row, Size, Variant};

type Parsed<T> = Result<T, &'static str>;

pub fn parse(body: &str) -> Parsed<Formula> {
    let display = body.starts_with(char::is_whitespace) && body.ends_with(char::is_whitespace);
    let mut parser = Parser(body, vec![]);
    let mut row = parser.row(0, false)?;
    if display && parser.0.trim_start().starts_with(['&', '\\']) {
        let mut lines = vec![];
        loop {
            let mut cells = vec![row];
            parser.alignment(0, &mut cells)?;
            lines.push(cells);
            if !parser.take("\\") {
                break;
            }
            if !parser.skip() {
                return Err("expected whitespace after math line break");
            }
            row = if parser.0.starts_with('&') {
                vec![]
            } else {
                parser.row(0, false)?
            };
        }
        if lines.len() < 2 {
            return Err("alignment outside multiline equation");
        }
        row = vec![(false, Expr::Lines(lines))];
    }
    if !parser.0.is_empty() {
        return Err("unexpected closing delimiter");
    }
    Ok(Formula {
        display,
        row,
        names: parser.1,
    })
}

struct Parser<'a>(&'a str, Vec<String>);

impl<'a> Parser<'a> {
    fn take(&mut self, pat: &str) -> bool {
        if let Some(rest) = self.0.strip_prefix(pat) {
            self.0 = rest;
            return true;
        }
        false
    }

    fn skip(&mut self) -> bool {
        let n = self.0.len();
        self.0 = self.0.trim_start();
        n != self.0.len()
    }

    fn row(&mut self, depth: usize, argument: bool) -> Parsed<Row> {
        if depth >= 32 {
            return Err("expression nested too deeply");
        }
        let mut row = vec![];
        loop {
            let before = self.0;
            let space = self.skip();
            if self.0.starts_with('&') {
                self.0 = before; // Keep spaces across the alignment point.
                break;
            }
            if self.0.is_empty()
                || self.0.starts_with([')', ']', '}'])
                || depth == 0 && self.0.starts_with('\\')
                || argument && self.0.starts_with([',', ';'])
            {
                break;
            }
            let mut atom = self.scripted(depth)?;
            if self.0.trim_start().starts_with('/') {
                self.skip();
                self.take("/");
                self.skip();
                let bottom = self.scripted(depth)?;
                atom = Expr::Fraction(atom.ungroup(), bottom.ungroup());
            }
            row.push((space, atom));
        }
        if row.is_empty() {
            return Err("expected a math expression");
        }
        Ok(row)
    }

    fn alignment(&mut self, depth: usize, cells: &mut Vec<Row>) -> Parsed<()> {
        loop {
            let space = self.skip();
            if !self.take("&") {
                return Ok(());
            }
            if depth == 0 && self.take("&") {
                cells.push(vec![]);
            }
            let mut cell = self.row(depth, depth != 0)?;
            cell[0].0 |= space;
            cells.push(cell);
        }
    }

    fn scripted(&mut self, depth: usize) -> Parsed<Expr> {
        let base = self.operand(depth)?;
        let (mut top, mut bottom) = (None, None);
        if self.0.starts_with('\'') {
            top = Some(self.primes()?.ungroup());
        }
        while self.0.trim_start().starts_with(['^', '_']) {
            self.skip();
            let slot = if self.take("^") {
                &mut top
            } else {
                self.take("_");
                &mut bottom
            };
            if slot.is_some() {
                return Err("repeated script needs parentheses");
            }
            self.skip();
            let script = if self.0.starts_with('\'') {
                self.primes()?
            } else {
                self.operand(depth)?
            };
            *slot = Some(script.ungroup());
        }
        if top.is_none() && bottom.is_none() {
            Ok(base)
        } else {
            Ok(Expr::Scripts(Box::new(base), top, bottom))
        }
    }

    fn primes(&mut self) -> Parsed<Expr> {
        let start = self.0.len();
        self.0 = self.0.trim_start_matches('\'');
        Ok(Expr::Glyph(match start - self.0.len() {
            1 => '′',
            2 => '″',
            3 => '‴',
            4 => '⁗',
            _ => return Err("unsupported prime count"),
        }))
    }

    fn operand(&mut self, depth: usize) -> Parsed<Expr> {
        let mut head = self.atom(depth)?;
        // In f(x)/g(y) the arguments belong to the numerator and
        // denominator respectively; a space before '(' breaks the call.
        let function =
            matches!(head, Expr::Op(_)) || matches!(head, Expr::Glyph(c) if c.is_alphabetic());
        if function && self.0.starts_with('(') {
            let args = self.atom(depth)?;
            head = Expr::Application(vec![(false, head), (false, args)]);
        }
        if !self.0.starts_with("!=") && self.take("!") {
            head = Expr::Application(vec![(false, head), (false, Expr::Glyph('!'))]);
        }
        Ok(head)
    }

    fn atom(&mut self, depth: usize) -> Parsed<Expr> {
        let src = self.0;
        let c = src.chars().next().ok_or("missing operand")?;
        if c.is_ascii_digit() {
            self.0 = src.trim_start_matches(|c: char| c.is_ascii_digit());
            if self.0.starts_with('.') && self.0.as_bytes().get(1).is_some_and(u8::is_ascii_digit) {
                self.0 = self.0[1..].trim_start_matches(|c: char| c.is_ascii_digit());
            }
            return Ok(Expr::Number(src[..src.len() - self.0.len()].into()));
        }
        if c.is_ascii_alphabetic() {
            self.0 = src.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
            while self.0.starts_with('.')
                && self
                    .0
                    .as_bytes()
                    .get(1)
                    .is_some_and(u8::is_ascii_alphabetic)
            {
                self.0 = self.0[1..].trim_start_matches(|c: char| c.is_ascii_alphanumeric());
            }
            let name = &src[..src.len() - self.0.len()];
            // Some symbols double as accent functions, but only with an
            // immediately adjacent argument list (x dot y is still a product).
            if self.0.starts_with('(') && (name == "accent" || accent_name(name).is_some()) {
                self.take("(");
                return self.accent(depth + 1, accent_name(name));
            }
            return if name.len() == 1 {
                Ok(Expr::Glyph(c))
            } else if name == "dif" {
                Ok(Expr::Differential)
            } else if let Some(symbol) = symbol(name) {
                Ok(Expr::Glyph(symbol))
            } else if let Some(op) = [
                "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "exp",
                "ln", "log", "lim", "max", "min", "det", "gcd", "sup", "inf",
            ]
            .into_iter()
            .find(|s| *s == name)
            {
                Ok(Expr::Op(op))
            } else if self.take("(") {
                self.call(depth + 1, name)
            } else {
                Ok(Expr::Space(match name {
                    "thin" => 3. / 18.,
                    "med" => 4. / 18.,
                    "thick" => 5. / 18.,
                    "quad" => 1.,
                    "wide" => 2.,
                    _ if name.bytes().all(|c| c.is_ascii_alphabetic()) => {
                        self.1.push(name.into());
                        return Ok(Expr::Named(self.1.len() - 1));
                    }
                    _ => return Err("unknown identifier or function"),
                }))
            };
        }
        for (pat, glyph) in [
            ("<=>", '⇔'),
            ("<->", '↔'),
            ("...", '…'),
            ("->>", '↠'),
            ("=>", '⇒'),
            ("->", '→'),
            ("<-", '←'),
            ("<=", '≤'),
            (">=", '≥'),
            ("!=", '≠'),
            (":=", '≔'),
        ] {
            if self.take(pat) {
                return Ok(Expr::Glyph(glyph));
            }
        }
        self.0 = &src[c.len_utf8()..];
        match c {
            '(' | '[' | '{' => {
                let close = match c {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                let inner = self.row(depth + 1, false)?;
                self.0 = self.0.strip_prefix(close).ok_or("mismatched delimiters")?;
                Ok(Expr::Fenced(c, inner, close))
            }
            '"' => {
                let (s, rest) = self.0.split_once('"').ok_or("unterminated string")?;
                if s.is_empty()
                    || s.contains('\\')
                    || !s.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                {
                    return Err("unsupported math string");
                }
                self.0 = rest;
                Ok(Expr::Text(s.into()))
            }
            '-' => Ok(Expr::Glyph('−')),
            '*' => Ok(Expr::Glyph('∗')),
            _ if "+=<>.,:!−∗→←⇒⇔↔≥≤≠≈∈∉⊂⊆∪∩±∓×÷⋅∞∇∂…⋯⋮⋱∑∏∫ℕℝℂℤℚ".contains(c)
                || matches!(c, 'α'..='ω' | 'Α'..='Ρ' | 'Σ'..='Ω') =>
            {
                Ok(Expr::Glyph(c))
            }
            _ => Err("unsupported character or missing operand"),
        }
    }

    fn accent(&mut self, depth: usize, mut mark: Option<char>) -> Parsed<Expr> {
        let mut base = None;
        let mut dotless = None;
        loop {
            self.skip();
            if self.take(")") {
                break;
            }
            if dotless.is_none() && self.take("dotless:") {
                self.skip();
                dotless = Some(if self.take("#false") {
                    false
                } else if self.take("#true") {
                    true
                } else {
                    return Err("expected #true or #false for dotless");
                });
            } else if base.is_none() {
                base = Some(self.row(depth, true)?);
            } else if mark.is_none() {
                let end = self.0.find([',', ')']).ok_or("unclosed accent")?;
                let raw = self.0[..end].trim_end();
                mark = Some(accent_symbol(raw).ok_or("unsupported accent symbol")?);
                self.0 = &self.0[end..];
            } else {
                return Err("extra accent argument");
            }
            self.skip();
            if !self.take(",") && !self.0.starts_with(')') {
                return Err("expected comma or closing parenthesis in accent");
            }
        }
        Ok(Expr::Accent(
            mark.ok_or("missing accent symbol")?,
            base.ok_or("missing accent base")?,
            dotless.unwrap_or(true),
        ))
    }

    fn matrix(&mut self, depth: usize, kind: MatrixKind) -> Parsed<Expr> {
        let mut cells = vec![];
        let mut cols = None;
        loop {
            let start = cells.len();
            loop {
                cells.push(self.row(depth, true)?);
                if kind == MatrixKind::Cases {
                    self.alignment(depth, &mut cells)?;
                    break;
                }
                if kind != MatrixKind::Mat || !self.take(",") {
                    break;
                }
            }
            let width = cells.len() - start;
            if *cols.get_or_insert(width) != width {
                return Err("ragged matrix rows");
            }
            if self.take(")") {
                break;
            }
            if !self.take(if kind == MatrixKind::Mat { ";" } else { "," }) {
                return Err("expected a row separator or closing parenthesis");
            }
            self.skip();
            if self.take(")") {
                break;
            }
        }
        Matrix::expression(kind, cols.unwrap_or(0), cells)
    }

    // The supported code arguments are literals and flat parenthesized
    // values. In particular a stroke dictionary owns its inner commas.
    fn option(&mut self) -> Parsed<&'a str> {
        self.skip();
        if !self.take("#") {
            return Err("expected # before math option value");
        }
        let value = if self.take("(") {
            let (value, rest) = self.0.split_once(')').ok_or("unclosed math option")?;
            self.0 = rest;
            value.trim()
        } else {
            let end = self.0.find([',', ')']).ok_or("unclosed math call")?;
            let (value, rest) = self.0.split_at(end);
            self.0 = rest;
            let value = value.trim_end();
            if !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'%'))
            {
                return Err("expected a literal or parenthesized math option");
            }
            value
        };
        if value.is_empty() {
            return Err("missing math option value");
        }
        Ok(value)
    }

    fn cancel(&mut self, depth: usize) -> Parsed<Expr> {
        let mut options = Cancel::default();
        let mut body = None;
        loop {
            self.skip();
            if self.take(")") {
                break;
            }
            let tail = self.0.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            if tail.starts_with(':') && !tail.starts_with(":=") {
                let key = &self.0[..self.0.len() - tail.len()];
                self.0 = &tail[1..];
                options.set(key, self.option()?)?;
            } else if body.is_none() {
                body = Some(self.row(depth, true)?);
            } else {
                return Err("extra cancel argument");
            }
            self.skip();
            if !self.take(",") && !self.0.starts_with(')') {
                return Err("expected comma or closing parenthesis in cancel");
            }
        }
        Ok(Expr::Cancel(
            body.ok_or("missing cancel body")?,
            Box::new(options),
        ))
    }

    fn call(&mut self, depth: usize, name: &str) -> Parsed<Expr> {
        match name {
            "mat" => return self.matrix(depth, MatrixKind::Mat),
            "vec" => return self.matrix(depth, MatrixKind::Vec),
            "cases" => return self.matrix(depth, MatrixKind::Cases),
            "cancel" => return self.cancel(depth),
            "mid" => {
                let (s, rest) = self.0.split_once(')').ok_or("unclosed mid")?;
                self.0 = rest;
                return Ok(Expr::Mid(match s.trim() {
                    "|" => '|',
                    "‖" => '‖',
                    _ => return Err("unsupported middle delimiter"),
                }));
            }
            _ => (),
        }
        let a = self.row(depth, true)?;
        let expr = match name {
            "op" => {
                let mut args = a.into_iter();
                let (Some((_, Expr::Text(text))), None) = (args.next(), args.next()) else {
                    return Err("expected a quoted operator name");
                };
                let mut limits = false;
                if self.take(",") {
                    self.skip();
                    if self.take("limits:") {
                        limits = self
                            .option()?
                            .parse()
                            .map_err(|_| "expected #true or #false for limits")?;
                        self.skip();
                        self.take(",");
                        self.skip();
                    }
                }
                Expr::CustomOp(text, limits)
            }
            "binom" if self.take(",") => {
                let mut lower = self.row(depth, true)?;
                while self.take(",") {
                    self.skip();
                    if self.0.starts_with(')') {
                        break;
                    }
                    lower.push((false, Expr::Glyph(',')));
                    lower.extend(self.row(depth, true)?);
                }
                Expr::Binom(a, lower)
            }
            "frac" | "root" if self.take(",") => {
                let b = self.row(depth, true)?;
                if name == "frac" {
                    Expr::Fraction(a, b)
                } else {
                    Expr::Root(Some(a), b)
                }
            }
            "sqrt" => Expr::Root(None, a),
            "floor" => Expr::Fenced('⌊', a, '⌋'),
            "ceil" => Expr::Fenced('⌈', a, '⌉'),
            "round" => Expr::Fenced('⌊', a, '⌉'),
            "abs" => Expr::Fenced('|', a, '|'),
            "norm" => Expr::Fenced('‖', a, '‖'),
            "underline" | "overline" => Expr::Bar(name == "overline", a),
            "overbrace" | "underbrace" | "overbracket" | "underbracket" | "overparen"
            | "underparen" | "overshell" | "undershell" => {
                let mark = match name {
                    "overbrace" => '⏞',
                    "underbrace" => '⏟',
                    "overbracket" => '⎴',
                    "underbracket" => '⎵',
                    "overparen" => '⏜',
                    "underparen" => '⏝',
                    "overshell" => '⏠',
                    _ => '⏡',
                };
                let note = self.take(",").then(|| self.row(depth, true)).transpose()?;
                Expr::Spreader(mark, a, note)
            }
            "limits" | "scripts" => Expr::Limits(name == "limits", a),
            "display" => Expr::Sized(Size::Display, a),
            "inline" => Expr::Sized(Size::Text, a),
            "script" => Expr::Sized(Size::Script, a),
            "sscript" => Expr::Sized(Size::Tiny, a),
            "upright" => Expr::Styled(Variant::Upright, a),
            "bold" => Expr::Styled(Variant::Bold, a),
            "bb" => Expr::Styled(Variant::Double, a),
            "sans" => Expr::Styled(Variant::Sans, a),
            "mono" => Expr::Styled(Variant::Mono, a),
            "frak" => Expr::Styled(Variant::Fraktur, a),
            _ => return Err("unsupported math function or missing argument"),
        };
        self.0 = self
            .0
            .strip_prefix(')')
            .ok_or("unclosed call or extra argument")?;
        Ok(expr)
    }
}

fn accent_name(name: &str) -> Option<char> {
    Some(match name {
        "grave" => '\u{0300}',
        "acute" => '\u{0301}',
        "hat" => '\u{0302}',
        "tilde" => '\u{0303}',
        "macron" => '\u{0304}',
        "dash" | "dash.en" => '\u{0305}',
        "breve" => '\u{0306}',
        "dot" => '\u{0307}',
        "dot.double" | "diaer" => '\u{0308}',
        "dot.triple" => '\u{20db}',
        "dot.quad" => '\u{20dc}',
        "circle" => '\u{030a}',
        "acute.double" => '\u{030b}',
        "caron" => '\u{030c}',
        "arrow.l" => '\u{20d6}',
        "arrow" | "arrow.r" | "arrow.r.long" => '\u{20d7}',
        "arrow.l.r" | "arrow.l.r.long" => '\u{20e1}',
        "harpoon.lt" => '\u{20d0}',
        "harpoon" | "harpoon.rt" => '\u{20d1}',
        _ => return None,
    })
}

fn accent_symbol(raw: &str) -> Option<char> {
    if let Some(c) = accent_name(raw) {
        return Some(c);
    }
    let c = match raw {
        "->" => '→',
        "<-" => '←',
        "<->" => '↔',
        "^" => return None, // A literal hat must be quoted or escaped.
        _ => {
            let s = if let Some(quoted) = raw.strip_prefix('"') {
                quoted.strip_suffix('"')?
            } else {
                raw
            };
            if let Some(hex) = s.strip_prefix("\\u{") {
                let digits = hex.strip_suffix('}')?;
                if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                char::from_u32(u32::from_str_radix(digits, 16).ok()?)?
            } else {
                s.strip_prefix('\\').unwrap_or(s).parse().ok()?
            }
        }
    };
    Some(match c {
        '`' => '\u{0300}',
        '´' => '\u{0301}',
        '^' | 'ˆ' => '\u{0302}',
        '~' | '∼' | '˜' => '\u{0303}',
        '¯' => '\u{0304}',
        '-' | '–' | '‾' | '−' => '\u{0305}',
        '˘' => '\u{0306}',
        '.' | '˙' | '⋅' => '\u{0307}',
        '¨' => '\u{0308}',
        '∘' | '○' => '\u{030a}',
        '˝' => '\u{030b}',
        'ˇ' => '\u{030c}',
        '←' => '\u{20d6}',
        '→' | '⟶' => '\u{20d7}',
        '↔' | '⟷' => '\u{20e1}',
        '↼' => '\u{20d0}',
        '⇀' => '\u{20d1}',
        '\u{300}'..='\u{308}'
        | '\u{30a}'..='\u{30c}'
        | '\u{20db}'
        | '\u{20dc}'
        | '\u{20d0}'
        | '\u{20d1}'
        | '\u{20d6}'
        | '\u{20d7}'
        | '\u{20e1}' => c,
        _ => return None,
    })
}

fn symbol(name: &str) -> Option<char> {
    Some(match name {
        "alpha" => 'α',
        "beta" => 'β',
        "gamma" => 'γ',
        "delta" => 'δ',
        "epsilon" => 'ε',
        "zeta" => 'ζ',
        "eta" => 'η',
        "theta" => 'θ',
        "iota" => 'ι',
        "kappa" => 'κ',
        "lambda" => 'λ',
        "mu" => 'μ',
        "nu" => 'ν',
        "xi" => 'ξ',
        "omicron" => 'ο',
        "pi" => 'π',
        "rho" => 'ρ',
        "sigma" => 'σ',
        "tau" => 'τ',
        "upsilon" => 'υ',
        "phi" => 'φ',
        "chi" => 'χ',
        "psi" => 'ψ',
        "omega" => 'ω',
        "epsilon.alt" => 'ϵ',
        "phi.alt" => 'ϕ',
        "theta.alt" => 'ϑ',
        "rho.alt" => 'ϱ',
        "pi.alt" => 'ϖ',
        "sigma.alt" => 'ς',
        "Gamma" => 'Γ',
        "Delta" => 'Δ',
        "Theta" => 'Θ',
        "Lambda" => 'Λ',
        "Xi" => 'Ξ',
        "Pi" => 'Π',
        "Sigma" => 'Σ',
        "Upsilon" => 'Υ',
        "Phi" => 'Φ',
        "Psi" => 'Ψ',
        "Omega" => 'Ω',
        "sum" => '∑',
        "product" => '∏',
        "integral" => '∫',
        "nabla" => '∇',
        "partial" => '∂',
        "oo" | "infinity" => '∞',
        "NN" => 'ℕ',
        "RR" => 'ℝ',
        "QQ" => 'ℚ',
        "ZZ" => 'ℤ',
        "CC" => 'ℂ',
        "in" => '∈',
        "in.not" => '∉',
        "subset" => '⊂',
        "subset.eq" => '⊆',
        "union" => '∪',
        "sect" => '∩',
        "approx" => '≈',
        "eq.not" => '≠',
        "lt.eq" => '≤',
        "gt.eq" => '≥',
        "gt.eq.not" => '≱',
        "plus.minus" => '±',
        "times" => '×',
        "div" => '÷',
        "dot" => '⋅',
        "dots.c" => '⋯',
        "dots.v" => '⋮',
        "dots.down" => '⋱',
        "arrow" | "arrow.r" => '→',
        "arrow.l" => '←',
        "arrow.r.double" => '⇒',
        "arrow.l.r" => '↔',
        "arrow.squiggly" => '⇝',
        "dash.em" => '—',
        "dash.en" => '–',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primes_operators_and_binomial_arguments() {
        assert_eq!(parse("a'''_b").unwrap(), parse("a^'''_b").unwrap());
        assert!(matches!(&parse("a''").unwrap().row[0].1,
            Expr::Scripts(_, Some(top), None) if top[0].1 == Expr::Glyph('″')));
        assert!(
            matches!(&parse(r#"op("custom", limits: #true)"#).unwrap().row[0].1,
            Expr::CustomOp(op, true) if op == "custom")
        );
        assert!(matches!(&parse("binom(n, k_1, k_2,)").unwrap().row[0].1,
            Expr::Binom(_, lower) if lower.len() == 3 && lower[1].1 == Expr::Glyph(',')));
        assert_eq!(parse("n!/k!").unwrap(), parse("frac(n!,k!)").unwrap());
        assert_eq!(parse("x!=y").unwrap().row[1].1, Expr::Glyph('≠'));
        for bad in [
            "a'''''",
            "op(x)",
            r#"op("a", limits: true)"#,
            "binom(n)",
            "mid(+)",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn cancellation_rejects_bad_options_instead_of_losing_strokes() {
        for bad in [
            "cancel()",
            "cancel(x, y)",
            "cancel(x, inverted: true)",
            "cancel(x, cross: #true, cross: #false)",
            "cancel(x, background: #true)",
            "cancel(x, angle: #a => a + 10deg)",
            "cancel(x, angle: #(a => b + 10deg))",
            "cancel(x, angle: #(a => a * 2))",
            "cancel(x, angle: #NaNdeg)",
            "cancel(x, length: #10deg)",
            "cancel(x, stroke: #(paint: red, paint: blue))",
            "cancel(x, stroke: #(thickness: -2pt))",
            r#"cancel(x, stroke: #(dash: "unknown"))"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn accents_are_not_bare_operators() {
        for (call, explicit) in [
            ("arrow(A B C)", "accent(A B C, arrow)"),
            ("arrow.l.r(x)", "accent(x, <->)"),
            ("dot(x)", "accent(x, .)"),
            ("tilde(a)", r"accent(a, \u{0303})"),
            ("grave(a)", "accent(a, `)"),
            (
                "hat(dotless: #false, i)",
                r##"accent(i, "^", dotless: #false)"##,
            ),
        ] {
            assert_eq!(parse(call).unwrap(), parse(explicit).unwrap());
        }
        let row = parse("a dot b arrow (x)").unwrap().row;
        assert!(matches!(row[1].1, Expr::Glyph('⋅')));
        assert!(matches!(row[3].1, Expr::Glyph('→')));
        assert!(matches!(
            &parse("underbrace(x_1 + x_2, n + 1)").unwrap().row[0].1,
            Expr::Spreader('⏟', body, Some(note)) if body.len() == 3 && note.len() == 3
        ));
        for bad in [
            "hat()",
            "hat(x,y)",
            "accent(a)",
            "accent(a, xyz)",
            "accent(a, ^)",
            "hat(x, size: #120%)",
            "hat(dotless: #false, x, dotless: #true)",
            "hat(i, dotless: false)",
            "underbracket(x, n, 2)",
            "overbrace()",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn matrix_separators_are_local_to_the_call() {
        let formula = parse("mat(f(x, y), frac(1, 2); vec(a, b), dots.down;)").unwrap();
        let Expr::Matrix(m) = &formula.row[0].1 else {
            panic!()
        };
        assert_eq!((m.kind, m.cols, m.cells.len()), (MatrixKind::Mat, 2, 4));
        assert!(matches!(&m.cells[0][0].1, Expr::Application(_)));
        assert!(matches!(&m.cells[1][0].1, Expr::Fraction(..)));
        assert!(matches!(&m.cells[2][0].1, Expr::Matrix(v) if v.cols == 1 && v.cells.len() == 2));
        assert_eq!(m.cells[3][0].1, Expr::Glyph('⋱'));
        assert!(parse("cases(1 \"if\" x in NN, 2 \"else\",)").is_ok());
        for bad in [
            "mat()",
            "mat(1, 2; 3)",
            "vec(1;2)",
            "mat(1,,3)",
            "cases(1 & x,2)",
            "mat(1,2;3,4",
            "mat(augment: #1, 2)",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn math_fraction_operands_and_scripts() {
        let formula = parse("A + (x_i^2 + 1)/f(y) - z").unwrap();
        assert_eq!(formula.row.len(), 5);
        let Expr::Fraction(num, den) = &formula.row[2].1 else {
            panic!()
        };
        assert_eq!(num.len(), 3);
        assert!(matches!(&num[0].1, Expr::Scripts(_, Some(_), Some(_))));
        assert!(matches!(den.as_slice(), [(_, Expr::Application(_))]));
        assert_eq!(parse("x^2_i").unwrap(), parse("x_i^2").unwrap());
        assert_eq!(parse("(a+b)/c").unwrap(), parse("frac(a+b,c)").unwrap());
        assert!(
            matches!(parse("((x))/2").unwrap().row[0].1, Expr::Fraction(ref num, _) if matches!(&num[0].1, Expr::Fenced('(', _, ')')))
        );
        for bad in [
            "arrow(A B C, x)",
            "dot()",
            "x&&y",
            "sqrt(3, x)",
            "(x]",
            "x^2^3",
            "x1",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
