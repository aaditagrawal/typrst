//! Native equations. The parser constructs a formula, evaluation supplies
//! the face and paint, then glyph resolution builds a baseline-relative box.
//! Position in ems so headings and text wrappers can scale the whole box.
use crate::fontdb::{math::MathFont, FaceMetrics};
use crate::ir::{Bindings, DrawItem, FontId, InlineStr, Paint, TextStyle};
use std::rc::Rc;

mod cancel;
mod matrix;
mod parse;
mod shape;
use cancel::Cancel;
pub use matrix::{from_args, MatrixStyles};
use matrix::{Matrix, MatrixKind};
pub use parse::parse;

#[derive(Debug, PartialEq)]
pub struct Formula {
    pub display: bool,
    row: Row,
    names: Vec<String>,
}

// Preserve whitespace before an atom: quoted text uses it, variables don't.
type Row = Vec<(bool, Expr)>;

#[derive(Debug, PartialEq)]
enum Expr {
    Glyph(char),
    Number(String),
    Text(String),
    Op(&'static str),
    CustomOp(String, bool),
    Differential,
    Space(f64),
    Application(Row),
    Lines(Vec<Vec<Row>>),
    Fenced(char, Row, char),
    Mid(char),
    Fraction(Row, Row),
    Binom(Row, Row),
    Scripts(Box<Self>, Option<Row>, Option<Row>),
    Limits(bool, Row),
    Styled(Variant, Row),
    Sized(Size, Row),
    Bar(bool, Row),
    Cancel(Row, Box<Cancel>),
    Accent(char, Row, bool), // combining mark, base, remove dots on i and j
    Spreader(char, Row, Option<Row>), // horizontal delimiter and optional annotation
    Root(Option<Row>, Row),
    Matrix(Rc<Matrix>),
    Named(usize),
}

impl Expr {
    fn ungroup(self) -> Row {
        match self {
            Self::Fenced('(', body, ')') => body,
            _ => vec![(false, self)],
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq)]
enum Size {
    Display,
    Text,
    Script,
    Tiny,
}

#[derive(Debug, Copy, Clone, PartialEq)]
enum Variant {
    Auto,
    Upright,
    Bold,
    Double,
    Mono,
    Fraktur,
    Sans,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Equation {
    formula: Rc<Formula>,
    pub style: TextStyle,
    pub spacing: f64,
    matrices: Option<Rc<MatrixStyles>>,
    bindings: Vec<Rc<Matrix>>,
    frame: Frame,
    color: [u8; 3],
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Frame {
    width: f64,
    asc: f64,
    desc: f64,
    italic: f64,
    accent_base: Option<AccentBase>,
    items: Vec<Piece>,
}

// Stacked accents retain the anchor and script reference edges of the base.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AccentBase {
    top: f64,
    bottom: f64,
    asc: f64,
    desc: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct Piece {
    x: f64,
    y: f64,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Glyph(char, u16, f64),
    Alternate(Rc<MathGlyph>, f64),
    Rule(f64, f64),
    Cancel(Box<cancel::Overlay>),
}

/// One Unicode character drawn with one or more explicitly selected glyphs.
/// The offsets and width are in ems at this glyph's own size.
#[derive(Debug, PartialEq)]
pub struct MathGlyph {
    pub symbol: char,
    pub font: u16,
    pub width: f64,
    pub vertical: bool, // offsets increase upwards instead of rightwards
    pub parts: Box<[(u16, f64)]>,
}

impl Equation {
    pub fn new(
        formula: Rc<Formula>,
        style: TextStyle,
        spacing: f64,
        matrices: Option<Rc<MatrixStyles>>,
        scope: &Bindings,
    ) -> Result<Self, &'static str> {
        let bindings = formula
            .names
            .iter()
            .map(|n| matrix::lookup(scope, n))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            formula,
            style,
            spacing,
            matrices,
            bindings,
            frame: Frame::default(),
            color: [0; 3],
        })
    }

