# Dump format, version 1

One UTF-8 text file per case, `<OUT>/<name>.dump`, LF line endings. Produced by
`typst-oracle dump` (official crates) and by `typrst-dev dump` (ours), compared
by `scripts/conform/*.py`.

A line is a keyword followed by fields separated by exactly one space. There is no
indentation. Everything is in paint order (the order in which an exporter walks
`Frame::items()`, depth first), with **absolute** page coordinates, so the nesting
of plain groups is invisible.

## Engine CLI contract

    typrst-dev dump --manifest FILE --out DIR [--shard i/n]

Process the manifest (JSON lines, see below) in order, single process. For the
0-based line index `k` (with `--shard i/n` only lines with `k % n == i`):

1. print `BEGIN <k> <name>\n` to stdout and flush,
2. compile, write `DIR/<name>.dump` (create/truncate; write everything at once),
3. print `END <k>\n` to stdout and flush.

Nothing else goes to stdout. `DIR` exists. Exit code 0 when all lines were
processed, whatever the documents did. A case that dies or hangs is blamed on the last
`BEGIN` without `END`; the harness restarts the engine with the rest of the manifest.

### Manifest line

A JSON object. Unknown keys must be ignored; all keys but `name` may be missing.

| key | type | default | meaning |
|---|---|---|---|
| `name` | string | | `[A-Za-z0-9._-]+`, unique, also the file name |
| `kind` | `"suite"` \| `"cli"` | `"cli"` | which world (below) |
| `target` | `"paged"` \| `"html"` \| `"bundle"` \| `"eval"` \| `"repr"` | `"paged"` | what to produce |
| `root` | string | `"."` | project root directory on disk |
| `main` | string | | main file, relative to `root`, `/` separators |
| `source` | string | | text of the main file; if present the file on disk is not read |
| `code` | string | | for `repr`: code-mode expression(s) to evaluate |
| `inputs` | object str->str | `{}` | `sys.inputs` |
| `features` | array of `"html"`, `"bundle"`, `"a11y-extras"` | `[]` | (`suite`: always all) |
| `packages` | array of string | `[]` | package dirs, each holding `<namespace>/<name>/<version>/`; first hit wins; never the network |
| `fonts` | array of string | `[]` | extra font files or directories (recursive, sorted by path), after the embedded ones |
| `assets` | string | | directory served for project paths starting with `/assets/` (`suite` only) |
| `timestamp` | int | `43200` | unix time for `datetime.today()`, UTC (1970-01-01T12:00:00) |
| `pdf` | array of string | | if present, also run PDF export with these standards (`[]` = default) and dump its diagnostics |

`kind: "suite"` is the world of `typst/tests/src/world.rs`: all features on, extra globals
`test`, `test-repr`, `print`, `lines`, `bounds`, `conifer` (`#9feb52`), `forest` (`#43a127`);
default styles page width 120pt, height auto, margin 10pt, text size 10pt; fonts = embedded
fonts, then every font of typst-dev-assets in the order of its `files!` list
(= byte-wise sorted `<assets>/fonts/*`); package `@test/NAME:VERSION` lives in
`<root>/tests/packages/NAME-VERSION`; file paths in error messages are shown without the
root (`tests/suite/a/b.typ`, `assets/x.png`). `print` must write to stderr, not stdout.
`kind: "cli"` is `typst compile --ignore-system-fonts` with only embedded fonts + `fonts`;
file paths in error messages are `<root>/<path>` as given.

## Scalars

- **num**: `format!("{:.4}")` of the f64 (points for lengths, degrees for angles, plain
  fraction for ratios), then strip trailing zeros and a trailing `.`; `-0` becomes `0`.
  Examples: `12`, `0.5`, `-3.3333`, `100.0004`. Non-finite: `inf`, `-inf`, `nan`.
  Never an exponent. How ties round is irrelevant: the comparison is numeric with
  tolerance 0.01 (transform coefficients: 0.0001).
- **json**: a JSON string. Escape `"`, `\`, and control characters below U+0020 (`\n`, `\r`, `\t`,
  `\b`, `\f`, otherwise `\u00xx`); everything else is raw UTF-8. It may contain spaces.
- `-` stands for none/absent.
- **color**, no spaces, components as num: `luma(l,a)`, `rgb(r,g,b,a)`, `linear-rgb(r,g,b,a)`,
  `oklab(l,a,b,alpha)`, `oklch(l,c,h,alpha)` (hue in degrees), `cmyk(c,m,y,k)`, `hsl(h,s,l,a)`,
  `hsv(h,s,v,a)` (hue in degrees; hues normalised to [0,360)), `spot(name,tint,fallback)` with name = json, `all` or `-`,
  and fallback = process color (as stored in the colorant, no tint applied).
  Components are the stored f32 values (0..1, except hue, and a/b/chroma), widened to f64.
  A color is dumped in the color space it is stored in; no conversion.
- **space**: `luma` `rgb` `linear-rgb` `oklab` `oklch` `cmyk` `hsl` `hsv` or `spot(name,1,fallback)`.
- **paint**: a color, or
  - `linear(angle,space,rel,aa;color@offset;color@offset;...)`
  - `radial(cx,cy,r,fx,fy,fr,space,rel,aa;stops...)`
  - `conic(angle,cx,cy,space,rel,aa;stops...)`
  - `tiling(w,h,sx,sy,rel,ox,oy)`: size, spacing, offset
  with rel = `auto` | `self` | `parent`, aa = `true` | `false`.
- **stroke**: `-` or `st(paint;thickness;cap;join;miter;dash)`; cap `butt|round|square`, join
  `miter|round|bevel`, miter = num, dash = `-` or `phase:len,len,...` (`0:` for an empty array).
- **path**: `M x y`, `L x y`, `C x1 y1 x2 y2 x3 y3`, `Z`, joined by spaces; `-` if there are no
  segments. Always the last field of a line.
- **matrix**: six nums `a b c d e f`, mapping local to page: `x' = a x + c y + e`,
  `y' = b x + d y + f`. In terms of typst's `Transform`: `a=sx b=ky c=kx d=sy e=tx f=ty`.
