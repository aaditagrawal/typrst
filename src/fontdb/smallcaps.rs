//! Opt-in OpenType small caps and scripts, one glyph per character. Keep the original
//! Unicode cmap intact: layout and PDF both use the resulting GID and advance.
use super::{face_file_offset, subset_face, table, u16be, u32be, FaceMetrics};
use std::fs::File;
use std::path::Path;

impl FaceMetrics {
    /// Scripts can be synthesized when a feature is absent, but not when
    /// the GSUB data is malformed or needs unsupported shaping.
    pub fn apply_feature(
        &mut self,
        path: &Path,
        ttc_index: u32,
        tag: &[u8; 4],
    ) -> Result<(), String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let data = face_file_offset(&file, ttc_index)
            .and_then(|base| subset_face(&file, base, &[b"GSUB", b"head"]))
            .ok_or_else(|| format!("cannot read {} face {ttc_index}", path.display()))?;
        let map = match table(&data, 0, b"GSUB")
            .ok_or(MISSING)
            .and_then(|gsub| substitutions(gsub, self.glyph_count(), tag))
        {
            Ok(map) => map,
            Err(MISSING) if matches!(tag, b"sups" | b"subs") => return Ok(()),
            Err(e) => {
                return Err(format!(
                    "{}: {} face {ttc_index}: {e}",
                    String::from_utf8_lossy(tag),
                    path.display()
                ))
            }
        };
        self.substitutions = Some(map);
        self.cache_ascii();
        Ok(())
    }

    pub fn substituted(&self, c: char) -> bool {
        let gid = self.glyph(c);
        gid != 0 && gid != self.cmap_glyph(c as u32)
    }
}

type Parsed<T> = Result<T, &'static str>;
const INVALID: &str = "invalid GSUB table";
const MISSING: &str = "no Latin substitutions";

fn word(data: &[u8], at: usize) -> Parsed<usize> {
    u16be(data, at).map(usize::from).ok_or(INVALID)
}

// OpenType Offset16 fields are relative to their containing table.
fn target(data: &[u8], at: usize) -> Parsed<&[u8]> {
    match word(data, at)? {
        0 => Err(INVALID),
        off => data.get(off..).ok_or(INVALID),
    }
}

pub(super) fn latin_feature<'a>(gsub: &'a [u8], tag: &[u8; 4]) -> Parsed<&'a [u8]> {
    // Other scripts and languages may have a different feature with the
    // same tag. Use latn's DefaultLangSys, or DFLT if latn is absent.
    let scripts = target(gsub, 4)?;
    let mut selected = None;
    for i in 0..word(scripts, 0)? {
        let at = 2 + 6 * i;
        match scripts.get(at..at + 4).ok_or(INVALID)? {
            b"latn" => {
                selected = Some(at + 4);
                break;
            }
            b"DFLT" => selected = Some(at + 4),
            _ => {}
        }
    }
    let script = target(scripts, selected.ok_or(MISSING)?)?;
    if word(script, 0)? == 0 {
        return Err(MISSING);
    }
    let lang = target(script, 0)?;
    let features = target(gsub, 6)?;
    let count = word(features, 0)?;
    let required = word(lang, 2)?;
    let optional = (0..word(lang, 4)?).map(|i| word(lang, 6 + 2 * i));
    let required = (required != 0xffff).then_some(Ok(required));
    for index in required.into_iter().chain(optional) {
        let index = index?;
        if index >= count {
            return Err(INVALID);
        }
        let at = 2 + 6 * index;
        if features.get(at..at + 4).ok_or(INVALID)? == tag {
            return target(features, at + 4);
        }
    }
    Err(MISSING)
}

