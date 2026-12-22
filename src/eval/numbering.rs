//! Heading counters live in the document. Numbering styles are lexical.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Settings {
    pub heading: Option<Rc<str>>,
    pub offset: u8,
    pattern: Option<Rc<str>>,
    start: Option<usize>,
    reversed: bool,
    full: bool,
    layout: ListLayout,
    separator: Option<Rc<Value>>,
    hanging: Option<Length>,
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
        if kind == "1" || number == 0 {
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

impl Ev<'_, '_> {
    pub(super) fn set_numbering(&mut self, target: &str, arg: &Arg) {
        let s = &mut self.numbering;
        match (target, arg.name.as_deref(), &arg.value) {
            ("heading", Some("numbering"), Value::Str(p)) => s.heading = Some(p.as_str().into()),
            ("heading", Some("numbering"), Value::None) => s.heading = None,
            ("heading", Some("offset"), Value::Int(n)) if (0..=249).contains(n) => {
                s.offset = *n as u8
            }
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
                    // Only the first line backs out of the hanging indent.
                    let mut content = vec![Inline::HSpace(-hanging.pt(style.size))];
                    inlines(term, with_font(style, bold), &mut content, self);
                    if let Some(sep) = self.numbering.separator.clone() {
                        self.render(&sep, Some(style), &mut content);
                    } else {
                        content.push(Inline::HSpace(0.6 * style.size));
                    }
                    inlines(description, style, &mut content, self);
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
            let mut content = Vec::new();
            let style = self.text;
            inlines(&item[..end], style, &mut content, self);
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