- **loc**: two fields. Detached: `- -`. Otherwise the file as json and `l1:c1-l2:c2`, 1-based lines,
  1-based columns counted in Unicode scalar values (`Lines::byte_to_line_column` + 1), end
  exclusive. File: path inside the project without leading slash (`"a/main.typ"`), or
  `"@ns/name:1.2.3/lib.typ"`. If the file is not UTF-8: `#start-end` byte offsets.

## Lines

### Head

    DUMP 1
    CASE <name as json> <target>
    RESULT ok|error

`RESULT error` if the compilation (not the PDF export) returned errors; then only diagnostics follow.

### Diagnostics (errors first, then warnings, each in compiler order)

    D error|warning <loc> <message json>
    H <loc> <hint json>            hints of the preceding D, in order
    T0 <loc> call|show|import|include <name json|->     trace entries of the preceding D

### Document info (`paged`, `html`)

    N title <json|->
    N author <json array of strings, separator "," without spaces>
    N description <json|->
    N keywords <json array>
    N date auto|-|<json of the datetime's repr>
    N locale auto|<lang>|<lang>-<REGION>

### Pages (`paged`)

    P <width> <height> <fill> <bleed left> <top> <right> <bottom> <logical number> <numbering>

fill = `auto` (default page fill) | `-` | paint. numbering = `-`, pattern as json, or `func`.
The items of the page follow until the next `P`, `PDF`, or end of file.

    T <font json> <variations> <size> <fill> <stroke> <lang> <matrix> [ctr] <text json>
    g <id>,<x>,<y>,<adv>,<start>,<end> ...

A text item, always two lines. font = PostScript name of the face (name id 6), or the family if there
is none. variations = `-` or `wght=650,opsz=12` (stored order, values as num). lang = `en` or `en-GB`.
matrix = position of the text origin (baseline). Per glyph, all in points in the
item's local, y-down system before the matrix: `x` = sum of previous x advances + x offset, `y` =
-(sum of previous y advances + y offset), `adv` = x advance, `start,end` = byte range of the cluster
in the item's text (UTF-8). No glyphs: the line is just `g`.

    S <fill> <rule> <stroke> <a> <b> <c> <d> [ctr] <path>

A shape. fill = `-` or paint; rule = `nz` | `eo`. The path is transformed to page coordinates. Line: `M 0,0 L p`.
Rect: `M 0 0 L w 0 L w h L 0 h Z`. a b c d = linear part of the matrix (needed because the stroke and
self-relative paints live in local space).

    I <kind> <w> <h> <matrix> <pw> <ph> <scaling> <data length> <hash> <alt json|->

An image drawn into the local rectangle (0,0)-(w,h). kind = `png` `jpg` `gif` `webp` `rgb8` `rgba8` `luma8` `lumaa8` `svg`
or `pdf:<page index>`. pw ph = the image's own width and height (num: pixels, or points for vector). scaling =
`auto` `smooth` `pixelated`. hash = FNV-1a 64 of the encoded source data, 16 lower-case hex digits
(offset basis cbf29ce484222325, prime 100000001b3).

    L <dest> <w> <h> <matrix>

A link area. dest = `url:<json>`, `pos:<page>,<x>,<y>`, or `loc:<page>,<x>,<y>` (a `Location`, resolved with
the final introspector's position; `loc:?` if unknown).

    CB <path>
    CE

Clip begin/end around the items of a group with a clip path; the path is in page coordinates and
includes the group's own transform. `CB` also appears if nothing is inside.

    G + <ordinal> <element name> <flags> <x> <y> <label json|->
    G - <ordinal> <x> <y>

Introspection tags at their absolute position. Ordinals number the distinct locations by first appearance in the
document from 0. flags: `i` introspectable, `t` tagged, `it`, or `-`. Compared separately from the visual stream.

**[ctr]**: only present if the fill or stroke of that line is a gradient or tiling. Then it is
`ctr(a,b,c,d,e,f,w,h)`: matrix and size of the nearest enclosing *hard* frame (`FrameKind::Hard`,
the page itself at the outermost level): the box for `parent`-relative paints.

    TB fill|stroke
    ...items of the tile...
    TE

After a line whose fill (then: stroke) is a tiling: the tile's frame, dumped with the
identity matrix (coordinates relative to the tile). For a page fill it follows the `P` line.

### `html`

    X <line as json>

for each line of the encoded HTML (`HtmlOptions { pretty: true }`), split at `\n`; the final newline does not
produce an extra line. If encoding fails: `RESULT error` and the diagnostics.

### `bundle`

`F <path json> <kind> <data length> <hash>` per file in order, kind = `asset` `html` `pdf` `png` `svg`. For
`html` it is followed by the `N` and `X` lines, for `pdf`/`png`/`svg` by the `N` and page lines of
the paged document; length and hash are only given for `asset`, else `- -`.

### `eval`

Only evaluates the main file. `E empty|content`: whether the resulting content is empty (only
spaces and paragraph breaks).

### `repr`

`R <json>`: `repr()` of the value of `code` (code mode, standard scope).

### PDF export diagnostics (`pdf` key)

    PDF ok|error

then the `D`/`H` lines of the export. For `kind: "suite"` a missing document title is set to the case
name before the export, after `N` was written (as typst's test runner does). An engine that has no PDF diagnostics yet leaves out the
section; it is compared as its own category.
