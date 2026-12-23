//! Decoration set rules are scoped independently for each element. Only an
//! applied decoration enters the paint table, never a set rule by itself.
use super::*;

impl Ev<'_, '_> {
    pub(super) fn set_decoration(&mut self, name: &str, args: &[Arg]) {
        if template::pos(args, 0).is_some() {
            self.diag(
                Severity::Error,
                format!("set {name} expects named arguments"),
            );
        } else if let Some(style) = self.decoration(name, args) {
            self.decoration_sets.push(style);
        }
    }

    pub(super) fn decorate(
        &mut self,
        name: &str,
        args: &[Arg],
        mut st: TextStyle,
        out: &mut Vec<Inline>,
    ) {
        let body = match (template::pos(args, 0), template::pos(args, 1)) {
            (
                Some(
                    v @ (Value::Bound(_)
                    | Value::Content(_)
                    | Value::Str(_)
                    | Value::Symbol(_)
                    | Value::Element(_)
                    | Value::None),
                ),
                None,
            ) => v,
            _ => {
                self.diag(
                    Severity::Error,
                    format!("#{name} expects one content argument"),
                );
                return;
            }
        };
        if let Some(style) = self.decoration(name, args) {
            self.apply_decoration(&mut st, style);
            self.render(body, Some(st), out);
        }
    }

    pub(super) fn apply_decoration(&mut self, st: &mut TextStyle, mut style: Decoration) {
        style.em = st.size;
        self.paint(st, |p| {
            style.outer = p.decoration.take();
            p.decoration = Some(Rc::new(style));
        });
    }

    fn decoration(&mut self, name: &str, args: &[Arg]) -> Option<Decoration> {
        let kind = match name {
            "underline" => DecoKind::Underline,
            "overline" => DecoKind::Overline,
            "strike" => DecoKind::Strike,
            "highlight" => DecoKind::Highlight,
            _ => unreachable!(),
        };
        let highlight = kind == DecoKind::Highlight;
        let can_evade = matches!(kind, DecoKind::Underline | DecoKind::Overline);
        let mut style = self
            .decoration_sets
            .iter()
            .rev()
            .find(|d| d.kind == kind)
            .cloned()
            .unwrap_or(Decoration {
                outer: None,
                kind,
                em: self.text.size,
                extent: Length::Pt(0.),
                thickness: None,
                color: None,
                offset: None,
                background: highlight,
                evade: can_evade,
                fill: HighlightFill::Default,
                top: HighlightEdge::Ascender,
                bottom: HighlightEdge::Descender,
                radius: Length::Pt(0.),
            });
        for (i, arg) in args.iter().enumerate() {
            let Some(key) = arg.name.as_deref() else {
                continue;
            };
            if args[..i].iter().any(|a| a.name == arg.name) {
                self.diag(
                    Severity::Error,
                    format!("duplicate {name} argument '{key}'"),
                );
                return None;
            }
            match (key, &arg.value) {
                ("extent", Value::Length(l)) => style.extent = *l,
                // Width and color fold independently over earlier strokes.
                ("stroke", v @ (Value::Color(_) | Value::Channels(..))) => {
                    style.color = Some(self.builtin("stroke", colors::paint(v))?);
                }
                ("stroke", Value::Length(l)) if l.pt(1.) > 0. => style.thickness = Some(*l),
                ("stroke", Value::Stroke(l, c)) if l.pt(1.) > 0. => {
                    style.thickness = Some(*l);
                    style.color = Some(*c);
                }
                ("stroke", Value::Auto) if !highlight => {
                    style.thickness = None;
                    style.color = None;
                }
                ("stroke", Value::None) if highlight => {
                    style.thickness = None;
                    style.color = None;
                }
                ("offset", Value::Auto) if !highlight => style.offset = None,
                ("offset", Value::Length(l)) if !highlight => style.offset = Some(*l),
                ("background", Value::Bool(b)) if !highlight => style.background = *b,
                ("evade", Value::Bool(b)) if can_evade => style.evade = *b,
                ("fill", Value::None) if highlight => style.fill = HighlightFill::None,
                ("fill", v) if highlight => {
                    style.fill = HighlightFill::Color(self.builtin("fill", colors::paint(v))?);
                }
                ("radius", Value::Length(l)) if highlight && l.pt(1.) >= 0. => style.radius = *l,
                ("top-edge", Value::Length(l)) if highlight => {
                    style.top = HighlightEdge::Length(*l)
                }
                ("bottom-edge", Value::Length(l)) if highlight => {
                    style.bottom = HighlightEdge::Length(*l)
                }
                ("top-edge", Value::Str(s)) if highlight && s == "ascender" => {
                    style.top = HighlightEdge::Ascender
                }
                ("top-edge", Value::Str(s)) if highlight && s == "cap-height" => {
                    style.top = HighlightEdge::CapHeight
                }
                ("top-edge", Value::Str(s)) if highlight && s == "x-height" => {
                    style.top = HighlightEdge::XHeight
                }
                ("top-edge", Value::Str(s)) if highlight && s == "baseline" => {
                    style.top = HighlightEdge::Baseline
                }
                ("bottom-edge", Value::Str(s)) if highlight && s == "baseline" => {
                    style.bottom = HighlightEdge::Baseline
                }
                ("bottom-edge", Value::Str(s)) if highlight && s == "descender" => {
                    style.bottom = HighlightEdge::Descender
                }
                _ => {
                    self.diag(
                        Severity::NotImplemented,
                        format!("unsupported {name} argument '{key}'"),
                    );
                    return None;
                }
            }
        }
        Some(style)
    }
}