fn substitutions(gsub: &[u8], glyphs: usize, tag: &[u8; 4]) -> Parsed<Box<[u16]>> {
    match u32be(gsub, 0) {
        Some(0x00010000) => {}
        Some(0x00010001) if u32be(gsub, 10) == Some(0) => {}
        _ => return Err("unsupported GSUB version or feature variations"),
    }
    let lookups = target(gsub, 8)?;
    let mut indices = Vec::new();
    // All-small-caps needs both capital-to-small and lowercase-to-small.
    for tag in std::iter::once(tag).chain((tag == b"c2sc").then_some(b"smcp")) {
        let feature = latin_feature(gsub, tag)?;
        for i in 0..word(feature, 2)? {
            indices.push(word(feature, 4 + 2 * i)?);
        }
    }
    // LookupList order, not the order in which the feature names lookups.
    indices.sort_unstable();
    indices.dedup();
    let mut map: Vec<u16> = (0..glyphs as u16).collect();
    let mut next = vec![0; glyphs];
    // Bound work even if a malformed font repeatedly references large ranges.
    let mut remaining = 128usize;
    for index in indices {
        if index >= word(lookups, 0)? {
            return Err(INVALID);
        }
        let lookup = target(lookups, 2 + 2 * index)?;
        let kind = word(lookup, 0)?;
        if !matches!(kind, 1 | 2 | 7) || word(lookup, 2)? != 0 {
            return Err("unsupported GSUB lookup");
        }
        let count = word(lookup, 4)?;
        if count == 0 {
            return Err(INVALID);
        }
        remaining = remaining
            .checked_sub(count)
            .ok_or("too many GSUB subtables")?;
        next.fill(0);
        for i in 0..count {
            let mut sub = target(lookup, 6 + 2 * i)?;
            let mut subtype = kind;
            if kind == 7 {
                subtype = word(sub, 2)?;
                if word(sub, 0)? != 1 || !matches!(subtype, 1 | 2) {
                    return Err("unsupported GSUB extension lookup");
                }
                let offset = u32be(sub, 4).filter(|&o| o >= 8).ok_or(INVALID)?;
                sub = sub.get(offset as usize..).ok_or(INVALID)?;
            }
            apply_subtable(sub, subtype, &mut next)?;
        }
        for gid in &mut map {
            let to = next[*gid as usize];
            match to {
                0 => (),
                u16::MAX => *gid = 0, // This character needs shaping.
                _ => *gid = to,
            }
        }
    }
    if map.iter().enumerate().all(|(i, &g)| g as usize == i) {
        return Err(MISSING);
    }
    Ok(map.into_boxed_slice())
}

