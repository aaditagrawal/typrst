//! Calls, lexical content and show rules. Literal prose never constructs a scope snapshot.
use super::*;

pub(super) struct Rule {
    selector: String,
    level: Option<u8>,
    transform: Expr,
}

pub(super) fn pos(args: &[Arg], n: usize) -> Option<&Value> {
    args.iter()
        .filter(|a| a.name.is_none())
        .nth(n)
        .map(|a| &a.value)
}

pub(super) fn named<'a>(args: &'a [Arg], name: &str) -> Option<&'a Value> {
    args.iter()
        .rev()
        .find(|a| a.name.as_deref() == Some(name))
        .map(|a| &a.value)
}

fn arg(value: Value) -> Arg {
    Arg { name: None, value }
}

fn content_repr(nodes: &[Node]) -> Option<String> {
    Some(match nodes {
        [] => "[]".into(),
        [Node::Text(t)] => format!("[{t}]"),
        [Node::Strong(body)] => format!("strong(body: {})", content_repr(body)?),
        [Node::Emph(body)] => format!("emph(body: {})", content_repr(body)?),
        _ => return None,
    })
}

pub(super) fn rgb(s: &str) -> Option<[u8; 3]> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

pub(super) fn constant(name: &str) -> Option<Value> {
    let s = match name {
        "int.min" => return Some(Value::Int(i64::MIN)),
        "int.max" => return Some(Value::Int(i64::MAX)),
        "calc.pi" => return Some(Value::Float(std::f64::consts::PI)),
        "calc.tau" => return Some(Value::Float(std::f64::consts::TAU)),
        "calc.e" => return Some(Value::Float(std::f64::consts::E)),
        "left" => return Some(Value::Alignment(Some(HAlign::Left), None)),
        "right" => return Some(Value::Alignment(Some(HAlign::Right), None)),
        "center" => return Some(Value::Alignment(Some(HAlign::Center), None)),
        "top" => return Some(Value::Alignment(None, Some(VAlign::Top))),
        "bottom" => return Some(Value::Alignment(None, Some(VAlign::Bottom))),
        "horizon" => return Some(Value::Alignment(None, Some(VAlign::Horizon))),
        "blue" => "#0074d9",
        "black" => "#000000",
        "red" => "#ff4136",
        "green" => "#2ecc40",
        "white" => "#ffffff",
        "gray" => "#aaaaaa",
        "aqua" => "#7fdbff",
        "fuchsia" => "#f012be",
        "lime" => "#01ff70",
        "maroon" => "#85144b",
        "navy" => "#001f3f",
        "olive" => "#3d9970",
        "orange" => "#ff851b",
        "purple" => "#b10dc9",
        "silver" => "#dddddd",
        "teal" => "#39cccc",
        "yellow" => "#ffdc00",
        "sym.arrow" | "sym.arrow.r" => "→",
        "sym.arrow.l" => "←",
        "sym.arrow.r.long" => "⟶",
        "sym.arrow.l.r" => "↔",
        "sym.arrow.r.double" => "⇒",
        "sym.arrow.tr" => "↗",
        "sym.bullet" => "•",
        "sym.dash.em" => "—",
        "sym.dash.en" => "–",
        "sym.dot.c" => "·",
        "sym.checkmark" => "✓",
        "sym.star" => "★",
        _ => {
            const TYPES: &[&str] = &[
                "alignment",
                "angle",
                "array",
                "bool",
                "color",
                "content",
                "datetime",
                "dictionary",
                "duration",
                "float",
                "fraction",
                "function",
                "int",
                "label",
                "length",
                "ratio",
                "str",
                "stroke",
                "symbol",
                "type",
            ];
            return TYPES
                .iter()
                .find(|&&ty| ty == name)
                .map(|ty| Value::Type(ty));
        }
    };
    Some(match rgb(s) {
        Some(color) => Value::Color(color),
        None => Value::Symbol(s),
    })
}

impl Ev<'_, '_> {
    pub(super) fn capture(&self, nodes: &[Node]) -> Value {
        Value::Bound(Rc::new(Content {
            nodes: nodes.to_vec(),
            scope: self.scope.clone(),
            dir: self.dir.clone(),
        }))
    }

    pub(super) fn value(&mut self, v: &Value) -> Option<Value> {
        match v {
            Value::Expr(r) => self.rhs_val(r),
            Value::Content(ns) => Some(self.capture(ns)),
            Value::Array(vs) => vs
                .iter()
                .map(|v| self.value(v))
                .collect::<Option<_>>()
                .map(Value::Array),
            Value::Dict(d) => d
                .iter()
                .map(|(k, v)| Some((k.clone(), self.value(v)?)))
                .collect::<Option<_>>()
                .map(Value::Dict),
            _ => Some(v.clone()),
        }
    }

