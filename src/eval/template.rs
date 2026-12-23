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

fn joinable(value: &Value) -> bool {
    matches!(
        value,
        Value::Str(_) | Value::Symbol(_) | Value::Bound(_) | Value::Content(_) | Value::Element(_)
    )
}

fn push_content(output: &mut Value, node: Node) {
    match output {
        Value::Content(nodes) => nodes.push(node),
        Value::None => *output = Value::Content(vec![node]),
        _ => {
            let prefix = std::mem::replace(output, Value::None);
            *output = Value::Content(vec![Node::Expr(Expr::Lit(prefix)), node]);
        }
    }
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

pub(super) fn constant(name: &str) -> Option<Value> {
    let s = match name {
        "int.min" => return Some(Value::Int(i64::MIN)),
        "int.max" => return Some(Value::Int(i64::MAX)),
        "float.inf" | "calc.inf" => return Some(Value::Float(f64::INFINITY)),
        "float.nan" => return Some(Value::Float(f64::NAN)),
        "calc.pi" => return Some(Value::Float(std::f64::consts::PI)),
        "calc.tau" => return Some(Value::Float(std::f64::consts::TAU)),
        "calc.e" => return Some(Value::Float(std::f64::consts::E)),
        // This is the Typst language target, not the typrst crate version.
        "sys.version" => return Some(Value::Version(Version(Rc::from([0, 15, 1])))),
        "ltr" | "rtl" | "ttb" | "btt" => return types::direction(name),
        "start" | "left" | "center" | "right" | "end" | "top" | "horizon" | "bottom" => {
            return types::side(name)
        }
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
                "arguments",
                "array",
                "bool",
                "bytes",
                "color",
                "content",
                "datetime",
                "dictionary",
                "direction",
                "duration",
                "float",
                "fraction",
                "function",
                "int",
                "label",
                "length",
                "ratio",
                "relative",
                "str",
                "stroke",
                "symbol",
                "type",
                "version",
            ];
            return TYPES
                .iter()
                .find(|&&ty| ty == name)
                .map(|ty| Value::Type(ty))
                .or_else(|| colors::constant(name));
        }
    };
    Some(Value::Symbol(s))
}

impl Ev<'_, '_> {
    pub(super) fn capture(&self, nodes: &[Node]) -> Value {
        self.capture_owned(nodes.to_vec())
    }

