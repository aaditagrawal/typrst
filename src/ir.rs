//! Shared intermediate representations — the contract between the parser
//! (`syntax`), the evaluator (`eval`), the layout engine (`layout`) and the
//! exporters (`pdf`, `svg`). Everything passes through these types.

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
    Let { name: String, value: Rhs },
    Function {
        name: String,
        params: Vec<Arg>,
        body: std::rc::Rc<Rhs>,
    },
    Show {
        selector: Option<String>,
        level: Option<u8>,
        transform: Box<Expr>,
    },
    /// `#name` — a bound variable reference.
    Var { name: String },
    /// `$dash.em$` uses the equation face, unlike `#sym.dash.em`.
    MathSymbol(String),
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
    /// The page is only known after the body has been paginated.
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
    Code(Vec<Node>),
    Condition(Box<Cmp>),
    Lambda {
        param: String,
        body: std::rc::Rc<Rhs>,
    },
    Method {
        receiver: Box<Rhs>,
        name: String,
        args: Vec<Arg>,
    },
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
            Self::Truthy | Self::And | Self::Or => unreachable!(),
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

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Auto,
    Type(&'static str),
    Label(String),
    Symbol(&'static str),
    Color([u8; 3]),
    Bool(bool),
    Int(i64),
    Float(f64),
    Angle(f64),    // Radians.
    Date(i32),     // Days since the Unix epoch.
    Duration(i64), // Seconds.
    Length(Length),
    Stroke(Length, [u8; 3]),
    Fraction(f64),
    Percent(f64),
    Alignment(Option<HAlign>, Option<VAlign>),
    Expr(Box<Rhs>),
    Function(std::rc::Rc<Function>),
    Bound(std::rc::Rc<Content>),
    /// A show rule can render the element itself or inspect its fields.
    Element(std::rc::Rc<Element>),
    /// String literal.
    Str(String),
    /// `[...]` markup passed as an argument.
    Content(Vec<Node>),
    /// `(1, 2, 3)` array literal.
    Array(Vec<Value>),
    /// `(a: 1, b: 2)` dictionary literal.
    Dict(Vec<(String, Value)>),
}

/// Function and content captures share bindings until a local definition
/// changes them. A CV's contact and experience arrays can be large.
pub type Scope = std::rc::Rc<std::collections::HashMap<String, Value>>;

#[derive(Debug, PartialEq)]
pub struct Element {
    pub body: Value,
    pub level: Option<Value>,
}

#[derive(Debug, PartialEq)]
pub struct Function {
    pub params: Vec<Arg>,
    /// Closures keep the parsed body and capture their own bindings.
    pub body: std::rc::Rc<Rhs>,
    pub scope: Scope,
    pub dir: std::path::PathBuf,
}

/// Caller bindings travel with content passed to a template, while styles
/// are inherited from the point where the template inserts it.
#[derive(Debug, PartialEq)]
pub struct Content {
    pub nodes: Vec<Node>,
    pub scope: Scope,
    pub dir: std::path::PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    /// Absolute length in PostScript points (1/72 in). The parser converts
    /// mm/cm/in to this.
    Pt(f64),
    /// Font-relative; resolves against the current text size.
    Em(f64),
}

impl Length {
    /// Resolve to points given the em base font size in pt.
    pub fn pt(&self, em_base: f64) -> f64 {
        match *self {
            Length::Pt(p) => p,
            Length::Em(e) => e * em_base,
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
            font_family: None,
        }
    }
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
}

impl Rel {
    pub fn resolve(self, base: f64) -> f64 {
        match self {
            Self::Pt(v) => v,
            Self::Ratio(r) => r * base,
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

#[derive(Debug, Clone)]
pub struct ListItem {
    pub content: Vec<Inline>,
    pub marker: String,
    pub style: TextStyle,
    pub depth: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ListLayout {
    pub indent: Option<Length>,
    pub body_indent: Option<Length>,
    pub spacing: Option<Length>,
}

/// Block-level evaluated content, ready for layout.
#[derive(Debug, Clone)]
pub enum Block {
    Paragraph {
        content: Vec<Inline>,
        align: HAlign,
    },
    Heading {
        level: u8,
        content: Vec<Inline>,
        align: HAlign,
        /// Plain title before a show rule changes its appearance.
        title: Option<String>,
    },
    Bookmark {
        level: u8,
        title: String,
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
    },
    /// `#table(..)` / `#grid(..)` evaluated to rows of cells.
    /// Cells are row-major inline content; `columns` describes each
    /// column's width spec. Row/col spans are out of scope for now.
    Table {
        columns: Vec<ColSpec>,
        cells: Vec<Vec<Inline>>,
        gutter: [f64; 2],
        inset: f64,
        stroke: Option<(f64, [u8; 3])>,
    },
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paint {
    pub fill: [u8; 3],
    pub link: Option<String>,
    pub underline: bool,
    pub smallcaps: bool,
    pub hidden: bool,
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
            InlineStore::Heap(s) => s.as_str(),
        }
    }

    pub fn push_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if let InlineStore::Heap(h) = &mut self.store {
            h.push_str(s);
            return;
        }
        let len = match &self.store {
            InlineStore::Inl(_, n) => *n as usize,
            InlineStore::Heap(_) => return,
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
    pub title: String,
    pub y: f64,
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
    /// A filled rectangle at (x, y) with size (w, h) — used for table
    /// borders and rules.
    Rule {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: [u8; 3],
    },
}

// ------------------------- Font metrics -------------------------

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
