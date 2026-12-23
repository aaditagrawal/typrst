//! New CM Math Book: read optical alternates, italic corrections, accent
//! anchors and glyph constructions. Preserve the source Unicode even when
//! the glyphs used for drawing are not directly encoded in the font.
use super::{
    face_file_offset, i16be, subset_face, table, u16be, FaceMetrics, File, FontId, FontUse,
};

pub(crate) struct MathFont {
    pub regular: u16,
    pub script: [u16; 2],
    italic: Vec<i16>,
    attachment: Vec<Option<i16>>,
    dotless: Vec<(u16, u16)>,
    horizontal: Vec<usize>,
    variants: Vec<u8>,
    vertical: Vec<(u16, Vec<(u16, u16)>)>,
}

pub(crate) enum Horizontal {
    Variant(u16, usize), // GID and optical size index
    Assembly(Assembly),
}

/// The same MATH recipe runs left to right or bottom to top, in ems.
pub(crate) struct Assembly {
    pub parts: Box<[(u16, f64)]>,
    pub advance: f64,
}

fn word(d: &[u8], at: usize) -> Option<usize> {
    u16be(d, at).map(usize::from)
}

fn offset(d: &[u8], at: usize) -> Option<&[u8]> {
    d.get(word(d, at).filter(|&v| v != 0)?..)
}

/// Expand a Coverage table only after checking the range order and glyph
/// count. All consumers index an array of that length with the result.
fn coverage(d: &[u8], count: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for i in 0..word(d, 2)? {
        let (start, end) = match word(d, 0)? {
            1 => (word(d, 4 + i * 2)?, word(d, 4 + i * 2)?),
            2 if word(d, 8 + i * 6)? == out.len() => (word(d, 4 + i * 6)?, word(d, 6 + i * 6)?),
            _ => return None,
        };
        if start == 0
            || start > end
            || end >= count
            || out.last().is_some_and(|&prev| prev >= start)
        {
            return None;
        }
        out.extend(start..=end);
    }
    Some(out)
}

fn lookup<'a>(gsub: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let features = offset(gsub, 6)?;
    let at = (0..word(features, 0)?)
        .map(|i| 2 + i * 6)
        .find(|&i| features.get(i..i + 4) == Some(tag))?;
    let feature = offset(features, at + 4)?;
    let lookups = offset(gsub, 8)?;
    let index = word(feature, 4)?;
    if word(feature, 2)? != 1 || index >= word(lookups, 0)? {
        return None;
    }
    offset(lookups, 2 + index * 2)
}

fn dotless(gsub: &[u8], count: usize) -> Option<Vec<(u16, u16)>> {
    let lookup = lookup(gsub, b"dtls")?;
    let sub = offset(lookup, 6)?;
    let from = coverage(offset(sub, 2)?, count)?;
    if word(lookup, 0)? != 1
        || word(lookup, 4)? != 1
        || word(sub, 0)? != 2
        || word(sub, 4)? != from.len()
    {
        return None;
    }
    from.into_iter()
        .enumerate()
        .map(|(i, gid)| {
            let alt = word(sub, 6 + i * 2)?;
            (1..count)
                .contains(&alt)
                .then_some((gid as u16, alt as u16))
        })
        .collect()
}

fn scripts(gsub: &[u8], count: usize) -> Option<[Vec<u16>; 2]> {
    let lookup = lookup(gsub, b"ssty")?;
    if word(lookup, 0)? != 3 || !(1..=16).contains(&word(lookup, 4)?) {
        return None;
    }
    let mut maps = std::array::from_fn(|_| (0..count as u16).collect::<Vec<_>>());
    for i in 0..word(lookup, 4)? {
        let sub = offset(lookup, 6 + 2 * i)?;
        let from = coverage(offset(sub, 2)?, count)?;
        if word(sub, 0)? != 1 || word(sub, 4)? != from.len() {
            return None;
        }
        for (j, gid) in from.into_iter().enumerate() {
            let set = offset(sub, 6 + 2 * j)?;
            for (k, map) in maps.iter_mut().enumerate() {
                let alt = word(set, 2 + k * 2)?;
                if word(set, 0)? <= k || alt == 0 || alt >= count {
                    return None;
                }
                map[gid] = alt as u16;
            }
        }
    }
    Some(maps)
}

