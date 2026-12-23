//! Layout engine: Document + FontMetrics -> display list of Pages.
use crate::ir::*;
use crate::math::Equation;

mod curves;
mod deco;
mod shapes;
use shapes::{Frame, Measure};

/// Percentages are fixed when wrapping starts. Fractions have no natural
/// width, and share the remaining space once the line break is known.
#[derive(Clone, Copy)]
struct Gap {
    w: f64,
    fr: f64,
}

fn horizontal_gap(inline: &Inline, width: f64) -> Gap {
    match inline {
        Inline::HSpace(w) => Gap { w: *w, fr: 0.0 },
        Inline::Percent(p) => Gap {
            w: p * width,
            fr: 0.0,
        },
        Inline::Fraction(f) => Gap {
            w: 0.0,
            fr: f.max(0.0),
        },
        _ => unreachable!(),
    }
}

/// A paragraph token. Words borrow their text from the document.
enum Tok<'a> {
    /// Word text, resolved style, width in pt.
    W(&'a str, TextStyle, f64),
    Math(&'a Equation, TextStyle),
    /// Inter-word space: natural width in pt (stretchable under justify).
    S(f64),
    G(Gap),
    Box(&'a Shape, Box<Frame>),
    /// Forced line break.
    B,
}

/// One token of the line being filled. A word records its parent string
/// and byte range so a merged run is one copy, not a copy per word.
enum Atom<'a> {
    W(&'a str, u32, u32, TextStyle, f64),
    Math(&'a Equation, TextStyle),
    S(f64),
    G(Gap),
    Box(&'a Shape, Box<Frame>),
}

struct St {
    w: f64,
    fr: f64,
    spaces: u32,
    has: bool,
    pend_w: f64,
    pending: Pending,
}

#[derive(Clone, Copy, PartialEq)]
enum Pending {
    None,
    Space,
    Weak,
}

impl St {
    #[inline]
    fn commit_space(&mut self, cur: &mut Vec<Atom<'_>>) {
        if self.has && self.pending != Pending::None {
            if self.pending == Pending::Space {
                cur.push(Atom::S(self.pend_w));
                self.spaces += 1;
            } else {
                cur.push(Atom::G(Gap {
                    w: self.pend_w,
                    fr: 0.,
                }));
            }
            self.w += self.pend_w;
        }
        self.pend_w = 0.;
        self.pending = Pending::None;
    }
}

struct Meta {
    on: bool,
    w: f64,
    spaces: u32,
    hard: bool,
    first: bool,
}

#[derive(Default)]
struct Extents {
    size: f64,
    asc: f64,
    desc: f64,
    below: f64,
    embedded: bool,
    boxed: bool,
    math: bool,
}

enum Run<'a> {
    Text(TextStyle),
    Math(&'a Equation, TextStyle),
    Box(&'a Frame),
}

struct Marker<'a> {
    item: &'a ListItem,
    x: f64,
    spacing: Option<f64>,
}

/// Marker and body offsets for layout and auto column measurement. Nested
/// markers start at the parent's text; flat lists never allocate a stack.
fn list_positions<'a, M: FontMetrics>(
    items: &'a [ListItem],
    layout: ListLayout,
    metrics: &'a M,
    paints: &'a [Paint],
) -> impl Iterator<Item = (&'a ListItem, f64, f64)> {
    let mut parents = Vec::new();
    let mut indent = 0.0;
    items.iter().map(move |item| {
        if item.depth > parents.len() {
            parents.push(indent);
        } else {
            parents.truncate(item.depth);
        }
        let style = item.style;
        let start = parents.last().copied().unwrap_or(0.0)
            + layout.indent.map_or(0.0, |l| l.pt(style.size));
        let marker_w = metrics.run_width(style, paints, &item.marker);
        indent = start + marker_w + layout.body_indent.unwrap_or(Length::Em(0.5)).pt(style.size);
        (item, start, indent)
    })
}

struct Geom<'a> {
    x0: f64,
    width: f64,
    align: HAlign,
    justify: bool,
    marker: Option<&'a Marker<'a>>,
}

/// A laid-out line: token range plus precomputed natural width.
#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,
    w: f64,
    fr: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Sep {
    Cat, // previous token was a word: concat directly
    Sp,  // previous token was an unstretched space: insert ' '
    Brk, // cannot merge: start a new draw run
}

fn bolden(f: FontId) -> FontId {
    match f {
        FontId::Regular | FontId::Bold => FontId::Bold,
        FontId::Italic | FontId::BoldItalic => FontId::BoldItalic,
        FontId::Mono | FontId::MonoBold => FontId::MonoBold,
        // Resolved faces have no base-14 sibling; keep the face as-is.
        FontId::Ext(_) => f,
    }
}

fn ident(s: TextStyle) -> TextStyle {
    s
}

fn offset(align: HAlign, slack: f64) -> f64 {
    match align {
        HAlign::Left => 0.0,
        HAlign::Center => slack.max(0.0) / 2.0,
        HAlign::Right => slack.max(0.0),
    }
}

/// Hanging punctuation contributes extra space to fractional gaps and frames.
fn overhang(m: &impl FontMetrics, text: &str, style: TextStyle) -> f64 {
    let Some(c) = text.chars().next_back() else {
        return 0.;
    };
    let ratio = match c {
        '–' | '—' => 0.2,
        '-' | '\u{ad}' => 0.55,
        '.' | ',' => 0.8,
        ':' | ';' => 0.3,
        _ => return 0.,
    };
    ratio * m.char_width(style.font, c) * style.size / 1000.
}

fn translate(items: &mut [DrawItem], dx: f64, dy: f64) {
    for item in items {
        let (DrawItem::Text { x, y, .. }
        | DrawItem::MathGlyph { x, y, .. }
        | DrawItem::Rule { x, y, .. }
        | DrawItem::TextMark { x, y, .. }
        | DrawItem::Transform { x, y, .. }
        | DrawItem::Path { x, y, .. }) = item
        else {
            continue;
        };
        *x += dx;
        *y += dy;
    }
}

fn translate_cell(items: &mut [DrawItem], marks: &mut [Bookmark], x: f64, y: f64) {
    translate(items, x, y);
    for mark in marks {
        mark.y += y;
    }
}

/// Reserve gutters and fixed tracks first. Auto tracks fit the entire
/// natural width of each cell, plus any table padding.
fn column_widths<T>(
    columns: &[ColSpec],
    cells: &[T],
    width: f64,
    gap: f64,
    inset: f64,
    measure: impl Fn(&T) -> f64,
) -> Vec<f64> {
    let n = columns.len().max(1);
    let mut available = width - (n - 1) as f64 * gap;
    let mut widths = vec![0.0; n];
    let mut auto = 0.0;
    let mut fr = 0.0;
    for (c, w) in widths.iter_mut().enumerate() {
        match columns.get(c).copied().unwrap_or(ColSpec::Auto) {
            ColSpec::Fixed(p) => {
                *w = p.max(0.0);
                available -= *w;
            }
            ColSpec::Fr(f) => fr += f,
            ColSpec::Auto => {
                *w = cells
                    .iter()
                    .skip(c)
                    .step_by(n)
                    .map(&measure)
                    .fold(0.0, f64::max)
                    + 2.0 * inset;
                auto += *w;
            }
        }
    }
    let remaining = (available - auto).max(0.0);
    for (spec, w) in columns.iter().zip(&mut widths) {
        match spec {
            ColSpec::Fr(f) if fr > 0.0 => *w = remaining * f / fr,
            ColSpec::Auto if auto > available && auto > 0.0 => *w *= available.max(0.0) / auto,
            _ => {}
        }
    }
    widths
}

pub fn layout<M: FontMetrics>(doc: &Document, metrics: &M) -> Result<Vec<Page>, String> {
    let mut lx = Lx::new(&doc.styles, metrics, &doc.paints);
    lx.blocks(&doc.blocks, [0.0; 2]);
    if let Some(error) = lx.error {
        return Err(error.into());
    }
    if !lx.items.is_empty()
        || lx.pages.is_empty()
        || matches!(
            doc.blocks.last(),
            Some(Block::PageBreak { weak: false, .. })
        )
    {
        lx.finish_page();
    }
    // Total page count includes blank pages inserted by parity breaks.
    let total = lx.pages.len();
    for (index, st) in lx.decorated {
        let page = &mut lx.pages[index];
        let extras = st.page_extras.as_ref().unwrap();
        let number = extras.page_number(index + 1, total)?;
        let mut items = Vec::new();
        if let Some(color) = extras.fill {
            items.push(DrawItem::Rule {
                x: 0.,
                y: 0.,
                w: page.width,
                h: page.height,
                color,
            });
        }
        for (top, margin) in [(true, &extras.header), (false, &extras.footer)] {
            if !top {
                items.append(&mut page.items);
            }
            let resolved;
            let (align, content) = match margin {
                Some(branches) => {
                    let current = index + 1;
                    let Some(branch) = branches.iter().find(|branch| {
                        branch
                            .condition
                            .is_none_or(|(op, n)| op.matches((current as i64).cmp(&n)))
                    }) else {
                        continue;
                    };
                    resolved = branch.runs(current, total)?;
                    (branch.align, resolved.as_ref())
                }
                None if top == extras.number_top => (
                    extras.number_align.unwrap_or(HAlign::Center),
                    number.as_slice(),
                ),
                None => continue,
            };
            if content.is_empty() {
                continue;
            }
            let mut inner = Lx::new(st, metrics, &doc.paints);
            inner.placed = true;
            inner.y = 0.;
            let width = page.width - st.margin_left - st.margin_right;
            inner.cell = Some((width, align));
            let margin = if top { st.margin_top } else { st.margin_bottom };
            let gap = if top {
                extras.header_ascent
            } else {
                extras.footer_descent
            };
            inner.region_height = Some(margin - gap.unwrap_or(Rel::Ratio(0.3)).resolve(margin));
            inner.flow(content, st.margin_left, width, align, false, None, &ident);
            if let Some(error) = inner.error {
                return Err(error.into());
            }
            // Typst leaves 30% of each margin clear next to the body.
            let dy = if top {
                let gap = extras.header_ascent.unwrap_or(Rel::Ratio(0.3));
                st.margin_top - gap.resolve(st.margin_top) - inner.y
            } else {
                let gap = extras.footer_descent.unwrap_or(Rel::Ratio(0.3));
                page.height - st.margin_bottom + gap.resolve(st.margin_bottom)
            };
            translate(&mut inner.items, 0., dy);
            items.append(&mut inner.items);
        }
        page.items = items;
    }
    // Hidden and baseline-shifted runs participate in normal flow. Update
    // the final origins before adding decorations and link annotations.
    if doc.paints.iter().any(|p| p.hidden || p.baseline.is_some()) {
        for page in &mut lx.pages {
            page.items.retain_mut(|item| {
                if let DrawItem::Text { paint, size, y, .. } = item {
                    if let Some(i) = paint.checked_sub(1) {
                        let p = &doc.paints[i as usize];
                        if let Some(l) = p.baseline {
                            *y += l.pt(*size);
                        }
                        return !p.hidden;
                    }
                }
                true
            });
        }
    }
    if doc.paints.iter().any(|p| p.decoration.is_some()) {
        for page in &mut lx.pages {
            deco::draw(&mut page.items, &doc.paints, metrics)?;
        }
    }
    Ok(lx.pages)
}

// Margin numbers are emitted after the page body, once the widest label
// and the final baselines after flexible spacing are known.
#[derive(Default)]
struct LineLabels<'a> {
    count: usize,
    widest: f64,
    page: Vec<LineLabel<'a>>,
}

struct LineLabel<'a> {
    config: &'a LineNumbers,
    gaps: usize,
    y: f64,
    width: f64,
    text: InlineStr,
}

struct Lx<'a, M: FontMetrics> {
    m: &'a M,
    paints: &'a [Paint],
    st: &'a Styles,
    pages: Vec<Page>,
    decorated: Vec<(usize, &'a Styles)>,
    items: Vec<DrawItem>,
    bookmarks: Vec<Bookmark>,
    heading: Option<(u8, Option<String>)>,
    // First draw item, first bookmark, and weight of each flexible space.
    vertical: Vec<(usize, usize, f64)>,
    y: f64,                      // baseline of the previous line (margin_top when fresh)
    pending_gap: f64,            // inter-block spacing applied to the next line's delta
    after: f64,                  // trailing spacing of the previous block
    fresh: bool,                 // no in-flow content yet (top spacing collapses)
    placed: bool,                // placements and grid cells cannot paginate their parent
    cell: Option<(f64, HAlign)>, // local width and default alignment, independent of page styles
    embedded: bool,              // previous line used embedded font metrics
    after_display: bool,         // use cap height after an equation or around a heading
    region_height: Option<f64>,
    measure: Option<Box<Measure>>,
    after_frame: bool,
    error: Option<&'static str>,
    // First placement and top inset that travel with the next in-flow line.
    anchor: Option<(usize, f64)>,
    labels: Option<Box<LineLabels<'a>>>,
    /// Current line, and the previous line held back so justification
    /// sees whether a line is the last one. Reused across blocks.
    cur: Vec<Atom<'a>>,
    held: Vec<Atom<'a>>,
}

impl<'a, M: FontMetrics> Lx<'a, M> {
    fn new(st: &'a Styles, m: &'a M, paints: &'a [Paint]) -> Self {
        Self {
            m,
            paints,
            st,
            pages: Vec::new(),
            decorated: Vec::new(),
            items: Vec::new(),
            bookmarks: Vec::new(),
            heading: None,
            vertical: Vec::new(),
            y: st.margin_top,
            pending_gap: 0.0,
            after: 0.0,
            fresh: true,
            placed: false,
            cell: None,
            embedded: false,
            after_display: false,
            region_height: None,
            measure: None,
            after_frame: false,
            error: None,
            anchor: None,
            labels: None,
            cur: Vec::new(),
            held: Vec::new(),
        }
    }

    fn number_line(&mut self, config: &'a LineNumbers, y: f64) {
        if self.placed || config.pattern.is_none() {
            return;
        }
        let labels = self.labels.get_or_insert_with(Box::default);
        labels.count += 1;
        let n = if config.per_page {
            labels.page.len() + 1
        } else {
            labels.count
        };
        let Some(text) = config.label(n) else {
            self.error = Some("line number outside supported range");
            return;
        };
        let width = self.m.run_width(config.style, self.paints, &text);
        labels.widest = labels.widest.max(width);
        labels.page.push(LineLabel {
            config,
            gaps: self.vertical.len(),
            y,
            width,
            text: InlineStr::from(text.as_str()),
        });
    }

    fn distribute_height(&mut self, bottom: f64) {
        if !self.vertical.is_empty() {
            let total = self.vertical.iter().map(|v| v.2).sum::<f64>();
            let unit = (bottom - self.y).max(0.0) / total;
            if let Some(labels) = &mut self.labels {
                let mut gaps = self.vertical.iter().enumerate().peekable();
                let mut shift = 0.;
                for label in &mut labels.page {
                    while let Some((_, gap)) = gaps.next_if(|(i, _)| *i < label.gaps) {
                        shift += unit * gap.2;
                    }
                    label.y += shift;
                }
            }
            let mut end = self.items.len();
            let mut last = self.bookmarks.len();
            let mut shift = unit * total;
            for (start, first, weight) in self.vertical.drain(..).rev() {
                translate(&mut self.items[start..end], 0., shift);
                for mark in &mut self.bookmarks[first..last] {
                    mark.y += shift;
                }
                end = start;
                last = first;
                shift -= unit * weight;
            }
        }
    }

