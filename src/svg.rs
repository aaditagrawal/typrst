//! SVG export of the display list (debug/preview route).
use crate::ir::{
    DrawItem, Edge, Fill, FontId, FontMetrics, FontUse, GradientColors, HighlightFill, LineCap,
    LineJoin, Page, Paint, Path, SmallCaps, TextMark, TextStyle,
};
use std::borrow::Cow;
use std::fmt::Write;

const GAP: f64 = 10.0;

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
}

fn num(v: f64) -> String {
    let mut s = format!("{v:.2}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// CSS family + style flags for a FontId. Ext faces defer to the family
/// name recorded in `FontUse` (quoted); bold/italic are baked into the
/// resolved face already, so no style flags are emitted for them.
fn family<'a>(font: FontId, fonts: &'a [FontUse]) -> (Cow<'a, str>, bool, bool) {
    match font {
        FontId::Regular => ("Times New Roman, serif".into(), false, false),
        FontId::Bold => ("Times New Roman, serif".into(), true, false),
        FontId::Italic => ("Times New Roman, serif".into(), false, true),
        FontId::BoldItalic => ("Times New Roman, serif".into(), true, true),
        FontId::Mono => ("Courier New, monospace".into(), false, false),
        FontId::MonoBold => ("Courier New, monospace".into(), true, false),
        FontId::Ext(i) => {
            let fam = fonts
                .get(i as usize)
                .map(|f| format!("'{}'", f.family.replace('\'', " ")))
                .unwrap_or_else(|| "serif".into());
            (fam.into(), false, false)
        }
    }
}

/// Approximate print colors without loading an ICC profile. Swatches are
/// sRGB fills from Typst 0.15.1 SVGs for a regular C × M × Y × K grid, black
/// varying fastest. Cyan uses thirds instead of halves because the red
/// channel drops sharply near 2/3 cyan. Interpolate in all four dimensions.
fn cmyk_preview(inks: [f32; 4]) -> [u8; 3] {
    const SWATCHES: [u32; 4 * 3 * 3 * 3] = [
        0xffffff, 0x929497, 0x231f20, 0xfff798, 0x95905a, 0x1e1c01, 0xfff200, 0x958d00, 0x181a00,
        0xf599c2, 0x8f5771, 0x230009, 0xf79678, 0x8f5444, 0x1f0000, 0xf8931d, 0x8f5300, 0x1c0000,
        0xec008c, 0x8c0050, 0x160001, 0xed145a, 0x8b002f, 0x160001, 0xed1d24, 0x8b0106, 0x160001,
        0xa1def9, 0x5e8394, 0x031922, 0xb0d89c, 0x647f5c, 0x001704, 0xb6d433, 0x667c16, 0x001600,
        0xab88be, 0x654f70, 0x06000d, 0xb1877c, 0x684e47, 0x030000, 0xb58534, 0x684c11, 0x010000,
        0xaf208e, 0x680052, 0x010000, 0xb2265f, 0x680130, 0x010000, 0xb2292f, 0x67090e, 0x010000,
        0x11c3f3, 0x077391, 0x001223, 0x48bd9d, 0x1e705d, 0x001106, 0x5aba46, 0x2b6e25, 0x000f00,
        0x617cbd, 0x364770, 0x00000f, 0x6c7a7d, 0x3b4748, 0x000000, 0x737940, 0x3d451c, 0x000000,
        0x742b90, 0x440054, 0x000000, 0x773062, 0x430a34, 0x000000, 0x793336, 0x430f13, 0x000000,
        0x00aeef, 0x00688f, 0x000624, 0x00a99c, 0x00665e, 0x000509, 0x00a651, 0x00652d, 0x000500,
        0x0071bc, 0x003f6f, 0x00010f, 0x006f7f, 0x004049, 0x000000, 0x006f45, 0x003f22, 0x000000,
        0x2e3092, 0x0f0a58, 0x000000, 0x343465, 0x141137, 0x000000, 0x363639, 0x181317, 0x000000,
    ];
    fn sample(colors: &[u32], inks: &[f32]) -> [f32; 3] {
        let Some((&ink, rest)) = inks.split_first() else {
            let [_, r, g, b] = colors[0].to_be_bytes();
            return [r, g, b].map(f32::from);
        };
        let cells = if inks.len() == 4 { 3 } else { 2 };
        let stride = colors.len() / (cells + 1);
        let x = ink * cells as f32 / 255.;
        let lo = (x as usize).min(cells - 1);
        let at = |i: usize| sample(&colors[i * stride..(i + 1) * stride], rest);
        let (a, b) = (at(lo), at(lo + 1));
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * (x - lo as f32))
    }
    sample(&SWATCHES, &inks).map(|v| v.round() as u8)
}