impl MathFont {
    pub fn load(
        id: FontId,
        used: &mut Vec<FontUse>,
        metrics: &mut Vec<Option<FaceMetrics>>,
    ) -> Option<Self> {
        let FontId::Ext(regular) = id else {
            return None;
        };
        let face = used[regular as usize].clone();
        let base = metrics[regular as usize].as_ref()?.clone();
        if face.postscript_name != "NewCMMath-Book" || base.upm != 1000 {
            return None;
        }
        let file = File::open(&face.path).ok()?;
        let data = subset_face(
            &file,
            face_file_offset(&file, face.ttc_index)?,
            &[b"MATH", b"GSUB"],
        )?;
        let math = table(&data, 0, b"MATH")?;
        let gsub = table(&data, 0, b"GSUB")?;
        let count = base.glyph_count();
        let info = offset(offset(math, 6)?, 0)?;
        let mut italic = vec![0; count];
        for (i, gid) in coverage(offset(info, 0)?, count)?.into_iter().enumerate() {
            italic[gid] = i16be(info, 4 + i * 4)?;
        }
        let accents = offset(offset(math, 6)?, 2)?;
        let mut attachment = vec![None; count];
        let anchors = coverage(offset(accents, 0)?, count)?;
        if word(accents, 2)? != anchors.len() {
            return None;
        }
        for (i, gid) in anchors.into_iter().enumerate() {
            attachment[gid] = Some(i16be(accents, 4 + i * 4)?);
        }
        let vertical_base = used.len() + 2;
        let mut register = |map: Vec<u16>| {
            let id = u16::try_from(used.len()).ok()?;
            let mut m = base.clone();
            m.substitutions = Some(map.into_boxed_slice());
            m.cache_ascii();
            used.push(face.clone());
            metrics.push(Some(m));
            Some(id)
        };
        let [first, second] = scripts(gsub, count)?;
        let script = [register(first)?, register(second)?];
        let variants = offset(math, 8)?;
        let from = coverage(offset(variants, 2)?, count)?;
        let horizontal = coverage(offset(variants, 4)?, count)?;
        if word(variants, 6)? != from.len() || word(variants, 8)? != horizontal.len() {
            return None;
        }
        let mut vertical = Vec::new();
        let mut maps: Vec<Vec<u16>> = Vec::new();
        // Each column maps the original glyph to its nth taller form.
        for (i, gid) in from.into_iter().enumerate() {
            let construction = offset(variants, 10 + 2 * i)?;
            let mut sizes = Vec::new();
            for j in 0..word(construction, 2)? {
                let to = word(construction, 4 + 4 * j)?;
                let height = u16be(construction, 6 + 4 * j)?;
                if j > 16 || to == 0 || to >= count {
                    return None;
                }
                let idx = if to == gid {
                    regular
                } else {
                    while maps.len() <= j {
                        maps.push((0..count as u16).collect());
                    }
                    maps[j][gid] = to as u16;
                    u16::try_from(vertical_base + j).ok()?
                };
                sizes.push((height, idx));
            }
            vertical.push((gid as u16, sizes));
        }
        for map in maps {
            register(map)?;
        }
        Some(Self {
            regular,
            script,
            italic,
            attachment,
            dotless: dotless(gsub, count).unwrap_or_default(),
            horizontal,
            variants: variants.into(),
            vertical,
        })
    }

    pub fn italic(&self, gid: u32) -> f64 {
        f64::from(self.italic[gid as usize]) / 1000.
    }

    pub fn attachment(&self, gid: u32) -> Option<f64> {
        self.attachment[gid as usize].map(|a| f64::from(a) / 1000.)
    }

    pub fn dotless(&self, gid: u32) -> Option<u16> {
        self.dotless
            .iter()
            .find(|(g, _)| u32::from(*g) == gid)
            .map(|&(_, alt)| alt)
    }

    /// Prefer the first sufficient variant. Only parse the assembly when a
    /// wide base actually needs one. The shortfall affects selection, never
    /// the target width of an assembled glyph.
    pub fn horizontal(&self, gid: u16, target: f64, shortfall: f64) -> Option<Horizontal> {
        let Ok(i) = self.horizontal.binary_search(&usize::from(gid)) else {
            return Some(Horizontal::Variant(gid, 0));
        };
        let data = &self.variants;
        let construction = offset(data, 10 + 2 * (word(data, 6)? + i))?;
        let mut best = Horizontal::Variant(gid, 0);
        for j in 0..word(construction, 2)? {
            let to = u16be(construction, 4 + 4 * j)?;
            if j > 7 || to == 0 || usize::from(to) >= self.italic.len() {
                return None;
            }
            best = Horizontal::Variant(to, j);
            if f64::from(u16be(construction, 6 + 4 * j)?) >= (target - shortfall) * 1000. {
                return Some(best);
            }
        }
        if word(construction, 0)? == 0 {
            return Some(best);
        }
        self.assembly(construction, target)
            .map(Horizontal::Assembly)
    }

