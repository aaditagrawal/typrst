use super::*;

mod accent;

type Shaped<T> = Result<T, &'static str>;

// New CM Math Book MATH constants, in em. Glyph-dependent values (advances,
// variants and italic corrections) come from the installed face.
const AXIS: f64 = 0.250;
const RULE: f64 = 0.048;

#[derive(Clone, Copy)]
struct Context<'a> {
    font: &'a MathFont,
    metrics: &'a [Option<FaceMetrics>],
    equation: &'a Equation,
    size: Size,
    variant: Variant,
    cramped: bool,
    dotless: bool,
}

pub(super) fn layout(
    equation: &Equation,
    font: &MathFont,
    metrics: &[Option<FaceMetrics>],
) -> Shaped<Frame> {
    let formula = &equation.formula;
    Context {
        font,
        metrics,
        equation,
        size: if formula.display {
            Size::Display
        } else {
            Size::Text
        },
        variant: Variant::Auto,
        cramped: false,
        dotless: false,
    }
    .row(&formula.row)
}

impl Frame {
    fn place(&mut self, mut child: Frame, x: f64, y: f64) {
        self.width = self.width.max(x + child.width);
        self.asc = self.asc.max(child.asc - y);
        self.desc = self.desc.max(child.desc + y);
        for p in &mut child.items {
            p.x += x;
            p.y += y;
        }
        self.items.append(&mut child.items);
    }

    fn center(&mut self, child: Frame, y: f64) {
        let x = (self.width - child.width) / 2.;
        self.place(child, x, y);
    }

