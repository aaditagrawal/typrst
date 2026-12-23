//! Horizontal math attachments: combining marks may overhang their base;
//! spreaders (braces etc.) reserve the full width of the chosen glyph.
use super::*;
use crate::fontdb::math::Horizontal;

pub(super) fn below(mark: char) -> bool {
    matches!(mark, '⏟' | '⎵' | '⏝' | '⏡')
}

impl Context<'_> {
    pub(super) fn dotless(self, c: char) -> Shaped<Frame> {
        let symbol = styled(c, self.variant)?;
        let font = match self.size {
            Size::Script => self.font.script[0],
            Size::Tiny => self.font.script[1],
            _ => self.font.regular,
        };
        let face = self.metrics[font as usize].as_ref().unwrap();
        let gid = self
            .font
            .dotless(face.glyph(symbol))
            .ok_or("missing dotless math alternate")?;
        let em = self.em();
        let italic = self.font.italic(u32::from(gid));
        let width = face.glyph_width(gid) / 1000. + italic;
        let (asc, desc) = match self.variant {
            Variant::Auto if self.size == Size::Script => {
                (0.441, if c == 'i' { 0.010 } else { 0.204 })
            }
            Variant::Auto => (0.442, if c == 'i' { 0.011 } else { 0.205 }),
            Variant::Upright => (0.442, if c == 'i' { 0. } else { 0.205 }),
            Variant::Bold => (0.452, if c == 'i' { 0.008 } else { 0.202 }),
            Variant::Fraktur => (0.477, if c == 'i' { 0.023 } else { 0.203 }),
            Variant::Double => (0.431, if c == 'i' { 0. } else { 0.216 }),
            Variant::Sans => (0.444, if c == 'i' { 0. } else { 0.205 }),
            Variant::Mono => (0.431, if c == 'i' { 0. } else { 0.228 }),
        };
        let glyph = MathGlyph {
            symbol,
            font,
            width,
            vertical: false,
            parts: Box::new([(gid, 0.)]),
        };
        Ok(Frame {
            width: width * em,
            asc: asc * em,
            desc: desc * em,
            italic: italic * em,
            accent_base: Some(AccentBase {
                top: self.font.attachment(u32::from(gid)).unwrap_or(width / 2.) * em,
                bottom: (width / 2. - italic) * em,
                asc: asc * em,
                desc: desc * em,
            }),
            items: vec![Piece {
                x: 0.,
                y: 0.,
                kind: Kind::Alternate(Rc::new(glyph), em),
            }],
        })
    }

    pub(super) fn accent(self, mut base: Frame, symbol: char, spreader: bool) -> Shaped<Frame> {
        let em = self.em();
        let font = self.font.regular;
        let face = self.metrics[font as usize].as_ref().unwrap();
        let gid = face.glyph(symbol) as u16;
        if gid == 0 {
            return Err("missing math accent glyph");
        }
        let target = base.width / em;
        let shortfall = if spreader { 0. } else { 0.5 };
        let selected = if target - shortfall <= face.glyph_width(gid) / 1000. {
            Horizontal::Variant(gid, 0)
        } else {
            self.font
                .horizontal(gid, target, shortfall)
                .ok_or("unsupported horizontal glyph assembly")?
        };
        let (kind, width, anchor, index) = match selected {
            Horizontal::Variant(alt, index) => {
                let width = face.glyph_width(alt) / 1000. + self.font.italic(u32::from(alt));
                let anchor = self.font.attachment(u32::from(alt)).unwrap_or(width / 2.);
                let kind = if alt == gid {
                    Kind::Glyph(symbol, font, em)
                } else {
                    let glyph = MathGlyph {
                        symbol,
                        font,
                        width,
                        vertical: false,
                        parts: Box::new([(alt, 0.)]),
                    };
                    Kind::Alternate(Rc::new(glyph), em)
                };
                (kind, width, anchor, index)
            }
            Horizontal::Assembly(assembly) => {
                let width = assembly.advance;
                let glyph = MathGlyph {
                    symbol,
                    font,
                    width,
                    vertical: false,
                    parts: assembly.parts,
                };
                (Kind::Alternate(Rc::new(glyph), em), width, width / 2., 8)
            }
        };
        // A composite base (including a number or quoted string) attaches at
        // its center, independent of the anchors on its constituent glyphs.
        let bare = base.accent_base.unwrap_or(AccentBase {
            top: base.width / 2.,
            bottom: base.width / 2.,
            asc: base.asc,
            desc: base.desc,
        });
        base.accent_base = Some(bare);
        let under = below(symbol);
        let mut x = if under { bare.bottom } else { bare.top } - anchor * em;
        if spreader {
            let shift = (-x).max(0.);
            for p in &mut base.items {
                p.x += shift;
            }
            x += shift;
            base.width = (shift + base.width).max(x + width * em);
        }
        // Top accents sit at the baseline until the base exceeds New CM's
        // AccentBaseHeight. A bottom delimiter starts at the base's descent.
        let edge = outer_edge(symbol, index)? * em;
        let y = if under {
            let y = base.desc;
            base.desc += edge;
            y
        } else {
            let rise = (base.asc - 0.450 * em).max(0.);
            base.asc = rise + edge;
            -rise
        };
        base.items.push(Piece { x, y, kind });
        Ok(base)
    }
}

/// New CM Book ink extents, like `ink` in the parent module. The MATH table
/// supplies advances, not ink edges. Entries are base, h1…h7, then assembly.
fn outer_edge(c: char, index: usize) -> Shaped<f64> {
    let units = match c {
        '⏞' => [783, 815, 818, 825, 833, 838, 845, 854, 850][index],
        '⏟' => [353, 385, 387, 394, 402, 408, 414, 423, 419][index],
        '⎴' => [726, 730, 735, 742, 750, 757, 764, 772, 772][index],
        '⎵' => [296, 300, 305, 312, 320, 327, 334, 342, 342][index],
        '⏜' => [727, 745, 761, 767, 774, 780, 787, 796, 796][index],
        '⏝' => [297, 315, 331, 337, 344, 350, 357, 366, 366][index],
        '⏠' => [829, 853, 854, 858, 863, 866, 869, 873, 873][index],
        '⏡' => [399, 423, 424, 428, 433, 436, 439, 443, 443][index],
        '\u{0300}' => 733,
        '\u{0301}' => 733,
        '\u{0302}' => [694, 746, 746, 747, 747, 748, 748, 749, 749][index],
        '\u{0303}' => [653, 751, 753, 757, 762, 766, 769, 773, 773][index],
        '\u{0304}' => 640,
        '\u{0305}' => 670,
        '\u{0306}' => [730, 743, 743, 743, 743, 743, 744, 744, 744][index],
        '\u{0307}' => 677,
        '\u{0308}' => 672,
        '\u{20db}' | '\u{20dc}' => 696,
        '\u{030a}' => 725,
        '\u{030b}' => 732,
        '\u{030c}' => [726, 741, 741, 741, 742, 743, 742, 743, 743][index],
        '\u{20d6}' | '\u{20d7}' | '\u{20e1}' => {
            if index == 0 {
                711
            } else {
                713
            }
        }
        '\u{20d0}' | '\u{20d1}' => {
            if index == 1 {
                710
            } else {
                711
            }
        }
        _ => return Err("unknown accent metrics"),
    };
    Ok(f64::from(units) / 1000.)
}
