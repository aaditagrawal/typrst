//! Heading counters live in the document. Numbering styles are lexical.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Settings {
    pub heading: Heading,
    pattern: Option<Rc<str>>,
    start: Option<usize>,
    reversed: bool,
    full: bool,
    layout: ListLayout,
    separator: Option<Rc<Value>>,
    hanging: Option<Length>,
}

#[derive(Clone, Default)]
pub(super) struct Heading {
    pub pattern: Option<Rc<str>>,
    pub depth: Option<u8>,
    offset: u8,
    level: Option<u8>,
    outlined: Option<bool>,
    bookmarked: Option<bool>,
}

impl Heading {
    pub fn level(&self, depth: u8) -> Option<u8> {
        self.level.or_else(|| depth.checked_add(self.offset))
    }

    pub fn bookmarked(&self) -> bool {
        self.bookmarked.or(self.outlined).unwrap_or(true)
    }

    pub fn apply<'a>(&mut self, args: &'a [Arg]) -> Result<Option<&'a Value>, String> {
        let mut body = None;
        for (i, a) in args.iter().enumerate() {
            let Some(key) = a.name.as_deref() else {
                if body.replace(&a.value).is_some() {
                    return Err("unexpected second heading body".into());
                }
                continue;
            };
            if args[..i].iter().any(|prev| prev.name == a.name) {
                return Err(format!("duplicate heading argument '{key}'"));
            }
            match (key, &a.value) {
                ("numbering", Value::Str(p)) if p.contains(['1', 'a', 'A', 'i', 'I']) => {
                    self.pattern = Some(p.as_str().into())
                }
                ("numbering", Value::None) => self.pattern = None,
                ("offset", Value::Int(n @ 0..=255)) => self.offset = *n as u8,
                ("depth", Value::Int(n @ 1..=255)) => self.depth = Some(*n as u8),
                ("level", Value::Int(n @ 1..=255)) => self.level = Some(*n as u8),
                ("level", Value::Auto) => self.level = None,
                ("outlined", Value::Bool(b)) => self.outlined = Some(*b),
                ("bookmarked", Value::Bool(b)) => self.bookmarked = Some(*b),
                ("bookmarked", Value::Auto) => self.bookmarked = None,
                _ => return Err(format!("unsupported heading argument '{key}'")),
            }
        }
        Ok(body)
    }
}

pub(super) fn format(pattern: &str, numbers: &[usize], full: bool) -> Option<String> {
    if pattern == "1." && (!full || numbers.len() == 1) {
        return Some(format!("{}.", numbers.last()?));
    }
    let mut parts = pattern.match_indices(['1', 'a', 'A', 'i', 'I']);
    let (first, mut kind) = parts.next()?;
    let mut end = first + 1;
    let mut sep = "";
    let mut out = pattern[..first].to_string();
    for (i, &number) in numbers.iter().enumerate() {
        if i > 0 {
            if let Some((index, next)) = parts.next() {
                sep = &pattern[end..index];
                kind = next;
                end = index + 1;
            } else if first + 1 == end {
                sep = &pattern[end..];
            }
            if full {
                out.push_str(sep);
            }
        }
        if !full && i + 1 != numbers.len() {
            continue;
        }
        if number == 0 && matches!(kind, "i" | "I") {
            out.push(if kind == "i" { 'n' } else { 'N' });
        } else if kind == "1" || number == 0 {
            out.push_str(&number.to_string());
        } else if matches!(kind, "a" | "A") {
            let mut n = number;
            let start = out.len();
            while n > 0 {
                n -= 1;
                out.insert(start, char::from(kind.as_bytes()[0] + (n % 26) as u8));
                n /= 26;
            }
        } else {
            if number >= 4000 {
                return None;
            }
            let mut n = number;
            let start = out.len();
            for (value, roman) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= value {
                    n -= value;
                    out.push_str(roman);
                }
            }
            if kind == "i" {
                out[start..].make_ascii_lowercase();
            }
        }
    }
    if let Some((last, _)) = parts.next_back() {
        end = last + 1;
    }
    out.push_str(&pattern[end..]);
    Some(out)
}