    fn finish_page(&mut self) {
        self.distribute_height(self.st.page_height - self.st.margin_bottom);
        if let Some(labels) = &mut self.labels {
            for label in labels.page.drain(..) {
                let c = label.config;
                let TextStyle { font, size, paint } = c.style;
                let gap = c.clearance.map_or_else(
                    || (0.026 * self.st.page_width).clamp(0.75 * size, 2.5 * size),
                    |l| l.pt(size),
                );
                let (x, align) = if c.right {
                    (
                        self.st.page_width - self.st.margin_right + gap,
                        HAlign::Left,
                    )
                } else {
                    (self.st.margin_left - gap - labels.widest, HAlign::Right)
                };
                self.items.push(DrawItem::Text {
                    x: x + offset(c.align.unwrap_or(align), labels.widest - label.width),
                    y: label.y,
                    font,
                    size,
                    paint,
                    text: label.text,
                });
            }
            labels.widest = 0.;
        }
        let items = std::mem::take(&mut self.items);
        if self.st.page_extras.is_some() {
            self.decorated.push((self.pages.len(), self.st));
        }
        self.pages.push(Page {
            width: self.st.page_width,
            height: self.st.page_height,
            items,
            bookmarks: std::mem::take(&mut self.bookmarks),
        });
        self.y = self.st.margin_top;
        self.fresh = true;
        self.after_frame = false;
        self.after = 0.0;
        self.after_display = false;
        self.pending_gap = 0.0;
        self.anchor = None;
    }

    fn set_style(&mut self, st: &'a Styles) {
        if !self.placed && !self.st.same_page(st) {
            if !self.items.is_empty() {
                self.finish_page();
            }
            self.y = st.margin_top;
        }
        self.st = st;
    }

    /// Obtain the next baseline (or row/rule top), breaking before the
    /// content if necessary. A hanging marker travels with its first line.
    fn next_y(&mut self, first: f64, delta: f64, extent: f64) -> f64 {
        self.after_display = false;
        let y = if self.fresh {
            self.y + first
        } else {
            self.y + delta + self.pending_gap
        };
        self.pending_gap = 0.0;
        if !self.fresh && !self.placed && y + extent > self.st.page_height - self.st.margin_bottom {
            let anchor = self.anchor.take();
            let moved = anchor.map(|(start, _)| self.items.split_off(start));
            self.finish_page();
            let top = self.y + first + anchor.map_or(0.0, |(_, pad)| pad);
            if let Some(mut items) = moved {
                translate(&mut items, 0.0, top - y);
                self.items = items;
            }
            top
        } else {
            self.anchor = None;
            y
        }
    }

    /// Inter-block spacing: collapses to max(prev_below, next_above),
    /// applied to the next baseline delta. Vanishes at page top.
    fn gap(&mut self, before: f64) {
        if !self.fresh {
            self.pending_gap = self.pending_gap.max(self.after.max(before));
        }
        self.after = 0.0;
    }

    /// Line height for a line whose tallest font is `size`.
    fn lh(&self, size: f64) -> f64 {
        if self.st.font_size > 0.0 {
            size * self.st.line_height / self.st.font_size
        } else {
            size * 1.3082
        }
    }

    /// A text wrapper can change the em size of an entire list or paragraph.
    fn leading(&self, size: f64) -> f64 {
        match self.st.leading {
            Some(length) => length.pt(size),
            None => self.lh(size) - size,
        }
        .max(0.0)
    }

    /// On an embedded line only the cap height lies above the baseline.
    /// Paragraph spacing replaces leading; descent only affects page fit.
    fn advance(&self, line: &Extents, first: bool) -> f64 {
        // Wrapped math has its own cap height, even in a base-14 paragraph.
        if !line.embedded && !line.boxed && !self.after_frame && (!line.math || first) {
            self.lh(line.size)
        } else if first {
            line.asc
        } else {
            line.asc + self.leading(line.size)
        }
    }

    /// Attach a heading to its first rendered line, after pagination.
    fn bookmark(&mut self, y: f64) {
        if let Some((level, title)) = self.heading.take() {
            self.bookmarks.push(Bookmark { level, title, y });
        }
    }

    fn blocks(&mut self, body: &'a [Block], inset: [f64; 2]) {
        for block in body {
            self.block(block, inset);
        }
    }

    fn block(&mut self, b: &'a Block, inset: [f64; 2]) {
        let (ml, width, default_align) = if let Some((width, align)) = self.cell {
            (inset[0], width - inset[0] - inset[1], align)
        } else {
            let ml = self.st.margin_left + inset[0];
            (
                ml,
                self.st.page_width - ml - self.st.margin_right - inset[1],
                HAlign::Left,
            )
        };
        let width = width.max(0.0);
        let cell_align = |align| {
            if align == HAlign::Left {
                default_align
            } else {
                align
            }
        };
        match b {
            Block::Style(st) => self.set_style(st),
            Block::Shape(shape) => self.put_shape(shape, ml, width, cell_align(shape.align)),
            Block::Segment(line) => self.put_segment(line, ml, width, cell_align(line.align)),
            Block::Curve(curve) => {
                let (path, size) = curve.resolve(width, self.height());
                self.put_path(
                    path,
                    size,
                    [curve.above, curve.below],
                    ml,
                    width,
                    cell_align(curve.align),
                );
            }
            Block::Frame {
                inset: sides,
                auto_width,
                above,
                below,
                body,
            } => {
                let outer = self.st;
                let [top, right, bottom, left] = **sides;
                let base = if *auto_width && !matches!((left, right), (Rel::Pt(_), Rel::Pt(_))) {
                    self.frame_width(body, width, left, right)
                } else {
                    width
                };
                let height = self.height();
                let (top, bottom) = (top.resolve(height), bottom.resolve(height));
                // Explicit block spacing takes precedence over a paragraph's implicit gap.
                if above.is_some() {
                    if self.after == outer.par_spacing {
                        self.after = 0.;
                    }
                    if self.pending_gap == outer.par_spacing {
                        self.pending_gap = 0.;
                    }
                }
                self.gap(above.unwrap_or(0.0));
                if top != 0.0 {
                    self.anchor.get_or_insert((self.items.len(), 0.0)).1 += top;
                }
                self.y += top;
                self.blocks(
                    body,
                    [
                        inset[0] + left.resolve(base),
                        inset[1] + right.resolve(base),
                    ],
                );
                self.y += bottom;
                // A local size change (e.g. a title and rule in a stack)
                // must not change the spacing outside the frame.
                self.set_style(outer);
                self.after = below.unwrap_or_else(|| {
                    if self.after_frame {
                        self.block_gap()
                    } else {
                        outer.par_spacing
                    }
                });
            }
            Block::Place {
                align,
                vertical,
                dx,
                dy,
                body,
            } => {
                // Without a vertical axis, place relative to the next line.
                // Explicit vertical alignment uses the page's text area.
                let mut inner = Self::new(self.st, self.m, self.paints);
                inner.placed = true;
                inner.cell = self.cell;
                inner.region_height = self.region_height;
                if self.cell.is_some() {
                    inner.y = 0.;
                }
                if vertical.is_none() {
                    inner.embedded = self.embedded;
                    inner.after_display = self.after_display;
                    inner.y = self.y;
                    inner.fresh = self.fresh;
                    inner.after = self.after;
                    inner.pending_gap = self.pending_gap;
                }
                inner.blocks(body, inset);
                self.error = self.error.or(inner.error);
                let mut shift = *dx;
                if *align != HAlign::Left && !inner.items.is_empty() {
                    let mut start = f64::INFINITY;
                    let mut end = f64::NEG_INFINITY;
                    let mut depth = 0;
                    for item in &inner.items {
                        let (x, w) = match item {
                            // Align the frame's logical bounds, not its
                            // untransformed children or its overhanging ink.
                            DrawItem::Transform { x, w, .. } => {
                                depth += 1;
                                if depth > 1 {
                                    continue;
                                }
                                (*x, *w)
                            }
                            DrawItem::Restore => {
                                depth -= 1;
                                continue;
                            }
                            _ if depth != 0 => continue,
                            DrawItem::Text {
                                x,
                                font,
                                size,
                                paint,
                                text,
                                ..
                            } => {
                                let st = TextStyle {
                                    font: *font,
                                    size: *size,
                                    paint: *paint,
                                };
                                (*x, self.m.run_width(st, self.paints, text))
                            }
                            DrawItem::Rule { x, w, .. }
                            | DrawItem::MathGlyph { x, w, .. }
                            | DrawItem::TextMark { x, w, .. }
                            | DrawItem::Path { x, w, .. } => (*x, *w),
                        };
                        start = start.min(x);
                        end = end.max(x + w);
                    }
                    shift += if *align == HAlign::Center {
                        ml + (width - start - end) / 2.0
                    } else {
                        ml + width - end
                    };
                }
                let slack = if self.cell.is_some() {
                    self.height()
                } else {
                    self.st.page_height - self.st.margin_bottom
                } - inner.y;
                let y = dy
                    + match vertical {
                        Some(VAlign::Horizon) => slack / 2.,
                        Some(VAlign::Bottom) => slack,
                        Some(VAlign::Top) => 0.,
                        None => {
                            self.anchor.get_or_insert((self.items.len(), 0.0));
                            0.
                        }
                    };
                translate(&mut inner.items, shift, y);
                self.items.append(&mut inner.items);
            }
            Block::Line {
                length,
                stroke,
                color,
            } => {
                let w = match length {
                    ColSpec::Fixed(w) => *w,
                    ColSpec::Fr(ratio) => width * ratio,
                    ColSpec::Auto => width,
                };
                if w > 0.0 && *stroke > 0.0 {
                    let centered =
                        self.cell.is_some() || self.embedded || self.fresh || self.after_frame;
                    self.gap(0.0);
                    let y = self.next_y(0.0, 0.0, *stroke);
                    // In cap-height flow a horizontal line has zero logical
                    // height: center the ink, then resume paragraph spacing.
                    let first = self.items.len();
                    self.items.push(DrawItem::Rule {
                        x: ml + offset(default_align, width - w),
                        y: if centered { y - stroke / 2.0 } else { y },
                        w,
                        h: *stroke,
                        color: *color,
                    });
                    self.y = if centered { y } else { y + stroke };
                    self.measure_width(first, ml + w, default_align);
                    if centered {
                        self.after = if self.embedded {
                            self.st.par_spacing
                        } else {
                            self.block_gap()
                        };
                        self.after_frame = true;
                    }
                    self.fresh = false;
                }
            }
            Block::Equation(eq) => {
                let em = eq.style.size;
                let (asc, desc) = eq.extents(em);
                if self.after == self.st.par_spacing {
                    self.after = eq.spacing;
                }
                self.gap(0.);
                let y = self.next_y(asc, asc, desc);
                self.bookmark(y - asc);
                eq.emit(&mut self.items, ml + (width - eq.width(em)) / 2., y, em);
                self.y = y + desc;
                self.fresh = false;
                self.after = eq.spacing;
                self.after_display = true;
            }
            Block::Paragraph { content, align } => {
                // Paragraphs contribute below-spacing only (6.05pt), matching
                // typst: heading->para gets no extra gap.
                self.gap(0.0);
                let align = cell_align(*align);
                let justify = self.st.justify && align == HAlign::Left;
                self.flow(content, ml, width, align, justify, None, &ident);
                self.after = if self.after_frame {
                    self.block_gap()
                } else {
                    self.st.par_spacing
                };
            }
            Block::Bookmark { level, title } => self.heading = Some((*level, title.clone())),
            Block::Heading {
                level,
                em,
                content,
                align,
                title,
            } => {
                self.heading = Some((*level, title.clone()));
                // Like a display, measure from the preceding baseline to the
                // top of the first line's caps, without paragraph leading.
                self.gap(em * if *level == 1 { 1.8 } else { 1.44 });
                self.after_display = true;
                self.flow(
                    content,
                    ml,
                    width,
                    cell_align(*align),
                    false,
                    None,
                    &|s: TextStyle| TextStyle {
                        font: bolden(s.font),
                        ..s
                    },
                );
                // An empty heading has a destination and spacing but no ink.
                if self.heading.is_some() {
                    self.y = self.next_y(0., 0., 0.);
                    self.bookmark(self.y);
                    self.fresh = false;
                }
                self.after = em * 0.75;
                self.after_display = true;
            }
            Block::List { items, layout } => {
                for (i, (item, start, indent)) in
                    list_positions(items, *layout, self.m, self.paints).enumerate()
                {
                    let style = item.style;
                    let spacing = layout.spacing.filter(|_| i > 0).map(|l| l.pt(style.size));
                    if spacing.is_none() && matches!(style.font, FontId::Ext(_)) {
                        // Tight lists follow the preceding paragraph and each
                        // other by one line of leading, just like a wrap.
                        if self.embedded && self.after == self.st.par_spacing {
                            self.after = 0.0;
                        }
                        self.gap(self.leading(style.size));
                    } else if i == 0 {
                        self.gap(1.1);
                    }
                    self.flow(
                        &item.content,
                        ml + indent,
                        (width - indent).max(0.0),
                        HAlign::Left,
                        self.st.justify,
                        Some(&Marker {
                            item,
                            x: ml + start,
                            spacing,
                        }),
                        &ident,
                    );
                }
                self.after = if self.embedded {
                    self.block_gap()
                } else {
                    self.st.par_spacing
                };
            }
            Block::RawBlock { text } => {
                self.gap(0.0);
                self.embedded = false;
                let size = self.st.font_size * 0.9;
                let lh = self.lh(size);
                let asc = self.m.ascent(FontId::Mono) * size / 1000.0;
                let desc = self.m.descent(FontId::Mono) * size / 1000.0;
                for line in text.split('\n') {
                    let baseline = self.next_y(asc, lh, desc);
                    if !line.is_empty() {
                        self.bookmark(baseline - asc);
                    }
                    self.items.push(DrawItem::Text {
                        x: ml,
                        y: baseline,
                        font: FontId::Mono,
                        size,
                        paint: 0,
                        text: InlineStr::from(line),
                    });
                    if self.measure.is_some() {
                        self.measure_width(
                            self.items.len() - 1,
                            ml + self.m.str_width(FontId::Mono, size, line),
                            HAlign::Left,
                        );
                    }
                    self.y = baseline;
                    self.fresh = false;
                }
                self.after = self.st.par_spacing;
            }
            Block::Grid {
                columns,
                cells,
                gutter: [col_gap, row_gap],
                align,
                stack,
            } => {
                if cells.is_empty() {
                    return;
                }
                let stack_gap = stack.map(|_| self.block_gap());
                // The first child of a block inherits the gap the parent
                // already resolved, even when the child uses a larger em.
                if self.pending_gap == 0. {
                    self.gap(stack_gap.unwrap_or(0.));
                }
                let widths = column_widths(columns, cells, width, *col_gap, 0.0, |cell| {
                    self.grid_cell_width(cell, width)
                });
                let grid_w = widths.iter().sum::<f64>() + (widths.len() - 1) as f64 * col_gap;
                let left = ml + offset(*align, width - grid_w);
                let first = self.items.len();
                let mut row = Vec::with_capacity(widths.len());
                let mut bottom_up = None;
                for (r, chunk) in cells.chunks(widths.len()).enumerate() {
                    let mut x = left;
                    let mut height = 0.0f64;
                    for (cell, &w) in chunk.iter().zip(&widths) {
                        // Each cell starts fresh at its own origin. Keep its
                        // output until the tallest cell determines the page.
                        let mut inner = Self::new(self.st, self.m, self.paints);
                        inner.cell = Some((w, *align));
                        inner.placed = true;
                        inner.region_height = self.region_height;
                        inner.y = 0.0;
                        inner.heading = self.heading.take();
                        inner.blocks(cell, [0.0; 2]);
                        self.error = self.error.or(inner.error);
                        self.heading = inner.heading;
                        if !inner.fresh && stack.is_none() {
                            self.embedded = inner.embedded;
                        }
                        height = height.max(inner.y);
                        let origin = if *stack == Some(Direction::Rtl) {
                            left + grid_w - (x - left) - w
                        } else {
                            x
                        };
                        row.push((origin, inner.items, inner.bookmarks));
                        x += w + col_gap;
                    }
                    let (page, bottom) = (self.pages.len(), self.y);
                    let top = self.next_y(0.0, if r == 0 { 0. } else { *row_gap }, height);
                    // Bottom-up rows are relative to the bottom of their page
                    // fragment. Resolve that origin once its last row is known.
                    let y = if *stack == Some(Direction::Btt) {
                        if self.pages.len() != page {
                            if let Some((i, b, _)) = bottom_up.take() {
                                let prev = &mut self.pages[page];
                                translate_cell(
                                    &mut prev.items[i..],
                                    &mut prev.bookmarks[b..],
                                    0.,
                                    bottom,
                                );
                            }
                        }
                        let (_, _, start) =
                            *bottom_up.get_or_insert((self.items.len(), self.bookmarks.len(), top));
                        start - top - height
                    } else {
                        top
                    };
                    for (x, mut items, mut marks) in row.drain(..) {
                        translate_cell(&mut items, &mut marks, x, y);
                        self.items.append(&mut items);
                        self.bookmarks.append(&mut marks);
                    }
                    self.y = top + height;
                    self.fresh = false;
                }
                if let Some((i, b, _)) = bottom_up {
                    translate_cell(&mut self.items[i..], &mut self.bookmarks[b..], 0., self.y);
                }
                self.measure_width(first, ml + grid_w, *align);
                self.after_frame |= stack.is_some();
                self.after = stack_gap.unwrap_or(self.st.par_spacing);
            }
            Block::Table {
                columns,
                cells,
                header,
                gutter: [col_gap, row_gap],
                inset,
                stroke,
            } => {
                let (ix, iy) = (*inset, *inset);
                self.gap(1.2 * self.st.font_size);
                if cells.is_empty() {
                    return;
                }
                let widths = column_widths(columns, cells, width, *col_gap, ix, |cell| {
                    // Most headers and body cells are a single text run.
                    // Measure the whole run without allocating a token buffer.
                    if let [Inline::Text { text, style }] = cell.as_slice() {
                        self.m.run_width(*style, self.paints, text.trim())
                    } else {
                        self.cell_width(cell, (width - 2. * ix).max(0.))
                    }
                });
                let ncols = widths.len();
                let table_w: f64 = widths.iter().sum();
                self.measure_width(
                    self.items.len(),
                    ml + table_w + (ncols - 1) as f64 * col_gap,
                    HAlign::Left,
                );
                // Retain the wrapped header and one body row. This keeps the
                // header with the first row and avoids re-laying it out on
                // continuation pages, even for a multi-row header.
                let header_rows = header.map_or(0, |h| h.rows);
                let repeat = header.is_some_and(|h| h.repeat);
                let mut header_height = 0.;
                let mut prepared = Vec::with_capacity(((header_rows + 1) * ncols).min(cells.len()));
                let mut heights = Vec::with_capacity(header_rows + 1);
                for (r, chunk) in cells.chunks(ncols).enumerate() {
                    let mut row_h = 2.0 * iy;
                    for (cell, w) in chunk.iter().zip(&widths) {
                        let (toks, lines) = self.cell_lines(cell, (w - 2.0 * ix).max(0.0));
                        let mut h = 2.0 * iy;
                        for (k, l) in lines.iter().enumerate() {
                            let line = self.cell_extents(&toks, *l);
                            h += if k == 0 {
                                line.asc
                            } else {
                                self.advance(&line, false)
                            } + line.below;
                        }
                        row_h = row_h.max(h);
                        prepared.push((toks, lines));
                    }
                    heights.push(row_h);
                    if r < header_rows && prepared.len() < cells.len() {
                        header_height += row_h + row_gap;
                        // Never emit a page full of repeated headers for each
                        // body row when no body content could be visible.
                        if r + 1 == header_rows
                            && repeat
                            && !self.placed
                            && header_height >= self.height()
                        {
                            self.error =
                                Some("repeating table.header leaves no room for body rows");
                            return;
                        }
                        continue;
                    }
                    // An all-header table is placed as one group as well.
                    let first = r <= header_rows;
                    let mut top = if first {
                        self.next_y(0., 0., header_height + row_h)
                    } else {
                        self.next_y(0., *row_gap, row_h)
                    };
                    let start = if first || (self.fresh && repeat) {
                        0
                    } else {
                        header_rows
                    };
                    let rows = prepared[start * ncols..]
                        .chunks(ncols)
                        .zip(&heights[start..]);
                    for (i, (row, &row_h)) in rows.enumerate() {
                        if i > 0 {
                            top = if !repeat && i == header_rows {
                                self.next_y(0., *row_gap, row_h)
                            } else {
                                self.y + row_gap
                            };
                        }
                        if let Some((weight, color)) = *stroke {
                            // Share edges where cells touch, but leave gutters open.
                            let mut rule = |x, y, w, h| {
                                self.items.push(DrawItem::Rule {
                                    x: x - weight / 2.,
                                    y: y - weight / 2.,
                                    w: w + weight,
                                    h: h + weight,
                                    color,
                                });
                            };
                            let draw_top = self.fresh || (first && i == 0) || *row_gap != 0.0;
                            if *col_gap == 0.0 {
                                if draw_top {
                                    rule(ml, top, table_w, 0.);
                                }
                                rule(ml, top + row_h, table_w, 0.);
                            }
                            let mut cx = ml;
                            for (c, &w) in widths.iter().enumerate() {
                                if *col_gap != 0.0 {
                                    if draw_top {
                                        rule(cx, top, w, 0.);
                                    }
                                    rule(cx, top + row_h, w, 0.);
                                }
                                rule(cx, top, 0., row_h);
                                if c + 1 == ncols || *col_gap != 0.0 {
                                    rule(cx + w, top, 0., row_h);
                                }
                                cx += w + col_gap;
                            }
                        }
                        // Emit pass: cell text, left aligned, body line height.
                        let mut cx = ml;
                        for ((toks, lines), w) in row.iter().zip(&widths) {
                            let cell_w = (w - 2.0 * ix).max(0.0);
                            let mut base = top + iy;
                            for (k, l) in lines.iter().enumerate() {
                                let line = self.cell_extents(toks, *l);
                                self.embedded = line.embedded;
                                base += if k == 0 {
                                    line.asc
                                } else {
                                    self.advance(&line, false)
                                };
                                let start = self.items.len();
                                emit_line(
                                    &mut self.items,
                                    toks,
                                    *l,
                                    cx + ix,
                                    base,
                                    cell_w,
                                    line.size,
                                );
                                if !self.paints.is_empty()
                                    && matches!(toks.get(l.end), Some(Tok::S(_)))
                                    && matches!(toks[l.start..l.end].last(), Some(Tok::W(..)))
                                {
                                    self.mark_wrapped();
                                }
                                if self.items.len() > start {
                                    self.bookmark(base - line.asc);
                                }
                                if line.boxed {
                                    for token in &toks[l.start..l.end] {
                                        if let Tok::Box(_, frame) = token {
                                            self.include_box(frame, base);
                                        }
                                    }
                                }
                                base += line.below;
                            }
                            cx += w + col_gap;
                        }
                        self.y = top + row_h;
                        self.fresh = false;
                    }
                    prepared.truncate(header_rows * ncols);
                    heights.truncate(header_rows);
                }
                self.after = self.st.par_spacing;
            }
            // Strong space survives at page top and breaks tight list adjacency.
            Block::VSpace(v) => {
                self.y += v;
                self.gap(0.);
            }
            // An explicit weak spacer replaces implicit paragraph spacing.
            Block::WeakSpace(v) => self.after = *v,
            Block::VFraction(f) => {
                self.vertical
                    .push((self.items.len(), self.bookmarks.len(), *f));
                self.anchor = None;
                self.after = 0.0;
            }
            Block::PageBreak { weak, odd } => {
                if self.placed {
                    self.error = Some("page break inside a fixed frame");
                    return;
                }
                if !weak || !self.fresh {
                    self.finish_page();
                }
                if odd.is_some_and(|want_odd| want_odd != self.pages.len().is_multiple_of(2)) {
                    self.finish_page();
                }
            }
        }
    }

