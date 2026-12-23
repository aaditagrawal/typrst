//! Embed whole font programs. Assign a PDF code to each *scalar* on first
//! use, so even two characters sharing a glyph retain distinct ToUnicode
//! entries. Base-14 fonts never allocate or consult these maps.
use super::{cff, extract_ttc, push_int, push_num};
use crate::fontdb::{face_base, table, u16be, u32be, FaceMetrics};
use crate::ir::FontUse;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;

pub(super) struct Embedded<'a> {
    pub metrics: &'a FaceMetrics,
    program: Rc<Program<'a>>,
    cff: bool,
    ascii: [u16; 128],
    other: HashMap<char, u16>,
    glyphs: Vec<(char, u16)>, // code i + 1 -> (Unicode, GID); 0 reserved
}

// Regular and small-caps encodings need independent widths and Unicode maps,
// but share the same font file and PDF descriptor.
struct Program<'a> {
    font: &'a FontUse,
    data: Vec<u8>,
    cff_base: Option<usize>,
    descriptor: usize,
}

fn valid_name(name: &[u8]) -> bool {
    (1..=127).contains(&name.len())
        && name
            .iter()
            .all(|b| b.is_ascii_graphic() && !b"()<>[]{}/%#".contains(b))
}

impl<'a> Program<'a> {
    fn load(font: &'a FontUse, metrics: &FaceMetrics, descriptor: usize) -> Result<Self, String> {
        let name = &font.postscript_name;
        if !valid_name(name.as_bytes()) {
            return Err(format!("invalid PostScript font name {name:?}"));
        }
        let raw = std::fs::read(&font.path).map_err(|e| format!("cannot read font {name}: {e}"))?;
        let base = face_base(&raw, font.ttc_index).ok_or_else(|| format!("invalid face {name}"))?;
        let tab = |tag| table(&raw, base, tag);
        let rights = tab(b"OS/2")
            .and_then(|os2| u16be(os2, 8))
            .ok_or_else(|| format!("cannot check OS/2 embedding permissions for {name}"))?;
        // Restricted license or bitmap-only. No-subsetting is compatible
        // with both paths: we include all glyphs, not just the used ones.
        if rights & 0x0202 != 0 {
            return Err(format!(
                "font {name} forbids outline embedding (fsType {rights:#06x})"
            ));
        }
        if tab(b"CFF2").is_some() || tab(b"fvar").is_some() {
            return Err(format!("CFF2 or variable font {name} is unsupported"));
        }
        if [b"COLR", b"SVG ", b"CBDT", b"sbix"]
            .iter()
            .any(|tag| tab(tag).is_some())
        {
            return Err(format!("color font {name} is unsupported"));
        }
        let cff = raw.get(base..base + 4) == Some(b"OTTO");
        let data = if cff {
            raw
        } else {
            // The final `loca` entry is the end of the last glyph. Check
            // it using the same glyph count we used for layout.
            let count = metrics.glyph_count();
            let end = tab(b"loca").and_then(|loca| match u16be(tab(b"head")?, 50)? {
                0 => Some(2 * u16be(loca, 2 * count)? as usize),
                1 => Some(u32be(loca, 4 * count)? as usize),
                _ => None,
            });
            if !matches!(u32be(&raw, base), Some(0x00010000 | 0x74727565))
                || !matches!((end, tab(b"glyf")), (Some(n), Some(glyf)) if n > 0 && n <= glyf.len())
            {
                return Err(format!(
                    "missing or unsupported TrueType outlines for {name}"
                ));
            }
            if raw.starts_with(b"ttcf") {
                extract_ttc(&raw, font.ttc_index)
                    .ok_or_else(|| format!("invalid TTC face {name}"))?
            } else {
                raw
            }
        };
        Ok(Self {
            font,
            data,
            cff_base: cff.then_some(base),
            descriptor,
        })
    }

    fn bytes(&self) -> Result<&[u8], String> {
        match self.cff_base {
            Some(base) => table(&self.data, base, b"CFF ")
                .ok_or_else(|| format!("missing CFF1 data for {}", self.font.postscript_name)),
            None => Ok(&self.data),
        }
    }
}

