# The `ty` engine

`engine/` (namespace `ty`) is a port of Typst 0.15.1: `syn` tree → eval → content → realize → layout → export.
Every file names the Rust file it ports. This page is the contract between the areas; the code follows it exactly.

## State

There is one `mut w: World`. Everything lives in its arenas and is addressed by small Copy handles. Layout results stay until the next
compilation. What evaluation leaves behind is freed when a function returns, between the turns of a loop, and between the items of functions
like `map` (`core/reclaim.blood`): everything made since then that nothing refers to, through arrays, content, styles, functions and so on.
- Whatever keeps a value or the number of one outside of `World.sweep_roots`, for example in the state of an area, has to change
  `World.arena_other` or increase `w.x.memo.pins`. Otherwise the value is freed too early.
- A new kind of value that contains others has to be followed in `World.sweep_items` and, if it can hold a `Str`, in `World.sweep_fix`.
- A native function that calls a function for many items calls `w.item_over(mut m, mut out)` after each one. Everything it still needs that was
  made since `w.item_mark()` must be in `out`.
- Nothing is freed around a layout, an introspection or an import, because their results are kept.

- **Read first, then write.** A view (`w.s(x)`, `w.items(a)`, `w.fr(f)`) blocks mutation of `w`. Copy the small thing out
  (`w.aget(a, i)`, `w.node(c)`, `w.owned(s)`) and then call the mutating function.
- `Value` is Copy (at most 32 bytes). `Str` is a slice of `w.text`; `Sym` is an interned name (`K_FOO` constants are generated for every
  `K_…` you mention in code: just use `K_TOP_LEFT` and rerun the generator).
- Arrays and dicts have value semantics by convention: **never mutate an array or dict you did not just create.**
  Build with `w.arr(vec)`, `w.dict_new()` + `w.dict_put(..)`.
