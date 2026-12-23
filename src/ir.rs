//! Shared intermediate representations — the contract between the parser
//! (`syntax`), the evaluator (`eval`), the layout engine (`layout`) and the
//! exporters (`pdf`, `svg`). Everything passes through these types.
use crate::math::{Equation, Formula};

/// Byte-offset span into the source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// Diagnostic severity. Following the flash-tex philosophy, constructs we
/// recognize but do not implement are reported, never silently dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    NotImplemented,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::NotImplemented => "not implemented",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Diag {
    pub severity: Severity,
    pub span: Option<Span>,
    pub message: String,
}

impl Diag {
    pub fn new(severity: Severity, span: Option<Span>, message: impl Into<String>) -> Self {
        Self {
            severity,
            span,
            message: message.into(),
        }
    }
}

// ------------------------- AST (parser output) -------------------------

/// A parsed markup node. Block- and inline-level nodes share one type;
/// the evaluator resolves the distinction.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    /// A run of literal text. Newlines inside a paragraph are already
    /// normalized to spaces by the parser.
    Text(String),
    /// Byte offsets of unescaped ASCII quotes. Keep words like `don't` in
    /// one run, without reserving sentinel characters in literal text.
    Quoted { text: String, marks: Vec<usize> },
    /// A forced line break (`\` in markup, or `#linebreak()`).
    LineBreak,
    /// `*strong*`
    Strong(Vec<Node>),
    /// `_emph_`
    Emph(Vec<Node>),
    /// `=`, `==`, ... heading with level 1..=6.
    Heading { level: u8, body: Vec<Node> },
    /// Bullet (`-`) or enumeration (`+`) list.
    List {
        ordered: bool,
        items: Vec<Vec<Node>>,
    },
    /// An explicit number resets the counter for following `+` items.
    Enumerated(Vec<(Option<usize>, Vec<Node>)>),
    /// `/ term: description` pairs.
    Terms(Vec<(Vec<Node>, Vec<Node>)>),
    /// Raw code: `` `inline` `` (block=false) or a fenced ``` block.
    Raw { text: String, block: bool },
    /// Explicit paragraph boundary (a blank line).
    Parbreak,
    /// A `#`-expression.
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// `#set page(...)`, `#set text(...)`, `#set par(...)`, ...
    Set {
        target: String,
        args: Vec<Arg>,
        condition: Option<Box<Cmp>>,
    },
    /// `#let name = value` where value is a literal, a variable
    /// reference, or a simple binary expression.
    Let {
        name: String,
        value: Rhs,
    },
    Destructure {
        pattern: Pattern,
        value: Box<Rhs>,
    },
    Function {
        name: String,
        params: Vec<Param>,
        body: std::rc::Rc<Rhs>,
    },
    Show {
        selector: Option<String>,
        level: Option<u8>,
        transform: Box<Expr>,
    },
    /// `#name` — a bound variable reference.
    Var {
        name: String,
    },
    /// `$dash.em$` uses the equation face, unlike `#sym.dash.em`.
    MathSymbol(String),
    Equation(std::rc::Rc<Formula>),
    /// `#func(args)` with optional trailing `[content]`.
    Func {
        name: String,
        args: Vec<Arg>,
        content: Option<Vec<Node>>,
    },
    /// `#import "path"` / `#import "@preview/pkg:1.0.0": a, b` /
    /// `#import "x.typ": *`. `items` lists (source, local) names; `all` is the
    /// `*` wildcard; neither means the module binds under its file stem.
    Import {
        path: String,
        alias: Option<Box<str>>,
        items: Vec<(String, String)>,
        all: bool,
    },
    /// `#if cond [..] else if cond [..] else [..]`.
    If {
        arms: Vec<(Cmp, Vec<Node>)>,
        els: Option<Vec<Node>>,
    },
    /// Evaluate at placement, with the styles at the start of the body.
    Context(Vec<Node>),
    /// `#for x in expr [..]` — `vars` is 1 name, or 2 for `(k, v)` pairs.
    For {
        vars: Vec<String>,
        iter: Box<Rhs>,
        body: Vec<Node>,
    },
    /// A bare literal in markup: `#"str"`, `#12pt`, ...
    Lit(Value),
    /// Keep the parsed operands boxed so prose nodes stay compact.
    Bin {
        lhs: Box<Rhs>,
        op: ArithOp,
        rhs: Box<Rhs>,
    },
}