impl<'a> Embedded<'a> {
    pub fn load(
        font: &'a FontUse,
        metrics: &'a FaceMetrics,
        previous: &[Self],
        id: usize,
    ) -> Result<Self, String> {
        let program = match previous.iter().find(|e| {
            let f = e.program.font;
            f.ttc_index == font.ttc_index && f.path == font.path
        }) {
            Some(e) => Rc::clone(&e.program),
            None => Rc::new(Program::load(font, metrics, id + 1)?),
        };
        Ok(Self {
            metrics,
            cff: program.cff_base.is_some(),
            program,
            ascii: [0; 128],
            other: HashMap::new(),
            glyphs: Vec::new(),
        })
    }

    pub fn program_size(&self, id: usize) -> usize {
        if self.program.descriptor == id + 1 {
            self.program.data.len()
        } else {
            0
        }
    }

    fn unicode_id(&self, id: usize) -> usize {
        // Only the first encoding reserves a descriptor and a font stream.
        if self.program.descriptor == id + 1 {
            id + 3
        } else {
            id + 1
        }
    }

    pub fn object_count(&self, id: usize) -> usize {
        // TrueType also needs the descendant CIDFont and its CIDToGIDMap.
        self.unicode_id(id) - id + if self.cff { 1 } else { 3 }
    }

    pub fn show(&mut self, out: &mut Vec<u8>, text: &str) -> Result<(), String> {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        out.push(b'<');
        for c in text.chars() {
            let code = if c.is_ascii() {
                &mut self.ascii[c as usize]
            } else {
                self.other.entry(c).or_default()
            };
            if *code == 0 {
                let gid = self.metrics.glyph(c);
                if gid == 0 {
                    return Err(format!(
                        "{} has no glyph for U+{:04X} ({c:?})",
                        self.program.font.postscript_name, c as u32
                    ));
                }
                let limit = if self.cff { 255 } else { 65535 };
                if self.glyphs.len() >= limit {
                    return Err(format!(
                        "{} exceeds {limit} distinct PDF characters",
                        self.program.font.postscript_name
                    ));
                }
                self.glyphs.push((c, gid as u16));
                *code = self.glyphs.len() as u16;
            }
            let n = *code as usize;
            if !self.cff {
                out.push(HEX[n >> 12]);
                out.push(HEX[(n >> 8) & 15]);
            }
            out.push(HEX[(n >> 4) & 15]);
            out.push(HEX[n & 15]);
        }
        out.push(b'>');
        Ok(())
    }

    /// CFF math alternates can share a Unicode scalar but differ by GID. Only
    /// the first part maps to the scalar; ActualText describes the whole run.
    pub fn show_math(
        &mut self,
        out: &mut Vec<u8>,
        glyph: &crate::math::MathGlyph,
        size: f64,
    ) -> Result<(), String> {
        if !self.cff {
            return Err("math alternates require New CM Math CFF".into());
        }
        let assembly = glyph.parts.len() > 1;
        if assembly {
            out.extend_from_slice(b"/Span <</ActualText <FEFF");
            for unit in glyph.symbol.encode_utf16(&mut [0; 2]) {
                write!(out, "{unit:04X}").unwrap();
            }
            out.extend_from_slice(b">>> BDC ");
        }
        let mut pen = 0.;
        for (i, &(gid, offset)) in glyph.parts.iter().enumerate() {
            // Unencoded parts need an explicit non-character mapping in a
            // named CFF font: otherwise readers infer another copy of the
            // symbol from each .ex/.md/.rt glyph name.
            let pair = (
                if i == 0 {
                    glyph.symbol
                } else {
                    char::REPLACEMENT_CHARACTER
                },
                gid,
            );
            let code = if let Some(j) = self.glyphs.iter().position(|&g| g == pair) {
                j + 1
            } else {
                if self.glyphs.len() >= 255 {
                    return Err("math face exceeds 255 distinct PDF glyphs".into());
                }
                self.glyphs.push(pair);
                self.glyphs.len()
            };
            // Td is relative to the previous origin, independent of the
            // glyph's advance. Retain precision across repeated extenders.
            if i > 0 {
                let step = (offset - pen) * size;
                if glyph.vertical {
                    write!(out, " 0 {step:.5} Td ").unwrap();
                } else {
                    write!(out, " {step:.5} 0 Td ").unwrap();
                }
            }
            write!(out, "<{code:02X}> Tj").unwrap();
            pen = offset;
        }
        if assembly {
            out.extend_from_slice(b" EMC");
        }
        Ok(())
    }