    /// Lay out inline content one line at a time. The finished line is held
    /// back one step so justification can see which line is last.
    fn flow<F: Fn(TextStyle) -> TextStyle>(
        &mut self,
        content: &'a [Inline],
        x0: f64,
        width: f64,
        align: HAlign,
        justify: bool,
        marker: Option<&Marker>,
        xf: &F,
    ) {
        let mut cur = std::mem::take(&mut self.cur);
        let mut held = std::mem::take(&mut self.held);
        cur.clear();
        held.clear();
        let g = Geom {
            x0,
            width,
            align,
            justify,
            marker,
        };
        let mut st = St {
            w: 0.0,
            fr: 0.0,
            spaces: 0,
            has: false,
            pend_w: 0.0,
            pending: Pending::None,
        };
        let mut meta = Meta {
            on: false,
            w: 0.0,
            spaces: 0,
            hard: false,
            first: true,
        };
        for inl in content {
            match inl {
                Inline::PageNumber(_) => unreachable!("unresolved margin counter"),
                Inline::Equation(eq) => {
                    let style = xf(eq.style);
                    let w = eq.width(style.size);
                    if st.has && st.w + st.pend_w + w > width {
                        self.park(false, &mut cur, &mut held, &mut st, &mut meta, &g);
                    }
                    st.commit_space(&mut cur);
                    cur.push(Atom::Math(eq, style));
                    st.w += w;
                    st.has = true;
                }
                Inline::Box(s) => {
                    let frame = if s.fraction > 0. {
                        Box::default()
                    } else {
                        self.frame(s, width)
                    };
                    if st.has && st.w + st.pend_w + frame.width > width + 1e-6 {
                        self.park(false, &mut cur, &mut held, &mut st, &mut meta, &g);
                    }
                    st.commit_space(&mut cur);
                    st.w += frame.width;
                    st.fr += s.fraction;
                    st.has = true;
                    cur.push(Atom::Box(s, frame));
                }
                Inline::LiteralSpace { text, style } => {
                    let style = xf(*style);
                    let w = self.m.run_width(style, self.paints, text);
                    self.push_word(
                        text,
                        0,
                        text.len() as u32,
                        style,
                        w,
                        &mut cur,
                        &mut held,
                        &mut st,
                        &mut meta,
                        &g,
                    );
                }
                Inline::Text { text, style } => {
                    self.feed_text(
                        text,
                        xf(*style),
                        &mut cur,
                        &mut held,
                        &mut st,
                        &mut meta,
                        &g,
                    );
                }
                Inline::LineBreak => {
                    self.park(true, &mut cur, &mut held, &mut st, &mut meta, &g);
                }
                Inline::WeakSpace(w) => {
                    if st.has {
                        // Replace the markup spaces on either side. Waiting for
                        // the next word also discards the gap at a line break.
                        st.pend_w = *w;
                        st.pending = Pending::Weak;
                    }
                }
                Inline::HSpace(_) | Inline::Fraction(_) | Inline::Percent(_) => {
                    let gap = horizontal_gap(inl, width);
                    self.push_gap(gap, &mut cur, &mut held, &mut st, &mut meta, &g);
                }
            }
        }
        if st.has {
            self.park(false, &mut cur, &mut held, &mut st, &mut meta, &g);
        }
        if meta.on {
            self.place_atoms(&held, &meta, &g, true);
        } else if marker.is_some() {
            self.place_atoms(&[], &meta, &g, true);
        }
        self.cur = cur;
        self.held = held;
    }

    fn feed_text(
        &mut self,
        text: &'a str,
        style: TextStyle,
        cur: &mut Vec<Atom<'a>>,
        held: &mut Vec<Atom<'a>>,
        st: &mut St,
        meta: &mut Meta,
        g: &Geom,
    ) {
        let bytes = text.as_bytes();
        // Faces with a LUT sum integer advances (`unit_div` is 1000 for
        // base-14, unitsPerEm for an embedded face). The font match and
        // the scale sit outside the byte loop.
        if let (None, Some(lut)) = (style.spacing(self.paints), self.m.ascii_units(style.font)) {
            let scale = style.size / self.m.unit_div(style.font);
            let space_w = lut[b' ' as usize] as f64 * scale;
            let mut i = 0;
            while i < bytes.len() {
                let start = i;
                let units = word_units(text, &mut i, style.font, lut, self.m);
                if i > start {
                    self.push_word(
                        text,
                        start as u32,
                        i as u32,
                        style,
                        units as f64 * scale,
                        cur,
                        held,
                        st,
                        meta,
                        g,
                    );
                }
                if i < bytes.len() {
                    note_space(cur, st, space_w);
                    skip_ws(text, &mut i);
                }
            }
            return;
        }
        let advances = self.m.advances(style, self.paints).unwrap_or_default();
        for (word, w) in slow_tokens(text, style, advances, self.m) {
            if let Some(range) = word {
                self.push_word(
                    text,
                    range.start as u32,
                    range.end as u32,
                    style,
                    w,
                    cur,
                    held,
                    st,
                    meta,
                    g,
                );
            } else {
                note_space(cur, st, w);
            }
        }
    }

