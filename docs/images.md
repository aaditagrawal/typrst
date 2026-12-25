# Images in typrst

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

A direct `#image` call places a local file or byte-backed image in a block,
even when it touches surrounding text. Wrap the image in `#box` to align
an icon with nearby text.

```typst
#image("plot.png")
#align(center)[#image("figs/chart.png", width: 50%)]
#image("photo.jpg", height: 2cm)
#image("photo.jpg", width: 2cm, height: 2cm, fit: "cover")
#image("mark.svg", width: 20pt)
#box(baseline: -0.08em, image("mark.svg", height: 1em, alt: "Logo")) Name
```

Wrap an image in a [figure](figures.md) to add a numbered caption and
reference it elsewhere in the document.

When both dimensions constrain an image, `fit: "cover"` centers and
crops it. This is the default. Use `"contain"` to show the whole image
with space at the sides or above and below. Use `"stretch"` to fill
the area without preserving the aspect ratio. The same choices apply
when one forced dimension makes the other reach the available space.
Set defaults in a scope with `#set image(fit: "contain", width: 4cm)`.

A box, block or rectangle can size itself to a single image. A fixed box
or block can use `clip: true` to crop at the inside edge of a plain
rectangular stroke. Horizontal and vertical alignment select which part
remains visible. Combining clipping with rounded corners, insets or
outsets requires Typst.

```typst
#block(width: 48pt, height: 36pt, clip: true,
  image("photo.jpg", width: 80pt, height: 60pt))
```

A stored image keeps its defining module's path. Each placement can have its own `alt` string
of up to 4,096 UTF-8 bytes on one line. The PDF stores this string as
`/Alt` on the marked figure and the SVG preview exposes it as an
`aria-label`. Native PDFs lack a tagged structure tree. Use
`--engine typst` for a tagged PDF.

Paths are relative to the current source file. A leading slash starts at the
main file's directory. Use a regular file with a matching `.png`, `.jpg`,
`.jpeg` or `.svg` extension. Paths through symlinks and paths outside the project
require Typst. Keep PDF and SVG output paths separate from all inputs.

## Images from bytes

Pass a PNG, JPEG or static SVG as bytes to infer its format from its
contents, or specify `format: "png"`, `"jpg"` or `"svg"`. Raw samples
require an encoding, width and height. Supply exactly one byte per
channel in row order, starting at the top left.

```typst
#image(read("chart.svg", encoding: none), format: "svg")
#image(bytes((0, 80, 160, 255)),
  format: (encoding: "luma8", width: 2, height: 2), width: 3cm)
```

Raw formats are `luma8`, `lumaa8`, `rgb8` and `rgba8`, with alpha last
when present. Native image values accept up to 1 MiB of bytes, subject
to the format limits below. The PDF uses compressed color and alpha
planes. A stacked SVG preview wraps these samples in a PNG on demand.

## Image values

For a stored value such as `#let logo = image("logo.svg")`, Typst checks
arguments and reads the file when the value is created. It decodes the
image only when layout needs it. The native path follows this behavior
for direct image values and `move` applied directly to an image. An
unused logo can therefore have an unsupported format inside a recognized
file extension. Missing files and invalid argument types still fail.
Other wrappers may require validation during construction.

The default `auto` engine delegates the entire document to Typst if native
rendering declines it. Use `--engine native` to expose the first limitation
or `--engine typst` for official layout, color management and accessibility.

## Native limits

- PNGs must be noninterlaced. Native support includes 8-bit grayscale or
  RGB, with or without alpha, and indexed images at 1, 2, 4 or 8 bits per
  pixel with a `PLTE` palette and optional `tRNS` transparency table.
  In addition to `IHDR`, `IDAT` and `IEND`, the renderer
  accepts `pHYs` for square pixels and `sRGB` with rendering intent 0–3.
  With `sRGB`, the image can also specify the standard `gAMA` value of
  45455 and the standard `cHRM` white point and primaries. Non-indexed
  `tRNS`, custom profiles, animation and other chunks go to Typst.
- JPEGs can use baseline or progressive 8-bit JFIF 1.00–1.02. Native support
  covers grayscale and YCbCr with 4:4:4, 4:2:2 or 4:2:0 sampling and
  standard component IDs. A baseline image must use one scan. Progressive
  images may use up to 16 scans. They must start with DC values for all
  components, then provide each component's AC values separately. Every
  band must reach final precision with at most two refinement steps.