    pub(super) fn arguments(&mut self, args: &[Arg]) -> Option<Vec<Arg>> {
        let mut result = Vec::with_capacity(args.len());
        for a in args {
            let value = self.value(&a.value)?;
            if a.name.as_deref() != Some("..") {
                result.push(Arg {
                    name: a.name.clone(),
                    value,
                });
                continue;
            }
            match value {
                Value::Dict(d) => result.extend(d.into_iter().map(|(k, value)| Arg {
                    name: Some(k),
                    value,
                })),
                Value::Array(v) => result.extend(v.into_iter().map(arg)),
                Value::None => (),
                _ => {
                    self.diag(Severity::Error, "expected a dictionary or array after ..");
                    return None;
                }
            }
        }
        Some(result)
    }

    pub(super) fn render(&mut self, v: &Value, inline: Option<TextStyle>, out: &mut Vec<Inline>) {
        match v {
            Value::Bound(c) => {
                if self.calls >= 64 {
                    self.diag(Severity::Error, "content nested too deeply");
                    return;
                }
                let prev = std::mem::replace(&mut self.scope, c.scope.clone());
                let dir = std::mem::replace(&mut self.dir, c.dir.clone());
                self.calls += 1;
                self.run_body(&c.nodes, inline, out);
                self.calls -= 1;
                self.dir = dir;
                self.scope = prev;
            }
            Value::Content(ns) => self.run_body(ns, inline, out),
            Value::Element(e) => self.render(&e.body, inline, out),
            Value::None => (),
            Value::Str(s) if s.bytes().all(|b| b == b' ') => {
                out.push(Inline::LiteralSpace {
                    text: s.as_str().into(),
                    style: inline.unwrap_or(self.text),
                });
            }
            Value::Label(_) => self.diag(
                Severity::NotImplemented,
                "attaching labels is not implemented",
            ),
            Value::Date(_) | Value::Duration(_) => self.diag(
                Severity::NotImplemented,
                "use .display() or a duration unit",
            ),
            Value::Function(_) | Value::Expr(_) | Value::Alignment(..) | Value::Stroke(..) => {
                self.diag(Severity::Error, "expected displayable content")
            }
            _ => {
                let mut text = value_str(v);
                let mut style = inline.unwrap_or(self.text);
                if matches!(v, Value::Int(_) | Value::Float(_)) && text.starts_with('-') {
                    text.replace_range(..1, "−");
                } else if matches!(
                    v,
                    Value::Array(_)
                        | Value::Dict(_)
                        | Value::Bool(_)
                        | Value::Type(_)
                        | Value::Color(_)
                        | Value::Auto
                ) {
                    style.font = FontId::Mono;
                    if matches!(v, Value::Type(_)) {
                        style.size *= 0.8;
                    }
                    if text.contains('\n') {
                        for (index, line) in text.lines().enumerate() {
                            if index > 0 {
                                out.push(Inline::LineBreak);
                            }
                            out.push(Inline::Text {
                                text: line.to_owned(),
                                style,
                            });
                        }
                        return;
                    }
                }
                out.push(Inline::Text { text, style });
            }
        }
    }

    /// Parameters with defaults are named. Trailing markup is a positional
    /// argument even if it follows a list of named arguments.
    fn bind(&mut self, params: &[Arg], args: &[Arg]) -> Option<()> {
        let mut rest = args.to_vec();
        let mut sink = None;
        for p in params {
            let (key, value) = match (&p.name, &p.value) {
                (None, Value::Str(key)) => {
                    let Some(i) = rest.iter().position(|a| a.name.is_none()) else {
                        self.diag(
                            Severity::Error,
                            format!("missing positional argument '{key}'"),
                        );
                        return None;
                    };
                    (key, rest.remove(i).value)
                }
                (Some(k), Value::Str(key)) if k == ".." => {
                    sink = Some(key);
                    continue;
                }
                (Some(key), default) => {
                    let value = match rest.iter().position(|a| a.name.as_ref() == Some(key)) {
                        Some(i) => rest.remove(i).value,
                        None => self.value(default)?,
                    };
                    (key, value)
                }
                _ => {
                    self.diag(Severity::NotImplemented, "unsupported parameter pattern");
                    return None;
                }
            };
            Rc::make_mut(&mut self.scope).insert(key.clone(), value);
        }
        if let Some(key) = sink {
            let v = if rest.iter().all(|a| a.name.is_none()) {
                Value::Array(rest.into_iter().map(|a| a.value).collect())
            } else if rest.iter().all(|a| a.name.is_some()) {
                Value::Dict(
                    rest.into_iter()
                        .map(|a| (a.name.unwrap(), a.value))
                        .collect(),
                )
            } else {
                self.diag(Severity::NotImplemented, "mixed argument sink");
                return None;
            };
            Rc::make_mut(&mut self.scope).insert(key.clone(), v);
        } else if !rest.is_empty() {
            self.diag(Severity::Error, "unexpected function argument");
            return None;
        }
        Some(())
    }

