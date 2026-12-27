//! One line per string and result kind; `compare/src/main.blood` prints the same from `uni`.
use hypher::Lang;
use icu_segmenter::options::LineBreakOptions;
use icu_segmenter::LineSegmenter;
use std::fmt::Write;
use unicode_bidi::{BidiInfo, Level};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

const LANGS: &str = "afsqbebgcahrcsdanlenetfifrkadeelhuisitkulaltmnnoplptrusrskslessvtrtkuk";

fn hash(h: &mut u64, b: &[u8]) {
    for &x in b {
        *h = (*h ^ x as u64).wrapping_mul(0x100000001b3);
    }
}

fn text(o: &mut String, tag: &str, i: usize, s: &str) {
    let mut h = 0xcbf29ce484222325;
    hash(&mut h, s.as_bytes());
    writeln!(o, "{tag} {i} {} {h}", s.len()).unwrap();
}

fn list(o: &mut String, tag: &str, i: usize, it: impl Iterator<Item = usize>) {
    write!(o, "{tag} {i}").unwrap();
    for x in it { write!(o, " {x}").unwrap(); }
    o.push('\n');
}

pub fn run(corpus: &str, out: &str) {
    let data = std::fs::read(corpus).unwrap();
    let blob = typst_assets::icu::ICU_CJ_SEGMENT;
    let p = icu_provider_blob::BlobDataProvider::try_new_from_static_blob(blob).unwrap();
    let cj = LineSegmenter::try_new_for_non_complex_scripts_with_buffer_provider(&p, LineBreakOptions::default()).unwrap();
    let seg = LineSegmenter::new_lstm(LineBreakOptions::default());
    let langs: Vec<Lang> = LANGS.as_bytes().chunks(2).map(|c| Lang::from_iso([c[0], c[1]]).unwrap()).collect();
    let mut o = String::new();
    let (mut at, mut i) = (0, 0);
    while at < data.len() {
        let n = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let s = std::str::from_utf8(&data[at + 4..at + 4 + n]).unwrap();
        at += 4 + n;
        for base in [None, Some(Level::ltr()), Some(Level::rtl())] {
            let b = BidiInfo::new(s, base);
            let mut h = 0xcbf29ce484222325;
            hash(&mut h, &b.levels.iter().map(|l| l.number()).collect::<Vec<_>>());
            write!(o, "bidi {i} {h}").unwrap();
            for p in &b.paragraphs {
                write!(o, " p{} {} {}", p.range.start, p.range.end, p.level.number()).unwrap();
                // The whole paragraph and the line in its middle.
                let mid = |k: usize| (p.range.start + p.range.len() * k / 3..).find(|&x| s.is_char_boundary(x)).unwrap();
                for line in [p.range.clone(), mid(1)..mid(2)] {
                    if line.is_empty() { continue }
                    let (l, runs) = b.visual_runs(p, line);
                    for r in runs { write!(o, " {}-{}{}", r.start, r.end, if l[r.start].is_rtl() { "r" } else { "l" }).unwrap(); }
                }
            }
            o.push('\n');
        }
        list(&mut o, "line", i, seg.segment_str(s));
        list(&mut o, "cj", i, cj.as_borrowed().segment_str(s));
        list(&mut o, "gr", i, s.grapheme_indices(true).map(|x| x.0 + x.1.len()));
        list(&mut o, "word", i, s.split_word_bound_indices().map(|x| x.0 + x.1.len()));
        list(&mut o, "uw", i, s.unicode_word_indices().map(|x| x.0));
        text(&mut o, "nfc", i, &s.nfc().collect::<String>());
        text(&mut o, "nfd", i, &s.nfd().collect::<String>());
        text(&mut o, "nfkc", i, &s.nfkc().collect::<String>());
        text(&mut o, "nfkd", i, &s.nfkd().collect::<String>());
        text(&mut o, "lower", i, &s.to_lowercase());
        text(&mut o, "upper", i, &s.to_uppercase());
        for w in s.split_word_bounds() {
            if w.is_empty() || !w.chars().all(char::is_alphabetic) { continue }
            write!(o, "hy {i}").unwrap();
            for &l in &langs {
                let mut h = 0u64;
                let mut p = 0;
                for x in hypher::hyphenate(w, l) { p += x.len(); h = h.wrapping_mul(31).wrapping_add(p as u64); }
                write!(o, " {h}").unwrap();
            }
            o.push('\n');
        }
        i += 1;
    }
    println!("{i} strings, {} result lines", o.lines().count());
    std::fs::write(out, o).unwrap();
}