    pub fn shape(
        &mut self,
        font: &MathFont,
        metrics: &[Option<FaceMetrics>],
        paints: &[Paint],
    ) -> Result<(), String> {
        self.frame =
            shape::layout(self, font, metrics).map_err(|e| format!("unsupported math: {e}"))?;
        if self.style.paint != 0 {
            let paint = &paints[self.style.paint as usize - 1];
            self.color = paint.fill;
            if paint.hidden {
                self.frame.items.clear();
            } else if (paint.link.is_some() || paint.underline || paint.decoration.is_some())
                && self
                    .frame
                    .items
                    .iter()
                    .any(|p| matches!(p.kind, Kind::Alternate(..)))
            {
                return Err("unsupported math: linked or decorated glyph alternates".into());
            }
        }
        Ok(())
    }

    pub fn width(&self, em: f64) -> f64 {
        self.frame.width * em
    }

    pub fn extents(&self, em: f64) -> (f64, f64) {
        if self.formula.display {
            (self.frame.asc * em, self.frame.desc * em)
        } else {
            // Inline math can protrude into 70% of the standard leading
            // on either side before increasing the line's height.
            let allowance = 0.7 * 0.65;
            (
                (self.frame.asc - allowance).max(0.683) * em,
                (self.frame.desc - allowance).max(0.) * em,
            )
        }
    }

    pub fn emit(&self, out: &mut Vec<DrawItem>, left: f64, baseline: f64, em: f64) {
        for p in &self.frame.items {
            let x = left + p.x * em;
            let y = baseline + p.y * em;
            let item = match p.kind {
                Kind::Cancel(ref overlay) => {
                    overlay.emit(out, x, y, em, self.color);
                    continue;
                }
                Kind::Glyph(c, id, scale) => DrawItem::Text {
                    x,
                    y,
                    font: FontId::Ext(id),
                    size: scale * em,
                    paint: self.style.paint,
                    text: InlineStr::from(&*c.encode_utf8(&mut [0; 4])),
                },
                Kind::Alternate(ref glyph, scale) => DrawItem::MathGlyph {
                    x,
                    y,
                    w: glyph.width * scale * em,
                    size: scale * em,
                    color: self.color,
                    glyph: Rc::clone(glyph),
                },
                Kind::Rule(w, h) => DrawItem::Rule {
                    x,
                    y,
                    w: w * em,
                    h: h * em,
                    color: self.color,
                },
            };
            out.push(item);
        }
    }
}

#[test]
#[ignore = "requires NewCMMath-Book.otf in TYPRST_FONT_PATHS"]
fn alignment_keeps_short_lines_and_canceled_atoms_on_the_same_axis() {
    use crate::fontdb::{load_metrics, Registry};
    use crate::ir::FaceRegistry;

    let db = std::cell::OnceCell::new();
    let mut faces = vec![];
    let font = Registry::lazy(&db, &mut faces)
        .resolve("NewCMMath-Book", false, false, false)
        .unwrap();
    let mut metrics = vec![load_metrics(&faces[0].path, faces[0].ttc_index)];
    let math = MathFont::load(font, &mut faces, &mut metrics).unwrap();
    let formula = parse(r#" x &= cancel(x, cross: #true) && "note" \ y &= x \ &= x "#).unwrap();
    let style = TextStyle {
        font,
        size: 11.,
        paint: 0,
    };
    let mut equation =
        Equation::new(formula.into(), style, 0., None, &Bindings::default()).unwrap();
    equation.shape(&math, &metrics, &[]).unwrap();
    let mut items = vec![];
    equation.emit(&mut items, 0., 0., 11.);
    let equals: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            DrawItem::Text { x, text, .. } if text.as_str() == "=" => Some(*x),
            _ => None,
        })
        .collect();
    assert_eq!(equals.len(), 3);
    assert!(equals.iter().all(|x| (x - equals[0]).abs() < 1e-9));
    assert!(
        matches!(&items[2..5], [DrawItem::Text { text, .. }, DrawItem::Path { .. }, DrawItem::Path { .. }] if text.as_str() == "𝑥")
    );
}
