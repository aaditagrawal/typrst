//! Advances on either side of a flexible box decide how many copies of a
//! leader fit. Read Latin pair positioning only for faces on those lines.
use super::{
    face_file_offset, i16be, smallcaps::latin_feature, subset_face, table, u16be, FaceMetrics,
};
use crate::ir::FontUse;
use std::fs::File;

pub(crate) struct Spacing(Vec<u8>);

impl Spacing {
    pub fn load(face: &FontUse) -> Self {
        let data = File::open(&face.path).ok().and_then(|file| {
            let base = face_file_offset(&file, face.ttc_index)?;
            subset_face(&file, base, &[b"GPOS", b"GSUB"])
        });
        Self(data.unwrap_or_default())
    }

    pub fn adjustments(&self, face: &FaceMetrics, text: &str, mut apply: impl FnMut(usize, f64)) {
        let kern = lookups(&self.0, b"GPOS", b"kern", 2);
        let liga = lookups(&self.0, b"GSUB", b"liga", 4);
        let mut prev = None;
        for (offset, c) in text.char_indices() {
            let b = face.glyph(c) as usize;
            if b == 0 || c.is_whitespace() {
                prev = None;
                continue;
            }
            if let Some(a) = prev {
                let mut delta = 0.;
                // Keep the source characters searchable, but reserve the
                // advance of the pair when the font joins them by default.
                if let Some(joined) = liga.iter().find_map(|s| ligature(s, a, b)) {
                    if let Some(&width) = face.widths.get(joined) {
                        delta = f64::from(width)
                            - f64::from(face.widths[a])
                            - f64::from(face.widths[b]);
                        prev = None;
                    }
                } else {
                    for s in &kern {
                        delta += f64::from(pair(s, a, b).unwrap_or(0));
                    }
                }
                if delta != 0. {
                    apply(offset, delta / f64::from(face.upm));
                }
                if prev.is_none() {
                    continue;
                }
            }
            prev = Some(b);
        }
    }
}

fn word(data: &[u8], at: usize) -> Option<usize> {
    u16be(data, at).map(usize::from)
}

fn sub(data: &[u8], at: usize) -> Option<&[u8]> {
    data.get(word(data, at)?..)
}

fn lookups<'a>(data: &'a [u8], tag: &[u8; 4], name: &[u8; 4], kind: usize) -> Vec<&'a [u8]> {
    let Some(t) = table(data, 0, tag) else {
        return vec![];
    };
    let (Ok(f), Some(list)) = (latin_feature(t, name), sub(t, 8)) else {
        return vec![];
    };
    (0..word(f, 2).unwrap_or(0).min(64))
        .filter_map(|i| {
            let n = word(f, 4 + 2 * i)?;
            let l = sub(list, 2 + 2 * n)?;
            // Multiple subtables are alternatives, not additive adjustments.
            if n >= word(list, 0)? || word(l, 0)? != kind || word(l, 2)? != 0 || word(l, 4)? != 1 {
                return None;
            }
            sub(l, 6)
        })
        .collect()
}

// Coverage and class definitions both use sorted, inclusive ranges in
// format 2. A coverage index increments within the range; a class does not.
fn index(t: &[u8], gid: usize, coverage: bool) -> Option<usize> {
    let n = word(t, 2)?;
    match word(t, 0)? {
        1 if !coverage => {
            let i = gid.checked_sub(n)?;
            (i < word(t, 4)?).then(|| word(t, 6 + i * 2))?
        }
        format @ (1 | 2) => {
            let stride = if format == 1 { 2 } else { 6 };
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let i = (lo + hi) / 2;
                let p = 4 + stride * i;
                let start = word(t, p)?;
                let end = if format == 1 { start } else { word(t, p + 2)? };
                if gid < start {
                    hi = i;
                } else if gid > end {
                    lo = i + 1;
                } else if format == 1 {
                    return Some(i);
                } else {
                    return Some(word(t, p + 4)? + if coverage { gid - start } else { 0 });
                }
            }
            None
        }
        _ => None,
    }
}

fn pair(s: &[u8], a: usize, b: usize) -> Option<i16> {
    if word(s, 0)? != 2 || word(s, 4)? != 4 || word(s, 6)? != 0 {
        return None;
    }
    index(sub(s, 2)?, a, true)?;
    let row = index(sub(s, 8)?, a, false).unwrap_or(0);
    let col = index(sub(s, 10)?, b, false).unwrap_or(0);
    let cols = word(s, 14)?;
    if row >= word(s, 12)? || col >= cols {
        return None;
    }
    i16be(s, 16 + 2 * (row * cols + col))
}

fn ligature(s: &[u8], a: usize, b: usize) -> Option<usize> {
    let i = index(sub(s, 2)?, a, true)?;
    if word(s, 0)? != 1 || i >= word(s, 4)? {
        return None;
    }
    let set = sub(s, 6 + 2 * i)?;
    for j in 0..word(set, 0)?.min(128) {
        let l = sub(set, 2 + 2 * j)?;
        if word(l, 2)? == 2 && word(l, 4)? == b {
            return word(l, 0);
        }
    }
    None
}