- The first JPEG marker after SOI must be APP0 with a 16-byte JFIF header,
  no thumbnail and positive, equal X/Y densities. Unit 0 uses 72 dpi,
  unit 1 gives dpi and unit 2 gives dots per centimeter (multiplied by
  2.54). Native layout uses the stored pixel orientation.
- A JPEG may include an EXIF directory with neutral or absent orientation,
  resolution consistent with JFIF, and an ASCII software name. A linked
  Exif directory may declare sRGB and the exact encoded width and height
  of a three-channel image without an ICC profile. The renderer also
  accepts one Photoshop APP13 segment with an empty IPTC record and its
  optional digest, or a single resolution record matching the JFIF dpi.
- In place of EXIF, one Adobe XMP packet can describe the creator, dates,
  format and a text-encoded thumbnail. Native validation accepts a small
  set of standard XMP tags and never decodes the thumbnail. An Adobe
  APP14 marker must explicitly select YCbCr for a three-channel image.
  Other transforms, orientation tags or conflicting densities use Typst.
- A YCbCr JPEG can carry a single-segment ICC v2 RGB display profile
  using an XYZ matrix and sampled tone curves. The 456-byte
  [sRGB-v2-micro.icc](https://github.com/saucecontrol/Compact-ICC-Profiles/blob/master/profiles/sRGB-v2-micro.icc)
  profile (CC0) reuses space inside its description. The native engine
  accepts this layout only when the complete profile matches the published
  file byte for byte. Other profiles still need disjoint tag payloads apart
  from shared transfer curves. Extra tags, rotation,
  thumbnails, multi-part or other profiles, comments, CMYK and non-square
  pixels can require Typst.
- Baseline JPEGs can declare a positive restart interval between the frame
  header and the scan. Native validation checks the interval boundaries,
  byte padding and RST0–RST7 sequence. Progressive scans with restart
  markers require Typst.
- Static SVGs can contain groups, rectangles, circles, ellipses, lines,
  polylines, polygons and paths, including curves and arcs. Use an SVG
  namespace and supply both dimensions or a `viewBox`. The native viewport
  uses the default centered aspect ratio. Solid hex fills, common named CSS
  colors, plain strokes and basic caps and joins work as presentation
  attributes or inline style declarations. A single leading `<style>`
  block, optionally inside `<defs>`, can define up to 64 class selectors
  with up to 256 bytes of declarations per rule. Rules can share selectors
  such as `.dot, .icon {fill:#257}`. Assign one class per element. Native
  layout parses each rule once, applies matching rules in document order
  and gives inline declarations priority. Groups and shapes support
  translation, scaling, rotation and affine matrices. Native opacity covers
  individual fills and strokes, and a single level of isolated, axis-aligned
  shapes or groups. A group can also use `clip-path="url(#mask)"` if
  `<defs>` already defines one unambiguous `clipPath` in user space. The
  clip must contain a single unstyled, self-closing path, polygon, rectangle,
  circle or ellipse. It can be reused across groups. Combining clips with
  class stylesheets requires Typst. Bounding-box clips, external references,
  nested transparency and skew functions also require Typst.
- With `TYPST_IGNORE_SYSTEM_FONTS=true`, no extra font paths and default
  document text, SVG labels can use Libertinus Serif and DejaVu Sans Mono.
  Use an explicit `font-size` and a single printable ASCII run up to 256
  bytes. Place it directly inside `text` or in one positioned `tspan`.
  Bold, italic, solid opaque fills, translation, scaling, rotation and
  serif underlines work. The PDF reuses embedded font objects inside each
  image form. The preview embeds the original SVG. Multiple spans, class
  styles, repeated whitespace, text on paths and other families needing
  system font discovery require Typst.
- A leading `<defs>` can supply a single `linearGradient` after an optional
  class stylesheet. Use `gradientUnits="userSpaceOnUse"`, explicit absolute
  `x1`, `y1`, `x2`, `y2` and 2 to 16 strictly increasing opaque stops.
  A fill such as `url(#wash)` must point to that unique local ID. Additional
  transforms, opacity, gradient strokes and other gradients require Typst.
  The PDF embeds the color ramp with the vector form and can reuse it at
  different sizes.
- Common Inkscape exports with static RDF metadata and editor settings
  can render natively. An XHTML annotation style is accepted only for a
  generated text rule on HTML elements absent from the supported SVG
  grammar. Other foreign stylesheets require Typst. The reader recognizes
  the standard W3C SVG 1.0 and 1.1 public document type declarations used
  by Illustrator. It never loads a DTD or expands an XML entity.
- Natural size uses the physical density, 96 dpi for SVG pixels or 72 dpi
  for rasters without density information. Images scale down to fit the
  page's content area. Set `width` or `height` to a length, percentage,
  combination or `auto`. Percentages use the corresponding content area
  dimension. Both output dimensions must be at least 0.01 pt and fit the
  content area or a clipping box. Images inside lists, headings or table
  cells and some nested styles require Typst.
- Each raster file can use up to 8 MiB and 8,192 pixels per side. PNGs
  can have up to 8,388,608 pixels, 1,024 chunks and 16,384 DEFLATE blocks.
  JPEGs can have up to 16,777,216 pixels. Native evaluation
  permits 256 image resources. Each placement counts the larger of
  the original file and its combined PDF streams against the document's
  shared 16 MiB expansion limit. Other evaluation limits can apply earlier.
- The SVG reader accepts a restricted XML syntax with UTF-8 metadata.
  Limits include 512 KiB of input, 8,192 elements, 32 open elements,
  32 operations per transform, 64 isolated layers, 64 opacity settings,
  4 MiB of drawing commands and 1 to 8,192 pixels per side. Tiny or
  degenerate shapes and extreme transforms can also go to Typst.

[`image.blood`](../blood/image.blood) checks chunk lengths, CRCs,
the exact decompressed size, the complete zlib stream and each row's
filter byte. For opaque grayscale and RGB PNGs the PDF uses the original compressed bytes
with predictor 15. For streams made entirely of stored DEFLATE blocks,
validation checks block lengths, filter bytes and the Adler-32 checksum
without allocating the full decoded image. A single IDAT chunk passes
directly to validation.
Multiple chunks need a contiguous buffer only during validation. The
PDF writer copies their payloads from the original source, preserving
the full PNG for SVG previews.

For indexed images, [`palette.blood`](../blood/palette.blood) reverses
all five PNG filters on the packed bytes before checking each visible
palette index. It writes RGB samples and, when `tRNS` is present, a
separate alpha mask. Omitted transparency entries are opaque. The
original indexed file stays intact for SVG previews.

When an alpha channel is present, each predictor uses only samples in
the same channel. The renderer can therefore separate
the filtered samples into color and alpha rows, preserving each filter
byte. It encodes these as two zlib streams and uses the grayscale alpha
plane as a PDF soft mask (`/SMask`). It uses stored blocks when the input
zlib stream is at least as large as the filtered data.

[`jpeg.blood`](../blood/jpeg.blood) checks the marker lengths, quantization
and Huffman tables, then reads every expected block to verify coefficient
runs, DC predictors, byte stuffing and final padding. The PDF embeds
the original stream with `DCTDecode`. [`jpeg_metadata.blood`](../blood/jpeg_metadata.blood)
checks supported EXIF and color information. The PDF uses a separate
`ICCBased` object for a supported embedded profile, preserving its bytes.

The JPEG prefix tables take 43 KiB during validation. For baseline
streams of at least 64 KiB, the same allocation includes 21.5 KiB of
extra entries that decode several short AC codes at once. They only
apply when all the codes fit in a 12-bit prefix and cannot cross a
block boundary. Flat regions can repeat a full minimum coded unit of
zero DC deltas and end-of-block codes. The validator compares the
exact bit pattern for the selected Huffman tables and sampling order
before consuming such a unit. Restart and padding checks still apply.

[`jpeg_progressive.blood`](../blood/jpeg_progressive.blood) keeps a
64-bit bitmap of nonzero AC coefficients for each 8 × 8 block in a
component that needs refinement. It validates successive approximation
and end-of-band runs without reconstructing pixels. Some progressive
encoders keep the paired chroma table selector `0x11` in DC and AC
scans. This is accepted only when both tables are defined. The 800,000-block
limit bounds this temporary storage at 6.4 MB. A 4:2:0 image at
4,272 × 2,848 with only chroma refinements needs 760,416 bytes.

[`svg_import.blood`](../blood/svg_import.blood) validates static vector
elements and compiles them to a PDF form. It rejects unrecognized markup,
entities and external resource links.
[`svg_metadata.blood`](../blood/svg_metadata.blood) validates editor
metadata and document type declarations. [`svg_clip.blood`](../blood/svg_clip.blood)
checks local references and reuses the regular shape parser for clipping.
The clip allows 4 KiB of path or polygon data and at most 64 KiB of generated
geometry. Each use also counts toward the drawing command limit.
[`svg_path.blood`](../blood/svg_path.blood)
and [`svg_arc.blood`](../blood/svg_arc.blood) convert SVG path segments
to PDF drawing commands. Quadratic curves and arcs use cubic Bézier paths.
[`svg_transform.blood`](../blood/svg_transform.blood) composes nested
transforms. [`svg_layers.blood`](../blood/svg_layers.blood) isolates each
translucent group in a PDF form so overlapping children fade together.
All forms share the document's RGB and gray calibration profiles.
Native vector forms are uncompressed and may be larger than Typst's output.

The PDF reuses images, vector forms, color profiles and soft masks by resolved path.
Within a build, the renderer also records the exact spelling of each file
path, the calling file and its project root. A repeat with the same three
values can reuse validated bytes without walking the filesystem again.
The lookup checks the first eight images until an image beyond those eight
appears again. It then checks all validated sources, up to 256 distinct
images. Every placement still counts toward the expansion limit.

The stacked `--svg` preview embeds a data URI at each placement and copies
the encoded bytes from the first occurrence. The only change to the embedded
source is that the two supported public DTD declarations are replaced with
spaces so preview readers receive no external DTD reference. Input files
are never edited.

Rasters without their own profile use the same document-wide default
RGB and gray ICC calibration as text. A JPEG with an embedded profile
keeps its own color space. The matching default profile is shared across
pages, even when an image occurs repeatedly.

## Reproduce the comparison

From the project root, use Python 3.10+, PyMuPDF and the pinned toolchains.
Pillow is only needed to generate the JPEG benchmark fixtures. After
`make bootstrap`, run

```sh
. scripts/env.sh
make build
python3 scripts/test_images.py
python3 scripts/check_images.py --runs 7
python3 scripts/check_images.py --alpha --runs 7
python3 scripts/check_images.py --jpeg --runs 7
python3 scripts/check_images.py --progressive --runs 7
python3 scripts/check_images.py --svg --runs 15
```

Use `--runs 0` for correctness checks alone. The driver creates four
PNG cases per mode, five JPEG cases per mode or four SVG cases. It checks page
sizes and counts, normalized text and, for rasters, decoded colors,
alpha samples and image placements. For vectors it checks drawing
counts and fill or stroke modes. Line origins, image placements and
vector bounds must agree within 0.01 pt. At 144 dpi, the driver compares every RGB
channel and reports differences of one level out of 255. Larger differences
fail the check.

The four raster timing tables below predate the shared ICC defaults.
A later comparison using the defaults matched all 13,041,600 RGB channel
values across the 18 PNG and JPEG fixtures at 144 dpi. The largest
placement or text-origin difference was 0.00036 pt. The default RGB
profile added about 460 bytes to a single-image PDF in this check.

### Opaque PNG measurements

One run on a shared AMD EPYC 9V74 Linux VM with a four-CPU quota used Blood
0.0.20 (`--release --opt 2`), Typst 0.15.1 and PyMuPDF 1.26.6. All decoded
samples matched. The largest placement or line-origin difference was
0.00036 pt. Of 2,964,000 rendered channel values, 713 differed by one.

| Source | Native median | Typst median | Speedup |
| --- | ---: | ---: | ---: |
| 72 × 36 RGB gradient | 2.30 ms | 18.45 ms | 8.02× |
| 2400 × 800 RGB gradient | 11.44 ms | 229.80 ms | 20.08× |
| 2400 × 800 RGB noise | 19.07 ms | 200.81 ms | 10.53× |
| Two pages with grayscale and repeated RGB | 2.45 ms | 18.20 ms | 7.42× |

### PNG measurements with alpha

A separate run on one logical CPU of the same VM matched the decoded
colors and alpha samples exactly. The maximum placement or line-origin
difference was 0.00036 pt. Of 2,964,000 rendered channel values, 241
differed by one.

| Source | Native median | Typst median | Speedup |
| --- | ---: | ---: | ---: |
| 72 × 36 RGBA gradient | 3.95 ms | 16.84 ms | 4.26× |
| 2400 × 800 RGBA gradient | 24.17 ms | 246.75 ms | 10.21× |
| 2400 × 800 RGBA noise | 35.05 ms | 256.41 ms | 7.31× |
| Two pages with grayscale alpha and repeated RGBA | 2.84 ms | 14.14 ms | 4.99× |

### Baseline JPEG measurements

A separate run on the same VM used one logical CPU and Pillow 13.0.0 for
the JPEG inputs. All decoded samples matched. The maximum placement or
line-origin difference was 0.00034 pt. Of 3,556,800 rendered channel values,
290 differed by one.

| Source | Native median | Typst median | Speedup |
| --- | ---: | ---: | ---: |
| 72 × 36 RGB gradient | 3.76 ms | 14.74 ms | 3.93× |
| 2400 × 800 RGB gradient | 5.67 ms | 28.32 ms | 4.99× |
| 2400 × 800 RGB noise, 4:2:0 | 16.57 ms | 81.23 ms | 4.90× |
| 2400 × 800 RGB noise, 4:4:4 | 37.95 ms | 118.15 ms | 3.11× |
| Two pages with grayscale and repeated RGB | 2.43 ms | 14.68 ms | 6.05× |

A later benchmark compared this validator to its predecessor on the
same baseline fixtures. On one logical CPU of the shared VM, the median
of 17 paired process CPU-time ratios was 1.14× for the large gradient,
1.38× for 4:2:0 noise and 1.32× for 4:4:4 noise. The test alternated Blood
release binaries built with `--opt 1`. Each invocation ran `bench -n 2`
for noise or `bench -n 6` for the gradient. The generated PDFs were
byte-identical and allocation counts stayed the same. These ratios
measure changes within the native engine and exclude SVG previews.

### Progressive JPEG measurements

A separate run on the same VM used one logical CPU and Pillow 13.0.0.
All decoded image samples matched. The largest placement or text-origin
delta was 0.00034 pt. Of 3,556,800 rendered channel values, 290 differed
by one.

| Source | Native median | Typst median | Speedup |
| --- | ---: | ---: | ---: |
| 72 × 36 RGB gradient | 3.64 ms | 16.04 ms | 4.41× |
| 2400 × 800 RGB gradient | 7.42 ms | 53.22 ms | 7.17× |
| 2400 × 800 RGB noise, 4:2:0 | 33.18 ms | 107.78 ms | 3.25× |
| 2400 × 800 RGB noise, 4:4:4 | 58.90 ms | 179.96 ms | 3.06× |
| Two pages with grayscale and repeated RGB | 4.79 ms | 15.27 ms | 3.19× |

The raster tables use seven alternating fresh-process builds per engine after one
warm-up each, with system fonts disabled. Timing includes startup, input
reads and PDF writes. It excludes fixture generation, comparison and previews.
File compressibility, cache state and competing CPU use affect results.
The measurements cover supported inputs only. Fallback costs vary by file.

### Repeated images

To probe repeated placements of one small PNG, run the following from the
repository root with a release build and the test dependencies installed.

```sh
work=$(mktemp -d)
python3 - "$work" <<'PY'
from pathlib import Path
import sys
sys.path.insert(0, "scripts")
from test_images import png

root = Path(sys.argv[1])
(root / "a.png").write_bytes(png())
(root / "main.typ").write_text(
    "\n\n".join(['#image("a.png", width:42pt)'] * 80), encoding="utf-8"
)
PY
bin="$PWD/typrst"
(cd "$work" && "$bin" bench main.typ -n 23 --json)
```

Across eleven alternating batches of 23 in-process iterations on Linux
x86-64 with Blood 0.0.20 at `--release --opt 2`, median composition dropped
from 976 µs to 71 µs when reusing path lookups. Allocations fell from
1,860 to 123. The two builds produced identical PDFs and SVG previews.
This test excludes serialization and startup. A separate check of 90
distinct small images used about 3% more CPU with the lookup enabled.
That measurement used a lookup limited to the first eight images.

A later test cycled through 16 distinct local 3×3 RGB PNGs for 256
placements. Expanding the lookup on demand reduced allocations per render
from 3,647 to 791. Median CPU time per render dropped from 2.12 ms to
0.75 ms on shared Linux x86-64, with seven alternating batches of 21
in-process renders. This second measurement includes PDF export and
amortized process startup. The PDF and SVG bytes stayed identical.

### SVG measurements

On a shared Linux x86-64 VM, both compilers used the same logical CPU,
embedded fonts and 15 alternating fresh-process builds after one warm-up.
The largest line or shape displacement was 0.00002 pt. All 2,964,000 RGB
channel values matched at 144 dpi. Fractional transforms, clipping and
Bézier approximation can affect other vectors. The image tests include
a second, fractionally scaled placement of the swatches and check its
aggregate RGB difference against 1% of reference ink.

| Source | Native median | Typst median | Speedup |
| --- | ---: | ---: | ---: |
| Four shapes with paths and arcs | 4.71 ms | 18.21 ms | 3.87× |
| Swatches with transforms, styles and opacity | 4.89 ms | 20.03 ms | 4.09× |
| 20 bars and an 800-point polyline | 4.53 ms | 17.57 ms | 3.88× |
| Two pages with the mark, plot and repeated mark | 5.23 ms | 23.65 ms | 4.52× |