- Content nodes are immutable. `w.elem(E_X, span, [fv(X_FIELD, v), ..])` with fields sorted by id (= declaration order; ids are in the
  constant's `i`), `w.with_field(c, X_FIELD, v)` returns a new node. Content { i: 0 } (`EMPTY`) is the empty sequence.
- Frames are uniquely owned and mutated in place (`core/frame.blood`); `w.frame_clone` where Rust clones and then mutates.
- `region` is a Blood keyword: call it `reg`.
- Every area has its own state struct `World.x.<area>` in `<area>/state.blood`.
  Shared arenas and helpers go into `core/`; keep it small.

## Errors

Functions that can fail are `fails { Err }`; the diagnostic itself is in `w.errs`.
- `bail!(span, "…")` → `return w.bail(span, "…")?`; with hint `w.hinted(span, msg, hint)?`; string errors without span (`StrResult`) →
  `w.err("…")?`. The caller of a native function adds the call span to spanless errors, as `.at(span)` does in Rust.
- `.at(span)` around a sub-call: `let mark = w.errs.len(); try { f(mut w)? } catch { Err { .. } => w.at(mark, span)? }`.
- `engine.delay(r)`: `catch { Err { .. } => { w.delay(mark); default } }`. Warnings: `w.warn(span, msg)`, `w.warn_hint(span, msg, hint)`.
- Copy messages and hints **verbatim** from Rust; the test suite compares them.

## Generated tables (`engine/src/gen`, by `scripts/gen/schema.py`)

`E_HEADING` element ids, `HEADING_LEVEL` field refs (`Fld`), `F_…` native function ids, `T_…` types, `K_…` names, `C_…` casts. Elements and fields
come from the Rust `#[elem]` structs, functions from `#[func]`. After adding any function the tables dispatch to, run
`scripts/gen/run.sh` (takes 1 s, atomic, safe to run concurrently). `engine/src/gen/todo.txt` lists what is still missing.

You implement a table entry by defining a function with the right name anywhere in `engine/src`:

| Name | Signature | Rust |
|---|---|---|
| `f_<path>` e.g. `f_str_split`, `f_calc_pow`, `f_int_construct` | `(mut w: World, cx: Ctx, a: Args, b: u64) -> Value needs { Io } fails { Err }` | `#[func]` |
| `cl_<leaf>` e.g. `cl_numbering` | `(mut w: World, v: Value, c: u16) -> Value fails { Err }` | `cast!`/`FromValue`. On mismatch: `return w.mismatch(v, c)?` |
| `cs_<leaf>` | `(w: World, v: Value) -> bool` | custom `Reflect::castable` only |
| `fo_<leaf>` | `(mut w: World, inner: Value, outer: Value) -> Value` | custom `Fold` |
| `pf_<elem>_<field>` | `(mut w: World, a: Args) -> Option<Value> needs { Io } fails { Err }` | `#[parse(..)]`. State shared between fields of one element: `w.scratch` |
| `construct_<elem>` | `(mut w: World, a: Args) -> Content needs { Io } fails { Err }` | hand-written `Construct` |
| `synthesize_<elem>` | `(mut w: World, c: Content, st: Chain) -> Content needs { Io } fails { Err }` | `Synthesize` (returns the updated node) |
| `show_set_<elem>` | `(mut w: World, c: Content, st: Chain) -> Styles needs { Io } fails { Err }` | `ShowSet` |
| `show_<elem>` | `(mut w: World, c: Content, st: Chain) -> Content needs { Io } fails { Err }` | paged rules (typst-layout/src/rules.rs) |
| `html_show_<elem>` | same | typst-html/src/rules.rs |
| `plain_text_<elem>` | `(mut w: World, c: Content, mut out: str)` | `PlainText` |
| `repr_<elem>` | `(mut w: World, c: Content) -> str` | `Repr` |

Native functions read parameters by position in declaration order: `w.stack[b + i]` (canonical value after the cast; `.Unset` if an optional
parameter without a simple default was not given), span `w.spans[b + i]`. For methods, parameter 0 is `self`. Copy all parameters you need into locals at the start: nested calls
push more. `external` parameters are `.Unset`; parse them yourself from `a`. A function taking `&mut Args` reads the rest from `a` (`w.args_eat`,
`w.arg_named(a, K_X, C_…)`, `w.args_take(a)`). Leftover arguments are reported by the caller. Positional spans of variadics: `w.args_items(a)[i].vspan`.

## Canonical field values

Elements store the result of the cast, users see `w.expose(v)`. Read a field with `w.field(c, X_FIELD, st)` (own value, style chain, folding,
default) and a style with `w.prop(st, X_FIELD)`. Absolute lengths are raw units everywhere (`PT` = 127, see `core/geom`), as in Typst's `Abs`. Conventions by Rust type:

| Rust | Value |
|---|---|
| `Option<T>`, `Smart<T>` | `.None` / `.Auto` or T |
| `Option<Option<T>>` within `Sides`/`Corners` | `.Unset` (not given), `.None`, T |
| bool, integers, f64, Ratio, Angle, Length, Fr | `.Bool .Int .Float .Ratio .Angle .Length .Fraction` |
| `Rel<Length>` | `.Relative` always. `Spacing`, `Sizing`: `.Auto`/`.Relative`/`.Fraction` |
| `Sides<Option<T>>`, `Corners<Option<T>>` | `.Sides(q)`, `.Corners(q)`; `w.quad_at(q)` = left, top, right, bottom / tl, tr, br, bl |
| `Axes<T>`, `Vec<T>`, `SmallVec`, `OneOrMultiple<T>`, `TrackSizings` | `.Array` of T |
| `Celled<T>` | `.Func`, `.Array`, or T |
| Paint / `Stroke` | `.Color .Gradient .Tiling` / `.Stroke(id)` into `w.x.strokes_partial` |
| unit-like enums from strings (FontStyle, FillRule, …) | the user's `.Str`; compare `w.kw(v) == K_ITALIC` |
| Alignment, HAlignment, Outer… | `.Alignment` with has_x/has_y. Dir: `.Dir`. TextDir: `.Auto`/`.Dir` |
| Str, EcoString, Lang (lowercase), Region (uppercase) | `.Str` |
| Numbering, Supplement, … (closed unions) | the user's value as is (`.Str`/`.Func`/`.Content`), validated |
| Selector, LocatableSelector / Location / Counter / State | `.Selector(id) .Location .Counter .State` |
| `Packed<T>` | `.Content` of that element |
| `DataSource` | `.Str` path, `.Path`, or `.Bytes` |
| `Derived<S, D>` | `.Opaque(q)`: quad a = source value, b, c, d = derived (often `.Int` index into the area's state) |
| TextSize | `.Length`; the folded property is absolute: `w.font_size(st)` |
| Rust-only data (CellGrid, …) | `.Int` index into the area's state |

## Interfaces between areas

`owner: signature`. Call them even if they do not exist yet; definitions are checked one by one.

eval
- `World.call(mut w, f: Func, cx: Ctx, a: Args) -> Value needs { Io } fails { Err }` (parses, runs, `args.finish`, trace points)
- `World.call_vals(mut w, f: Func, cx: Ctx, vals: [Value]) -> Value needs { Io } fails { Err }`
- `World.eval_text(mut w, text: str, span: Span, mode: SyntaxMode, scope: Dict) -> Value …` (`eval()`), `World.import_module(mut w, file: u32) -> ModId …`
- `World.compile_main(mut w, file: u32) -> Content …`
found (foundations)
- `World.equal(w, a: Value, b: Value) -> bool` (`eq` is taken by std), `World.compare(mut w, a, b) -> Ordering fails { Err }`
- `World.op_add/op_sub/op_mul/op_div/op_join(mut w, a, b) -> Value fails { Err }`, `op_neg`, `op_pos`, `op_not`, `op_in`…
- `World.repr(mut w, v: Value) -> str`, `str_repr(s: str) -> str`, `World.display(mut w, v: Value) -> Content`
- `World.hash_value(w, v: Value) -> u64`, `World.symbol_text(w, s: u32) -> Str`, `World.symbol_content(mut w, s: u32) -> Content`, `World.symbol_func(mut w, s: u32) -> Value fails { Err }`
- `World.regex(mut w, pattern: str) -> u32 fails { Err }` (cached; index into w.x.regexes)
data
- `World.load_source(mut w, path, …) -> u32 …`, `World.load_bytes(mut w, src: Value, span: Span) -> BytesId needs { Io } fails { Err }` (a `DataSource`),
  `World.resolve_path(mut w, from: Span, path: str) -> …`
content (content, selectors, realization)
- `World.hash_content(w, c: Content) -> u64`, `World.content_eq(w, a, b) -> bool`, `World.plain_text(mut w, c: Content) -> str`
- `World.get_field(mut w, c: Content, name: Sym) -> Value fails { Err }`, `World.matches(mut w, sel: u32, c: Content, st: Chain) -> bool`
- `World.realize(mut w, kind: RealizeKind, loc: mut SplitLocator, c: Content, st: Chain) -> Realized needs { Io } fails { Err }`
intro (introspection) / pages
- `World.next_location(mut w, mut l: SplitLocator, key: u64, span: Span) -> Loc`, `World.introspect_*`, `World.query(mut w, sel: u32) -> Vec<Content>`,
  `World.counter_at(mut w, counter: u32, loc: Loc) …`, `World.page_of(w, loc: Loc) -> u32`, `World.position(w, loc: Loc) -> (page, Point)`
- `World.compile(mut w, main: u32) -> () needs { Io } fails { Err }`: the convergence loop; result in `w.doc`
flow (blocks, regions, containers)
- `layout_frame(mut w, c: Content, loc: Locator, st: Chain, reg: Region) -> FrameId needs { Io } fails { Err }`
- `layout_fragment(mut w, c: Content, loc: Locator, st: Chain, regions: Regions) -> Vec<FrameId> …`
- `layout_single_block(mut w, elem, loc, st, reg) -> FrameId`, `layout_multi_block(mut w, elem, loc, st, regions) -> Vec<FrameId>`
inline
- `layout_par(mut w, elem: Content, loc: Locator, st: Chain, reg: Point, expand: bool, situation) -> Vec<FrameId>`, `layout_inline(mut w, pairs: [Pair], mut loc: SplitLocator, shared: Chain, reg: Point, expand: bool) -> Vec<FrameId>`
- `layout_box(mut w, elem, loc, st, reg: Point) -> FrameId`
text (fonts, text element)
- `World.select_font(mut w, family: str, variant: FontVariant) -> Option<u32>`, `World.font(w, id: u32) -> view Font`, `World.font_data(w, id: u32) -> [u8]`
- callable symbols (`hat(x)`, `floor.l(x)`) are `Func { kind: .Symbol, id: code point }`: `math_symbol_func(text: str) -> Option<Func>`, `math_symbol_func_name(id)`, `math_symbol_call(mut w, id, a) -> Value` (math/lib_funcs.blood); `math_default(mut w, f)`, `math_const(mut w, path)` are asked first by `World.special_default`/`special_const`
grid, math, viz, image, model, bib, raw: the `LAY_*` callbacks of `core/api.blood` plus their elements' hooks.
- math: `layout_equation_inline(mut w, elem, loc, st, reg: Point) -> Vec<InlineItem>`
pdf, svg, render, html: `export_pdf(mut w, …) -> Vec<u8>` etc. from `w.doc`.

The exact signatures are what the owner wrote: look with `grep -rn "pub fn World.realize" engine/src` before calling, and if it is not there yet, call it as above.

## Style

Port the algorithm, not the types. Keep Rust's names (snake_case) so that both sources can be read side by side, keep the order of float
operations, keep comments sparse. Rust traits and generics become `match` on ids or enums. comemo memoization is left out except
where a cache is explicit in the code. `Rc`/`Arc`/`EcoVec` clones become handle copies.
