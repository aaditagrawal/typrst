//! Draw marks around the final visible runs, never as additional flow items.
//! That keeps their extent out of wrapping, measurement and pagination.
use super::*;

pub(super) fn draw(
    items: &mut Vec<DrawItem>,
    paints: &[Paint],
    metrics: &impl FontMetrics,
) -> Result<(), String> {
    let mut source = std::mem::take(items).into_iter().peekable();
    items.reserve(source.len());
    let mut layers = Vec::new();
    while let Some(item) = source.next() {
        let DrawItem::Text {
            x,
            y,
            size,
            font,
            text,
            paint,
            ..
        } = &item
        else {
            items.push(item);
            continue;
        };
        let Some(p) = paint
            .checked_sub(1)
            .map(|i| &paints[i as usize])
            .filter(|p| p.decoration.is_some())
        else {
            items.push(item);
            continue;
        };
        let space = metrics.str_width(*font, *size, " ");
        let advances = p.spacing.as_ref().map(|spec| spec.resolve(*size, space));
        let width =
            metrics.str_width(*font, *size, text) + advances.map_or(0., |a| a.run_extra(text));
        let advances = advances.unwrap_or_default();
        // Style changes and justification can split a line at a space.
        // Only bridge that space for wrappers shared by both runs.
        let next = source.peek().and_then(|i| {
            let DrawItem::Text {
                x: next,
                y: baseline,
                paint,
                ..
            } = i
            else {
                return None;
            };
            let gap = next - x - width;
            if baseline != y || gap <= 0. || gap > 2. * (space + advances.after(' ')) {
                return None;
            }
            Some((
                gap,
                paints[paint.checked_sub(1)? as usize].decoration.as_deref(),
            ))
        });
        // Background layers are prepended (innermost first), foreground
        // layers appended (outermost first). Never duplicate the text.
        layers.clear();
        for d in std::iter::successors(p.decoration.as_deref(), |d| d.outer.as_deref()) {
            let mut advance = width;
            if let Some((gap, inner)) = next {
                if std::iter::successors(inner, |s| s.outer.as_deref()).any(|s| std::ptr::eq(s, d))
                {
                    advance += gap;
                }
            }
            if d.background {
                draw_layer(items, &item, d, advance, p.fill, metrics, advances)?;
            } else {
                layers.push((d, advance));
            }
        }
        let middle = items.len();
        for &(d, advance) in layers.iter().rev() {
            draw_layer(items, &item, d, advance, p.fill, metrics, advances)?;
        }
        items.insert(middle, item);
    }
    Ok(())
}

fn draw_layer(
    items: &mut Vec<DrawItem>,
    item: &DrawItem,
    style: &Decoration,
    advance: f64,
    fill: [u8; 3],
    metrics: &impl FontMetrics,
    advances: Advances,
) -> Result<(), String> {
    let DrawItem::Text {
        x,
        y,
        size,
        font,
        text,
        ..
    } = item
    else {
        unreachable!()
    };
    let fm = metrics.decoration_metrics(*font);
    let cap = metrics.cap_height(*font) / 1000.;
    let extent = style.extent.pt(style.em);
    let left = x - extent;
    let right = x + advance + extent;
    if !left.is_finite() || !right.is_finite() || right < left {
        return Err("invalid text decoration extent".into());
    }
    let thickness = style.thickness.map(|l| l.pt(style.em));
    let [offset, weight] = match style.kind {
        DecoKind::Underline => fm.underline,
        DecoKind::Overline => [-cap - 0.1, fm.underline[1]],
        DecoKind::Strike => fm.strike,
        DecoKind::Highlight => {
            let edge = |e| match e {
                HighlightEdge::Ascender => fm.ascender * size,
                HighlightEdge::CapHeight => cap * size,
                HighlightEdge::XHeight => fm.x_height * size,
                HighlightEdge::Baseline => 0.,
                HighlightEdge::Descender => -fm.descender * size,
                HighlightEdge::Length(l) => l.pt(*size),
            };
            let top = edge(style.top).max(0.);
            let height = top - edge(style.bottom).min(0.);
            let w = right - left;
            let radius = style.radius.pt(style.em).min(w.min(height) / 2.);
            let stroke = style.color.or(thickness.map(|_| [0; 3]));
            if style.fill != HighlightFill::None || stroke.is_some() {
                items.push(DrawItem::TextMark {
                    x: left,
                    y: y - top,
                    w,
                    mark: TextMark::Highlight {
                        height,
                        radius,
                        fill: style.fill,
                        stroke,
                        thickness: thickness.unwrap_or(1.),
                    },
                });
            }
            return Ok(());
        }
    };
    let offset = style.offset.map_or(offset * size, |l| l.pt(style.em));
    let mark = TextMark::Line {
        color: style.color.unwrap_or(fill),
        thickness: thickness.unwrap_or(weight * size),
    };
    let mut segment = |a: f64, b: f64| {
        if b > a {
            items.push(DrawItem::TextMark {
                x: a,
                y: y + offset,
                w: b - a,
                mark,
            });
        }
    };
    if !style.evade || offset > fm.descender * size || offset < -fm.ascender * size {
        segment(left, right);
        return Ok(());
    }
    if offset <= 0. && offset >= -cap * size {
        return Err("evading a line inside glyph bodies requires outlines".into());
    }
    let mut start = left;
    let mut cursor = *x;
    let clearance = 0.08 * size;
    for c in text.chars() {
        let w = metrics.char_width(*font, c) * size / 1000.;
        if let Some((a, b)) = crossing(c, offset < 0.) {
            let end = (cursor + a * w - clearance).min(right);
            if end - start > 2. * clearance {
                segment(start, end);
            }
            start = start.max(cursor + b * w + clearance);
        }
        cursor += w + advances.after(c);
    }
    if start == left || right - start > 2. * clearance {
        segment(start, right);
    }
    Ok(())
}

