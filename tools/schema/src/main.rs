use serde_json::{json, Value as J};
use std::collections::BTreeSet;
use typst::foundations::*;
use typst::{Library, LibraryExt, Feature};
fn cast(c: &CastInfo) -> J { match c {
  CastInfo::Any => json!("any"),
  CastInfo::Value(v, _) => json!({"value": v.repr().as_str()}),
  CastInfo::Type(t) => json!({"type": t.short_name()}),
  CastInfo::Union(v) => J::Array(v.iter().map(cast).collect()),
}}
fn param(p: &NativeParamInfo) -> J { json!({"name": p.name, "input": cast(&p.input), "default": p.default.map(|f| f().repr().to_string()),
  "positional": p.positional, "named": p.named, "variadic": p.variadic, "required": p.required, "settable": p.settable, "def": p.def_site.map(|d| format!("{d:?}"))}) }
struct D { funcs: Vec<J>, types: Vec<J>, elems: Vec<J>, seen: BTreeSet<String> }
impl D {
  fn val(&mut self, path: &str, v: &Value) -> J { match v {
    Value::Func(f) => { self.func(path, f); json!({"func": f.name(), "elem": f.to_element().is_some()}) }
    Value::Type(t) => { self.ty(t); json!({"type": t.short_name()}) }
    Value::Module(m) => { let s = self.scope(&format!("{path}."), m.scope()); json!({"module": m.name().map(|s| s.to_string()), "scope": s}) }
    Value::Symbol(_) => json!({"symbol": v.repr().as_str()}),
    v => json!({"value": v.repr().as_str(), "ty": v.ty().short_name()}),
  }}
  fn scope(&mut self, path: &str, s: &Scope) -> J {
    let mut out = vec![];
    for (n, b) in s.iter() {
      if path == "sym." || path.contains(".sym.") || path.contains("emoji.") { continue }
      let v = self.val(&format!("{path}{n}"), b.read());
      out.push(json!({"name": n.as_str(), "v": v, "deprecated": b.deprecation().map(|d| json!([d.message(), d.until()])), "category": b.category().map(|c| c.name())}));
    }
    J::Array(out)
  }
  fn func(&mut self, path: &str, f: &Func) {
    if let Some(e) = f.to_element() { self.elem(e); return }
    if !self.seen.insert(format!("f:{path}")) { return }
    let ps: Vec<J> = f.params().map(|p| param(p.to_native().unwrap())).collect();
    let scope = f.scope().map(|s| self.scope(&format!("{path}."), s));
    self.funcs.push(json!({"path": path, "def": f.def_site().map(|d| format!("{d:?}")), "name": f.name(), "title": f.title(), "contextual": f.contextual(), "params": ps, "returns": f.returns().map(cast), "scope": scope}));
  }
  fn ty(&mut self, t: &Type) {
    if !self.seen.insert(format!("t:{}", t.short_name())) { return }
    let scope = self.scope(&format!("{}.", t.short_name()), t.scope());
    let ctor = t.constructor().ok().map(|f| { self.func(&format!("{}.construct", t.short_name()), &f); true });
    self.types.push(json!({"name": t.short_name(), "long": t.long_name(), "title": t.title(), "scope": scope, "ctor": ctor}));
  }
  fn elem(&mut self, e: Element) {
    if !self.seen.insert(format!("e:{:?}", e.def_site())) { return }
    let scope = self.scope(&format!("{}.", e.name()), e.scope());
    let ps: Vec<J> = e.params().iter().map(param).collect();
    self.elems.push(json!({"name": e.name(), "def": format!("{:?}", e.def_site()), "title": e.title(), "scope": scope, "params": ps}));
  }
}
fn main() {
  let lib = Library::builder().with_features([Feature::Html, Feature::Bundle, Feature::A11yExtras].into_iter().collect()).build();
  let mut d = D { funcs: vec![], types: vec![], elems: vec![], seen: Default::default() };
  let g = d.scope("", lib.global.scope()); let m = d.scope("math.", lib.math.scope());
  println!("{}", serde_json::to_string_pretty(&json!({"global": g, "math": m, "std": lib.std.read().repr().as_str(), "funcs": d.funcs, "types": d.types, "elems": d.elems})).unwrap());
}