    #[inline(always)]
    fn push_word(
        &mut self,
        src: &'a str,
        a: u32,
        b: u32,
        style: TextStyle,
        ww: f64,
        cur: &mut Vec<Atom<'a>>,
        held: &mut Vec<Atom<'a>>,
        st: &mut St,
        meta: &mut Meta,
        g: &Geom,
    ) {
        let width = st.w + st.pend_w + ww;
        if st.has && width > g.width {
            // Justified embedded text can tighten its spaces by up to a
            // third. Only inspect the other gaps when a word would wrap.
            let fits = g.justify && matches!(style.font, FontId::Ext(_)) && st.fr == 0.0 && {
                let count = st.spaces + u32::from(st.pending == Pending::Space);
                let shrink = (width - g.width) / f64::from(count.max(1));
                count > 0
                    && (st.pending != Pending::Space || shrink <= st.pend_w / 3.0)
                    && cur
                        .iter()
                        .all(|t| !matches!(t, Atom::S(w) if shrink > *w / 3.0))
            };
            if !fits {
                self.park(false, cur, held, st, meta, g);
            }
        }
        // Only justification needs separate stretchable space atoms. For
        // ordinary prose extend the previous source slice as soon as it fits.
        if !g.justify && st.pending == Pending::Space {
            if let Some(Atom::W(prev, _, end, _, run_width)) = cur.last_mut() {
                if *end + 1 == a
                    && std::ptr::eq(*prev, src)
                    && src.as_bytes()[*end as usize] == b' '
                {
                    *end = b;
                    *run_width += st.pend_w + ww;
                    st.w = width;
                    st.pending = Pending::None;
                    st.pend_w = 0.;
                    return;
                }
            }
        }
        st.commit_space(cur);
        cur.push(Atom::W(src, a, b, style, ww));
        st.w += ww;
        st.has = true;
    }

    fn push_gap(
        &mut self,
        gap: Gap,
        cur: &mut Vec<Atom<'a>>,
        held: &mut Vec<Atom<'a>>,
        st: &mut St,
        meta: &mut Meta,
        g: &Geom,
    ) {
        if st.has && st.w + st.pend_w + gap.w > g.width {
            self.park(false, cur, held, st, meta, g);
            return;
        }
        st.commit_space(cur);
        cur.push(Atom::G(gap));
        st.w += gap.w;
        st.fr += gap.fr;
        st.has = true;
    }

    /// Move the current line into the hold slot, placing the previous one.
    fn park(
        &mut self,
        hard: bool,
        cur: &mut Vec<Atom<'a>>,
        held: &mut Vec<Atom<'a>>,
        st: &mut St,
        meta: &mut Meta,
        g: &Geom,
    ) {
        if !hard && !st.has {
            st.pend_w = 0.0;
            st.pending = Pending::None;
            return;
        }
        // An empty hard line's range does not include a leading space.
        if !st.has {
            cur.clear();
        }
        if meta.on {
            self.place_atoms(held, meta, g, false);
            meta.first = false;
        }
        // Only flexible lines need a second pass. Each gets its own pool of
        // slack, before alignment or justification can consume any of it.
        if st.fr > 0.0 {
            // A newline after a block can leave an initial markup space.
            // It isn't part of the line width and must not shift either edge.
            if let Some(Atom::S(leading)) = cur.first_mut() {
                *leading = 0.0;
            }
            let hang = match cur.last() {
                Some(Atom::W(src, a, b, style, _)) => {
                    overhang(self.m, &src[*a as usize..*b as usize], *style)
                }
                _ => 0.,
            };
            let unit = (g.width - st.w + hang).max(0.0) / st.fr;
            for a in cur.iter_mut() {
                if let Atom::G(gap) = a {
                    gap.w += unit * gap.fr;
                } else if let Atom::Box(s, frame) = a {
                    if s.fraction > 0. {
                        *frame = self.frame(s, unit * s.fraction);
                    }
                }
            }
            st.w = st.w.max(g.width);
            st.fr = 0.0;
        }
        std::mem::swap(cur, held);
        cur.clear();
        meta.w = st.w;
        meta.spaces = st.spaces;
        meta.hard = hard;
        meta.on = true;
        st.w = 0.0;
        st.spaces = 0;
        st.has = false;
        st.pend_w = 0.0;
        st.pending = Pending::None;
    }

    fn place_atoms(&mut self, atoms: &[Atom], meta: &Meta, g: &Geom, last: bool) {
        let mk = if meta.first { g.marker } else { None };
        let runs = atoms.iter().filter_map(|atom| match atom {
            Atom::Math(eq, st) => Some(Run::Math(eq, *st)),
            Atom::W(_, _, _, st, _) => Some(Run::Text(*st)),
            Atom::Box(_, frame) => Some(Run::Box(frame)),
            _ => None,
        });
        let mut line = self.extents(
            runs.chain(mk.map(|m| Run::Text(m.item.style))),
            self.cell.is_some() || self.after_frame || self.after_display,
        );
        line.embedded |= self.after_display;
        self.embedded = line.embedded;
        // Explicit list spacing replaces leading only between items. A
        // continuation line and the first item retain their usual advance.
        let delta = match mk.and_then(|m| m.spacing) {
            Some(gap) => line.asc + gap,
            None => self.advance(&line, meta.first),
        };
        let baseline = self.next_y(line.asc, delta, line.desc);
        // A markup newline before the first run isn't part of the measured
        // width. Don't shift a centered header or pad an unpadded cell.
        let atoms = match atoms {
            [Atom::S(_), rest @ ..] => rest,
            _ => atoms,
        };
        if self.heading.is_some()
            && (mk.is_some()
                || line.boxed
                || atoms
                    .iter()
                    .any(|a| matches!(a, Atom::W(..) | Atom::Math(..))))
        {
            self.bookmark(baseline - line.asc);
        }
        let mut extra = 0.0;
        if g.justify && meta.spaces > 0 && (meta.w > g.width || (!last && !meta.hard)) {
            let e = (g.width - meta.w) / meta.spaces as f64;
            if atoms
                .iter()
                .all(|t| !matches!(t, Atom::S(s) if *s < e || *s < -3.0 * e))
            {
                extra = e;
            }
        }
        let x = g.x0 + offset(g.align, g.width - meta.w);
        if let Some(&Marker { item, x, .. }) = mk.filter(|m| !m.item.marker.is_empty()) {
            self.items.push(DrawItem::Text {
                x,
                y: baseline,
                font: item.style.font,
                size: item.style.size,
                paint: item.style.paint,
                text: InlineStr::from(item.marker.as_str()),
            });
        }
        let start = self.items.len();
        emit_atoms(&mut self.items, atoms, x, baseline, extra);
        if !self.paints.is_empty() && !last && !meta.hard {
            if let Some(Atom::W(src, _, end, _, _)) = atoms.last() {
                if (*end as usize) < src.len() {
                    self.mark_wrapped();
                }
            }
        }
        if let Some(config) = &self.st.line_numbers {
            self.number_line(config, baseline);
        }
        if line.boxed {
            for atom in atoms {
                if let Atom::Box(_, frame) = atom {
                    self.include_box(frame, baseline);
                }
            }
        }
        if let Some(m) = &mut self.measure {
            m.baseline.get_or_insert(baseline);
            self.measure_width(
                start,
                g.x0 + meta.w + extra * f64::from(meta.spaces),
                g.align,
            );
        }
        self.after_frame = line.boxed;
        self.y = baseline + line.below;
        self.fresh = false;
    }

    #[cold]
    fn mark_wrapped(&mut self) {
        let Some(DrawItem::Text {
            text, paint, size, ..
        }) = self.items.last_mut()
        else {
            return;
        };
        let Some(i) = paint.checked_sub(1) else {
            return;
        };
        let p = &self.paints[i as usize];
        if (p.link.is_some() || p.underline || p.decoration.is_some())
            && p.spacing
                .as_ref()
                .is_some_and(|s| s.tracking.pt(*size) != 0.)
        {
            text.mark_wrapped();
        }
    }

    fn cell_extents(&self, toks: &[Tok], l: Line) -> Extents {
        let runs = toks[l.start..l.end].iter().filter_map(|t| match t {
            Tok::Math(eq, st) => Some(Run::Math(eq, *st)),
            Tok::W(_, st, _) => Some(Run::Text(*st)),
            Tok::Box(_, frame) => Some(Run::Box(frame)),
            _ => None,
        });
        self.extents(runs, true)
    }

    /// Tallest run, in pt. Fall back to the body face for empty lines.
    fn extents<'b>(&self, runs: impl Iterator<Item = Run<'b>>, cell: bool) -> Extents {
        let mut line = Extents::default();
        for run in runs {
            let st = match run {
                Run::Text(st) => st,
                Run::Math(eq, st) => {
                    line.math = true;
                    let (asc, desc) = eq.extents(st.size);
                    line.size = line.size.max(st.size);
                    line.asc = line.asc.max(asc);
                    line.below = line.below.max(desc);
                    line.desc = line.desc.max(desc);
                    line.embedded |= self.st.font_family.is_some();
                    continue;
                }
                Run::Box(frame) => {
                    line.boxed = true;
                    line.asc = line.asc.max(frame.baseline);
                    line.below = line.below.max(frame.height - frame.baseline);
                    line.desc = line.desc.max(line.below);
                    continue;
                }
            };
            let embedded = matches!(st.font, FontId::Ext(_));
            line.embedded |= embedded;
            let top = if cell || embedded {
                self.m.cap_height(st.font)
            } else {
                self.m.ascent(st.font)
            };
            line.size = line.size.max(st.size);
            line.asc = line.asc.max(top * st.size / 1000.0);
            line.desc = line.desc.max(self.m.descent(st.font) * st.size / 1000.0);
        }
        if line.size == 0.0 {
            line.size = self.st.font_size;
            if !line.boxed {
                line.asc = self.m.ascent(FontId::Regular) * line.size / 1000.0;
                line.desc = self.m.descent(FontId::Regular) * line.size / 1000.0;
            }
        }
        line
    }

    /// Tokenize and wrap a table cell at the given width.
    fn cell_lines(&self, cell: &'a [Inline], width: f64) -> (Vec<Tok<'a>>, Vec<Line>) {
        let mut toks = Vec::new();
        tokenize(&mut toks, cell, width, self, &ident);
        let mut lines = Vec::new();
        break_lines(&toks, width, &mut lines);
        for line in lines.iter_mut().filter(|l| l.fr > 0.) {
            if let Some(Tok::W(text, style, _)) = toks[line.start..line.end].last() {
                line.w -= overhang(self.m, text, *style);
            }
            let unit = (width - line.w).max(0.) / line.fr;
            for t in &mut toks[line.start..line.end] {
                if let Tok::Box(shape, frame) = t {
                    if shape.fraction > 0. {
                        *frame = self.frame(shape, unit * shape.fraction);
                    }
                }
            }
        }
        (toks, lines)
    }

    /// The available width limits wrapping, but a percentage inset on an
    /// auto block is a fraction of the resulting outer width.
    fn frame_width(&self, body: &'a [Block], width: f64, left: Rel, right: Rel) -> f64 {
        let (mut fixed, mut fraction) = (0., 0.);
        for side in [left, right] {
            match side {
                Rel::Pt(p) => fixed += p,
                Rel::Ratio(r) => fraction += r,
                Rel::Mixed { ratio, pt } => {
                    fixed += pt;
                    fraction += ratio;
                }
            }
        }
        if fraction >= 1. {
            return width;
        }
        let available = (width - left.resolve(width) - right.resolve(width)).max(0.);
        ((self.grid_cell_width(body, available) + fixed) / (1. - fraction)).min(width)
    }

    fn cell_width(&self, content: &'a [Inline], available: f64) -> f64 {
        self.cell_lines(content, available)
            .1
            .iter()
            .map(|line| line.w)
            .fold(0.0, f64::max)
    }

    /// Width-dependent blocks use the available area.
    fn grid_cell_width(&self, cell: &'a [Block], width: f64) -> f64 {
        let mut natural = 0.0f64;
        for block in cell {
            match block {
                Block::Paragraph { content, .. } => {
                    natural = natural.max(self.cell_width(content, width));
                }
                Block::Equation(eq) => natural = natural.max(eq.width(eq.style.size)),
                Block::List { items, layout } => {
                    for (item, _, indent) in list_positions(items, *layout, self.m, self.paints) {
                        natural = natural.max(
                            indent + self.cell_width(&item.content, (width - indent).max(0.0)),
                        );
                    }
                }
                Block::Frame { inset, body, .. } => {
                    natural = natural.max(self.frame_width(body, width, inset[3], inset[1]));
                }
                Block::Shape(s) => natural = natural.max(self.frame(s, width).width),
                Block::Curve(c) => natural = natural.max(c.resolve(width, self.height()).1[0]),
                Block::Line {
                    length: ColSpec::Fixed(w),
                    ..
                } => natural = natural.max(*w),
                Block::Style(_)
                | Block::Bookmark { .. }
                | Block::VSpace(_)
                | Block::WeakSpace(_)
                | Block::VFraction(_)
                | Block::Place { .. }
                | Block::PageBreak { .. } => {}
                _ => return width,
            }
        }
        natural.min(width)
    }
}

/// Keep nonbreaking spaces, including the narrow ones in French guillemets,
/// as actual glyphs rather than stretchable word separators.
fn word_separator(c: char) -> bool {
    !matches!(c, '\u{a0}' | '\u{202f}') && c.is_whitespace()
}

/// `text[i..]` starts with whitespace. One byte for ASCII, one scalar otherwise.
#[inline(always)]
fn byte_is_ws_at(text: &str, i: usize) -> bool {
    let bytes = text.as_bytes();
    if i >= bytes.len() {
        return false;
    }
    let b = bytes[i];
    if b < 0x80 {
        byte_is_ws(b)
    } else {
        text[i..].chars().next().is_some_and(word_separator)
    }
}

/// The word scanner has already identified the first space in this run.
#[inline(always)]
fn skip_ws(text: &str, i: &mut usize) {
    loop {
        if text.as_bytes()[*i] < 0x80 {
            *i += 1;
        } else {
            *i += text[*i..].chars().next().unwrap().len_utf8();
        }
        if !byte_is_ws_at(text, *i) {
            break;
        }
    }
}

/// Record one space. Leading spaces shift x but stay out of the line width;
/// a space after a word waits until the next word is known to fit.
#[inline(always)]
fn note_space<'a>(cur: &mut Vec<Atom<'a>>, st: &mut St, space_w: f64) {
    if !st.has {
        if !matches!(cur.last(), Some(Atom::S(_))) {
            cur.push(Atom::S(space_w));
        }
    } else if st.pending == Pending::None {
        st.pend_w = space_w;
        st.pending = Pending::Space;
    }
}

