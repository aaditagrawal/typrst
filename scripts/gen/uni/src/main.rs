//! `dump DIR`: one file per property, a byte (or LE u16) for every code point.
//! `oracle CORPUS OUT`: reference results for a corpus of u32-length-prefixed strings.
//! `idna HOSTS OUT`: host names and what idna makes of them.
mod oracle;
#[allow(warnings)]
mod seg {
    include!(concat!(env!("OUT_DIR"), "/seg_tables_clean.rs"));
}

use icu_properties::props::{CanonicalCombiningClass, DefaultIgnorableCodePoint, GeneralCategory, LineBreak};
use icu_properties::{CodePointMapDataBorrowed, CodePointSetDataBorrowed};
use icu_provider::prelude::*;
use icu_segmenter::provider::{Baked, RuleBreakData, SegmenterBreakLineV1};
use std::fmt::Write as _;
use std::path::Path;
use unicode_properties::{UnicodeEmoji, UnicodeGeneralCategory};
use unicode_script::UnicodeScript;
use unicode_width::UnicodeWidthChar;

const N: u32 = 0x110000;

fn bytes(dir: &Path, name: &str, f: impl Fn(char) -> u8) {
    let v: Vec<u8> = (0..N).map(|c| char::from_u32(c).map_or(0, &f)).collect();
    std::fs::write(dir.join(name), v).unwrap();
}

fn rule_data(dir: &Path, name: &str, d: &RuleBreakData) {
    let v: Vec<u8> = (0..N).map(|c| d.property_table.get32(c)).collect();
    std::fs::write(dir.join(format!("{name}.bin")), v).unwrap();
    let mut s = String::new();
    writeln!(s, "{} {} {} {} {}", d.property_count, d.last_codepoint_property, d.sot_property, d.eot_property, d.complex_property).unwrap();
    use icu_segmenter::provider::BreakState::*;
    for x in d.break_state_table.iter() {
        let b = match x { Break => 253u8, Keep => 255, NoMatch => 254, Intermediate(i) => i + 120, Index(i) => i };
        write!(s, "{b} ").unwrap();
    }
    std::fs::write(dir.join(format!("{name}.txt")), s).unwrap();
}

fn hex(s: impl Iterator<Item = char>) -> String {
    s.map(|c| format!("{:X}", c as u32)).collect::<Vec<_>>().join(" ")
}

