//! Resolve fallback runs before measuring, so PDF and layout use the same face.
use crate::font::{winansi_code, DbMetrics};
use crate::fontdb::{load_metrics, FaceMetrics, FontDb};
use crate::ir::{Block, Document, FontId, FontUse, Inline, Paint, Styles};
use std::cell::OnceCell;

pub fn resolve(doc: &mut Document, db: &OnceCell<FontDb>) -> Result<DbMetrics, String> {
    let mut metrics = DbMetrics::new(&doc.fonts);
    let mut fonts = Fonts {
        db,
        metrics: &mut metrics.ext,
        used: &mut doc.fonts,
        paints: &doc.paints,
        smallcaps: Vec::new(),
    };
    fonts.margins(&mut doc.styles)?;
    fonts.blocks(&mut doc.blocks)?;
    Ok(metrics)
}

struct Fonts<'a> {
    db: &'a OnceCell<FontDb>,
    metrics: &'a mut Vec<Option<FaceMetrics>>,
    used: &'a mut Vec<FontUse>,
    paints: &'a [Paint],
    smallcaps: Vec<(FontId, FontId)>,
}

impl Fonts<'_> {
    fn margins(&mut self, styles: &mut Styles) -> Result<(), String> {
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
                Block::Style(st) => self.margins(st)?,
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
                Block::Place { body, .. } | Block::Frame { body, .. } => self.blocks(body)?,
                _ => (),
            }
        }
        Ok(())
    }

    fn runs(&mut self, runs: &mut Vec<Inline>) -> Result<(), String> {
        let mut i = 0;
        while i < runs.len() {
            if let Inline::Text { text, style } = &mut runs[i] {
                if style.paint != 0 && self.paints[style.paint as usize - 1].smallcaps {
                    style.font = self.caps_face(style.font)?;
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
            }
            i += 1;
        }
        Ok(())
    }

    // Separate metrics let regular and small-caps runs share the same
    // Unicode source while using different glyphs, widths and PDF encodings.
    fn caps_face(&mut self, font: FontId) -> Result<FontId, String> {
        if let Some((_, id)) = self.smallcaps.iter().find(|(f, _)| *f == font) {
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
                    .ok_or("default small caps need Libertinus Serif")?;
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
        metrics.apply_small_caps(&face.path, face.ttc_index)?;
        let id = FontId::Ext(self.used.len() as u16);
        self.used.push(face);
        self.metrics.push(Some(metrics));
        self.smallcaps.push((font, id));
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
            if self.smallcaps.iter().any(|(_, id)| *id == preferred) {
                return Err(format!("no single small-caps glyph for U+{:04X}", c as u32));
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
                        && !self
                            .smallcaps
                            .iter()
                            .any(|(_, id)| *id == FontId::Ext(i as u16))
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
