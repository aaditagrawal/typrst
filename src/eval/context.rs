//! Contextual expressions are content, not values evaluated at `let` time.
use super::*;

impl Ev<'_, '_> {
    pub(super) fn language(&self, style: TextStyle) -> &'static str {
        style
            .paint
            .checked_sub(1)
            .and_then(|i| self.paints[i as usize].lang)
            .unwrap_or("en")
    }

    pub(super) fn set_language(&mut self, style: &mut TextStyle, value: &Value) {
        // Only Latin languages using the existing left-to-right text path.
        // In particular, don't accept an arbitrary lang as an inert tag:
        // it can change direction and require a different shaping engine.
        let lang = ["en", "de", "fr", "es"]
            .into_iter()
            .find(|code| matches!(value, Value::Str(s) if s.eq_ignore_ascii_case(code)));
        let Some(lang) = lang else {
            self.diag(Severity::NotImplemented, "unsupported text language");
            return;
        };
        if self.language(*style) != lang {
            self.paint(style, |p| p.lang = (lang != "en").then_some(lang));
        }
    }

    pub(super) fn enter_context(&mut self, style: TextStyle) -> Option<Rc<Context>> {
        self.context.replace(Rc::new(Context {
            size: style.size,
            lang: self.language(style),
            headings: self.headings.clone(),
            numbering: self.numbering.heading.pattern.clone(),
        }))
    }

    pub(super) fn counter(&self, rhs: &Rhs, target: &str) -> bool {
        let Rhs::Call { name, args } = rhs else {
            return false;
        };
        name == "counter"
            && !self.scope.contains_key("counter")
            && !self.scope.contains_key(target)
            && matches!(args.as_slice(), [Arg { name: None, value: Value::Expr(r) }]
                if matches!(&**r, Rhs::Var(v) if v == target))
    }

    pub(super) fn heading_counter(&mut self, name: &str, args: &[Arg]) -> Option<Value> {
        let args = self.arguments(args)?;
        let Some(ctx) = self.context.as_ref().filter(|_| !self.in_margin) else {
            self.diag(
                Severity::NotImplemented,
                "heading counter requires a body context",
            );
            return None;
        };
        let numbers = if ctx.headings.is_empty() {
            &[0][..]
        } else {
            &ctx.headings
        };
        let pattern = match (name, args.as_slice()) {
            ("get", []) => {
                return Some(Value::Array(
                    numbers.iter().map(|&n| Value::Int(n as i64)).collect(),
                ))
            }
            ("display", []) => ctx.numbering.as_deref().unwrap_or("1.1"),
            (
                "display",
                [Arg {
                    name: None,
                    value: Value::Str(pattern),
                }],
            ) => pattern,
            _ => {
                self.diag(
                    Severity::NotImplemented,
                    "unsupported heading counter operation",
                );
                return None;
            }
        };
        let text = numbering::format(pattern, numbers, true).ok_or("unsupported heading numbering");
        self.builtin("counter(heading).display", text)
            .map(Value::Str)
    }
}
