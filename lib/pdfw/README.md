# pdfw

PDF writer: a port of krilla 0.8.2, the parts of pdf-writer it uses, krilla's page embedding
(hayro-write) and the PDF side of `typst-pdf`. Depends on `sfnt`, `raster` and `hayro` (reading PDFs).

The API is imperative. Everything is a method of `Doc`, resources are `u32` ids, small arguments are
`Copy`. Coordinates are points with y pointing down and the origin in the top left corner of the page.

## Flow

```
let d = pdfw.Doc.new(pdfw.Settings { config: c, no_device_cs: true })
let f = d.add_font(bytes, index, coords)?          // once per font instance, ids count from 0
d.start_page(w, h, pdfw.PageBoxes {}, pdfw.PageLabel { style: .Some(.Arabic), offset: 1 })
d.push_transform(ts)
d.draw_path(segs, .Some(fill), .None)
d.draw_glyphs(f, bytes, x, y, size, glyphs, text, .Some(fill), .None, false)?
d.pop()
d.end_page()
...
while d.next_svg_glyph(f, bytes)? is .Some(g) {     // per font, only fonts with an SVG table yield
    d.begin_svg_glyph()
    // draw g's document (bytes[g.start..g.start + g.len], id "glyph${g.glyph}") scaled to g.upem
    d.end_svg_glyph(g, true)
}
d.embed_font(f, bytes)?                            // per font, in id order, after the last page
d.set_metadata(m)  d.set_tag_tree(t)  d.begin_outline() ... d.embed_file(..)?
let out = d.finish()?                              // or finish_parallel()? with std.tasks.Tasks
```

`pdfw` never keeps font bytes: pass the same slice to `draw_glyphs`, `next_svg_glyph` and `embed_font`.
Unused fonts may be skipped (`font_used`, `embed_font` ignores them). `finish` fails with `Usage` when a used
font was not embedded. `finish_parallel` deflates streams in the caller's task pool; same bytes as `finish`.

## Settings of typst-pdf

- `config`: `Configuration.new(version, Validators { a, ua })`; fails when they do not fit together.
- `no_device_cs: true` always, `pretty: options.pretty`, `ascii: options.pretty`, `compress_content: !options.pretty`.
- `tagging`, `cmyk_profile` as wanted; `level` is the deflate level (6 = krilla).

## Graphics

- `push_transform`, `push_blend`, `push_clip(segs, even_odd)`, `push_opacity`, `push_isolated`, `push_mask(id)`;
  each is undone by one `pop`. `ctm()` is the current matrix.
- `draw_path(segs, fill, stroke)`: with neither fill nor stroke nothing is drawn.
- `Fill { paint, opacity, even_odd }`, `Stroke { paint, width, miter_limit, cap, join, opacity, dash }`.
- `Paint`: `.Solid(Color)`, `.Gradient(id)`, `.Pattern(id)`. `Color`: `.Luma .Rgb .Cmyk .Spot(id, tint)`, 8 bit.
- `gradient(Gradient { kind, ts, spread, stops })` with `GradKind.Linear/Radial/Sweep`; angles in degrees.
- `dash(array, offset)`, `spot(name, fallback)` return ids and reuse equal ones.
- `begin_stream()` .. `end_stream()` records a stream for `tiling(stream, ts, w, h)`, `mask(stream, luminosity)`
  or `draw_stream(stream, isolated)`. The stream has its own coordinate system, y down.

## Images

- `jpeg(data, icc, invert, interpolate)` embeds the file as is; `jpeg_icc(data)` extracts its profile.
- `raster(w, h, space, sixteen, color, alpha, icc, interpolate)`; `split_alpha` separates interleaved alpha.
  `png_decode` is a plain PNG decoder for callers without one.
- `draw_image(id, w, h)` paints into (0, 0, w, h). Register each image once: equal images are not detected, the caller has to
  look them up by content as krilla does.
- PDF pages: `hayro.PdfFile.open(data)?`, then `add_pdf()` and `draw_pdf_page(id, file, page, w, h)?`, and
  `embed_pdf(id, mut file)` before `finish`. A page used repeatedly is embedded once.

## Text

`Glyph { id, x_advance, x_offset, y_advance, y_offset, start, end, loc }`: metrics in em, y up; `start..end` is a
byte range of `text`. Runs may be right to left; clusters that a CMap can not express get `ActualText` spans.
Color, bitmap and SVG glyphs become Type 3 fonts. `outlined: true` draws paths instead of text.

## SVG

SVG images and SVG glyphs are drawn by the caller, pdfw knows nothing of `usvg`. The `SvgOp`s of `usvg.Tree.emit`
(krilla-svg's walk) and `usvg.glyph_ops` map one to one: `PushTransform PushClip PushBlend PushOpacity PushIsolated
PushMask Pop` to the methods of the same name (`mask(stream, luminance)` first), `Path` to `draw_path`, `Glyph` to
`draw_glyphs` with one glyph, `Image` to `jpeg`/`raster`, `Pixels` to `raster` after `split_alpha`. Record the streams
of masks and patterns with `begin_stream`/`end_stream` before the operation that refers to them.

## Links, outline, tags

- `link(rect, LinkInfo { target, alt, loc, border }, tagged)`, `link_quads(points, ..)`: call on the open page.
  Targets: `.Uri`, `.Page(page index, x, y)`, `.Named`; `named_dest(name, page, x, y)`.
- `begin_outline()`, then `outline_item(depth, text, page, x, y, open)` in document order.
- `begin_content()` / `begin_span(props)` return an `Identifier`; `begin_artifact(a)`; all end with `end_tagged()`.
  They can not be nested. `link` returns one too when `tagged`.
- `TagTree.new(lang)`, `open(Tag { kind, loc, attrs })`, `leaf(identifier)`, `close()`, in reading order;
  `Doc.set_tag_tree`. Every identifier has to be in the tree exactly once.

## Errors

`PdfError`; `message()` gives krilla's text. `.Validation { errors }` has `ErrKind`, `loc`, `font`, `glyph`, `ch`, `text`
and the `validators` that object; turning these into typst diagnostics with hints is up to the caller.
Locations are opaque `u64`s set with `set_location` (or `Glyph.loc`, `Tag.loc`, ..), 0 means none.
Unbalanced `pop`, `end_page` with open pushes and similar misuse trap.

## Differences from krilla

- Clip and group boxes of stroked paths come from an own conservative estimate; only box sizes differ.
- Streams are not deduplicated by content except gradients, colors, fonts, graphics states and registered ids.

## Files

`geom num obj` primitives and object writer, `config context` validation and shared state, `content builder doc mark`
drawing, `shading image png` resources, `font text type3 colr` fonts, `interactive meta tags finish` document parts,
`pdf_embed` embedded PDFs. `icc_data` is generated by `scripts/gen/pdfw_icc.py`.