    pub fn stretch(&self, gid: u32, target: f64) -> Option<(u16, f64)> {
        let (_, sizes) = self.vertical.iter().find(|(g, _)| u32::from(*g) == gid)?;
        let &(height, id) = sizes
            .iter()
            .find(|(height, _)| f64::from(*height) >= target * 1000.)?;
        Some((id, (f64::from(height) - 1.) / 1000.))
    }

    pub fn vertical_assembly(&self, gid: u32, target: f64) -> Option<Assembly> {
        let i = self
            .vertical
            .iter()
            .position(|(g, _)| u32::from(*g) == gid)?;
        self.assembly(offset(&self.variants, 10 + 2 * i)?, target)
    }

    fn assembly(&self, construction: &[u8], target: f64) -> Option<Assembly> {
        assemble(
            offset(construction, 0)?,
            self.italic.len(),
            u16be(&self.variants, 0)?,
            target * 1000.,
        )
    }
}

fn assemble(data: &[u8], count: usize, overlap: u16, target: f64) -> Option<Assembly> {
    let n = word(data, 4)?;
    if !(2..=16).contains(&n) {
        return None;
    }
    // At minimum overlap each additional extender adds exactly its full
    // advance minus one joint. Compute the repeat count without trial layouts.
    let mut fixed = f64::from(overlap);
    let mut growth = 0.;
    let mut parts = Vec::with_capacity(n);
    for i in 0..n {
        let p = data.get(6 + i * 10..)?;
        let (gid, left, right, advance, flag) = (
            u16be(p, 0)?,
            u16be(p, 2)?,
            u16be(p, 4)?,
            u16be(p, 6)?,
            u16be(p, 8)?,
        );
        if gid == 0 || usize::from(gid) >= count || flag > 1 || left.max(right) > advance {
            return None;
        }
        let extent = f64::from(advance.checked_sub(overlap)?);
        if flag == 1 {
            growth += extent;
        } else {
            fixed += extent;
        }
        parts.push((gid, left, right, advance, flag == 1));
    }
    if growth <= 0. {
        return None;
    }
    let repeats = ((target - fixed) / growth).ceil().max(0.) as usize;
    if repeats > 1024 {
        return None;
    }
    let mut run = parts
        .into_iter()
        .flat_map(|p| std::iter::repeat_n(p, if p.4 { repeats } else { 1 }))
        .peekable();
    let mut glyphs = Vec::new();
    let mut slack = 0.;
    while let Some((gid, _, right, advance, _)) = run.next() {
        let available = match run.peek() {
            Some(next) => f64::from(right.min(next.1).checked_sub(overlap)?),
            None => 0.,
        };
        slack += available;
        glyphs.push((gid, f64::from(advance), available));
    }
    if glyphs.len() < 2 {
        return None;
    }
    // Distribute the excess proportionally over the joints. Unlike scaling a
    // single shape this keeps both ends, the cusp and the stroke intact.
    let excess = fixed + repeats as f64 * growth - target;
    let ratio = if slack > 0. {
        (excess / slack).clamp(0., 1.)
    } else {
        0.
    };
    let mut pen = 0.;
    let parts = glyphs
        .into_iter()
        .map(|(gid, advance, available)| {
            let part = (gid, pen / 1000.);
            pen += advance - f64::from(overlap) - ratio * available;
            part
        })
        .collect();
    Some(Assembly {
        parts,
        advance: (pen + f64::from(overlap)) / 1000.,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_assembly_repeats_and_shares_overlap() {
        // Two 200-unit ends and a 100-unit extender. A single extender
        // reaches at most 460 units. Two with 25-unit joints reach 525.
        let data: Vec<u8> = [
            0u16, 0, 3, 1, 0, 50, 200, 0, 2, 50, 50, 100, 1, 3, 50, 0, 200, 0,
        ]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
        let Assembly { parts, advance } = assemble(&data, 4, 20, 525.).unwrap();
        assert_eq!(advance, 0.525);
        assert_eq!(&*parts, &[(1, 0.), (2, 0.175), (2, 0.25), (3, 0.325)]);
        assert!(assemble(&data, 3, 20, 525.).is_none()); // out-of-range GID
        assert!(assemble(&data, 4, 60, 525.).is_none()); // joint too short
        assert!(assemble(&data, 4, 20, 1e9).is_none()); // expansion limit
        assert!(assemble(&data[..data.len() - 1], 4, 20, 525.).is_none());
    }
}
