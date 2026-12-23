//! The three array-like math elements share row metrics and delimiter sizing,
//! but have independent, scoped set rules and different default alignment.
use super::{Bindings, Expr, Formula, Rc, Row};
use crate::ir::{self, Arg, HAlign, Length, Node, Value, XAlign};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MatrixKind {
    Mat,
    Vec,
    Cases,
}

#[derive(Debug, PartialEq)]
pub(super) struct Matrix {
    pub kind: MatrixKind,
    pub cols: usize,
    pub cells: Vec<Row>,
}

impl Matrix {
    pub fn expression(
        kind: MatrixKind,
        cols: usize,
        cells: Vec<Row>,
    ) -> Result<Expr, &'static str> {
        if cols == 0 || cells.is_empty() || !cells.len().is_multiple_of(cols) {
            return Err("expected a nonempty rectangular matrix");
        }
        Ok(Expr::Matrix(Rc::new(Self { kind, cols, cells })))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Style {
    pub delim: Option<(char, char)>,
    pub align: HAlign,
    pub row_gap: Length,
    pub column_gap: Length,
    pub reverse: bool,
}

impl MatrixKind {
    pub fn style(self, styles: Option<&MatrixStyles>) -> Style {
        if let Some(styles) = styles {
            return styles.0[self as usize];
        }
        let cases = self == Self::Cases;
        Style {
            delim: Some(if cases { ('{', '}') } else { ('(', ')') }),
            align: if cases { HAlign::Left } else { HAlign::Center },
            row_gap: Length::Em(0.2),
            column_gap: Length::Em(0.5),
            reverse: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatrixStyles([Style; 3]);

impl Default for MatrixStyles {
    fn default() -> Self {
        use MatrixKind::*;
        Self([Mat, Vec, Cases].map(|kind| kind.style(None)))
    }
}

impl MatrixStyles {
    pub fn set(&mut self, name: &str, args: &[Arg]) -> Result<(), &'static str> {
        use MatrixKind::*;
        let kind = match name {
            "math.mat" => Mat,
            "math.vec" => Vec,
            "math.cases" => Cases,
            _ => return Err("unsupported math element"),
        };
        let mut style = self.0[kind as usize];
        // An explicit axis wins over the shorthand within one set rule.
        let (mut row, mut col) = (None, None);
        for arg in args {
            match (arg.name.as_deref(), &arg.value) {
                (Some("delim"), Value::None) => style.delim = None,
                (Some("delim"), Value::Str(s)) => {
                    style.delim = Some(match s.as_str() {
                        "(" | ")" => ('(', ')'),
                        "[" | "]" => ('[', ']'),
                        "{" | "}" => ('{', '}'),
                        "|" => ('|', '|'),
                        "‖" => ('‖', '‖'),
                        _ => return Err("unsupported matrix delimiter"),
                    });
                }
                (Some("align"), Value::Alignment(Some(h), None)) if kind != Cases => {
                    style.align = match h {
                        XAlign::Left | XAlign::Start => HAlign::Left,
                        XAlign::Center => HAlign::Center,
                        XAlign::Right | XAlign::End => HAlign::Right,
                    }
                }
                (Some("reverse"), Value::Bool(b)) if kind == Cases => style.reverse = *b,
                (Some(key), Value::Length(l)) if l.pt(1.).is_finite() && l.pt(1.) >= 0. => {
                    match key {
                        "gap" => {
                            style.row_gap = *l;
                            style.column_gap = *l;
                        }
                        "row-gap" if kind == Mat => row = Some(*l),
                        "column-gap" if kind == Mat => col = Some(*l),
                        _ => return Err("unsupported matrix gap"),
                    }
                }
                _ => return Err("unsupported matrix setting"),
            }
        }
        style.row_gap = row.unwrap_or(style.row_gap);
        style.column_gap = col.unwrap_or(style.column_gap);
        self.0[kind as usize] = style;
        Ok(())
    }
}

/// Code-mode math.mat(..rows). The evaluator has already evaluated and
/// expanded the arguments. Do not reparse data as math or run markup here.
pub fn from_args(args: &[Arg]) -> Result<Value, &'static str> {
    let mut cells = vec![];
    let mut cols = None;
    for arg in args {
        let (None, Value::Array(values)) = (&arg.name, &arg.value) else {
            return Err("expected an array for each matrix row");
        };
        if *cols.get_or_insert(values.len()) != values.len() {
            return Err("ragged matrix rows");
        }
        for value in values {
            let Value::Int(n) = value else {
                return Err("expected integer matrix cells");
            };
            let mut cell = vec![];
            if *n < 0 {
                cell.push((false, Expr::Glyph('−')));
            }
            cell.push((false, Expr::Number(n.unsigned_abs().to_string())));
            cells.push(cell);
        }
    }
    let matrix = Matrix::expression(MatrixKind::Mat, cols.unwrap_or(0), cells)?;
    let formula = Formula {
        display: false,
        row: vec![(false, matrix)],
        names: vec![],
    };
    Ok(Value::Content(vec![Node::Expr(ir::Expr::Equation(
        Rc::new(formula),
    ))]))
}

pub(super) fn lookup(scope: &Bindings, name: &str) -> Result<Rc<Matrix>, &'static str> {
    if let Some(Value::Content(nodes)) = scope.get(name) {
        if let [Node::Expr(ir::Expr::Equation(formula))] = nodes.as_slice() {
            if let [(_, Expr::Matrix(matrix))] = formula.row.as_slice() {
                if formula.names.is_empty() {
                    return Ok(matrix.clone());
                }
            }
        }
    }
    Err("unknown math identifier or unsupported binding")
}
