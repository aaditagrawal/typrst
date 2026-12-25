// Dumps per-code-point properties used by lib/syn as two raw 0x110000-byte files.
// Build it in a scratch crate that depends on typst-utils, unicode-ident, unicode-math-class,
// unicode-script and the vendored unicode-segmentation tables (replace REF below).
use unicode_script::{Script, UnicodeScript};
use unicode_math_class::MathClass;
#[path = "REF/vendor/unicode-segmentation/src/tables.rs"]
#[allow(dead_code, unused_imports)]
mod tables;
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let mut a = vec![0u8; 0x110000];
    let mut g = vec![0u8; 0x110000];
    for cp in 0..0x110000u32 {
        let Some(c) = char::from_u32(cp) else { continue };
        let mut v = 0u8;
        if unicode_ident::is_xid_start(c) { v |= 1 }
        if unicode_ident::is_xid_continue(c) { v |= 2 }
        if c.is_whitespace() { v |= 4 }
        if c.is_numeric() { v |= 8 }
        if c.is_alphabetic() { v |= 16 }
        assert_eq!(c.is_alphanumeric(), c.is_alphabetic() || c.is_numeric());
        if matches!(c.script(), Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul) { v |= 32 }
        v |= match typst_utils::default_math_class(c) {
            Some(MathClass::Opening) => 64,
            Some(MathClass::Closing) => 128,
            Some(MathClass::Alphabetic) => 192,
            _ => 0,
        };
        a[cp as usize] = v;
        let mut w = tables::grapheme::grapheme_category(c).2 as u8;
        if cp < 0x7f { w = if cp >= 0x20 { 0 } else if cp == 10 { 7 } else if cp == 13 { 1 } else { 2 } }
        if tables::is_incb_linker(c) { w |= 16 }
        if tables::derived_property::InCB_Extend(c) { w |= 32 }
        g[cp as usize] = w;
    }
    std::fs::write(format!("{dir}/props.bin"), a).unwrap();
    std::fs::write(format!("{dir}/graph.bin"), g).unwrap();
}