    pub(super) fn invoke(&mut self, f: &Function, args: &[Arg]) -> Option<Value> {
        if self.calls >= 64 {
            self.diag(Severity::Error, "function calls nested too deeply");
            return None;
        }
        let prev = std::mem::replace(&mut self.scope, f.scope.clone());
        let dir = std::mem::replace(&mut self.dir, f.dir.clone());
        self.calls += 1;
        let result = self
            .bind(&f.params, args)
            .and_then(|_| self.rhs_val(&f.body));
        self.calls -= 1;
        self.scope = prev;
        self.dir = dir;
        result
    }

    pub(super) fn code(&mut self, nodes: &[Node]) -> Option<Value> {
        let Some((last, before)) = nodes.split_last() else {
            return Some(Value::None);
        };
        if !before
            .iter()
            .all(|n| matches!(n, Node::Expr(Expr::Let { .. } | Expr::Function { .. })))
        {
            return Some(self.capture(nodes));
        }
        let scope = self.scope.clone();
        for n in before {
            self.node(n, &mut Vec::new());
        }
        let result = match last {
            Node::Expr(Expr::Lit(v)) => self.value(v),
            Node::Expr(Expr::Var { name }) => self.rhs_val(&Rhs::Var(name.clone())),
            Node::Expr(Expr::Bin { lhs, op, rhs }) => self.bin_val(lhs, *op, rhs),
            Node::Expr(Expr::If { arms, els }) => {
                let branch = arms
                    .iter()
                    .find(|(c, _)| self.cmp_val(c))
                    .map(|(_, branch)| branch)
                    .or(els.as_ref());
                match branch {
                    Some(nodes) => self.code(nodes),
                    None => Some(Value::None),
                }
            }
            Node::Expr(Expr::Func {
                name,
                args,
                content: None,
            }) => self
                .arguments(args)
                .and_then(|args| self.call_value(name, &args)),
            _ => Some(self.capture(std::slice::from_ref(last))),
        };
        self.scope = scope;
        result
    }