impl PageExtras {
    pub fn page_number(&self, current: usize, total: usize) -> Result<Option<Inline>, String> {
        let Some((pattern, style)) = &self.numbering else {
            return Ok(None);
        };
        let slots = pattern.matches(['1', 'a', 'A', 'i', 'I']).count();
        let numbers = [current, total];
        let text = numbers
            .get(..slots)
            .and_then(|ns| format(pattern, ns, true))
            .ok_or_else(|| format!("unsupported page numbering pattern '{pattern}'"))?;
        Ok(Some(Inline::Text {
            text,
            style: *style,
        }))
    }
}

impl LineNumbers {
    pub fn label(&self, n: usize) -> Option<String> {
        format(self.pattern.as_deref()?, &[n], true)
    }
}

impl Ev<'_, '_> {
    pub(super) fn set_line_numbers(&mut self, args: &[Arg]) {
        let mut config = self
            .st
            .line_numbers
            .as_deref()
            .cloned()
            .unwrap_or(LineNumbers {
                pattern: None,
                style: self.text,
                per_page: false,
                right: false,
                align: None,
                clearance: None,
            });
        for arg in args {
            match (arg.name.as_deref(), &arg.value) {
                (Some("numbering"), Value::None) => config.pattern = None,
                (Some("numbering"), Value::Str(p))
                    if p.is_ascii() && format(p, &[1], true).is_some() =>
                {
                    config.pattern = Some(p.clone());
                    config.style = self.text;
                }
                (Some("numbering-scope"), Value::Str(s))
                    if matches!(s.as_str(), "page" | "document") =>
                {
                    config.per_page = s == "page"
                }
                (Some("number-align"), Value::Alignment(Some(x), None)) => {
                    config.align = Some(x.resolve())
                }
                (Some("number-align"), Value::Auto) => config.align = None,
                (Some("number-margin"), Value::Alignment(Some(x), None))
                    if x.resolve() != HAlign::Center =>
                {
                    config.right = x.resolve() == HAlign::Right
                }
                (Some("number-clearance"), Value::Length(l)) => config.clearance = Some(*l),
                (Some("number-clearance"), Value::Auto) => config.clearance = None,
                _ => self.diag(Severity::NotImplemented, "unsupported par.line setting"),
            }
        }
        if config.pattern.is_some()
            && self.cur_fam.is_none()
            && config.style.font == FontId::Regular
        {
            let family = self.fam_index("Libertinus Serif");
            if let Some(font) = self.try_face(family, false, false, false) {
                config.style.font = font;
            }
        }
        self.st.line_numbers = Some(Rc::new(config));
    }

    pub(super) fn set_numbering(&mut self, target: &str, arg: &Arg) {
        let s = &mut self.numbering;
        match (target, arg.name.as_deref(), &arg.value) {
            ("enum", Some("numbering"), Value::Str(p)) => s.pattern = Some(p.as_str().into()),
            ("enum", Some("start"), Value::Int(n)) if *n >= 0 => s.start = Some(*n as usize),
            ("enum", Some("reversed"), Value::Bool(b)) => s.reversed = *b,
            ("enum", Some("full"), Value::Bool(b)) => s.full = *b,
            ("enum", Some("indent"), Value::Length(l)) => s.layout.indent = Some(*l),
            ("enum", Some("body-indent"), Value::Length(l)) => s.layout.body_indent = Some(*l),
            ("enum", Some("spacing"), Value::Length(l)) => s.layout.spacing = Some(*l),
            ("terms", Some("separator"), v) => s.separator = Some(Rc::new(v.clone())),
            ("terms", Some("hanging-indent"), Value::Length(l)) => s.hanging = Some(*l),
            _ => self.diag(
                Severity::NotImplemented,
                format!("unsupported {target} argument"),
            ),
        }
    }