fn dump(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    println!("std {:?} bidi {:?} script {:?} seg {:?} norm {:?} gc {:?} width {:?}", char::UNICODE_VERSION, unicode_bidi::UNICODE_VERSION, unicode_script::UNICODE_VERSION, unicode_segmentation::UNICODE_VERSION, unicode_normalization::UNICODE_VERSION, unicode_properties::UNICODE_VERSION, unicode_width::UNICODE_VERSION);
    bytes(dir, "bidi.bin", |c| unicode_bidi::bidi_class(c) as u8);
    let names: Vec<String> = (0..23u8).filter_map(|i| (0..N).filter_map(char::from_u32).find(|&c| unicode_bidi::bidi_class(c) as u8 == i).map(|c| format!("{i} {:?}", unicode_bidi::bidi_class(c)))).collect();
    std::fs::write(dir.join("bidi.txt"), names.join("\n")).unwrap();

    // Scripts: values, names, extensions (only where they differ from the script itself).
    bytes(dir, "script.bin", |c| c.script() as u8);
    let mut s = String::new();
    let mut seen = std::collections::BTreeMap::new();
    for c in (0..N).filter_map(char::from_u32) { seen.insert(c.script() as u8, c.script()); }
    for (i, x) in &seen { writeln!(s, "{i} {} {:?}", x.short_name(), x).unwrap(); }
    std::fs::write(dir.join("script.txt"), s).unwrap();
    let mut s = String::new();
    for c in (0..N).filter_map(char::from_u32) {
        let e = c.script_extension();
        if e != c.script().into() {
            writeln!(s, "{:X} {}", c as u32, e.iter().map(|x| (x as u8).to_string()).collect::<Vec<_>>().join(" ")).unwrap();
        }
    }
    std::fs::write(dir.join("scriptext.txt"), s).unwrap();

    let lb = CodePointMapDataBorrowed::<LineBreak>::new();
    bytes(dir, "lb.bin", |c| lb.get(c).to_icu4c_value() as u8);
    let r: DataResponse<SegmenterBreakLineV1> = Baked.load(Default::default()).unwrap();
    rule_data(dir, "seg", r.payload.get());
    let p = icu_provider_blob::BlobDataProvider::try_new_from_static_blob(typst_assets::icu::ICU_CJ_SEGMENT).unwrap();
    use icu_provider::buf::AsDeserializingBufferProvider;
    let r: DataResponse<SegmenterBreakLineV1> = p.as_deserializing().load(Default::default()).unwrap();
    rule_data(dir, "segcj", r.payload.get());

    bytes(dir, "gcb.bin", |c| seg::grapheme::grapheme_category(c).2 as u8);
    bytes(dir, "wb.bin", |c| seg::word::word_category(c).2 as u8);
    bytes(dir, "segflags.bin", |c| {
        (seg::emoji::emoji_category(c).2 == seg::emoji::EmojiCat::EC_Extended_Pictographic) as u8
            | (seg::derived_property::InCB_Extend(c) as u8) << 1
            | (seg::is_incb_linker(c) as u8) << 2
            | (seg::util::is_alphanumeric(c) as u8) << 3
    });

    bytes(dir, "ccc.bin", unicode_normalization::char::canonical_combining_class);
    let icu_ccc = CodePointMapDataBorrowed::<CanonicalCombiningClass>::new();
    bytes(dir, "icuccc.bin", |c| icu_ccc.get(c).to_icu4c_value());
    bytes(dir, "rbccc.bin", |c| unicode_ccc::get_canonical_combining_class(c) as u8);
    let mut s = String::new();
    let mut firsts = std::collections::BTreeSet::new();
    let mut seconds = std::collections::BTreeSet::new();
    for c in (0..N).filter_map(char::from_u32) {
        let (mut d, mut k) = (vec![], vec![]);
        unicode_normalization::char::decompose_canonical(c, |x| d.push(x));
        unicode_normalization::char::decompose_compatible(c, |x| k.push(x));
        if (0xAC00..0xD7A4).contains(&(c as u32)) { continue }
        if d != [c] {
            writeln!(s, "D {:X} {}", c as u32, hex(d.iter().copied())).unwrap();
        }
        if k != d { writeln!(s, "K {:X} {}", c as u32, hex(k.iter().copied())).unwrap(); }
        // Candidates for primary composites: any decomposition prefix/character.
        if d != [c] {
            firsts.extend(d.iter().copied());
            seconds.extend(d[1..].iter().copied());
            firsts.insert(c);
        }
    }
    for &a in &firsts {
        for &b in &seconds {
            if let Some(r) = unicode_normalization::char::compose(a, b) {
                if !(0xAC00..0xD7A4).contains(&(r as u32)) { writeln!(s, "C {:X} {:X} {:X}", a as u32, b as u32, r as u32).unwrap(); }
            }
        }
    }
    std::fs::write(dir.join("norm.txt"), s).unwrap();

    // Rust std: bit 0 alphabetic, 1 numeric, 2 lowercase, 3 uppercase, 4 whitespace, 5 control, 6 cased, 7 case-ignorable.
    bytes(dir, "std.bin", |c| {
        let fin = |s: String| s.to_lowercase().ends_with('ς');
        let direct = fin(format!("{c}Σ"));
        let after = fin(format!("a{c}Σ"));
        let ignorable = after && !direct;
        c.is_alphabetic() as u8 | (c.is_numeric() as u8) << 1 | (c.is_lowercase() as u8) << 2 | (c.is_uppercase() as u8) << 3
            | (c.is_whitespace() as u8) << 4 | (c.is_control() as u8) << 5 | (direct as u8) << 6 | (ignorable as u8) << 7
    });
    let mut s = String::new();
    for c in (0..N).filter_map(char::from_u32) {
        if !c.to_uppercase().eq([c]) { writeln!(s, "U {:X} {}", c as u32, hex(c.to_uppercase())).unwrap(); }
        if !c.to_lowercase().eq([c]) { writeln!(s, "L {:X} {}", c as u32, hex(c.to_lowercase())).unwrap(); }
    }
    std::fs::write(dir.join("case.txt"), s).unwrap();

    bytes(dir, "math.bin", |c| unicode_math_class::class(c).map_or(0, |m| m as u8 + 1));
    bytes(dir, "gc.bin", |c| c.general_category() as u8);
    let mut seen = std::collections::BTreeMap::new();
    for c in (0..N).filter_map(char::from_u32) { seen.insert(c.general_category() as u8, c.general_category()); }
    std::fs::write(dir.join("gc.txt"), seen.iter().map(|(i, x)| format!("{i} {x:?}")).collect::<Vec<_>>().join("\n")).unwrap();
    let icu_gc = CodePointMapDataBorrowed::<GeneralCategory>::new();
    bytes(dir, "icugc.bin", |c| icu_gc.get(c) as u8);
    let di = CodePointSetDataBorrowed::new::<DefaultIgnorableCodePoint>();
    // bit 0 default ignorable, 1 xid start, 2 xid continue, 3 emoji, 4..5 width (3 = none), 6..7 vertical orientation
    bytes(dir, "misc.bin", |c| {
        use unicode_vo::Orientation::*;
        let vo = match unicode_vo::char_orientation(c) { Upright => 0u8, Rotated => 1, TransformedOrUpright => 2, TransformedOrRotated => 3 };
        di.contains(c) as u8 | (unicode_ident::is_xid_start(c) as u8) << 1 | (unicode_ident::is_xid_continue(c) as u8) << 2
            | (c.is_emoji_char() as u8) << 3 | (c.width().map_or(3, |w| w as u8)) << 4 | vo << 6
    });
    let mut s = String::new();
    for c in (0..N).filter_map(char::from_u32) {
        if let Some(m) = unicode_bidi_mirroring::get_mirrored(c) { writeln!(s, "{:X} {:X}", c as u32, m as u32).unwrap(); }
    }
    std::fs::write(dir.join("mirror.txt"), s).unwrap();
    idna(dir);
}