/// Base-14 fonts expose advances but not outlines. Approximate the ink
/// outside the Latin body by the portion of each advance used by its
/// descender (stem, diagonal, or full bowl) or upper accent.
fn crossing(c: char, above: bool) -> Option<(f64, f64)> {
    if above {
        return matches!(c, 'À'..='Å' | 'È'..='Ï' | 'Ñ'..='Ö' | 'Ù'..='Ý' | 'Ÿ')
            .then_some((0.2, 0.8));
    }
    Some(match c {
        'p' | 'þ' => (0.1, 0.3),
        'q' | 'Q' | 'j' => (0.65, 0.9),
        'y' | 'ý' | 'ÿ' => (0.25, 0.45),
        'g' | 'ç' | 'Ç' | '_' => (0.05, 0.95),
        ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' => (0.2, 0.8),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::Afm;

    fn page(src: &str) -> Result<Page, String> {
        let (nodes, mut diags) = crate::syntax::parse(src);
        let doc = crate::eval::eval_plain(nodes, &mut diags, std::path::Path::new("."));
        assert!(diags.is_empty(), "{diags:?}");
        let mut pages = crate::layout::layout(&doc, &Afm)?;
        assert_eq!(pages.len(), 1);
        Ok(pages.pop().unwrap())
    }

    #[test]
    fn scoped_strokes_fold_by_component_and_follow_the_wrapper_size() {
        let p = page(
            r#"
#set strike(stroke: red + 0.1em)
#text(size: 20pt)[#set strike(stroke: blue)
  #strike(background: true, offset: -0.2em, extent: -1pt)[#text(size: 10pt)[inside]]]
#strike(stroke: 3pt)[outside]
"#,
        )
        .unwrap();
        let [DrawItem::TextMark {
            x,
            y,
            w,
            mark: TextMark::Line { color, thickness },
        }, DrawItem::Text { x: tx, y: ty, .. }, DrawItem::Text { .. }, DrawItem::TextMark {
            mark:
                TextMark::Line {
                    color: second,
                    thickness: weight,
                },
            ..
        }] = p.items.as_slice()
        else {
            panic!("{:?}", p.items)
        };
        assert_eq!((*color, *thickness), ([0, 116, 217], 2.));
        assert_eq!((*x, *y), (tx + 1., ty - 4.));
        assert!((w - Afm.str_width(FontId::Regular, 10., "inside") + 2.).abs() < 1e-6);
        assert_eq!((*second, *weight), ([255, 65, 54], 3.));
    }

    #[test]
    fn nested_marks_wrap_and_use_the_final_run_geometry() {
        let p = page(
            r#"
#set page(width: 45pt, margin: 5pt)
#set text(size: 10pt, fill: red)
#set highlight(top-edge: "x-height", bottom-edge: "baseline", radius: 30pt)
#highlight(overline(underline(evade: false)[word word]))
"#,
        )
        .unwrap();
        assert_eq!(p.items.len(), 8);
        for line in p.items.chunks_exact(4) {
            let [DrawItem::TextMark {
                x,
                y,
                w,
                mark: TextMark::Highlight { height, radius, .. },
            }, DrawItem::Text {
                x: tx, y: ty, text, ..
            }, DrawItem::TextMark { y: above, .. }, DrawItem::TextMark {
                y: below,
                mark: TextMark::Line { color, .. },
                ..
            }] = line
            else {
                panic!("{line:?}")
            };
            assert_eq!(text.as_str(), "word");
            assert_eq!(*x, *tx);
            assert!((w - Afm.str_width(FontId::Regular, 10., "word")).abs() < 1e-6);
            assert!((height - 4.29).abs() < 1e-6 && (y + height - ty).abs() < 1e-6);
            assert_eq!(*radius, height / 2.);
            assert_eq!(*color, [255, 65, 54]);
            assert!(above < ty && below > ty);
        }
    }

    #[test]
    fn evasion_skips_descenders_but_not_distant_offsets() {
        let p = page(
            "#underline[bagel] #underline(evade: false)[bagel] #underline(offset: 1em)[bagel]",
        )
        .unwrap();
        let lines: Vec<_> = p
            .items
            .iter()
            .filter_map(|i| match i {
                DrawItem::TextMark { x, w, .. } => Some((*x, *w)),
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].0 + lines[0].1 < lines[1].0);
        assert!((lines[2].1 - lines[3].1).abs() < 1e-6);
        assert!(page("#overline(offset: -0.3em)[bagel]").is_err());
    }
}
