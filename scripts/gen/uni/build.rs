fn main() {
    // Path of the vendored unicode-segmentation tables (its categories are not public API).
    println!("cargo:rerun-if-env-changed=UNI_VENDOR");
    let v = std::env::var("UNI_VENDOR").expect("UNI_VENDOR = directory with vendored crates");
    let out = std::env::var("OUT_DIR").unwrap();
    let t = std::fs::read_to_string(format!("{v}/unicode-segmentation/src/tables.rs")).unwrap();
    // Inner attributes are not allowed in an include.
    let t: String = t.lines().filter(|l| !l.starts_with("#![")).map(|l| format!("{l}\n")).collect();
    std::fs::write(format!("{out}/seg_tables_clean.rs"), t).unwrap();
}