/// Right-hand side of a binding, condition, or iteration.
#[derive(Debug, Clone, PartialEq)]
pub enum Rhs {
    Lit(Value),
    Var(String),
    Call {
        name: String,
        args: Vec<Arg>,
    },
    Apply {
        callee: Box<Rhs>,
        args: Vec<Arg>,
    },
    Assign {
        target: Pattern,
        value: Box<Rhs>,
    },
    Code(Vec<Node>),
    /// A block with a possible non-local exit must run before content is rendered.
    Flow {
        nodes: Vec<Node>,
        markup: bool,
    },
    /// A bare return keeps the accumulated output; `return none` discards it.
    Return(Option<Box<Rhs>>),
    Condition(Box<Cmp>),
    Lambda {
        params: Vec<Param>,
        body: std::rc::Rc<Rhs>,
    },
    /// Keep spreads unevaluated. Plain literals still use Array and Dict.
    Collection {
        items: Vec<Arg>,
        dict: bool,
    },
    Field {
        receiver: Box<Rhs>,
        name: String,
    },
    Method {
        receiver: Box<Rhs>,
        name: String,
        args: Vec<Arg>,
    },
    /// A unary sign is not multiplication: `-` flips even a NaN's sign bit.
    Signed(i64, Box<Rhs>),
    /// Binary operation: `a + b`, `n * 2`, ...
    Bin {
        lhs: Box<Rhs>,
        op: ArithOp,
        rhs: Box<Rhs>,
    },
}

