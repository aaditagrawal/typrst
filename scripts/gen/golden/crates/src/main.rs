// Prints the streams and hashes that the tests of lib/symbols and lib/assets reproduce.
// Copy the directory out of the repository, replace @REF@ in Cargo.toml.in with the reference
// checkout, vendor or replace crates.io, then: cargo run --offline -- [NAME [full]]
use codex::numeral_systems::NamedNumeralSystem as N;
use codex::styling::{to_style, MathStyle, MathVariant};
use codex::{Def, Module, ModifierSet, Symbol};
use lipsum::{MarkovChain, LIBER_PRIMUS, LOREM_IPSUM};
use std::collections::BTreeSet;
use typst_assets::{html, mathml};

struct H(u64, bool);
impl H {
    fn new() -> H { H(0xcbf29ce484222325, std::env::args().nth(1).is_some()) }
    fn put(&mut self, s: &str) {
        if self.1 { print!("{s}"); }
        for b in s.bytes() { self.0 = (self.0 ^ b as u64).wrapping_mul(0x100000001b3); }
    }
    fn end(self, name: &str) { eprintln!("{name} {}", self.0); }
}

// `golden NAME full` prints larger streams than the ones that lib/symbols tests.
fn full() -> bool { std::env::args().nth(2).is_some() }

fn module(h: &mut H, path: &str, m: Module) {
    for (name, b) in m.iter() {
        h.put(&format!("{path}{name}|{}\n", b.deprecation.unwrap_or("")));
        match b.def {
            Def::Module(m) => module(h, &format!("{path}{name}."), m),
            Def::Symbol(s) => symbol(h, s),
        }
    }
}
fn symbol(h: &mut H, s: Symbol) {
    for (m, v, d) in s.variants() { h.put(&format!(" {}|{v}|{}\n", m.as_str(), d.unwrap_or(""))); }
    let ms: Vec<&str> = s.modifiers().collect();
    let mut q = vec![String::new()];
    for (i, a) in ms.iter().enumerate() { q.push(a.to_string()); for (k, b) in ms.iter().enumerate() { if i != k && (full() || i == k + 1 || i + 2 == k) { q.push(format!("{a}.{b}")); } } }
    for m in q {
        match s.get(ModifierSet::from_raw_dotted(m.as_str())) {
            Some((v, d)) => h.put(&format!(" ?{m}={v}|{}\n", d.unwrap_or(""))),
            None => h.put(&format!(" ?{m}\n")),
        }
    }
}

const STYLES: [MathStyle; 25] = { use MathStyle::*; [Plain, Bold, Italic, BoldItalic, Script, BoldScript, Fraktur, BoldFraktur, SansSerif,
    SansSerifBold, SansSerifItalic, SansSerifBoldItalic, Monospace, Isolated, Initial, Tailed, Stretched, Looped, DoubleStruck,
    DoubleStruckItalic, Chancery, BoldChancery, Roundhand, BoldRoundhand, Hebrew] };
const VARIANTS: [Option<MathVariant>; 8] = { use MathVariant::*; [None, Some(Plain), Some(Fraktur), Some(SansSerif), Some(Monospace),
    Some(DoubleStruck), Some(Chancery), Some(Roundhand)] };

fn additive(n: &str) -> bool { matches!(n, "symbol" | "Roman" | "roman" | "armenian" | "Armenian" | "greek" | "Greek" | "hebrew") }

fn lorem(chain: &MarkovChain<'static>, n: usize) -> String {
    if n == 0 { return String::new(); }
    let mut iter = chain.iter_from(("Lorem", "ipsum"));
    const PUNCTUATION: [char; 3] = ['.', '!', '?'];
    let mut sentence = String::new();
    let mut word_count = 0;
    let mut needs_cap = false;
    while word_count < n {
        let Some(word) = iter.next() else { break };
        if word_count > 0 { sentence.push(' '); }
        if word == "--" { sentence.push('\u{2013}'); continue; }
        if needs_cap {
            if let Some(c) = word.chars().next() { sentence.extend(c.to_uppercase()); sentence.push_str(&word[c.len_utf8()..]); }
        } else { sentence.push_str(word); }
        needs_cap = sentence.ends_with(PUNCTUATION);
        word_count += 1;
    }
    if !sentence.ends_with(PUNCTUATION) {
        let idx = sentence.trim_end_matches(|c: char| c.is_ascii_punctuation()).len();
        sentence.truncate(idx);
        sentence.push('.');
    }
    sentence
}

fn ty(t: &html::Type) -> String {
    use html::Type::*;
    let c = match t {
        Strings(a, b) => return format!("S{a},{b}"),
        Union(l) => return format!("U({})", l.iter().map(|t| ty(t)).collect::<Vec<_>>().join(" ")),
        List(t, c, b) => return format!("L{}{}{}", *c as u32, if *b { "s" } else { "-" }, ty(t)),
        t => format!("{t:?}"),
    };
    c
}

