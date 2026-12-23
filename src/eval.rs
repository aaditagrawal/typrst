//! Evaluator: Vec<Node> -> Document (styles + blocks).
use crate::ir::*;
use crate::package;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

mod binary;
mod calc;
mod calendar;
mod collections;
mod colors;
mod context;
mod deco;
mod lorem;
mod margins;
mod numbering;
mod quotes;
mod shapes;
mod template;
mod types;

/// External context handed to `eval`: where files resolve from, how
/// fonts resolve, and guards against runaway imports.
pub struct EvalEnv<'a> {
    /// Directory of the file being compiled; `#import`/`#include` path
    /// specs resolve relative to it.
    pub base_dir: &'a Path,
    /// Font resolution. Discovered faces are recorded by the registry
    /// implementation itself (e.g. pushed to a `Vec<FontUse>` it owns a
    /// borrow of).
    pub registry: &'a mut dyn FaceRegistry,
    /// Import/include recursion depth; capped at 64.
    pub depth: usize,
    /// Files currently being evaluated (cycle detection).
    pub loaded: &'a mut HashSet<PathBuf>,
}

/// Evaluate parsed nodes into a Document. The caller supplies the registered fonts.
pub fn eval(nodes: Vec<Node>, diags: &mut Vec<Diag>, env: &mut EvalEnv) -> Document {
    let mut ev = Ev::new(diags, env);
    let mut pending = Vec::new();
    // Own the tree so paragraph strings move into the document instead of
    // being cloned. Imports and `#for` bodies stay on the borrowing path
    // (`node`) because those trees are shared or evaluated more than once.
    let mut nodes = nodes.into_iter();
    while let Some(n) = nodes.next() {
        if let Node::Expr(Expr::Show {
            selector: None,
            transform,
            ..
        }) = &n
        {
            ev.show_document(transform, nodes.as_slice(), None, &mut pending);
            break;
        }
        ev.eat(n, &mut pending);
    }
    ev.finish_margins(&mut pending);
    ev.flush(&mut pending);
    Document {
        styles: ev.initial.unwrap_or(ev.st),
        blocks: ev.blocks,
        metadata: ev.metadata,
        fonts: Vec::new(),
        paints: ev.paints,
    }
}

/// Convenience wrapper: evaluate without a font database (all family
/// lookups fall back to base-14) rooted at `base_dir`.
#[allow(dead_code)] // integrator may switch main.rs to this or to `eval` + EvalEnv
pub fn eval_plain(nodes: Vec<Node>, diags: &mut Vec<Diag>, base_dir: &Path) -> Document {
    struct NoFaces;
    impl FaceRegistry for NoFaces {
        fn resolve(&mut self, _: &str, _: bool, _: bool, _: bool) -> Option<FontId> {
            None
        }
    }
    let mut reg = NoFaces;
    let mut loaded = HashSet::new();
    let mut env = EvalEnv {
        base_dir,
        registry: &mut reg,
        depth: 0,
        loaded: &mut loaded,
    };
    eval(nodes, diags, &mut env)
}

/// Only `invoke` opens a return boundary. In particular, `calls` also
/// counts rendering captured content, which does not open one.
enum Flow {
    Outside,
    Function,
    Return(Option<Value>),
}

struct HeadingRuns {
    level: u8,
    style: TextStyle,
    title: Option<String>,
    content: Vec<Inline>,
}

struct Ev<'e, 'a> {
    st: Styles,
    initial: Option<Styles>,
    metadata: Metadata,
    document_title: Option<Box<Value>>,
    pending_margins: Option<Box<[Option<Value>; 2]>>,
    in_margin: bool,
    context: Option<Rc<Context>>,
    text: TextStyle,
    quotes: quotes::Settings,
    open_quotes: Vec<bool>,
    // Run index and source spelling, only while evaluating a bookmarked heading.
    heading_quotes: Option<Vec<(usize, String)>>,
    align: HAlign,
    vertical_align: Option<VAlign>,
    shape_rules: Vec<(String, Vec<Arg>)>,
    reflow_depth: u8,
    matrix_styles: Option<Rc<crate::math::MatrixStyles>>,
    list_marker: Option<String>,
    list_layout: ListLayout,
    numbering: numbering::Settings,
    headings: Vec<usize>,
    // A direct call's fields apply to this element, not to the lexical
    // style seen by contextual content or any following headings.
    heading_call: Option<numbering::Heading>,
    heading_styled: bool,
    next_enum: Option<(usize, usize)>,
    explicit_margins: [bool; 4],
    spacing: Option<Length>,
    paints: Vec<Paint>,
    decoration_sets: Vec<Decoration>,
    shift_sets: Vec<Shift>,
    scope: Scope,
    rules: Vec<template::Rule>,
    calls: usize,
    flow: Flow,
    dir: PathBuf,
    diags: &'e mut Vec<Diag>,
    blocks: Vec<Block>,
    env: &'e mut EvalEnv<'a>,
    /// `FontId` -> (index into `fam_cache`, bold, italic, mono).
    /// Linear; `FontId` has no `Hash` impl and a document uses a handful.
    face_info: Vec<(FontId, u32, bool, bool, bool)>,
    /// Resolved faces keyed by family. A slot is `None` until that style
    /// is asked for, then `Some(registry result)` (`None` = base-14 fallback).
    fam_cache: Vec<FamSlots>,
    /// Index into `fam_cache` for `styles.font_family`, when one is set.
    cur_fam: Option<usize>,
    /// Families already warned about (diag once each).
    font_warned: HashSet<String>,
}

/// One requested family and the eight bold/italic/mono combinations.
struct FamSlots {
    name: String,
    slots: [Option<Option<FontId>>; 8],
}

fn style_bit(bold: bool, italic: bool, mono: bool) -> usize {
    (bold as usize) | ((italic as usize) << 1) | ((mono as usize) << 2)
}

impl<'e, 'a> Ev<'e, 'a> {
    fn new(diags: &'e mut Vec<Diag>, env: &'e mut EvalEnv<'a>) -> Self {
        Self {
            st: Styles::default(),
            initial: None,
            metadata: Metadata::default(),
            document_title: None,
            pending_margins: None,
            in_margin: false,
            context: None,
            quotes: quotes::Settings::default(),
            open_quotes: Vec::new(),
            heading_quotes: None,
            align: HAlign::Left,
            vertical_align: None,
            shape_rules: Vec::new(),
            reflow_depth: 0,
            matrix_styles: None,
            list_marker: None,
            list_layout: ListLayout::default(),
            numbering: numbering::Settings::default(),
            headings: Vec::new(),
            heading_call: None,
            heading_styled: false,
            next_enum: None,
            explicit_margins: [false; 4],
            spacing: None,
            text: TextStyle {
                font: FontId::Regular,
                size: 11.,
                paint: 0,
            },
            paints: Vec::new(),
            decoration_sets: Vec::new(),
            shift_sets: Vec::new(),
            scope: Scope::default(),
            rules: Vec::new(),
            calls: 0,
            flow: Flow::Outside,
            dir: env.base_dir.to_path_buf(),
            diags,
            blocks: Vec::new(),
            env,
            face_info: Vec::new(),
            fam_cache: Vec::new(),
            cur_fam: None,
            font_warned: HashSet::new(),
        }
    }

    fn cur(&self) -> TextStyle {
        self.text
    }

    fn diag(&mut self, sev: Severity, msg: impl Into<String>) {
        self.diags.push(Diag::new(sev, None, msg));
    }

    /// Independent runs (cells, headings, nested boxes, etc.) inherit styles
    /// but do not consume or leave open quotes in the surrounding paragraph.
    fn collect_inlines(&mut self, render: impl FnOnce(&mut Self, &mut Vec<Inline>)) -> Vec<Inline> {
        let outer = std::mem::take(&mut self.open_quotes);
        let heading = self.heading_quotes.take();
        let mut content = Vec::new();
        render(self, &mut content);
        self.open_quotes = outer;
        self.heading_quotes = heading;
        content
    }

    fn flush(&mut self, out: &mut Vec<Inline>) {
        self.open_quotes.clear();
        if !out.is_empty()
            && out
                .iter()
                .all(|i| matches!(i, Inline::Text {text, ..} if text.trim().is_empty()))
        {
            out.clear();
        }
        if !out.is_empty() {
            // Flexible frames and tracked spans need accurate advances for
            // the surrounding text, not just for the styled span itself.
            if out.len() > 1
                && out.iter().any(|run| match run {
                    Inline::Box(s) => s.fraction > 0.,
                    Inline::Text { style, .. } => {
                        style.spacing(&self.paints).is_some() && self.st.font_family.is_none()
                    }
                    _ => false,
                })
            {
                for run in out.iter_mut() {
                    if let Inline::Text { style, .. } | Inline::LiteralSpace { style, .. } = run {
                        self.measure_default(style);
                    }
                }
            }
            self.blocks.push(Block::Paragraph {
                content: std::mem::take(out),
                align: self.align,
            });
        }
    }

    // --------------------------- fonts ---------------------------

    fn measure_default(&mut self, style: &mut TextStyle) {
        if !matches!(style.font, FontId::Ext(_) | FontId::Mono | FontId::MonoBold) {
            let (bold, italic, _) = self.flags_of(style.font);
            let family = self.fam_index("Libertinus Serif");
            if let Some(face) = self.try_face(family, bold, italic, false) {
                style.font = face;
            }
        }
    }

    /// (bold, italic, mono) flags of a FontId — derived for base-14,
    /// remembered for registry faces.
    fn flags_of(&self, f: FontId) -> (bool, bool, bool) {
        match f {
            FontId::Regular => (false, false, false),
            FontId::Bold => (true, false, false),
            FontId::Italic => (false, true, false),
            FontId::BoldItalic => (true, true, false),
            FontId::Mono => (false, false, true),
            FontId::MonoBold => (true, false, true),
            FontId::Ext(_) => self
                .face_info
                .iter()
                .find(|(id, ..)| *id == f)
                .map(|(_, _, b, i, m)| (*b, *i, *m))
                .unwrap_or_default(),
        }
    }

    /// Resolve `family` at a style combination through the registry,
    /// caching per combo and warning once per family on failure.
    fn fam_index(&mut self, family: &str) -> usize {
        if let Some(i) = self.fam_cache.iter().position(|c| c.name == family) {
            return i;
        }
        self.fam_cache.push(FamSlots {
            name: family.to_string(),
            slots: [None; 8],
        });
        self.fam_cache.len() - 1
    }

    /// Cache misses too: a missing math face would otherwise trigger a
    /// scan of all installed fonts for every inline symbol.
    fn try_face(&mut self, idx: usize, bold: bool, italic: bool, mono: bool) -> Option<FontId> {
        let bit = style_bit(bold, italic, mono);
        if let Some(r) = self.fam_cache[idx].slots[bit] {
            return r;
        }
        let name = &self.fam_cache[idx].name;
        let r = self.env.registry.resolve(name, bold, italic, mono);
        if let Some(id) = r {
            self.face_info.push((id, idx as u32, bold, italic, mono));
        }
        self.fam_cache[idx].slots[bit] = Some(r);
        r
    }

    fn resolve_idx(&mut self, idx: usize, bold: bool, italic: bool, mono: bool) -> FontId {
        if let Some(id) = self.try_face(idx, bold, italic, mono) {
            return id;
        }
        let name = &self.fam_cache[idx].name;
        if self.font_warned.insert(name.clone()) {
            self.diag(
                Severity::Warning,
                format!("font '{name}' not found; using base-14 fallback"),
            );
        }
        base14(bold, italic, mono)
    }

    fn resolve_face(&mut self, family: &str, bold: bool, italic: bool, mono: bool) -> FontId {
        let idx = self.fam_index(family);
        self.resolve_idx(idx, bold, italic, mono)
    }

    /// `f` with some style flags changed (and optionally a different
    /// family), resolved to a concrete face.
    fn vary(
        &mut self,
        f: FontId,
        bold: Option<bool>,
        italic: Option<bool>,
        family: Option<&str>,
    ) -> FontId {
        let (mut b, mut i, m) = self.flags_of(f);
        if let Some(x) = bold {
            b = x;
        }
        if let Some(x) = italic {
            i = x;
        }
        if let Some(fam) = family {
            return self.resolve_face(fam, b, i, m);
        }
        if let Some(idx) = self
            .face_info
            .iter()
            .find(|(id, ..)| *id == f)
            .map(|(_, idx, ..)| *idx as usize)
        {
            return self.resolve_idx(idx, b, i, m);
        }
        if let Some(idx) = self.cur_fam {
            return self.resolve_idx(idx, b, i, m);
        }
        base14(b, i, m)
    }

    // --------------------------- nodes ---------------------------

    /// Contexts inside the heading already see its incremented counter.
    fn heading_runs(
        &mut self,
        depth: u8,
        render: impl FnOnce(&mut Self, TextStyle, &mut Vec<Inline>),
    ) -> Option<HeadingRuns> {
        let call = self.heading_call.take();
        let settings = call.as_ref().unwrap_or(&self.numbering.heading);
        let Some(level) = settings.level(depth) else {
            self.diag(Severity::NotImplemented, "heading level exceeds 255");
            return None;
        };
        let mut style = self.text;
        if !std::mem::take(&mut self.heading_styled) {
            style.size *= heading_scale(level);
        }
        let mut content = Vec::new();
        if let Some(pattern) = &settings.pattern {
            self.headings.resize(level as usize, 0);
            self.headings[level as usize - 1] += 1;
            let Some(mut prefix) = numbering::format(pattern, &self.headings, true) else {
                self.diag(Severity::NotImplemented, "unsupported heading numbering");
                return None;
            };
            if self.align == HAlign::Left {
                prefix.push(' ');
            }
            content.push(Inline::Text {
                text: prefix,
                style,
            });
            if self.align != HAlign::Left {
                // Width-sensitive alignment uses the heading's number gap,
                // not the advance of a normal space in the text face.
                content.push(Inline::WeakSpace(0.3 * style.size));
            }
        }
        let spellings = settings.bookmarked().then(Vec::new);
        let parent = std::mem::replace(&mut self.heading_quotes, spellings);
        let outer = std::mem::take(&mut self.open_quotes);
        render(self, style, &mut content);
        self.open_quotes = outer;
        let title = std::mem::replace(&mut self.heading_quotes, parent)
            .map(|quotes| heading_title(&content, &quotes));
        Some(HeadingRuns {
            level,
            style,
            title,
            content,
        })
    }

    fn heading(&mut self, mut heading: HeadingRuns) {
        for run in &mut heading.content {
            if let Inline::Text { style, .. } = run {
                if matches!(style.font, FontId::Ext(_)) {
                    style.font = self.vary(style.font, Some(true), None, None);
                } else if self.align != HAlign::Left && self.cur_fam.is_none() {
                    // Only aligned headings need precise default-face widths.
                    let (_, italic, mono) = self.flags_of(style.font);
                    if !mono {
                        let family = self.fam_index("Libertinus Serif");
                        if let Some(face) = self.try_face(family, true, italic, false) {
                            style.font = face;
                        }
                    }
                }
            }
        }
        self.blocks.push(Block::Heading {
            level: heading.level,
            em: heading.style.size / heading_scale(heading.level),
            content: heading.content,
            title: heading.title,
            align: self.align,
        });
    }

    /// Consuming walk used for the root tree. Moves `Node::Text` buffers.
    fn eat(&mut self, n: Node, out: &mut Vec<Inline>) {
        if self.pending_margins.is_some() && !margins::is_style(&n) {
            self.finish_margins(out);
        }
        if !self.rules.is_empty() && self.transform(&n, None, out) {
            return;
        }
        match n {
            Node::Text(text) => out.push(Inline::Text {
                text,
                style: self.text,
            }),
            Node::Quoted { text, marks } => self.quoted(&text, &marks, self.text, out),
            Node::LineBreak => out.push(Inline::LineBreak),
            Node::Strong(ch) => {
                let st = self.cur();
                let f = self.vary(st.font, Some(true), None, None);
                self.eat_styled(ch, with_font(st, f), out);
            }
            Node::Emph(ch) => {
                let st = self.cur();
                let f = self.vary(st.font, None, Some(true), None);
                self.eat_styled(ch, with_font(st, f), out);
            }
            Node::Raw { text, block: false } => out.push(Inline::Text {
                text,
                style: TextStyle {
                    font: FontId::Mono,
                    ..self.text
                },
            }),
            Node::Parbreak => self.flush(out),
            Node::Heading { level, body } => {
                self.flush(out);
                if let Some(h) = self.heading_runs(level, |ev, st, c| ev.eat_styled(body, st, c)) {
                    self.heading(h);
                }
            }
            Node::List { .. } | Node::Enumerated(_) | Node::Terms(_) => self.node(&n, out),
            Node::Raw { text, block: true } => {
                self.flush(out);
                self.blocks.push(Block::RawBlock { text });
            }
            Node::Expr(e) => self.expr(&e, None, out),
        }
    }