fn paint(s: &mut String, attr: &str, fill: &Fill, id: usize) {
    let [r, g, b] = match fill {
        Fill::Solid(rgb) => *rgb,
        Fill::Cmyk(inks) => cmyk_preview(inks.map(f32::from)),
        Fill::Linear(_) => return write!(s, " {attr}=\"url(#g{id})\"").unwrap(),
    };
    write!(s, " {attr}=\"#{r:02x}{g:02x}{b:02x}\"").unwrap();
}

fn draw_path(s: &mut String, [x, y, w, h]: [f64; 4], path: &Path, id: &mut usize) {
    let fill_id = *id + 1;
    for g in path.gradients() {
        *id += 1;
        let [x1, y1, x2, y2] = g.axis(x, y, w, h).map(num);
        writeln!(s,"<linearGradient id=\"g{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\">").unwrap();
        let mut stop = |t: f64, [r, gc, b]: [u8; 3]| {
            writeln!(
                s,
                "<stop offset=\"{t}\" stop-color=\"#{r:02x}{gc:02x}{b:02x}\"/>"
            )
            .unwrap();
        };
        match &g.colors {
            GradientColors::Rgb(samples) => {
                for (i, &rgb) in samples.iter().enumerate() {
                    stop(i as f64 / (samples.len() - 1) as f64, rgb);
                }
            }
            GradientColors::Cmyk([start, end]) => {
                // Interpolate the inks before converting to display colors.
                let (a, b) = (start.map(f32::from), end.map(f32::from));
                for i in 0..=64 {
                    let t = i as f32 / 64.;
                    let inks = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * t);
                    stop(t as f64, cmyk_preview(inks));
                }
            }
        }
        s.push_str("</linearGradient>\n");
    }
    let point = |[dx, dy]: [f64; 2]| format!("{} {}", num(x + dx), num(y + dy));
    write!(s, "<path d=\"M{}", point(path.start)).unwrap();
    for edge in &path.edges {
        match *edge {
            Edge::Move(p) => write!(s, " M{}", point(p)),
            Edge::Close => write!(s, " Z"),
            Edge::Line(p) => write!(s, " L{}", point(p)),
            Edge::Cubic(a, b, c) => write!(s, " C{} {} {}", point(a), point(b), point(c)),
        }
        .unwrap();
    }
    if path.closed {
        s.push_str(" Z");
    }
    s.push('"');
    match &path.fill {
        Some(fill) => paint(s, "fill", fill, fill_id),
        None => s.push_str(" fill=\"none\""),
    }
    if path.even_odd {
        s.push_str(" fill-rule=\"evenodd\"");
    }
    if let Some(stroke) = &path.stroke {
        paint(s, "stroke", &stroke.paint, *id);
        write!(s, " stroke-width=\"{}\"", num(stroke.width)).unwrap();
        match stroke.join {
            LineJoin::Miter if stroke.miter_limit != 4. => {
                write!(s, " stroke-miterlimit=\"{}\"", num(stroke.miter_limit)).unwrap()
            }
            LineJoin::Miter => (),
            LineJoin::Round => s.push_str(" stroke-linejoin=\"round\""),
            LineJoin::Bevel => s.push_str(" stroke-linejoin=\"bevel\""),
        }
        match stroke.cap {
            LineCap::Round => s.push_str(" stroke-linecap=\"round\""),
            LineCap::Square => s.push_str(" stroke-linecap=\"square\""),
            LineCap::Butt => (),
        }
        if !stroke.dash.is_empty() {
            let dash = stroke
                .dash
                .iter()
                .map(|d| num(d.unwrap_or(stroke.width)))
                .collect::<Vec<_>>();
            write!(s, " stroke-dasharray=\"{}\"", dash.join(" ")).unwrap();
        }
    }
    s.push_str("/>\n");
}