/// Comparison in `#if`/`#while` conditions.
#[derive(Debug, Clone, PartialEq)]
pub struct Cmp {
    pub lhs: Rhs,
    pub op: CmpOp,
    pub rhs: Rhs,
    /// Unary `not` applied to the comparison.
    pub negated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Truthy,
    And,
    Or,
    In,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CmpOp {
    pub fn matches(self, order: std::cmp::Ordering) -> bool {
        match self {
            Self::Eq => order.is_eq(),
            Self::Ne => order.is_ne(),
            Self::Lt => order.is_lt(),
            Self::Le => order.is_le(),
            Self::Gt => order.is_gt(),
            Self::Ge => order.is_ge(),
            Self::Truthy | Self::And | Self::Or | Self::In => unreachable!(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    /// `None` for positional args, `Some(name)` for `name: value`.
    pub name: Option<String>,
    pub value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    Rgb,
    Luma,
    Cmyk,
    LinearRgb,
    Hsl,
    Hsv,
    Oklab,
    Oklch,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    Pos(Pattern),
    Named(String, Value),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Bind(String),
    Destructure(Vec<Pattern>),
    Field(String, Box<Pattern>),
    Sink(String),
    At {
        base: String,
        key: Box<Value>,
        insert: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Auto,
    Type(&'static str),
    Label(String),
    Symbol(&'static str),
    Gradient(std::rc::Rc<Gradient>),
    Color([u8; 3]),
    /// Non-byte channels retain their precision and space until painted.
    Channels(ColorSpace, [f32; 4]),
    ColorSpace(ColorSpace),
    Bool(bool),
    Int(i64),
    Float(f64),
    Angle(f64),    // Radians.
    Date(i32),     // Days since the Unix epoch.
    Duration(i64), // Seconds.
    Length(Length),
    // Resolve em at the use site and the ratio at layout time.
    Relative {
        ratio: f64,
        pt: f64,
        em: f64,
    },
    Stroke(Length, [u8; 3]),
    // Keep the uncommon compound stroke out of every argument and value.
    GradientStroke(std::rc::Rc<(Length, std::rc::Rc<Gradient>)>),
    CurveStep(std::rc::Rc<CurveStep>),
    Fraction(f64),
    Percent(f64),
    Alignment(Option<XAlign>, Option<VAlign>),
    Direction(Direction),
    Version(Version),
    Expr(Box<Rhs>),
    Function(std::rc::Rc<Function>),
    Bound(std::rc::Rc<Content>),
    /// Preserve cell boundaries and captured content until the surrounding
    /// table supplies its column count and text style.
    TableHeader {
        cells: std::rc::Rc<[Value]>,
        repeat: bool,
    },
    /// A show rule can render the element itself or inspect its fields.
    Element(std::rc::Rc<Element>),
    /// String literal.
    Str(String),
    /// Immutable binary data, shared across bindings and captures.
    Bytes(std::rc::Rc<[u8]>),
    /// `[...]` markup passed as an argument.
    Content(Vec<Node>),
    /// `(1, 2, 3)` array literal.
    Array(Vec<Value>),
    /// `(a: 1, b: 2)` dictionary literal.
    Dict(Vec<(String, Value)>),
    /// Arguments preserve the interleaving of positional and named values.
    Arguments(Vec<Arg>),
}

/// A call only writes its local bindings. Copying the entire captured
/// environment per callback would make `xs.map(...)` quadratic in xs.
pub type Scope = std::rc::Rc<Bindings>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bindings {
    pub local: std::collections::HashMap<String, Value>,
    pub outer: Option<Scope>,
    /// Assignments can cross a block boundary, but not a closure capture.
    pub block: bool,
}

impl Bindings {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.local
            .get(key)
            .or_else(|| self.outer.as_ref()?.get(key))
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        if let Some(value) = self.local.get_mut(key) {
            return Some(value);
        }
        if !self.block {
            return None;
        }
        std::rc::Rc::make_mut(self.outer.as_mut()?).get_mut(key)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Ltr,
    Rtl,
    Ttb,
    Btt,
}

/// `start` and `end` are distinct from physical sides until layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XAlign {
    Start,
    Left,
    Center,
    Right,
    End,
}

/// Keep explicit zeros for display and indexing, but not for comparisons.
#[derive(Debug, Clone)]
pub struct Version(pub std::rc::Rc<[u32]>);

impl Version {
    fn significant(&self) -> &[u32] {
        let len = self.0.iter().rposition(|&n| n != 0).map_or(0, |i| i + 1);
        &self.0[..len]
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.significant() == other.significant()
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.significant().partial_cmp(other.significant())
    }
}

#[derive(Debug, PartialEq)]
pub struct Element {
    pub body: Value,
    pub level: Option<Value>,
}

#[derive(Debug, PartialEq)]
pub struct Function {
    pub params: Vec<Param>,
    /// Closures keep the parsed body and capture their own bindings.
    pub body: std::rc::Rc<Rhs>,
    pub scope: Scope,
    pub dir: std::path::PathBuf,
}

/// The enclosing `context` stays fixed even if its body changes styles
/// or contains more headings. A nested `context` takes a new snapshot.
#[derive(Debug, PartialEq)]
pub struct Context {
    pub size: f64,
    pub lang: &'static str,
    pub headings: Vec<usize>,
    pub numbering: Option<std::rc::Rc<str>>,
}

/// Caller bindings and lexical context travel with content passed to a
/// template, while rendering styles come from where the template inserts it.
#[derive(Debug, PartialEq)]
pub struct Content {
    pub nodes: Vec<Node>,
    pub scope: Scope,
    pub dir: std::path::PathBuf,
    pub context: Option<std::rc::Rc<Context>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// Absolute length in PostScript points (1/72 in). The parser converts
    /// mm/cm/in to this.
    Pt(f64),
    /// Font-relative; resolves against the current text size.
    Em(f64),
    /// Do not resolve mixed lengths until their em base is known.
    Mixed(f64, f64),
}

impl Length {
    pub fn from_parts(pt: f64, em: f64) -> Self {
        if em == 0. {
            Self::Pt(pt)
        } else if pt == 0. {
            Self::Em(em)
        } else {
            Self::Mixed(pt, em)
        }
    }

    pub fn parts(self) -> (f64, f64) {
        match self {
            Self::Pt(p) => (p, 0.),
            Self::Em(e) => (0., e),
            Self::Mixed(p, e) => (p, e),
        }
    }

    /// Resolve to points given the em base font size in pt.
    pub fn pt(&self, em_base: f64) -> f64 {
        match *self {
            Length::Pt(p) => p,
            Length::Em(e) => e * em_base,
            Length::Mixed(p, e) => p + e * em_base,
        }
    }
}

// ------------------- Evaluated document (eval output) -------------------

/// Resolved page and text configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Styles {
    pub page_width: f64,  // pt
    pub page_height: f64, // pt
    pub margin_top: f64,
    pub margin_bottom: f64,
    pub margin_left: f64,
    pub margin_right: f64,
    pub page_extras: Option<std::rc::Rc<PageExtras>>,
    pub font_size: f64,          // pt
    pub line_height: f64,        // pt, baseline to baseline
    pub leading: Option<Length>, // Resolve em against the line's text size.
    pub par_spacing: f64,        // pt of vertical space between paragraphs
    pub justify: bool,
    pub line_numbers: Option<std::rc::Rc<LineNumbers>>,
    /// Requested font family from `#set text(font: "..")`. `None` means
    /// the built-in base-14 serif stack (Times). A `Some` is resolved
    /// through the font database during eval.
    pub font_family: Option<String>,
}

impl Default for Styles {
    fn default() -> Self {
        // A4, 2.5cm margins, 11pt text — matching typst's defaults closely
        // enough for the supported subset.
        Self {
            page_width: 595.276,  // 210mm
            page_height: 841.890, // 297mm
            margin_top: 70.866,   // 2.5cm
            margin_bottom: 70.866,
            margin_left: 70.866,
            margin_right: 70.866,
            page_extras: None,
            font_size: 11.0,
            line_height: 14.39, // measured baseline-to-baseline in typst output
            leading: None,
            par_spacing: 6.05, // measured block gap in typst output
            justify: false,
            line_numbers: None,
            font_family: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineNumbers {
    pub pattern: Option<String>,
    pub style: TextStyle,
    pub per_page: bool,
    pub right: bool,
    pub align: Option<HAlign>,
    pub clearance: Option<Length>,
}

impl Styles {
    pub fn same_page(&self, other: &Self) -> bool {
        self.page_width == other.page_width
            && self.page_height == other.page_height
            && self.margin_left == other.margin_left
            && self.margin_right == other.margin_right
            && self.margin_top == other.margin_top
            && self.margin_bottom == other.margin_bottom
            && self.page_extras == other.page_extras
    }
}

/// Absent on ordinary pages. An explicit header or footer, even an empty
/// one, overrides the automatic page number on that side of the page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageExtras {
    pub fill: Option<[u8; 3]>,
    pub header: Option<Vec<MarginBranch>>,
    pub footer: Option<Vec<MarginBranch>>,
    pub header_ascent: Option<Rel>,
    pub footer_descent: Option<Rel>,
    pub numbering: Option<(String, TextStyle)>,
    pub number_align: Option<HAlign>,
    pub number_top: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarginBranch {
    pub condition: Option<(CmpOp, i64)>,
    pub align: HAlign,
    pub content: Vec<Inline>,
}

/// Percentages use the size of the containing frame or page margin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rel {
    Pt(f64),
    Ratio(f64),
    Mixed { ratio: f64, pt: f64 },
}

impl Rel {
    pub fn resolve(self, base: f64) -> f64 {
        match self {
            Self::Pt(v) => v,
            Self::Ratio(r) => r * base,
            Self::Mixed { ratio, pt } => ratio * base + pt,
        }
    }
}

/// Horizontal alignment for a block (`#align(..)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Horizon,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    pub content: Vec<Inline>,
    pub marker: String,
    pub style: TextStyle,
    pub depth: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ListLayout {
    pub indent: Option<Length>,
    pub body_indent: Option<Length>,
    pub spacing: Option<Length>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShapeKind {
    Rect,
    Square,
    Ellipse,
    Circle,
    Block,
    Box,
    Repeat { gap: f64, justify: bool },
    Transform(Box<Transform>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transform {
    pub op: TransformOp,
    pub origin: (HAlign, VAlign),
    pub reflow: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformOp {
    Move([Rel; 2]),
    Rotate(f64),
    /// Ratios multiply the natural size, lengths specify a target size,
    /// and `auto` (None) copies the factor on the other axis.
    Scale([Option<Rel>; 2]),
    Skew([f64; 2]),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub paint: Fill,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f64,
    /// None entries are dots, sized to the final stroke thickness.
    pub dash: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start: [Rel; 2],
    pub end: Option<[Rel; 2]>,
    pub length: Rel,
    pub angle: f64,
    pub stroke: Stroke,
    pub align: HAlign,
    pub above: Option<f64>,
    pub below: Option<f64>,
}

/// A segment can be created before a text size change and reused in several
/// curves. Keep its em units until the curve itself is styled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Coordinate {
    Length(Length),
    Ratio(f64),
}

impl Coordinate {
    pub fn at(self, em: f64) -> Rel {
        match self {
            Self::Length(l) => Rel::Pt(l.pt(em)),
            Self::Ratio(r) => Rel::Ratio(r),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Auto,
    None,
    Point([Coordinate; 2]),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CurveStep {
    Move([Coordinate; 2], bool),
    Line([Coordinate; 2], bool),
    Quad(Control, [Coordinate; 2], bool),
    Cubic(Control, Option<[Coordinate; 2]>, [Coordinate; 2], bool),
    Close { smooth: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    pub steps: Vec<CurveStep>,
    pub em: f64,
    pub fill: Option<Fill>,
    pub even_odd: bool,
    pub stroke: Option<Stroke>,
    pub align: HAlign,
    pub above: Option<f64>,
    pub below: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    Solid([u8; 3]),
    Cmyk([u8; 4]),
    Linear(std::rc::Rc<Gradient>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub angle: f64,
    pub colors: GradientColors,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GradientColors {
    /// Equally spaced samples, interpolated before gamut clipping.
    Rgb(Vec<[u8; 3]>),
    /// Two ink endpoints. PDF interpolates directly in DeviceCMYK.
    Cmyk([[u8; 4]; 2]),
}

impl Gradient {
    pub fn axis(&self, x: f64, y: f64, w: f64, h: f64) -> [f64; 4] {
        let (dy, dx) = self.angle.sin_cos();
        let len = dx.abs() * w + dy.abs() * h;
        let x = x + (w - len * dx) / 2.;
        let y = y + (h - len * dy) / 2.;
        [x, y, x + dx * len, y + dy * len]
    }
}

/// Boxed in both flows. Sizes are relative to the parent, insets to the
/// resulting frame, and outsets affect only the ink. Sides are clockwise
/// from top; radii are clockwise from top-left.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    pub width: Option<Rel>,
    pub height: Option<Rel>,
    pub fraction: f64,
    pub baseline: Rel,
    pub align: HAlign,
    pub inset: [Rel; 4],
    pub outset: [Rel; 4],
    pub radius: [Rel; 4],
    pub fill: Option<Fill>,
    pub stroke: [Option<Stroke>; 4],
    pub above: Option<f64>,
    pub below: Option<f64>,
    pub breakable: bool,
    /// A shape with no body has a default size, unlike an empty body `[]`.
    pub body: Option<Vec<Block>>,
}

/// Block-level evaluated content, ready for layout.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph {
        content: Vec<Inline>,
        align: HAlign,
    },
    Equation(Box<Equation>),
    Heading {
        level: u8,
        /// Size for block spacing, excluding the built-in heading scale.
        em: f64,
        content: Vec<Inline>,
        align: HAlign,
        /// Plain title before a show rule changes its appearance, or None if hidden.
        title: Option<String>,
    },
    Bookmark {
        level: u8,
        title: Option<String>,
    },
    List {
        items: Vec<ListItem>,
        layout: ListLayout,
    },
    /// Fenced code block; text is the verbatim content.
    RawBlock {
        text: String,
    },
    /// Explicit vertical space, in pt (`#v(..)`).
    VSpace(f64),
    WeakSpace(f64),
    VFraction(f64),
    Style(Box<Styles>),
    Shape(Box<Shape>),
    Segment(Box<Segment>),
    Curve(Box<Curve>),
    Line {
        length: ColSpec,
        stroke: f64,
        color: [u8; 3],
    },
    Place {
        align: HAlign,
        vertical: Option<VAlign>,
        dx: f64,
        dy: f64,
        body: Vec<Block>,
    },
    Frame {
        /// Top, right, bottom, left. Keep the four relative lengths off
        /// the hot path for plain paragraphs.
        inset: Box<[Rel; 4]>,
        auto_width: bool,
        above: Option<f64>,
        below: Option<f64>,
        body: Vec<Block>,
    },
    /// A parity constraint may insert a blank page after pagination.
    PageBreak {
        weak: bool,
        odd: Option<bool>,
    },
    /// Unpadded cells with their own flow, including lists and rules.
    Grid {
        columns: Vec<ColSpec>,
        cells: Vec<Vec<Block>>,
        gutter: [f64; 2],
        align: HAlign,
        /// A stack is a single row or column in source order. Direction
        /// affects the positions of the cells, never their drawing order.
        stack: Option<Direction>,
    },
    /// `#table(..)` / `#grid(..)` evaluated to rows of cells.
    /// Cells are row-major inline content; `columns` describes each
    /// column's width spec. Row/col spans are out of scope for now.
    Table {
        columns: Vec<ColSpec>,
        cells: Vec<Vec<Inline>>,
        header: Option<TableHeader>,
        gutter: [f64; 2],
        inset: f64,
        stroke: Option<(f64, [u8; 3])>,
    },
}

/// Complete leading rows within the table's ordinary row-major cells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableHeader {
    pub rows: usize,
    pub repeat: bool,
}

/// Column width spec for `Block::Table`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColSpec {
    /// Sized to the widest cell.
    Auto,
    /// Fractional share of the remaining width (`1fr`).
    Fr(f64),
    /// Fixed width in pt.
    Fixed(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageNumber {
    pub pattern: String,
    pub both: bool,
    pub style: TextStyle,
}

/// Inline content inside a block.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text {
        text: String,
        style: TextStyle,
    },
    /// Explicit spaces occupy a line on their own. A boxed slice keeps
    /// this variant smaller than Text, so ordinary text needs no extra tag.
    LiteralSpace {
        text: Box<str>,
        style: TextStyle,
    },
    /// Contextual page margins only. Resolved before line breaking.
    PageNumber(Box<PageNumber>),
    Equation(Box<Equation>),
    Box(Box<Shape>),
    LineBreak,
    /// Explicit horizontal space in pt (`#h(..)`).
    HSpace(f64),
    WeakSpace(f64),
    Fraction(f64),
    Percent(f64),
}

pub fn plain_text(runs: &[Inline]) -> String {
    runs.iter()
        .map(|i| match i {
            Inline::Text { text, .. } => text.as_str(),
            Inline::LiteralSpace { text, .. } => text.as_ref(),
            _ => " ",
        })
        .collect()
}

/// Bookmark text uses the plain spelling of smart quotes, not the glyphs
/// chosen for the page. Collapse markup spaces within a run, but retain
/// the separate gap between a number and a body that starts with space.
pub fn heading_title(runs: &[Inline], quotes: &[(usize, String)]) -> String {
    let mut title = String::new();
    let mut quotes = quotes.iter().peekable();
    for (i, run) in runs.iter().enumerate() {
        match run {
            Inline::Text { text, .. } => {
                let text = quotes
                    .next_if(|(idx, _)| *idx == i)
                    .map_or(text, |(_, plain)| plain);
                if !text.contains("  ") {
                    title.push_str(text);
                    continue;
                }
                let mut space = false;
                for ch in text.chars() {
                    if ch != ' ' || !space {
                        title.push(ch);
                    }
                    space = ch == ' ';
                }
            }
            Inline::LiteralSpace { text, .. } => title.push_str(text),
            _ => title.push(' '),
        }
    }
    if title.is_empty() {
        title.push(' ');
    }
    title
}

/// Font identities. The six base variants map to PDF base-14 faces;
/// `Ext(i)` indexes `Document::fonts` — a face resolved through the
/// font database and embedded into the PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontId {
    Regular,    // Times-Roman
    Bold,       // Times-Bold
    Italic,     // Times-Italic
    BoldItalic, // Times-BoldItalic
    Mono,       // Courier
    MonoBold,   // Courier-Bold
    /// Dynamic face index into `Document::fonts`.
    Ext(u16),
}

impl FontId {
    pub const ALL: [FontId; 6] = [
        FontId::Regular,
        FontId::Bold,
        FontId::Italic,
        FontId::BoldItalic,
        FontId::Mono,
        FontId::MonoBold,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub font: FontId,
    pub size: f64, // pt
    /// Zero for ordinary text, otherwise a one-based index into Document::paints.
    pub paint: u32,
}

impl TextStyle {
    #[inline(always)]
    pub fn spacing(self, paints: &[Paint]) -> Option<&TextSpacing> {
        paints[self.paint.checked_sub(1)? as usize]
            .spacing
            .as_deref()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paint {
    pub fill: [u8; 3],
    pub link: Option<Box<str>>,
    /// None is the default, English. Keep ordinary text runs compact.
    pub lang: Option<&'static str>,
    /// A stack shared by nested text styles. Plain text still needs no paint.
    pub decoration: Option<std::rc::Rc<Decoration>>,
    /// The simple `show link: underline` exporter shorthand.
    pub underline: bool,
    pub smallcaps: Option<SmallCaps>,
    pub baseline: Option<Length>,
    /// Resolve em and percentage values against the final run size and face.
    pub spacing: Option<Box<TextSpacing>>,
    /// Resolved per text run, once the actual font and characters are known.
    pub shift: Option<std::rc::Rc<Shift>>,
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSpacing {
    pub tracking: Length,
    pub words: Coordinate,
}

impl Default for TextSpacing {
    fn default() -> Self {
        Self {
            tracking: Length::Pt(0.),
            words: Coordinate::Ratio(1.),
        }
    }
}

impl TextSpacing {
    pub fn resolve(self, size: f64, space: f64) -> Advances {
        Advances {
            tracking: self.tracking.pt(size),
            word_extra: self.words.at(size).resolve(space) - space,
        }
    }
}

/// Extra advances in points. Tracking belongs between glyphs, not after a run.
#[derive(Clone, Copy, Default)]
pub struct Advances {
    pub tracking: f64,
    pub word_extra: f64,
}

impl Advances {
    pub fn after(self, c: char) -> f64 {
        self.tracking
            + if matches!(c, ' ' | '\u{a0}') {
                self.word_extra
            } else {
                0.
            }
    }

    pub fn extra(self, text: &str) -> f64 {
        if text.is_empty() {
            return 0.;
        }
        text.chars().map(|c| self.after(c)).sum::<f64>() - self.tracking
    }

    pub fn run_extra(self, text: &InlineStr) -> f64 {
        self.extra(text)
            + if matches!(text.store, InlineStore::Wrapped(_)) {
                self.tracking
            } else {
                0.
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SmallCaps {
    Lowercase,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift {
    pub superscript: bool,
    pub typographic: bool,
    pub baseline: Option<Length>,
    pub size: Option<Length>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DecoKind {
    Underline,
    Overline,
    Strike,
    Highlight,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HighlightEdge {
    Ascender,
    CapHeight,
    XHeight,
    Baseline,
    Descender,
    Length(Length),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HighlightFill {
    Default,
    Color([u8; 3]),
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decoration {
    pub outer: Option<std::rc::Rc<Self>>,
    pub kind: DecoKind,
    /// Explicit line lengths resolve at the wrapper, not at nested font changes.
    pub em: f64,
    pub extent: Length,
    pub thickness: Option<Length>,
    pub color: Option<[u8; 3]>,
    pub offset: Option<Length>,
    pub background: bool,
    pub evade: bool,
    pub fill: HighlightFill,
    pub top: HighlightEdge,
    pub bottom: HighlightEdge,
    pub radius: Length,
}

/// A discovered font face registered during evaluation. `FontId::Ext(i)`
/// refers to `fonts[i]`; exporters embed the face's outline program.
#[derive(Debug, Clone)]
pub struct FontUse {
    /// PostScript name from the font's name table (PDF BaseFont).
    pub postscript_name: String,
    /// Family name the document asked for (for SVG font-family).
    pub family: String,
    /// Path to the font file on disk.
    pub path: std::path::PathBuf,
    /// Face index inside a `.ttc` collection (0 for single fonts).
    pub ttc_index: u32,
}

/// Registry handed to the evaluator: resolves a requested family + style
/// to a `FontId`, recording `FontUse` entries along the way. The fontdb
/// provides the real implementation; tests may stub it.
pub trait FaceRegistry {
    /// Resolve `family` at the given style. Return `None` if unknown —
    /// the evaluator falls back to the base-14 stack with a diagnostic.
    fn resolve(&mut self, family: &str, bold: bool, italic: bool, mono: bool) -> Option<FontId>;
}

#[derive(Debug, Clone, Default)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub date: Option<String>,
}

/// The evaluated document.
#[derive(Debug, Clone)]
pub struct Document {
    pub styles: Styles,
    pub blocks: Vec<Block>,
    pub metadata: Metadata,
    pub paints: Vec<Paint>,
    /// Dynamic fonts referenced by `FontId::Ext`, in registration order.
    pub fonts: Vec<FontUse>,
}

// ------------------- Display list (layout output) -------------------

/// Short runs (a styled word, a list marker) stay inside the draw item.
/// A wrapped line is longer than this and spills to one heap string, which
/// is cheaper than carrying a hundred-byte buffer in every draw item.
const INLINE_CAP: usize = 23;

#[derive(Clone)]
enum InlineStore {
    Inl([u8; INLINE_CAP], u8),
    Heap(String),
    /// A tracked line retains the advance before the discarded break space.
    Wrapped(String),
}

#[derive(Clone)]
pub struct InlineStr {
    store: InlineStore,
}

impl InlineStr {
    pub fn new() -> Self {
        Self {
            store: InlineStore::Inl([0; INLINE_CAP], 0),
        }
    }

    pub fn as_str(&self) -> &str {
        match &self.store {
            InlineStore::Inl(buf, n) => std::str::from_utf8(&buf[..*n as usize]).unwrap(),
            InlineStore::Heap(s) | InlineStore::Wrapped(s) => s.as_str(),
        }
    }

    pub fn mark_wrapped(&mut self) {
        self.store = InlineStore::Wrapped(match &mut self.store {
            InlineStore::Heap(s) | InlineStore::Wrapped(s) => std::mem::take(s),
            InlineStore::Inl(..) => self.as_str().to_owned(),
        });
    }

    pub fn push_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let len = match &mut self.store {
            InlineStore::Inl(_, n) => *n as usize,
            InlineStore::Heap(h) | InlineStore::Wrapped(h) => {
                h.push_str(s);
                return;
            }
        };
        if len + s.len() <= INLINE_CAP {
            if let InlineStore::Inl(buf, n) = &mut self.store {
                buf[len..len + s.len()].copy_from_slice(s.as_bytes());
                *n = (len + s.len()) as u8;
            }
        } else {
            let mut h = String::with_capacity(len + s.len() + 16);
            h.push_str(self.as_str());
            h.push_str(s);
            self.store = InlineStore::Heap(h);
        }
    }
}

impl Default for InlineStr {
    fn default() -> Self {
        Self::new()
    }
}

impl From<&str> for InlineStr {
    fn from(s: &str) -> Self {
        if s.len() <= INLINE_CAP {
            let mut buf = [0u8; INLINE_CAP];
            buf[..s.len()].copy_from_slice(s.as_bytes());
            Self {
                store: InlineStore::Inl(buf, s.len() as u8),
            }
        } else {
            Self {
                store: InlineStore::Heap(s.to_string()),
            }
        }
    }
}

impl From<String> for InlineStr {
    fn from(s: String) -> Self {
        if s.len() <= INLINE_CAP {
            Self::from(s.as_str())
        } else {
            Self {
                store: InlineStore::Heap(s),
            }
        }
    }
}

impl std::ops::Deref for InlineStr {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for InlineStr {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<str> for InlineStr {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl Eq for InlineStr {}

impl std::fmt::Debug for InlineStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), f)
    }
}

#[derive(Debug, Clone)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub items: Vec<DrawItem>,
    pub bookmarks: Vec<Bookmark>,
}

#[derive(Debug, Clone)]
pub struct Bookmark {
    pub level: u8,
    /// Hidden headings close preceding sections but have no PDF entry.
    pub title: Option<String>,
    pub y: f64,
}

/// Coordinates relative to the item's origin, positive y downwards. Both
/// exporters consume exactly the same path, including the Bezier controls.
#[derive(Debug, Clone)]
pub enum Edge {
    Move([f64; 2]),
    Line([f64; 2]),
    Cubic([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

#[derive(Debug, Clone)]
pub struct Path {
    pub start: [f64; 2],
    pub edges: Vec<Edge>,
    pub closed: bool,
    pub even_odd: bool,
    pub fill: Option<Fill>,
    pub stroke: Option<Stroke>,
}

impl Path {
    /// Pattern IDs in both exporters are assigned in fill, then stroke order.
    pub fn gradients(&self) -> impl Iterator<Item = &Gradient> {
        self.fill
            .iter()
            .chain(self.stroke.iter().map(|s| &s.paint))
            .filter_map(|paint| match paint {
                Fill::Linear(g) => Some(g.as_ref()),
                Fill::Solid(_) | Fill::Cmyk(_) => None,
            })
    }
}

/// Six affine coefficients in SVG order. Layout translates a whole frame,
/// including its children, so apply this local matrix about its final corner.
#[derive(Debug, Clone, Copy)]
pub struct Affine(pub [f64; 6]);

impl Affine {
    pub fn at(self, x: f64, y: f64) -> Self {
        let [a, b, c, d, dx, dy] = self.0;
        Self([a, b, c, d, dx + x - a * x - c * y, dy + y - b * x - d * y])
    }
}

#[derive(Debug, Clone)]
pub enum DrawItem {
    /// Unicode text with baseline origin at (x, y).
    Text {
        x: f64,
        y: f64,
        font: FontId,
        size: f64,
        paint: u32,
        text: InlineStr,
    },
    /// A single selectable symbol with explicitly positioned font glyphs.
    MathGlyph {
        x: f64,
        y: f64,
        w: f64,
        size: f64,
        color: [u8; 3],
        glyph: std::rc::Rc<crate::math::MathGlyph>,
    },
    Path {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        path: Box<Path>,
    },
    /// Paired markers keep text visible to font collection, hiding and
    /// decoration without adding a transform field to ordinary draw items.
    Transform {
        x: f64,
        y: f64,
        w: f64,
        matrix: Box<Affine>,
    },
    Restore,
    /// A filled rectangle at (x, y) with size (w, h) — used for table
    /// borders and rules.
    Rule {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: [u8; 3],
    },
    /// Added only after line wrapping, placement, and pagination.
    TextMark {
        x: f64,
        y: f64,
        w: f64,
        mark: TextMark,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum TextMark {
    Line {
        thickness: f64,
        color: [u8; 3],
    },
    Highlight {
        height: f64,
        radius: f64,
        fill: HighlightFill,
        stroke: Option<[u8; 3]>,
        thickness: f64,
    },
}

// ------------------------- Font metrics -------------------------

/// Distances in em. Line pairs are (offset below baseline, thickness).
#[derive(Debug, Clone, Copy)]
pub struct DecorationMetrics {
    pub ascender: f64,
    pub descender: f64,
    pub x_height: f64,
    pub underline: [f64; 2],
    pub strike: [f64; 2],
}

/// Width metrics in 1/1000 em (AFM convention). Implementations must be
/// cheap to construct — no file I/O, no fontdb scanning. This is where our
/// startup advantage over typst comes from.
pub trait FontMetrics {
    /// Width of a Unicode scalar in 1/1000 em for `font`.
    fn char_width(&self, font: FontId, c: char) -> f64;

    /// Byte LUT of width units for `0..128`, if this face has one.
    /// The line breaker sums the table and scales by `size / unit_div`.
    /// `None` falls back to [`char_width`](Self::char_width).
    fn ascii_units(&self, _font: FontId) -> Option<&[u16; 128]> {
        None
    }

    /// Divisor for [`ascii_units`](Self::ascii_units) and
    /// [`char_units`](Self::char_units). Width in pt is
    /// `units * size / unit_div`. Base-14 tables are 1/1000 em;
    /// an embedded face uses its `unitsPerEm` so the sum stays exact.
    fn unit_div(&self, _font: FontId) -> f64 {
        1000.0
    }

    /// Width of one scalar in the same units as [`ascii_units`](Self::ascii_units).
    fn char_units(&self, font: FontId, c: char) -> u32 {
        self.char_width(font, c) as u32
    }

    /// Width of a string rendered at `size` pt, in points.
    fn str_width(&self, font: FontId, size: f64, s: &str) -> f64 {
        s.chars().map(|c| self.char_width(font, c)).sum::<f64>() * size / 1000.0
    }

    fn advances(&self, style: TextStyle, paints: &[Paint]) -> Option<Advances> {
        let spec = style.spacing(paints)?;
        let space = self.char_width(style.font, ' ') * style.size / 1000.;
        Some(spec.resolve(style.size, space))
    }

    fn run_width(&self, style: TextStyle, paints: &[Paint], text: &str) -> f64 {
        let width = self.str_width(style.font, style.size, text);
        match self.advances(style, paints) {
            Some(a) => width + a.extra(text),
            None => width,
        }
    }

    /// Typographic ascent in 1/1000 em.
    fn ascent(&self, _font: FontId) -> f64 {
        718.0
    }
    fn cap_height(&self, font: FontId) -> f64 {
        self.ascent(font)
    }
    /// Typographic descent in 1/1000 em (positive number).
    fn descent(&self, _font: FontId) -> f64 {
        207.0
    }
    fn decoration_metrics(&self, _font: FontId) -> DecorationMetrics {
        // The base-14 serif stack approximates Typst's Libertinus Serif.
        DecorationMetrics {
            ascender: 0.894,
            descender: 0.246,
            x_height: 0.429,
            underline: [0.078, 0.04],
            strike: [-0.257, 0.04],
        }
    }
}

// ------------------------- Utilities -------------------------

/// Convert a byte offset to 1-based (line, col).
pub fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for (i, b) in src.bytes().enumerate() {
        if i >= offset {
            break;
        }
        if b == b'\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}