    /// Owned inline walk. Same rules as `inlines`, but text buffers move.
    fn eat_styled(&mut self, nodes: Vec<Node>, mut st: TextStyle, out: &mut Vec<Inline>) {
        if !self.rules.is_empty() {
            return inlines(&nodes, st, out, self);
        }
        let sets = self.decoration_sets.len();
        let shifts = self.shift_sets.len();
        let quotes = self.quotes.clone();
        for n in nodes {
            match n {
                Node::Text(text) => out.push(Inline::Text { text, style: st }),
                Node::Quoted { text, marks } => self.quoted(&text, &marks, st, out),
                Node::LineBreak => out.push(Inline::LineBreak),
                Node::Strong(ch) => {
                    let f = self.vary(st.font, Some(true), None, None);
                    self.eat_styled(ch, with_font(st, f), out);
                }
                Node::Emph(ch) => {
                    let f = self.vary(st.font, None, Some(true), None);
                    self.eat_styled(ch, with_font(st, f), out);
                }
                Node::Raw { text, block } => {
                    if block {
                        self.diag(Severity::NotImplemented, "raw block inside inline content");
                    }
                    out.push(Inline::Text {
                        text,
                        style: TextStyle {
                            font: FontId::Mono,
                            ..st
                        },
                    });
                }
                Node::Parbreak => {
                    self.open_quotes.clear();
                    out.push(Inline::LineBreak);
                }
                Node::Heading { .. } | Node::List { .. } | Node::Enumerated(_) | Node::Terms(_) => {
                    self.diag(
                        Severity::NotImplemented,
                        "block-level construct inside inline content",
                    )
                }
                Node::Expr(e) => self.inline_expr(&e, &mut st, out),
            }
        }
        self.quotes = quotes;
        self.shift_sets.truncate(shifts);
        self.decoration_sets.truncate(sets);
    }

    fn inline_expr(&mut self, e: &Expr, st: &mut TextStyle, out: &mut Vec<Inline>) {
        if let Expr::Set {
            target,
            args,
            condition,
        } = e
        {
            if target == "text" {
                if condition.as_ref().is_none_or(|c| self.cmp_val(c)) {
                    if let Some(args) = self.arguments(args) {
                        *st = text_style(&args, *st, self);
                    }
                }
                return;
            }
        }
        self.expr(e, Some(*st), out);
    }

    fn node(&mut self, n: &Node, out: &mut Vec<Inline>) {
        if self.pending_margins.is_some() && !margins::is_style(n) {
            self.finish_margins(out);
        }
        if !self.rules.is_empty() && self.transform(n, None, out) {
            return;
        }
        match n {
            Node::Text(s) => out.push(Inline::Text {
                text: s.clone(),
                style: self.text,
            }),
            Node::Quoted { text, marks } => self.quoted(text, marks, self.text, out),
            Node::LineBreak => out.push(Inline::LineBreak),
            Node::Strong(ch) => {
                let st = self.cur();
                let f = self.vary(st.font, Some(true), None, None);
                inlines(ch, with_font(st, f), out, self);
            }
            Node::Emph(ch) => {
                let st = self.cur();
                let f = self.vary(st.font, None, Some(true), None);
                inlines(ch, with_font(st, f), out, self);
            }
            Node::Raw { text, block: false } => out.push(Inline::Text {
                text: text.clone(),
                style: TextStyle {
                    font: FontId::Mono,
                    ..self.text
                },
            }),
            Node::Parbreak => self.flush(out),
            Node::Heading { level, body } => {
                self.flush(out);
                if let Some(h) = self.heading_runs(*level, |ev, st, c| inlines(body, st, c, ev)) {
                    self.heading(h);
                }
            }
            Node::List { .. } | Node::Enumerated(_) | Node::Terms(_) => {
                self.flush(out);
                self.list(n);
            }
            Node::Raw { text, block: true } => {
                self.flush(out);
                self.blocks.push(Block::RawBlock { text: text.clone() });
            }
            Node::Expr(e) => self.expr(e, None, out),
        }
    }

    fn push_scope(&mut self) {
        self.scope = Rc::new(Bindings {
            outer: Some(self.scope.clone()),
            block: true,
            ..Default::default()
        });
    }

    fn pop_scope(&mut self) {
        self.scope = self.scope.outer.as_ref().unwrap().clone();
    }

    /// Evaluate a run of nodes either block-level (`st: None`, via
    /// `self.node`) or inline (`st: Some`, via `inlines`).
    fn run_body(&mut self, body: &[Node], st: Option<TextStyle>, out: &mut Vec<Inline>) {
        self.push_scope();
        let styles = self.st.clone();
        let text = self.text;
        let quotes = self.quotes.clone();
        let align = self.align;
        let vertical = self.vertical_align;
        let shape_rules = self.shape_rules.len();
        let matrix_styles = self.matrix_styles.clone();
        let marker = self.list_marker.clone();
        let layout = self.list_layout;
        let numbering = self.numbering.clone();
        let margins = self.explicit_margins;
        let spacing = self.spacing;
        let family = self.cur_fam;
        let rules = self.rules.len();
        let sets = self.decoration_sets.len();
        let shifts = self.shift_sets.len();
        match st {
            Some(st) => inlines(body, st, out, self),
            None => {
                for (i, n) in body.iter().enumerate() {
                    if let Node::Expr(Expr::Show {
                        selector: None,
                        transform,
                        ..
                    }) = n
                    {
                        self.show_document(transform, &body[i + 1..], None, out);
                        break;
                    }
                    self.node(n, out);
                }
                self.finish_margins(out);
            }
        }
        self.pop_scope();
        self.rules.truncate(rules);
        self.decoration_sets.truncate(sets);
        self.shift_sets.truncate(shifts);
        self.shape_rules.truncate(shape_rules);
        self.matrix_styles = matrix_styles;
        if self.align != align || self.vertical_align != vertical {
            self.flush(out);
            if self.vertical_align != vertical && self.vertical_align == Some(VAlign::Horizon) {
                self.blocks.push(Block::VFraction(1.));
            }
            self.vertical_align = vertical;
            self.align = align;
        }
        self.list_marker = marker;
        self.list_layout = layout;
        self.numbering = numbering;
        self.explicit_margins = margins;
        self.spacing = spacing;
        self.text = text;
        self.quotes = quotes;
        self.cur_fam = family;
        if self.st != styles {
            self.change_style(styles, out);
        }
    }

    fn expr(&mut self, e: &Expr, inline: Option<TextStyle>, out: &mut Vec<Inline>) {
        match e {
            Expr::Set {
                target,
                args,
                condition,
            } => {
                if condition.as_ref().is_some_and(|c| !self.cmp_val(c)) {
                    return;
                }
                if args.iter().all(|a| {
                    a.name.as_deref() != Some("..")
                        && !matches!(
                            a.value,
                            Value::Expr(_) | Value::Array(_) | Value::Dict(_) | Value::Content(_)
                        )
                }) {
                    self.do_set(target, args, out);
                } else if let Some(args) = self.arguments(args) {
                    self.do_set(target, &args, out);
                }
            }
            Expr::Function { name, params, body } => {
                let mut params = params.clone();
                // Defaults with control flow run here, outside the new function.
                for p in &mut params {
                    let Param::Named(_, default) = p else {
                        continue;
                    };
                    if matches!(default, Value::Expr(r) if matches!(**r, Rhs::Flow { .. })) {
                        let Some(v) = self.value(default) else { return };
                        *default = v;
                    }
                }
                let function = Function {
                    params,
                    body: body.clone(),
                    scope: self.scope.clone(),
                    dir: self.dir.clone(),
                };
                Rc::make_mut(&mut self.scope)
                    .local
                    .insert(name.clone(), Value::Function(Rc::new(function)));
            }
            Expr::Show {
                selector: Some(selector),
                level,
                transform,
            } => {
                self.add_rule(selector, *level, transform);
            }
            Expr::Show { selector: None, .. } => self.diag(
                Severity::NotImplemented,
                "document show rule inside inline content",
            ),
            Expr::Let { name, value } => {
                if let Some(v) = self.rhs_val(value) {
                    Rc::make_mut(&mut self.scope).local.insert(name.clone(), v);
                }
            }
            Expr::Destructure { pattern, value } => {
                if let Some(v) = self.rhs_val(value) {
                    self.destructure(pattern, v, false);
                }
            }
            Expr::Equation(formula) => {
                let mut style = inline.unwrap_or(self.text);
                let idx = self.fam_index("NewCMMath-Book");
                let Some(font) = self.try_face(idx, false, false, false) else {
                    self.diag(Severity::NotImplemented, "math needs NewCMMath-Book.otf");
                    return;
                };
                style.font = font;
                // Use the full paragraph gap around displays, even when the
                // surrounding base-14 text absorbs leading into its advance.
                let spacing = self.spacing.unwrap_or(Length::Em(1.2)).pt(style.size);
                let equation = crate::math::Equation::new(
                    formula.clone(),
                    style,
                    spacing,
                    self.matrix_styles.clone(),
                    &self.scope,
                );
                let Some(equation) = self.builtin("math", equation.map(Box::new)) else {
                    return;
                };
                if !formula.display {
                    out.push(Inline::Equation(equation));
                } else if inline.is_some() {
                    self.diag(Severity::NotImplemented, "display math in inline content");
                } else {
                    self.flush(out);
                    self.blocks.push(Block::Equation(equation));
                }
            }
            Expr::MathSymbol(name) => {
                let Some(Value::Symbol(symbol)) = template::constant(name) else {
                    self.diag(
                        Severity::NotImplemented,
                        format!("unsupported math symbol {name}"),
                    );
                    return;
                };
                let mut style = inline.unwrap_or(self.text);
                if matches!(style.font, FontId::Ext(_)) {
                    // The math and text faces of New CM share a cap height.
                    // Keep base-14 documents independent of system fonts.
                    for family in ["NewCMMath-Book", "New Computer Modern"] {
                        let idx = self.fam_index(family);
                        if let Some(font) = self.try_face(idx, false, false, false) {
                            style.font = font;
                            break;
                        }
                    }
                }
                out.push(Inline::Text {
                    text: symbol.into(),
                    style,
                });
            }
            Expr::Var { name } => match self.resolve_var(name) {
                Some(v) => self.render(&v, inline, out),
                None => self.undefined(name),
            },
            Expr::Import {
                path,
                alias,
                items,
                all,
            } => self.do_import(path, alias.as_deref(), items, *all),
            Expr::If { arms, els } => self.do_if(arms, els.as_deref(), inline, out),
            Expr::Context(nodes) => {
                let prev = self.enter_context(inline.unwrap_or(self.text));
                self.run_body(nodes, inline, out);
                self.context = prev;
            }
            Expr::For { vars, iter, body } => {
                self.for_each(vars, iter, |ev| {
                    ev.run_body(body, inline, out);
                    Some(())
                });
            }
            Expr::Bin { lhs, op, rhs } => {
                if let Some(v) = self.bin_val(lhs, *op, rhs) {
                    self.render(&v, inline, out);
                }
            }
            Expr::Lit(v) => {
                if self.in_margin && self.context.is_some() {
                    if let Value::Expr(rhs) = v {
                        if let Some(counter) = self.margin_counter(rhs, inline.unwrap_or(self.text))
                        {
                            out.push(Inline::PageNumber(Box::new(counter)));
                            return;
                        }
                    }
                }
                if let Some(v) = self.value(v) {
                    self.render(&v, inline, out);
                }
            }
            Expr::Func {
                name,
                args,
                content,
            } => {
                if let Some(mut args) = self.arguments(args) {
                    if let Some(c) = content {
                        args.push(Arg {
                            name: None,
                            value: self.capture(c),
                        });
                    }
                    self.call(name, &args, inline, out);
                }
            }
        }
    }

    // --------------------- rhs / conditions ---------------------

    fn undefined(&mut self, name: &str) {
        if matches!(name, "text.size" | "text.lang") && !self.scope.contains_key("text") {
            self.diag(Severity::Error, format!("{name} requires a context"));
        } else {
            self.diag(Severity::Warning, format!("undefined variable '#{name}'"));
        }
    }

    /// Dotted names use the same lookup in markup, calls, and code.
    fn resolve_var(&self, name: &str) -> Option<Value> {
        let Some((root, fields)) = name.split_once('.') else {
            return self
                .scope
                .get(name)
                .cloned()
                .or_else(|| template::constant(name));
        };
        // A local binding shadows the entire module, including missing fields.
        if let Some(v) = self.scope.get(root) {
            return types::fields(v, fields);
        }
        if root == "text" {
            let ctx = self.context.as_ref()?;
            return match fields {
                "size" => Some(Value::Length(Length::Pt(ctx.size))),
                "lang" => Some(Value::Str(ctx.lang.into())),
                _ => None,
            };
        }
        if let Some(v) = template::constant(name) {
            return Some(v);
        }
        if let Some(fields) = name.strip_prefix("sys.version.") {
            return types::fields(&template::constant("sys.version")?, fields);
        }
        types::fields(&template::constant(root)?, fields)
    }

    fn lookup(&self, name: &str) -> Option<&Value> {
        let mut parts = name.split('.');
        let value = self.scope.get(parts.next()?)?;
        parts.try_fold(value, types::stored_field)
    }

    fn rhs_val(&mut self, r: &Rhs) -> Option<Value> {
        match r {
            Rhs::Lit(v) => self.value(v),
            Rhs::Call { name, args } => {
                let args = self.arguments(args)?;
                self.call_value(name, &args)
            }
            Rhs::Apply { callee, args } => {
                let f = self.rhs_val(callee)?;
                let args = self.arguments(args)?;
                match f {
                    Value::Function(f) => self.invoke(&f, &args),
                    Value::Type(name) => self.call_value(name, &args),
                    _ => {
                        self.diag(Severity::Error, "expected a function");
                        None
                    }
                }
            }
            Rhs::Assign { target, value } => {
                let v = self.rhs_val(value)?;
                self.destructure(target, v, true)?;
                Some(Value::None)
            }
            Rhs::Code(nodes) => self.code(nodes),
            Rhs::Collection { items, dict } => self.collection(items, *dict),
            Rhs::Flow { nodes, markup } => self.flow_block(nodes, *markup),
            Rhs::Return(value) => {
                if matches!(self.flow, Flow::Outside) {
                    self.diag(Severity::Error, "cannot return outside of function");
                    return None;
                }
                // Typst finishes the current expression. A nested return in
                // the operand wins; the surrounding block stops afterwards.
                let result = match value {
                    Some(rhs) => Some(self.rhs_val(rhs)?),
                    None => None,
                };
                if !matches!(self.flow, Flow::Return(_)) {
                    self.flow = Flow::Return(result);
                }
                Some(Value::None)
            }
            Rhs::Var(n) => match self.resolve_var(n) {
                Some(v) => Some(v),
                None if matches!(
                    n.as_str(),
                    "calc.even"
                        | "calc.odd"
                        | "calc.abs"
                        | "calc.floor"
                        | "calc.ceil"
                        | "calc.round"
                        | "float.is-nan"
                        | "float.is-infinite"
                        | "float.signum"
                        | "float.from-bytes"
                        | "float.to-bytes"
                        | "int.from-bytes"
                        | "int.to-bytes"
                        | "str.from-unicode"
                        | "str.to-unicode"
                        | "calc.max"
                        | "calc.min"
                        | "str.len"
                        | "str.trim"
                        | "upper"
                        | "lower"
                ) || matches!(n.as_str(), "direction.from" | "direction.to")
                    && !self.scope.contains_key("direction") =>
                {
                    Some(self.forward_builtin(n, Vec::new()))
                }
                None => {
                    self.undefined(n);
                    None
                }
            },
            Rhs::Condition(c) => Some(Value::Bool(self.cmp_val(c))),
            Rhs::Lambda { params, body } => Some(Value::Function(Rc::new(Function {
                params: params.clone(),
                body: body.clone(),
                scope: self.scope.clone(),
                dir: self.dir.clone(),
            }))),
            Rhs::Field { receiver, name } => {
                let value = self.rhs_val(receiver)?;
                let field = types::fields(&value, name).ok_or("unknown or unsupported field");
                self.builtin(name, field)
            }
            Rhs::Method {
                receiver,
                name,
                args,
            } => {
                if self.counter(receiver, "heading") {
                    return self.heading_counter(name, args);
                }
                let value = self.rhs_val(receiver)?;
                let args = self.arguments(args)?;
                self.method(value, name, &args)
            }
            Rhs::Signed(sign, operand) => match self.rhs_val(operand)? {
                Value::Float(x) => Some(Value::Float(if *sign < 0 { -x } else { x })),
                Value::Percent(p) => Some(Value::Percent(*sign as f64 * p)),
                value => self.arith(&Value::Int(*sign), ArithOp::Mul, &value),
            },
            Rhs::Bin { lhs, op, rhs } => self.bin_val(lhs, *op, rhs),
        }
    }