/// Emit one line of atoms. Same-style words separated by a single source
/// space become one draw item copied from that parent slice.
fn emit_atoms(items: &mut Vec<DrawItem>, atoms: &[Atom], mut x: f64, baseline: f64, extra: f64) {
    let mut sep = Sep::Brk;
    let mut space_x = x;
    let mut buf = InlineStr::new();
    let mut bx = 0.0;
    let mut bs = TextStyle {
        font: FontId::Regular,
        size: 0.0,
        paint: 0,
    };
    let mut has = false;
    let mut span_src: Option<&str> = None;
    let mut span_a = 0usize;
    let mut span_b = 0usize;
    let mut span_ok = false;

    for t in atoms {
        match *t {
            Atom::Math(eq, st) => {
                if has {
                    let mut text = take_run(&mut buf, span_ok, span_src, span_a, span_b);
                    if sep == Sep::Sp {
                        text.push_str(" ");
                    }
                    items.push(DrawItem::Text {
                        x: bx,
                        y: baseline,
                        font: bs.font,
                        size: bs.size,
                        paint: bs.paint,
                        text,
                    });
                    has = false;
                }
                eq.emit(items, x, baseline, st.size);
                x += eq.width(st.size);
                // Preserve a following source space in its own face too.
                bs = st;
                sep = Sep::Cat;
            }
            Atom::W(src, a, b, st, wid) => {
                let a = a as usize;
                let b = b as usize;
                if has && bs == st && sep != Sep::Brk {
                    let extend = span_ok
                        && std::ptr::eq(span_src.unwrap(), src)
                        && ((sep == Sep::Sp && a == span_b + 1 && src.as_bytes()[span_b] == b' ')
                            || (sep == Sep::Cat && a == span_b));
                    if extend {
                        span_b = b;
                    } else {
                        if span_ok {
                            buf = InlineStr::from(&span_src.unwrap()[span_a..span_b]);
                            span_ok = false;
                        }
                        if sep == Sep::Sp {
                            buf.push_str(" ");
                        }
                        buf.push_str(&src[a..b]);
                    }
                } else {
                    if has {
                        items.push(DrawItem::Text {
                            x: bx,
                            y: baseline,
                            font: bs.font,
                            size: bs.size,
                            paint: bs.paint,
                            text: take_run(&mut buf, span_ok, span_src, span_a, span_b),
                        });
                    }
                    // A reader cannot reliably infer word boundaries across
                    // fallback fonts. Keep a real space in its source face.
                    let keep_space = matches!(bs.font, FontId::Ext(_))
                        && sep == Sep::Sp
                        && a > 0
                        && src.as_bytes()[a - 1] == b' ';
                    bx = if keep_space { space_x } else { x };
                    bs = st;
                    span_src = Some(src);
                    span_a = a - usize::from(keep_space);
                    span_b = b;
                    span_ok = true;
                    has = true;
                }
                x += wid;
                sep = Sep::Cat;
            }
            Atom::S(nat) => {
                space_x = x;
                x += nat + extra;
                // A markup space after #h(...) must not rejoin its two runs.
                if sep != Sep::Brk {
                    sep = if extra != 0.0 { Sep::Brk } else { Sep::Sp };
                }
            }
            Atom::G(gap) => {
                x += gap.w;
                sep = Sep::Brk;
            }
            Atom::Box(_, ref frame) => {
                if has {
                    // A transformed frame can overlap the preceding word.
                    // Keep the source space instead of relying on the ink gap.
                    let mut text = take_run(&mut buf, span_ok, span_src, span_a, span_b);
                    if sep == Sep::Sp {
                        text.push_str(" ");
                    }
                    items.push(DrawItem::Text {
                        x: bx,
                        y: baseline,
                        font: bs.font,
                        size: bs.size,
                        paint: bs.paint,
                        text,
                    });
                    has = false;
                }
                frame.emit(items, x, baseline);
                x += frame.width;
                sep = Sep::Brk;
            }
        }
    }
    if has {
        items.push(DrawItem::Text {
            x: bx,
            y: baseline,
            font: bs.font,
            size: bs.size,
            paint: bs.paint,
            text: take_run(&mut buf, span_ok, span_src, span_a, span_b),
        });
    }
}

fn take_run(
    buf: &mut InlineStr,
    span_ok: bool,
    span_src: Option<&str>,
    span_a: usize,
    span_b: usize,
) -> InlineStr {
    if span_ok {
        InlineStr::from(&span_src.unwrap()[span_a..span_b])
    } else {
        std::mem::take(buf)
    }
}

/// Emit merged draw runs for a cell line. Fractional gaps use the cell's
/// content width, not the column width including padding.
fn emit_line(
    items: &mut Vec<DrawItem>,
    toks: &[Tok],
    l: Line,
    mut x: f64,
    baseline: f64,
    width: f64,
    size: f64,
) {
    let unit = if l.fr > 0.0 {
        (width - l.w).max(0.0) / l.fr
    } else {
        0.0
    };
    let mut sep = Sep::Brk;
    let mut buf = InlineStr::new();
    let mut bx = 0.0;
    let mut bs = TextStyle {
        font: FontId::Regular,
        size,
        paint: 0,
    };
    let mut has = false;
    for t in &toks[l.start..l.end] {
        match *t {
            Tok::Math(eq, st) => {
                if has {
                    items.push(DrawItem::Text {
                        x: bx,
                        y: baseline,
                        font: bs.font,
                        size: bs.size,
                        paint: bs.paint,
                        text: std::mem::take(&mut buf),
                    });
                    has = false;
                }
                eq.emit(items, x, baseline, st.size);
                x += eq.width(st.size);
                sep = Sep::Brk;
            }
            Tok::W(w, st, wid) => {
                if has && bs == st && sep != Sep::Brk {
                    if sep == Sep::Sp {
                        buf.push_str(" ");
                    }
                    buf.push_str(w);
                } else {
                    if has {
                        items.push(DrawItem::Text {
                            x: bx,
                            y: baseline,
                            font: bs.font,
                            size: bs.size,
                            paint: bs.paint,
                            text: std::mem::take(&mut buf),
                        });
                    }
                    bx = x;
                    bs = st;
                    buf.push_str(w);
                    has = true;
                }
                x += wid;
                sep = Sep::Cat;
            }
            Tok::S(nat) => {
                x += nat;
                if sep != Sep::Brk {
                    sep = Sep::Sp;
                }
            }
            Tok::G(gap) => {
                x += gap.w + unit * gap.fr;
                sep = Sep::Brk;
            }
            Tok::Box(_, ref frame) => {
                if has {
                    items.push(DrawItem::Text {
                        x: bx,
                        y: baseline,
                        font: bs.font,
                        size: bs.size,
                        paint: bs.paint,
                        text: std::mem::take(&mut buf),
                    });
                    has = false;
                }
                frame.emit(items, x, baseline);
                x += frame.width;
                sep = Sep::Brk;
            }
            Tok::B => {}
        }
    }
    if has {
        items.push(DrawItem::Text {
            x: bx,
            y: baseline,
            font: bs.font,
            size: bs.size,
            paint: bs.paint,
            text: buf,
        });
    }
}

/// ASCII bytes that `char::is_whitespace` treats as whitespace.
#[inline(always)]
fn byte_is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

fn push_space<'a>(toks: &mut Vec<Tok<'a>>, space_w: f64) {
    if !matches!(toks.last(), Some(Tok::S(_))) {
        toks.push(Tok::S(space_w));
    }
}

/// Scan once up to the next space, accumulating advances in font units.
/// Ordinary letters need a single range test and no UTF-8 decoding.
#[inline(always)]
fn word_units<M: FontMetrics>(
    text: &str,
    i: &mut usize,
    font: FontId,
    lut: &[u16; 128],
    m: &M,
) -> u64 {
    let mut units = 0;
    while let Some(&b) = text.as_bytes().get(*i) {
        if (b'!'..=0x7f).contains(&b) {
            units += u64::from(lut[b as usize]);
            *i += 1;
        } else if byte_is_ws_at(text, *i) {
            break;
        } else {
            let c = text[*i..].chars().next().unwrap();
            units += u64::from(m.char_units(font, c));
            *i += c.len_utf8();
        }
    }
    units
}

/// Word widths from a byte LUT. The font match happened once, outside.
fn push_text_lut<'a, M: FontMetrics>(
    toks: &mut Vec<Tok<'a>>,
    text: &'a str,
    st: TextStyle,
    lut: &[u16; 128],
    m: &M,
) {
    let scale = st.size / m.unit_div(st.font);
    let space_w = lut[b' ' as usize] as f64 * scale;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let units = word_units(text, &mut i, st.font, lut, m);
        if i > start {
            toks.push(Tok::W(&text[start..i], st, units as f64 * scale));
        }
        if i < bytes.len() {
            push_space(toks, space_w);
            skip_ws(text, &mut i);
        }
    }
}

/// Shared fallback for adjusted advances and fonts without a byte LUT.
/// Each word keeps its original source range; only spaces can break a line.
fn slow_tokens<'a, M: FontMetrics>(
    text: &'a str,
    st: TextStyle,
    advances: Advances,
    m: &'a M,
) -> impl Iterator<Item = (Option<std::ops::Range<usize>>, f64)> + 'a {
    let space = m.char_width(st.font, ' ') * st.size / 1000. + advances.word_extra;
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, c) = chars.next()?;
        let gap = word_separator(c);
        while chars.next_if(|&(_, c)| word_separator(c) == gap).is_some() {}
        let end = chars.peek().map_or(text.len(), |&(i, _)| i);
        // The space has tracking on both sides within a run. The left
        // advance stays with the word if the space breaks the line.
        let tail = if end < text.len() {
            advances.tracking
        } else {
            0.
        };
        if gap {
            Some((None, space + tail))
        } else {
            let word = &text[start..end];
            let w = m.str_width(st.font, st.size, word) + advances.extra(word) + tail;
            Some((Some(start..end), w))
        }
    })
}

/// Split inline content into word/space tokens; words get `xf`-mapped styles.
/// One forward scan per run (first-fit, Θ(n)); width is one table load per byte.
fn tokenize<'a, M: FontMetrics, F: Fn(TextStyle) -> TextStyle>(
    toks: &mut Vec<Tok<'a>>,
    content: &'a [Inline],
    width: f64,
    lx: &Lx<'a, M>,
    xf: &F,
) {
    let m = lx.m;
    for i in content {
        match i {
            Inline::Equation(eq) => toks.push(Tok::Math(eq, xf(eq.style))),
            Inline::Box(shape) => {
                let frame = if shape.fraction > 0. {
                    Box::default()
                } else {
                    lx.frame(shape, width)
                };
                toks.push(Tok::Box(shape, frame));
            }
            Inline::LiteralSpace { text, style } => {
                let st = xf(*style);
                toks.push(Tok::W(text, st, m.run_width(st, lx.paints, text)));
            }
            Inline::Text { text, style } => {
                let st = xf(*style);
                let advances = m.advances(st, lx.paints);
                if let (None, Some(lut)) = (advances, m.ascii_units(st.font)) {
                    push_text_lut(toks, text, st, lut, m);
                } else {
                    for (word, w) in slow_tokens(text, st, advances.unwrap_or_default(), m) {
                        if let Some(range) = word {
                            toks.push(Tok::W(&text[range], st, w));
                        } else {
                            push_space(toks, w);
                        }
                    }
                }
            }
            Inline::PageNumber(_) => unreachable!("page number in table cell"),
            Inline::LineBreak => toks.push(Tok::B),
            Inline::WeakSpace(w) => {
                if matches!(toks.last(), Some(Tok::S(_))) {
                    toks.pop();
                }
                toks.push(Tok::S(*w));
            }
            Inline::HSpace(_) | Inline::Fraction(_) | Inline::Percent(_) => {
                toks.push(Tok::G(horizontal_gap(i, width)));
            }
        }
    }
}

