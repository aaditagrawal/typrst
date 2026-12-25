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