    /// A native function with pre-applied arguments followed by the caller's
    /// argument sink. The supplied values are already evaluated and captured.
    fn forward_builtin(&self, name: &str, mut args: Vec<Arg>) -> Value {
        args.push(Arg {
            name: Some("..".into()),
            value: Value::Expr(Box::new(Rhs::Var("args".into()))),
        });
        Value::Function(Rc::new(Function {
            params: vec![Param::Pos(Pattern::Sink("args".into()))],
            body: Rc::new(Rhs::Call {
                name: name.into(),
                args,
            }),
            scope: Scope::default(),
            dir: self.dir.clone(),
        }))
    }

    fn bin_val(&mut self, lhs: &Rhs, op: ArithOp, rhs: &Rhs) -> Option<Value> {
        let l = self.rhs_val(lhs)?;
        let r = self.rhs_val(rhs)?;
        self.arith(&l, op, &r)
    }

    /// `+ - * /` on ints/floats/lengths; `+` concatenates strings and content.
    fn arith(&mut self, l: &Value, op: ArithOp, r: &Value) -> Option<Value> {
        let result = match (l, r) {
            (Value::None, v) | (v, Value::None) if op == ArithOp::Add => Some(v.clone()),
            (Value::Date(_) | Value::Duration(_), _) | (_, Value::Date(_) | Value::Duration(_)) => {
                self.builtin("date arithmetic", calendar::arith(l, op, r))
            }
            (Value::Length(width), Value::Gradient(g))
            | (Value::Gradient(g), Value::Length(width))
                if op == ArithOp::Add =>
            {
                Some(Value::GradientStroke(Rc::new((*width, g.clone()))))
            }
            (Value::Length(width), c) | (c, Value::Length(width))
                if op == ArithOp::Add && matches!(c, Value::Color(_) | Value::Channels(..)) =>
            {
                self.builtin(
                    "stroke",
                    colors::paint(c).map(|rgb| Value::Stroke(*width, rgb)),
                )
            }
            (Value::Bound(_), Value::Bound(_) | Value::Str(_) | Value::Symbol(_))
            | (Value::Str(_) | Value::Symbol(_), Value::Bound(_))
                if op == ArithOp::Add =>
            {
                Some(self.capture(&[
                    Node::Expr(Expr::Lit(l.clone())),
                    Node::Expr(Expr::Lit(r.clone())),
                ]))
            }
            (Value::Alignment(Some(h), None), Value::Alignment(None, Some(v)))
            | (Value::Alignment(None, Some(v)), Value::Alignment(Some(h), None))
                if op == ArithOp::Add =>
            {
                Some(Value::Alignment(Some(*h), Some(*v)))
            }
            (Value::Angle(a), s) | (s, Value::Angle(a))
                if op == ArithOp::Mul && scalar(s).is_some() =>
            {
                Some(Value::Angle(a * scalar(s).unwrap()))
            }
            (Value::Int(a), Value::Int(b)) if op == ArithOp::Div && *b != 0 => {
                Some(Value::Float(*a as f64 / *b as f64))
            }
            (Value::Int(a), Value::Int(b)) => {
                let v = match op {
                    ArithOp::Add => a.checked_add(*b),
                    ArithOp::Sub => a.checked_sub(*b),
                    ArithOp::Mul => a.checked_mul(*b),
                    ArithOp::Div => a.checked_div(*b),
                };
                match v {
                    Some(x) => Some(Value::Int(x)),
                    None => {
                        self.diag(Severity::Warning, "integer overflow or division by zero");
                        None
                    }
                }
            }
            (Value::Str(a), Value::Symbol(b)) if op == ArithOp::Add => {
                Some(Value::Str(format!("{a}{b}")))
            }
            (Value::Symbol(a), Value::Str(b)) if op == ArithOp::Add => {
                Some(Value::Str(format!("{a}{b}")))
            }
            (Value::Symbol(a), Value::Symbol(b)) if op == ArithOp::Add => {
                Some(Value::Str(format!("{a}{b}")))
            }
            (Value::Bytes(_), Value::Bytes(_)) if op == ArithOp::Add => {
                self.builtin("bytes", binary::join([l, r], |_| None))
            }
            (Value::Str(a), Value::Str(b)) => match op {
                ArithOp::Add => Some(Value::Str(format!("{a}{b}"))),
                _ => {
                    self.diag(Severity::Warning, "strings only support `+`");
                    None
                }
            },
            (Value::Percent(_) | Value::Relative { .. }, _)
            | (_, Value::Percent(_) | Value::Relative { .. }) => {
                self.builtin("relative arithmetic", types::relative_arith(l, op, r))
            }
            (Value::Length(x), Value::Length(y)) => {
                let (a, b) = x.parts();
                let (c, d) = y.parts();
                match op {
                    ArithOp::Add => Some(Value::Length(Length::from_parts(a + c, b + d))),
                    ArithOp::Sub => Some(Value::Length(Length::from_parts(a - c, b - d))),
                    ArithOp::Div if b == 0. && d == 0. && c != 0. => Some(Value::Float(a / c)),
                    ArithOp::Div if a == 0. && c == 0. && d != 0. => Some(Value::Float(b / d)),
                    _ => {
                        self.diag(Severity::Warning, "unsupported length operation");
                        None
                    }
                }
            }
            (Value::Length(x), s) | (s, Value::Length(x))
                if op == ArithOp::Mul && scalar(s).is_some() =>
            {
                let (p, e) = x.parts();
                let n = scalar(s).unwrap();
                Some(Value::Length(Length::from_parts(p * n, e * n)))
            }
            (Value::Length(x), s) if op == ArithOp::Div && scalar(s).is_some_and(|n| n != 0.) => {
                let (p, e) = x.parts();
                let n = scalar(s).unwrap();
                Some(Value::Length(Length::from_parts(p / n, e / n)))
            }
            _ => match (scalar(l), scalar(r)) {
                (Some(a), Some(b)) => {
                    let x = match op {
                        ArithOp::Add => a + b,
                        ArithOp::Sub => a - b,
                        ArithOp::Mul => a * b,
                        ArithOp::Div => {
                            if b == 0.0 {
                                self.diag(Severity::Warning, "division by zero");
                                return None;
                            }
                            a / b
                        }
                    };
                    // Explicit IEEE values (including unary -float.inf) propagate.
                    // Keep diagnosing overflow of finite operands and lengths below.
                    if !a.is_finite() || !b.is_finite() {
                        return Some(Value::Float(x));
                    }
                    Some(Value::Float(x))
                }
                _ => {
                    self.diag(
                        Severity::Warning,
                        format!("cannot apply arithmetic to {} and {}", kind(l), kind(r)),
                    );
                    None
                }
            },
        }?;
        if matches!(result, Value::Float(x) | Value::Angle(x) if !x.is_finite())
            || matches!(result, Value::Length(l) if !l.parts().0.is_finite() || !l.parts().1.is_finite())
        {
            self.diag(Severity::NotImplemented, "non-finite arithmetic result");
            return None;
        }
        Some(result)
    }

    /// Evaluate a comparison to a boolean.
    fn cmp_val(&mut self, c: &Cmp) -> bool {
        let Some(l) = self.rhs_val(&c.lhs) else {
            return false;
        };
        let res = match c.op {
            CmpOp::Truthy => truthy(&l),
            CmpOp::And => truthy(&l) && self.rhs_val(&c.rhs).as_ref().is_some_and(truthy),
            CmpOp::Or => truthy(&l) || self.rhs_val(&c.rhs).as_ref().is_some_and(truthy),
            _ => {
                let Some(r) = self.rhs_val(&c.rhs) else {
                    return false;
                };
                self.compare(c.op, &l, &r)
            }
        };
        res != c.negated
    }