    fn rule(&mut self, x: f64, center: f64, width: f64, thickness: f64) {
        self.items.push(Piece {
            x,
            y: center - thickness / 2.,
            kind: Kind::Rule(width, thickness),
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Ordinary,
    Relation,
    Binary,
    Unary,
    Op,
    Punct,
    Text,
    Fence,
    Space,
    Differential,
}

impl Expr {
    fn class(&self) -> Class {
        use Class::*;
        match self {
            Self::Glyph(c) if "=<>:≤≥≠≈≔≱→↠←⇝⇒↔⇔∈∉⊂⊆".contains(*c) => {
                Relation
            }
            Self::Mid(_) => Relation,
            Self::Glyph(c) if "+−∗⋅×÷±∓∪∩".contains(*c) => Binary,
            Self::Glyph('∑' | '∏' | '∫') | Self::Op(_) | Self::CustomOp(..) => Op,
            Self::Glyph(',') => Punct,
            Self::Text(_) => Text,
            Self::Differential => Differential,
            Self::Fenced(..) => Fence,
            Self::Space(_) => Space,
            Self::Scripts(base, ..) => base.class(),
            Self::Limits(_, row)
            | Self::Styled(_, row)
            | Self::Sized(_, row)
            | Self::Cancel(row, _)
            | Self::Accent(_, row, _)
            | Self::Spreader(_, row, _)
                if row.len() == 1 =>
            {
                row[0].1.class()
            }
            _ => Ordinary,
        }
    }

    fn limits(&self, display: bool) -> bool {
        match self {
            Self::Limits(yes, _) => *yes,
            Self::CustomOp(_, yes) => display && *yes,
            Self::Glyph('∑' | '∏') | Self::Op("lim" | "max" | "min" | "sup" | "inf") => display,
            _ => false,
        }
    }
}

fn gap(left: Class, right: Class, space: bool, script: bool) -> f64 {
    use Class::*;
    match (left, right) {
        (Space, _) | (_, Space | Punct) => 0.,
        (Op, Fence) => 0.,
        (Op, Ordinary) | (Ordinary, Op) => 3. / 18.,
        (Relation, _) | (_, Relation) if !script => 5. / 18.,
        (Binary, _) | (_, Binary) if !script => 4. / 18.,
        (Text, _) | (_, Text) if space => 0.332,
        _ if script => 0.,
        (Punct | Op, _) | (_, Op | Differential) => 3. / 18.,
        _ => 0.,
    }
}

impl Context<'_> {
    fn em(self) -> f64 {
        match self.size {
            Size::Display | Size::Text => 1.,
            Size::Script => 0.7,
            Size::Tiny => 0.5,
        }
    }

    fn smaller(self, fraction: bool, cramped: bool) -> Self {
        let size = match self.size {
            Size::Display if fraction => Size::Text,
            Size::Display | Size::Text => Size::Script,
            Size::Script | Size::Tiny => Size::Tiny,
        };
        Self {
            size,
            cramped: self.cramped || cramped,
            ..self
        }
    }

    fn row(self, row: &[(bool, Expr)]) -> Shaped<Frame> {
        use Class::*;
        if let [(_, atom)] = row {
            return self.atom(atom);
        }
        let mut out = Frame::default();
        let mut prev = Space;
        for (space, atom) in row {
            let mut class = atom.class();
            if class == Binary && matches!(prev, Space | Relation | Binary | Unary | Punct | Op) {
                class = Unary;
            }
            let spacing = gap(prev, class, *space, self.em() < 1.) * self.em();
            out.place(self.atom(atom)?, out.width + spacing, 0.);
            prev = class;
        }
        Ok(out)
    }

    fn atom(self, atom: &Expr) -> Shaped<Frame> {
        let em = self.em();
        let display = self.size == Size::Display;
        match atom {
            Expr::Glyph(c) => {
                if self.dotless && matches!(c, 'i' | 'j') {
                    return self.dotless(*c);
                }
                let target = if display && matches!(c, '∑' | '∏' | '∫') {
                    Some(1.3)
                } else {
                    None
                };
                self.glyph(styled(*c, self.variant)?, target, true)
            }
            Expr::Differential => self.glyph('d', None, false),
            Expr::Text(_) | Expr::CustomOp(..) | Expr::Op(_) => {
                let text = match atom {
                    Expr::Op(op) => *op,
                    Expr::Text(s) | Expr::CustomOp(s, _) => s.as_str(),
                    _ => unreachable!(),
                };
                // Quoted words scale with a script, but don't use ssty
                // substitutions or italic corrections for math variables.
                let mut out = Frame::default();
                let face = self.metrics[self.font.regular as usize].as_ref().unwrap();
                for c in text.chars() {
                    let gid = face.glyph(c);
                    if gid == 0 {
                        return Err("missing math text glyph");
                    }
                    let (asc, desc) = ink(c, Size::Text);
                    out.asc = out.asc.max(asc * em);
                    out.desc = out.desc.max(desc * em);
                    out.items.push(Piece {
                        x: out.width,
                        y: 0.,
                        kind: Kind::Glyph(c, self.font.regular, em),
                    });
                    out.width += face.glyph_width(gid as u16) * em / 1000.;
                }
                Ok(out)
            }
            Expr::Number(text) => {
                let mut out = Frame::default();
                for c in text.chars() {
                    out.place(
                        self.glyph(styled(c, self.variant)?, None, true)?,
                        out.width,
                        0.,
                    );
                }
                Ok(out)
            }
            Expr::Space(w) => Ok(Frame {
                width: w * em,
                ..Frame::default()
            }),
            Expr::Application(body) | Expr::Limits(_, body) => self.row(body),
            Expr::Styled(_, _) if self.variant != Variant::Auto => Err("nested math alphabets"),
            Expr::Styled(variant, body) => Self {
                variant: *variant,
                ..self
            }
            .row(body),
            Expr::Sized(size, body) => Self {
                size: *size,
                ..self
            }
            .row(body),
            Expr::Matrix(matrix) => self.matrix(matrix),
            Expr::Named(index) => self.matrix(&self.equation.bindings[*index]),
            Expr::Lines(lines) => {
                let frames = self.aligned(lines.iter().map(Vec::as_slice), false)?;
                let mut out = Frame {
                    width: frames.iter().map(|f| f.width).fold(0., f64::max),
                    ..Frame::default()
                };
                for (i, line) in frames.into_iter().enumerate() {
                    let y = if i == 0 {
                        0.
                    } else {
                        out.desc + 0.65 * em + line.asc
                    };
                    out.center(line, y);
                }
                Ok(out)
            }
            Expr::Mid(c) => self.delimiter(*c, 0.),
            Expr::Fenced(left, body, right) => self.fenced(*left, body, *right),
            Expr::Fraction(num, den) | Expr::Binom(num, den) => {
                let binom = matches!(atom, Expr::Binom(..));
                let num = self.smaller(true, false).row(num)?;
                let den = self.smaller(true, true).row(den)?;
                let (up, down, gap) = if display {
                    (0.677, 0.686, 0.12)
                } else if binom {
                    (0.444, 0.345, 0.048)
                } else {
                    (0.394, 0.345, 0.048)
                };
                let clear = gap + RULE / 2.;
                let up = (up * em).max((AXIS + clear) * em + num.desc);
                let down = (down * em).max((clear - AXIS) * em + den.asc);
                let width = num.width.max(den.width);
                let mut out = Frame {
                    width: width + 0.2 * em,
                    ..Frame::default()
                };
                out.center(num, -up);
                if !binom {
                    out.rule(0.1 * em, -AXIS * em, width, RULE * em);
                }
                out.center(den, down);
                if binom {
                    let height = (out.asc + out.desc) / em;
                    let mut pair = self.delimiter('(', height)?;
                    pair.place(out, pair.width, 0.);
                    pair.place(self.delimiter(')', height)?, pair.width, 0.);
                    return Ok(pair);
                }
                Ok(out)
            }
            Expr::Scripts(base, top, bottom) => {
                let above = top
                    .as_ref()
                    .map(|r| self.smaller(false, false).row(r))
                    .transpose()?;
                let below = bottom
                    .as_ref()
                    .map(|r| self.smaller(false, true).row(r))
                    .transpose()?;
                let main = self.atom(base)?;
                if base.limits(display) {
                    Ok(limits(main, above, below, em))
                } else {
                    let simple = matches!(&**base, Expr::Glyph(c) if !matches!(c, '∑' | '∏' | '∫'))
                        || matches!(
                            &**base,
                            Expr::Number(_) | Expr::Text(_) | Expr::Op(_) | Expr::CustomOp(..)
                        )
                        || matches!(&**base, Expr::Accent(_, body, _) if matches!(body.as_slice(), [(_, Expr::Glyph(_) | Expr::Number(_))]))
                        || (matches!(&**base, Expr::Fenced(..) | Expr::Application(_))
                            && main.asc <= 0.75 * em);
                    Ok(self.scripts(main, above, below, simple))
                }
            }
            Expr::Cancel(body, options) => Ok(options.apply(self.row(body)?, em)),
            Expr::Accent(mark, body, dotless) => {
                let main = Self {
                    cramped: true,
                    dotless: self.dotless || *dotless,
                    ..self
                }
                .row(body)?;
                self.accent(main, *mark, false)
            }
            Expr::Spreader(mark, body, note) => {
                let base = self.accent(self.row(body)?, *mark, true)?;
                let Some(note) = note else { return Ok(base) };
                let below = accent::below(*mark);
                let note = self.smaller(false, below).row(note)?;
                Ok(if below {
                    limits(base, None, Some(note), em)
                } else {
                    limits(base, Some(note), None, em)
                })
            }
            Expr::Bar(over, body) => {
                let mut out = Self {
                    cramped: self.cramped || *over,
                    ..self
                }
                .row(body)?;
                let side = if *over { &mut out.asc } else { &mut out.desc };
                let y = (*side + (0.120 + RULE / 2.) * em) * if *over { -1. } else { 1. };
                *side += (0.120 + 2. * RULE) * em;
                out.accent_base = None;
                out.rule(0., y, out.width, RULE * em);
                Ok(out)
            }
            Expr::Root(degree, body) => {
                let radicand = Self {
                    cramped: true,
                    ..self
                }
                .row(body)?;
                let gap = if display { 0.148 } else { 0.050 } * em;
                let target = (radicand.asc + radicand.desc + gap) / em + RULE;
                let radical = self.glyph('√', Some(target), false)?;
                let height = radical.asc + radical.desc;
                let asc = radicand.asc + gap + RULE * em + (height - target * em) / 2.;
                let mut out = Frame::default();
                let mut x = 0.;
                if let Some(row) = degree {
                    let index = Self {
                        size: Size::Tiny,
                        ..self
                    }
                    .row(row)?;
                    x = (index.width - 0.278 * em).max(0.);
                    let y = height * 0.4 - asc - index.desc;
                    let left = x + 0.556 * em - index.width;
                    out.place(index, left, y);
                }
                let start = x + radical.width;
                let y = radical.asc - asc;
                out.place(radical, x, y);
                out.rule(start, -asc + RULE * em / 2., radicand.width, RULE * em);
                out.place(radicand, start, 0.);
                out.asc = out.asc.max(asc + RULE * em);
                Ok(out)
            }
        }
    }

    fn fenced(self, left: char, row: &Row, right: char) -> Shaped<Frame> {
        // Size the middle and outer delimiters against the same content,
        // not against each other's already stretched glyphs.
        let mut parts = row.split(|(_, atom)| matches!(atom, Expr::Mid(_)));
        let first = parts.next().unwrap();
        let a = self.row(first)?;
        let em = self.em();
        let radius = |f: &Frame| (f.asc / em - AXIS).max(f.desc / em + AXIS);
        let mut target = 2. * radius(&a);
        let mut body = a;
        if let Some(second) = parts.next() {
            if parts.next().is_some() || first.is_empty() || second.is_empty() {
                return Err("expected two sides of a middle delimiter");
            }
            let Expr::Mid(c) = row[first.len()].1 else {
                unreachable!()
            };
            let b = self.row(second)?;
            target = target.max(2. * radius(&b));
            let before = gap(
                first.last().unwrap().1.class(),
                Class::Relation,
                false,
                em < 1.,
            );
            let after = gap(Class::Relation, second[0].1.class(), false, em < 1.);
            body.place(self.delimiter(c, target)?, body.width + before * em, 0.);
            body.place(b, body.width + after * em, 0.);
        }
        let mut out = self.delimiter(left, target)?;
        out.place(body, out.width, 0.);
        out.place(self.delimiter(right, target)?, out.width, 0.);
        Ok(out)
    }

    // Measure each alignment column once. Display columns alternate right
    // and left; cases start at the left and use no matrix column gap.
    fn aligned<'a>(self, rows: impl Iterator<Item = &'a [Row]>, cases: bool) -> Shaped<Vec<Frame>> {
        let mut lines = vec![];
        let mut widths = Vec::<f64>::new();
        for row in rows {
            let mut line = Vec::with_capacity(row.len());
            for (i, section) in row.iter().enumerate() {
                let mut frame = self.row(section)?;
                let next = row[i + 1..].iter().find_map(|r| r.first());
                if let (Some((_, a)), Some((space, b))) = (section.last(), next) {
                    frame.width += gap(a.class(), b.class(), *space, self.em() < 1.) * self.em();
                }
                if i == widths.len() {
                    widths.push(frame.width);
                } else {
                    widths[i] = widths[i].max(frame.width);
                }
                line.push(frame);
            }
            lines.push(line);
        }
        let total: f64 = widths.iter().sum();
        let mut frames = Vec::with_capacity(lines.len());
        for line in lines {
            let mut out = Frame::default();
            let mut x = 0.;
            for (i, cell) in line.into_iter().enumerate() {
                let right = !cases && widths.len() > 1 && i % 2 == 0;
                let dx = if right { widths[i] - cell.width } else { 0. };
                out.place(cell, x + dx, 0.);
                x += widths[i];
            }
            if widths.len() > 1 {
                // A row can end before the last alignment point.
                out.width = total;
            }
            frames.push(out);
        }
        Ok(frames)
    }

    fn matrix(self, matrix: &Matrix) -> Shaped<Frame> {
        use crate::ir::HAlign;
        let style = matrix.kind.style(self.equation.matrices.as_deref());
        let size = self.equation.style.size;
        let em = self.em();
        let row_gap = style.row_gap.pt(size * em) / size;
        let col_gap = style.column_gap.pt(size * em) / size;
        if !row_gap.is_finite() || !col_gap.is_finite() {
            return Err("invalid matrix gap");
        }
        let cell = self.smaller(true, true);
        let (cols, mut cells) = if matrix.kind == MatrixKind::Cases && matrix.cols > 1 {
            (
                1,
                cell.aligned(matrix.cells.chunks_exact(matrix.cols), true)?,
            )
        } else {
            (
                matrix.cols,
                matrix
                    .cells
                    .iter()
                    .map(|expr| cell.row(expr))
                    .collect::<Shaped<Vec<_>>>()?,
            )
        };
        let mut widths = vec![0_f64; cols];
        let mut baselines = vec![];
        let mut height = 0.;
        for row in cells.chunks_exact(cols) {
            // Every row has at least the ink box of a regular parenthesis.
            let mut asc = 0.748 * cell.em();
            let mut desc = 0.248 * cell.em();
            for (frame, width) in row.iter().zip(&mut widths) {
                *width = width.max(frame.width);
                asc = asc.max(frame.asc);
                desc = desc.max(frame.desc);
            }
            if !baselines.is_empty() {
                height += row_gap;
            }
            baselines.push(height + asc);
            height += asc + desc;
        }
        let asc = height / 2. + AXIS * em;
        let mut out = Frame {
            asc,
            desc: height - asc,
            ..Frame::default()
        };
        let target = 1.1 * height / em;
        if let Some((left, _)) = style.delim.filter(|_| !style.reverse) {
            out.place(self.delimiter(left, target)?, 0., 0.);
        }
        // Input is row-major; PDF reading order goes down each column.
        for (col, width) in widths.into_iter().enumerate() {
            let start = out.width + if col == 0 { 0. } else { col_gap };
            for (row, baseline) in baselines.iter().enumerate() {
                let frame = std::mem::take(&mut cells[row * cols + col]);
                let offset = match style.align {
                    HAlign::Left => 0.,
                    HAlign::Center => (width - frame.width) / 2.,
                    HAlign::Right => width - frame.width,
                };
                out.place(frame, start + offset, baseline - asc);
            }
        }
        if let Some((_, right)) = style
            .delim
            .filter(|_| matrix.kind != MatrixKind::Cases || style.reverse)
        {
            out.place(self.delimiter(right, target)?, out.width, 0.);
        }
        Ok(out)
    }

    fn delimiter(self, c: char, target: f64) -> Shaped<Frame> {
        let font = self.font.regular;
        let face = self.metrics[font as usize].as_ref().unwrap();
        let gid = face.glyph(c);
        if self.font.stretch(gid, target - 0.1).is_some() {
            return self.glyph(c, Some(target - 0.1), false);
        }
        if !"()[]{}|‖".contains(c) {
            return Err("unsupported delimiter assembly");
        }
        let assembly = self
            .font
            .vertical_assembly(gid, target)
            .ok_or("unsupported delimiter assembly")?;
        let width = assembly
            .parts
            .iter()
            .map(|&(gid, _)| face.glyph_width(gid) / 1000.)
            .fold(0., f64::max);
        let glyph = MathGlyph {
            symbol: c,
            font,
            width,
            vertical: true,
            parts: assembly.parts,
        };
        let em = self.em();
        let asc = (assembly.advance / 2. + AXIS) * em;
        let desc = assembly.advance * em - asc;
        Ok(Frame {
            width: width * em,
            asc,
            desc,
            items: vec![Piece {
                x: 0.,
                y: desc,
                kind: Kind::Alternate(Rc::new(glyph), em),
            }],
            ..Frame::default()
        })
    }

    fn glyph(self, c: char, target: Option<f64>, correct: bool) -> Shaped<Frame> {
        let em = self.em();
        let face = |id: u16| self.metrics[id as usize].as_ref().unwrap();
        let (id, asc, desc) = if let Some(target) = target {
            let gid = face(self.font.regular).glyph(c);
            let (id, height) = self
                .font
                .stretch(gid, target)
                .ok_or("delimiter needs a glyph assembly")?;
            let asc = if c == '√' && id == self.font.regular {
                0.040
            } else {
                height / 2. + AXIS
            };
            (id, asc, height - asc)
        } else {
            let id = match self.size {
                Size::Script => self.font.script[0],
                Size::Tiny => self.font.script[1],
                _ => self.font.regular,
            };
            let (asc, desc) = ink(c, self.size);
            (id, asc, desc)
        };
        let m = face(id);
        let gid = m.glyph(c);
        if gid == 0 {
            return Err("missing New CM Math glyph");
        }
        let italic = if correct {
            self.font.italic(gid) * em
        } else {
            0.
        };
        let advance = m.glyph_width(gid as u16) * em / 1000.;
        let width = advance + if c == '∫' { 0. } else { italic };
        Ok(Frame {
            width,
            asc: asc * em,
            desc: desc * em,
            italic,
            accent_base: target.is_none().then(|| AccentBase {
                top: self
                    .font
                    .attachment(gid)
                    .map_or((advance + italic) / 2., |a| a * em),
                bottom: (advance - italic) / 2.,
                asc: asc * em,
                desc: desc * em,
            }),
            items: vec![Piece {
                x: 0.,
                y: 0.,
                kind: Kind::Glyph(c, id, em),
            }],
        })
    }

    fn scripts(
        self,
        mut base: Frame,
        top: Option<Frame>,
        bottom: Option<Frame>,
        simple: bool,
    ) -> Frame {
        let em = self.em();
        let mut up = if self.cramped { 0.289 } else { 0.363 } * em;
        let mut down = 0.247 * em;
        let bare = base.accent_base.take();
        if !simple {
            up = up.max(bare.map_or(base.asc, |b| b.asc) - 0.250 * em);
            down = down.max(bare.map_or(base.desc, |b| b.desc) + 0.200 * em);
        }
        if let Some(t) = &top {
            up = up.max(t.desc + 0.108 * em);
        }
        if let Some(b) = &bottom {
            down = down.max(b.asc - 0.344 * em);
        }
        if let (Some(t), Some(b)) = (&top, &bottom) {
            let extra = (0.160 * em + t.desc + b.asc - up - down).max(0.);
            up += extra / 2.;
            down += extra / 2.;
        }
        let x = base.width;
        if let Some(t) = top {
            base.place(t, x, -up);
        }
        if let Some(b) = bottom {
            base.place(b, x - base.italic, down);
        }
        base.italic = 0.;
        base.width += 0.056 * em;
        base
    }
}

fn limits(base: Frame, top: Option<Frame>, bottom: Option<Frame>, em: f64) -> Frame {
    let center = base.width / 2.;
    let delta = base.italic / 2.;
    let tx = center + delta - top.as_ref().map_or(0., |f| f.width) / 2.;
    let bx = center - delta - bottom.as_ref().map_or(0., |f| f.width) / 2.;
    let left = -tx.min(bx).min(0.);
    let mut out = Frame::default();
    out.place(base, left, 0.);
    if let Some(t) = top {
        let up = out.asc + (0.200 * em + t.desc).max(0.111 * em);
        out.place(t, left + tx, -up);
    }
    if let Some(b) = bottom {
        let down = out.desc + (0.167 * em + b.asc).max(0.600 * em);
        out.place(b, left + bx, down);
    }
    out
}

fn styled(c: char, variant: Variant) -> Shaped<char> {
    use Variant::*;
    if variant == Upright {
        return Ok(c);
    }
    let cp = if c.is_ascii_alphabetic() {
        let index = if c.is_ascii_uppercase() {
            c as u32 - 65
        } else {
            c as u32 - 97 + 26
        };
        let base = match variant {
            Auto if c == 'h' => return Ok('ℎ'),
            Auto => 0x1d434,
            Bold => 0x1d468,
            Mono => 0x1d670,
            Sans => 0x1d608,
            Double => match c {
                'C' => return Ok('ℂ'),
                'H' => return Ok('ℍ'),
                'N' => return Ok('ℕ'),
                'P' => return Ok('ℙ'),
                'Q' => return Ok('ℚ'),
                'R' => return Ok('ℝ'),
                'Z' => return Ok('ℤ'),
                _ => 0x1d538,
            },
            Fraktur => match c {
                'C' => return Ok('ℭ'),
                'H' => return Ok('ℌ'),
                'I' => return Ok('ℑ'),
                'R' => return Ok('ℜ'),
                'Z' => return Ok('ℨ'),
                _ => 0x1d504,
            },
            Upright => unreachable!(),
        };
        base + index
    } else if c.is_ascii_digit() {
        let base = match variant {
            Bold => 0x1d7ce,
            Double => 0x1d7d8,
            Sans => 0x1d7e2,
            Mono => 0x1d7f6,
            _ => return Ok(c),
        };
        base + c as u32 - 48
    } else {
        let index = match c {
            'α'..='ω' => c as u32 - 'α' as u32,
            '∂' => 25,
            'ϵ' => 26,
            'ϑ' => 27,
            'ϕ' => 29,
            'ϱ' => 30,
            'ϖ' => 31,
            _ => return Ok(c),
        };
        match variant {
            Auto => 0x1d6fc + index,
            Bold => 0x1d736 + index,
            _ => return Err("Greek alphabet style"),
        }
    };
    char::from_u32(cp).ok_or("invalid math alphabet")
}

/// Approximate optical ink edges in New CM Book units. Advances must not
/// stand in for heights (in particular a lowercase x is not cap height).
fn ink(c: char, size: Size) -> (f64, f64) {
    let script = size == Size::Script;
    let (asc, desc) = match c {
        'a' | 'c' | 'e' | 'o' | 's' => (448, 11),
        'b' | 'd' => (694, 11),
        'f' => (705, 0),
        'g' => (453, 206),
        'h' | 'k' | 'l' => (694, 0),
        'i' => (657, 0),
        'j' => (657, 205),
        'm' | 'n' | 'r' => (442, 0),
        'p' | 'q' => (442, 194),
        't' => (615, 11),
        'u' => (442, 11),
        'v' | 'w' => (431, 11),
        'x' | 'z' => (431, 0),
        'y' => (431, 205),
        ' ' => (0, 0),
        '𝑎' | '𝑐' | '𝑒' | '𝑚'..='𝑜' | '𝑟' | '𝑠' | '𝑢'..='𝑥' | '𝑧' | '∞' => {
            (442, 11)
        }
        '𝑏' | '𝑑' | 'ℎ' | '𝑘' | '𝑙' | '𝜆' => (694, 11),
        '𝑓' => (705, 205),
        '𝑡' => (626, 11),
        '𝑔' | '𝑦' => (442, 205),
        '𝑝' | '𝑞' => (442, 194),
        '𝑖' => (661, 11),
        '𝑗' => (661, 205),
        '𝐴' | 'Δ' | 'Λ' | '!' => (716, 0),
        '𝐶' | '𝐺' | '𝑂' | '𝑆' | 'Θ' => (705, 22),
        '𝑄' => (705, 194),
        '𝐽' | '𝑅' | '𝑈'..='𝑊' => (683, 22),
        '𝐸' | '𝐹' | 'Γ' | 'Π' => (680, 0),
        '𝛽' => (706, 194),
        '𝛿' => (712, 11),
        '𝜀' => (453, 22),
        '𝜃' => (705, 11),
        '𝜑' => (442, 218),
        '𝜙' | '𝜓' => (694, 205),
        '𝜌' | '𝜂' | '𝛾' | '𝜇' => (442, 216),
        '𝜋' | '𝜎' | '𝜏' | '𝜖' => (431, 11),
        '𝜕' => (716, 22),
        '𝜁' | '𝜉' => (697, 205),
        '𝛼'..='𝜛' => (442, 11),
        '∇' => (683, 33),
        'ℕ' => (685, 19),
        'ℝ' => (685, 0),
        '𝕓' | '𝕕' | '𝕥' => (694, 22),
        '𝕙' | '𝕜' | '𝕝' => (694, 0),
        '𝕒'..='𝕫' => (453, 22),
        '𝔓' | '𝔜' => (692, 220),
        '𝔉' | '𝔍' => (686, 155),
        '𝔄'..='𝔜' => (692, 27),
        '𝘊' | '𝘎' => (706, 11),
        '𝘖' | '𝘚' => (716, 22),
        '𝘈'..='𝘡' => (694, 0),
        '𝑨' => (711, 0),
        '𝑪' | '𝑮' | '𝑶' | '𝑺' => (703, 17),
        '𝑨'..='𝒁' => (686, 0),
        '𝚐' | '𝚙' | '𝚚' | '𝚢' => (437, 228),
        '𝚋' | '𝚍' | '𝚏' | '𝚑' | '𝚔' | '𝚕' => (611, 6),
        '𝚊'..='𝚣' => (440, 0),
        '1' | '2' => (666, 0),
        '4' => (677, 0),
        '7' => (676, 22),
        '0'..='9' => (666, 22),
        '+' => (583, 83),
        '−' => (270, -230),
        '=' => (367, -133),
        '⋅' | '⋯' => (303, -197),
        '⋮' => (582, 82),
        '⋱' => (500, 0),
        '<' | '>' => (547, 47),
        '≤' | '≥' => (631, 119),
        '≠' | '≱' => (730, 230),
        '→' | '⇝' | '←' | '↔' => (510, 10),
        '⇒' | '⇔' => (520, 20),
        '∑' | '∏' => (750, 250),
        '∫' => (805, 306),
        '′' | '″' | '‴' | '⁗' => match size {
            Size::Script => (549, -96),
            Size::Tiny => (634, -94),
            _ => (748, -430),
        },
        ',' => (106, 193),
        '.' | '…' => (106, 0),
        _ => (683, 0),
    };
    let asc = match (script, asc) {
        (true, 666) => 664,
        (true, 661) => 663,
        (true, 442) => 441,
        _ => asc,
    };
    let desc = match (script, desc) {
        (true, 22) => 20,
        (true, 11) => 10,
        (true, 33) => 30,
        (true, 205) => 204,
        _ => desc,
    };
    (f64::from(asc) / 1000., f64::from(desc) / 1000.)
}