// The adapter that idna 1.0 uses. uts46.txt: characters that the mapping of UTS 46 changes, with their replacement.
// `M`: other than nfkc(lowercase(nfkc(c))). uts46.bin: bit 0..2 bidi class (as in lib/uni/src/idna.blood), 3..5 joining
// type, 6 mark, 7 virama.
fn idna(dir: &Path) {
    use idna_adapter::*;
    use unicode_normalization::UnicodeNormalization;
    let a = Adapter::new();
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let nfc = icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
    let mut s = String::new();
    for c in (0..N).filter_map(char::from_u32) {
        let v: String = a.map_normalize([c].into_iter()).collect();
        // Characters that stay as they are are valid in punycode too, and no others.
        assert_eq!(a.normalize_validate([c].into_iter()).eq([c]), v.chars().eq([c]));
        let usual: String = [c].into_iter().nfkc().flat_map(char::to_lowercase).collect::<String>().nfkc().collect();
        if !v.chars().eq([c]) || c == '\u{fffd}' || usual != v { writeln!(s, "{} {:X} {}", if usual == v { "U" } else { "M" }, c as u32, hex(v.chars())).unwrap(); }
        // The mapped text can be normalized with the tables of unicode-normalization.
        assert!(nfd.normalize_iter([c].into_iter()).eq([c].into_iter().nfd()));
        assert!([c, '\u{338}', '\u{327}', '\u{301}'].into_iter().nfc().eq(nfc.normalize_iter([c, '\u{338}', '\u{327}', '\u{301}'].into_iter())) || a.is_mark(c));
        // Uts46::is_bidi skips ranges without such characters.
        let b = a.bidi_class(c).to_mask();
        let skipped = c < '\u{590}' || ('\u{900}'..='\u{fb1c}').contains(&c) || ('\u{1f000}'..='\u{3ffff}').contains(&c)
            || ('\u{ff00}'..='\u{107ff}').contains(&c) || ('\u{11000}'..='\u{1e7ff}').contains(&c);
        assert!(!v.chars().eq([c]) || !skipped || !RTL_MASK.intersects(b));
    }
    std::fs::write(dir.join("uts46.txt"), s).unwrap();
    bytes(dir, "uts46.bin", |c| {
        let b = a.bidi_class(c);
        let m = b.to_mask();
        let bidi = if b.is_ltr() { 0u8 } else if b.is_nonspacing_mark() { 1 } else if b.is_european_number() { 2 } else if b.is_arabic_number() { 3 }
            else if RTL_MASK.intersects(m) { 4 } else if MIDDLE_LTR_MASK.intersects(m) { 5 } else { 6 };
        assert_eq!(MIDDLE_LTR_MASK.intersects(m), matches!(bidi, 0 | 1 | 2 | 5));
        assert_eq!(MIDDLE_RTL_MASK.intersects(m), matches!(bidi, 1..=5));
        assert_eq!(FIRST_BC_MASK.intersects(m), matches!(bidi, 0 | 4));
        assert_eq!(LAST_LTR_MASK.intersects(m), matches!(bidi, 0 | 2));
        assert_eq!(LAST_RTL_MASK.intersects(m), matches!(bidi, 2..=4));
        let j = a.joining_type(c);
        let (l, r) = (LEFT_OR_DUAL_JOINING_MASK.intersects(j.to_mask()), RIGHT_OR_DUAL_JOINING_MASK.intersects(j.to_mask()));
        let join = if j.is_transparent() { 4 } else { l as u8 | (r as u8) << 1 };
        assert!(!a.is_virama(c) || a.is_mark(c));
        bidi | join << 3 | (a.is_mark(c) as u8) << 6 | (a.is_virama(c) as u8) << 7
    });
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a[1].as_str() {
        "dump" => dump(Path::new(&a[2])),
        "oracle" => oracle::run(&a[2], &a[3]),
        "idna" => oracle::idna(&a[2], &a[3]),
        _ => panic!("dump DIR | oracle CORPUS OUT | idna HOSTS OUT"),
    }
}