    fn order(&self, l: &Value, r: &Value) -> Option<std::cmp::Ordering> {
        match (l, r) {
            (Value::Int(a), Value::Int(b)) => Some(a.cmp(b)),
            (Value::Str(a), Value::Str(b)) => Some(a.cmp(b)),
            (Value::Bool(a), Value::Bool(b)) => Some(a.cmp(b)),
            (Value::Length(x), Value::Length(y)) => {
                // 1em is not equal to 11pt even in an 11pt context.
                let (a, b) = x.parts();
                let (c, d) = y.parts();
                if b == d {
                    a.partial_cmp(&c)
                } else if a == c {
                    b.partial_cmp(&d)
                } else {
                    None
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                for (l, r) in a.iter().zip(b) {
                    let ord = self.order(l, r)?;
                    if !ord.is_eq() {
                        return Some(ord);
                    }
                }
                Some(a.len().cmp(&b.len()))
            }
            (Value::Version(a), Value::Version(b)) => a.partial_cmp(b),
            _ => match (scalar(l), scalar(r)) {
                (Some(a), Some(b)) => a.partial_cmp(&b),
                _ => None,
            },
        }
    }

    fn compare(&mut self, op: CmpOp, l: &Value, r: &Value) -> bool {
        if let (Value::Bound(a), Value::Bound(b)) = (l, r) {
            // An empty content value has no expressions that can depend on
            // its captured scope. Defaults such as `note: []` compare by value.
            if a.nodes.is_empty() && b.nodes.is_empty() && matches!(op, CmpOp::Eq | CmpOp::Ne) {
                return op == CmpOp::Eq;
            }
        }
        if matches!(op, CmpOp::Eq | CmpOp::Ne) && matches!(l, Value::Color(_) | Value::Channels(..))
        {
            return colors::equal(l, r) == (op == CmpOp::Eq);
        }
        if op == CmpOp::In {
            return match (l, r) {
                (Value::Str(k), Value::Dict(d)) => d.iter().any(|(name, _)| k == name),
                (Value::Str(p), Value::Str(s)) => s.contains(p),
                (_, Value::Array(v)) => v.iter().any(|x| self.compare(CmpOp::Eq, l, x)),
                _ => {
                    self.diag(Severity::Error, "invalid membership test");
                    false
                }
            };
        }
        match self.order(l, r) {
            Some(o) => op.matches(o),
            None => match op {
                CmpOp::Eq => l == r,
                CmpOp::Ne => l != r,
                _ => {
                    self.diag(
                        Severity::Warning,
                        format!("cannot compare {} and {}", kind(l), kind(r)),
                    );
                    false
                }
            },
        }
    }

    // ----------------- control flow / imports -----------------

    fn do_if(
        &mut self,
        arms: &[(Cmp, Vec<Node>)],
        els: Option<&[Node]>,
        st: Option<TextStyle>,
        out: &mut Vec<Inline>,
    ) {
        for (c, body) in arms {
            if self.cmp_val(c) {
                self.run_body(body, st, out);
                return;
            }
        }
        if let Some(b) = els {
            self.run_body(b, st, out);
        }
    }

    fn for_each(
        &mut self,
        vars: &[String],
        iter: &Rhs,
        mut body: impl FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        enum It {
            One(Value),
            Two(Value, Value),
        }
        if vars.is_empty() {
            self.diag(Severity::Warning, "#for needs a variable");
            return None;
        }
        let it = self.rhs_val(iter)?;
        let items: Vec<It> = match it {
            Value::Array(vs) if vars.len() == 2 => vs
                .into_iter()
                .enumerate()
                .map(|(i, v)| match v {
                    Value::Array(mut a) if a.len() == 2 => It::Two(a.remove(0), a.remove(0)),
                    _ => It::Two(Value::Int(i as i64), v),
                })
                .collect(),
            Value::Array(vs) => vs.into_iter().map(It::One).collect(),
            Value::Bytes(data) if vars.len() == 1 && data.len() <= collections::LIMIT => data
                .iter()
                .map(|&b| It::One(Value::Int(b.into())))
                .collect(),
            Value::Str(s) if vars.len() == 1 && s.is_ascii() => s
                .chars()
                .map(|c| It::One(Value::Str(c.to_string())))
                .collect(),
            Value::Dict(ps) if vars.len() == 2 => ps
                .into_iter()
                .map(|(k, v)| It::Two(Value::Str(k), v))
                .collect(),
            Value::Dict(ps) => ps
                .into_iter()
                .map(|(k, _)| It::One(Value::Str(k)))
                .collect(),
            other => {
                self.diag(
                    Severity::Warning,
                    format!("cannot iterate over {}", kind(&other)),
                );
                return None;
            }
        };
        if vars.len() > 2 {
            self.diag(Severity::Warning, "#for accepts at most two variables");
        }
        self.push_scope();
        let mut result = Some(());
        for item in items {
            let bindings = &mut Rc::make_mut(&mut self.scope).local;
            match item {
                It::One(v) => {
                    bindings.insert(vars[0].clone(), v);
                }
                It::Two(k, v) => {
                    bindings.insert(vars[0].clone(), k);
                    bindings.insert(vars[1].clone(), v);
                }
            }
            result = body(self);
            if result.is_none() || matches!(self.flow, Flow::Return(_)) {
                break;
            }
        }
        self.pop_scope();
        result
    }

    /// Resolve a spec, check the recursion guards, load + parse the file.
    /// On success the path is in `env.loaded`; caller removes it after.
    fn enter_file(&mut self, spec: &str) -> Option<(Rc<Vec<Node>>, PathBuf)> {
        let path = match package::resolve(spec, &self.dir) {
            Ok(p) => p,
            Err(e) => {
                self.diag(Severity::Error, e);
                return None;
            }
        };
        if self.env.depth >= 64 {
            self.diag(
                Severity::Error,
                format!("{}: imports nested too deeply", path.display()),
            );
            return None;
        }
        let canon = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if !self.env.loaded.insert(canon.clone()) {
            self.diag(
                Severity::Error,
                format!("cyclic import of {}", path.display()),
            );
            return None;
        }
        match package::load(&canon) {
            Ok((nodes, pds)) => {
                for d in pds {
                    self.diags.push(Diag::new(
                        d.severity,
                        None,
                        format!("{}: {}", canon.display(), d.message),
                    ));
                }
                Some((nodes, canon))
            }
            Err(e) => {
                self.env.loaded.remove(&canon);
                self.diag(Severity::Error, e);
                None
            }
        }
    }

    /// `#import` — evaluate the file in a fresh scope, expose the bound
    /// names as a dict, then bind per items/all/stem.
    fn do_import(
        &mut self,
        spec: &str,
        alias: Option<&str>,
        items: &[(String, String)],
        all: bool,
    ) {
        let Some((nodes, canon)) = self.enter_file(spec) else {
            return;
        };
        let entries = {
            let base = canon.parent().unwrap_or(self.env.base_dir);
            let mut subenv = EvalEnv {
                base_dir: base,
                registry: &mut *self.env.registry,
                depth: self.env.depth + 1,
                loaded: &mut *self.env.loaded,
            };
            let mut sub = Ev::new(self.diags, &mut subenv);
            let mut o = Vec::new();
            for n in nodes.iter() {
                if !sub.diags.is_empty() {
                    break;
                }
                sub.node(n, &mut o);
            }
            sub.flush(&mut o);
            let mut entries: Vec<_> = Rc::unwrap_or_clone(sub.scope).local.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            entries
        };
        self.env.loaded.remove(&canon);
        let bindings = &mut Rc::make_mut(&mut self.scope).local;
        if let Some(name) = alias {
            if !all && items.is_empty() {
                bindings.insert(name.into(), Value::Dict(entries));
                return;
            }
            bindings.insert(name.into(), Value::Dict(entries.clone()));
        }
        if all {
            bindings.extend(entries);
        } else if !items.is_empty() {
            for (it, local) in items {
                match entries.iter().find(|(k, _)| k == it) {
                    Some((_, v)) => {
                        bindings.insert(local.clone(), v.clone());
                    }
                    None => self.diags.push(Diag::new(
                        Severity::Warning,
                        None,
                        format!("module '{spec}' has no member '{it}'"),
                    )),
                }
            }
        } else {
            bindings.insert(module_stem(spec), Value::Dict(entries));
        }
    }

    /// `#include` — parse and evaluate the file's nodes inline (blocks
    /// are spliced into the output at this point).
    fn do_include(&mut self, spec: &str, out: &mut Vec<Inline>, st: Option<TextStyle>) {
        let Some((nodes, canon)) = self.enter_file(spec) else {
            return;
        };
        self.env.depth += 1;
        let prev = std::mem::replace(&mut self.dir, canon.parent().unwrap().to_owned());
        self.run_body(&nodes, st, out);
        self.dir = prev;
        self.env.depth -= 1;
        self.env.loaded.remove(&canon);
    }

    // ------------------------- functions -------------------------

    fn call(&mut self, name: &str, args: &[Arg], inline: Option<TextStyle>, out: &mut Vec<Inline>) {
        let st = inline.unwrap_or(self.text);
        if let Some(Value::Function(f)) = self.lookup(name) {
            if let Some(v) = self.invoke(&f.clone(), args) {
                self.render(&v, inline, out);
            }
            return;
        }
        if inline.is_some()
            && matches!(
                name,
                "pagebreak"
                    | "parbreak"
                    | "v"
                    | "table"
                    | "grid"
                    | "stack"
                    | "list"
                    | "enum"
                    | "align"
                    | "curve"
                    | "polygon"
                    | "polygon.regular"
                    | "rect"
                    | "square"
                    | "circle"
                    | "ellipse"
                    | "move"
                    | "rotate"
                    | "scale"
                    | "skew"
                    | "repeat"
                    | "block"
                    | "line"
                    | "place"
                    | "pad"
                    | "heading"
                    | "title"
            )
        {
            self.diag(Severity::NotImplemented, format!("nested block #{name}"));
            return;
        }
        match name {
            "pagebreak" => {
                self.flush(out);
                let mut weak = false;
                let mut odd = None;
                for a in args {
                    match (a.name.as_deref(), &a.value) {
                        (Some("weak"), Value::Bool(b)) => weak = *b,
                        (Some("to"), Value::Str(s)) if s == "odd" || s == "even" => {
                            odd = Some(s == "odd")
                        }
                        _ => self.diag(Severity::NotImplemented, "unsupported pagebreak argument"),
                    }
                }
                self.blocks.push(Block::PageBreak { weak, odd });
            }
            "v" => {
                self.flush(out);
                if let Some(Value::Fraction(f)) = template::pos(args, 0) {
                    if f.is_finite() && *f > 0. {
                        self.blocks.push(Block::VFraction(*f));
                    } else {
                        self.diag(Severity::Error, "#v expects a positive fraction");
                    }
                } else if let Some(p) = arg_len(args, self.text.size) {
                    match template::named(args, "weak") {
                        Some(Value::Bool(true)) => self.blocks.push(Block::WeakSpace(p)),
                        None | Some(Value::Bool(false)) => self.blocks.push(Block::VSpace(p)),
                        _ => self.diag(Severity::Error, "#v weak expects a boolean"),
                    }
                } else {
                    self.diag(Severity::Error, "#v expects a length or fraction");
                }
            }
            "h" if template::named(args, "weak") == Some(&Value::Bool(true)) => {
                if let Some(Value::Length(l)) = template::pos(args, 0) {
                    out.push(Inline::WeakSpace(l.pt(st.size)));
                } else {
                    self.diag(
                        Severity::NotImplemented,
                        "expected a length for weak spacing",
                    );
                }
            }
            "h" => match template::pos(args, 0) {
                Some(Value::Fraction(f)) if *f > 0. && f.is_finite() => {
                    out.push(Inline::Fraction(*f))
                }
                Some(Value::Percent(p)) => out.push(Inline::Percent(*p)),
                Some(Value::Length(l)) => out.push(Inline::HSpace(l.pt(st.size))),
                _ => self.diag(
                    Severity::Error,
                    "#h expects a length, percentage or positive fraction",
                ),
            },
            "linebreak" => out.push(Inline::LineBreak),
            "parbreak" if args.is_empty() => self.flush(out),
            "smartquote" if self.scope.contains_key(name) => {
                self.diag(Severity::NotImplemented, "shadowed smartquote function");
            }
            "smartquote" => self.smart_quote(args, st, out),
            "upper" | "lower" => {
                let Some(v) = template::pos(args, 0) else {
                    self.diag(Severity::Error, format!("#{name} expects content"));
                    return;
                };
                let start = out.len();
                self.render(v, Some(st), out);
                for item in &mut out[start..] {
                    if let Inline::Text { text, .. } = item {
                        *text = if name == "upper" {
                            text.to_uppercase()
                        } else {
                            text.to_lowercase()
                        };
                    }
                }
            }
            "underline" | "overline" | "strike" | "highlight" => self.decorate(name, args, st, out),
            "strong" | "emph" | "text" | "link" | "smallcaps" | "hide" | "super" | "sub" => {
                self.styled(name, args, inline, out)
            }
            "title" => self.title(args, out),
            "rect" | "square" | "ellipse" | "circle" | "box" | "block" | "line" | "curve"
            | "polygon" | "polygon.regular" | "move" | "rotate" | "scale" | "skew" | "repeat" => {
                self.shape(name, args, st, out)
            }
            "heading" => self.call_heading(args, out),
            "place" | "pad" | "align" => self.container(name, args, out),
            "include" => {
                let spec = args.iter().find_map(|a| {
                    if a.name.is_none() {
                        if let Value::Str(s) = &a.value {
                            Some(s.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                });
                match spec {
                    Some(s) => self.do_include(&s, out, inline),
                    None => self.diag(Severity::Error, "#include expects a string path"),
                }
            }
            "list" | "enum" => {
                self.flush(out);
                let saved = (
                    self.list_marker.clone(),
                    self.list_layout,
                    self.numbering.clone(),
                );
                let mut items = Vec::new();
                for a in args {
                    if a.name.is_some() {
                        if name == "enum" {
                            self.set_numbering(name, a);
                        } else {
                            self.set_list(a);
                        }
                    } else {
                        items.push(vec![Node::Expr(Expr::Lit(a.value.clone()))]);
                    }
                }
                self.next_enum = None;
                self.list(&Node::List {
                    ordered: name == "enum",
                    items,
                });
                self.next_enum = None;
                (self.list_marker, self.list_layout, self.numbering) = saved;
            }
            "table" | "grid" | "stack" => self.table(name, args, out),
            _ => {
                if let Some(v) = self.call_value(name, args) {
                    self.render(&v, inline, out);
                }
            }
        }
    }

    fn table_header(&mut self, args: &[Arg]) -> Option<Value> {
        let mut repeat = None;
        let mut cells = Vec::with_capacity(args.len());
        for a in args {
            match (a.name.as_deref(), &a.value) {
                (Some("repeat"), _) if repeat.is_some() => {
                    self.diag(Severity::Error, "duplicate table.header repeat argument");
                    return None;
                }
                (Some("repeat"), Value::Bool(b)) => repeat = Some(*b),
                (Some("repeat"), _) => {
                    self.diag(Severity::Error, "table.header repeat expects a boolean");
                    return None;
                }
                (Some(key), _) => {
                    self.diag(
                        Severity::NotImplemented,
                        format!("unsupported table.header argument '{key}'"),
                    );
                    return None;
                }
                (
                    None,
                    Value::None
                    | Value::Str(_)
                    | Value::Symbol(_)
                    | Value::Bound(_)
                    | Value::Content(_)
                    | Value::Element(_),
                ) => cells.push(a.value.clone()),
                (None, _) => {
                    self.diag(Severity::Error, "table.header expects cell content");
                    return None;
                }
            }
        }
        Some(Value::TableHeader {
            cells: cells.into(),
            repeat: repeat.unwrap_or(true),
        })
    }

    /// Tables have inline cells. Unbordered grids and stacks can
    /// contain whole blocks, including lists and horizontal rules.
    fn table(&mut self, name: &str, args: &[Arg], out: &mut Vec<Inline>) {
        self.flush(out);
        let mut columns = None;
        let mut stroke = (name == "table").then_some((1., [0; 3]));
        let mut inset = if name == "table" { 5. } else { 0. };
        let mut gutter = [0.; 2];
        let mut align = self.align;
        let mut direction = Direction::Ttb;
        let mut spacing = None;
        let em = self.text.size;
        let stack_gap = |v: &Value| match v {
            Value::Length(l) if l.pt(em).is_finite() => Some(ColSpec::Fixed(l.pt(em))),
            Value::Fraction(0.) => Some(ColSpec::Fixed(0.)),
            Value::Fraction(f) if *f > 0. && f.is_finite() => Some(ColSpec::Fr(*f)),
            _ => None,
        };
        for a in args {
            match a.name.as_deref() {
                Some("columns") if name != "stack" => columns = self.col_specs(&a.value),
                Some("align") if name == "grid" => match a.value {
                    Value::Alignment(Some(h), None) => align = h.resolve(),
                    _ => self.diag(
                        Severity::NotImplemented,
                        "expected horizontal grid alignment",
                    ),
                },
                Some("dir") if name == "stack" => match a.value {
                    Value::Direction(d) => direction = d,
                    _ => self.diag(Severity::Error, "expected a stack direction"),
                },
                Some("spacing") if name == "stack" => {
                    spacing = stack_gap(&a.value);
                    if spacing.is_none() {
                        self.diag(Severity::NotImplemented, "unsupported stack spacing");
                    }
                }
                Some("inset") if name == "table" => match a.value {
                    Value::Length(l) => inset = l.pt(self.text.size),
                    _ => self.diag(
                        Severity::NotImplemented,
                        "expected a length for table inset",
                    ),
                },
                Some("stroke") if name != "stack" => match &a.value {
                    Value::Bool(true) => stroke = Some((1., [0; 3])),
                    Value::None | Value::Bool(false) => stroke = None,
                    Value::Length(l) => stroke = Some((l.pt(self.text.size), [0; 3])),
                    Value::Stroke(l, color) => stroke = Some((l.pt(self.text.size), *color)),
                    _ => self.diag(Severity::NotImplemented, "unsupported table stroke"),
                },
                Some(key @ ("gutter" | "column-gutter" | "row-gutter")) => {
                    if let Some(gap) = val_pt(&a.value, self.st.font_size) {
                        if key != "row-gutter" {
                            gutter[0] = gap;
                        }
                        if key != "column-gutter" {
                            gutter[1] = gap;
                        }
                    } else {
                        self.diag(Severity::NotImplemented, "non-length gutter");
                    }
                }
                Some(other) if name == "table" => self.diag(
                    Severity::NotImplemented,
                    format!("unsupported table argument '{other}'"),
                ),
                Some(other) => self.diag(
                    Severity::Warning,
                    format!("{name} argument '{other}' ignored"),
                ),
                None => (),
            }
        }
        let values = args.iter().filter(|a| a.name.is_none());
        if name == "stack" {
            let horizontal = matches!(direction, Direction::Ltr | Direction::Rtl);
            let mut columns = if horizontal {
                vec![]
            } else {
                vec![ColSpec::Fr(1.)]
            };
            let mut cells = Vec::new();
            // Uniform fixed spacing needs no extra tracks. Positional gaps,
            // including 0pt, suppress the default on both sides of the gap.
            if let Some(ColSpec::Fixed(w)) = spacing {
                if !values.clone().any(|a| stack_gap(&a.value).is_some()) {
                    gutter[if horizontal { 0 } else { 1 }] = w;
                    spacing = None;
                }
            }
            let outer = self.text.font;
            if self.cur_fam.is_none() && outer == FontId::Regular {
                // Consecutive auto tracks depend on the actual glyph advances.
                let family = self.fam_index("Libertinus Serif");
                self.text.font = self.try_face(family, false, false, false).unwrap_or(outer);
            }
            let mut pending = None;
            for a in values {
                let explicit = stack_gap(&a.value);
                if let Some(gap) = explicit.or(pending) {
                    match gap {
                        ColSpec::Fixed(0.) => (),
                        _ if horizontal => {
                            columns.push(gap);
                            cells.push(Vec::new());
                        }
                        ColSpec::Fixed(h) => cells.push(vec![Block::VSpace(h)]),
                        _ => self.diag(
                            Severity::NotImplemented,
                            "vertical fractional stack spacing",
                        ),
                    }
                }
                if explicit.is_some() {
                    pending = None;
                } else if matches!(
                    a.value,
                    Value::Length(_) | Value::Fraction(_) | Value::Percent(_)
                ) {
                    self.diag(Severity::NotImplemented, "unsupported stack spacing");
                } else {
                    cells.push(self.blocks_for(&a.value));
                    if horizontal {
                        columns.push(ColSpec::Auto);
                    }
                    pending = spacing;
                }
            }
            self.text.font = outer;
            self.blocks.push(Block::Grid {
                columns,
                cells,
                gutter,
                align,
                stack: Some(direction),
            });
            return;
        }
        let columns = columns.unwrap_or_else(|| vec![ColSpec::Auto]);
        if name == "grid" && stroke.is_none() {
            let cells = values.map(|a| self.blocks_for(&a.value)).collect();
            self.blocks.push(Block::Grid {
                columns,
                cells,
                gutter,
                align,
                stack: None,
            });
            return;
        }
        let mut cells = Vec::with_capacity(args.len());
        let mut header = None;
        let mut render_cell =
            |value: &Value| self.collect_inlines(|ev, cell| ev.render(value, Some(ev.text), cell));
        for a in values {
            if let Value::TableHeader {
                cells: children,
                repeat,
            } = &a.value
            {
                if name != "table" || !cells.is_empty() {
                    self.diag(
                        Severity::NotImplemented,
                        "expected a single leading table.header",
                    );
                    return;
                }
                let rows = children.len().div_ceil(columns.len()).max(1);
                header = Some(TableHeader {
                    rows,
                    repeat: *repeat,
                });
                cells.extend(children.iter().map(&mut render_cell));
                // A partial header ends its row; never pull body cells into it.
                cells.resize_with(rows * columns.len(), Vec::new);
            } else {
                cells.push(render_cell(&a.value));
            }
        }
        self.blocks.push(Block::Table {
            columns,
            cells,
            header,
            stroke,
            gutter,
            inset,
        });
    }

    /// `columns:` arg -> column specs. Int(n) -> n auto columns; an
    /// array of `auto`/lengths/`Nfr`; a bare length -> one fixed column.
    fn col_specs(&mut self, v: &Value) -> Option<Vec<ColSpec>> {
        let em = self.st.font_size;
        match v {
            Value::Int(n) => {
                if *n <= 0 || *n > 256 {
                    self.diag(Severity::Warning, format!("invalid column count {n}"));
                    Some(vec![ColSpec::Auto])
                } else {
                    Some(vec![ColSpec::Auto; *n as usize])
                }
            }
            Value::Array(vs) => {
                let mut out = Vec::new();
                for v in vs {
                    match col_spec(v, em) {
                        Some(c) => out.push(c),
                        None => self.diag(Severity::Warning, "invalid column spec"),
                    }
                }
                if out.is_empty() {
                    out.push(ColSpec::Auto);
                }
                Some(out)
            }
            Value::Length(_) => col_spec(v, em).map(|c| vec![c]),
            _ => {
                self.diag(Severity::Warning, "invalid columns value");
                None
            }
        }
    }

    // ----------------------------- set ----------------------------

    fn change_style(&mut self, next: Styles, out: &mut Vec<Inline>) {
        if !self.st.same_page(&next) {
            self.flush(out);
        }
        if !self.blocks.is_empty() {
            self.initial.get_or_insert_with(|| self.st.clone());
            self.blocks.push(Block::Style(Box::new(next.clone())));
        }
        self.st = next;
    }

    fn set_list(&mut self, arg: &Arg) {
        match (arg.name.as_deref(), &arg.value) {
            (Some("indent"), Value::Length(l)) => self.list_layout.indent = Some(*l),
            (Some("body-indent"), Value::Length(l)) => self.list_layout.body_indent = Some(*l),
            (Some("spacing"), Value::Length(l)) => self.list_layout.spacing = Some(*l),
            (Some("marker"), value) => {
                let content = self.collect_inlines(|ev, c| ev.render(value, Some(ev.text), c));
                if let [Inline::Text { text, style }] = content.as_slice() {
                    if text.chars().count() == 1 && *style == self.text {
                        self.list_marker = Some(text.clone());
                        return;
                    }
                }
                self.diag(
                    Severity::NotImplemented,
                    "expected a single list marker character",
                );
            }
            _ => self.diag(Severity::NotImplemented, "unsupported list argument"),
        }
    }

    fn do_set(&mut self, target: &str, args: &[Arg], out: &mut Vec<Inline>) {
        let prev = self.st.clone();
        match target {
            "page" | "document" if self.in_margin => {
                self.diag(
                    Severity::NotImplemented,
                    "page or document settings inside a margin",
                );
            }
            "page" => self.set_page(args),
            "text" => self.set_text(args),
            "smartquote" if !self.scope.contains_key(target) => {
                if let Some(style) = self.builtin(target, self.quotes.with(args)) {
                    self.quotes = style;
                }
            }
            "par" => self.set_par(args),
            "par.line" => {
                self.flush(out);
                self.set_line_numbers(args);
            }
            "super" | "sub" => {
                if template::pos(args, 0).is_some() {
                    self.diag(
                        Severity::Error,
                        format!("set {target} expects named arguments"),
                    );
                } else if let Some(shift) = self.shift_style(target, args) {
                    self.shift_sets.push(shift);
                }
            }
            "math.mat" | "math.vec" | "math.cases" => {
                let styles = Rc::make_mut(self.matrix_styles.get_or_insert_with(Default::default));
                if let Err(err) = styles.set(target, args) {
                    self.diag(Severity::NotImplemented, format!("{target}: {err}"));
                }
            }
            "underline" | "overline" | "strike" | "highlight" => self.set_decoration(target, args),
            "rect" | "square" | "ellipse" | "circle" | "box" | "block" | "line" | "curve"
            | "polygon" | "move" | "rotate" | "scale" | "skew" | "repeat" => {
                self.set_shape(target, args)
            }
            "align" => match template::pos(args, 0) {
                Some(Value::Alignment(h, v)) if args.len() == 1 => {
                    self.flush(out);
                    if let Some(h) = h {
                        self.align = h.resolve();
                    }
                    if v.is_some() && self.vertical_align != *v {
                        if self.vertical_align == Some(VAlign::Horizon) {
                            self.blocks.push(Block::VFraction(1.));
                        }
                        if matches!(v, Some(VAlign::Bottom | VAlign::Horizon)) {
                            self.blocks.push(Block::VFraction(1.));
                        }
                        self.vertical_align = *v;
                    }
                }
                _ => self.diag(Severity::NotImplemented, "expected alignment"),
            },
            "list" => {
                for a in args {
                    self.set_list(a);
                }
            }
            "heading" => match self.numbering.heading.apply(args) {
                Ok(None) => (),
                Ok(Some(_)) => self.diag(Severity::Error, "expected named heading settings"),
                Err(err) => self.diag(Severity::NotImplemented, err),
            },
            "enum" | "terms" => {
                self.next_enum = None;
                for a in args {
                    self.set_numbering(target, a);
                }
            }
            "document" => {
                for arg in args {
                    match (arg.name.as_deref(), &arg.value) {
                        (Some("date"), Value::None) => self.metadata.date = None,
                        (Some("date"), Value::Date(days)) => {
                            self.metadata.date = calendar::pdf_date(*days);
                            if self.metadata.date.is_none() {
                                self.diag(Severity::NotImplemented, "PDF dates before year zero");
                            }
                        }
                        (
                            Some(key @ ("title" | "description")),
                            v @ (Value::Str(_) | Value::Bound(_) | Value::None),
                        ) => {
                            let text = match v {
                                Value::None => None,
                                Value::Str(s) => Some(s.clone()),
                                _ => {
                                    let runs = self
                                        .collect_inlines(|ev, c| ev.render(v, Some(ev.text), c));
                                    Some(plain_text(&runs).trim().to_owned())
                                }
                            };
                            if key == "title" {
                                // Keep the captured markup for #title(), not just its PDF text.
                                self.document_title = text.as_ref().map(|_| Box::new(v.clone()));
                                self.metadata.title = text;
                            } else {
                                self.metadata.subject = text;
                            }
                        }
                        (Some(key @ ("author" | "keywords")), v) => {
                            let values = match v {
                                Value::Array(items) => items.as_slice(),
                                _ => std::slice::from_ref(v),
                            };
                            let mut strings = Vec::new();
                            for value in values {
                                if let Value::Str(s) = value {
                                    strings.push(s.as_str());
                                } else {
                                    self.diag(
                                        Severity::Error,
                                        format!("document {key} expects strings"),
                                    );
                                }
                            }
                            let text = (!strings.is_empty()).then(|| strings.join(", "));
                            if key == "author" {
                                self.metadata.author = text;
                            } else {
                                self.metadata.keywords = text;
                            }
                        }
                        _ => self.diag(Severity::NotImplemented, "unsupported document metadata"),
                    }
                }
            }
            _ => self.diag(
                Severity::NotImplemented,
                format!("set {target} is not implemented"),
            ),
        }
        if self.st != prev {
            let next = std::mem::replace(&mut self.st, prev);
            self.change_style(next, out);
        }
    }

    fn set_page(&mut self, args: &[Arg]) {
        let mut flipped = false;
        // Explicit width and height override the paper regardless of order.
        if let Some(paper) = template::named(args, "paper").or_else(|| template::pos(args, 0)) {
            if let Value::Str(s) = paper {
                if let Some((width, height)) = paper_size(&s.to_ascii_lowercase()) {
                    self.st.page_width = width;
                    self.st.page_height = height;
                } else {
                    self.diag(Severity::Warning, format!("unknown paper '{s}'"));
                }
            } else {
                self.diag(Severity::Warning, "page paper expects a string");
            }
        }
        for a in args {
            match a.name.as_deref() {
                Some("paper") | None => (),
                Some("flipped") => match &a.value {
                    Value::Bool(b) => flipped = *b,
                    _ => self.diag(Severity::Warning, "flipped expects a boolean"),
                },
                Some("margin") => self.set_margin(&a.value),
                Some(key @ ("header" | "footer")) => {
                    let margins = self.pending_margins.get_or_insert_with(Default::default);
                    margins[usize::from(key == "footer")] = Some(a.value.clone());
                }
                Some(
                    key @ ("numbering" | "number-align" | "header-ascent" | "footer-descent"
                    | "fill"),
                ) => {
                    self.set_page_extra(key, &a.value);
                }
                Some(key @ ("width" | "height")) => match val_pt(&a.value, self.st.font_size) {
                    Some(p) if p.is_finite() && p > 0. => {
                        if key == "width" {
                            self.st.page_width = p;
                        } else {
                            self.st.page_height = p;
                        }
                    }
                    _ => self.diag(Severity::NotImplemented, "unsupported page dimension"),
                },
                Some(other) => self.diag(
                    Severity::Warning,
                    format!("page argument '{other}' ignored"),
                ),
            }
        }
        if flipped {
            std::mem::swap(&mut self.st.page_width, &mut self.st.page_height);
        }
        // Typst scales the default 25 mm A4 margin with the shorter edge.
        let auto =
            (self.st.page_width.min(self.st.page_height) * 25. / 210. * 1000.).round() / 1000.;
        for (explicit, side) in self.explicit_margins.iter().zip([
            &mut self.st.margin_top,
            &mut self.st.margin_right,
            &mut self.st.margin_bottom,
            &mut self.st.margin_left,
        ]) {
            if !explicit {
                *side = auto;
            }
        }
    }

    fn set_page_extra(&mut self, key: &str, value: &Value) {
        let extras = Rc::make_mut(self.st.page_extras.get_or_insert_with(Rc::default));
        match (key, value) {
            ("fill", Value::None) => extras.fill = None,
            ("fill", v) => match colors::paint(v) {
                Ok(color) => extras.fill = Some(color),
                Err(err) => self.diag(Severity::NotImplemented, err),
            },
            ("numbering", Value::None) => extras.numbering = None,
            ("numbering", Value::Str(s)) => extras.numbering = Some((s.clone(), self.text)),
            ("number-align", Value::Alignment(h, v)) if *v != Some(VAlign::Horizon) => {
                extras.number_align = h.map(XAlign::resolve);
                extras.number_top = *v == Some(VAlign::Top);
            }
            ("header-ascent" | "footer-descent", _) => {
                let Some(gap) = relative(value, self.st.font_size) else {
                    self.diag(Severity::NotImplemented, "unsupported page margin gap");
                    return;
                };
                if key == "header-ascent" {
                    extras.header_ascent = Some(gap);
                } else {
                    extras.footer_descent = Some(gap);
                }
            }
            _ => self.diag(Severity::NotImplemented, format!("unsupported page {key}")),
        }
    }

    fn set_margin(&mut self, v: &Value) {
        let em = self.st.font_size;
        match v {
            Value::Auto => self.explicit_margins = [false; 4],
            Value::Length(_) | Value::Int(_) | Value::Float(_) => {
                if let Some(p) = val_pt(v, em) {
                    self.explicit_margins = [true; 4];
                    self.st.margin_top = p;
                    self.st.margin_bottom = p;
                    self.st.margin_left = p;
                    self.st.margin_right = p;
                } else {
                    self.diag(Severity::NotImplemented, "non-finite page margin");
                }
            }
            Value::Dict(ps) => {
                let mut any = false;
                for (k, vv) in ps
                    .iter()
                    .filter(|(k, _)| k == "rest")
                    .chain(ps.iter().filter(|(k, _)| matches!(k.as_str(), "x" | "y")))
                    .chain(
                        ps.iter()
                            .filter(|(k, _)| !matches!(k.as_str(), "x" | "y" | "rest")),
                    )
                {
                    let sides: &[usize] = match k.as_str() {
                        "top" => &[0],
                        "right" => &[1],
                        "bottom" => &[2],
                        "left" => &[3],
                        "x" => &[1, 3],
                        "y" => &[0, 2],
                        "rest" => &[0, 1, 2, 3],
                        _ => {
                            self.diag(Severity::Warning, format!("unknown margin key '{k}'"));
                            continue;
                        }
                    };
                    any = true;
                    for &index in sides {
                        self.explicit_margins[index] = *vv != Value::Auto;
                        if let Some(p) = val_pt(vv, em) {
                            *[
                                &mut self.st.margin_top,
                                &mut self.st.margin_right,
                                &mut self.st.margin_bottom,
                                &mut self.st.margin_left,
                            ][index] = p;
                        } else if *vv != Value::Auto {
                            self.diag(Severity::NotImplemented, "unsupported margin value");
                            break;
                        }
                    }
                }
                if !any {
                    self.diag(Severity::Warning, "could not parse page margin");
                }
            }
            _ => self.diag(Severity::Warning, "unsupported margin value"),
        }
    }

    fn set_text(&mut self, args: &[Arg]) {
        self.text = text_style(args, self.text, self);
        for a in args {
            match a.name.as_deref() {
                Some("size") | None => {
                    self.st.font_size = self.text.size;
                }
                Some("font") => match &a.value {
                    Value::Str(s) => {
                        self.st.font_family = Some(s.clone());
                        self.cur_fam = Some(self.fam_index(s));
                    }
                    Value::None => {
                        self.st.font_family = None;
                        self.cur_fam = None;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        self.par_metrics();
    }

    fn par_metrics(&mut self) {
        let size = self.st.font_size;
        // Embedded lines measure the cap height separately. Base-14's
        // baseline advance already includes that height and default leading.
        let embedded = matches!(self.text.font, FontId::Ext(_));
        self.st.line_height = if let Some(l) = self.st.leading {
            let leading = l.pt(size);
            if embedded || leading < size {
                size + leading
            } else {
                leading
            }
        } else if embedded {
            size * 1.65
        } else {
            size * 1.3082
        };
        self.st.par_spacing = match self.spacing {
            Some(l) => l.pt(size),
            None if embedded => size * 1.2,
            None => size * 0.55,
        };
    }

    fn set_par(&mut self, args: &[Arg]) {
        for a in args {
            match a.name.as_deref() {
                Some("justify") => match &a.value {
                    Value::Bool(b) => self.st.justify = *b,
                    _ => self.diag(Severity::Warning, "justify expects a boolean"),
                },
                Some(key @ ("leading" | "spacing")) => {
                    let Value::Length(len) = a.value else {
                        self.diag(Severity::Warning, format!("{key} expects a length"));
                        continue;
                    };
                    if key == "leading" {
                        self.st.leading = Some(len);
                    } else {
                        self.spacing = Some(len);
                    }
                    self.par_metrics();
                }
                Some(other) => {
                    self.diag(Severity::Warning, format!("par argument '{other}' ignored"))
                }
                None => self.diag(Severity::Warning, "positional par argument ignored"),
            }
        }
    }
}

// ------------------------- free helpers -------------------------

fn heading_scale(level: u8) -> f64 {
    match level {
        1 => 1.4,
        2 => 1.2,
        _ => 1.,
    }
}

/// Base-14 face for a (bold, italic, mono) combination.
fn base14(bold: bool, italic: bool, mono: bool) -> FontId {
    if mono {
        if bold {
            FontId::MonoBold
        } else {
            FontId::Mono
        }
    } else {
        match (bold, italic) {
            (true, true) => FontId::BoldItalic,
            (true, false) => FontId::Bold,
            (false, true) => FontId::Italic,
            (false, false) => FontId::Regular,
        }
    }
}

fn with_font(st: TextStyle, f: FontId) -> TextStyle {
    TextStyle { font: f, ..st }
}

fn relative(value: &Value, em: f64) -> Option<Rel> {
    match value {
        Value::Percent(p) if p.is_finite() => Some(Rel::Ratio(*p)),
        Value::Length(l) if l.pt(em).is_finite() => Some(Rel::Pt(l.pt(em))),
        Value::Relative { ratio, pt, em: e } => {
            let pt = pt + e * em;
            pt.is_finite().then_some(Rel::Mixed { ratio: *ratio, pt })
        }
        _ => None,
    }
}

fn val_pt(v: &Value, em: f64) -> Option<f64> {
    match v {
        Value::Length(l) => Some(l.pt(em)),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) if f.is_finite() => Some(*f),
        _ => None,
    }
}

/// First positional length-ish argument.
fn arg_len(args: &[Arg], em: f64) -> Option<f64> {
    args.iter()
        .filter(|a| a.name.is_none())
        .find_map(|a| val_pt(&a.value, em))
}

/// Int/Float -> f64.
fn scalar(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// Truthiness for bare `#if x`: non-none, non-false, non-zero.
fn truthy(v: &Value) -> bool {
    match v {
        Value::None => false,
        Value::Bool(b) => *b,
        Value::Int(i) => *i != 0,
        Value::Float(f) => *f != 0.0,
        _ => true,
    }
}

/// Built-in type names used by type() and diagnostics.
fn kind(v: &Value) -> &'static str {
    match v {
        Value::None => "none",
        Value::Auto => "auto",
        Value::Type(_) => "type",
        Value::Label(_) => "label",
        Value::Color(_) | Value::Channels(..) => "color",
        Value::Gradient(_) => "gradient",
        Value::Symbol(_) => "symbol",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Angle(_) => "angle",
        Value::Date(_) => "datetime",
        Value::Duration(_) => "duration",
        Value::Length(_) => "length",
        Value::Relative { .. } => "relative",
        Value::Stroke(..) | Value::GradientStroke(..) => "stroke",
        Value::Percent(_) => "ratio",
        Value::Fraction(_) => "fraction",
        Value::Alignment(..) => "alignment",
        Value::Direction(_) => "direction",
        Value::Version(_) => "version",
        Value::Expr(_) => "expression",
        Value::Function(_) | Value::ColorSpace(_) => "function",
        Value::Str(_) => "str",
        Value::Bytes(_) => "bytes",
        Value::Content(_)
        | Value::Bound(_)
        | Value::TableHeader { .. }
        | Value::Element(_)
        | Value::CurveStep(_) => "content",
        Value::Array(_) => "array",
        Value::Dict(_) => "dictionary",
        Value::Arguments(_) => "arguments",
    }
}

/// `columns:` element -> ColSpec.
fn col_spec(v: &Value, em: f64) -> Option<ColSpec> {
    match v {
        Value::Auto => Some(ColSpec::Auto),
        Value::Str(s) if s.trim() == "auto" => Some(ColSpec::Auto),
        Value::Fraction(f) if f.is_finite() && *f > 0. => Some(ColSpec::Fr(*f)),
        Value::Length(l) => Some(ColSpec::Fixed(l.pt(em))),
        Value::Int(i) => Some(ColSpec::Fr(*i as f64)),
        Value::Float(f) if f.is_finite() => Some(ColSpec::Fr(*f)),
        _ => None,
    }
}

/// The name an `#import "spec"` module binds under.
fn module_stem(spec: &str) -> String {
    if spec.starts_with('@') {
        spec.rsplit('/')
            .next()
            .and_then(|s| s.split(':').next())
            .unwrap_or("module")
            .to_string()
    } else {
        Path::new(spec)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("module")
            .to_string()
    }
}

/// Style modifications for `#text(..)[..]`.
fn text_style(args: &[Arg], mut st: TextStyle, cx: &mut Ev) -> TextStyle {
    for (i, a) in args.iter().enumerate() {
        match a.name.as_deref() {
            Some("size" | "weight") if matches!(a.value, Value::Float(f) if !f.is_finite()) => {
                cx.diag(Severity::NotImplemented, "non-finite text style");
            }
            None if matches!(
                a.value,
                Value::Color(_) | Value::Channels(..) | Value::Gradient(_)
            ) =>
            {
                cx.fill(&mut st, &a.value)
            }
            Some("size") | None => {
                match val_pt(&a.value, st.size) {
                    Some(p) if p.is_finite() => st.size = p,
                    None if a.name.is_none() => (), // trailing content
                    _ => cx.diag(Severity::NotImplemented, "unsupported text size"),
                }
            }
            Some("weight") => {
                let b = match &a.value {
                    Value::Str(s) => s.eq_ignore_ascii_case("bold"),
                    Value::Int(i) => *i >= 600,
                    Value::Float(f) => *f >= 600.0,
                    _ => false,
                };
                st.font = cx.vary(st.font, Some(b), None, None);
            }
            Some("fill") => cx.fill(&mut st, &a.value),
            Some(key @ ("tracking" | "spacing")) => {
                if template::named(&args[..i], key).is_some() {
                    cx.diag(Severity::Error, format!("duplicate text {key}"));
                    continue;
                }
                match a.value {
                    Value::Length(l) if l.pt(st.size).is_finite() => cx.paint(&mut st, |p| {
                        let spec = p.spacing.get_or_insert_default();
                        if key == "tracking" {
                            spec.tracking = l;
                        } else {
                            spec.words = Coordinate::Length(l);
                        }
                    }),
                    Value::Percent(r) if key == "spacing" && r.is_finite() => {
                        cx.paint(&mut st, |p| {
                            p.spacing.get_or_insert_default().words = Coordinate::Ratio(r);
                        });
                    }
                    _ => cx.diag(Severity::Error, format!("invalid text {key}")),
                }
            }
            Some("baseline") if template::named(&args[..i], "baseline").is_some() => {
                cx.diag(Severity::Error, "duplicate text baseline");
            }
            Some("baseline") => match a.value {
                Value::Length(l) if l.pt(st.size).is_finite() => {
                    cx.paint(&mut st, |p| p.baseline = Some(l))
                }
                _ => cx.diag(Severity::Error, "text baseline expects a length"),
            },
            Some("lang") => cx.set_language(&mut st, &a.value),
            Some("ligatures") if a.value == Value::Bool(false) => (),
            Some("font") => match &a.value {
                Value::Str(f) => {
                    st.font = cx.vary(st.font, None, None, Some(f));
                }
                _ => cx.diag(Severity::Warning, "text font expects a string"),
            },
            Some("style") => match &a.value {
                Value::Str(s) if s.eq_ignore_ascii_case("italic") => {
                    st.font = cx.vary(st.font, None, Some(true), None);
                }
                _ => cx.diag(Severity::Warning, "text style expects a string"),
            },
            Some(other) => cx.diag(
                Severity::Warning,
                format!("text argument '{other}' ignored"),
            ),
        }
    }
    if st.spacing(&cx.paints).is_some()
        && cx.st.font_family.is_none()
        && template::named(args, "font").is_none()
    {
        cx.measure_default(&mut st);
    }
    st
}

fn paper_size(name: &str) -> Option<(f64, f64)> {
    match name {
        "letter" | "us-letter" => return Some((612., 792.)),
        "us-legal" => return Some((612., 1008.)),
        "us-tabloid" => return Some((792., 1224.)),
        _ => (),
    }
    // Each size's height is the width of the previous sheet, in millimetres.
    let (edges, index): (&[u16], usize) = if let Some(n) = name.strip_prefix('a') {
        (
            &[1189, 841, 594, 420, 297, 210, 148, 105, 74, 52, 37, 26, 18],
            n.parse().ok()?,
        )
    } else if let Some(n) = name.strip_prefix("iso-b") {
        (
            &[1000, 707, 500, 353, 250, 176, 125, 88, 62],
            n.parse::<usize>().ok()?.checked_sub(1)?,
        )
    } else {
        let n = name.strip_prefix("iso-c")?;
        (
            &[458, 324, 229, 162, 114, 81, 57],
            n.parse::<usize>().ok()?.checked_sub(3)?,
        )
    };
    let pair = edges.get(index..)?.get(..2)?;
    let points = |mm: u16| (f64::from(mm) * 72. / 25.4 * 100.).round() / 100.;
    Some((points(pair[1]), points(pair[0])))
}

/// Convert a run of nodes to inline content under a base style.
fn inlines(nodes: &[Node], mut st: TextStyle, out: &mut Vec<Inline>, cx: &mut Ev) {
    let sets = cx.decoration_sets.len();
    let shifts = cx.shift_sets.len();
    let quotes = cx.quotes.clone();
    for n in nodes {
        if !cx.rules.is_empty() && cx.transform(n, Some(st), out) {
            continue;
        }
        match n {
            Node::Text(s) => out.push(Inline::Text {
                text: s.clone(),
                style: st,
            }),
            Node::Quoted { text, marks } => cx.quoted(text, marks, st, out),
            Node::LineBreak => out.push(Inline::LineBreak),
            Node::Strong(ch) => {
                let f = cx.vary(st.font, Some(true), None, None);
                inlines(ch, with_font(st, f), out, cx);
            }
            Node::Emph(ch) => {
                let f = cx.vary(st.font, None, Some(true), None);
                inlines(ch, with_font(st, f), out, cx);
            }
            Node::Raw { text, block } => {
                if *block {
                    cx.diag(Severity::NotImplemented, "raw block inside inline content");
                }
                out.push(Inline::Text {
                    text: text.clone(),
                    style: TextStyle {
                        font: FontId::Mono,
                        ..st
                    },
                });
            }
            Node::Parbreak => {
                cx.open_quotes.clear();
                out.push(Inline::LineBreak);
            }
            Node::Heading { .. } | Node::List { .. } | Node::Enumerated(_) | Node::Terms(_) => cx
                .diag(
                    Severity::NotImplemented,
                    "block-level construct inside inline content",
                ),
            Node::Expr(e) => cx.inline_expr(e, &mut st, out),
        }
    }
    cx.quotes = quotes;
    cx.shift_sets.truncate(shifts);
    cx.decoration_sets.truncate(sets);
}

fn repr(v: &Value) -> String {
    match v {
        Value::Str(s) => format!("{s:?}"),
        Value::Float(f) if f.is_nan() => "float.nan".into(),
        Value::Float(f64::INFINITY) => "float.inf".into(),
        Value::Float(f64::NEG_INFINITY) => "-float.inf".into(),
        Value::Float(f) => format!("{f:?}"),
        Value::Version(v) => {
            let parts = v.0.iter().map(u32::to_string).collect();
            format!("version{}", collection_repr(parts, false))
        }
        _ => value_str(v),
    }
}

fn collection_repr(parts: Vec<String>, singleton: bool) -> String {
    let joined = parts.join(", ");
    if joined.len() > 50 || joined.contains('\n') {
        format!("(\n  {},\n)", parts.join(",\n").replace('\n', "\n  "))
    } else if singleton {
        format!("({joined},)")
    } else {
        format!("({joined})")
    }
}

fn value_str(v: &Value) -> String {
    match v {
        Value::Type(name @ ("none" | "auto")) => format!("type({name})"),
        Value::Type(s) | Value::Symbol(s) => (*s).to_owned(),
        Value::Label(name) => format!("<{name}>"),
        Value::Auto => "auto".into(),
        Value::Color([r, g, b]) => format!("rgb(\"#{r:02x}{g:02x}{b:02x}\")"),
        Value::Channels(s, c) => colors::display(*s, *c),
        Value::ColorSpace(s) => s.name().into(),
        Value::Str(s) => s.clone(),
        Value::Bytes(data) => format!("bytes({})", data.len()),
        Value::Int(i) => format!("{i}"),
        Value::Float(f) => binary::display_float(*f),
        Value::Angle(rad) => format!("{}deg", (rad.to_degrees() * 100.).round() / 100.),
        Value::Bool(b) => format!("{b}"),
        Value::Relative { ratio, pt, em } => format!(
            "{} + {}",
            value_str(&Value::Percent(*ratio)),
            value_str(&Value::Length(Length::from_parts(*pt, *em)))
        ),
        Value::Length(l) => {
            let round = |n: f64| {
                if n.fract() == 0. {
                    n
                } else {
                    (n * 100.).round() / 100.
                }
            };
            match l {
                Length::Em(0.) => "0pt".into(),
                Length::Pt(p) => format!("{}pt", round(*p)),
                Length::Em(e) => format!("{}em", round(*e)),
                Length::Mixed(p, e) => format!("{}pt + {}em", round(*p), round(*e)),
            }
        }
        Value::Fraction(f) => format!("{f}fr"),
        Value::Percent(p) => format!("{}%", (p * 10000.).round() / 100.),
        Value::Alignment(x, y) => types::alignment(*x, *y),
        Value::Direction(d) => d.name().into(),
        Value::Version(v) => v.0.iter().map(u32::to_string).collect::<Vec<_>>().join("."),
        Value::Function(_)
        | Value::Gradient(_)
        | Value::Date(_)
        | Value::Duration(_)
        | Value::Stroke(..)
        | Value::GradientStroke(..)
        | Value::CurveStep(_)
        | Value::Expr(_)
        | Value::Bound(_)
        | Value::TableHeader { .. }
        | Value::Element(_) => kind(v).to_owned(),
        Value::Array(vs) => collection_repr(vs.iter().map(repr).collect(), vs.len() == 1),
        Value::Arguments(args) => format!(
            "arguments{}",
            collection_repr(
                args.iter()
                    .map(|a| {
                        match &a.name {
                            Some(k) => format!("{k}: {}", repr(&a.value)),
                            None => repr(&a.value),
                        }
                    })
                    .collect(),
                false
            )
        ),
        Value::Dict(ps) if ps.is_empty() => "(:)".into(),
        Value::Dict(ps) => collection_repr(
            ps.iter()
                .map(|(k, v)| format!("{k}: {}", repr(v)))
                .collect(),
            false,
        ),
        Value::Content(ns) => ns
            .iter()
            .filter_map(|n| {
                if let Node::Text(t) = n {
                    Some(t.as_str())
                } else {
                    None
                }
            })
            .collect(),
        Value::None => "none".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No fonts resolve — family requests fall back to base-14.
    struct NoFonts;
    impl FaceRegistry for NoFonts {
        fn resolve(&mut self, _: &str, _: bool, _: bool, _: bool) -> Option<FontId> {
            None
        }
    }

    fn run_env(nodes: Vec<Node>, base: &Path) -> (Document, Vec<Diag>) {
        let mut reg = NoFonts;
        let mut loaded = HashSet::new();
        let mut env = EvalEnv {
            base_dir: base,
            registry: &mut reg,
            depth: 0,
            loaded: &mut loaded,
        };
        let mut d = Vec::new();
        let doc = eval(nodes, &mut d, &mut env);
        (doc, d)
    }

    fn run(nodes: Vec<Node>) -> (Document, Vec<Diag>) {
        run_env(nodes, Path::new("."))
    }

    /// Parse + eval a source string rooted at `base`.
    fn run_src(src: &str, base: &Path) -> (Document, Vec<Diag>) {
        let (nodes, mut d) = crate::syntax::parse(src);
        let (doc, ed) = run_env(nodes, base);
        d.extend(ed);
        (doc, d)
    }

    /// All rendered text of a document, concatenated.
    fn all_text(doc: &Document) -> String {
        let mut s = String::new();
        fn walk(v: &[Inline], s: &mut String) {
            for i in v {
                if let Inline::Text { text, .. } = i {
                    s.push_str(text);
                }
            }
        }
        for b in &doc.blocks {
            match b {
                Block::Paragraph { content, .. } | Block::Heading { content, .. } => {
                    walk(content, &mut s)
                }
                Block::List { items, .. } => items.iter().for_each(|i| walk(&i.content, &mut s)),
                Block::Table { cells, .. } => cells.iter().for_each(|c| walk(c, &mut s)),
                _ => {}
            }
        }
        s
    }

    fn named(name: &str, value: Value) -> Arg {
        Arg {
            name: Some(name.to_string()),
            value,
        }
    }

    fn pos(value: Value) -> Arg {
        Arg { name: None, value }
    }

    fn letv(name: &str, value: Rhs) -> Node {
        Node::Expr(Expr::Let {
            name: name.into(),
            value,
        })
    }

    #[test]
    fn decorations_reject_unknown_options_and_malformed_arguments() {
        for src in [
            "#set overline(dash: true)",
            "#set underline([body])",
            "#underline(stroke: none)[text]",
            "#underline(evade: 1)[text]",
            "#strike(evade: false)[text]",
            "#strike(stroke: -1pt)[text]",
            "#overline(1pt)[text]",
            "#overline(extent: 1pt, extent: 2pt)[text]",
            "#highlight(offset: 1pt)[text]",
            "#highlight(top-edge: \"bounds\")[text]",
            "#highlight(bottom-edge: \"ascender\")[text]",
            "#highlight(stroke: (dash: \"dotted\"))[text]",
            "#highlight(fill: blue)",
        ] {
            let (_, diags) = run_src(src, Path::new("."));
            assert!(!diags.is_empty(), "accepted {src}");
        }
    }

    #[test]
    fn eval_paragraphs_and_styles() {
        let (doc, d) = run(vec![
            Node::Text("Hello ".into()),
            Node::Strong(vec![Node::Text("bold".into())]),
            Node::Emph(vec![Node::Strong(vec![Node::Text("both".into())])]),
            Node::Parbreak,
            Node::Text("second".into()),
        ]);
        assert!(d.is_empty());
        assert_eq!(doc.blocks.len(), 2);
        let Block::Paragraph { content, align } = &doc.blocks[0] else {
            panic!()
        };
        assert_eq!(*align, HAlign::Left);
        assert_eq!(content.len(), 3);
        let Inline::Text { text, style } = &content[1] else {
            panic!()
        };
        assert_eq!(text, "bold");
        assert_eq!(style.font, FontId::Bold);
        assert_eq!(style.size, 11.0);
        let Inline::Text { style, .. } = &content[2] else {
            panic!()
        };
        assert_eq!(style.font, FontId::BoldItalic);
    }

    #[test]
    fn eval_block_nodes() {
        let (doc, _) = run(vec![
            Node::Text("intro".into()),
            Node::Heading {
                level: 2,
                body: vec![Node::Text("T".into())],
            },
            Node::List {
                ordered: true,
                items: vec![vec![Node::Text("a".into())], vec![Node::Text("b".into())]],
            },
            Node::Raw {
                text: "x\ny".into(),
                block: true,
            },
            Node::Raw {
                text: "code".into(),
                block: false,
            },
        ]);
        assert_eq!(doc.blocks.len(), 5);
        assert!(matches!(doc.blocks[0], Block::Paragraph { .. }));
        assert!(matches!(doc.blocks[1], Block::Heading { level: 2, .. }));
        assert!(matches!(&doc.blocks[2], Block::List { items, .. } if items[0].marker == "1."));
        assert!(matches!(doc.blocks[3], Block::RawBlock { .. }));
        // trailing inline raw becomes its own paragraph in Mono.
        let Block::Paragraph { content, .. } = &doc.blocks[4] else {
            panic!()
        };
        let Inline::Text { style, .. } = &content[0] else {
            panic!()
        };
        assert_eq!(style.font, FontId::Mono);
    }

    #[test]
    fn eval_set_page_text_par() {
        let (doc, d) = run(vec![
            Node::Expr(Expr::Set {
                condition: None,
                target: "page".into(),
                args: vec![
                    named("paper", Value::Str("us-letter".into())),
                    named("flipped", Value::Bool(true)),
                    named("margin", Value::Length(Length::Pt(36.0))),
                ],
            }),
            Node::Expr(Expr::Set {
                condition: None,
                target: "text".into(),
                args: vec![named("size", Value::Length(Length::Pt(14.0)))],
            }),
            Node::Expr(Expr::Set {
                condition: None,
                target: "par".into(),
                args: vec![
                    named("justify", Value::Bool(true)),
                    named("leading", Value::Length(Length::Pt(4.0))),
                    named("spacing", Value::Length(Length::Pt(12.0))),
                ],
            }),
        ]);
        assert!(d.is_empty());
        assert_eq!(doc.styles.page_width, 792.0);
        assert_eq!(doc.styles.page_height, 612.0);
        assert_eq!(doc.styles.margin_left, 36.0);
        assert_eq!(doc.styles.margin_top, 36.0);
        assert_eq!(doc.styles.font_size, 14.0);
        assert!(doc.styles.justify);
        // leading 4 < size 14 -> line_height = 14 + 4
        assert_eq!(doc.styles.line_height, 18.0);
        assert_eq!(doc.styles.par_spacing, 12.0);
    }

    #[test]
    fn eval_set_margin_dict() {
        let (doc, _) = run(vec![Node::Expr(Expr::Set {
            condition: None,
            target: "page".into(),
            args: vec![named(
                "margin",
                Value::Dict(vec![
                    ("x".into(), Value::Length(Length::Pt(10.0))),
                    ("top".into(), Value::Length(Length::Pt(20.0))),
                ]),
            )],
        })]);
        assert_eq!(doc.styles.margin_left, 10.0);
        assert_eq!(doc.styles.margin_right, 10.0);
        assert_eq!(doc.styles.margin_top, 20.0);
        assert_eq!(doc.styles.margin_bottom, 70.866); // unchanged
    }

    #[test]
    fn eval_let_and_var() {
        let (doc, d) = run(vec![
            letv("x", Rhs::Lit(Value::Str("hi".into()))),
            letv("n", Rhs::Lit(Value::Length(Length::Pt(12.0)))),
            Node::Text("say ".into()),
            Node::Expr(Expr::Var { name: "x".into() }),
            Node::Text(" at ".into()),
            Node::Expr(Expr::Var { name: "n".into() }),
            Node::Expr(Expr::Var {
                name: "missing".into(),
            }),
        ]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].severity, Severity::Warning);
        let Block::Paragraph { content, .. } = &doc.blocks[0] else {
            panic!()
        };
        let texts: Vec<&str> = content
            .iter()
            .filter_map(|i| {
                if let Inline::Text { text, .. } = i {
                    Some(text.as_str())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(texts, ["say ", "hi", " at ", "12pt"]);
    }

    #[test]
    fn eval_functions() {
        let (doc, d) = run(vec![
            Node::Expr(Expr::Func {
                name: "lorem".into(),
                args: vec![pos(Value::Int(5))],
                content: None,
            }),
            Node::Expr(Expr::Func {
                name: "v".into(),
                args: vec![pos(Value::Length(Length::Pt(24.0)))],
                content: None,
            }),
            Node::Expr(Expr::Func {
                name: "pagebreak".into(),
                args: vec![],
                content: None,
            }),
            Node::Expr(Expr::Func {
                name: "strong".into(),
                args: vec![],
                content: Some(vec![Node::Text("B".into())]),
            }),
            Node::Expr(Expr::Func {
                name: "h".into(),
                args: vec![pos(Value::Length(Length::Pt(8.0)))],
                content: None,
            }),
            Node::Expr(Expr::Func {
                name: "frobnicate".into(),
                args: vec![],
                content: Some(vec![Node::Text("dropped".into())]),
            }),
        ]);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].severity, Severity::NotImplemented);
        assert!(d[0].message.contains("frobnicate"));
        let Block::Paragraph { content, .. } = &doc.blocks[0] else {
            panic!()
        };
        let Inline::Text { text, .. } = &content[0] else {
            panic!()
        };
        assert_eq!(text, "Lorem ipsum dolor sit amet.");
        assert!(matches!(doc.blocks[1], Block::VSpace(v) if v == 24.0));
        assert!(matches!(
            doc.blocks[2],
            Block::PageBreak {
                weak: false,
                odd: None
            }
        ));
        let Block::Paragraph { content, .. } = &doc.blocks[3] else {
            panic!()
        };
        let Inline::Text { style, .. } = &content[0] else {
            panic!()
        };
        assert_eq!(style.font, FontId::Bold);
        assert!(matches!(content[1], Inline::HSpace(w) if w == 8.0));
    }

    #[test]
    fn eval_text_and_align() {
        let (doc, _) = run(vec![
            Node::Expr(Expr::Func {
                name: "text".into(),
                args: vec![
                    named("size", Value::Length(Length::Pt(20.0))),
                    named("weight", Value::Str("bold".into())),
                ],
                content: Some(vec![Node::Text("big".into())]),
            }),
            Node::Parbreak,
            Node::Expr(Expr::Func {
                name: "align".into(),
                args: vec![pos(Value::Alignment(Some(XAlign::Center), None))],
                content: Some(vec![Node::Text("mid".into())]),
            }),
        ]);
        let Block::Paragraph { content, .. } = &doc.blocks[0] else {
            panic!()
        };
        let Inline::Text { style, .. } = &content[0] else {
            panic!()
        };
        assert_eq!(style.size, 20.0);
        assert_eq!(style.font, FontId::Bold);
        let Block::Paragraph { align, .. } = &doc.blocks[1] else {
            panic!()
        };
        assert_eq!(*align, HAlign::Center);
    }

    #[test]
    fn eval_unknown_set_and_font() {
        let (_doc, d) = run(vec![
            Node::Expr(Expr::Set {
                condition: None,
                target: "grid".into(),
                args: vec![],
            }),
            Node::Expr(Expr::Set {
                condition: None,
                target: "text".into(),
                args: vec![named("font", Value::Str("Comic Sans".into()))],
            }),
        ]);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].severity, Severity::NotImplemented);
        assert_eq!(d[1].severity, Severity::Warning);
    }

    // ------------------- new-language tests -------------------

    #[test]
    fn context_reuses_bindings_but_reads_each_placement_style() {
        let (doc, d) = run_src(
            r#"#let prefix = "old:"
            #let tag = context prefix + text.lang
            #let prefix = "new:"
            #let size = context text.size * 2
            #tag/#size
            #set text(lang: "DE", size: 12pt)
            #tag/#size *#text(lang: "fr", size: 2em)[#tag/#size]* #tag/#size
            #let text = (lang: "shadow", size: 1pt)
            #context [#text.lang/#text.size]"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            all_text(&doc).trim(),
            "old:en/22pt old:de/24pt old:fr/48pt old:de/24pt shadow/1pt"
        );
    }

    #[test]
    fn context_keeps_outer_lookups_lexical_through_show_and_captured_content() {
        let (doc, d) = run_src(
            r#"#let wrap(body) = { set text(lang: "fr"); upper(body) }
            #set text(lang: "de")
            #context [#show: wrap
            #text.lang/#context text.lang]
            #context [#let x = [#text.lang/#context text.lang];#text(lang: "fr")[#context x]]
            #context text.lang"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "DE/FR de/fr de");
    }

    #[test]
    fn context_resolves_relative_lengths_only_at_conversion() {
        let (doc, d) = run_src(
            r#"#let mixed = (3pt + 2em) * 2 - 1em
            #let absolute() = mixed.to-absolute()
            #let read = context absolute()
            #set text(size: 12pt)
            #read/#context (1em == text.size)/#context (1em.to-absolute() == text.size)
            #context [#set text(size: 6pt);#absolute()/#read/#context length.to-absolute(1em)]
            #context (1cm).to-absolute()/#context (2.54cm.to-absolute() == 1in)"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            all_text(&doc).trim(),
            "42pt/false/true 42pt/24pt/6pt 28.35pt/true"
        );
    }

    #[test]
    fn heading_calls_share_markup_levels_styles_and_the_document_counter() {
        let (doc, d) = run_src(
            r#"#set heading(offset: 1, depth: 3, numbering: "1.1")
            = Markup
            #heading(offset: 2, depth: 2)[Call]
            #heading(level: 1, depth: 7, numbering: "I.")[#context counter(heading).display()]
            #heading(numbering: none)[Unnumbered]
            #show heading.where(level: 2): set align(center)
            #heading(depth: 1)[Child]
            #set heading(level: 2)
            === Other
            #heading(level: auto, offset: 0)[Default depth]
            #heading(level: 7)[Deep]"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        let headings: Vec<_> = doc
            .blocks
            .iter()
            .map(|block| {
                let Block::Heading {
                    level,
                    content,
                    align,
                    ..
                } = block
                else {
                    panic!("{block:?}");
                };
                (*level, *align, plain_text(content))
            })
            .collect();
        use HAlign::{Center, Left};
        assert_eq!(
            headings,
            [
                (2, Left, "0.1 Markup".into()),
                (4, Left, "0.1.0.1 Call".into()),
                (1, Left, "I. 1".into()),
                (4, Left, "Unnumbered".into()),
                (2, Center, "1.1 Child".into()),
                (2, Center, "1.2 Other".into()),
                (3, Left, "1.2.1 Default depth".into()),
                (7, Left, "1.2.1.0.0.0.1 Deep".into()),
            ]
        );
    }

    #[test]
    fn invalid_or_unsupported_heading_fields_stay_diagnostic() {
        for src in [
            "#heading()",
            "#heading(3)",
            "#heading([a])[b]",
            "#heading(body: [a])",
            "#heading(depth: 0)[a]",
            "#heading(offset: -1)[a]",
            "#heading(level: 0)[a]",
            "#heading(level: 256)[a]",
            "#heading(offset: 254, depth: 2)[a]",
            "#heading(depth: 2, depth: 3)[a]",
            "#heading(level: 1.5)[a]",
            "#heading(bookmarked: 1)[a]",
            "#heading(outlined: auto)[a]",
            "#heading(supplement: [Chapter])[a]",
            "#heading(hanging-indent: 0pt)[a]",
            "#set heading(depth: auto)\n= Title",
            "#outline()\n= Title",
            "See @intro",
        ] {
            let (_, d) = run_src(src, Path::new("."));
            assert!(!d.is_empty(), "{src}");
        }
    }

    #[test]
    fn context_heading_size_applies_default_before_show_set_rules() {
        let (doc, d) = run_src(
            r#"#text(20pt)[= #context text.size]
            #show heading: set text(size: 2em)
            = #context text.size
            #show heading: set text(size: 11pt)
            = #context text.size"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "28pt30.8pt11pt");
    }

    #[test]
    fn context_snapshots_the_current_numbered_heading() {
        let (doc, d) = run_src(
            r#"#let count = context counter(heading).get()
            = Unnumbered
            #count/#context counter(heading).display("I")
            #set heading(numbering: "1.")
            #context [= #context text.size #count
            #counter(heading).get()/#count]
            == Child
            #context counter(heading).display()/#context counter(heading).get().last()
            = Next
            #context counter(heading).display("I")"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        let lines: Vec<_> = doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Heading { content, .. } | Block::Paragraph { content, .. } => {
                    Some(plain_text(content).trim().to_owned())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            lines,
            [
                "Unnumbered",
                "(0,)/N",
                "1. 15.4pt (1,)",
                "(0,)/(1,)",
                "1.1. Child",
                "1.1./1",
                "2. Next",
                "II"
            ]
        );
    }

    #[test]
    fn smart_quotes_use_rendered_context_and_placement_language() {
        for (src, expected) in [
            (
                r#""Work" and 'don't' aren't 5'6"."#,
                "“Work” and ‘don’t’ aren’t 5′6″.",
            ),
            (
                r#""He said 'go'..." "*Work*" *"Work"---now...*"#,
                "“He said ‘go’…” “Work” “Work”—now…",
            ),
            ("\"unclosed\n\n5\"", "“unclosed5″"),
            (
                r#"#let q = ["*C'est* 'ici'"]
                #q #text(lang: "DE")[#q] #text(lang: "fr")[#q] #text(lang: "es")[#q]"#,
                "“C’est ‘ici’” „C’est ‚ici‘“ «\u{202f}C’est “ici”\u{202f}» «C’est “ici”»",
            ),
            (
                r#"#set text(lang: "de")
                "Hi #text(lang: "fr")["X" 'Y'] Z" *Peter*'s #text[5]'6" "12""#,
                "„Hi «\u{202f}X\u{202f}» “Y” Z“ Peter’s 5′6″ „12“",
            ),
            (
                r#"#set text(lang: "de")
                “keep” ‘this’ \"x\" \'y\' \u{22} "smart" `"raw"` #"\"code\"""#,
                "“keep” ‘this’ \"x\" 'y' \" „smart“ \"raw\" \"code\"",
            ),
            (
                r#"#set text(lang: "de")
                #let q = [']
                I#q;m #q;gut#q #text[1]#q"#,
                "I’m ‚gut‘ 1′",
            ),
        ] {
            let (doc, d) = run_src(src, Path::new("."));
            assert!(d.is_empty(), "{src}: {d:?}");
            assert_eq!(all_text(&doc).trim(), expected, "{src}");
        }
    }

    #[test]
    fn smart_quote_configuration_is_scoped_and_automatic_pairs_reset() {
        let (doc, d) = run_src(
            r#"#set text(lang: "de")
            #set smartquote(alternative: true)
            "A" *#set smartquote(enabled: false);"B" don't 5'6"* 'C'
            #set smartquote(quotes: "()")
            "D" #[#set smartquote(quotes: (single: ("[[", "]]"), double: auto));'E' "F"] "G"
            #set smartquote(quotes: auto, double: false)
            #let q = smartquote()
            #q;H#q "I" #smartquote(double: true, quotes: "[]")J#smartquote(double: true)
            #text(lang: "fr")["K" 'L']"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            all_text(&doc).trim(),
            "»A« \"B\" don't 5'6\" ›C‹ (D) [[E]] »F« (G) ›H‹ »I« [J« “K” ‘L’"
        );
    }

    #[test]
    fn smart_quotes_do_not_leak_into_independent_content() {
        let (doc, d) = run_src(
            "\"a #box[\"inner] b\"\n\n= \"Title\n5\"\n\n- \"a\n- 2\"\n\n#table([\"b], [3\"])",
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc), "“a  b”“Title5″“a2″“b3″");
    }

    #[test]
    fn smart_quotes_reject_unsupported_configuration() {
        for src in [
            "#set smartquote(enabled: 0)",
            "#set smartquote(alternative: auto)",
            "#set smartquote(quotes: \"abc\")",
            "#set smartquote(quotes: (double: (\"one\",)))",
            "#set smartquote(quotes: (single: (\"one\", 1)))",
            "#set smartquote(quotes: (both: \"ab\"))",
            "#set smartquote(quotes: (single: auto, single: auto))",
            "#set smartquote(double: true, double: false)",
            "#smartquote(\"abc\")",
            "#smartquote(unknown: true)",
            "#let smartquote = 1\n#smartquote()",
            "#let smartquote = 1\n#set smartquote(enabled: false)",
        ] {
            let (_, d) = run_src(src, Path::new("."));
            assert!(!d.is_empty(), "accepted {src}");
        }
    }

    #[test]
    fn context_does_not_guess_unavailable_styles_locations_or_shaping() {
        for src in [
            "#text.lang",
            "#let body = [#text.size]\n#context body",
            "#context text.lang #text.size",
            "#(1em).to-absolute()",
            "#context (1em).to-absolute(2pt)",
            "#context (1e308em).to-absolute()",
            "#context text.font",
            "#context here().page()",
            "#context counter(page).get()",
            "#counter(heading).get()",
            "#context counter(heading).final()",
            "#context counter(heading).display(both: true)",
            "#let heading = 1\n#context counter(heading).get()",
            "#set page(header: [#context counter(heading).get()])\nBody",
            "#set text(lang: \"ar\")\n#context text.lang",
            "#set text(lang: \"de\", region: \"CH\")\n\"Quote\"",
            "#text(lang: \"fr\", dir: rtl)[bonjour]",
            "#text(lang: \"fr\", size: 50%)[#context text.size]",
        ] {
            let (_, d) = run_src(src, Path::new("."));
            assert!(!d.is_empty(), "{src}");
        }
    }

    #[test]
    fn eval_arith_and_fields() {
        let (doc, d) = run_src(
            "#let n = 4\n#let m = n * 3\n#let d = (a: 7)\n#let x = d.a\n#let s = \"he\" + \"llo\"\nm=#m x=#x s=#s",
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "m=12 x=7 s=hello");
    }

    #[test]
    fn arithmetic_overflow_does_not_render_as_literal_inf() {
        for source in ["#(1e308 * 10)", "#(1e308pt * 10)"] {
            let (doc, diags) = run_src(source, Path::new("."));
            assert_eq!(diags[0].severity, Severity::NotImplemented);
            assert!(all_text(&doc).is_empty());
        }
    }

    #[test]
    fn eval_bin_in_markup() {
        let (doc, d) = run_src("#let a = 20\na + 1 = #a + 1", Path::new("."));
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "a + 1 = 20 + 1");
    }

    #[test]
    fn eval_if() {
        let (doc, d) = run_src(
            "#if 2 > 1 [yes] else [no]\n#if not false [t]\n#if x [a] else [b]",
            Path::new("."),
        );
        assert_eq!(d.len(), 1); // undefined 'x' warning
        assert_eq!(all_text(&doc), "yes t b");
    }

    #[test]
    fn conditional_return_keeps_values_typed_and_skips_the_tail() {
        let (doc, d) = run_src(
            r#"#let pick(n) = {
                if n < 0 { return 2 * n + 7 } else if n == 0 { return 8 }
                n + 10
            }
            #let first(xs) = {
                let (threshold, fallback) = (1, 4)
                for x in xs {
                    if x == 0 { missing() }
                    if x > threshold { return pick(x) }
                }
                return fallback
                missing()
            }
            #(pick(-1) + pick(0)) #first((1, 3, 0)) #first((1,))"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "13 13 4");
    }

    #[test]
    fn bare_return_keeps_output_but_explicit_none_discards_it() {
        let (doc, d) = run_src(
            r#"#let label(n) = {
                "a"
                if n == 1 { "b"; return // stop here
                    missing() }
                if n == 2 { return none }
                "c"
            }
            #let row(hide) = { if hide { return }; [visible] }
            #repr(label(1)) #repr(label(2)) #repr(label(3)) #row(true)#row(false)"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "\"ab\" none \"ac\" visible");
    }

    #[test]
    fn return_stops_at_the_innermost_function_and_restores_scope() {
        let (doc, d) = run_src(
            r#"#let x = "outer"
            #let wrap(x) = {
                let inner(n) = { if n > 0 { return n * 2 }; 0 }
                let xs = (1, 2).map(n => { if n == 1 { return 3 }; inner(n) })
                let y = { if xs.sum() == 7 { let x = "local"; return [#x] }; missing() }
                missing()
            }
            #wrap("inside") #x"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "local outer");
    }

    #[test]
    fn return_in_content_happens_before_capturing_or_rendering_it() {
        let (doc, d) = run_src(
            r#"#let choose(n) = [before#if n > 0 { return n };after]
            #let f() = { [discard]; let x = [*#return 3;*]; missing() }
            #let g() = [#if true [#1 #2]#return]
            #(choose(2) + f()) #choose(0) #g()"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "5 beforeafter 1 2");
    }

    #[test]
    fn nested_return_finishes_the_current_expression_not_the_next_statement() {
        let (doc, d) = run_src(
            r#"#let f() = { "a" + { "b"; return }; missing() }
            #let g() = { return { return 3 }; missing() }
            #let h() = { let sub(x: {return 4}) = x; missing() }
            #f() #(g() + h())"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "ab 7");
    }

    #[test]
    fn bare_return_retains_styled_loop_content_without_leaking_style() {
        let (doc, d) = run_src(
            r#"#let f() = {
                let size = 18pt
                set text(size: size)
                for i in (1, 2, 3) { if i == 3 { return }; [#i] }
                missing()
            }
            #f()X"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "12X");
        let sizes: Vec<_> = doc
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph { content, .. } => Some(content),
                _ => None,
            })
            .flatten()
            .filter_map(|i| match i {
                Inline::Text { style, text } if !text.trim().is_empty() => Some(style.size),
                _ => None,
            })
            .collect();
        assert_eq!(sizes, [18., 18., 11.]);
    }

    #[test]
    fn return_requires_an_active_function_not_a_content_scope() {
        for src in [
            "#return 1",
            "#{return}",
            "#if true { return 2 }",
            "#strong[#return]",
            "#let f(x: {return 1}) = x",
        ] {
            let (_, d) = run_src(src, Path::new("."));
            assert!(
                d.iter().any(|e| e.severity == Severity::Error
                    && e.message.contains("cannot return outside")),
                "{src}: {d:?}"
            );
        }
        let (_, d) = run_src("#if false { return 1 }", Path::new("."));
        assert!(d.is_empty(), "{d:?}");
    }

    #[test]
    fn eval_for() {
        let (doc, d) = run_src(
            "#for x in (1, 2, 3) [#x]\n#for (i, v) in (\"a\", \"b\") [#i:#v;]\n#for k in (z: 1) [#k]",
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        // An unescaped semicolon terminates the preceding markup expression.
        assert_eq!(all_text(&doc), "123 0:a1:b z");
    }

    #[test]
    fn eval_table_grid() {
        let (doc, d) = run_src(
            "#table(columns: 2, [a], [b], [c], [d])\n#grid(columns: (1fr, auto), [x])",
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        let tables: Vec<&Block> = doc
            .blocks
            .iter()
            .filter(|b| matches!(b, Block::Table { .. } | Block::Grid { .. }))
            .collect();
        assert_eq!(tables.len(), 2);
        let Block::Table {
            columns,
            cells,
            stroke,
            ..
        } = tables[0]
        else {
            panic!()
        };
        assert_eq!(columns.len(), 2);
        assert_eq!(cells.len(), 4);
        assert_eq!(*stroke, Some((1., [0; 3])));
        let Block::Grid { columns, cells, .. } = tables[1] else {
            panic!()
        };
        assert_eq!(columns, &[ColSpec::Fr(1.0), ColSpec::Auto]);
        assert_eq!(cells.len(), 1);
    }

    #[test]
    fn table_header_keeps_bound_cells_and_pads_its_last_row() {
        let (doc, d) = run_src(
            r#"#let title = "Amount"
               #let head = table.header[*#title*][Ingredient][Units]
               #let title = "Changed"
               #table(columns: 2, head, [360g], [Baking flour])"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        let [Block::Table { header, cells, .. }] = doc.blocks.as_slice() else {
            panic!()
        };
        assert_eq!(
            *header,
            Some(TableHeader {
                rows: 2,
                repeat: true
            })
        );
        assert_eq!(cells.len(), 6);
        assert!(cells[3].is_empty());
        assert_eq!(all_text(&doc), "AmountIngredientUnits360gBaking flour");
        assert!(matches!(&cells[0][0], Inline::Text { style, .. } if style.font == FontId::Bold));
        assert!(
            matches!(&cells[1][0], Inline::Text { style, .. } if style.font == FontId::Regular)
        );
    }

    #[test]
    fn table_header_diagnoses_invalid_options_and_placement() {
        for (src, message) in [
            ("#table(table.header(repeat: 1)[A])", "boolean"),
            (
                "#table(table.header(repeat: true, repeat: false)[A])",
                "duplicate",
            ),
            ("#table(table.header(level: 2)[A])", "level"),
            ("#table(table.header(42))", "content"),
            ("#table(table.header(table.header[A]))", "content"),
            ("#table([A], table.header[B])", "leading"),
            ("#table(table.header[A], table.header[B])", "leading"),
            ("#grid(table.header[A])", "direct argument"),
            ("#table.header[A]", "direct argument"),
            ("#table(fill: red, table.header[A])", "fill"),
        ] {
            let (_, d) = run_src(src, Path::new("."));
            assert!(
                d.iter().any(
                    |diag| diag.message.contains(message) && diag.severity != Severity::Warning
                ),
                "{src}: {d:?}"
            );
        }
    }

    #[test]
    fn eval_array_dict_display() {
        let (doc, d) = run_src(
            "#let a = (1, \"x\")\n#let d = (k: 2)\n#a / #d",
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "(1, \"x\") / (k: 2)");
    }

    #[test]
    fn callbacks_distinguish_pairs_from_multiple_arguments() {
        let (doc, d) = run_src(
            r#"
#let scale = 3
#let mul = ((a, b)) => (a + b) * scale
#let scale = 100
#let data = (1, 2, 3).zip((5, 6))
#data.map(mul) / #data.fold(1, (s, (x, y)) => s + x * y)
#(12, 4, 2).reduce((a, b) => a - b) / #().fold(7, calc.max) / #repr(().reduce(calc.min))
#((x, y: 4) => x + y)(5) / #((x => y => x + y)(3))(7)
"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "(18, 24) / 18 6 / 7 / none 9 / 10");
    }

    #[test]
    fn destructuring_spreads_sinks_and_forwarding() {
        let (doc, d) = run_src(
            r#"
#let (a, ..middle, (_, z)) = (1, 2, 3, (4, 5))
#let d = (x: 3, ..(x: 7, y: 8), z: z)
#let (y, x: n, ..rest) = d
#let unpack(first, ..args, last) = (first, args.pos(), last, args.named())
#let forward(..items) = unpack(..items)
#forward(a, ..middle, n, ..rest) / #y / #(: ..rest, ..none)
#arguments(0, x: 1, 2)
"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            all_text(&doc).trim(),
            "(1, (2, 3), 7, (z: 5)) / 8 / (z: 5) arguments(0, x: 1, 2)"
        );
    }

    #[test]
    fn key_functions_sort_stably_and_preserve_dictionary_names() {
        let (doc, d) = run_src(
            r#"
#let xs = ("z", " bb ", "aa", "bb", "a")
#let sorted = xs.dedup(key: str.trim)
  .sorted(key: s => s.trim().len(), by: (x, y) => x >= y)
#sorted.map(str.trim).join(", ", last: " and ")
#((1, 3), (2, 0), (1, 2)).sorted()
#(x: 3, y: 2, z: 1).filter(calc.odd).map(x => x * x)
#arguments(0, x: 1, 2).filter(v => v > 0).map(v => v + 3)
"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            all_text(&doc).trim(),
            "bb, aa, z and a ((1, 2), (1, 3), (2, 0)) (x: 9, z: 1) arguments(x: 4, 5)"
        );
    }

    #[test]
    fn collection_assignment_and_membership_use_local_bindings() {
        let (doc, d) = run_src(
            r#"
#let xs = (1, 2)
#let before = () => xs
#(xs.at(-1) = 4)#xs.pop() / #before() / #xs
#let d = (:)
#(d.a = 1)#d.insert("b", 2)#if "b" in d and 3 not in xs [#d]
#{let x = 3; let y = 2; (x, y) = (y, x); [#x/#y]}
"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            all_text(&doc)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            "4 / (1, 2) / (1,) (a: 1, b: 2) 2/3"
        );
    }

    #[test]
    fn assignments_cross_blocks_but_not_shadowing_or_function_boundaries() {
        let (doc, d) = run_src(
            r#"#let n = 1
#let before = () => n
#if true { n = n + 1; let n = 20; n = 30 }
#for i in (3, 4) { n = n + i }
#before() / #n"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "1 / 9");
        let (_, d) = run_src(
            "#let n = 1; #let write() = { n = 0 }; #write()",
            Path::new("."),
        );
        assert!(d.iter().any(|d| d.message.contains("not a local binding")));
    }

    #[test]
    fn static_string_methods_and_multiline_callbacks() {
        let (doc, d) = run_src(
            r#"
#("é!".codepoints()
   .map(str.to-unicode)) / #str.len("é!")
"#,
            Path::new("."),
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "(233, 33) / 3");
    }

    #[test]
    fn callbacks_reject_incompatible_values_instead_of_losing_items() {
        for src in [
            "#let (a,b) = (1,)",
            "#let (a, b) = (1, 2, 3)",
            "#let (k: x) = (a: 1)",
            "#(1, ..(a: 2))",
            "#(: ..(1,))",
            "#(1,2).map((x,y) => x + y)",
            "#(1,2).map(((x,y)) => x)",
            "#(1,2).zip((3,), exact: true)",
            "#(1,2).sorted(by: (x,y) => x - y)",
            "#(\"ab\",).map(str.to-unicode)",
            "#let d = (:); #(d.at(\"missing\") = 1)",
            "#range(200).fold(0, (acc, _) => (acc,))",
        ] {
            let (_, d) = run_src(src, Path::new("."));
            assert!(!d.is_empty(), "{src}");
        }
    }

    #[test]
    fn eval_include_and_import() {
        let dir = std::env::temp_dir().join(format!("typrst-eval-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lib.typ"),
            "#let greeting = \"hello\"\n#let n = 41\n",
        )
        .unwrap();
        std::fs::write(dir.join("part.typ"), "Included text.").unwrap();

        // `#import "lib.typ"` binds the module under its stem.
        let (doc, d) = run_src("#import \"lib.typ\"\n#lib.greeting #lib.n", &dir);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "hello 41");

        // `: items` binds members directly.
        let (doc, d) = run_src("#import \"lib.typ\": greeting\n#greeting!", &dir);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "hello!");

        // `*` binds every member.
        let (doc, d) = run_src("#import \"lib.typ\": *\n#greeting/#n", &dir);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc).trim(), "hello/41");

        // missing member warns.
        let (_doc, d) = run_src("#import \"lib.typ\": nope", &dir);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].severity, Severity::Warning);

        // `#include` splices blocks.
        let (doc, d) = run_src("Before #include \"part.typ\" after.", &dir);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(all_text(&doc), "Before Included text. after.");

        // missing file errors.
        let (_doc, d) = run_src("#include \"missing.typ\"", &dir);
        assert!(d.iter().any(|x| x.severity == Severity::Error));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eval_import_cycle() {
        let dir = std::env::temp_dir().join(format!("typrst-cyc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.typ"), "#import \"b.typ\"\n#let x = 1").unwrap();
        std::fs::write(dir.join("b.typ"), "#import \"a.typ\"\n#let y = 2").unwrap();
        let (_doc, d) = run_src("#import \"a.typ\"", &dir);
        assert!(d.iter().any(|x| x.message.contains("cyclic")), "{d:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eval_font_registry() {
        // Registry that resolves every family to successive Ext faces.
        struct Faces(Vec<(String, bool, bool, bool)>);
        impl FaceRegistry for Faces {
            fn resolve(&mut self, f: &str, b: bool, i: bool, m: bool) -> Option<FontId> {
                self.0.push((f.to_string(), b, i, m));
                Some(FontId::Ext(self.0.len() as u16 - 1))
            }
        }
        let (nodes, _) = crate::syntax::parse(
            "#set text(font: \"Fira\")\nplain *bold* _it_ #sym.dash.em $dash.em$",
        );
        let mut reg = Faces(Vec::new());
        let mut loaded = HashSet::new();
        let mut env = EvalEnv {
            base_dir: Path::new("."),
            registry: &mut reg,
            depth: 0,
            loaded: &mut loaded,
        };
        let mut d = Vec::new();
        let doc = eval(nodes, &mut d, &mut env);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(doc.styles.font_family.as_deref(), Some("Fira"));
        // regular + bold + italic combos resolved through the registry.
        assert!(reg.0.contains(&("Fira".into(), false, false, false)));
        assert!(reg.0.contains(&("Fira".into(), true, false, false)));
        assert!(reg.0.contains(&("Fira".into(), false, true, false)));
        let Block::Paragraph { content, .. } = &doc.blocks[0] else {
            panic!()
        };
        let Inline::Text { style, .. } = &content[0] else {
            panic!()
        };
        assert!(matches!(style.font, FontId::Ext(_)));
        let dash_faces: Vec<_> = content
            .iter()
            .filter_map(|run| match run {
                Inline::Text { text, style } if text == "—" => Some(style.font),
                _ => None,
            })
            .collect();
        let [text, FontId::Ext(math)] = dash_faces.as_slice() else {
            panic!("{dash_faces:?}")
        };
        assert_eq!(*text, style.font);
        assert_eq!(reg.0[*math as usize].0, "NewCMMath-Book");
    }
}