/// Greedy line breaking at space tokens; `LineBreak` forces a break.
fn break_lines(toks: &[Tok], width: f64, lines: &mut Vec<Line>) {
    let mut start = 0usize;
    let mut end = 0usize;
    let mut w = 0.0f64;
    let mut fr = 0.0;
    let mut pend_w = 0.0f64; // uncommitted space width
    for (i, tok) in toks.iter().enumerate() {
        let advance = match *tok {
            Tok::W(_, _, ww) => ww,
            Tok::Math(eq, st) => eq.width(st.size),
            Tok::Box(_, ref frame) => frame.width,
            Tok::G(gap) => gap.w,
            Tok::B => 0.0,
            Tok::S(sw) => {
                if start == end {
                    start = i + 1;
                    end = start;
                } else {
                    pend_w += sw;
                }
                continue;
            }
        };
        // Adding and then subtracting a table inset can lose a few ulps.
        if matches!(tok, Tok::B) || (end > start && w + pend_w + advance > width + 1e-9) {
            lines.push(Line { start, end, w, fr });
            w = 0.0;
            fr = 0.0;
            pend_w = 0.0;
            // Carry a wrapped word, but not the break or an overflowing gap.
            if !matches!(tok, Tok::W(..) | Tok::Math(..) | Tok::Box(..)) {
                start = i + 1;
                end = start;
                continue;
            }
            start = i;
        }
        if let Tok::G(gap) = tok {
            fr += gap.fr;
        } else if let Tok::Box(shape, _) = tok {
            fr += shape.fraction;
        }
        // Match the addition order in push_word, so reflow at exactly the
        // measured auto width doesn't wrap the last word by a rounding error.
        w = w + pend_w + advance;
        end = i + 1;
        pend_w = 0.0;
    }
    if end > start {
        lines.push(Line { start, end, w, fr });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(doc: &Document, metrics: &impl FontMetrics) -> Vec<Page> {
        super::layout(doc, metrics).unwrap()
    }

    struct Fake;
    impl FontMetrics for Fake {
        fn char_width(&self, _f: FontId, _c: char) -> f64 {
            500.0
        }

        fn cap_height(&self, font: FontId) -> f64 {
            match font {
                FontId::Ext(0) => 680.0,
                FontId::Ext(1) => 700.0,
                _ => self.ascent(font),
            }
        }
    }

    fn tdoc(blocks: Vec<Block>) -> Document {
        Document {
            styles: Styles::default(),
            blocks,
            metadata: Metadata::default(),
            fonts: vec![],
            paints: vec![],
        }
    }

    fn para(words: usize) -> Block {
        let text = vec!["aaaa"; words].join(" ");
        Block::Paragraph {
            content: cell(&text),
            align: HAlign::Left,
        }
    }

    fn texts(p: &Page) -> Vec<(f64, f64, &str, FontId, f64)> {
        p.items
            .iter()
            .filter_map(|i| match i {
                DrawItem::Text {
                    x,
                    y,
                    font,
                    size,
                    text,
                    ..
                } => Some((*x, *y, text.as_str(), *font, *size)),
                _ => None,
            })
            .collect()
    }

    fn rules(p: &Page) -> Vec<(f64, f64, f64, f64, [u8; 3])> {
        p.items
            .iter()
            .filter_map(|i| match i {
                DrawItem::Rule { x, y, w, h, color } => Some((*x, *y, *w, *h, *color)),
                _ => None,
            })
            .collect()
    }

    fn text(t: &str) -> Inline {
        Inline::Text {
            text: t.into(),
            style: TextStyle {
                font: FontId::Regular,
                size: 11.0,
                paint: 0,
            },
        }
    }

    fn cell(t: &str) -> Vec<Inline> {
        vec![text(t)]
    }

    fn list_item(depth: usize, marker: &str, body: &str) -> ListItem {
        ListItem {
            content: cell(body),
            marker: marker.into(),
            style: TextStyle {
                font: FontId::Regular,
                size: 11.0,
                paint: 0,
            },
            depth,
        }
    }

    #[test]
    fn smart_quote_spacing_survives_line_breaking() {
        let quote = "«\u{202f}a\u{202f}»";
        let doc = tdoc(vec![Block::Paragraph {
            content: cell(quote),
            align: HAlign::Left,
        }]);
        let pages = layout(&doc, &Fake);
        assert_eq!(texts(&pages[0])[0].2, quote);
    }

    // Fake metrics: word "aaaa" = 4*500*11/1000 = 22pt; space = 5.5pt.
    // Text width = 595.276 - 2*70.866 = 453.544 -> 16 words/line.
    // ascent 718 -> first baseline = 70.866 + 7.898 = 78.764; lh = 14.0.

    #[test]
    fn layout_wraps_greedily() {
        let doc = tdoc(vec![para(33)]);
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 1);
        let items = texts(&pages[0]);
        // 16 + 16 + 1 words -> 3 merged runs
        assert_eq!(items.len(), 3);
        let (x, y, ..) = items[0];
        assert!((x - 70.866).abs() < 1e-6);
        assert!((y - 78.764).abs() < 1e-3);
        assert!((items[1].1 - items[0].1 - 14.39).abs() < 1e-6);
        assert!((items[2].1 - items[1].1 - 14.39).abs() < 1e-6);
        // first line has 16 words merged
        assert_eq!(items[0].2.matches("aaaa").count(), 16);
    }

    #[test]
    fn layout_page_break() {
        let doc = tdoc(vec![
            para(3),
            Block::PageBreak {
                weak: false,
                odd: None,
            },
            para(3),
        ]);
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].items.len(), 1);
        let items = texts(&pages[1]);
        assert_eq!(items.len(), 1);
        assert!((items[0].1 - 78.764).abs() < 1e-3); // back at top margin
    }

    #[test]
    fn layout_paginates_long_paragraph() {
        let doc = tdoc(vec![para(1200)]); // ~75 lines > ~49/page
        let pages = layout(&doc, &Fake);
        assert!(pages.len() >= 2);
        assert!(!pages[1].items.is_empty());
    }

    #[test]
    fn direct_headings_keep_block_spacing_and_plain_bookmark_titles() {
        let (nodes, mut diags) = crate::syntax::parse(
            "#heading(none)\n#heading(numbering: \"1.1\", depth: 2, offset: 2)[\n  I'm here\n]\nBody",
        );
        let doc = crate::eval::eval_plain(nodes, &mut diags, std::path::Path::new("."));
        assert!(diags.is_empty(), "{diags:?}");
        let pages = layout(&doc, &crate::font::Afm);
        let marks = &pages[0].bookmarks;
        assert_eq!(marks[0].title.as_deref(), Some(" "));
        assert_eq!(marks[1].title.as_deref(), Some("0.0.0.1  I'm here "));
        let items = texts(&pages[0]);
        assert_eq!(items[0].2, "0.0.0.1 I’m here");
        assert!((items[0].1 - doc.styles.margin_top - 11. * (1.44 + 0.645)).abs() < 1e-6);
        assert!((items[1].1 - items[0].1 - 11. * (0.75 + 0.658)).abs() < 1e-6);
    }

    #[test]
    fn layout_heading_and_list() {
        let (nodes, mut diags) = crate::syntax::parse("= Title\n+ first\n+ second");
        let doc = crate::eval::eval_plain(nodes, &mut diags, std::path::Path::new("."));
        assert!(diags.is_empty(), "{diags:?}");
        let pages = layout(&doc, &Fake);
        assert_eq!(pages[0].bookmarks.len(), 1);
        assert_eq!(pages[0].bookmarks[0].title.as_deref(), Some("Title"));
        let items = texts(&pages[0]);
        // heading: bold 15.4pt (1.4em)
        let (_, hy, ht, hf, hs) = items[0];
        assert_eq!(ht, "Title");
        assert_eq!(hf, FontId::Bold);
        assert!((hs - 15.4).abs() < 1e-6);
        assert!((hy - (70.866 + 718.0 * 15.4 / 1000.0)).abs() < 1e-3);
        // marker "1." at margin_left, item text at margin + marker + 0.5em
        // (fake metrics: "1." = 2 chars * 500 * 11 / 1000 = 11pt + 5.5 = 16.5)
        let m1 = items.iter().find(|i| i.2 == "1.").unwrap();
        assert!((m1.0 - 70.866).abs() < 1e-6);
        let it1 = items.iter().find(|i| i.2 == "first").unwrap();
        assert!((it1.0 - 70.866 - 16.5).abs() < 1e-6);
        assert_eq!(m1.1, it1.1); // same baseline
        let m2 = items.iter().find(|i| i.2 == "2.").unwrap();
        // item 2 baseline = item1 baseline + lh
        assert!((m2.1 - m1.1 - 14.39).abs() < 1e-6);
    }

    #[test]
    fn nested_markers_hang_from_parent_text_and_restore_each_level() {
        let mut child = list_item(1, "‣", "aaaa bbbb");
        child.style = TextStyle {
            font: FontId::Italic,
            size: 12.0,
            paint: 1,
        };
        let mut doc = tdoc(vec![Block::List {
            layout: ListLayout::default(),
            items: vec![
                list_item(0, "10.", "root"),
                child,
                list_item(2, "–", "ab"),
                list_item(1, "i.", "cd"),
                list_item(0, "11.", "end"),
            ],
        }]);
        doc.paints.push(Paint::default());
        doc.styles.page_width = doc.styles.margin_left + 60.0 + doc.styles.margin_right;
        let pages = layout(&doc, &Fake);
        let runs = texts(&pages[0]);
        assert_eq!(runs.len(), 11);
        assert_eq!(
            (runs[2].2, runs[2].3, runs[2].4),
            ("‣", FontId::Italic, 12.0)
        );
        assert!(matches!(pages[0].items[2], DrawItem::Text { paint: 1, .. }));
        assert_eq!(runs[2].1, runs[3].1);
        assert_eq!(runs[4].2, "bbbb");
        assert!(runs[4].1 > runs[3].1);
        // '10.' hangs by 22pt, the 12pt child hangs by a further 12pt.
        let offsets = [0., 22., 22., 34., 34., 34., 45., 22., 38.5, 0., 22.];
        for (run, offset) in runs.iter().zip(offsets) {
            assert!((run.0 - doc.styles.margin_left - offset).abs() < 1e-6);
        }
    }

    #[test]
    fn embedded_list_items_and_wraps_share_leading() {
        let style = TextStyle {
            font: FontId::Ext(0),
            size: 10.0,
            paint: 0,
        };
        let item = ListItem {
            marker: "•".into(),
            style,
            content: vec![Inline::Text {
                text: "aaaa bbbb".into(),
                style,
            }],
            depth: 0,
        };
        let mut doc = tdoc(vec![
            Block::Paragraph {
                content: vec![Inline::Text {
                    text: "lead".into(),
                    style,
                }],
                align: HAlign::Left,
            },
            Block::List {
                layout: ListLayout::default(),
                items: vec![item.clone(), item],
            },
        ]);
        doc.styles.font_size = 10.0;
        doc.styles.par_spacing = 12.0;
        doc.styles.page_width = doc.styles.margin_left + 40.0 + doc.styles.margin_right;
        for (height, leading) in [(16.5, 6.5), (13.0, 3.0)] {
            doc.styles.line_height = height;
            let pages = layout(&doc, &Fake);
            let runs = texts(&pages[0]);
            assert_eq!(runs.len(), 7);
            assert_eq!(runs[1].3, FontId::Ext(0));
            for (line, i) in [0, 2, 3, 5, 6].into_iter().enumerate() {
                let expected = doc.styles.margin_top + 6.8 + line as f64 * (6.8 + leading);
                assert!((runs[i].1 - expected).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn styled_list_spacing_replaces_leading_only_between_items() {
        let style = TextStyle {
            font: FontId::Ext(0),
            size: 10.0,
            paint: 0,
        };
        let run = |s: &str| {
            vec![Inline::Text {
                text: s.into(),
                style,
            }]
        };
        let item = ListItem {
            marker: "•".into(),
            style,
            depth: 0,
            content: run("aaaa bbbb"),
        };
        let mut doc = tdoc(vec![
            Block::Paragraph {
                content: run("lead"),
                align: HAlign::Left,
            },
            Block::List {
                layout: ListLayout {
                    indent: Some(Length::Em(1.15)),
                    body_indent: Some(Length::Pt(3.0)),
                    spacing: Some(Length::Em(0.9)),
                },
                items: vec![item.clone(), item],
            },
        ]);
        // A 10pt text wrapper within an 11pt document.
        doc.styles.leading = Some(Length::Em(0.6));
        doc.styles.page_width = doc.styles.margin_left + 50.0 + doc.styles.margin_right;
        let pages = layout(&doc, &Fake);
        let runs = texts(&pages[0]);
        assert_eq!(runs.len(), 7);
        for (i, dx) in [0., 11.5, 19.5, 19.5, 11.5, 19.5, 19.5]
            .into_iter()
            .enumerate()
        {
            assert!((runs[i].0 - doc.styles.margin_left - dx).abs() < 1e-6);
        }
        // Cap height is 6.8pt. The first item and both wraps get 6pt of
        // leading; only the second marker gets the requested 9pt gap.
        for (a, b, gap) in [(0, 1, 6.), (2, 3, 6.), (3, 4, 9.), (5, 6, 6.)] {
            assert!((runs[b].1 - runs[a].1 - 6.8 - gap).abs() < 1e-6);
        }
    }

    #[test]
    fn justified_embedded_list_can_tighten_word_spaces_without_overlapping() {
        let style = TextStyle {
            font: FontId::Ext(0),
            size: 10.,
            paint: 0,
        };
        let mut doc = tdoc(vec![Block::List {
            layout: ListLayout::default(),
            items: vec![ListItem {
                marker: "•".into(),
                style,
                depth: 0,
                content: vec![Inline::Text {
                    text: "aaaa bbbb".into(),
                    style,
                }],
            }],
        }]);
        // The marker takes 10pt; two 20pt words normally have a 5pt gap.
        for (width, justify, fits) in [(54., true, true), (53., true, false), (54., false, false)] {
            doc.styles.page_width = doc.styles.margin_left + width + doc.styles.margin_right;
            doc.styles.justify = justify;
            let pages = layout(&doc, &Fake);
            let runs = texts(&pages[0]);
            assert_eq!(runs[1].1 == runs[2].1, fits);
            if fits {
                assert!((runs[2].0 - runs[1].0 - 24.).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn bookmark_follows_replacement_frame_after_page_break() {
        let mut doc = tdoc(vec![
            para(1),
            Block::Bookmark {
                level: 2,
                title: Some("Original".into()),
            },
            Block::Frame {
                inset: Box::new([3.0, 0.0, 0.0, 0.0].map(Rel::Pt)),
                auto_width: false,
                above: None,
                below: None,
                body: vec![Block::Paragraph {
                    content: cell("REPLACEMENT"),
                    align: HAlign::Left,
                }],
            },
            Block::Line {
                length: ColSpec::Auto,
                stroke: 1.0,
                color: [0; 3],
            },
        ]);
        doc.styles.page_height = doc.styles.margin_top + doc.styles.margin_bottom + 22.0;
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 2);
        assert!(pages[0].bookmarks.is_empty());
        assert_eq!(pages[1].bookmarks.len(), 1);
        let mark = &pages[1].bookmarks[0];
        assert_eq!((mark.level, mark.title.as_deref()), (2, Some("Original")));
        assert!((mark.y - doc.styles.margin_top - 3.0).abs() < 1e-6);
        assert!((texts(&pages[1])[0].1 - mark.y - 7.898).abs() < 1e-6);
    }

    #[test]
    fn bookmark_skips_empty_lines_and_rules_and_moves_with_text() {
        let doc = tdoc(vec![
            Block::Bookmark {
                level: 1,
                title: Some("Code".into()),
            },
            Block::Paragraph {
                content: vec![Inline::LineBreak],
                align: HAlign::Left,
            },
            Block::Line {
                length: ColSpec::Auto,
                stroke: 1.0,
                color: [0; 3],
            },
            Block::VFraction(1.0),
            Block::RawBlock {
                text: "example".into(),
            },
            Block::Bookmark {
                level: 2,
                title: Some("Cell".into()),
            },
            Block::Table {
                columns: vec![ColSpec::Auto],
                cells: vec![cell("title")],
                header: None,
                gutter: [0.0; 2],
                inset: 0.,
                stroke: None,
            },
        ]);
        let pages = layout(&doc, &Fake);
        let runs = texts(&pages[0]);
        let marks = &pages[0].bookmarks;
        assert_eq!(marks.len(), 2);
        for (mark, run) in marks.iter().zip(runs) {
            assert!((mark.y + run.4 * 0.718 - run.1).abs() < 1e-6);
        }
    }

    #[test]
    fn layout_justify_and_center() {
        let mut doc = tdoc(vec![para(33)]);
        doc.styles.justify = true;
        let pages = layout(&doc, &Fake);
        // justified lines: spaces stretched -> per-word draw items
        // 16 + 16 + 1(last line unmerged? same style unstretched -> merges)
        let items = texts(&pages[0]);
        assert_eq!(items.len(), 33);

        let mut doc = tdoc(vec![Block::Paragraph {
            content: cell("aaaa"),
            align: HAlign::Center,
        }]);
        doc.styles.justify = false;
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        // centered: x = margin_left + (453.544 - 22)/2
        assert!((items[0].0 - (70.866 + (453.544 - 22.0) / 2.0)).abs() < 1e-3);
    }

    #[test]
    fn layout_raw_and_vspace() {
        let doc = tdoc(vec![
            para(1),
            Block::RawBlock {
                text: "code\ntwo".into(),
            },
            Block::VSpace(20.0),
            para(1),
        ]);
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        let raw: Vec<_> = items.iter().filter(|i| i.3 == FontId::Mono).collect();
        assert_eq!(raw.len(), 2);
        assert!((raw[0].4 - 9.9).abs() < 1e-6);
        // paragraph gap collapses with raw spacing; then VSpace + para gap.
        let p2 = items.last().unwrap();
        // y of para2 = para1_top(70.866) + lh(14) + gap(6.7) + 2*raw_lh + gap(6.7) + 20 + gap(6.7) + asc
        // para1 baseline = 70.866 + 7.898; raw adds lh(9.9*1.3082) per line,
        // first raw line also takes the 6.05 gap; vspace stacks gap+20; para2 adds its lh.
        let expect = 70.866 + 7.898 + 2.0 * (9.9 * 1.3082) + 6.05 + 6.05 + 20.0 + 14.39;
        assert!((p2.1 - expect).abs() < 1e-3);
    }

    #[test]
    fn layout_hspace_and_linebreak() {
        let doc = tdoc(vec![Block::Paragraph {
            content: vec![
                text("aa"),
                Inline::HSpace(50.0),
                text("bb"),
                Inline::LineBreak,
                text("cc"),
            ],
            align: HAlign::Left,
        }]);
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert_eq!(items.len(), 3); // "aa", "bb", "cc"
                                    // bb is 11pt (aa width) + 50pt h-space to the right
        assert!((items[1].0 - items[0].0 - 11.0 - 50.0).abs() < 1e-6);
        // cc on next baseline
        assert!((items[2].1 - items[0].1 - 14.39).abs() < 1e-6);
    }

    #[test]
    fn embedded_cap_heights_replace_ascent_and_paragraph_leading() {
        let run = |font, size| Inline::Text {
            text: "A".into(),
            style: TextStyle {
                font: FontId::Ext(font),
                size,
                paint: 0,
            },
        };
        let mut doc = tdoc(vec![
            Block::Paragraph {
                content: vec![run(1, 20.0)],
                align: HAlign::Center,
            },
            Block::Paragraph {
                content: vec![run(0, 10.0), Inline::LineBreak, run(0, 10.0), run(1, 10.0)],
                align: HAlign::Left,
            },
            Block::Line {
                length: ColSpec::Auto,
                stroke: 0.4,
                color: [0; 3],
            },
            Block::Paragraph {
                content: vec![run(0, 10.0)],
                align: HAlign::Left,
            },
        ]);
        doc.styles.margin_top = 30.0;
        doc.styles.font_size = 10.0;
        doc.styles.line_height = 13.0;
        doc.styles.par_spacing = 4.0;
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert_eq!(items[0].1, 44.0); // 30pt margin + 14pt caps
        assert!((items[1].1 - 54.8).abs() < 1e-6); // 4pt gap, no descent
        assert!((items[2].1 - 64.8).abs() < 1e-6); // 3pt leading + taller 7pt caps
        let rule = rules(&pages[0])[0];
        assert!((rule.1 + rule.3 / 2.0 - 68.8).abs() < 1e-6);
        assert!((items[4].1 - 79.6).abs() < 1e-6);
    }

    #[test]
    fn fractions_split_each_line_after_fixed_and_percentage_gaps() {
        let content = vec![
            text(" aa"),
            Inline::Fraction(1.0),
            text("bbbb"),
            Inline::Fraction(2.0),
            text("cc"),
            Inline::LineBreak,
            text("x"),
            Inline::Percent(0.25),
            text("y"),
            Inline::HSpace(4.0),
            Inline::Fraction(1.0),
            text("z"),
        ];
        let mut doc = tdoc(vec![
            Block::Paragraph {
                content: content.clone(),
                align: HAlign::Center,
            },
            Block::Table {
                columns: vec![ColSpec::Fixed(150.0)],
                cells: vec![content],
                header: None,
                gutter: [0.0; 2],
                inset: 5.,
                stroke: None,
            },
        ]);
        doc.styles.page_width = doc.styles.margin_left + 140.0 + doc.styles.margin_right;
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert_eq!(items.len(), 12);
        // Both content areas are 140pt wide: 44pt of text leaves 32pt/64pt.
        for (row, left) in items.chunks(6).zip([70.866, 75.866]) {
            for (item, offset) in row.iter().zip([0.0, 43.0, 129.0, 0.0, 40.5, 134.5]) {
                assert!((item.0 - left - offset).abs() < 1e-6);
            }
            assert!((row[3].1 - row[0].1 - 14.39).abs() < 1e-6);
        }
    }

    #[test]
    fn margin_numbers_track_wrapping_flexible_space_and_page_scope() {
        let (nodes, mut diags) = crate::syntax::parse(
            r#"#set page(width: 87pt, height: 160pt, margin: 30pt)
            #set par.line(numbering: "I", number-clearance: 3pt, number-align: left)
            abc def
            #v(1fr)
            ghi
            #pagebreak()
            jkl
            #pagebreak()
            #set par.line(numbering-scope: "page", number-margin: right)
            mno#parbreak()pqr"#,
        );
        let doc = crate::eval::eval_plain(nodes, &mut diags, std::path::Path::new("."));
        assert!(diags.is_empty(), "{diags:?}");
        let pages = layout(&doc, &Fake);
        let runs = texts(&pages[0]);
        assert_eq!(
            runs.iter().map(|r| r.2).collect::<Vec<_>>(),
            ["abc", "def", "ghi", "I", "II", "III"]
        );
        for (line, label) in runs[..3].iter().zip(&runs[3..]) {
            assert_eq!(line.1, label.1);
            assert_eq!(label.0, 10.5);
        }
        assert_eq!(texts(&pages[1])[1].2, "IV");
        let last = texts(&pages[2]);
        assert_eq!((last[2].2, last[3].2), ("I", "II"));
        assert_eq!(last[2].0, 60.);
    }

    #[test]
    fn fractional_gaps_allow_end_punctuation_to_hang_on_each_line() {
        let content = vec![
            text("a"),
            Inline::Fraction(1.),
            text("b."),
            Inline::LineBreak,
            text("c"),
            Inline::Fraction(1.),
            text("d:"),
        ];
        let mut doc = tdoc(vec![
            Block::Paragraph {
                content: content.clone(),
                align: HAlign::Left,
            },
            Block::Table {
                columns: vec![ColSpec::Fixed(110.)],
                cells: vec![content],
                header: None,
                gutter: [0.; 2],
                inset: 5.,
                stroke: None,
            },
        ]);
        let left = doc.styles.margin_left;
        doc.styles.page_width = left + 100. + doc.styles.margin_right;
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert_eq!(items.len(), 8);
        // Only 20% of a period and 70% of a colon count towards the right edge.
        for (row, right) in items.chunks(4).zip([left + 100., left + 105.]) {
            assert!((row[1].0 + 6.6 - right).abs() < 1e-6);
            assert!((row[3].0 + 9.35 - right).abs() < 1e-6);
        }
    }

    #[test]
    fn spaces_around_fractions_keep_same_style_runs_at_opposite_edges() {
        let emph = |s: &str| Inline::Text {
            text: s.into(),
            style: TextStyle {
                font: FontId::Italic,
                size: 10.0,
                paint: 0,
            },
        };
        let row = vec![
            emph("Degree"),
            text(" "),
            Inline::Fraction(1.0),
            text(" "),
            emph("May 2027"),
        ];
        let mut rows = row.clone();
        rows.push(Inline::LineBreak);
        rows.extend_from_slice(&row);
        let doc = tdoc(vec![
            Block::Paragraph {
                content: row,
                align: HAlign::Left,
            },
            Block::Paragraph {
                content: rows.clone(),
                align: HAlign::Left,
            },
            Block::Table {
                columns: vec![ColSpec::Fr(1.0)],
                cells: vec![rows],
                header: None,
                gutter: [0.0; 2],
                inset: 0.,
                stroke: None,
            },
        ]);
        let pages = layout(&doc, &Fake);
        let runs = texts(&pages[0]);
        assert_eq!(runs.len(), 10);
        let right = doc.styles.page_width - doc.styles.margin_right;
        for pair in runs.chunks_exact(2) {
            assert_eq!((pair[0].2, pair[1].2), ("Degree", "May 2027"));
            assert_eq!(pair[0].0, doc.styles.margin_left);
            assert_eq!(pair[0].1, pair[1].1);
            assert!((pair[1].0 + 40.0 - right).abs() < 1e-6);
        }
    }

    #[test]
    fn fractions_take_priority_over_justification_and_reset_on_wrap() {
        let mut doc = tdoc(vec![Block::Paragraph {
            content: vec![
                text("a b"),
                Inline::Fraction(1.0),
                text("x ccc"),
                Inline::Fraction(3.0),
                text("d"),
            ],
            align: HAlign::Left,
        }]);
        doc.styles.justify = true;
        doc.styles.page_width = doc.styles.margin_left + 26.0 + doc.styles.margin_right;
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        // 4pt slack on each line. The space inside "a b" stays natural.
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].2, "a b");
        assert!((items[1].0 - items[0].0 - 20.5).abs() < 1e-6);
        assert!((items[3].0 - items[2].0 - 20.5).abs() < 1e-6);
        assert!(items[2].1 > items[1].1);
    }

    #[test]
    fn frame_insets_spacing_and_out_of_flow_placements() {
        let doc = tdoc(vec![
            para(1),
            Block::Frame {
                inset: Box::new([3.0, 20.0, 5.0, 10.0].map(Rel::Pt)),
                auto_width: false,
                above: Some(9.0),
                below: Some(2.0),
                body: vec![
                    Block::Place {
                        align: HAlign::Left,
                        vertical: None,
                        dx: -10.0,
                        dy: 0.0,
                        body: vec![Block::Paragraph {
                            content: cell("•"),
                            align: HAlign::Left,
                        }],
                    },
                    Block::Place {
                        align: HAlign::Right,
                        vertical: None,
                        dx: -4.0,
                        dy: 1.0,
                        body: vec![para(1)],
                    },
                    para(1),
                    Block::Frame {
                        inset: Box::new([0.0, 2.0, 0.0, 4.0].map(Rel::Pt)),
                        auto_width: false,
                        above: None,
                        below: None,
                        body: vec![Block::Line {
                            length: ColSpec::Fr(0.5),
                            stroke: 0.4,
                            color: [0; 3],
                        }],
                    },
                ],
            },
            Block::Line {
                length: ColSpec::Auto,
                stroke: 1.0,
                color: [0; 3],
            },
        ]);
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        let rs = rules(&pages[0]);
        assert_eq!(items[1].0, items[0].0);
        assert_eq!(items[1].1, items[3].1);
        assert!((items[2].0 + 22.0 - (524.41 - 20.0 - 4.0)).abs() < 1e-6);
        assert_eq!(items[2].1, items[3].1 + 1.0);
        assert!((items[3].0 - 80.866).abs() < 1e-6);
        assert!((items[3].1 - items[0].1 - (9.0 + 3.0 + 14.39)).abs() < 1e-6);
        assert!((rs[0].0 - 84.866).abs() < 1e-6);
        assert!((rs[0].2 - (453.544 - 36.0) / 2.0).abs() < 1e-6);
        assert_eq!(rs[0].3, 0.4);
        assert!((rs[1].1 - rs[0].1 - (0.4 + 5.0 + 2.0)).abs() < 1e-6);
        assert!((rs[1].2 - 453.544).abs() < 1e-6);
    }

    #[test]
    fn placement_follows_its_anchor_across_an_automatic_break() {
        let mut doc = tdoc(vec![
            para(1),
            Block::Frame {
                inset: Box::new([2.0, 0.0, 0.0, 0.0].map(Rel::Pt)),
                auto_width: false,
                above: None,
                below: None,
                body: vec![
                    Block::Place {
                        align: HAlign::Center,
                        vertical: None,
                        dx: 2.0,
                        dy: 3.0,
                        body: vec![Block::Line {
                            length: ColSpec::Fixed(50.0),
                            stroke: 1.0,
                            color: [0; 3],
                        }],
                    },
                    Block::Line {
                        length: ColSpec::Auto,
                        stroke: 12.0,
                        color: [0; 3],
                    },
                ],
            },
        ]);
        doc.styles.page_height = doc.styles.margin_top + doc.styles.margin_bottom + 20.0;
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 2);
        assert!(rules(&pages[0]).is_empty());
        let rs = rules(&pages[1]);
        assert!((rs[0].0 - (pages[1].width / 2.0 - 25.0 + 2.0)).abs() < 1e-6);
        assert!((rs[0].1 - rs[1].1 - 3.0).abs() < 1e-6);
        assert_eq!(rs[1].1, doc.styles.margin_top + 2.0);
    }

    #[test]
    fn style_changes_only_break_pages_on_geometry_changes() {
        let spaced = Styles {
            line_height: 25.0,
            par_spacing: 2.0,
            ..Styles::default()
        };
        let narrow = Styles {
            margin_left: 90.0,
            ..spaced.clone()
        };
        let letter = Styles {
            page_width: 612.0,
            page_height: 792.0,
            margin_top: 30.0,
            ..narrow.clone()
        };
        let doc = tdoc(vec![
            para(1),
            Block::Style(Box::new(spaced)),
            para(1),
            para(1),
            Block::Style(Box::new(narrow)),
            para(1),
            Block::PageBreak {
                weak: false,
                odd: None,
            },
            Block::Style(Box::new(letter)),
            para(1),
        ]);
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 3);
        let items = texts(&pages[0]);
        assert!((items[1].1 - items[0].1 - (25.0 + 6.05)).abs() < 1e-6);
        assert!((items[2].1 - items[1].1 - 27.0).abs() < 1e-6);
        assert_eq!(pages[1].width, doc.styles.page_width);
        assert_eq!(texts(&pages[1])[0].0, 90.0);
        assert_eq!((pages[2].width, pages[2].height), (612.0, 792.0));
        assert!((texts(&pages[2])[0].1 - 37.898).abs() < 1e-6);
    }

    #[test]
    fn paint_is_part_of_a_merged_run_in_headings_and_cells() {
        let mut link = text("link");
        if let Inline::Text { style, .. } = &mut link {
            style.paint = 1;
        }
        let content = vec![text("a"), link.clone(), link, text("b")];
        let mut doc = tdoc(vec![
            Block::Heading {
                level: 1,
                em: 11.0,
                align: HAlign::Left,
                title: Some(plain_text(&content)),
                content: content.clone(),
            },
            Block::Table {
                columns: vec![ColSpec::Fr(1.0)],
                cells: vec![content],
                header: None,
                gutter: [0.0; 2],
                inset: 5.,
                stroke: None,
            },
        ]);
        doc.paints.push(Paint::default());
        let pages = layout(&doc, &Fake);
        let runs: Vec<_> = pages[0]
            .items
            .iter()
            .map(|item| match item {
                DrawItem::Text { text, paint, .. } => (text.as_str(), *paint),
                _ => panic!("unexpected rule"),
            })
            .collect();
        assert_eq!(runs, [("a", 0), ("linklink", 1), ("b", 0)].repeat(2));
    }

    #[test]
    fn block_grid_fits_dates_and_moves_wrapped_rows_with_their_bookmarks() {
        let mut doc = tdoc(vec![Block::Grid {
            columns: vec![ColSpec::Fr(1.0), ColSpec::Auto],
            gutter: [6.0, 5.0],
            align: HAlign::Left,
            stack: None,
            cells: vec![
                vec![para(1)],
                vec![Block::Paragraph {
                    content: cell("Jun 2023"),
                    align: HAlign::Left,
                }],
                vec![
                    Block::Bookmark {
                        level: 1,
                        title: Some("Skills".into()),
                    },
                    Block::List {
                        items: vec![list_item(0, "•", "aaaa bbbb")],
                        layout: ListLayout::default(),
                    },
                ],
                vec![Block::List {
                    items: vec![list_item(0, "•", "cccc")],
                    layout: ListLayout::default(),
                }],
            ],
        }]);
        let s = &mut doc.styles;
        s.page_width = s.margin_left + 100.0 + s.margin_right;
        s.page_height = s.margin_top + 30.0 + s.margin_bottom;
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 2);
        let first = texts(&pages[0]);
        assert_eq!(first.len(), 2);
        assert_eq!(first[1].2, "Jun 2023");
        assert!((first[1].0 - first[0].0 - 56.0).abs() < 1e-6);
        let second = texts(&pages[1]);
        assert_eq!(second.len(), 5);
        assert_eq!(second[2].2, "bbbb");
        assert!(second[2].1 > second[1].1);
        assert_eq!(second[3].0, first[1].0);
        assert_eq!(second[3].1, second[1].1);
        assert_eq!(second[3].1, first[1].1); // no row gutter at page top
        assert!(pages[0].bookmarks.is_empty());
        assert_eq!(pages[1].bookmarks[0].y, doc.styles.margin_top);
    }

    #[test]
    fn stack_direction_moves_cells_without_reordering_runs_or_printing_gaps() {
        let (nodes, mut diags) = crate::syntax::parse(
            r#"#stack(dir: direction.rtl, spacing: 10pt, [A], [BB], 0pt, [C])
               #stack(dir: ltr, spacing: 10pt, [A], [BB], 0pt, [C])
               #stack(dir: btt, spacing: 10pt, "A", 2pt, "BB", "C")"#,
        );
        let doc = crate::eval::eval_plain(nodes, &mut diags, std::path::Path::new("."));
        assert!(diags.is_empty(), "{diags:?}");
        let pages = layout(&doc, &Fake);
        let runs = texts(&pages[0]);
        assert_eq!(
            runs.iter().map(|r| r.2).collect::<Vec<_>>(),
            ["A", "BB", "C"].repeat(3)
        );
        for (run, x) in runs.iter().zip([26.5, 5.5, 0., 0., 15.5, 26.5, 0., 0., 0.]) {
            assert!((run.0 - doc.styles.margin_left - x).abs() < 1e-6);
        }
        let cap = 11. * Fake.cap_height(FontId::Regular) / 1000.;
        assert!((runs[6].1 - runs[7].1 - cap - 2.).abs() < 1e-6);
        assert!((runs[7].1 - runs[8].1 - cap - 10.).abs() < 1e-6);
    }

    #[test]
    fn bottom_up_stack_positions_each_page_and_its_bookmarks_separately() {
        let mut doc = tdoc(vec![Block::Grid {
            columns: vec![ColSpec::Fr(1.)],
            gutter: [0., 2.],
            align: HAlign::Left,
            stack: Some(Direction::Btt),
            cells: ["A", "B", "C"]
                .map(|title| {
                    vec![
                        Block::Bookmark {
                            level: 1,
                            title: Some(title.into()),
                        },
                        Block::Paragraph {
                            content: cell(title),
                            align: HAlign::Left,
                        },
                    ]
                })
                .into(),
        }]);
        let top = doc.styles.margin_top;
        doc.styles.page_height = top + 20. + doc.styles.margin_bottom;
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 2);
        let first = texts(&pages[0]);
        assert_eq!(
            (first[0].2, first[1].2, texts(&pages[1])[0].2),
            ("A", "B", "C")
        );
        assert!(first[0].1 > first[1].1);
        assert!((first[1].1 - texts(&pages[1])[0].1).abs() < 1e-6);
        assert!((pages[0].bookmarks[0].y - top - 9.898).abs() < 1e-6);
        assert!((pages[0].bookmarks[1].y - top).abs() < 1e-6);
        assert!((pages[1].bookmarks[0].y - top).abs() < 1e-6);
    }

    #[test]
    fn centered_stack_uses_caps_and_zero_height_colored_rules() {
        let row = |s: &str| {
            vec![Block::Paragraph {
                content: vec![Inline::Text {
                    text: s.into(),
                    style: TextStyle {
                        font: FontId::Ext(0),
                        size: 10.0,
                        paint: 0,
                    },
                }],
                align: HAlign::Left,
            }]
        };
        let doc = tdoc(vec![Block::Grid {
            columns: vec![ColSpec::Auto],
            gutter: [0.0, 2.0],
            align: HAlign::Center,
            stack: Some(Direction::Ttb),
            cells: vec![
                row(" AA BB"),
                vec![Block::Line {
                    length: ColSpec::Fixed(20.0),
                    stroke: 0.6,
                    color: [68; 3],
                }],
                row("C"),
            ],
        }]);
        let pages = layout(&doc, &Fake);
        let runs = texts(&pages[0]);
        let r = rules(&pages[0])[0];
        let center = doc.styles.page_width / 2.0;
        for (x, w) in [(runs[0].0, 25.0), (r.0, r.2), (runs[1].0, 5.0)] {
            assert!((x + w / 2.0 - center).abs() < 1e-6);
        }
        assert_eq!(r.4, [68; 3]);
        assert!((runs[0].1 - doc.styles.margin_top - 6.8).abs() < 1e-6);
        assert!((r.1 + r.3 / 2.0 - runs[0].1 - 2.0).abs() < 1e-6);
        assert!((runs[1].1 - runs[0].1 - 4.0 - 6.8).abs() < 1e-6);
    }

    #[test]
    fn grid_uses_no_table_insets() {
        let doc = tdoc(vec![Block::Table {
            columns: vec![ColSpec::Auto, ColSpec::Fr(1.0)],
            header: None,
            cells: vec![
                cell("aa"),
                vec![text("b"), Inline::Fraction(1.0), text("c")],
                cell("d"),
            ],
            gutter: [3.0, 4.0],
            inset: 0.,
            stroke: None,
        }]);
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert_eq!(items[0].0, doc.styles.margin_left);
        assert!((items[0].1 - 78.764).abs() < 1e-6);
        assert!((items[1].0 - items[0].0 - 11.0 - 3.0).abs() < 1e-6);
        assert!(
            (items[2].0 + 5.5 - (doc.styles.page_width - doc.styles.margin_right)).abs() < 1e-6
        );
        assert!((items[3].1 - items[0].1 - 7.898 - 4.0).abs() < 1e-6);
    }

    #[test]
    fn table_reserves_gutters_before_sharing_width() {
        let doc = tdoc(vec![Block::Table {
            columns: vec![ColSpec::Fr(1.0), ColSpec::Fr(2.0)],
            header: None,
            cells: vec![cell("a"), cell("b"), cell("c"), cell("d")],
            gutter: [12.0, 8.0],
            inset: 5.,
            stroke: Some((1., [0; 3])),
        }]);
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert!((items[1].0 - items[0].0 - (12.0 + (453.544 - 12.0) / 3.0)).abs() < 1e-6);
        assert!((items[2].1 - items[0].1 - (17.898 + 8.0)).abs() < 1e-6);
        assert_eq!(rules(&pages[0]).len(), 16); // Four unshared edges per cell.
    }

    // The first line occupies its cap height; only wrapped lines add leading.

    #[test]
    fn table_fixed_columns() {
        let doc = tdoc(vec![
            Block::Table {
                columns: vec![ColSpec::Fixed(100.0), ColSpec::Fixed(200.0)],
                cells: vec![cell("aaaa"), cell("bbbb"), cell("cccc"), cell("dddd")],
                header: None,
                gutter: [0.0; 2],
                inset: 5.,
                stroke: None,
            },
            para(1),
        ]);
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 1);
        let items = texts(&pages[0]);
        assert_eq!(items.len(), 5);
        assert!(rules(&pages[0]).is_empty());
        // first baseline of row 1: margin_top + inset + ascent
        assert!((items[0].1 - (70.866 + 5.0 + 7.898)).abs() < 1e-3);
        // col 0 text at margin + inset; col 1 at margin + 100 + inset
        assert!((items[0].0 - (70.866 + 5.0)).abs() < 1e-6);
        assert!((items[1].0 - (70.866 + 100.0 + 5.0)).abs() < 1e-6);
        assert_eq!(items[1].1, items[0].1); // same row, same baseline
                                            // row 2 starts one row height (lh + 2*inset) lower
        assert!((items[2].1 - items[0].1 - (7.898 + 10.0)).abs() < 1e-6);
        assert!((items[3].0 - (70.866 + 100.0 + 5.0)).abs() < 1e-6);
        // paragraph after the table: table bottom + lh + par_spacing
        let bottom = 70.866 + 2.0 * 17.898;
        assert!((items[4].1 - (bottom + 14.39 + 6.05)).abs() < 1e-3);
    }

    #[test]
    fn table_auto_and_fr_columns() {
        // The auto column fits the whole cell (11 glyphs + two insets).
        let mut doc = tdoc(vec![Block::Table {
            columns: vec![ColSpec::Auto, ColSpec::Fr(1.0)],
            cells: vec![cell("aaaa bbbbbb"), cell("cc")],
            header: None,
            gutter: [0.0; 2],
            inset: 5.,
            stroke: None,
        }]);
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].2, "aaaa bbbbbb");
        assert!((items[1].0 - items[0].0 - 70.5).abs() < 1e-6);

        // A track with room for only its widest word still wraps.
        let Block::Table { columns, .. } = &mut doc.blocks[0] else {
            panic!()
        };
        columns[0] = ColSpec::Fixed(43.);
        let pages = layout(&doc, &Fake);
        let items = texts(&pages[0]);
        assert_eq!(items.len(), 3); // cell 0 wraps to "aaaa" / "bbbbbb"
        let cc = items.iter().find(|i| i.2 == "cc").unwrap();
        assert!((cc.0 - (70.866 + 43.0 + 5.0)).abs() < 1e-3);
        let a = items.iter().find(|i| i.2 == "aaaa").unwrap();
        let b = items.iter().find(|i| i.2 == "bbbbbb").unwrap();
        assert!((a.0 - (70.866 + 5.0)).abs() < 1e-6);
        assert!((b.1 - a.1 - 14.39).abs() < 1e-6); // wrapped, same column
        assert_eq!(cc.1, a.1); // cells share the row's first baseline
    }

    #[test]
    fn table_paginates_rows() {
        // 40 single-line rows of 17.898pt; page fits 39.
        let doc = tdoc(vec![Block::Table {
            columns: vec![ColSpec::Fixed(200.0)],
            cells: (0..40).map(|_| cell("aaaa")).collect(),
            header: None,
            gutter: [0.0; 2],
            inset: 5.,
            stroke: None,
        }]);
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 2);
        assert_eq!(texts(&pages[0]).len(), 39);
        let p2 = texts(&pages[1]);
        assert_eq!(p2.len(), 1);
        // continued rows start at the top margin again
        assert!((p2[0].1 - (70.866 + 5.0 + 7.898)).abs() < 1e-3);
    }

    #[test]
    fn table_header_moves_with_first_row_and_repeats_across_pages() {
        let (nodes, mut diags) = crate::syntax::parse(
            r#"#set page(width: 170pt, height: 80pt, margin: 10pt)
               Before
               #table(columns: (auto, 1fr), row-gutter: 2pt,
                 table.header([*Item name*], [Total], [Units]),
                 [A], [1], [B], [2], [C], [3])"#,
        );
        let doc = crate::eval::eval_plain(nodes, &mut diags, std::path::Path::new("."));
        assert!(diags.is_empty(), "{diags:?}");
        let pages = layout(&doc, &Fake);
        // The first page could hold both header rows, but not a data row.
        assert_eq!(pages.len(), 4);
        assert_eq!(texts(&pages[0]).len(), 1);
        assert!(rules(&pages[0]).is_empty());
        for (page, (item, total)) in pages[1..].iter().zip([("A", "1"), ("B", "2"), ("C", "3")]) {
            let runs = texts(page);
            assert_eq!(
                runs.iter().map(|t| t.2).collect::<Vec<_>>(),
                ["Item name", "Total", "Units", item, total]
            );
            assert_eq!(runs[0].3, FontId::Bold);
            assert_eq!(runs[1].3, FontId::Regular);
            assert_eq!(runs[1].0, 15. + 9. * 5.5 + 10.);
            assert_eq!(runs[4].0, runs[1].0);
            assert!((runs[0].1 - 22.898).abs() < 1e-6);
            assert!((runs[3].1 - runs[0].1 - 2. * 19.898).abs() < 1e-6);
            assert_eq!(rules(page).len(), 15); // separate edges at both gutters
        }
    }

    #[test]
    fn table_header_must_leave_room_for_body_rows() {
        let mut doc = tdoc(vec![Block::Table {
            columns: vec![ColSpec::Auto],
            cells: vec![cell("First"), cell("Second"), cell("Body")],
            header: Some(TableHeader {
                rows: 2,
                repeat: true,
            }),
            gutter: [0.; 2],
            inset: 5.,
            stroke: None,
        }]);
        doc.styles.page_height = doc.styles.margin_top + 30. + doc.styles.margin_bottom;
        assert!(super::layout(&doc, &Fake)
            .unwrap_err()
            .contains("table.header"));
    }

    #[test]
    fn table_header_repeat_false_leaves_continuations_unheaded() {
        let (nodes, mut diags) = crate::syntax::parse(
            r#"#set page(width: 120pt, height: 60pt, margin: 10pt)
               #table(columns: 2, table.header(repeat: false)[A][B],
                 [1], [2], [3], [4], [5], [6])"#,
        );
        let doc = crate::eval::eval_plain(nodes, &mut diags, std::path::Path::new("."));
        assert!(diags.is_empty(), "{diags:?}");
        let pages = layout(&doc, &Fake);
        assert_eq!(pages.len(), 2);
        for (page, expected) in pages
            .iter()
            .zip([["A", "B", "1", "2"], ["3", "4", "5", "6"]])
        {
            let runs = texts(page);
            assert_eq!(runs.iter().map(|t| t.2).collect::<Vec<_>>(), expected);
            assert!((runs[0].1 - 22.898).abs() < 1e-6);
            assert_eq!(rules(page).len(), 9); // one shared edge between rows
        }
    }

    #[test]
    fn table_stroke_rules() {
        let doc = tdoc(vec![Block::Table {
            columns: vec![ColSpec::Fixed(100.0), ColSpec::Fixed(200.0)],
            cells: vec![cell("aaaa"), cell("bbbb"), cell("cccc"), cell("dddd")],
            header: None,
            gutter: [0.0; 2],
            inset: 5.,
            stroke: Some((1., [0; 3])),
        }]);
        let pages = layout(&doc, &Fake);
        let rs = rules(&pages[0]);
        // per row: 1 horizontal top edge + 3 column edges; +1 bottom edge.
        assert_eq!(rs.len(), 9);
        assert!(rs.iter().all(|r| r.4 == [0; 3]));
        // The 1pt stroke is centered on each boundary and joins at corners.
        assert!(rs.iter().any(|r| (r.0 - 70.366).abs() < 1e-6
            && (r.1 - 70.366).abs() < 1e-6
            && (r.2 - 301.0).abs() < 1e-6
            && (r.3 - 1.).abs() < 1e-6));
        // column boundaries at margin + 0 / 100 / 300, spanning row height
        for x in [70.866, 170.866, 370.866] {
            assert!(rs.iter().any(|r| (r.0 + 0.5 - x).abs() < 1e-6
                && (r.1 - 70.366).abs() < 1e-6
                && (r.2 - 1.).abs() < 1e-6
                && (r.3 - 18.898).abs() < 1e-3));
        }
        // shared bottom edge drawn once below the last row
        let bottom = 70.366 + 2.0 * 17.898;
        assert!(rs
            .iter()
            .any(|r| (r.1 - bottom).abs() < 1e-3 && (r.2 - 301.0).abs() < 1e-6));
    }
}
