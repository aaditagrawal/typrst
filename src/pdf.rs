//! PDF writer: WinAnsi base-14 references or searchable embedded fonts.
//! Never substitute a different glyph or font after layout.
mod cff;
mod embed;
mod outline;

use crate::font::{base14_name, winansi_code, Afm};
use crate::fontdb::{self, u16be, u32be, FaceMetrics};
use crate::ir::{DrawItem, FontId, FontMetrics, FontUse, Metadata, Page, Paint};
use embed::Embedded;
use std::io::Write;
use std::path::Path;

/// One xref row: 10-digit offset, ` 00000 n \n`. Wider than 10 digits
/// (a multi-gigabyte file) falls back to formatting.
fn push_xref_entry(out: &mut Vec<u8>, off: usize) {
    let mut buf = *b"0000000000 00000 n \n";
    let mut n = off;
    for i in (0..10).rev() {
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    if n == 0 {
        out.extend_from_slice(&buf);
    } else {
        writeln!(out, "{off:010} 00000 n ").unwrap();
    }
}

fn push_uint(out: &mut Vec<u8>, n: u64) {
    let mut buf = [0u8; 20];
    let len = write_uint(&mut buf, 0, n).unwrap();
    out.extend_from_slice(&buf[..len]);
}

fn reference(out: &mut Vec<u8>, id: usize) {
    push_uint(out, id as u64);
    out.extend_from_slice(b" 0 R");
}

fn push_int(out: &mut Vec<u8>, v: i64) {
    if v < 0 {
        out.push(b'-');
    }
    push_uint(out, v.unsigned_abs());
}

/// Format a number: <=2 decimals, no trailing zeros. Integer math only —
/// this is the hottest function in the writer.
fn push_num(out: &mut Vec<u8>, v: f64) {
    let mut buf = [0u8; 24];
    let n = write_num(&mut buf, 0, v).unwrap();
    out.extend_from_slice(&buf[..n]);
}

/// Write `v` at `i` with the same digits as [`push_num`]. `None` if it
/// does not fit.
fn write_num(buf: &mut [u8], mut i: usize, v: f64) -> Option<usize> {
    let scaled = (v * 100.0).round() as i64;
    if scaled == 0 {
        *buf.get_mut(i)? = b'0';
        return Some(i + 1);
    }
    if scaled < 0 {
        *buf.get_mut(i)? = b'-';
        i += 1;
    }
    let mag = scaled.unsigned_abs();
    let (int, frac) = (mag / 100, mag % 100);
    i = write_uint(buf, i, int)?;
    if frac != 0 {
        if i + 2 > buf.len() {
            return None;
        }
        buf[i] = b'.';
        buf[i + 1] = b'0' + (frac / 10) as u8;
        i += 2;
        if frac % 10 != 0 {
            *buf.get_mut(i)? = b'0' + (frac % 10) as u8;
            i += 1;
        }
    }
    Some(i)
}

fn write_uint(buf: &mut [u8], mut i: usize, mut n: u64) -> Option<usize> {
    // Almost every coordinate on a normal page is below 1,000 pt.
    // Emit those digits directly instead of reversing into a temporary.
    if n < 1000 {
        let n = n as u16;
        if n >= 100 {
            *buf.get_mut(i)? = b'0' + (n / 100) as u8;
            i += 1;
        }
        if n >= 10 {
            *buf.get_mut(i)? = b'0' + (n / 10 % 10) as u8;
            i += 1;
        }
        *buf.get_mut(i)? = b'0' + (n % 10) as u8;
        return Some(i + 1);
    }
    let mut tmp = [0u8; 20];
    let mut k = tmp.len();
    loop {
        k -= 1;
        tmp[k] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let digits = &tmp[k..];
    let end = i + digits.len();
    buf.get_mut(i..end)?.copy_from_slice(digits);
    Some(end)
}

fn write_slice(buf: &mut [u8], i: usize, s: &[u8]) -> Option<usize> {
    let end = i + s.len();
    buf.get_mut(i..end)?.copy_from_slice(s);
    Some(end)
}

#[inline(always)]
fn lit_plain(b: u8) -> bool {
    // One lookup per byte in the hot loop over unescaped ASCII runs.
    const PLAIN: [bool; 256] = {
        let mut table = [false; 256];
        let mut c = 0x20u8;
        while c < 0x7f {
            table[c as usize] = !matches!(c, b'(' | b')' | b'\\');
            c += 1;
        }
        table
    };
    PLAIN[b as usize]
}

fn push_escaped(out: &mut Vec<u8>, b: u8) {
    if matches!(b, b'(' | b')' | b'\\') {
        out.push(b'\\');
        out.push(b);
    } else if (0x20..=0x7e).contains(&b) {
        out.push(b);
    } else {
        // Three octal digits, matching `\{b:03o}`.
        out.push(b'\\');
        out.push(b'0' + (b >> 6));
        out.push(b'0' + ((b >> 3) & 7));
        out.push(b'0' + (b & 7));
    }
}

/// Slow path for long or unencodable base-14 strings.
fn push_lit(out: &mut Vec<u8>, s: &str) -> Result<(), String> {
    out.push(b'(');
    for c in s.chars() {
        let code = winansi_code(c)
            .ok_or_else(|| format!("base-14 WinAnsi cannot encode U+{:04X} ({c:?})", c as u32))?;
        push_escaped(out, code);
    }
    out.push(b')');
    Ok(())
}

/// One text-showing operator, written in a stack buffer so the page stream
/// grows by a single copy. Falls back to the streaming writer when the
/// literal does not fit (a long escaped string).
fn write_text_op(
    out: &mut Vec<u8>,
    font: u64,
    size: f64,
    x: f64,
    y: f64,
    text: &str,
    embedded: Option<&mut Embedded>,
) -> Result<(), String> {
    if embedded.is_none() {
        let mut buf = [0u8; 256];
        if let Some(n) = fill_text_op(&mut buf, font, size, x, y, text) {
            out.extend_from_slice(&buf[..n]);
            return Ok(());
        }
    }
    out.extend_from_slice(b"BT /F");
    push_uint(out, font);
    out.push(b' ');
    push_num(out, size);
    out.extend_from_slice(b" Tf 1 0 0 1 ");
    push_num(out, x);
    out.push(b' ');
    push_num(out, y);
    out.extend_from_slice(b" Tm ");
    if let Some(face) = embedded {
        face.show(out, text)?;
    } else {
        push_lit(out, text)?;
    }
    out.extend_from_slice(b" Tj ET\n");
    Ok(())
}

fn fill_text_op(buf: &mut [u8], font: u64, size: f64, x: f64, y: f64, text: &str) -> Option<usize> {
    let mut i = write_prefix(buf, font, size)?;
    i = write_num(buf, i, x)?;
    *buf.get_mut(i)? = b' ';
    i += 1;
    i = write_num(buf, i, y)?;
    i = write_slice(buf, i, b" Tm ")?;
    i = write_lit(buf, i, text)?;
    write_slice(buf, i, b" Tj ET\n")
}

fn write_prefix(buf: &mut [u8], font: u64, size: f64) -> Option<usize> {
    // 11pt base faces are almost every run in a body-text document.
    if (size * 100.0).round() as i64 == 1100 {
        let pref: &[u8] = match font {
            1 => b"BT /F1 11 Tf 1 0 0 1 ",
            2 => b"BT /F2 11 Tf 1 0 0 1 ",
            3 => b"BT /F3 11 Tf 1 0 0 1 ",
            4 => b"BT /F4 11 Tf 1 0 0 1 ",
            _ => return write_prefix_slow(buf, font, size),
        };
        return write_slice(buf, 0, pref);
    }
    write_prefix_slow(buf, font, size)
}

fn write_prefix_slow(buf: &mut [u8], font: u64, size: f64) -> Option<usize> {
    let mut i = write_slice(buf, 0, b"BT /F")?;
    i = write_uint(buf, i, font)?;
    *buf.get_mut(i)? = b' ';
    i += 1;
    i = write_num(buf, i, size)?;
    write_slice(buf, i, b" Tf 1 0 0 1 ")
}

fn write_lit(buf: &mut [u8], mut i: usize, s: &str) -> Option<usize> {
    *buf.get_mut(i)? = b'(';
    i += 1;
    let bytes = s.as_bytes();
    let mut j = 0;
    while j < bytes.len() {
        let b = bytes[j];
        if lit_plain(b) {
            let start = j;
            j += 1;
            while j < bytes.len() && lit_plain(bytes[j]) {
                j += 1;
            }
            i = write_slice(buf, i, &bytes[start..j])?;
        } else if b < 0x80 {
            i = write_escaped(buf, i, winansi_code(b as char)?)?;
            j += 1;
        } else {
            let c = s[j..].chars().next().unwrap();
            i = write_escaped(buf, i, winansi_code(c)?)?;
            j += c.len_utf8();
        }
    }
    *buf.get_mut(i)? = b')';
    Some(i + 1)
}

fn write_escaped(buf: &mut [u8], i: usize, b: u8) -> Option<usize> {
    if matches!(b, b'(' | b')' | b'\\') {
        if i + 2 > buf.len() {
            return None;
        }
        buf[i] = b'\\';
        buf[i + 1] = b;
        Some(i + 2)
    } else if (0x20..=0x7e).contains(&b) {
        *buf.get_mut(i)? = b;
        Some(i + 1)
    } else {
        if i + 4 > buf.len() {
            return None;
        }
        buf[i] = b'\\';
        buf[i + 1] = b'0' + (b >> 6);
        buf[i + 2] = b'0' + ((b >> 3) & 7);
        buf[i + 3] = b'0' + (b & 7);
        Some(i + 4)
    }
}

/// sfnt table checksum: big-endian u32 sum, zero-padded to a multiple of 4.
fn checksum(d: &[u8]) -> u32 {
    let mut s = 0u32;
    for c in d.chunks(4) {
        let mut b = [0u8; 4];
        b[..c.len()].copy_from_slice(c);
        s = s.wrapping_add(u32::from_be_bytes(b));
    }
    s
}

/// Repack face `idx` of a 'ttcf' collection as a standalone sfnt:
/// fresh offset table, per-table checksums, and a fixed
/// head.checkSumAdjustment so the file sums to 0xB1B0AFBA.
fn extract_ttc(d: &[u8], idx: u32) -> Option<Vec<u8>> {
    let base = fontdb::face_base(d, idx)?;
    let n = u16be(d, base + 4)? as usize;
    if n == 0 || n > 512 {
        return None;
    }
    let version = u32be(d, base)?;
    let mut tabs: Vec<([u8; 4], usize, usize)> = Vec::with_capacity(n);
    for i in 0..n {
        let r = base + 12 + 16 * i;
        let tag: [u8; 4] = d.get(r..r + 4)?.try_into().ok()?;
        let (off, len) = (u32be(d, r + 8)? as usize, u32be(d, r + 12)? as usize);
        d.get(off..off + len)?; // bounds-check the table data
        tabs.push((tag, off, len));
    }
    tabs.sort_by_key(|(t, _, _)| *t);

    let mut esel = 0u16;
    while 1usize << (esel + 1) <= n {
        esel += 1;
    }
    let search = 16u16 << esel;
    let mut out = Vec::with_capacity(12 + 16 * n + tabs.iter().map(|t| t.2 + 3).sum::<usize>());
    out.extend(version.to_be_bytes());
    out.extend((n as u16).to_be_bytes());
    out.extend(search.to_be_bytes());
    out.extend(esel.to_be_bytes());
    out.extend((16 * n as u16 - search).to_be_bytes());
    let dir = out.len();
    out.resize(dir + 16 * n, 0);

    let mut offs = Vec::with_capacity(n);
    let mut head_pos = None;
    for (tag, off, len) in &tabs {
        while out.len() % 4 != 0 {
            out.push(0);
        }
        let no = out.len();
        out.extend(&d[*off..*off + *len]);
        if *tag == *b"head" && *len >= 12 {
            out[no + 8..no + 12].fill(0); // checkSumAdjustment
            head_pos = Some(no);
        }
        offs.push(no);
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    for (i, (tag, _, len)) in tabs.iter().enumerate() {
        let chk = checksum(&out[offs[i]..offs[i] + len]);
        let r = dir + 16 * i;
        out[r..r + 4].copy_from_slice(&tag[..]);
        out[r + 4..r + 8].copy_from_slice(&chk.to_be_bytes());
        out[r + 8..r + 12].copy_from_slice(&(offs[i] as u32).to_be_bytes());
        out[r + 12..r + 16].copy_from_slice(&(*len as u32).to_be_bytes());
    }
    if let Some(hp) = head_pos {
        let adj = 0xB1B0AFBAu32.wrapping_sub(checksum(&out));
        out[hp + 8..hp + 12].copy_from_slice(&adj.to_be_bytes());
    }
    Some(out)
}

/// Extract one face of a `.ttc` as standalone sfnt bytes.
#[allow(dead_code)] // used when embedding TTC faces; exercised by tests
pub fn extract_ttc_face(path: &Path, idx: u32) -> Option<Vec<u8>> {
    extract_ttc(&std::fs::read(path).ok()?, idx)
}

/// All faces referenced by the display list: base-14 first (in
/// `FontId::ALL` order), then Ext indices ascending.
fn used_fonts(pages: &[Page]) -> Vec<FontId> {
    let mut base = [false; 6];
    let mut exts: Vec<u16> = Vec::new();
    for p in pages {
        for i in &p.items {
            if let DrawItem::Text { font, text, .. } = i {
                match font {
                    FontId::Ext(e) => {
                        if !text.is_empty() {
                            exts.push(*e);
                        }
                    }
                    f => {
                        if let Some(k) = FontId::ALL.iter().position(|x| x == f) {
                            base[k] = true;
                        }
                    }
                }
            }
        }
    }
    exts.sort_unstable();
    exts.dedup();
    FontId::ALL
        .iter()
        .zip(base)
        .filter_map(|(&f, u)| u.then_some(f))
        .chain(exts.into_iter().map(FontId::Ext))
        .collect()
}

struct FMap {
    /// PDF font numbers for the six base-14 faces, in `FontId` order.
    base: [u64; 6],
    ext: Vec<(u16, u64)>,
}

fn font_map(used: &[FontId]) -> FMap {
    let mut base = [1u64; 6];
    let mut ext = Vec::new();
    for (i, f) in used.iter().enumerate() {
        let n = i as u64 + 1;
        match *f {
            FontId::Regular => base[0] = n,
            FontId::Bold => base[1] = n,
            FontId::Italic => base[2] = n,
            FontId::BoldItalic => base[3] = n,
            FontId::Mono => base[4] = n,
            FontId::MonoBold => base[5] = n,
            FontId::Ext(e) => ext.push((e, n)),
        }
    }
    FMap { base, ext }
}

fn fnum(map: &FMap, f: FontId) -> u64 {
    match f {
        FontId::Regular => map.base[0],
        FontId::Bold => map.base[1],
        FontId::Italic => map.base[2],
        FontId::BoldItalic => map.base[3],
        FontId::Mono => map.base[4],
        FontId::MonoBold => map.base[5],
        FontId::Ext(e) => map.ext.iter().find(|p| p.0 == e).unwrap().1,
    }
}

fn write_link(out: &mut Vec<u8>, uri: &str, rect: [f64; 4]) {
    out.extend_from_slice(b"<< /Type /Annot /Subtype /Link /Border [0 0 0] /Rect [");
    for v in rect {
        push_num(out, v);
        out.push(b' ');
    }
    out.extend_from_slice(b"] /A << /S /URI /URI (");
    // Preserve spaces in formatted phone numbers, as in Typst's tel: links.
    // Escape literal parentheses and backslashes, and encode non-ASCII bytes.
    for b in uri.bytes() {
        if b.is_ascii_graphic() || (b == b' ' && uri.starts_with("tel:")) {
            push_escaped(out, b);
        } else {
            write!(out, "%{b:02X}").unwrap();
        }
    }
    out.extend_from_slice(b") >> >>\nendobj\n");
}

fn push_rgb(content: &mut Vec<u8>, rgb: [u8; 3]) {
    for channel in rgb {
        match channel {
            0 => content.extend_from_slice(b"0 "),
            255 => content.extend_from_slice(b"1 "),
            c => write!(content, "{:.5} ", c as f64 / 255.0).unwrap(),
        }
    }
    content.extend_from_slice(b"rg\n");
}

/// `faces[i]` is the metrics layout already loaded for `FontId::Ext(i)`.
pub fn write_pdf(
    pages: &[Page],
    fonts: &[FontUse],
    faces: &[Option<FaceMetrics>],
    paints: &[Paint],
    metadata: &Metadata,
) -> Result<Vec<u8>, String> {
    let used = used_fonts(pages);
    let fmap = font_map(&used);
    let mut obj = 3 + 2 * pages.len();
    let mut ids = Vec::with_capacity(used.len());
    let mut embedded = Vec::with_capacity(fmap.ext.len());
    let mut capacity = 512 + pages.iter().map(|p| p.items.len() * 96).sum::<usize>();
    for font in &used {
        ids.push(obj);
        if let FontId::Ext(i) = *font {
            let f = fonts
                .get(i as usize)
                .ok_or_else(|| format!("unknown font index {i}"))?;
            let metrics = faces
                .get(i as usize)
                .and_then(Option::as_ref)
                .ok_or_else(|| format!("missing layout metrics for font {}", f.postscript_name))?;
            let face = Embedded::load(f, metrics, &embedded, obj)?;
            capacity += face.program_size(obj) + 4096;
            obj += face.object_count(obj);
            embedded.push(face);
        } else {
            obj += 1;
        }
    }
    let first_ext = used.len() - embedded.len();
    let mut out = Vec::with_capacity(capacity);
    let fields = [
        ("Title", &metadata.title),
        ("Author", &metadata.author),
        ("Subject", &metadata.subject),
        ("Keywords", &metadata.keywords),
    ];
    let info = fields
        .iter()
        .any(|(_, value)| value.is_some())
        .then_some(obj);
    obj += usize::from(info.is_some());
    let marks = pages.iter().map(|p| p.bookmarks.len()).sum::<usize>();
    let outline = (marks > 0).then_some(obj);
    if outline.is_some() {
        obj += 1 + marks;
    }
    let mut offsets = vec![0usize; obj];
    let mut begin = |out: &mut Vec<u8>, n: usize| {
        if n == offsets.len() {
            offsets.push(out.len()); // link annotations, allocated on demand
        } else {
            offsets[n] = out.len();
        }
        push_uint(out, n as u64);
        out.extend_from_slice(b" 0 obj\n");
    };

    out.extend_from_slice(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n");

    begin(&mut out, 1);
    out.extend_from_slice(b"<< /Type /Catalog /Pages 2 0 R");
    if let Some(id) = outline {
        out.extend_from_slice(b" /Outlines ");
        reference(&mut out, id);
    }
    out.extend_from_slice(b" >>\nendobj\n");

    begin(&mut out, 2);
    out.extend_from_slice(b"<< /Type /Pages /Count ");
    push_uint(&mut out, pages.len() as u64);
    out.extend_from_slice(b" /Kids [");
    for i in 0..pages.len() {
        reference(&mut out, 3 + 2 * i);
        out.push(b' ');
    }
    out.extend_from_slice(b"] >>\nendobj\n");

    // Shared resource dict fragment.
    let mut res = Vec::with_capacity(64 + 16 * used.len());
    res.extend_from_slice(b"/Resources << ");
    if !used.is_empty() {
        res.extend_from_slice(b"/Font << ");
        for (j, fo) in ids.iter().enumerate() {
            res.extend_from_slice(b"/F");
            push_uint(&mut res, (j + 1) as u64);
            res.push(b' ');
            reference(&mut res, *fo);
            res.push(b' ');
        }
        res.extend_from_slice(b">> ");
    }
    res.extend_from_slice(b">>");

    // Keep a single stream buffer across pages. The extra space covers
    // the text matrices and avoids a reallocation on typical prose pages.
    let mut content = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        content.clear();
        content.reserve(page.items.len() * 96 + 16);
        let first_link = obj;
        let mut fill = [0; 3];
        for item in &page.items {
            match item {
                DrawItem::Text {
                    x,
                    y,
                    font,
                    size,
                    paint,
                    text,
                } => {
                    let text = text.as_str();
                    if text.is_empty() {
                        continue;
                    }
                    let y = page.height - y;
                    let num = fnum(&fmap, *font);
                    let face = if matches!(font, FontId::Ext(_)) {
                        Some(&mut embedded[num as usize - 1 - first_ext])
                    } else {
                        None
                    };
                    if *paint != 0 || fill != [0; 3] {
                        let (rgb, link, underline) = if *paint == 0 {
                            ([0; 3], None, false)
                        } else {
                            let p = paints
                                .get(*paint as usize - 1)
                                .ok_or_else(|| format!("unknown text paint {paint}"))?;
                            (p.fill, p.link.as_deref(), p.underline)
                        };
                        if fill != rgb {
                            push_rgb(&mut content, rgb);
                            fill = rgb;
                        }
                        if link.is_some() || underline {
                            let (width, asc, desc) = if let Some(e) = &face {
                                let m = e.metrics;
                                (m.str_width(*size, text), m.ascent(), m.descent())
                            } else {
                                (
                                    Afm.str_width(*font, *size, text),
                                    Afm.ascent(*font),
                                    Afm.descent(*font),
                                )
                            };
                            if underline {
                                for v in [*x, y - 0.1 * size, width, 0.04 * size] {
                                    push_num(&mut content, v);
                                    content.push(b' ');
                                }
                                content.extend_from_slice(b"re f\n");
                            }
                            if let Some(uri) = link {
                                begin(&mut out, obj);
                                let rect = [
                                    *x,
                                    y - desc * size / 1000.0,
                                    x + width,
                                    y + asc * size / 1000.0,
                                ];
                                write_link(&mut out, uri, rect);
                                obj += 1;
                            }
                        }
                    }
                    write_text_op(&mut content, num, *size, *x, y, text, face)?;
                }
                DrawItem::Rule { x, y, w, h, color } => {
                    fill = *color;
                    if fill == [0; 3] {
                        content.extend_from_slice(b"0 g ");
                    } else {
                        push_rgb(&mut content, fill);
                    }
                    push_num(&mut content, *x);
                    content.push(b' ');
                    push_num(&mut content, page.height - y - h);
                    content.push(b' ');
                    push_num(&mut content, *w);
                    content.push(b' ');
                    push_num(&mut content, *h);
                    content.extend_from_slice(b" re f\n");
                }
            }
        }
        begin(&mut out, 3 + 2 * i);
        out.extend_from_slice(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ");
        push_num(&mut out, page.width);
        out.push(b' ');
        push_num(&mut out, page.height);
        out.push(b']');
        out.extend_from_slice(&res);
        if obj != first_link {
            out.extend_from_slice(b" /Annots [");
            for link in first_link..obj {
                reference(&mut out, link);
                out.push(b' ');
            }
            out.push(b']');
        }
        out.extend_from_slice(b" /Contents ");
        reference(&mut out, 4 + 2 * i);
        out.extend_from_slice(b" >>\nendobj\n");

        begin(&mut out, 4 + 2 * i);
        out.extend_from_slice(b"<< /Length ");
        push_uint(&mut out, content.len() as u64);
        out.extend_from_slice(b" >>\nstream\n");
        out.extend_from_slice(&content);
        out.extend_from_slice(b"endstream\nendobj\n");
    }

    for (j, &id) in ids.iter().enumerate() {
        if j < first_ext {
            begin(&mut out, id);
            let name = base14_name(used[j]);
            out.extend_from_slice(b"<< /Type /Font /Subtype /Type1 /BaseFont /");
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(b" /Encoding /WinAnsiEncoding >>\nendobj\n");
        } else {
            embedded[j - first_ext].write(&mut out, id, &mut begin)?;
        }
    }

    if let Some(id) = outline {
        outline::write(pages, &mut out, id, &mut begin);
    }
    if let Some(id) = info {
        begin(&mut out, id);
        out.extend_from_slice(b"<<");
        for (key, value) in fields {
            if let Some(s) = value {
                write!(out, " /{key} ").unwrap();
                outline::text(&mut out, s);
            }
        }
        out.extend_from_slice(b" >>\nendobj\n");
    }
    let nobj = offsets.len() - 1;
    let xref_pos = out.len();
    writeln!(out, "xref\n0 {}", nobj + 1).unwrap();
    out.extend_from_slice(b"0000000000 65535 f \n");
    for n in 1..=nobj {
        push_xref_entry(&mut out, offsets[n]);
    }
    write!(out, "trailer\n<< /Size {} /Root 1 0 R", nobj + 1).unwrap();
    if let Some(id) = info {
        write!(out, " /Info {id} 0 R").unwrap();
    }
    writeln!(out, " >>\nstartxref\n{xref_pos}\n%%EOF").unwrap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fontdb::{synth_tables, synth_ttc, synth_ttf};

    fn write_pdf(
        pages: &[Page],
        fonts: &[FontUse],
        faces: &[Option<FaceMetrics>],
        paints: &[Paint],
    ) -> Result<Vec<u8>, String> {
        super::write_pdf(pages, fonts, faces, paints, &Metadata::default())
    }

    fn sample_pages() -> Vec<Page> {
        vec![Page {
            width: 595.276,
            height: 841.89,
            bookmarks: vec![],
            items: vec![
                DrawItem::Text {
                    x: 70.866,
                    y: 85.0,
                    font: FontId::Regular,
                    size: 11.0,
                    paint: 0,
                    text: "Hello, “world” — é (test) \\ done".into(),
                },
                DrawItem::Text {
                    x: 70.866,
                    y: 99.3,
                    font: FontId::Mono,
                    size: 10.0,
                    paint: 0,
                    text: "code".into(),
                },
            ],
        }]
    }

    fn has(pdf: &[u8], pat: &[u8]) -> bool {
        pdf.windows(pat.len()).any(|w| w == pat)
    }

    #[test]
    fn structure_and_winansi_encoding() {
        let pdf = write_pdf(&sample_pages(), &[], &[], &[]).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        assert!(has(&pdf, b"/Type /Catalog"));
        assert!(has(&pdf, b"/Count 1"));
        assert!(has(&pdf, b"/MediaBox [0 0 595.28 841.89]"));
        assert!(has(&pdf, b"/BaseFont /Times-Roman "));
        assert!(has(&pdf, b"/BaseFont /Courier "));
        // Unused faces get no font object.
        assert!(!has(&pdf, b"Bold"));
        assert!(!has(&pdf, b"Oblique"));
        // Text op: y flipped (841.89 - 85 = 756.89), <=2-decimal numbers.
        assert!(has(&pdf, b"BT /F1 11 Tf 1 0 0 1 70.87 756.89 Tm "));
        assert!(has(
            &pdf,
            b"BT /F2 10 Tf 1 0 0 1 70.87 742.59 Tm (code) Tj ET"
        ));
        // WinAnsi: “ ” — é as octal escapes; ( ) \ escaped.
        assert!(has(
            &pdf,
            b"(Hello, \\223world\\224 \\227 \\351 \\(test\\) \\\\ done) Tj ET"
        ));
        assert!(has(&pdf, b"/Encoding /WinAnsiEncoding"));
        assert!(!has(&pdf, b"/ID"));
    }

    #[test]
    fn xref_offsets_point_at_objects() {
        let pdf = write_pdf(&sample_pages(), &[], &[], &[]).unwrap();
        check_xref(&pdf);
    }

    fn check_xref(pdf: &[u8]) {
        let sx = pdf.windows(9).rposition(|w| w == b"startxref").unwrap();
        let tail = std::str::from_utf8(&pdf[sx + 9..]).unwrap();
        let xoff: usize = tail
            .trim()
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(&pdf[xoff..xoff + 4], b"xref");
        let xsec = std::str::from_utf8(&pdf[xoff..sx]).unwrap();
        let mut lines = xsec.lines();
        assert_eq!(lines.next().unwrap(), "xref");
        let count: usize = lines
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let mut entries: Vec<&str> = lines.by_ref().take(count).collect();
        assert_eq!(entries.len(), count);
        assert_eq!(entries.remove(0), "0000000000 65535 f ");
        for (n, line) in entries.iter().enumerate() {
            assert_eq!(line.len(), 19);
            assert!(line.ends_with(" 00000 n "));
            let off: usize = line[..10].parse().unwrap();
            let expect = format!("{} 0 obj\n", n + 1);
            assert_eq!(&pdf[off..off + expect.len()], expect.as_bytes());
        }
    }

    #[test]
    fn empty_and_multi_page() {
        let pdf = write_pdf(&[], &[], &[], &[]).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        assert!(has(&pdf, b"/Count 0 /Kids []"));

        let pages = vec![
            Page {
                width: 100.0,
                height: 200.0,
                bookmarks: vec![],
                items: vec![],
            },
            Page {
                width: 100.0,
                height: 200.0,
                bookmarks: vec![],
                items: vec![DrawItem::Text {
                    x: 10.0,
                    y: 20.0,
                    font: FontId::BoldItalic,
                    size: 12.5,
                    paint: 0,
                    text: "x".into(),
                }],
            },
        ];
        let pdf = write_pdf(&pages, &[], &[], &[]).unwrap();
        assert!(has(&pdf, b"/Count 2"));
        assert!(has(&pdf, b"/BaseFont /Times-BoldItalic "));
        assert!(has(&pdf, b"BT /F1 12.5 Tf 1 0 0 1 10 180 Tm (x) Tj ET"));
        assert!(!has(&pdf, b"/Courier"));
    }

    #[test]
    fn black_and_rgb_rules_restore_text_fill() {
        let rule = |color| DrawItem::Rule {
            x: 10.0,
            y: 20.0,
            w: 50.0,
            h: 2.5,
            color,
        };
        let mut page = run(FontId::Regular, "plain", 0);
        page.items.insert(0, rule([128, 32, 32]));
        page.items.push(rule([0; 3]));
        let pdf = write_pdf(&[page], &[], &[], &[]).unwrap();
        // y flipped: 200 - 20 - 2.5 = 177.5
        assert!(has(
            &pdf,
            b"0.50196 0.12549 0.12549 rg\n10 177.5 50 2.5 re f\n0 0 0 rg\nBT"
        ));
        assert!(has(&pdf, b"0 g 10 177.5 50 2.5 re f"));
    }

    fn run(font: FontId, text: &str, paint: u32) -> Page {
        Page {
            width: 100.0,
            height: 200.0,
            bookmarks: vec![],
            items: vec![DrawItem::Text {
                x: 10.0,
                y: 20.0,
                font,
                size: 12.0,
                paint,
                text: text.into(),
            }],
        }
    }

    #[test]
    fn link_and_rgb_are_local_to_the_run() {
        let mut page = run(FontId::Mono, "AB", 1);
        page.items.extend(run(FontId::Regular, "plain", 0).items);
        let paints = [Paint {
            fill: [0, 128, 255],
            underline: false,
            smallcaps: false,
            link: Some("https://example.org/é(a)\\b".into()),
        }];
        let pdf = write_pdf(&[page], &[], &[], &paints).unwrap();
        check_xref(&pdf);
        assert!(has(&pdf, b"/Annots [7 0 R ]"));
        assert!(has(&pdf, b"/Subtype /Link"));
        assert!(has(&pdf, b"/Rect [10 178.12 24.4 187.55 "));
        assert!(has(&pdf, br"/URI (https://example.org/%C3%A9\(a\)\\b)"));
        assert!(has(&pdf, b"0 0.50196 1 rg\nBT /F2"));
        assert!(has(&pdf, b"0 0 0 rg\nBT /F1"));
    }

    fn embedded_pdf(bytes: &[u8], text: &str) -> Result<Vec<u8>, String> {
        encoded_pdf(bytes, &[text])
    }

    fn encoded_pdf(bytes: &[u8], texts: &[&str]) -> Result<Vec<u8>, String> {
        let path = std::env::temp_dir().join(format!(
            "typrst-pdf-{}-{:?}.otf",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, bytes).unwrap();
        let faces = vec![fontdb::load_metrics(&path, 0); texts.len()];
        let fonts = vec![
            FontUse {
                postscript_name: "F".into(),
                family: "F".into(),
                path: path.clone(),
                ttc_index: 0,
            };
            texts.len()
        ];
        let pages: Vec<_> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| run(FontId::Ext(i as u16), t, 1))
            .collect();
        let paints = [Paint {
            fill: [0; 3],
            underline: false,
            smallcaps: false,
            link: Some("mailto:test@example.org".into()),
        }];
        let result = write_pdf(&pages, &fonts, &faces, &paints);
        std::fs::remove_file(path).unwrap();
        result
    }

    #[test]
    fn truetype_keeps_distinct_unicode_for_shared_glyphs() {
        let mut tables = synth_tables("F", "Regular", "F", 400, false, false);
        // cmap format 12: three scalars, only two distinct glyphs.
        let mut cmap = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12];
        cmap.extend([0x000c0000u32, 52, 0, 3].map(u32::to_be_bytes).concat());
        for (c, gid) in [('Ω', 2), ('→', 1), ('😀', 2)] {
            cmap.extend([c as u32, c as u32, gid].map(u32::to_be_bytes).concat());
        }
        tables.iter_mut().find(|t| t.0 == b"cmap").unwrap().1 = cmap;
        tables.push((b"loca", vec![0, 0, 0, 0, 0, 6, 0, 12]));
        tables.push((b"glyf", vec![0; 24]));
        let font = synth_ttf(&tables);
        let pdf = embedded_pdf(&font, "Ω→😀Ω").unwrap();
        check_xref(&pdf);
        assert!(has(&pdf, b"/Subtype /CIDFontType2"));
        assert!(has(&pdf, b"/FontFile2"));
        assert!(has(&pdf, b"/W [1 [700 600 700 "));
        assert!(has(&pdf, b"/Rect [10 177.6 42.4 189.6 "));
        assert!(has(&pdf, b"<0001000200030001> Tj"));
        assert!(has(&pdf, b"stream\n\0\0\0\x02\0\x01\0\x02\nendstream"));
        assert!(has(
            &pdf,
            b"<0001> <03A9>\n<0002> <2192>\n<0003> <D83DDE00>"
        ));
        assert!(embedded_pdf(&font, "Ж").unwrap_err().contains("U+0416"));
    }

    #[test]
    fn cff_uses_charset_names_and_rejects_cid_and_truncation() {
        let mut tables = synth_tables("F", "Regular", "F", 400, false, false);
        let mut cff = vec![
            1, 0, 4, 1, // header
            0, 1, 1, 1, 2, b'F', // Name INDEX
            0, 1, 1, 1, 5, 162, 15, 167, 17, // Top DICT: charset 23, CharStrings 28
            0, 0, 0, 0, // empty String and Global Subr INDEXes
            0, 0, 34, 0, 32, // charset: A, question
            0, 3, 1, 1, 2, 3, 4, 14, 14, 14, // CharStrings
        ];
        tables.push((b"CFF ", cff.clone()));
        let mut otf = synth_ttf(&tables);
        otf[..4].copy_from_slice(b"OTTO");
        let pdf = embedded_pdf(&otf, "?A").unwrap();
        check_xref(&pdf);
        assert!(has(&pdf, b"/Subtype /Type1C"));
        assert!(has(&pdf, b"/FontFile3"));
        assert!(has(&pdf, b"/Differences [1 /question /A]"));
        assert!(has(&pdf, b"<01> <003F>\n<02> <0041>"));
        assert!(has(&pdf, &cff));
        let shared = encoded_pdf(&otf, &["A?", "?A"]).unwrap();
        check_xref(&shared);
        assert_eq!(shared.windows(cff.len()).filter(|w| *w == cff).count(), 1);
        assert!(has(&shared, b"/Differences [1 /A /question]"));
        assert!(has(&shared, b"/Differences [1 /question /A]"));
        for len in 0..cff.len() {
            assert!(cff::glyph_names(&cff[..len], "F", 3).is_err());
        }
        cff[15..17].copy_from_slice(&[12, 30]); // ROS operator
        assert!(cff::glyph_names(&cff, "F", 3).unwrap_err().contains("CID"));
    }

    #[test]
    fn restricted_and_bitmap_only_fonts_cannot_be_embedded() {
        let mut tables = synth_tables("F", "Regular", "F", 400, false, false);
        for rights in [2u16, 0x200] {
            let os2 = &mut tables.iter_mut().find(|t| t.0 == b"OS/2").unwrap().1;
            os2[8..10].copy_from_slice(&rights.to_be_bytes());
            assert!(embedded_pdf(&synth_ttf(&tables), "A")
                .unwrap_err()
                .contains("fsType"));
        }
    }

    #[test]
    fn missing_fonts_and_unencodable_runs_are_errors() {
        let fonts = [FontUse {
            postscript_name: "Nope".into(),
            family: "Nope".into(),
            path: Path::new("/nonexistent/font.ttf").into(),
            ttc_index: 0,
        }];
        let pages = [run(FontId::Ext(0), "A", 0)];
        assert!(write_pdf(&pages, &[], &[], &[]).is_err());
        assert!(write_pdf(&pages, &fonts, &[None], &[])
            .unwrap_err()
            .contains("Nope"));
        for text in ["→".to_owned(), format!("{}→", "A".repeat(300))] {
            let page = run(FontId::Regular, &text, 0);
            assert!(write_pdf(&[page], &[], &[], &[])
                .unwrap_err()
                .contains("U+2192"));
        }
    }

    #[test]
    fn ttc_extraction_checksums() {
        let a = synth_ttf(&synth_tables(
            "Fam",
            "Regular",
            "Fam-Regular",
            400,
            false,
            false,
        ));
        let b = synth_ttf(&synth_tables("Fam", "Bold", "Fam-Bold", 700, false, false));
        let ttc = synth_ttc(&[a, b]);
        let dir = std::env::temp_dir().join(format!("typrst-ttc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.ttc");
        std::fs::write(&p, &ttc).unwrap();
        for idx in 0..2 {
            let f = extract_ttc_face(&p, idx).unwrap();
            assert_eq!(&f[0..4], &0x00010000u32.to_be_bytes());
            // whole-file checksum must equal the sfnt magic
            assert_eq!(checksum(&f), 0xB1B0AFBA);
        }
        assert!(extract_ttc_face(&p, 9).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn number_formatting() {
        let mut v = Vec::new();
        for (x, want) in [
            (11.0, "11"),
            (12.5, "12.5"),
            (595.276, "595.28"),
            (70.866, "70.87"),
            (0.0, "0"),
            (1.999, "2"),
            (999.99, "999.99"),
            (1000.0, "1000"),
        ] {
            v.clear();
            push_num(&mut v, x);
            assert_eq!(v, want.as_bytes());
        }
    }
}