    fn capture_owned(&self, nodes: Vec<Node>) -> Value {
        Value::Bound(Rc::new(Content {
            nodes,
            scope: self.scope.clone(),
            dir: self.dir.clone(),
            context: self.context.clone(),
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

    pub(super) fn collection(&mut self, items: &[Arg], dict: bool) -> Option<Value> {
        let mut values = Vec::new();
        let mut pairs = Vec::new();
        for a in items {
            match (dict, a.name.as_deref(), self.value(&a.value)?) {
                (_, Some(".."), Value::None) => (),
                (false, Some(".."), Value::Array(v)) => values.extend(v),
                (true, Some(".."), Value::Dict(d)) => pairs.extend(d),
                (false, None, v) => values.push(v),
                (true, Some(k), v) if k != ".." => pairs.push((k.to_owned(), v)),
                _ => {
                    self.diag(Severity::Error, "cannot mix array and dictionary items");
                    return None;
                }
            }
            if values.len() + pairs.len() > collections::LIMIT {
                self.diag(Severity::Error, "collection result too large");
                return None;
            }
        }
        Some(if dict {
            collections::dictionary(pairs)
        } else {
            Value::Array(values)
        })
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
                Value::Arguments(args) => result.extend(args),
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
                let context = std::mem::replace(&mut self.context, c.context.clone());
                self.calls += 1;
                self.run_body(&c.nodes, inline, out);
                self.calls -= 1;
                self.context = context;
                self.dir = dir;
                self.scope = prev;
            }
            Value::Content(ns) => self.run_body(ns, inline, out),
            Value::Element(e) => self.render(&e.body, inline, out),
            Value::TableHeader { .. } => self.diag(
                Severity::NotImplemented,
                "table.header must be a direct argument of table",
            ),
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
            Value::Function(_)
            | Value::Expr(_)
            | Value::Stroke(..)
            | Value::Gradient(_)
            | Value::GradientStroke(..)
            | Value::CurveStep(_) => self.diag(Severity::Error, "expected displayable content"),
            _ => {
                let mut text = value_str(v);
                let mut style = inline.unwrap_or(self.text);
                if matches!(v, Value::Int(_)) && text.starts_with('-') {
                    text.replace_range(..1, "−");
                } else if matches!(
                    v,
                    Value::Array(_)
                        | Value::Bytes(_)
                        | Value::Dict(_)
                        | Value::Arguments(_)
                        | Value::Bool(_)
                        | Value::Type(_)
                        | Value::Direction(_)
                        | Value::Alignment(..)
                        | Value::Color(_)
                        | Value::Channels(..)
                        | Value::ColorSpace(_)
                        | Value::Auto
                ) {
                    style.font = FontId::Mono;
                    if matches!(
                        v,
                        Value::Type(_) | Value::Direction(_) | Value::Alignment(..)
                    ) {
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

    pub(super) fn destructure(
        &mut self,
        pattern: &Pattern,
        value: Value,
        assign: bool,
    ) -> Option<()> {
        match (pattern, value) {
            (Pattern::Bind(key) | Pattern::Sink(key), v) => {
                if key != "_" {
                    let scope = Rc::make_mut(&mut self.scope);
                    if assign {
                        let Some(slot) = scope.get_mut(key) else {
                            self.diag(Severity::Error, format!("not a local binding: {key}"));
                            return None;
                        };
                        *slot = v;
                    } else {
                        scope.local.insert(key.clone(), v);
                    }
                }
            }
            (Pattern::At { base, key, insert }, v) => {
                let key = self.value(key)?;
                let receiver = Rc::make_mut(&mut self.scope).get_mut(base);
                let result = collections::assign(receiver, key, v, *insert);
                self.builtin("assignment", result)?;
            }
            (Pattern::Destructure(ps), Value::Array(items)) => {
                let mut items = items.into_iter();
                for (i, p) in ps.iter().enumerate() {
                    let item = if matches!(p, Pattern::Sink(_)) {
                        let n = items.len().saturating_sub(ps.len() - i - 1);
                        Value::Array(items.by_ref().take(n).collect())
                    } else if let Some(v) = items.next() {
                        v
                    } else {
                        self.diag(Severity::Error, "not enough elements to destructure");
                        return None;
                    };
                    self.destructure(p, item, assign)?;
                }
                if items.len() > 0 {
                    self.diag(Severity::Error, "too many elements to destructure");
                    return None;
                }
            }
            (Pattern::Destructure(ps), Value::Dict(mut items)) => {
                let mut sink = None;
                for p in ps {
                    let (key, target) = match p {
                        Pattern::Field(k, sub) => (k, &**sub),
                        Pattern::Bind(k) if k != "_" => (k, p),
                        Pattern::Sink(_) => {
                            sink = Some(p);
                            continue;
                        }
                        _ => {
                            self.diag(Severity::Error, "expected a dictionary key");
                            return None;
                        }
                    };
                    let Some(i) = items.iter().position(|(k, _)| k == key) else {
                        self.diag(Severity::Error, format!("missing dictionary key '{key}'"));
                        return None;
                    };
                    self.destructure(target, items.remove(i).1, assign)?;
                }
                if let Some(p) = sink {
                    self.destructure(p, Value::Dict(items), assign)?;
                }
            }
            _ => {
                self.diag(Severity::Error, "value does not match binding pattern");
                return None;
            }
        }
        Some(())
    }

    /// Keep the usual positional callback path allocation-free apart from
    /// the scope. A sink reserves enough arguments for subsequent parameters.
    fn bind(&mut self, params: &[Param], args: &[Arg]) -> Option<()> {
        let mut pos = args.iter().filter(|a| a.name.is_none());
        let mut rest: Vec<_> = args.iter().filter(|a| a.name.is_some()).cloned().collect();
        let mut sink = None;
        for (i, p) in params.iter().enumerate() {
            match p {
                Param::Pos(p @ Pattern::Sink(_)) => {
                    sink = Some(p);
                    let after = params[i + 1..]
                        .iter()
                        .filter(|p| matches!(p, Param::Pos(_)))
                        .count();
                    let n = pos.clone().count().saturating_sub(after);
                    rest.extend(pos.by_ref().take(n).cloned());
                }
                Param::Pos(p) => {
                    let Some(a) = pos.next() else {
                        self.diag(Severity::Error, "missing positional argument");
                        return None;
                    };
                    self.destructure(p, a.value.clone(), false)?;
                }
                Param::Named(key, default) => {
                    let value = match rest.iter().rposition(|a| a.name.as_ref() == Some(key)) {
                        Some(i) => rest.remove(i).value,
                        None => self.value(default)?,
                    };
                    Rc::make_mut(&mut self.scope)
                        .local
                        .insert(key.clone(), value);
                }
            }
        }
        if let Some(p) = sink {
            self.destructure(p, Value::Arguments(rest), false)?;
        } else if !rest.is_empty() || pos.next().is_some() {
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
        let locals = Bindings {
            local: std::collections::HashMap::with_capacity(f.params.len()),
            outer: Some(f.scope.clone()),
            block: false,
        };
        let prev = std::mem::replace(&mut self.scope, Rc::new(locals));
        let dir = std::mem::replace(&mut self.dir, f.dir.clone());
        self.calls += 1;
        let result = self.bind(&f.params, args).and_then(|_| {
            let outer = std::mem::replace(&mut self.flow, Flow::Function);
            let value = self.rhs_val(&f.body);
            match std::mem::replace(&mut self.flow, outer) {
                Flow::Return(Some(explicit)) => Some(explicit),
                _ => value,
            }
        });
        self.calls -= 1;
        self.scope = prev;
        self.dir = dir;
        result
    }

    pub(super) fn code(&mut self, nodes: &[Node]) -> Option<Value> {
        let Some((last, before)) = nodes.split_last() else {
            return Some(Value::None);
        };
        if !before.iter().all(|n| {
            matches!(
                n,
                Node::Expr(Expr::Let { .. } | Expr::Destructure { .. } | Expr::Function { .. })
            ) || matches!(n, Node::Expr(Expr::Lit(Value::Expr(r))) if matches!(&**r, Rhs::Assign { .. }))
        }) {
            return Some(self.capture(nodes));
        }
        self.push_scope();
        for n in before {
            self.node(n, &mut Vec::new());
        }
        let result = self.statement_value(last, Self::code);
        self.pop_scope();
        result
    }

    fn statement_value(
        &mut self,
        node: &Node,
        branch: impl FnOnce(&mut Self, &[Node]) -> Option<Value>,
    ) -> Option<Value> {
        match node {
            Node::Expr(Expr::Lit(v)) => self.value(v),
            Node::Expr(Expr::Var { name }) => self.rhs_val(&Rhs::Var(name.clone())),
            Node::Expr(Expr::Bin { lhs, op, rhs }) => self.bin_val(lhs, *op, rhs),
            Node::Expr(Expr::If { arms, els }) => {
                let selected = arms
                    .iter()
                    .find(|(c, _)| self.cmp_val(c))
                    .map(|(_, branch)| branch)
                    .or(els.as_ref());
                match selected {
                    Some(nodes) => branch(self, nodes),
                    None => Some(Value::None),
                }
            }
            Node::Expr(Expr::Func {
                name,
                args,
                content,
            }) => {
                let mut args = self.arguments(args)?;
                if let Some(body) = content {
                    args.push(arg(self.capture(body)));
                }
                self.call_value(name, &args)
            }
            _ => Some(self.capture(std::slice::from_ref(node))),
        }
    }

    /// Unlike ordinary lazy content, these blocks can exit their function.
    /// Evaluate in source order, but keep output as values until `invoke`
    /// decides whether to keep it (bare return) or replace it (explicit).
    pub(super) fn flow_block(&mut self, nodes: &[Node], markup: bool) -> Option<Value> {
        self.push_scope();
        let mut output = if markup {
            Value::Content(Vec::new())
        } else {
            Value::None
        };
        let status = nodes.iter().try_for_each(|node| {
            match node {
                Node::Expr(
                    e @ (Expr::Let { .. }
                    | Expr::Destructure { .. }
                    | Expr::Function { .. }
                    | Expr::Import { .. }),
                ) => {
                    self.expr(e, None, &mut Vec::new());
                }
                Node::Expr(Expr::Set {
                    target,
                    args,
                    condition,
                }) => {
                    // Bind arguments now, but style only the retained output.
                    if condition.as_ref().is_none_or(|c| self.cmp_val(c)) {
                        push_content(
                            &mut output,
                            Node::Expr(Expr::Set {
                                target: target.clone(),
                                args: self.arguments(args)?,
                                condition: None,
                            }),
                        );
                    }
                }
                Node::Expr(Expr::For { vars, iter, body }) => {
                    self.for_each(vars, iter, |ev| {
                        let value = ev.flow_block(body, markup)?;
                        ev.join_output(&mut output, value, markup)
                    })?;
                }
                Node::Expr(Expr::Show { .. }) => push_content(&mut output, node.clone()),
                Node::Expr(_) => {
                    let value =
                        self.statement_value(node, |ev, body| ev.flow_block(body, markup))?;
                    self.join_output(&mut output, value, markup)?;
                }
                _ => push_content(&mut output, self.flow_markup(node.clone())?),
            }
            (!matches!(self.flow, Flow::Return(_))).then_some(())
        });
        let value = match output {
            Value::Content(nodes) => self.capture_owned(nodes),
            other => other,
        };
        self.pop_scope();
        if !matches!(self.flow, Flow::Return(_)) {
            status?;
        }
        Some(value)
    }

    /// Formatting and list items are not function boundaries either.
    fn flow_markup(&mut self, mut node: Node) -> Option<Node> {
        let mut bind = |body: &mut Vec<Node>| {
            if matches!(self.flow, Flow::Return(_)) {
                body.clear();
            } else {
                *body = vec![Node::Expr(Expr::Lit(self.flow_block(body, true)?))];
            }
            Some(())
        };
        match &mut node {
            Node::Strong(body) | Node::Emph(body) | Node::Heading { body, .. } => bind(body)?,
            Node::List { items, .. } => items.iter_mut().try_for_each(bind)?,
            Node::Enumerated(items) => items.iter_mut().try_for_each(|(_, body)| bind(body))?,
            Node::Terms(items) => items.iter_mut().try_for_each(|(term, desc)| {
                bind(term)?;
                bind(desc)
            })?,
            _ => (),
        }
        Some(node)
    }

    /// `none` is the identity. Keep joined content flat, in particular for
    /// loops: nesting a capture for every iteration would hit the call limit.
    fn join_output(&mut self, output: &mut Value, value: Value, markup: bool) -> Option<()> {
        match (output, value) {
            (_, Value::None) => (),
            (slot @ Value::None, v) => *slot = v,
            (Value::Str(a), Value::Str(b)) => a.push_str(&b),
            (Value::Array(a), Value::Array(b)) => a.extend(b),
            (Value::Dict(a), Value::Dict(b)) => {
                for (key, val) in b {
                    if let Some((_, old)) = a.iter_mut().find(|(k, _)| *k == key) {
                        *old = val;
                    } else {
                        a.push((key, val));
                    }
                }
            }
            (a @ (Value::Str(_) | Value::Symbol(_)), b @ (Value::Str(_) | Value::Symbol(_))) => {
                *a = self.arith(a, ArithOp::Add, &b)?;
            }
            (a, b) if markup || joinable(a) && joinable(&b) => {
                push_content(a, Node::Expr(Expr::Lit(b)));
            }
            (a, b) => {
                self.diag(
                    Severity::Error,
                    format!("cannot join {} with {}", kind(a), kind(&b)),
                );
                return None;
            }
        }
        Some(())
    }

    pub(super) fn call_value(&mut self, name: &str, args: &[Arg]) -> Option<Value> {
        match self.lookup(name) {
            Some(Value::Function(f)) => return self.invoke(&f.clone(), args),
            Some(Value::ColorSpace(s)) => return self.builtin(name, colors::construct(*s, args)),
            _ => (),
        }
        if let Some(op) = name.strip_prefix("calc.") {
            return self.builtin(name, calc::call(op, args));
        }
        if name == "gradient.linear" {
            return self.builtin(name, shapes::linear_gradient(args));
        }
        if let Some(
            base @ ("curve" | "polygon" | "polygon.regular" | "rect" | "square" | "circle"
            | "ellipse" | "line" | "box" | "rotate" | "scale" | "move" | "skew"),
        ) = name.strip_suffix(".with")
        {
            if !self.scope.contains_key(base.split('.').next().unwrap()) {
                return Some(self.forward_builtin(base, args.to_vec()));
            }
        }
        if let Some(op) = name.strip_prefix("curve.") {
            if !self.scope.contains_key("curve") {
                return self.builtin(name, shapes::curve_step(op, args));
            }
        }
        match (name, pos(args, 0)) {
            ("math.mat", _) => return self.builtin(name, crate::math::from_args(args)),
            ("table.header", _) if !self.scope.contains_key("table") => {
                return self.table_header(args);
            }
            ("arguments", _) => return Some(Value::Arguments(args.to_vec())),
            ("type", Some(v)) if args.len() == 1 => return Some(Value::Type(kind(v))),
            ("label", Some(Value::Str(s))) if args.len() == 1 => {
                return Some(Value::Label(s.clone()))
            }
            ("int", _) => return self.builtin(name, calc::construct_int(args)),
            ("version", _) => return self.builtin(name, types::version(args)),
            ("array", Some(Value::Version(v))) if args.len() == 1 => {
                return Some(Value::Array(
                    v.0.iter().map(|&n| Value::Int(n.into())).collect(),
                ))
            }
            ("float" | "bytes" | "array" | "str", _) => {
                return self.builtin(name, binary::construct(name, args))
            }
            ("datetime" | "datetime.today" | "duration", _) => {
                return self.builtin(name, calendar::call(name, args))
            }
            ("upper", Some(Value::Str(s))) => return Some(Value::Str(s.to_uppercase())),
            ("lower", Some(Value::Str(s))) => return Some(Value::Str(s.to_lowercase())),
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
            ("range", _) => return self.builtin(name, collections::range(args)),
            ("lorem", Some(Value::Int(n))) if args.len() == 1 && (0..=1_000_000).contains(n) => {
                return Some(Value::Str(lorem::generate(*n as usize)));
            }
            ("numbering", Some(Value::Function(f))) if args.iter().all(|a| a.name.is_none()) => {
                return self.invoke(f, &args[1..]);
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
                | "super" | "sub" | "overline" | "strike" | "highlight" | "title" | "block"
                | "line" | "place" | "curve" | "polygon" | "polygon.regular" | "rect" | "square"
                | "ellipse" | "rotate" | "scale" | "skew" | "circle" | "box" | "move" | "align"
                | "pad" | "grid" | "table" | "stack" | "list" | "enum" | "h" | "v" | "hide"
                | "linebreak" | "parbreak" | "pagebreak" | "heading" | "include" | "repeat"
                | "smartquote",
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
        if let Some(space) = colors::space(name) {
            if self.resolve_var(name) == Some(Value::ColorSpace(space)) {
                return self.builtin(name, colors::construct(space, args));
            }
        }
        if let Some((base, method)) = name.rsplit_once('.') {
            if matches!(method, "insert" | "pop") && self.scope.contains_key(base) {
                let receiver = Rc::make_mut(&mut self.scope).get_mut(base);
                let result = match (method, args) {
                    ("insert", [k, v])
                        if k.name.is_none()
                            && v.name.is_none()
                            && matches!(receiver, Some(Value::Dict(_))) =>
                    {
                        collections::assign(receiver, k.value.clone(), v.value.clone(), true)
                    }
                    ("pop", []) => match receiver {
                        Some(Value::Array(v)) => v.pop().ok_or("array is empty"),
                        _ => Err("expected array"),
                    },
                    _ => Err("unsupported mutating method or arguments"),
                };
                return self.builtin(method, result);
            }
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

    pub(super) fn builtin<T>(&mut self, name: &str, result: Result<T, &'static str>) -> Option<T> {
        result
            .map_err(|err| self.diag(Severity::NotImplemented, format!("{name}: {err}")))
            .ok()
    }

    fn charge_callback(&mut self, used: &mut usize, v: &Value) -> Option<()> {
        if !collections::charge(used, v) {
            self.diag(
                Severity::Error,
                "collection result too large or deeply nested",
            );
            return None;
        }
        Some(())
    }

    pub(super) fn method(&mut self, receiver: Value, method: &str, args: &[Arg]) -> Option<Value> {
        match (receiver, method, pos(args, 0)) {
            (Value::Length(length), "to-absolute", _) if args.is_empty() => {
                let Some(ctx) = self.context.as_ref() else {
                    self.diag(Severity::Error, "to-absolute requires a context");
                    return None;
                };
                let p = length.pt(ctx.size);
                if !p.is_finite() {
                    self.diag(Severity::NotImplemented, "non-finite absolute length");
                    return None;
                }
                Some(Value::Length(Length::Pt(p)))
            }
            (v @ (Value::Type("float") | Value::Float(_)), _, _)
            | (v @ (Value::Type("int") | Value::Int(_)), "to-bytes" | "from-bytes", _) => {
                self.builtin(method, binary::method(v, method, args))
            }
            (Value::Type("color"), _, _) => {
                self.builtin(method, colors::method(None, method, args))
            }
            (v @ (Value::Color(_) | Value::Channels(..)), _, _) => {
                self.builtin(method, colors::method(Some(&v), method, args))
            }
            (Value::Type("int"), _, _) => {
                self.builtin(method, calc::int_method(None, method, args))
            }
            (
                Value::Type(ty @ ("str" | "array" | "dictionary" | "arguments" | "length")),
                _,
                Some(v),
            ) if kind(v) == ty && args[0].name.is_none() => {
                self.method(v.clone(), method, &args[1..])
            }
            (Value::Int(n), _, _) => self.builtin(method, calc::int_method(Some(n), method, args)),
            (Value::Array(v), "fold" | "reduce", _) => {
                let mut iter = v.into_iter();
                let (init, f) = match (method, pos(args, 0), pos(args, 1)) {
                    ("fold", Some(init), Some(Value::Function(f))) if args.len() == 2 => {
                        (init.clone(), f)
                    }
                    ("reduce", Some(Value::Function(f)), _) if args.len() == 1 => {
                        let Some(first) = iter.next() else {
                            return Some(Value::None);
                        };
                        (first, f)
                    }
                    _ => {
                        self.diag(Severity::Error, format!("invalid {method} arguments"));
                        return None;
                    }
                };
                let mut used = 0;
                iter.try_fold(init, |acc, item| {
                    let next = self.invoke(f, &[arg(acc), arg(item)])?;
                    self.charge_callback(&mut used, &next)?;
                    Some(next)
                })
            }
            (Value::Array(v), "sorted" | "dedup", _) => self.order_array(v, method, args),
            (
                receiver @ (Value::Arguments(_) | Value::Dict(_)),
                "map" | "filter",
                Some(Value::Function(f)),
            ) if args.len() == 1 => {
                let dict = matches!(receiver, Value::Dict(_));
                let entries = match receiver {
                    Value::Dict(d) => d
                        .into_iter()
                        .map(|(k, value)| Arg {
                            name: Some(k),
                            value,
                        })
                        .collect(),
                    Value::Arguments(a) => a,
                    _ => unreachable!(),
                };
                let mut out = Vec::with_capacity(entries.len());
                let mut used = 0;
                for mut entry in entries {
                    let result = self.invoke(f, &[arg(entry.value.clone())])?;
                    if method == "map" {
                        self.charge_callback(&mut used, &result)?;
                        entry.value = result;
                    } else if let Value::Bool(keep) = result {
                        if !keep {
                            continue;
                        }
                    } else {
                        self.diag(Severity::Error, "predicate must return a boolean");
                        return None;
                    }
                    out.push(entry);
                }
                Some(if dict {
                    Value::Dict(
                        out.into_iter()
                            .map(|a| (a.name.unwrap(), a.value))
                            .collect(),
                    )
                } else {
                    Value::Arguments(out)
                })
            }
            (Value::Array(v), "map", Some(Value::Type(name))) if args.len() == 1 => v
                .into_iter()
                .map(|item| self.call_value(name, &[arg(item)]))
                .collect::<Option<_>>()
                .map(Value::Array),
            (v @ (Value::Date(_) | Value::Duration(_)), _, _) => {
                self.builtin(method, calendar::method(&v, method, args))
            }
            (
                v @ (Value::Type("direction" | "alignment" | "version")
                | Value::Direction(_)
                | Value::Alignment(..)
                | Value::Version(_)),
                _,
                _,
            ) => self.builtin(method, types::method(&v, method, args)),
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
            (Value::Array(v), "join", sep)
                if args.len()
                    == usize::from(sep.is_some()) + usize::from(named(args, "last").is_some()) =>
            {
                if v.len() < 2 {
                    return Some(v.into_iter().next().unwrap_or(Value::None));
                }
                let last = named(args, "last").or(sep);
                let end = v.len() - 1;
                let separator = |i| if i == end { last } else { sep };
                if matches!(sep, None | Some(Value::None | Value::Str(_)))
                    && matches!(last, None | Some(Value::None | Value::Str(_)))
                    && v.iter().all(|item| matches!(item, Value::Str(_)))
                {
                    let mut text = String::new();
                    for (index, item) in v.into_iter().enumerate() {
                        if index > 0 {
                            if let Some(Value::Str(s)) = separator(index) {
                                text.push_str(s);
                            }
                        }
                        if let Value::Str(s) = item {
                            text.push_str(&s);
                        }
                    }
                    return Some(Value::Str(text));
                }
                if matches!(sep, Some(Value::Bytes(_)))
                    || matches!(last, Some(Value::Bytes(_)))
                    || v.iter().any(|item| matches!(item, Value::Bytes(_)))
                {
                    return self.builtin(method, binary::join(&v, separator));
                }
                let mut ns = Vec::new();
                for (i, item) in v.into_iter().enumerate() {
                    if i > 0 {
                        if let Some(sep) = separator(i) {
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
                let mut used = 0;
                for (i, item) in v.into_iter().enumerate() {
                    let result = self.invoke(f, &[arg(item.clone())])?;
                    if method == "map" {
                        self.charge_callback(&mut used, &result)?;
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

    fn order_array(&mut self, v: Vec<Value>, method: &str, args: &[Arg]) -> Option<Value> {
        let (mut key, mut by) = (None, None);
        for a in args {
            match (a.name.as_deref(), &a.value) {
                (Some("key"), f @ (Value::Function(_) | Value::Type(_))) if key.is_none() => {
                    key = Some(f)
                }
                (Some("by"), Value::Function(f)) if method == "sorted" && by.is_none() => {
                    by = Some(f)
                }
                _ => {
                    self.diag(Severity::Error, format!("invalid {method} arguments"));
                    return None;
                }
            }
        }
        let keys = if let Some(key) = key {
            let mut keys = Vec::with_capacity(v.len());
            let mut used = 0;
            for item in &v {
                let k = match key {
                    Value::Function(f) => self.invoke(f, &[arg(item.clone())])?,
                    Value::Type(name) => self.call_value(name, &[arg(item.clone())])?,
                    _ => unreachable!(),
                };
                self.charge_callback(&mut used, &k)?;
                keys.push(k);
            }
            Some(keys)
        } else {
            None
        };
        if method == "dedup" {
            return self.builtin(method, collections::dedup(v, keys.as_deref()));
        }
        collections::sorted(v, keys.as_deref(), |l, r| {
            if let Some(f) = by {
                if let Value::Bool(b) = self.invoke(f, &[arg(l.clone()), arg(r.clone())])? {
                    return Some(b);
                }
                self.diag(Severity::Error, "sort comparator must return a boolean");
            } else if let Some(ord) = self.order(l, r) {
                return Some(ord.is_le());
            } else {
                self.diag(Severity::Error, "incomparable sort keys");
            }
            None
        })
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
                || selector == "heading" && target == "align"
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
        let settings = self
            .heading_call
            .as_ref()
            .unwrap_or(&self.numbering.heading);
        let effective = level.and_then(|depth| settings.level(depth));
        let matches = |r: &Rule| r.selector == key && (r.level.is_none() || r.level == effective);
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
            Expr::Set { target, args, .. } if target == "align" => match pos(args, 0) {
                Some(Value::Alignment(Some(h), None)) if args.len() == 1 && inline.is_none() => {
                    self.flush(out);
                    let prev = std::mem::replace(&mut self.align, h.resolve());
                    self.node(n, out);
                    self.align = prev;
                }
                _ => self.diag(Severity::NotImplemented, "unsupported heading alignment"),
            },
            Expr::Set { args, .. } => {
                let mut base = inline.unwrap_or(self.text);
                // Apply the built-in heading enlargement exactly once, before
                // any author rules, including a relative `set text(size: ..)`.
                let styled = self.heading_styled;
                if let Some(level) = effective {
                    if !styled {
                        base.size *= heading_scale(level);
                        self.heading_styled = true;
                    }
                }
                let st = text_style(args, base, self);
                if inline.is_some() {
                    inlines(std::slice::from_ref(n), st, out, self);
                } else {
                    let prev = std::mem::replace(&mut self.text, st);
                    self.node(n, out);
                    self.text = prev;
                }
                self.heading_styled = styled;
            }
            Expr::Lit(Value::Function(f)) => {
                let element = Value::Element(Rc::new(Element {
                    body: self.capture(body),
                    level: effective.map(|l| Value::Int(l as i64)),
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
                    Some(Value::Alignment(Some(h), None)) if args.len() == 1 => align = h.resolve(),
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
        let content = self.collect_inlines(|ev, c| ev.render(&body, Some(st), c));
        let inset = self.insets(&[], inset.as_ref(), st.size);
        self.blocks.push(Block::Frame {
            inset: Box::new(inset),
            auto_width: true,
            above: above.map(|l| l.pt(st.size)),
            below: below.map(|l| l.pt(st.size)),
            body: vec![Block::Paragraph { content, align }],
        });
    }

    pub(super) fn call_heading(&mut self, args: &[Arg], out: &mut Vec<Inline>) {
        let mut settings = self.numbering.heading.clone();
        let body = match settings.apply(args) {
            Ok(Some(value)) if joinable(value) || matches!(value, Value::None) => value,
            Ok(_) => {
                self.diag(Severity::Error, "#heading expects a content body");
                return;
            }
            Err(err) => {
                self.diag(Severity::NotImplemented, err);
                return;
            }
        };
        // Markup supplies depth through its `=` signs; a call can inherit it.
        let level = settings.depth.unwrap_or(1);
        let prev = self.heading_call.replace(settings);
        self.node(
            &Node::Heading {
                level,
                body: vec![Node::Expr(Expr::Lit(body.clone()))],
            },
            out,
        );
        self.heading_call = prev;
    }

    fn show_heading(&mut self, depth: u8, original: &[Node], replacement: &Value) {
        let Some(mut h) = self.heading_runs(depth, |ev, st, c| inlines(original, st, c, ev)) else {
            return;
        };
        let (level, style) = (h.level, h.style);
        let title = h.title.take();
        let normal = std::mem::replace(&mut self.text, style);
        let scale = heading_scale(level);
        self.text.font = self.vary(normal.font, Some(true), None, None);

        // Give even a first-page heading its own style scope, so local
        // size and alignment changes don't become the page defaults.
        let start = self.blocks.len();
        self.blocks.push(Block::Bookmark { level, title });
        let mut content = self.collect_inlines(|ev, c| ev.render(replacement, None, c));
        self.text = normal;
        if self.blocks.len() == start + 1 {
            let Some(Block::Bookmark { title, .. }) = self.blocks.pop() else {
                unreachable!()
            };
            h.content = content;
            h.title = title;
            self.heading(h);
            return;
        }

        self.flush(&mut content);
        let mut body = self.blocks.split_off(start);
        // Heading spacing is relative to the author's size override, with
        // the default level-dependent enlargement factored out.
        let em = match &body[1] {
            Block::Style(st) => st.font_size / scale,
            _ => style.size / scale,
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

    pub(super) fn paint(&mut self, st: &mut TextStyle, update: impl FnOnce(&mut Paint)) {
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
        match colors::paint(fill) {
            Ok(color) => self.paint(st, |p| p.fill = color),
            Err(err) => self.diag(Severity::NotImplemented, err),
        }
    }

    pub(super) fn shift_style(&mut self, name: &str, args: &[Arg]) -> Option<Shift> {
        let superscript = name == "super";
        let mut shift = self
            .shift_sets
            .iter()
            .rev()
            .find(|s| s.superscript == superscript)
            .copied()
            .unwrap_or(Shift {
                superscript,
                typographic: true,
                baseline: None,
                size: None,
            });
        for (i, arg) in args.iter().enumerate() {
            let Some(k) = arg.name.as_deref() else {
                continue;
            };
            if named(&args[..i], k).is_some() {
                self.diag(Severity::Error, format!("duplicate {name} argument '{k}'"));
                return None;
            }
            match (k, &arg.value) {
                ("typographic", Value::Bool(b)) => shift.typographic = *b,
                ("baseline", Value::Auto) => shift.baseline = None,
                ("size", Value::Auto) => shift.size = None,
                ("baseline", Value::Length(l)) if l.pt(1.).is_finite() => shift.baseline = Some(*l),
                ("size", Value::Length(l)) if l.pt(1.).is_finite() && l.pt(1.) > 0. => {
                    shift.size = Some(*l)
                }
                _ => {
                    self.diag(
                        Severity::NotImplemented,
                        format!("unsupported {name} argument '{k}'"),
                    );
                    return None;
                }
            }
        }
        Some(shift)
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
        if matches!(name, "smallcaps" | "super" | "sub")
            && (pos(args, 1).is_some()
                || !body.is_some_and(|v| joinable(v) || matches!(v, Value::None)))
        {
            self.diag(
                Severity::Error,
                format!("#{name} expects one content argument"),
            );
            return;
        }
        if !matches!(name, "text" | "smallcaps" | "super" | "sub")
            && args.iter().any(|a| a.name.is_some())
        {
            self.diag(
                Severity::NotImplemented,
                format!("named arguments to #{name}"),
            );
            return;
        }
        match name {
            "smallcaps" => {
                let caps = match (args.len(), named(args, "all")) {
                    (1, None) | (2, Some(Value::Bool(false))) => SmallCaps::Lowercase,
                    (2, Some(Value::Bool(true))) => SmallCaps::All,
                    _ => {
                        self.diag(Severity::NotImplemented, "unsupported smallcaps argument");
                        return;
                    }
                };
                self.paint(&mut st, |p| p.smallcaps = Some(caps));
            }
            "super" | "sub" => {
                let Some(mut shift) = self.shift_style(name, args) else {
                    return;
                };
                if !st.size.is_finite() || st.size <= 0. {
                    self.diag(Severity::Error, "script needs a positive text size");
                    return;
                }
                // Explicit lengths are relative to the wrapper's em, even
                // when a nested #text changes the rendered size.
                for length in [&mut shift.size, &mut shift.baseline].into_iter().flatten() {
                    *length = Length::Em(length.pt(st.size) / st.size);
                }
                self.paint(&mut st, |p| p.shift = Some(Rc::new(shift)));
            }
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
                        } else if let Some(style) = self
                            .decoration_sets
                            .iter()
                            .rev()
                            .find(|d| d.kind == DecoKind::Underline)
                        {
                            self.apply_decoration(&mut st, style.clone());
                        } else {
                            self.paint(&mut st, |p| p.underline = true);
                        }
                    }
                }
                self.paint(&mut st, |p| p.link = Some(uri.as_str().into()));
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
        self.collect_inlines(|ev, c| {
            ev.render(value, None, c);
            ev.flush(c);
        });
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
            "place" => &["dx", "dy"],
            "pad" => &["left", "right", "top", "bottom", "x", "y", "rest"],
            _ => &[],
        };
        for a in args {
            if let Some(key) = a.name.as_deref() {
                if matches!(a.value, Value::Float(x) if !x.is_finite()) {
                    self.diag(Severity::NotImplemented, "non-finite container argument");
                    return;
                }
                if !supported.contains(&key)
                    || (name == "place" && !matches!(a.value, Value::Length(_)))
                {
                    self.diag(
                        Severity::NotImplemented,
                        format!("#{name} argument '{key}'"),
                    );
                }
            }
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
        let (align, vertical) = if matches!(name, "align" | "place") {
            // An alignment can display in markup, but isn't a content argument.
            if !matches!(
                value,
                Value::Bound(_)
                    | Value::Content(_)
                    | Value::Element(_)
                    | Value::Str(_)
                    | Value::Symbol(_)
                    | Value::None
            ) {
                self.diag(Severity::Error, format!("#{name} expects a content body"));
                return;
            }
            match pos(args, 0) {
                Some(Value::Alignment(h, v)) if pos(args, 2).is_none() => {
                    (h.map_or(HAlign::Left, XAlign::resolve), *v)
                }
                _ if name == "place" && pos(args, 1).is_none() => (HAlign::Left, None),
                _ => {
                    self.diag(
                        Severity::Error,
                        format!("#{name} expects an alignment and body"),
                    );
                    return;
                }
            }
        } else {
            (HAlign::Left, None)
        };
        // Absolute placement depends on the ink's width and cap height. Prefer
        // the actual default face there without scanning fonts for plain prose.
        let outer = self.text.font;
        if name == "place" && self.cur_fam.is_none() && outer == FontId::Regular {
            let family = self.fam_index("Libertinus Serif");
            self.text.font = self.try_face(family, false, false, false).unwrap_or(outer);
        }
        let mut body = self.blocks_for(value);
        self.text.font = outer;
        match name {
            "align" => {
                for b in &mut body {
                    match b {
                        Block::Paragraph { align: a, .. }
                        | Block::Heading { align: a, .. }
                        | Block::Grid { align: a, .. } => *a = align,
                        Block::Shape(shape) => shape.align = align,
                        Block::Segment(line) => line.align = align,
                        Block::Curve(curve) => curve.align = align,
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
                let inset = self.insets(args, None, em);
                self.blocks.push(Block::Frame {
                    inset: Box::new(inset),
                    auto_width: false,
                    above: None,
                    below: None,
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
            if !matches!(p, Rel::Pt(_)) && !matches!(key, "x" | "left" | "right") {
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
