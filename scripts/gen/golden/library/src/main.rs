// Prints the streams and hashes that the tests of lib/symbols and lib/assets reproduce.
// Copy the directory out of the repository, replace @REF@ in Cargo.toml.in with the reference
// checkout, vendor or replace crates.io, then: cargo run --offline -- [NAME [full]]
use typst_library::foundations::*;
use typst_library::text::*;
use typst_library::visualize::Color;
use typst_library::layout::Paper;
use std::str::FromStr;
struct H(u64, bool);
impl H {
    fn new() -> H { H(0xcbf29ce484222325, std::env::args().nth(1).is_some()) }
    fn put(&mut self, s: &str) {
        if self.1 { print!("{s}"); }
        for b in s.bytes() { self.0 = (self.0 ^ b as u64).wrapping_mul(0x100000001b3); }
    }
    fn end(self, name: &str) { eprintln!("{name} {}", self.0); }
}
fn main() {
    let only = std::env::args().nth(1).unwrap_or_default();
    let want = |s: &str| only.is_empty() || only == s;
    if only == "fonts" {
        // family|style|weight|stretch|flags|axes|coverage runs
        for f in std::env::args().skip(2) {
            let data = std::fs::read(&f).unwrap();
            for i in FontInfo::iter(&data) {
                let cov: Vec<u32> = serde_json::from_value(serde_json::to_value(&i.coverage).unwrap()).unwrap();
                println!("{}|{:?}|{}|{}|{}|{}|{:?}", i.family, i.variant.style, i.variant.weight.to_number(),
                    serde_json::to_string(&i.variant.stretch).unwrap(), i.flags.bits(), i.axes.len(), cov);
            }
        }
        return;
    }
    let langs: Vec<String> = { let mut v = vec![]; for a in 'a'..='z' { for b in 'a'..='z' { v.push(format!("{a}{b}")); } }
        for l in ["alt", "ast", "bua", "ckb", "dsb", "fil", "fur", "grc", "hsb", "isv", "kmr", "pms", "xxx"] { v.push(l.into()); } v };
    let regions = ["", "CA", "PT", "TW", "CH", "LI", "ES", "US", "MX", "AT", "CN"];
    if want("lang") {
        let mut h = H::new();
        for l in &langs { for r in regions {
            let (la, re) = (Lang::from_str(l).unwrap(), if r.is_empty() { None } else { Some(Region::from_str(r).unwrap()) });
            for k in ["figure", "table", "equation", "bibliography", "heading", "outline", "raw", "page", "footnote", "email", "telephone"] {
                h.put(localized_str(la, re, k)); h.put("|");
            }
            h.put(if la.dir() == typst_library::layout::Dir::RTL { "R" } else { "L" });
            for alt in [false, true] {
                let q = SmartQuotes::get(&Smart::Auto, la, re, alt);
                h.put(&format!("{}{}{}{}|", q.single_open, q.single_close, q.double_open, q.double_close));
            }
            h.put("\n");
        } }
        h.end("LANG");
    }
    if want("color") {
        let mut h = H::new();
        let m = (Color::MAP)();
        for (n, b) in m.scope().iter() {
            h.put(&format!("{n}"));
            for v in b.read().clone().cast::<Array>().unwrap().iter() { h.put(&format!(" {}", v.clone().cast::<Color>().unwrap().to_hex())); }
            h.put("\n");
        }
        h.end("COLORMAP");
        for (n, c) in [("black", Color::BLACK), ("gray", Color::GRAY), ("navy", Color::NAVY), ("eastern", Color::EASTERN), ("lime", Color::LIME)] { println!("{n} {}", c.to_hex()); }
    }
    if want("paper") {
        for n in ["a4", "us-letter", "iso-b5", "presentation-16-9"] { let p = Paper::from_str(n).unwrap(); println!("{n} {:?} {:?}", p.width(), p.height()); }
    }
}