    pub(super) fn call_value(&mut self, name: &str, args: &[Arg]) -> Option<Value> {
        if let Some(Value::Function(f)) = self.lookup(name) {
            return self.invoke(&f.clone(), args);
        }
        if let Some(op) = name.strip_prefix("calc.") {
            return self.builtin(name, calc::call(op, args));
        }
        match (name, pos(args, 0)) {
            ("type", Some(v)) if args.len() == 1 => return Some(Value::Type(kind(v))),
            ("label", Some(Value::Str(s))) if args.len() == 1 => {
                return Some(Value::Label(s.clone()))
            }
            ("int", _) => return self.builtin(name, calc::construct_int(args)),
            ("datetime" | "datetime.today" | "duration", _) => {
                return self.builtin(name, calendar::call(name, args))
            }
            ("upper", Some(Value::Str(s))) => return Some(Value::Str(s.to_uppercase())),
            ("lower", Some(Value::Str(s))) => return Some(Value::Str(s.to_lowercase())),
            ("str", Some(Value::Label(s))) if args.len() == 1 => {
                return Some(Value::Str(s.clone()))
            }
            ("str", Some(v)) if args.len() == 1 => return Some(Value::Str(value_str(v))),
            ("repr", Some(Value::Bound(c))) if args.len() == 1 => {
                if let Some(s) = content_repr(&c.nodes) {
                    return Some(Value::Str(s));
                }
            }
            ("repr", Some(Value::Symbol(_))) => {
                self.diag(Severity::NotImplemented, "symbol variants in repr");
                return None;
            }
            ("repr", Some(v)) if args.len() == 1 => return Some(Value::Str(repr(v))),
            ("rgb", Some(Value::Str(s))) if args.len() == 1 => {
                return self.builtin(
                    name,
                    rgb(s).map(Value::Color).ok_or("expected six hex digits"),
                )
            }
            ("range", _) => return self.builtin(name, collections::range(args)),
            ("lorem", Some(Value::Int(n))) if args.len() == 1 && (0..=1_000_000).contains(n) => {
                return Some(Value::Str(lorem::generate(*n as usize)));
            }
            ("numbering", Some(Value::Str(p))) if args.len() > 1 => {
                let nums = args[1..]
                    .iter()
                    .map(|a| match a.value {
                        Value::Int(n) if a.name.is_none() => usize::try_from(n).ok(),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>();
                if let Some(s) = nums.and_then(|nums| numbering::format(p, &nums, true)) {
                    return Some(Value::Str(s));
                }
            }
            (
                "upper" | "lower" | "text" | "emph" | "strong" | "link" | "underline" | "smallcaps"
                | "title" | "block" | "line" | "place" | "align" | "pad" | "grid" | "table"
                | "stack" | "list" | "enum" | "h" | "v" | "hide",
                _,
            ) => {
                return Some(self.capture(&[Node::Expr(Expr::Func {
                    name: name.into(),
                    args: args.to_vec(),
                    content: None,
                })]));
            }
            _ => (),
        }
        if let Some((base, method)) = name.rsplit_once('.') {
            if let Some(receiver) = self.resolve_var(base) {
                return self.method(receiver, method, args);
            }
        }
        self.diag(
            Severity::NotImplemented,
            format!("unsupported call to '#{name}'"),
        );
        None
    }

    pub(super) fn builtin(
        &mut self,
        name: &str,
        result: Result<Value, &'static str>,
    ) -> Option<Value> {
        result
            .map_err(|err| self.diag(Severity::NotImplemented, format!("{name}: {err}")))
            .ok()
    }

    pub(super) fn method(&mut self, receiver: Value, method: &str, args: &[Arg]) -> Option<Value> {
        match (receiver, method, pos(args, 0)) {
            (Value::Type("int"), _, _) => {
                self.builtin(method, calc::int_method(None, method, args))
            }
            (Value::Int(n), _, _) => self.builtin(method, calc::int_method(Some(n), method, args)),
            (Value::Array(v), "map", Some(Value::Type(name))) if args.len() == 1 => v
                .into_iter()
                .map(|item| self.call_value(name, &[arg(item)]))
                .collect::<Option<_>>()
                .map(Value::Array),
            (v @ (Value::Date(_) | Value::Duration(_)), _, _) => {
                self.builtin(method, calendar::method(&v, method, args))
            }
            (Value::Array(v), "sum" | "product", _) if args.is_empty() => {
                let mut iter = v.into_iter();
                let Some(first) = iter.next() else {
                    self.diag(
                        Severity::Error,
                        "cannot reduce an empty array without a default",
                    );
                    return None;
                };
                let op = if method == "sum" {
                    ArithOp::Add
                } else {
                    ArithOp::Mul
                };
                iter.try_fold(first, |acc, item| self.arith(&acc, op, &item))
            }
            (Value::Array(v), "join", sep) if args.len() == usize::from(sep.is_some()) => {
                if v.len() < 2 {
                    return Some(v.into_iter().next().unwrap_or(Value::None));
                }
                if matches!(sep, None | Some(Value::None | Value::Str(_)))
                    && v.iter().all(|item| matches!(item, Value::Str(_)))
                {
                    let separator = match sep {
                        Some(Value::Str(s)) => s.as_str(),
                        _ => "",
                    };
                    let mut text = String::new();
                    for (index, item) in v.into_iter().enumerate() {
                        if index > 0 {
                            text.push_str(separator);
                        }
                        if let Value::Str(s) = item {
                            text.push_str(&s);
                        }
                    }
                    return Some(Value::Str(text));
                }
                let mut ns = Vec::new();
                for (i, item) in v.into_iter().enumerate() {
                    if i > 0 {
                        if let Some(sep) = sep {
                            ns.push(Node::Expr(Expr::Lit(sep.clone())));
                        }
                    }
                    ns.push(Node::Expr(Expr::Lit(item)));
                }
                Some(self.capture(&ns))
            }
            (
                Value::Array(v),
                "filter" | "map" | "find" | "position" | "any" | "all",
                Some(Value::Function(f)),
            ) if args.len() == 1 => {
                let mut items = Vec::with_capacity(v.len());
                for (i, item) in v.into_iter().enumerate() {
                    let result = self.invoke(f, &[arg(item.clone())])?;
                    if method == "map" {
                        items.push(result);
                    } else if let Value::Bool(keep) = result {
                        match method {
                            "find" if keep => return Some(item),
                            "position" if keep => return Some(Value::Int(i as i64)),
                            "any" if keep => return Some(Value::Bool(true)),
                            "all" if !keep => return Some(Value::Bool(false)),
                            "filter" if keep => items.push(item),
                            _ => (),
                        }
                    } else {
                        self.diag(Severity::Error, "array predicate must return a boolean");
                        return None;
                    }
                }
                Some(match method {
                    "find" | "position" => Value::None,
                    "any" | "all" => Value::Bool(method == "all"),
                    _ => Value::Array(items),
                })
            }
            (receiver, _, _) => self.builtin(method, collections::method(receiver, method, args)),
        }
    }

    pub(super) fn add_rule(&mut self, selector: &str, level: Option<u8>, transform: &Expr) {
        if !matches!(selector, "link" | "heading" | "strong" | "emph" | "title") {
            self.diag(
                Severity::NotImplemented,
                format!("unsupported selector '{selector}'"),
            );
            return;
        }
        let rule = match transform {
            Expr::Set {
                target,
                args,
                condition,
            } if target == "text"
                || selector == "title" && matches!(target.as_str(), "align" | "block") =>
            {
                if condition.as_ref().is_some_and(|c| !self.cmp_val(c)) {
                    return;
                }
                let Some(args) = self.arguments(args) else {
                    return;
                };
                Expr::Set {
                    target: target.clone(),
                    args,
                    condition: None,
                }
            }
            Expr::Var { name } if selector == "link" && name == "underline" => transform.clone(),
            Expr::Function { params, body, .. } if !matches!(selector, "link" | "title") => {
                Expr::Lit(Value::Function(Rc::new(Function {
                    params: params.clone(),
                    body: body.clone(),
                    scope: self.scope.clone(),
                    dir: self.dir.clone(),
                })))
            }
            _ => {
                self.diag(Severity::NotImplemented, "unsupported show transformation");
                return;
            }
        };
        self.rules.push(Rule {
            selector: selector.into(),
            level,
            transform: rule,
        });
    }

    pub(super) fn show_document(
        &mut self,
        transform: &Expr,
        body: &[Node],
        inline: Option<TextStyle>,
        out: &mut Vec<Inline>,
    ) {
        let body = arg(self.capture(body));
        match transform {
            Expr::Function {
                params, body: rhs, ..
            } => {
                let f = Function {
                    params: params.clone(),
                    body: rhs.clone(),
                    scope: self.scope.clone(),
                    dir: self.dir.clone(),
                };
                if let Some(v) = self.invoke(&f, &[body]) {
                    self.render(&v, inline, out);
                }
            }
            Expr::Func { name, args, .. } if name.ends_with(".with") => {
                if let Some(mut args) = self.arguments(args) {
                    args.push(body);
                    self.call(name.trim_end_matches(".with"), &args, inline, out);
                }
            }
            Expr::Var { name } => self.call(name, &[body], inline, out),
            _ => self.diag(Severity::NotImplemented, "unsupported document show rule"),
        }
    }

    pub(super) fn transform(
        &mut self,
        n: &Node,
        inline: Option<TextStyle>,
        out: &mut Vec<Inline>,
    ) -> bool {
        let (key, body) = match n {
            Node::Strong(ns) => ("strong", ns),
            Node::Emph(ns) => ("emph", ns),
            Node::Heading { body, .. } => ("heading", body),
            _ => return false,
        };
        let level = match n {
            Node::Heading { level, .. } => Some(*level),
            _ => None,
        };
        let matches = |r: &Rule| r.selector == key && (r.level.is_none() || r.level == level);
        // Show-set rules style the replacement regardless of declaration order.
        let Some(i) = self
            .rules
            .iter()
            .position(|r| matches(r) && matches!(r.transform, Expr::Set { .. }))
            .or_else(|| self.rules.iter().rposition(matches))
        else {
            return false;
        };
        // Mask this rule while rendering its replacement, including nested markup.
        let rule = self.rules.remove(i);
        match &rule.transform {
            Expr::Set { args, .. } => {
                let st = text_style(args, inline.unwrap_or(self.text), self);
                if inline.is_some() {
                    inlines(std::slice::from_ref(n), st, out, self);
                } else {
                    let prev = std::mem::replace(&mut self.text, st);
                    self.node(n, out);
                    self.text = prev;
                }
            }
            Expr::Lit(Value::Function(f)) => {
                let element = Value::Element(Rc::new(Element {
                    body: self.capture(body),
                    level: level.map(|l| Value::Int(l as i64)),
                }));
                if let Some(v) = self.invoke(f, &[arg(element)]) {
                    if let Some(level) = level {
                        self.flush(out);
                        self.show_heading(level, body, &v);
                    } else {
                        self.render(&v, inline, out);
                    }
                }
            }
            _ => unreachable!(),
        }
        self.rules.insert(i, rule);
        true
    }

    pub(super) fn title(&mut self, args: &[Arg], out: &mut Vec<Inline>) {
        self.flush(out);
        let body = match args {
            [] => self.document_title.as_deref().cloned(),
            [Arg {
                name: None,
                value: v @ (Value::Str(_) | Value::Bound(_)),
            }] => Some(v.clone()),
            _ => {
                self.diag(Severity::NotImplemented, "unsupported #title arguments");
                return;
            }
        };
        let Some(body) = body else {
            self.diag(Severity::Error, "document title was not set");
            return;
        };
        let mut st = self.text;
        st.size *= 1.7;
        st.font = self.vary(st.font, Some(true), None, None);
        let mut align = self.align;
        let mut above = Some(Length::Em(1.125));
        let mut below = Some(Length::Em(0.75));
        let mut inset = None;
        for i in 0..self.rules.len() {
            if self.rules[i].selector != "title" {
                continue;
            }
            let Expr::Set { target, args, .. } = self.rules[i].transform.clone() else {
                unreachable!()
            };
            match target.as_str() {
                "text" => st = text_style(&args, st, self),
                "align" => match pos(&args, 0) {
                    Some(Value::Alignment(Some(h), None)) if args.len() == 1 => align = *h,
                    _ => self.diag(Severity::NotImplemented, "unsupported title alignment"),
                },
                "block" => {
                    for a in args {
                        match (a.name.as_deref(), a.value) {
                            (Some("above"), Value::Length(l)) => above = Some(l),
                            (Some("below"), Value::Length(l)) => below = Some(l),
                            (Some("above"), Value::Auto) => above = None,
                            (Some("below"), Value::Auto) => below = None,
                            (Some("inset"), v) => inset = Some(v),
                            _ => self.diag(Severity::NotImplemented, "unsupported title spacing"),
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        let mut content = Vec::new();
        self.render(&body, Some(st), &mut content);
        let inset = self.insets(&[], inset.as_ref(), st.size);
        self.blocks.push(Block::Frame {
            inset: Box::new(inset),
            auto_width: true,
            above: above.map(|l| l.pt(st.size)),
            below: below.map(|l| l.pt(st.size)),
            body: vec![Block::Paragraph { content, align }],
        });
    }

    fn show_heading(&mut self, level: u8, original: &[Node], replacement: &Value) {
        let mut runs = Vec::new();
        inlines(original, self.text, &mut runs, self);
        let title = plain_text(&runs);
        let normal = self.text;
        let scale = match level {
            1 => 1.4,
            2 => 1.2,
            _ => 1.0,
        };
        self.text.font = self.vary(normal.font, Some(true), None, None);
        self.text.size *= scale;

        // Give even a first-page heading its own style scope, so local
        // size and alignment changes don't become the page defaults.
        let start = self.blocks.len();
        self.blocks.push(Block::Bookmark { level, title });
        let mut content = Vec::new();
        self.render(replacement, None, &mut content);
        self.text = normal;
        if self.blocks.len() == start + 1 {
            let Some(Block::Bookmark { title, .. }) = self.blocks.pop() else {
                unreachable!()
            };
            self.heading(level, content, Some(title));
            return;
        }

        self.flush(&mut content);
        let mut body = self.blocks.split_off(start);
        // Heading spacing is relative to the author's size override, with
        // the default level-dependent enlargement factored out.
        let em = match &body[1] {
            Block::Style(st) => st.font_size / scale,
            _ => normal.size,
        };
        let above = em * if level == 1 { 1.8 } else { 1.44 };
        let mut heading = self.st.clone();
        heading.par_spacing = above;
        body.insert(1, Block::Style(Box::new(heading)));
        self.blocks.push(Block::Frame {
            inset: Box::new([Rel::Pt(0.); 4]),
            auto_width: false,
            above: Some(above),
            below: Some(em * 0.75),
            body,
        });
    }

    fn paint(&mut self, st: &mut TextStyle, update: impl FnOnce(&mut Paint)) {
        let mut p = st
            .paint
            .checked_sub(1)
            .map(|i| self.paints[i as usize].clone())
            .unwrap_or_default();
        update(&mut p);
        self.paints.push(p);
        st.paint = self.paints.len() as u32;
    }

    pub(super) fn fill(&mut self, st: &mut TextStyle, fill: &Value) {
        if let Value::Color(color) = fill {
            self.paint(st, |p| p.fill = *color);
        } else {
            self.diag(Severity::NotImplemented, "unsupported text paint");
        }
    }

    pub(super) fn styled(
        &mut self,
        name: &str,
        args: &[Arg],
        inline: Option<TextStyle>,
        out: &mut Vec<Inline>,
    ) {
        let mut st = inline.unwrap_or(self.text);
        let mut body = args
            .iter()
            .rev()
            .find(|a| a.name.is_none())
            .map(|a| &a.value);
        if name != "text" && args.iter().any(|a| a.name.is_some()) {
            self.diag(
                Severity::NotImplemented,
                format!("named arguments to #{name}"),
            );
            return;
        }
        match name {
            "underline" => self.paint(&mut st, |p| p.underline = true),
            "smallcaps" => self.paint(&mut st, |p| p.smallcaps = true),
            "hide" => self.paint(&mut st, |p| p.hidden = true),
            "strong" => st.font = self.vary(st.font, Some(true), None, None),
            "emph" => st.font = self.vary(st.font, None, Some(true), None),
            "text" => st = text_style(args, st, self),
            "link" => {
                let Some(Value::Str(uri)) = pos(args, 0) else {
                    self.diag(Severity::NotImplemented, "expected a URL destination");
                    return;
                };
                if !matches!(
                    uri.split_once(':'),
                    Some(("https" | "http" | "mailto" | "tel", _))
                ) || uri.chars().any(char::is_control)
                {
                    self.diag(Severity::NotImplemented, "unsupported URL scheme");
                    return;
                }
                for i in 0..self.rules.len() {
                    if self.rules[i].selector == "link" {
                        if let Expr::Set { args, .. } = self.rules[i].transform.clone() {
                            st = text_style(&args, st, self);
                        } else {
                            self.paint(&mut st, |p| p.underline = true);
                        }
                    }
                }
                self.paint(&mut st, |p| p.link = Some(uri.clone()));
                body = pos(args, 1);
                if body.is_none() {
                    let label = uri
                        .strip_prefix("mailto:")
                        .or_else(|| uri.strip_prefix("tel:"))
                        .unwrap_or(uri);
                    out.push(Inline::Text {
                        text: label.to_owned(),
                        style: st,
                    });
                    return;
                }
            }
            _ => unreachable!(),
        }
        let Some(body) = body else {
            self.diag(Severity::Error, format!("#{name} needs content"));
            return;
        };
        if name == "text" && inline.is_none() {
            // A text wrapper can style a whole list, including its markers.
            let saved = std::mem::replace(&mut self.text, st);
            self.render(body, None, out);
            self.text = saved;
        } else {
            self.render(body, Some(st), out);
        }
    }

    pub(super) fn blocks_for(&mut self, value: &Value) -> Vec<Block> {
        let outer = std::mem::take(&mut self.blocks);
        let initial = self.initial.take();
        let next_enum = self.next_enum.take();
        let mut content = Vec::new();
        self.render(value, None, &mut content);
        self.flush(&mut content);
        self.next_enum = next_enum;
        // A local set rule before the first child belongs to this frame,
        // not to the beginning of the surrounding document.
        if let Some(local) = std::mem::replace(&mut self.initial, initial) {
            if local != self.st {
                self.blocks.insert(0, Block::Style(Box::new(local)));
            }
        }
        std::mem::replace(&mut self.blocks, outer)
    }

    pub(super) fn container(&mut self, name: &str, args: &[Arg], out: &mut Vec<Inline>) {
        self.flush(out);
        let em = self.text.size;
        let length = |key| named(args, key).and_then(|v| val_pt(v, em));
        let supported: &[&str] = match name {
            "line" => &["length", "stroke"],
            "block" => &["above", "below", "inset", "spacing"],
            "place" => &["dx", "dy"],
            "pad" => &["left", "right", "top", "bottom", "x", "y", "rest"],
            "heading" => &["level"],
            _ => &[],
        };
        for a in args {
            if let Some(key) = a.name.as_deref() {
                if name == "block" && key == "width" && a.value == Value::Percent(1.) {
                    continue;
                }
                if !supported.contains(&key) {
                    self.diag(
                        Severity::NotImplemented,
                        format!("#{name} argument '{key}'"),
                    );
                }
            }
        }
        if name == "line" {
            let width = match named(args, "length") {
                Some(Value::Percent(p)) => ColSpec::Fr(*p),
                Some(Value::Length(l)) => ColSpec::Fixed(l.pt(em)),
                None => ColSpec::Fixed(30.),
                _ => {
                    self.diag(Severity::NotImplemented, "unsupported line length");
                    return;
                }
            };
            let style = match named(args, "stroke") {
                None => Some((1., [0; 3])),
                Some(Value::Length(l)) => Some((l.pt(em), [0; 3])),
                Some(Value::Stroke(l, color)) => Some((l.pt(em), *color)),
                Some(Value::Color(color)) => Some((1., *color)),
                _ => None,
            };
            let Some((stroke, color)) = style else {
                self.diag(Severity::NotImplemented, "unsupported line stroke");
                return;
            };
            self.blocks.push(Block::Line {
                length: width,
                stroke,
                color,
            });
            return;
        }
        let Some(value) = args
            .iter()
            .rev()
            .find(|a| a.name.is_none())
            .map(|a| &a.value)
        else {
            self.diag(Severity::Error, format!("missing body for #{name}"));
            return;
        };
        let (align, vertical) = match pos(args, 0) {
            Some(Value::Alignment(h, v)) => (h.unwrap_or(HAlign::Left), *v),
            _ if name == "align" => {
                self.diag(Severity::Error, "#align expects an alignment");
                return;
            }
            _ => (HAlign::Left, None),
        };
        if name == "heading" {
            let level = match named(args, "level") {
                Some(Value::Int(n)) => (*n).clamp(1, 6) as u8,
                _ => 1,
            };
            self.node(
                &Node::Heading {
                    level,
                    body: vec![Node::Expr(Expr::Lit(value.clone()))],
                },
                out,
            );
            return;
        }
        let mut body = self.blocks_for(value);
        match name {
            "align" => {
                for b in &mut body {
                    match b {
                        Block::Paragraph { align: a, .. }
                        | Block::Heading { align: a, .. }
                        | Block::Grid { align: a, .. } => *a = align,
                        Block::VSpace(_) | Block::WeakSpace(_) | Block::Style(_) => (),
                        _ => self.diag(Severity::NotImplemented, "unsupported block alignment"),
                    }
                }
                if matches!(vertical, Some(VAlign::Bottom | VAlign::Horizon)) {
                    self.blocks.push(Block::VFraction(1.));
                }
                self.blocks.extend(body);
                if vertical == Some(VAlign::Horizon) {
                    self.blocks.push(Block::VFraction(1.));
                }
            }
            "place" => self.blocks.push(Block::Place {
                align,
                vertical,
                dx: length("dx").unwrap_or(0.),
                dy: length("dy").unwrap_or(0.),
                body,
            }),
            _ => {
                let pad = if name == "pad" { args } else { &[] };
                let inset = self.insets(pad, named(args, "inset"), em);
                self.blocks.push(Block::Frame {
                    inset: Box::new(inset),
                    auto_width: name == "block" && named(args, "width").is_none(),
                    above: length("above").or(length("spacing")),
                    below: length("below").or(length("spacing")),
                    body,
                });
            }
        }
    }

    fn insets(&mut self, pad: &[Arg], value: Option<&Value>, em: f64) -> [Rel; 4] {
        let mut inset = [Rel::Pt(0.); 4];
        let mut set = |key: &str, v: &Value| {
            let Some(p) = relative(v, em) else {
                self.diag(Severity::NotImplemented, "unsupported inset");
                return;
            };
            if matches!(p, Rel::Ratio(_)) && !matches!(key, "x" | "left" | "right") {
                self.diag(Severity::NotImplemented, "vertical percentage inset");
                return;
            }
            match key {
                "left" => inset[3] = p,
                "right" => inset[1] = p,
                "top" => inset[0] = p,
                "bottom" => inset[2] = p,
                "x" => {
                    inset[1] = p;
                    inset[3] = p;
                }
                "y" => {
                    inset[0] = p;
                    inset[2] = p;
                }
                "rest" => inset = [p; 4],
                _ => self.diag(Severity::NotImplemented, format!("unknown inset '{key}'")),
            }
        };
        match value {
            Some(Value::Dict(pairs)) => {
                for (k, v) in pairs {
                    set(k, v);
                }
            }
            Some(v) => set("rest", v),
            None => {
                for a in pad {
                    if let Some(k) = &a.name {
                        set(k, &a.value);
                    }
                }
            }
        }
        inset
    }
}
