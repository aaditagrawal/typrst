//! Capture the margin's lexical scope at `set page`, inherit the body's
//! opening text style, and leave only page tests and numbers for layout.
use super::*;
use std::borrow::Cow;

pub(super) fn is_style(node: &Node) -> bool {
    matches!(node, Node::Expr(Expr::Set { target, .. }) if matches!(target.as_str(), "text" | "smartquote" | "par" | "page"))
}

impl Ev<'_, '_> {
    // Without counter updates, the page counter is the physical page number.
    fn current_page(&self, rhs: &Rhs) -> bool {
        let Rhs::Method {
            receiver,
            name,
            args,
        } = rhs
        else {
            return false;
        };
        args.is_empty()
            && match (name.as_str(), &**receiver) {
                ("page", Rhs::Call { name, args }) => {
                    name == "here" && args.is_empty() && !self.scope.contains_key("here")
                }
                (
                    "first",
                    Rhs::Method {
                        receiver,
                        name,
                        args,
                    },
                ) => name == "get" && args.is_empty() && self.counter(receiver, "page"),
                _ => false,
            }
    }

    pub(super) fn finish_margins(&mut self, out: &mut Vec<Inline>) {
        let Some(pending) = self.pending_margins.take() else {
            return;
        };
        let mut next = self.st.clone();
        let extras = Rc::make_mut(next.page_extras.get_or_insert_with(Rc::default));
        for (index, (value, slot)) in pending
            .iter()
            .zip([&mut extras.header, &mut extras.footer])
            .enumerate()
        {
            let Some(value) = value else { continue };
            self.in_margin = true;
            let mut branches = self.margin(value);
            self.in_margin = false;
            if index == 0 {
                // The page header inherits bottom alignment, including the
                // body of an explicitly sized shape inside the margin.
                for branch in &mut branches {
                    if let [Inline::Box(shape)] = branch.content.as_mut_slice() {
                        if let Some(body) = &mut shape.body {
                            if !body.iter().any(|b| matches!(b, Block::VFraction(_))) {
                                body.insert(0, Block::VFraction(1.));
                            }
                        }
                    }
                }
            }
            *slot = Some(branches);
        }
        self.change_style(next, out);
    }

    fn margin(&mut self, value: &Value) -> Vec<MarginBranch> {
        let Value::Bound(c) = value else {
            return vec![self.margin_branch(value, None)];
        };
        let [Node::Expr(Expr::Context(nodes))] = c.nodes.as_slice() else {
            return vec![self.margin_branch(value, None)];
        };
        let scope = std::mem::replace(&mut self.scope, c.scope.clone());
        let dir = std::mem::replace(&mut self.dir, c.dir.clone());
        let context = self.enter_context(self.text);
        let mut branches = Vec::new();
        // Style-only conditionals can run now. Only page tests need to
        // retain their branches for pagination.
        let page_test = match nodes.as_slice() {
            [Node::Expr(Expr::If { arms, els })]
                if arms
                    .first()
                    .is_some_and(|(test, _)| self.current_page(&test.lhs)) =>
            {
                Some((arms, els))
            }
            _ => None,
        };
        if let Some((arms, els)) = page_test {
            for (test, body) in arms {
                if test.negated
                    || !self.current_page(&test.lhs)
                    || matches!(test.op, CmpOp::Truthy | CmpOp::And | CmpOp::Or)
                {
                    self.diag(
                        Severity::NotImplemented,
                        "expected a comparison with the current page number",
                    );
                    break;
                }
                let Some(Value::Int(n)) = self.rhs_val(&test.rhs) else {
                    self.diag(Severity::NotImplemented, "expected an integer page number");
                    break;
                };
                branches
                    .push(self.margin_branch(&Value::Content(body.clone()), Some((test.op, n))));
            }
            if let Some(body) = els {
                branches.push(self.margin_branch(&Value::Content(body.clone()), None));
            }
        } else {
            branches.push(self.margin_branch(&Value::Content(nodes.clone()), None));
        }
        self.context = context;
        self.scope = scope;
        self.dir = dir;
        branches
    }

    fn margin_branch(&mut self, value: &Value, condition: Option<(CmpOp, i64)>) -> MarginBranch {
        let mut blocks = self.blocks_for(value);
        blocks.retain(|block| !matches!(block, Block::Style(_)));
        let (align, content) = match (blocks.pop(), blocks.is_empty()) {
            (Some(Block::Paragraph { content, align }), true) => (align, content),
            (Some(Block::Shape(shape)), true) => (shape.align, vec![Inline::Box(shape)]),
            (None, _) => (HAlign::Left, vec![]),
            _ => {
                self.diag(
                    Severity::NotImplemented,
                    "expected one paragraph in page margin",
                );
                (HAlign::Left, vec![])
            }
        };
        MarginBranch {
            condition,
            align,
            content,
        }
    }

    pub(super) fn margin_counter(&mut self, rhs: &Rhs, style: TextStyle) -> Option<PageNumber> {
        if self.current_page(rhs) {
            return Some(PageNumber {
                pattern: "1".into(),
                both: false,
                style,
            });
        }
        let Rhs::Method {
            receiver,
            name,
            args,
        } = rhs
        else {
            return None;
        };
        if name != "display" || !self.counter(receiver, "page") {
            return None;
        }
        let args = self.arguments(args)?;
        let mut pattern = None;
        let mut both = false;
        for arg in args {
            match (arg.name.as_deref(), arg.value) {
                (None, Value::Str(s)) if pattern.is_none() => pattern = Some(s),
                (Some("both"), Value::Bool(b)) => both = b,
                _ => return None,
            }
        }
        let pattern = pattern
            .or_else(|| {
                self.st
                    .page_extras
                    .as_ref()?
                    .numbering
                    .as_ref()
                    .map(|n| n.0.clone())
            })
            .unwrap_or_else(|| "1.1".into());
        Some(PageNumber {
            pattern,
            both,
            style,
        })
    }
}

impl MarginBranch {
    pub fn runs(&self, current: usize, total: usize) -> Result<Cow<'_, [Inline]>, String> {
        let mut content = Cow::Borrowed(self.content.as_slice());
        for (i, item) in self.content.iter().enumerate() {
            if let Inline::PageNumber(counter) = item {
                let PageNumber {
                    pattern,
                    both,
                    style,
                } = counter.as_ref();
                let numbers = [current, total];
                let text = numbering::format(pattern, &numbers[..if *both { 2 } else { 1 }], true)
                    .ok_or_else(|| format!("unsupported page numbering pattern '{pattern}'"))?;
                content.to_mut()[i] = Inline::Text {
                    text,
                    style: *style,
                };
            }
        }
        Ok(content)
    }
}
