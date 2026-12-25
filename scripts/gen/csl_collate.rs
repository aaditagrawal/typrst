// Dumps ICU4X 2.2 collation data for scripts/gen/csl_collate.py: which data every locale resolves to, and that data.
// Build as a binary of a crate depending on icu_collator, icu_provider and icu_locale_core; run with one argument, the output file.
use icu_collator::provider::*;
use icu_locale_core::{subtags::*, DataLocale};
use icu_provider::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;

fn load<M: DataMarker>(l: &DataLocale) -> DataPayload<M> where Baked: DataProvider<M> {
    let mut metadata = DataRequestMetadata::default();
    metadata.silent = true;
    DataProvider::<M>::load(&Baked, DataRequest { id: DataIdentifierBorrowed::for_locale(l), metadata }).unwrap().payload
}
fn put32(o: &mut Vec<u8>, v: u32) { o.extend(v.to_le_bytes()) }
fn data(d: &CollationData) -> Vec<u8> {
    let mut o = vec![];
    let high = d.trie.get32(0x10ffff);
    let mut end = 0x110000u32;
    while end > 0 && d.trie.get32(end - 1) == high { end -= 1 }
    put32(&mut o, end); put32(&mut o, high);
    for n in [d.ces.len(), d.ce32s.len(), d.contexts.len()] { put32(&mut o, n as u32) }
    for c in 0..end { put32(&mut o, d.trie.get32(c)) }
    for x in d.ces.iter() { o.extend(x.to_le_bytes()) }
    for x in d.ce32s.iter() { o.extend(x.to_le_bytes()) }
    for x in d.contexts.iter() { o.extend(x.to_le_bytes()) }
    o
}
type Key = (u32, usize, usize, usize);
fn main() {
    let az: Vec<char> = ('a'..='z').collect();
    let mut langs = vec![];
    for a in &az { for b in &az { langs.push(format!("{a}{b}")); for c in &az { langs.push(format!("{a}{b}{c}")) } } }
    let mut regions = vec![];
    for a in 'A'..='Z' { for b in 'A'..='Z' { regions.push(format!("{a}{b}")) } }
    let scripts = ["Latn", "Cyrl", "Arab", "Hans", "Hant", "Hani", "Deva", "Adlm", "Grek", "Hebr", "Beng", "Geor", "Armn", "Jpan", "Kore", "Thai"];
    let mut ids: HashMap<Key, usize> = HashMap::new();
    let mut sets: Vec<(Key, DataLocale)> = vec![];
    let mut id = |lang: &str, script: Option<&str>, region: Option<&str>| -> usize {
        let l = DataLocale::from(icu_locale_core::LanguageIdentifier {
            language: lang.parse::<Language>().unwrap(), script: script.map(|s| s.parse::<Script>().unwrap()),
            region: region.map(|s| s.parse::<Region>().unwrap()), variants: Default::default() });
        let m = load::<CollationMetadataV1>(&l).get().bits;
        let t = if m & 8 != 0 { load::<CollationTailoringV1>(&l).get_static().unwrap() as *const _ as usize } else { 0 };
        let r = if m & 32 != 0 { load::<CollationReorderingV1>(&l).get_static().unwrap() as *const _ as usize } else { 0 };
        let d = if m & 16 != 0 { load::<CollationDiacriticsV1>(&l).get_static().unwrap() as *const _ as usize } else { 0 };
        let k = (m, t, r, d);
        *ids.entry(k).or_insert_with(|| { sets.push((k, l)); sets.len() - 1 })
    };
    let mut map: BTreeMap<String, usize> = BTreeMap::new();
    assert_eq!(id("und", None, None), 0);
    for l in &langs {
        let own = id(l, None, None);
        if own != 0 { map.insert(l.clone(), own); }
        for r in &regions { let k = id(l, None, Some(r)); if k != own { map.insert(format!("{l}-{r}"), k); } }
        for s in scripts { let k = id(l, Some(s), None); if k != own { map.insert(format!("{l}-{s}"), k); } }
    }
    let mut o = vec![];
    let mut blob = |tag: &str, b: &[u8]| { writeln!(o, "{tag} {}", b.len()).unwrap(); o.extend(b); o.push(b'\n'); };
    blob("map", map.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ").as_bytes());
    blob("root", &data(Baked::SINGLETON_COLLATION_ROOT_V1));
    let sec = |d: &CollationDiacritics| -> Vec<u8> { d.secondaries.iter().flat_map(|x| x.to_le_bytes()).collect() };
    blob("diacritics", &sec(load::<CollationDiacriticsV1>(&Default::default()).get()));
    blob("jamo", &Baked::SINGLETON_COLLATION_JAMO_V1.ce32s.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>());
    blob("last", &Baked::SINGLETON_COLLATION_SPECIAL_PRIMARIES_V1.last_primaries.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>());
    for (i, ((bits, t, r, d), l)) in sets.iter().enumerate() {
        blob(&format!("set{i}"), format!("{bits} {t} {r} {d} {}", l.to_string()).as_bytes());
        if *t != 0 { blob("tailoring", &data(load::<CollationTailoringV1>(l).get())); }
        if *r != 0 {
            let p = load::<CollationReorderingV1>(l); let p = p.get();
            let mut b = p.min_high_no_reorder.to_le_bytes().to_vec();
            b.extend(p.reorder_table.iter());
            for x in p.reorder_ranges.iter() { b.extend(x.to_le_bytes()) }
            blob("reordering", &b);
        }
        if *d != 0 { blob("diacritics", &sec(load::<CollationDiacriticsV1>(l).get())); }
    }
    std::fs::write(std::env::args().nth(1).unwrap(), o).unwrap();
    println!("{} sets, {} map entries", sets.len(), map.len());
}