    pub(super) fn list(&mut self, node: &Node) {
        let mut items = Vec::new();
        let layout = match node {
            Node::Terms(pairs) => {
                let hanging = self.numbering.hanging.unwrap_or(Length::Em(2.));
                let style = self.text;
                let bold = self.vary(style.font, Some(true), None, None);
                for (term, description) in pairs {
                    let content = self.collect_inlines(|ev, content| {
                        // Only the first line backs out of the hanging indent.
                        content.push(Inline::HSpace(-hanging.pt(style.size)));
                        inlines(term, with_font(style, bold), content, ev);
                        if let Some(sep) = ev.numbering.separator.clone() {
                            ev.render(&sep, Some(style), content);
                        } else {
                            content.push(Inline::HSpace(0.6 * style.size));
                        }
                        inlines(description, style, content, ev);
                    });
                    items.push(ListItem {
                        marker: String::new(),
                        content,
                        style,
                        depth: 0,
                    });
                }
                ListLayout {
                    body_indent: Some(hanging),
                    ..ListLayout::default()
                }
            }
            _ => {
                self.list_items(node, 0, &mut Vec::new(), &mut items);
                if matches!(node, Node::List { ordered: false, .. }) {
                    self.list_layout
                } else {
                    self.numbering.layout
                }
            }
        };
        self.blocks.push(Block::List { items, layout });
    }

    fn list_items(
        &mut self,
        node: &Node,
        depth: usize,
        path: &mut Vec<usize>,
        dest: &mut Vec<ListItem>,
    ) {
        let (ordered, len) = match node {
            Node::List { ordered, items } => (*ordered, items.len()),
            Node::Enumerated(items) => (true, items.len()),
            _ => {
                self.diag(Severity::NotImplemented, "content following a nested list");
                return;
            }
        };
        dest.reserve(len);
        let mut next =
            self.numbering
                .start
                .unwrap_or(if self.numbering.reversed { len } else { 1 });
        // Consecutive markup items can arrive from separate loop iterations.
        if depth == 0 && ordered {
            if let Some((count, n)) = self.next_enum {
                if count == self.blocks.len() {
                    next = n;
                }
            }
        }
        for i in 0..len {
            let (explicit, item) = match node {
                Node::List { items, .. } => (None, &items[i]),
                Node::Enumerated(items) => (items[i].0, &items[i].1),
                _ => unreachable!(),
            };
            let marker = if ordered {
                let n = explicit.unwrap_or(next);
                next = if self.numbering.reversed {
                    n.saturating_sub(1)
                } else {
                    n.saturating_add(1)
                };
                path.push(n);
                let pattern = self.numbering.pattern.as_deref().unwrap_or("1.");
                let Some(s) = format(pattern, path, self.numbering.full) else {
                    self.diag(Severity::NotImplemented, "unsupported enum numbering");
                    path.pop();
                    return;
                };
                s
            } else {
                self.list_marker
                    .clone()
                    .unwrap_or_else(|| ["•", "‣", "–"][(depth - path.len()) % 3].into())
            };
            let end = item
                .iter()
                .position(|n| matches!(n, Node::List { .. } | Node::Enumerated(_) | Node::Terms(_)))
                .unwrap_or(item.len());
            let mut style = self.text;
            // Use the same metrics for a list and its enclosing template if
            // a precise default face is already in use. Don't trigger a scan.
            if style.font == FontId::Regular && self.cur_fam.is_none() {
                if let Some(font) = self
                    .fam_cache
                    .iter()
                    .find(|family| family.name == "Libertinus Serif")
                    .and_then(|family| family.slots[0].flatten())
                {
                    style.font = font;
                }
            }
            let content = self.collect_inlines(|ev, c| inlines(&item[..end], style, c, ev));
            dest.push(ListItem {
                marker,
                content,
                style,
                depth,
            });
            for child in &item[end..] {
                self.list_items(child, depth + 1, path, dest);
            }
            if ordered {
                path.pop();
            }
        }
        if depth == 0 && ordered {
            self.next_enum = Some((self.blocks.len() + 1, next));
        }
    }
}