fn main() {
    let only = std::env::args().nth(1).unwrap_or_default();
    let want = |s: &str| only.is_empty() || only == s;
    if want("sym") { let mut h = H::new(); module(&mut h, "", codex::ROOT); h.end("SYM"); }
    if want("style") {
        let mut h = H::new();
        for c in (0..0x3000u32).chain(0x1ee00..0x1ef00).filter_map(char::from_u32) {
            for s in STYLES { let t: String = to_style(c, s).collect(); h.put(&t); }
            h.put("\n");
        }
        h.end("STYLE");
        let mut h = H::new();
        for c in (0..0x3000u32).filter_map(char::from_u32) {
            for v in VARIANTS { for b in [false, true] { for i in [None, Some(false), Some(true)] {
                let s = MathStyle::select(c, v, b, i);
                let k = STYLES.iter().position(|x| *x == s).unwrap();
                h.put(&((b'a' + k as u8) as char).to_string());
            } } }
            h.put("\n");
        }
        h.end("SELECT");
    }
    if want("num") {
        let mut h = H::new();
        for s in N::iter() {
            h.put(&format!("{}|{}\n", s.name(), s.shorthand().unwrap_or("")));
            for n in (0..if full() { 3000 } else { 330u64 }).chain([9999, 10000, 10001, 99999, 100000, 123456, 1000000, 1002003, 9999999, 20003000, 100000000, 123456789, 100010001000]) {
                if n > 3000 && s.name() == "symbol" || n > 100000 && additive(s.name()) { continue; }
                let r = match s.system().represent(n) { Ok(r) => r.to_string(), Err(e) => format!("{e:?}") };
                h.put(&r); h.put("\n");
            }
            if !additive(s.name()) {
                for n in [1u64 << 40, u32::MAX as u64, 10_000_000_000_000_000, 100_000_000_000_000_007, u64::MAX / 50] {
                    let r = match s.system().represent(n) { Ok(r) => r.to_string(), Err(e) => format!("{e:?}") };
                    h.put(&r); h.put("\n");
                }
            }
        }
        h.end("NUM");
    }
    if want("lorem") {
        let mut chain = MarkovChain::new();
        chain.learn(LOREM_IPSUM);
        chain.learn(LIBER_PRIMUS);
        let mut h = H::new();
        for n in (0..if full() { 600 } else { 100 }).chain([1000, 5000, if full() { 50000 } else { 10000 }]) { h.put(&lorem(&chain, n)); h.put("\n"); }
        h.end("LOREM");
    }
    if want("html") {
        let mut h = H::new();
        for e in html::ELEMS {
            h.put(&format!("{}|{}\n", e.name, e.docs));
            for a in e.attributes() { h.put(&format!(" {}", a.name)); }
            for a in html::ATTRS { if let Some(i) = e.get_attr(a.name) { h.put(&format!(" {}={}", a.name, html::ATTRS.iter().position(|x| x == i).unwrap())); } }
            h.put("\n");
        }
        for a in html::ATTRS { h.put(&format!("{}|{}|{}\n", a.name, a.docs, ty(&a.ty))); }
        for (a, b) in html::ATTR_STRINGS { h.put(&format!("{a}|{b}\n")); }
        h.end("HTML");
    }
    if want("mathml") {
        let mut h = H::new();
        let mut texts: Vec<String> = (0..0xD800u32).chain([0x1EEF0, 0x1EEF1, 0x10437, 0x1D11E]).filter_map(char::from_u32).map(|c| c.to_string()).collect();
        for a in 33u8..127 { for b in 33u8..127 { texts.push(format!("{}{}", a as char, b as char)); } }
        for t in ["", "abc", "/\u{338}", "=\u{20d2}", "\u{221a}\u{338}", "->\u{338}"] { texts.push(t.into()); }
        for t in &texts {
            let mut line = String::new();
            for f in [mathml::Form::Infix, mathml::Form::Prefix, mathml::Form::Postfix] { for e in [false, true] {
                let o = mathml::OperatorInfo::of(t, f, e);
                line += &format!("{}{:.4},{:.4},{};", match o.form { None => 'n', Some(mathml::Form::Infix) => 'i', Some(mathml::Form::Prefix) => 'p', Some(mathml::Form::Postfix) => 'q' }, o.lspace, o.rspace, o.properties.bits());
            } }
            let mut b = String::new();
            b += if mathml::is_fence(t) { "F" } else { "-" };
            b += if mathml::is_separator(t) { "S" } else { "-" };
            b += if mathml::will_auto_transform(t) { "A" } else { "-" };
            if let Ok(c) = t.parse::<char>() { b += if mathml::is_stretch_axis_inline(c) { "I" } else { "-" }; }
            h.put(&line); h.put(&b); h.put("\n");
        }
        h.end("MATHML");
    }
    let _ = BTreeSet::<u8>::new();
}