// SVG text cannot select a glyph ID. Use Unicode delimiter pieces in MATH
// order, including the central cusp between a brace's two extender runs.
fn delimiter_piece(symbol: char, i: usize, count: usize) -> char {
    let (bottom, extender, top) = match symbol {
        '(' => ('⎝', '⎜', '⎛'),
        ')' => ('⎠', '⎟', '⎞'),
        '[' => ('⎣', '⎢', '⎡'),
        ']' => ('⎦', '⎥', '⎤'),
        '{' if i == count / 2 => return '⎨',
        '}' if i == count / 2 => return '⎬',
        '{' => ('⎩', '⎪', '⎧'),
        '}' => ('⎭', '⎪', '⎫'),
        _ => return symbol,
    };
    if i == 0 {
        bottom
    } else if i + 1 == count {
        top
    } else {
        extender
    }
}

pub fn render(
    pages: &[Page],
    fonts: &[FontUse],
    paints: &[Paint],
    metrics: &impl FontMetrics,
) -> String {
    let w = pages.iter().map(|p| p.width).fold(0.0, f64::max);
    let h =
        pages.iter().map(|p| p.height).sum::<f64>() + GAP * pages.len().saturating_sub(1) as f64;
    let mut s =
        String::with_capacity(256 + pages.iter().map(|p| p.items.len() * 96).sum::<usize>());
    writeln!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">",
        num(w),
        num(h),
        num(w),
        num(h)
    )
    .unwrap();
    let mut top = 0.0;
    let mut gradient = 0;
    for page in pages {
        writeln!(
            s,
            "<rect x=\"4\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#d5d5d5\"/>",
            num(top + 4.0),
            num(page.width),
            num(page.height)
        )
        .unwrap();
        writeln!(
            s,
            "<rect x=\"0\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#fff\" stroke=\"#bbb\" stroke-width=\"0.5\"/>",
            num(top),
            num(page.width),
            num(page.height)
        )
        .unwrap();
        for item in &page.items {
            match item {
                DrawItem::Transform { x, y, matrix, .. } => {
                    let [a, b, c, d, e, f] = matrix.at(*x, top + y).0;
                    writeln!(s, "<g transform=\"matrix({a} {b} {c} {d} {e} {f})\">").unwrap();
                }
                DrawItem::Restore => s.push_str("</g>\n"),
                DrawItem::Text {
                    x,
                    y,
                    font,
                    size,
                    paint,
                    text,
                } => {
                    let (fam, mut bold, mut italic) = family(*font, fonts);
                    let p = paint.checked_sub(1).map(|i| &paints[i as usize]);
                    let link = p.and_then(|p| p.link.as_ref());
                    if let Some(uri) = link {
                        s.push_str("<a href=\"");
                        esc(uri, &mut s);
                        s.push_str("\">");
                    }
                    let st = TextStyle {
                        font: *font,
                        size: *size,
                        paint: *paint,
                    };
                    write!(s, "<text x=\"{}", num(*x)).unwrap();
                    if let Some(advances) = metrics.advances(st, paints) {
                        // Tracking may have promoted a base face to an actual
                        // font. Its family name alone loses the variant in CSS.
                        if let FontId::Ext(i) = font {
                            if let Some((_, variant)) = fonts
                                .get(*i as usize)
                                .and_then(|f| f.postscript_name.rsplit_once('-'))
                            {
                                bold = variant.starts_with("Bold");
                                italic = variant.ends_with("Italic");
                            }
                        }
                        // Keep one selectable text node while using the same
                        // absolute glyph origins as layout, even with fallback CSS fonts.
                        let mut pen = *x;
                        for (i, c) in text.char_indices() {
                            if i > 0 {
                                write!(s, " {}", num(pen)).unwrap();
                            }
                            pen += metrics.char_width(*font, c) * size / 1000. + advances.after(c);
                        }
                        s.push_str("\" xml:space=\"preserve");
                    }
                    write!(s, "\" y=\"{}\" font-family=\"", num(top + *y)).unwrap();
                    esc(&fam, &mut s);
                    write!(s, "\" font-size=\"{}\"", num(*size)).unwrap();
                    if let Some(p) = p {
                        let [r, g, b] = p.fill;
                        write!(s, " fill=\"#{r:02x}{g:02x}{b:02x}\"").unwrap();
                        if p.underline {
                            s.push_str(" text-decoration=\"underline\"");
                        }
                        match p.smallcaps {
                            Some(SmallCaps::Lowercase) => {
                                s.push_str(" font-variant=\"small-caps\"")
                            }
                            Some(SmallCaps::All) => {
                                s.push_str(" style=\"font-variant-caps:all-small-caps\"")
                            }
                            None => (),
                        }
                        if let Some(shift) = &p.shift {
                            let feature = if shift.superscript { "sups" } else { "subs" };
                            write!(s, " style=\"font-feature-settings:'{feature}'\"").unwrap();
                        }
                    }
                    if bold {
                        s.push_str(" font-weight=\"bold\"");
                    }
                    if italic {
                        s.push_str(" font-style=\"italic\"");
                    }
                    s.push('>');
                    esc(text, &mut s);
                    s.push_str("</text>\n");
                    if link.is_some() {
                        s.push_str("</a>\n");
                    }
                }
                DrawItem::MathGlyph {
                    x,
                    y,
                    w,
                    size,
                    color: [r, g, b],
                    glyph,
                } => {
                    let (fam, _, _) = family(FontId::Ext(glyph.font), fonts);
                    let mut draw = |c: char, baseline: f64| {
                        write!(
                            s,
                            "<text x=\"{}\" y=\"{}\" font-family=\"",
                            num(*x),
                            num(baseline)
                        )
                        .unwrap();
                        esc(&fam, &mut s);
                        write!(s, "\" font-size=\"{}\" fill=\"#{r:02x}{g:02x}{b:02x}\" textLength=\"{}\" lengthAdjust=\"spacingAndGlyphs\">", num(*size), num(*w)).unwrap();
                        esc(c.encode_utf8(&mut [0; 4]), &mut s);
                        s.push_str("</text>\n");
                    };
                    if glyph.vertical {
                        for (i, &(_, offset)) in glyph.parts.iter().enumerate() {
                            let c = delimiter_piece(glyph.symbol, i, glyph.parts.len());
                            draw(c, top + y - offset * size);
                        }
                    } else {
                        draw(glyph.symbol, top + y);
                    }
                }
                DrawItem::TextMark { x, y, w, mark } => {
                    let y = num(top + y);
                    let (stroke, thickness) = match *mark {
                        TextMark::Line { color, thickness } => {
                            write!(
                                s,
                                "<line x1=\"{}\" x2=\"{}\" y1=\"{y}\" y2=\"{y}\"",
                                num(*x),
                                num(x + w)
                            )
                            .unwrap();
                            (Some(color), thickness)
                        }
                        TextMark::Highlight {
                            height,
                            radius,
                            fill,
                            stroke,
                            thickness,
                        } => {
                            write!(
                                s,
                                "<rect x=\"{}\" y=\"{y}\" width=\"{}\" height=\"{}\" rx=\"{}\"",
                                num(*x),
                                num(*w),
                                num(height),
                                num(radius)
                            )
                            .unwrap();
                            match fill {
                                HighlightFill::Default => {
                                    s.push_str(" fill=\"#fffd11\" fill-opacity=\"0.631373\"")
                                }
                                HighlightFill::Color([r, g, b]) => {
                                    write!(s, " fill=\"#{r:02x}{g:02x}{b:02x}\"").unwrap()
                                }
                                HighlightFill::None => s.push_str(" fill=\"none\""),
                            }
                            (stroke, thickness)
                        }
                    };
                    if let Some([r, g, b]) = stroke {
                        write!(
                            s,
                            " stroke=\"#{r:02x}{g:02x}{b:02x}\" stroke-width=\"{}\"",
                            num(thickness)
                        )
                        .unwrap();
                    }
                    s.push_str("/>\n");
                }
                DrawItem::Path { x, y, w, h, path } => {
                    draw_path(&mut s, [*x, top + y, *w, *h], path, &mut gradient)
                }
                DrawItem::Rule { x, y, w, h, color } => {
                    let [r, g, b] = color;
                    writeln!(
                        s,
                        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"#{r:02x}{g:02x}{b:02x}\"/>",
                        num(*x),
                        num(top + *y),
                        num(*w),
                        num(*h)
                    )
                    .unwrap();
                }
            }
        }
        top += page.height + GAP;
    }
    s.push_str("</svg>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> Vec<Page> {
        vec![
            Page {
                width: 595.28,
                height: 841.89,
                bookmarks: vec![],
                items: vec![
                    DrawItem::Text {
                        x: 70.87,
                        y: 85.0,
                        font: FontId::Regular,
                        paint: 0,
                        size: 11.0,
                        text: "a<b>&\"'".into(),
                    },
                    DrawItem::Text {
                        x: 70.87,
                        y: 99.3,
                        font: FontId::BoldItalic,
                        paint: 0,
                        size: 16.0,
                        text: "hi".into(),
                    },
                    DrawItem::Rule {
                        x: 70.87,
                        y: 110.0,
                        w: 200.0,
                        h: 0.5,
                        color: [128, 32, 32],
                    },
                ],
            },
            Page {
                width: 595.28,
                height: 841.89,
                bookmarks: vec![],
                items: vec![DrawItem::Text {
                    x: 10.0,
                    y: 20.0,
                    font: FontId::Mono,
                    paint: 0,
                    size: 10.0,
                    text: "code".into(),
                }],
            },
        ]
    }

    #[test]
    fn stacks_pages_and_escapes() {
        let s = render(&pages(), &[], &[], &crate::font::Afm);
        assert!(s.starts_with("<svg xmlns="));
        assert!(s.ends_with("</svg>\n"));
        // viewBox height = 2 pages + 1 gap
        assert!(s.contains("viewBox=\"0 0 595.28 1693.78\""));
        // 2 page rects + shadow + rule rect
        assert!(s.matches("<rect").count() == 5);
        // text on page 1 keeps its y; page 2 text is offset by page height + gap
        assert!(s.contains("x=\"70.87\" y=\"85\""));
        assert!(s.contains("x=\"10\" y=\"871.89\""));
        // styles
        assert!(s.contains("font-family=\"Times New Roman, serif\""));
        assert!(s.contains("font-weight=\"bold\" font-style=\"italic\""));
        assert!(s.contains("font-family=\"Courier New, monospace\""));
        // rule -> rect, preserving all three channels
        assert!(s.contains(
            "<rect x=\"70.87\" y=\"110\" width=\"200\" height=\"0.5\" fill=\"#802020\"/>"
        ));
        // escaping
        assert!(s.contains(">a&lt;b&gt;&amp;&quot;&apos;</text>"));
    }

    #[test]
    fn ext_font_family() {
        let fonts = vec![FontUse {
            postscript_name: "Menlo-Regular".into(),
            family: "Menlo".into(),
            path: "/System/Library/Fonts/Menlo.ttc".into(),
            ttc_index: 0,
        }];
        let pages = vec![Page {
            width: 100.0,
            height: 100.0,
            bookmarks: vec![],
            items: vec![DrawItem::Text {
                x: 5.0,
                y: 10.0,
                font: FontId::Ext(0),
                paint: 0,
                size: 12.0,
                text: "hi".into(),
            }],
        }];
        let s = render(&pages, &fonts, &[], &crate::font::Afm);
        assert!(s.contains("font-family=\"&apos;Menlo&apos;\""));
        // out-of-range Ext index degrades to generic serif
        let s2 = render(
            &[Page {
                width: 10.0,
                height: 10.0,
                bookmarks: vec![],
                items: vec![DrawItem::Text {
                    x: 0.0,
                    y: 0.0,
                    font: FontId::Ext(9),
                    paint: 0,
                    size: 1.0,
                    text: "z".into(),
                }],
            }],
            &fonts,
            &[],
            &crate::font::Afm,
        );
        assert!(s2.contains("font-family=\"serif\""));
    }

    #[test]
    fn empty_document() {
        let s = render(&[], &[], &[], &crate::font::Afm);
        assert!(s.contains("viewBox=\"0 0 0 0\""));
        assert!(s.ends_with("</svg>\n"));
    }
}
