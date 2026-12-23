//! Resolve fallback runs before measuring, so PDF and layout use the same face.
use crate::font::{winansi_code, DbMetrics};
use crate::fontdb::math::MathFont;
use crate::fontdb::spacing::Spacing;
use crate::fontdb::{load_metrics, FaceMetrics, FontDb};
use crate::ir::{
    Block, Document, FontId, FontUse, Inline, Length, Paint, SmallCaps, Styles, TextStyle,
};
use std::cell::OnceCell;

pub fn resolve(doc: &mut Document, db: &OnceCell<FontDb>) -> Result<DbMetrics, String> {
    let mut metrics = DbMetrics::new(&doc.fonts);
    let mut fonts = Fonts {
        db,
        metrics: &mut metrics.ext,
        used: &mut doc.fonts,
        paints: &mut doc.paints,
        features: Vec::new(),
        spacing: Vec::new(),
        math: None,
    };
    fonts.styles(&mut doc.styles)?;
    fonts.blocks(&mut doc.blocks)?;
    Ok(metrics)
}

struct Fonts<'a> {
    db: &'a OnceCell<FontDb>,
    metrics: &'a mut Vec<Option<FaceMetrics>>,
    used: &'a mut Vec<FontUse>,
    paints: &'a mut Vec<Paint>,
    features: Vec<(FontId, &'static [u8; 4], u16)>,
    spacing: Vec<(u16, Spacing)>,
    math: Option<Box<MathFont>>,
}