    pub fn write(
        &self,
        out: &mut Vec<u8>,
        font: usize,
        begin: &mut impl FnMut(&mut Vec<u8>, usize),
    ) -> Result<(), String> {
        let desc = self.program.descriptor;
        let file = desc + 1;
        let unicode = self.unicode_id(font);
        let name = &self.program.font.postscript_name;
        let data = self.program.bytes()?;
        let m = self.metrics;
        begin(out, font);
        if self.cff {
            let names = cff::glyph_names(data, name, m.glyph_count())
                .map_err(|e| format!("{name}: {e}"))?;
            write!(out, "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /ToUnicode {unicode} 0 R /Encoding << /Type /Encoding /Differences [1").unwrap();
            for &(_, gid) in &self.glyphs {
                let glyph = names[gid as usize];
                if !valid_name(glyph) || glyph == b".notdef" {
                    return Err(format!("{name}: invalid CFF1 glyph name for GID {gid}"));
                }
                out.extend_from_slice(b" /");
                out.extend_from_slice(glyph);
            }
            write!(
                out,
                "] >> /FirstChar 1 /LastChar {} /Widths [",
                self.glyphs.len()
            )
            .unwrap();
        } else {
            let (cid, map) = (unicode + 1, unicode + 2);
            writeln!(out, "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {unicode} 0 R >>\nendobj").unwrap();
            begin(out, map);
            let mut gids = Vec::with_capacity(2 + 2 * self.glyphs.len());
            gids.extend([0, 0]);
            for (_, gid) in &self.glyphs {
                gids.extend(gid.to_be_bytes());
            }
            stream(out, &gids);
            begin(out, cid);
            write!(out, "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /CIDToGIDMap {map} 0 R /W [1 [").unwrap();
        }
        for &(_, gid) in &self.glyphs {
            push_num(out, m.glyph_width(gid));
            out.push(b' ');
        }
        if !self.cff {
            out.push(b']');
        }
        writeln!(out, "] /FontDescriptor {desc} 0 R >>\nendobj").unwrap();

        begin(out, unicode);
        stream(out, &self.to_unicode());
        if desc != font + 1 {
            return Ok(());
        }
        begin(out, desc);
        let flags = 4 | if m.italic_angle != 0 { 64 } else { 0 };
        write!(
            out,
            "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox ["
        )
        .unwrap();
        for v in m.bbox_1000() {
            push_int(out, v);
            out.push(b' ');
        }
        out.extend_from_slice(b"] /ItalicAngle ");
        push_num(out, m.italic_angle as f64 / 65536.0);
        out.extend_from_slice(b" /Ascent ");
        push_num(out, m.ascent());
        out.extend_from_slice(b" /Descent ");
        push_num(out, -m.descent());
        out.extend_from_slice(b" /CapHeight ");
        push_num(out, m.cap_height());
        let kind = if self.cff { "FontFile3" } else { "FontFile2" };
        writeln!(out, " /StemV 80 /{kind} {file} 0 R >>\nendobj").unwrap();

        begin(out, file);
        let n = data.len();
        if self.cff {
            writeln!(out, "<< /Length {n} /Subtype /Type1C >>").unwrap();
        } else {
            writeln!(out, "<< /Length {n} /Length1 {n} >>").unwrap();
        }
        out.extend_from_slice(b"stream\n");
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        Ok(())
    }

    fn to_unicode(&self) -> Vec<u8> {
        let mut cmap = Vec::with_capacity(350 + 16 * self.glyphs.len());
        let digits = if self.cff { 2 } else { 4 };
        let range = if self.cff {
            "<00> <FF>"
        } else {
            "<0000> <FFFF>"
        };
        writeln!(
            cmap,
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
            /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
            /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
            1 begincodespacerange\n{range}\nendcodespacerange"
        )
        .unwrap();
        let mut code = 1;
        for chunk in self.glyphs.chunks(100) {
            writeln!(cmap, "{} beginbfchar", chunk.len()).unwrap();
            for &(c, _) in chunk {
                write!(cmap, "<{code:0digits$X}> <").unwrap();
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(cmap, "{unit:04X}").unwrap();
                }
                cmap.extend_from_slice(b">\n");
                code += 1;
            }
            cmap.extend_from_slice(b"endbfchar\n");
        }
        cmap.extend_from_slice(
            b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
        );
        cmap
    }
}

fn stream(out: &mut Vec<u8>, bytes: &[u8]) {
    writeln!(out, "<< /Length {} >>\nstream", bytes.len()).unwrap();
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\nendstream\nendobj\n");
}