fn apply_subtable(sub: &[u8], kind: usize, next: &mut [u16]) -> Parsed<()> {
    let format = word(sub, 0)?;
    let delta_or_count = word(sub, 4)?;
    let coverage = target(sub, 2)?;
    let coverage_format = word(coverage, 0)?;
    let mut previous = 0;
    let mut index = 0;
    for i in 0..word(coverage, 2)? {
        let (start, end) = match coverage_format {
            1 => {
                let gid = word(coverage, 4 + 2 * i)?;
                (gid, gid)
            }
            2 if word(coverage, 8 + 6 * i)? == index => {
                (word(coverage, 4 + 6 * i)?, word(coverage, 6 + 6 * i)?)
            }
            _ => return Err(INVALID),
        };
        if start <= previous || start > end || end >= next.len() {
            return Err(INVALID);
        }
        previous = end;
        for gid in start..=end {
            let to = match (kind, format) {
                (1, 1) => (gid + delta_or_count) & 0xffff,
                (1, 2) if index < delta_or_count => word(sub, 6 + 2 * index)?,
                // Libertinus uses MultipleSubst even for most one-to-one
                // replacements. Reject expansions only when the text uses one.
                (2, 1) if index < delta_or_count => {
                    let seq = target(sub, 6 + 2 * index)?;
                    match word(seq, 0)? {
                        0 => return Err(INVALID),
                        1 => word(seq, 2)?,
                        _ => {
                            if next[gid] == 0 {
                                next[gid] = u16::MAX;
                            }
                            index += 1;
                            continue;
                        }
                    }
                }
                _ => return Err(INVALID),
            };
            if to == 0 || to >= next.len() {
                return Err(INVALID);
            }
            // Only the first matching subtable in a lookup applies.
            if next[gid] == 0 {
                next[gid] = to as u16;
            }
            index += 1;
        }
    }
    if index == 0 || ((kind == 2 || format == 2) && index != delta_or_count) {
        return Err(INVALID);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fontdb::{load_metrics, synth_tables, synth_ttf};
    use std::{env, fs};

    // SingleSubst format 2, Coverage format 1: GID 1 -> GID 2.
    const SINGLE: &[u16] = &[1, 0, 1, 8, 2, 8, 1, 2, 1, 1, 1];

    fn gsub(lookups: &[&[u16]]) -> Vec<u8> {
        let n = lookups.len() as u16;
        let mut words = vec![1, 0, 10, 30, 42 + 2 * n]; // GSUB header
        words.extend([1, 0x6c61, 0x746e, 8, 4, 0, 0, 0xffff, 1, 0]); // latn, default language
        words.extend([1, 0x736d, 0x6370, 8, 0, n]); // smcp feature
        words.extend(0..n);
        words.push(n);
        let mut offset = 2 + 2 * n;
        for lookup in lookups {
            words.push(offset);
            offset += 2 * lookup.len() as u16;
        }
        for lookup in lookups {
            words.extend_from_slice(lookup);
        }
        words.into_iter().flat_map(u16::to_be_bytes).collect()
    }

    #[test]
    fn small_caps_update_cached_and_unicode_metrics_only_on_success() {
        let path = env::temp_dir().join(format!("typrst-smcp-{}.ttf", std::process::id()));
        let mut tables = synth_tables("Test", "Regular", "Test-Regular", 400, false, false);
        // Format 12: both 'a' and 'é' map to GID 1, 'A' to GID 2.
        tables.iter_mut().find(|t| t.0 == b"cmap").unwrap().1 = [
            0u16, 1, 3, 10, 0, 12, 12, 0, 0, 52, 0, 0, 0, 3, 0, 65, 0, 65, 0, 2, 0, 97, 0, 97, 0,
            1, 0, 233, 0, 233, 0, 1,
        ]
        .map(u16::to_be_bytes)
        .concat();
        fs::write(&path, synth_ttf(&tables)).unwrap();
        let regular = load_metrics(&path, 0).unwrap();
        let mut caps = regular.clone();
        assert!(caps.apply_feature(&path, 0, b"smcp").is_err());

        tables.push((b"GSUB", gsub(&[SINGLE, &[2, 0, 1, 8]])));
        fs::write(&path, synth_ttf(&tables)).unwrap();
        assert!(caps.apply_feature(&path, 0, b"smcp").is_err());
        assert_eq!(caps.glyph('a'), 1);
        assert_eq!(caps.char_width('é'), 600.0);

        tables.last_mut().unwrap().1 = gsub(&[SINGLE]);
        fs::write(&path, synth_ttf(&tables)).unwrap();
        assert!(caps.apply_feature(&path, 1, b"smcp").is_err());
        caps.apply_feature(&path, 0, b"sups").unwrap();
        assert!(!caps.substituted('a')); // Absent feature: synthesize the run.
        caps.apply_feature(&path, 0, b"smcp").unwrap();
        fs::remove_file(path).unwrap();
        for c in ['a', 'é'] {
            assert!(caps.has_glyph(c));
            assert!(caps.substituted(c));
            assert_eq!(caps.glyph(c), 2);
            assert_eq!(caps.char_width(c), 700.0);
            assert_eq!(regular.glyph(c), 1);
        }
        assert_eq!(caps.ascii_adv()[b'a' as usize], 700);
        assert_eq!(caps.glyph('A'), regular.glyph('A'));
        assert!(!caps.substituted('A'));
        assert!(!caps.has_glyph('b'));
        assert_eq!(caps.str_width(10.0, "Aéa"), 21.0);
    }

    #[test]
    fn multiple_substitution_keeps_single_glyphs_and_marks_expansions() {
        // GID 1 maps to 3. GID 2 maps to two glyphs and cannot be laid out.
        let multi = [2, 0, 1, 8, 1, 10, 2, 18, 22, 1, 2, 1, 2, 1, 3, 2, 3, 4];
        let data = gsub(&[&multi]);
        assert_eq!(
            &*substitutions(&data, 5, b"smcp").unwrap(),
            &[0, 3, 0, 3, 4]
        );
    }

    #[test]
    fn compose_lookups_with_extension_and_range_coverage() {
        // Extension wrapping SingleSubst format 1: IDs 2..=3 gain 2.
        let ext = [7, 0, 1, 8, 1, 1, 0, 8, 1, 6, 2, 2, 1, 2, 3, 0];
        let mut data = gsub(&[SINGLE, &ext]);
        data[12..16].copy_from_slice(b"DFLT");
        assert_eq!(
            &*substitutions(&data, 6, b"smcp").unwrap(),
            &[0, 4, 4, 5, 4, 5]
        );
        for end in 0..data.len() {
            assert!(substitutions(&data[..end], 6, b"smcp").is_err());
        }
        assert!(substitutions(&data, 5, b"smcp").is_err()); // out-of-range GID
        data[12..16].copy_from_slice(b"grek");
        assert_eq!(substitutions(&data, 6, b"smcp"), Err(MISSING));
    }
}