impl Fonts<'_> {
    fn equation(&mut self, eq: &mut crate::math::Equation) -> Result<(), String> {
        if let Some(i) = eq.style.paint.checked_sub(1) {
            let p = &self.paints[i as usize];
            if p.shift.is_some() || p.baseline.is_some() {
                return Err("text shifts on equations".into());
            }
        }
        if self.math.is_none() {
            self.math = MathFont::load(eq.style.font, self.used, self.metrics).map(Box::new);
        }
        let font = self
            .math
            .as_ref()
            .ok_or("math needs NewCMMath-Book.otf with MATH and ssty tables")?;
        eq.shape(font, self.metrics, self.paints)
    }

    fn styles(&mut self, styles: &mut Styles) -> Result<(), String> {
        // The built-in stack's line_height includes the cap height. An
        // embedded fallback run or box needs the gap alone for its advance.
        styles.leading.get_or_insert(Length::Em(0.65));
        if let Some(extras) = &mut styles.page_extras {
            let extras = std::rc::Rc::make_mut(extras);
            for branch in extras.header.iter_mut().chain(&mut extras.footer).flatten() {
                self.runs(&mut branch.content)?;
            }
        }
        Ok(())
    }

    fn blocks(&mut self, blocks: &mut [Block]) -> Result<(), String> {
        for block in blocks {
            match block {
                Block::Style(st) => self.styles(st)?,
                Block::Equation(eq) => self.equation(eq)?,
                Block::Paragraph { content, .. } | Block::Heading { content, .. } => {
                    self.runs(content)?
                }
                Block::Table { cells, .. } => {
                    for cell in cells {
                        self.runs(cell)?;
                    }
                }
                Block::Grid { cells, .. } => {
                    for cell in cells {
                        self.blocks(cell)?;
                    }
                }
                Block::List { items, .. } => {
                    for item in items {
                        if !item.marker.is_ascii() {
                            item.style.font =
                                self.select(item.style.font, item.marker.chars().next().unwrap())?;
                        }
                        self.runs(&mut item.content)?;
                    }
                }
                Block::Shape(shape) => {
                    self.blocks(shape.body.as_deref_mut().unwrap_or_default())?
                }
                Block::Place { body, .. } | Block::Frame { body, .. } => self.blocks(body)?,
                _ => (),
            }
        }
        Ok(())
    }

    fn runs(&mut self, runs: &mut Vec<Inline>) -> Result<(), String> {
        let mut i = 0;
        let mut flexible = false;
        let mut tracked = false;
        while i < runs.len() {
            if let Inline::Equation(eq) = &mut runs[i] {
                self.equation(eq)?;
            } else if let Inline::LiteralSpace { text, style } = &mut runs[i] {
                if style.paint != 0 {
                    self.styled(style, text)?;
                }
            } else if let Inline::Text { text, style } = &mut runs[i] {
                if style.paint != 0 {
                    self.styled(style, text)?;
                    tracked |= style.spacing(self.paints).is_some();
                }
                if !text.is_ascii() {
                    let mut replacement = Vec::new();
                    let mut font = style.font;
                    let mut start = 0;
                    for (j, c) in text.char_indices() {
                        let face = if c.is_ascii() {
                            style.font
                        } else {
                            self.select(style.font, c)?
                        };
                        if font != face {
                            if j > start {
                                replacement.push(Inline::Text {
                                    text: text[start..j].into(),
                                    style: crate::ir::TextStyle { font, ..*style },
                                });
                            }
                            start = j;
                            font = face;
                        }
                    }
                    if start != 0 || font != style.font {
                        replacement.push(Inline::Text {
                            text: text[start..].into(),
                            style: crate::ir::TextStyle { font, ..*style },
                        });
                        let n = replacement.len();
                        runs.splice(i..=i, replacement);
                        i += n;
                        continue;
                    }
                }
            } else if let Inline::Box(shape) = &mut runs[i] {
                flexible |= shape.fraction > 0.;
                self.blocks(shape.body.as_deref_mut().unwrap_or_default())?;
            }
            i += 1;
        }
        // Interpolations can split one shaped run into several text nodes.
        // Measure the same boundaries the exporters see after line breaking.
        if tracked {
            runs.dedup_by(|next, prev| match (prev, next) {
                (
                    Inline::Text { text, style },
                    Inline::Text {
                        text: tail,
                        style: st,
                    },
                ) if style == st && style.spacing(self.paints).is_some() => {
                    text.push_str(tail);
                    true
                }
                _ => false,
            });
        }
        if flexible {
            self.space_pairs(runs);
        }
        Ok(())
    }

    fn space_pairs(&mut self, runs: &mut Vec<Inline>) {
        let mut adjusted = Vec::with_capacity(runs.len());
        for run in runs.drain(..) {
            if let Inline::Text { text, style } = &run {
                // An inserted pair adjustment would split a tracked run and
                // lose the tracking advance on the split boundary.
                if style.spacing(self.paints).is_some() {
                    adjusted.push(run);
                    continue;
                }
                if let FontId::Ext(id) = style.font {
                    let Some(face) = &self.metrics[id as usize] else {
                        adjusted.push(run);
                        continue;
                    };
                    let i = self
                        .spacing
                        .iter()
                        .position(|(n, _)| *n == id)
                        .unwrap_or_else(|| {
                            self.spacing
                                .push((id, Spacing::load(&self.used[id as usize])));
                            self.spacing.len() - 1
                        });
                    let mut start = 0;
                    self.spacing[i].1.adjustments(face, text, |end, delta| {
                        adjusted.push(Inline::Text {
                            text: text[start..end].into(),
                            style: *style,
                        });
                        adjusted.push(Inline::HSpace(delta * style.size));
                        start = end;
                    });
                    if start != 0 {
                        adjusted.push(Inline::Text {
                            text: text[start..].into(),
                            style: *style,
                        });
                        continue;
                    }
                }
            }
            adjusted.push(run);
        }
        *runs = adjusted;
    }

    fn styled(&mut self, style: &mut TextStyle, text: &str) -> Result<(), String> {
        let paint = style.paint as usize - 1;
        let caps = self.paints[paint].smallcaps;
        if let Some(shift) = self.paints[paint].shift.as_deref().copied() {
            let up = shift.superscript;
            if shift.typographic && !matches!(style.font, FontId::Mono | FontId::MonoBold) {
                let i = self.feature_face(style.font, if up { b"sups" } else { b"subs" })?;
                let face = self.metrics[i as usize].as_ref().unwrap();
                // Use real script glyphs only if they cover the whole run.
                if text.chars().all(|c| face.substituted(c)) {
                    if caps.is_some() {
                        return Err("combined small caps and typographic scripts".into());
                    }
                    style.font = FontId::Ext(i);
                    return Ok(());
                }
            }
            let (scale, dy) = match style.font {
                FontId::Ext(i) => {
                    let face = self.metrics[i as usize]
                        .as_ref()
                        .ok_or("missing script metrics")?;
                    let [height, offset] = face.scripts[up as usize];
                    let em = f64::from(face.upm);
                    if height > 0 {
                        (f64::from(height) / em, f64::from(offset) / em)
                    } else {
                        (0.6, if up { 0.5 } else { 0.2 })
                    }
                }
                FontId::Mono | FontId::MonoBold => (0.6, if up { 0.5 } else { 0.2 }),
                // Built-in serif metrics approximate Libertinus Serif.
                _ => (0.6, if up { 0.35 } else { 0.075 }),
            };
            let em = style.size;
            let delta = shift
                .baseline
                .unwrap_or(Length::Em(if up { -dy } else { dy }));
            let mut p = self.paints[paint].clone();
            let y = p.baseline.map_or(0., |l| l.pt(em)) + delta.pt(em);
            style.size = shift.size.unwrap_or(Length::Em(scale)).pt(em);
            if !y.is_finite() || !style.size.is_finite() || style.size <= 0. {
                return Err("invalid script size or baseline".into());
            }
            p.baseline = Some(Length::Pt(y));
            p.shift = None;
            self.paints.push(p);
            style.paint = self.paints.len() as u32;
        }
        if let Some(caps) = caps {
            let tag = match caps {
                SmallCaps::Lowercase => b"smcp",
                SmallCaps::All => b"c2sc",
            };
            style.font = FontId::Ext(self.feature_face(style.font, tag)?);
        }
        Ok(())
    }

    // Separate metrics let regular and substituted runs share the same
    // Unicode source while using different glyphs, widths and PDF encodings.
    fn feature_face(&mut self, font: FontId, tag: &'static [u8; 4]) -> Result<u16, String> {
        if let Some((_, _, id)) = self
            .features
            .iter()
            .find(|(f, t, _)| *f == font && *t == tag)
        {
            return Ok(*id);
        }
        let face = match font {
            FontId::Ext(i) => self.used[i as usize].clone(),
            FontId::Mono | FontId::MonoBold => return Err("no small caps for Courier".into()),
            _ => {
                let f = self
                    .db
                    .get_or_init(FontDb::discover)
                    .find(
                        "Libertinus Serif",
                        matches!(font, FontId::Bold | FontId::BoldItalic),
                        matches!(font, FontId::Italic | FontId::BoldItalic),
                    )
                    .ok_or("default small caps and typographic scripts need Libertinus Serif")?;
                FontUse {
                    path: f.path.clone(),
                    ttc_index: f.ttc_index,
                    family: f.family.clone(),
                    postscript_name: f.postscript_name.clone(),
                }
            }
        };
        let mut metrics = match font {
            FontId::Ext(i) => self.metrics[i as usize].clone(),
            _ => load_metrics(&face.path, face.ttc_index),
        }
        .ok_or_else(|| format!("cannot load {}", face.family))?;
        metrics.apply_feature(&face.path, face.ttc_index, tag)?;
        let id = u16::try_from(self.used.len()).map_err(|_| "too many font variants")?;
        self.used.push(face);
        self.metrics.push(Some(metrics));
        self.features.push((font, tag, id));
        Ok(id)
    }

    fn select(&mut self, preferred: FontId, c: char) -> Result<FontId, String> {
        if matches!(c as u32, 0x300..=0x36f | 0x590..=0x109f | 0x200c..=0x200f | 0x202a..=0x202e | 0xfe00..=0xfe0f)
        {
            return Err(format!(
                "U+{:04X} needs text shaping or bidi layout",
                c as u32
            ));
        }
        if let FontId::Ext(i) = preferred {
            let i = i as usize;
            let m = self.metrics[i]
                .as_ref()
                .ok_or_else(|| format!("cannot load {}", self.used[i].family))?;
            if m.has_glyph(c) {
                return Ok(preferred);
            }
            if self.features.iter().any(|(_, _, id)| *id as usize == i) {
                return Err(format!(
                    "no single substituted glyph for U+{:04X}",
                    c as u32
                ));
            }
        } else if winansi_code(c).is_some() {
            return Ok(preferred);
        }
        let db = self.db.get_or_init(FontDb::discover);
        for family in [
            "Libertinus Serif",
            "DejaVu Sans",
            "Noto Sans Symbols",
            "Apple Symbols",
            "Segoe UI Symbol",
            "Arial Unicode MS",
        ] {
            let Some(f) = db.find(family, false, false) else {
                continue;
            };
            let i = self
                .used
                .iter()
                .enumerate()
                .position(|(i, u)| {
                    u.path == f.path
                        && u.ttc_index == f.ttc_index
                        && !self.features.iter().any(|(_, _, id)| *id as usize == i)
                })
                .unwrap_or(self.used.len());
            if let Some(metrics) = self.metrics.get(i) {
                if metrics.as_ref().is_some_and(|m| m.has_glyph(c)) {
                    return Ok(FontId::Ext(i as u16));
                }
                continue;
            }
            let Some(m) = load_metrics(&f.path, f.ttc_index) else {
                continue;
            };
            if !m.has_glyph(c) {
                continue;
            }
            self.used.push(FontUse {
                path: f.path.clone(),
                ttc_index: f.ttc_index,
                family: f.family.clone(),
                postscript_name: f.postscript_name.clone(),
            });
            self.metrics.push(Some(m));
            return Ok(FontId::Ext(i as u16));
        }
        Err(format!("no fallback glyph for U+{:04X} ({c})", c as u32))
    }
}