/// `idna HOSTS OUT`: writes host names, one per line, and what idna makes of them (`!` for an error).
pub fn idna(hosts: &str, out: &str) {
    let chars: Vec<char> = (0x80..0x110000).filter_map(char::from_u32).collect();
    let a = idna_adapter::Adapter::new();
    let valid: Vec<char> = chars.iter().copied().filter(|&c| a.normalize_validate([c].into_iter()).eq([c])).collect();
    let mut kinds: std::collections::BTreeMap<_, Vec<char>> = Default::default();
    for &c in &valid {
        let g = (0..23).find(|i| [idna_adapter::RTL_MASK, idna_adapter::FIRST_BC_MASK, idna_adapter::LAST_LTR_MASK, idna_adapter::LAST_RTL_MASK, idna_adapter::MIDDLE_LTR_MASK].get(*i).is_some_and(|m| m.intersects(a.bidi_class(c).to_mask())));
        let j = a.joining_type(c);
        kinds.entry((g, a.bidi_class(c).is_arabic_number(), a.bidi_class(c).is_european_number(), a.is_mark(c), a.is_virama(c), j.is_transparent(), j.to_mask().intersects(idna_adapter::LEFT_OR_DUAL_JOINING_MASK), j.to_mask().intersects(idna_adapter::RIGHT_OR_DUAL_JOINING_MASK))).or_default().push(c);
    }
    let kinds: Vec<Vec<char>> = kinds.into_values().collect();
    let mut seed = 1u64;
    let mut rnd = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n };
    let mut list: Vec<String> = vec![];
    for &c in &chars { if c < '\u{33500}' || ('\u{e0000}'..'\u{e0200}').contains(&c) || c as u32 % 97 == 0 { list.push(format!("{c}")); list.push(format!("a{c}b")) } }
    let ascii: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCXYZ0123456789--..-_%+! ".chars().collect();
    for _ in 0..600000 {
        let mut s = String::new();
        for _ in 0..rnd(9) + 1 {
            match rnd(16) {
                0..4 => s.push(ascii[rnd(ascii.len())]),
                4 => s.push(chars[rnd(chars.len())]),
                5 => s.push(['.', '\u{3002}', '\u{ff0e}', '\u{200c}', '\u{200d}', '\u{ad}'][rnd(6)]),
                6 => s.push_str(["xn--", "XN--", "xn-", "\u{ff58}n--", "\u{327}", "e\u{301}", "\u{1100}\u{1161}", "\u{94d}\u{200d}"][rnd(8)]),
                _ => { let k = &kinds[rnd(kinds.len())]; s.push(k[rnd(k.len())]) }
            }
        }
        // Some as punycode, with a damaged one now and then.
        if rnd(3) == 0 {
            s = s.split('.').map(|l| { let mut p = idna::punycode::encode_str(l).unwrap_or_default(); if rnd(8) == 0 { p.push(ascii[rnd(36)]) } format!("xn--{p}") }).collect::<Vec<_>>().join(".");
        }
        list.push(s);
    }
    let o: String = list.iter().map(|s| format!("{}\n", idna::domain_to_ascii_cow(s.as_bytes(), idna::AsciiDenyList::URL).map_or("!".into(), |x| x.into_owned()))).collect();
    println!("{} hosts, {} valid", list.len(), o.lines().filter(|l| *l != "!").count());
    std::fs::write(hosts, list.join("\n") + "\n").unwrap();
    std::fs::write(out, o).unwrap();
}
