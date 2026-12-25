# Fonts in typrst

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

Use `./typrst fonts` to list families. Add `-v` for installed faces, style names,
file paths and collection indices. Discovery reads font metadata, so a listed
face can still require the official compiler.

```sh
TYPRST_FONT_PATHS="$PWD/fonts" ./typrst fonts -v
TYPRST_FONT_PATHS="$PWD/fonts" ./typrst build main.typ --engine native --timing
./typrst build main.typ --engine typst --font-path ./fonts
```

The default `auto` engine retries the entire document with Typst if native
rendering declines it. Use `--engine native` to see the first limitation and
`--engine typst` for exact Typst shaping, font selection and layout. A successful
native render can still differ in spacing, line breaks or font variants.

## Native coverage

- Libertinus Serif ships in six variants and DejaVu Sans Mono in four. Bold and
  italic emphasis also apply to raw text using the mono oblique variants.
  The bundled subsets include curly quotes, en and em dashes, minus and
  primes. Additional single-byte slots cover `ɪəαβγδεθλμπσφωΔΩ→≤≥` where
  the face supplies the glyph. Libertinus Serif Bold Italic lacks `ɪ` and
  `ə`. Use Typst for full Greek, IPA or other writing systems.
- Ordinary Libertinus Serif text supports the 58 canonical pairs formed
  from an ASCII letter and one combining mark in the Latin-1 and Windows-1252
  ranges. For example, U+0065 followed by U+0301 uses the same glyph and
  kerning as é. PDF text extraction and SVG retain the two source characters.
  The PDF mapping is shared, so using both spellings of the same letter in
  one document can require Typst. Other marks, stacked accents, automatic
  hyphenation and complex contexts such as tables also require Typst for
  decomposed text.
- For non-justified Libertinus Serif text, two more encodings cover
  Cyrillic and common Central and Eastern European Latin letters, such as
  `Пример`, `Київ`, `Łódź`, `Příliš` and `Știință`. They preserve ASCII,
  ligatures and punctuation within a word. Each variant used adds a font
  subset to the PDF. Bold italic lacks some Cyrillic letters, including
  `Ґ`. Combining marks, mixed encodings within a single word, and these
  additional letters in raw, linked, decorated or justified text can
  require Typst. Language-specific shaping and hyphenation remain separate
  limitations.
- Four additional Libertinus Serif subsets cover the modern Greek alphabet,
  precomposed tonos and dialytika, selected polytonic letters, arrows and
  symbols such as `◆`, `▲`, `←`, `≱` and `∫` in ordinary text. Greek and Latin
  can share a word. A Latin letter following Greek punctuation starts a new Latin
  shaping run, so the period and V in `Ελλάδα.V` have no kerning. A short
  line with these characters can also fit in a justified paragraph.
  Justified wrapping, ambiguous breaks at punctuation, semibold styles,
  mono text beyond the primary slots and combining marks require Typst.
- Libertinus Serif also supports the en, thin and hair spaces in
  `#sym.space.en`, `#sym.space.thin` and `#sym.space.hair`. They use the
  font's advances and kerning, including the shorter en space before V.
  The PDF Unicode maps and SVG preserve the original spaces. Breaking
  inside these words or combining multiple encodings may require Typst.
- With `TYPST_IGNORE_SYSTEM_FONTS=true`, embedded fonts enabled and no font
  paths, a standalone symbol such as ☐, ☑, ☒, ✓ or ⚠ in regular Libertinus
  Serif text can use the same fallback as Typst. This includes checklist
  tables. The renderer uses a DejaVu Sans Mono or New Computer Modern Math
  Regular subset for the symbol and retains Libertinus Serif space widths.
  The 64 supported symbols are listed in `scripts/generate_fallback.py`.
  System font discovery, ambiguous font lists, joined sequences and styling
  such as bold or italic can change the result and use Typst instead.
- Simple equations use modified New Computer Modern Math Book subsets at
  normal, script and scriptscript sizes. Multiple encodings cover selected
  symbols. Use Typst for full math layout.
- Installed families can use static TrueType outlines or name-keyed OpenType
  CFF1 with 1000 units per em, default matrix, standard encoding and a
  conventional table layout. The index scans TTF, OTF, TTC and OTC files.
  Selected Noto CJK collections support horizontal Chinese and Japanese text.
  Native selection compares style, stretch and weight. One physical face can
  serve several styles and shares one PDF resource. The renderer opens and
  subsets a face when a style first selects it.
- The native math renderer accepts regular installed text faces around
  inline and display equations. Bold, italic and nested equations may
  require Typst. Text and math keep separate fonts and Unicode maps.
- The base text encoding uses Windows-1252 with extra punctuation, common
  Latin ligatures, horizontal OpenType pair positioning and legacy kerning.
  Adjacent text and expressions in the same style can finish a ligature, as
  in `of#("fi")ce`. Cases needing a longer rewrite, or affected by links or
  line breaking, may require Typst. Explicit hyphens and slashes can also
  break a line in ordinary Latin text.
  Missing glyphs, combining marks, bidirectional text, fallback lists, variable
  fonts, CID fonts and CFF2 can require Typst. Some missing legacy aliases
  such as Times New Roman produce a warning and use Libertinus Serif.

Native PDFs embed the used faces with Unicode text maps. TrueType subsets
include composite components. Name-keyed CFF subsets retain glyph IDs, component
glyphs and subroutines. Subsets have six-letter PDF name tags. Restricted or
bitmap-only embedding flags stop native rendering. A no-subsetting flag keeps
the complete program for Latin fonts. Check each font license before
distributing PDFs. The stacked native `--svg` preview uses the viewer's fonts.

## Search paths and cache

Native discovery uses `TYPRST_FONT_PATHS` and `TYPST_FONT_PATHS` (colon-separated
on Unix), then user and system font directories. Set
`TYPST_IGNORE_SYSTEM_FONTS=true` to limit it to explicit paths and bundled
faces. `TYPRST_FONT_PATHS` applies only to typrst's index. For searches shared
with Typst, use `TYPST_FONT_PATHS` or `--font-path`. Both select Typst in auto
mode to preserve its override order. Disabling embedded fonts also requires
Typst.

When `TYPST_IGNORE_SYSTEM_FONTS=true` and neither font path variable is
set, Typst 0.15.1 exposes only its four bundled families. For an unknown
printable ASCII family such as `PT Sans`, native mode issues Typst's
unknown-family warning and uses Libertinus Serif, preserving emphasis.
In repeated shapes and cells, the renderer groups warnings by source file,
body text and missing family. In cells it also records the constructor offset
and occurrence within the body, preserving separate declarations of the same
family. Automatically sized cells that generate warnings are visited again
in source order. The cache covers 128 sites with bodies up to 64 KiB.
Warnings can repeat beyond these limits.
New Computer Modern and New Computer Modern Math remain distinct families
and can still require Typst. With custom paths or system fonts enabled,
an unsuccessful lookup can indicate an unsupported font file. The renderer
then delegates, except for the legacy aliases listed above.

In this bundled-only configuration, a list of up to 32 plain family names
selects the first available Libertinus Serif or DejaVu Sans Mono face.
For example, `#set text(font: ("Palatino", "Libertinus Serif"))` warns
about Palatino and uses Libertinus Serif. If every family is missing,
Typst's default Libertinus Serif fallback applies. A list containing
either New Computer Modern family, font dictionaries or coverage rules
requires Typst. A missing glyph in the chosen face can also trigger
delegation.

On Unix the metadata index lives at
`${XDG_CACHE_HOME:-$HOME/.cache}/typrst/blood-fonts-v3.bin`. It checks search
roots, directory stamps and explicitly supplied files once per render.
It also checks symlink paths, including links that resolve through another
link outside a font directory. After replacing a system font in place,
remove the index file to force a rescan. Bundled-only builds skip discovery.

## Unmarked Arabic paragraphs

Use the bundled-only environment above for Arabic fallback. With system
fonts disabled, Typst 0.15.1 selects DejaVu Sans Mono for the basic
Arabic alphabet and Libertinus Serif for the spaces and final stop.
The native engine follows the same selection for plain paragraphs.

    #set text(lang: "ar")
    السلام عليكم ورحمة الله وبركاته.

    هذا عربي

The paragraph can also use `#set text(dir: rtl)` or the default
left-to-right paragraph direction. The renderer applies contextual
forms and lam-alif ligatures, wraps at single spaces and places a final
period or exclamation mark on the correct side. It keeps logical text
in SVG and writes the original Unicode scalars and `ReversedChars`
markers in PDF. Some extractors reverse the two letters of a lam-alif
ligature in both Typst and native PDFs.

Keep each paragraph on one source line. The supported letters are
U+0621–U+063A and U+0641–U+064A. After an Arabic language or
right-to-left setting the renderer also accepts a separate aligned
shape containing one unwrapped Arabic label, such as
`#align(end + horizon, rect(inset: 12pt)[ركن])`. In that context
`start` means right and `end` means left.
Mixed scripts within a paragraph, numbers, vowel marks, direction
controls, inline formatting, justification, explicit mono and words
wider than a line require Typst.

If a single explicitly requested family is unavailable in this environment,
`#set text(fallback: false)` leaves subsequent plain Arabic paragraphs
with no visible glyphs. Their paragraph gaps still count. Other missing
glyph cases can require Typst.

To compare all 46,656 three-letter combinations with Typst, install
PyMuPDF and run the opt-in test from the project root.

    TYPRST_TEST_ARABIC=1 python3 scripts/test_fonts.py BundledFontTests.test_arabic_contextual_forms

## Optional Noto fonts

These independent targets download unmodified fonts and the SIL Open
Font License into this checkout. Neither changes the system fonts or
shell environment. The installer checks the pinned SHA-256 digests before
publishing each directory, and leaves an existing installation untouched
if verification fails.

| Target | Release | Directory |
| --- | --- | --- |
| `make bootstrap-emoji` | [Noto Color Emoji 2.051](https://github.com/googlefonts/noto-emoji/tree/v2.051) | `.tools/noto-emoji` |
| `make bootstrap-cjk` | [Noto Sans CJK 2.004](https://github.com/notofonts/noto-cjk/tree/Sans2.004) and [Noto Serif CJK 2.003](https://github.com/notofonts/noto-cjk/tree/Serif2.003), regular collections | `.tools/noto-cjk` |

To enable emoji for a single build, run these commands from the checkout
root in a shell with no other font overrides.

```sh
make bootstrap-emoji
TYPST_IGNORE_SYSTEM_FONTS=true TYPST_FONT_PATHS="$PWD/.tools/noto-emoji" \
  ./typrst build main.typ --engine native -o native.pdf
TYPST_IGNORE_SYSTEM_FONTS=true TYPST_FONT_PATHS="$PWD/.tools/noto-emoji" \
  ./typrst build main.typ --engine typst -o reference.pdf
```

For Chinese or Japanese text, run `make bootstrap-cjk` and use
`.tools/noto-cjk` instead. Select the family and region as described
[below](#chinese-and-japanese-text). A directory of CJK fonts alone does
not establish a unique fallback for unconfigured text. A shared custom
font path selects Typst in automatic mode, and even native builds can
decline cases that depend on proving a family is missing. Enable these
paths only for documents that need them.

The same targets are available through `python3 scripts/bootstrap.py --emoji`
and `--cjk`. Add `--check` to verify an installed directory offline.
For an offline install, add `--font-source DIR` and supply the matching
`LICENSE` and `NotoColorEmoji.ttf`, or `LICENSE` and both
`NotoSansCJK-Regular.ttc` and `NotoSerifCJK-Regular.ttc`.

The emoji directory enabled public examples `0077`, `0087`, `0090`, `0100`,
`0101`, `0143`–`0145`, `0265`, `0268`, `0293`, `0361` and `0569` in explicit
native mode. Each matched Typst 0.15.1 at 72, 144 and 216 dpi with
the same font path. See [public corpus](public-corpus.md) for the inputs.

```sh
TYPRST_TEST_EMOJI_FONT="$PWD/.tools/noto-emoji/NotoColorEmoji.ttf" \
  python3 scripts/test_fonts.py EmojiTests
TYPRST_TEST_CJK_DIR="$PWD/.tools/noto-cjk" \
  python3 scripts/test_fonts.py HanFontTests
```

## Color emoji

With Noto Color Emoji 2.051 installed, regular Libertinus Serif text can
fall back to individual color glyphs in body text, lists, simple boxes,
table cells and static page backgrounds or foregrounds.
The native path supports ✨ and 1,189 other available scalars between
U+1F300 and U+1FAFF. You can also use selected Typst symbol names.

```typ
#import emoji: face
#let amazed(word) = box[✨ #word ✨]
You are #amazed[brilliant]! #face.grin #emoji.apple.red
```

Markup escapes such as `\u{1f600}` use the same path. A document
can use up to 64 distinct emoji spellings. The upstream font supports
181 default presentation sequences ending in U+FE0F, such as 🏝️.
The verified Debian build supports 180. PDF and SVG preserve this
selector, so 🏝 and 🏝️ use two slots when both occur.

Both builds can render regional flags, skin tones and joined emoji such
as 🇯🇵, 👍🏽, 👩🏽‍💻 and 🏴‍☠️. Each cluster must match one complete ligature
in the font. The renderer preserves the entire spelling in the PDF text
map and SVG. String methods such as `.rev()` also preserve the joiner
between supported pictographs shared by both Unicode versions. A
comparison against Typst 0.15.1 on both font builds covered 2,648
composite spellings of 1,849 distinct glyphs. In those samples,
extracted character positions agreed within 0.00033 pt and the
raster output matched at 72, 144 and 216 dpi.

Keep these runs separate from ordinary letters. Typst handles other
variation selectors, incomplete sequences, complex styling and line
breaks inside a run. It also handles clusters containing symbols that
Libertinus Serif covers separately, such as 🏃‍♂️, and documents using
two different spellings of the same ligature.

Missing fonts, alternate Libertinus Serif or Twitter Color Emoji
installations and ambiguous Noto matches cause whole-document fallback.
With `TYPST_IGNORE_SYSTEM_FONTS=true`, place the verified font on an
explicit font path to enable it.

[`emoji.blood`](../blood/emoji.blood) verifies the SFNT directory, all
metadata and layout tables, and the bitmap strike index against the tested
font. It reads only the requested PNG records, checks each metric and
validates each image before export. Each distinct glyph uses one indexed
Type 3 PDF character, an RGB image and an alpha mask. The Unicode map
preserves searchable text. The SVG preview requests Noto Color Emoji
from the viewer. The font is distributed separately under the SIL Open
Font License. No emoji bitmaps ship with typrst.

To run the tests, set `TYPRST_TEST_EMOJI_FONT` to the font file if it is
outside `/usr/share/fonts/truetype/noto` and run
`python3 scripts/test_fonts.py EmojiTests`. Typst and PyMuPDF enable the
pixel comparisons at 72, 144 and 216 dpi.

## Chinese and Japanese text

For horizontal text, select a member of an installed Noto Sans CJK 2.004 or
Noto Serif CJK 2.003 OpenType collection. These optional fonts ship separately.
The renderer checks the member's character map and shaping tables. The
supported faces are upright regular and bold.

| Family suffix | Language settings | Example |
| --- | --- | --- |
| SC | `lang: "zh"` with optional `region: "CN"` | Noto Sans CJK SC |
| TC | `lang: "zh", region: "TW"` | Noto Serif CJK TC |
| HK | `lang: "zh", region: "HK"` | Noto Sans CJK HK |
| JP | `lang: "ja"` with optional `region: "JP"` | Noto Serif CJK JP |

```typst
#set text(font: "Noto Sans CJK SC", lang: "zh")
中文会自动换行。《图书》中的汉字可以分行。

#set text(font: "Noto Serif CJK JP", lang: "ja")
日本語の文章を組版します。「東京の天気はどう？」今日は晴れです！
```

The renderer supports the basic Han range U+4E00–U+9FFF as available
in the selected face, plus `々〆〇，。．、：；？！《（『「【〖〔〈［｛》）』」】〗〕〉］｝`.
JP additionally supports precomposed hiragana and katakana in U+3041–U+3096,
U+309D–U+309F and U+30A1–U+30FF. It applies kana pair positioning separately
for each script. Combining marks and halfwidth kana require Typst.

Line fitting accounts for regional punctuation compression, opening and
closing marks and small kana. Left, center and right alignment work.
The default language is also supported and uses the default punctuation
style. Specify the matching language and region for Japanese and
Traditional Chinese conventions.

With an explicit matching language, the native path also accepts ASCII
letters and digits, decimal numbers, percentages and ordinary spaces
between words. Examples include `中文ABC`, `東京2026年` and `进度98.5%`.
The selected Noto faces also support ranges such as `50-100`, hyphens
between ideographs or kana, multiplication before a number (`計算機×24`),
temperature and percentage signs (`25℃`, `75℉`, `35％`) and common
micro prefixes (`20µm`, `100μs`). The renderer distinguishes the micro
sign from Greek mu when copying from a PDF.

It measures Latin glyphs in the same Noto face, applies pair positioning
and adjusts the quarter-em gaps at script and line boundaries.
At a paragraph boundary, `#set text(cjk-latin-spacing: none)` disables
the gaps, and `auto` restores them. This works for explicit Noto CJK
families and the two-family combination below.
Use Typst for Latin ligatures such as `fi`, mixed styles at a
kana boundary, spaces adjacent to punctuation, long runs of compressed
marks, or full multilingual line breaking.

To use Libertinus Serif for ASCII letters, digits, spaces and common Latin
ligatures, put it first in a two-family list with one of the Noto CJK faces.

```typst
#set text(font: ("Libertinus Serif", "Noto Serif CJK SC"), lang: "zh")
文 Typst 和PDF文字。office办公效率增加了15.2%。
```

The pair supports mixed text even with Typst's default language. The native
renderer fits both faces on the same lines and embeds the used fonts.
Reversing the list keeps Latin text in Noto with the restrictions above.
Ranges, multiplication, micro prefixes and fullwidth percent signs work
with both configurations. For `℃` and `℉`, use a single Noto face or Typst.
A conflicting installed Libertinus face,
unsupported family or coverage rule can also trigger delegation.

There is a limited implicit fallback for standalone Han-led paragraphs
without an explicit language. With `--engine native`, set
`TYPST_IGNORE_SYSTEM_FONTS=true` and point `TYPST_FONT_PATHS` to one
absolute directory containing only a supported `NotoSansCJK-Regular.ttc`
or `NotoSerifCJK-Regular.ttc`. Leave `TYPRST_FONT_PATHS` unset. This gives
both engines the same first collection member (JP) for Han and the
bundled Libertinus Serif for ASCII letters and numbers. The paragraph
must fit on one source line with no inline markup or spaces. Use an
explicit family tuple for other regions or more complex layouts.

Simple headings preserve Unicode titles and hierarchy in PDF bookmarks.
Decimal heading numbers such as `#set heading(numbering: "1.1")` work
with an explicit matching language. A single level of bullet or decimal
lists uses the selected font for markers and body text. Nested lists,
custom markers, nondecimal headings, generated outlines, justified text,
decoration and text in tables or boxes can require Typst.

The renderer reads the selected outlines on demand and embeds a CID-keyed
CFF subset in the PDF. It sorts the requested characters by source glyph
and walks the complete FDSelect table, retaining dictionary assignments
only for those glyphs. Characters that share a glyph keep distinct Unicode
codes. Direct subroutine calls are expanded to avoid copying
unrelated font programs. The resulting streams use more bytes than Typst's
compressed streams. The renderer declines unsupported CFF programs and any
collection that forbids subsetting. A browser needs the selected family
installed for the SVG preview.

For a comparison with Typst 0.15.1, install fontTools, PyMuPDF and NumPy
and point the test at a directory containing the original collections,
such as `NotoSansCJK-Regular.ttc`. The comparison reads SC at index 2 by default.
Use `--regional` to include JP at 0, TC at 3 and HK at 4. It checks Unicode
text and positions and can compare rasterized pages and paired timings
after a warmup. The `--outlines` option also compares glyph contours for
paragraphs. Use `--blocks` for headings, PDF bookmarks and lists.
Use `--paired` to check mixed paragraphs with Libertinus Serif first.

```sh
export TYPRST_TEST_CJK_DIR=/usr/share/fonts/opentype/noto
python3 scripts/test_fonts.py HanFontTests
python3 scripts/check_han.py --pixels --rounds 5
python3 scripts/check_han.py --regional --mixed --blocks --paired --pixels --outlines
python3 scripts/check_han.py --regional --all --pixels
```

## New Computer Modern text

Typst supplies New Computer Modern as a built-in family. For native text,
provide unmodified `NewCM10-*.otf` files from `typst-assets` 0.15.1 using
`TYPRST_NEWCM_DIR`. This optional directory takes precedence for that
family alone. The renderer opens only the requested styles and leaves
unrelated font discovery unchanged. General font search paths also work
when the variable is unset. The default engine delegates to Typst
if the selected variant is missing or its digest differs. Native mode
reports an unsupported font. Use `New Computer Modern` as the family name.

To install just these fonts and the accompanying license notices into
the checkout, run the following from the project root.

```sh
make bootstrap-newcm
. scripts/env.sh
```

For an offline install use `python3 scripts/bootstrap.py --newcm --archive
../typst-assets-0.15.1.crate` and source the same environment script.
Both paths check the archive against the checksum in Typst's pinned
`Cargo.lock`. Neither changes the system fonts. An explicit
`TYPRST_NEWCM_DIR` takes precedence over the local installation. Setting
it to an empty string disables this override.

With a locally extracted crate, run the following from the project root.

```sh
export TYPRST_NEWCM_DIR="$PWD/typst-assets-0.15.1/files/fonts"
printf '%s\n' '#set text(font: "New Computer Modern")' 'Office *hours* and $x^2$.' > example.typ
./typrst build example.typ --engine native
```

The regular, bold, italic and bold italic files are checked individually
when used. The renderer reads the original Latin substitutions, positioning
and CFF outlines at runtime. The extra Latin ligatures get a separate PDF
Unicode map. No NewCM10 fonts, outlines or metric tables ship with typrst.
The regular file carries GPL-3.0-or-later with the Font and Distribution
Exceptions. The other three files use the GUST Font License. See the
`NOTICE` inside the source crate for the full terms.

In addition to English, these four files support `#set text(lang: "fr")`
for French prose, including narrow spaces inside guillemets, explicit
hyphens and automatic hyphenation in justified paragraphs.

`#text(weight: "medium")` and `#text(weight: 500)` select the regular
NewCM10 face. Strong text within that span uses the bold face.

Native NewCM text supports `#set text(ligatures: false)`, `#smallcaps[Science]`
and `#smallcaps(all: true)[ABC]`. Each small caps mode uses the original
OpenType substitutions and a separate subset so PDF text extraction keeps
the original case. Each mode also uses one of the six external family slots.
When two encodings share a glyph, the renderer uses the same kerning
pairs for both. For example a literal closing double quote and a NewCM
ligature of two apostrophes can share an outline.
Untracked NewCM small caps can appear in plain text boxes, blocks, table
cells and grids, including bold text with standard ligatures disabled.
While composing a document, the renderer keeps one verified NewCM10 file
in a buffer of at most 1 MiB. If another style intervenes before the
renderer needs a second subset of a face, it can keep up to four verified
files, at most 4 MiB in total. In this mode it releases a file after
embedding its third subset. It clears the buffers before pagination.
Each fresh read still verifies the entire file. This cache is local to
one render and applies only to the optional NewCM10 text files.

For ordinary NewCM text, Typst selects the bold face for a semibold
request. Native rendering also supports nonnegative tracking, including
when ligatures are disabled. For example, the following label uses the
same glyph spacing and bold font as a `grid-cv` section title.

```typst
#set text(font: "New Computer Modern", ligatures: false)
#text(size: 10pt, weight: "semibold", tracking: 0.8pt, upper("Profile"))
```

Tracked NewCM text inside links, lists, headings, table cells or justified
paragraphs still goes to Typst.

Single-line contact links can use `#show link: underline`. The renderer reads
the underline position and thickness from the font, then intersects the
line with the selected glyph outlines at runtime. The outline reader accepts
only the Type 2 operations needed by the verified NewCM10 faces. It limits
each glyph to 4,096 instructions, ten nested subroutines and 16 intersections.
Unsupported contours, wrapped labels, mixed styles and custom underline
settings fall back to Typst. Native SVG previews request the matching
ligature and small caps settings from the browser.

NewCM supports justified bullet lists, including the nested triangle
marker from Libertinus Serif. A short, unbroken link label in a bullet
can move to a later line with its annotation and underline. A NewCM
link without an underline can wrap in a justified paragraph or bullet
when the label uses one style. The PDF has a separate hit rectangle for
each fragment, including any hyphens inserted during line breaking.
A padded label can span up to eight lines of the same paragraph.
Rows such as `*Project* #h(1fr) #link("https://example.org")[Home]`
can render natively when their text fits on one line.

The PDF retains the CFF subroutines and component glyphs. A small document
using all four text variants can therefore be over 500 KiB. Use Typst when
smaller PDF size or wider language support is important.

## Language and quotation marks

For Latin text in the four standard Libertinus Serif styles, paragraph-level
`#set text(script: "latn")` and `#set text(script: "grek")` use the same
substitutions and pair positioning under English and Romanian. This also
covers the Romanian cedilla example when IBM Plex Sans is missing from
a bundled-only environment. In an installed IBM Plex Sans face the script
can change the glyph. Other scripts, fonts, mixed alphabets and local
overrides require Typst. Use `#set text(script: auto)` to reset the setting.

Use `#quote[Plain words]` or `#quote("A title")` for localized quotation
marks. An inline text attribution stays hidden. A block quote adds a
one-em inset on both sides and right-aligns a visible attribution.
Quote marks default to off for blocks. You can override that default
with `quotes: true`.

```typst
#let title = "A brief history"
#let article = link("https://example.org/article")[#quote(title)]
Read #article.
#quote(block: true, attribution: [An editor])[Check the sources.]
```

Use `#set quote(block: true)` to make subsequent quotations blocks.
The body may wrap to eight lines and the optional attribution must
fit one line. A block can use `#show quote: set align(center)` and
`#show quote: set pad(x: 2em)`. Nested quotations, rich markup,
citation labels and more complex block layouts delegate to Typst.

For a small caps section, use `#show: smallcaps` or
`#show: smallcaps.with(all: true)` at a paragraph boundary. The same
font, glyph and layout restrictions apply as for `#smallcaps`.

Set `#set text(lang: "de")` for German quotes such as „Text“. French
guillemets include narrow no-break spaces. `region: "CH"` selects Swiss
variants for German and French. The native language codes are

```text
en de cs da sk sl et is lt lv fr gl it la es hu
pl ro ru uk el hr bg bs pt ca eu ga cy mt eo be
```

The CJK paragraph path also accepts `zh` and `ja` as described above.
The native path accepts a direct `#context text.lang` read. To disable
smart quotes, use `#set smartquote(enabled: false)`. The `alternative`
setting switches to a locale's other quote style when available.
Custom quote pairs accept two printable characters or an array of two
short strings with up to four UTF-8 bytes per side. For instance,

```typst
#set smartquote(quotes: (single: ("[[", "]]"), double: "()"))
'word' "example"
```

When a line breaks at a hard hyphen, Czech, Croatian, Polish, Portuguese
and Slovak repeat the hyphen on the next line. Spanish does this when
the next word starts with a lowercase letter. The repeated mark keeps
the original style. A space immediately inside a guillemet pair stays
with the quotation. Very narrow lines requiring compressed interior
spaces use Typst.

Language selection has the same glyph limits as untagged text. Apart from
French and English, justification across lines requires Typst. Some installed
fonts need language-specific substitutions. The default engine also delegates
complex context expressions and scripts that need additional shaping.

## Text options, small caps and scripts

Libertinus Serif supports `overhang` and solid text outlines in both ragged
and justified paragraphs. For example, `#text(stroke: 0.04em + red)[Title]`
draws a red outline while keeping the current fill. Stroke widths in em
follow the text size. `stroke: none` clears an inherited outline. Paint and
thickness dictionaries are supported. Custom dashes and joins use Typst.

The `top-edge` and `bottom-edge` settings affect the height of each line,
including text inside a plain rectangle, block or box. The upper edge can be
`"ascender"`, `"cap-height"`, `"x-height"`, `"baseline"` or `"bounds"`. The
lower edge can be `"baseline"`, `"descender"` or `"bounds"`. Lengths are
measured from the baseline with positive values pointing up. For example,
`#text(top-edge: 0.75em, bottom-edge: -0.25em)[Typst]` occupies one em.
The line uses the largest ascent and depth among its words.

Named metrics and lengths work with the bundled serif and mono faces.
The serif faces also support glyph bounds measured after wrapping.
The mono faces lack separate cap and x heights, so both use the ascender.
With the verified NewCM10 fonts, ordinary Latin text supports a positive
length for `top-edge` and a nonnegative length for `bottom-edge`. The
latter adds no depth below the baseline. For example, `#set text(top-edge:
0.7em, bottom-edge: 0.2em, hyphenate: true)` works in justified paragraphs
with inline math. Numbered displays also apply the top edge to the tag.
The same measurements carry through simple grids and table captions.

Other combinations of edge settings with justification, alternate glyphs,
external fonts or equations use Typst. The same applies to equations
inheriting a text stroke, shifted baseline or scaled text.

Ordinary, non-justified Libertinus Serif paragraphs also support `baseline`,
`kerning` and `ligatures`. Positive baseline lengths move text
down without changing line height. Turning off ligatures leaves contextual
glyphs such as the shorter *f* before *i* in place.

```typst
#text(baseline: 2pt)[lowered] #text(kerning: false)[AVA]
#text(ligatures: false)[office] #text(slashed-zero: true)[010]
#smallcaps[Project] #smallcaps(all: true)[NASA]
Revenue#sub[yearly] and 1#super[st] place
N#sub(typographic: false)[1]
#let affiliations = ("1", "2")
*Rivera#super[#affiliations.join(",")], Chen#super[3]*
```

Small caps and typographic scripts each use four Libertinus Serif
subsets for regular, bold, italic and bold italic. Each group shares a
Unicode map. Slashed zero uses the matching script subset. PDF embedding
preserves the original text and case, including ligatures. The SVG preview
requests the corresponding browser font features.

For a plain script such as `#super[st]`, the renderer checks whether the
font supplies dedicated glyphs for the entire text. If any glyph is missing,
or `typographic: false` is set, the renderer scales the whole item and
shifts its baseline. The defaults come from the font, including the
horizontal offset for synthesized italic scripts. The `size` and `baseline`
length options override the scale and vertical shift. An author marker
can contain a single interpolated number or a string of digits and commas.
For example, `1,2` uses scaled text because the fonts lack a dedicated
superscript comma. Justified script lines that would wrap use Typst.

Small caps cover printable ASCII, precomposed Latin-1 letters and selected
punctuation. For example, `strong(smallcaps[Trainset])` and
`smallcaps[TGV Réseau]` can appear in ordinary grid and table cells.
A transformed heading can use `pad` with a single line of `#smallcaps`,
even under `par(justify: true)`. Semibold, combining marks, nondefault
languages and justified wrapping with small caps still require Typst.
Slashed zero covers printable ASCII. Plain scripts support letters, digits,
spaces and simple punctuation. Complex markup in scripts, overlapping
substitutions, installed fonts, and layouts
requiring additional shaping or justification can require Typst. The same
63-style limit covers weight, spacing and text feature settings.

## Numerals and stylistic sets

For upright Libertinus Serif Regular in ordinary paragraphs, the native
renderer can combine old-style and proportional digits. A separate PDF
subset carries those forms, the first two `alternates` choices, stylistic
sets 1 through 7 and simple numeric fractions. Copying the text yields the
original digits, slash and letters. The SVG preview requests the OpenType
features from the browser's installed font.

```typst
#text(number-type: "old-style", number-width: "proportional")[2026]
#text(stylistic-set: (1, 2, 3))[Ä Ö Ü J K R ß]
#text(alternates: true)[J & K]
#text(fractions: true)[1/2 33/44]
```

Use `auto`, `"lining"` or `"tabular"` to reset the respective numeral
option. Apply `fractions` locally. This font also raises digits followed
by another digit when the feature is active, even without a slash.
Native fraction tokens accept one to twelve digits on each side of a
single ASCII slash. Complex fractions, show-set transformations,
unsupported characters and combinations with small caps or slashed zero
can require Typst.

For the bundled serif family, `style: "oblique"` selects its italic
face. A `stretch` ratio between 50% and 200% still selects the same
width because that family supplies one width. Explicit requests for
other families can trigger delegation.

## Weights, tracking, spacing and hyphenation

The native engine accepts the nine standard Typst weight names and integer
weights from 100 through 900 in ordinary Libertinus Serif paragraphs. It
applies strong emphasis before choosing the nearest available face. Weights
through 500 use regular, 501–649 use semibold and 650 up use bold. Both
upright and italic semibold use the primary Latin encoding. They share the
PDF Unicode map with regular and bold.

```typst
#text(weight: "semibold")[Read this first.]
#text(weight: 600, style: "italic")[A second note.]
```

Custom weights in installed fonts, supplementary alphabets, nested strong
emphasis, and layouts with unsupported spacing or kerning use Typst.

The native engine supports spacing in ordinary non-justified Libertinus
Serif paragraphs. Tracking adds a length between shaped glyphs. Word
spacing accepts a length or a percentage of the font’s space width.

```typst
#set text(tracking: 0.05em, spacing: 120%)
This line uses both settings.
#text(tracking: 0pt)[This span restores normal letter spacing.]
```

Styles resolve relative lengths at the current text size. For tracking in
integral thousandths of an em at fractional point positions, the PDF writer
can combine tracking and kerning into one adjustment per glyph. This limits
rounding drift and increases PDF size for heavily tracked text. Other runs
use compact character and word spacing. The SVG preview sets the equivalent
attributes. Spacing on list items, tables, links, decorated text, raw
text, additional encodings or justified paragraphs can require Typst.
Non-positive word gaps and over 63 distinct lettering settings per document
also use Typst.

English `hyphenate: auto` follows `par(justify: ...)`. Set
`hyphenate: false` to disable discretionary hyphens in justified text.
With `hyphenate: true`, ordinary left, centered or right-aligned English
paragraphs use the last break that fits. Complex paragraphs combining
hyphenation with equations, manual spacing, lists or mixed languages can
require Typst.

## Justification and hyphenation

In the standard Libertinus Serif and New Computer Modern faces, a no-break
space (U+00A0 or `~`) stretches and shrinks like an ordinary space. It
cannot end a line. Simple numbered references such as `See @table.` use
the same adjustment between the supplement and number. In regular text
the PDF link spans the adjusted text, even after a justified line break.
A fixed `#h` touching an ordinary space can still require Typst when the
paragraph wraps.

Optimized line breaking accounts for both sides of an em dash between
words or numbers, and for breaks after an en dash. A pair of letters on
opposite sides of a break has no kerning across the line boundary.

Long words use overlapping windows of up to 60 letters. Both sides of a
candidate break retain enough context for the longest pattern in the
English or French dictionary. A word containing digits stays intact.
When a winning path through a uniform paragraph contains a near tie, the
optimizer can recheck it by summing advances within each line in Typst's
raw length units (127 per point). This keeps repeated phrases in the same
order as Typst when multiple orders have the same mathematical cost.
A replay exceeding four million glyph and line visits or a nearly tied
break inside a repeated long word delegates to Typst.
For automatic hyphenation, the PDF draws a normal hyphen and preserves the
soft hyphen U+00AD for extraction. A U+00AD typed directly in the source
uses Typst.

The native paragraph optimizer uses the selected font's own advances,
kerning and space widths. English text can wrap in static TrueType and
CFF faces, including New Computer Modern. Ligatures can split and reshape
across a discretionary break. French patterns support ordinary Libertinus
Serif and New Computer Modern text. French guillemets with narrow spaces
still need an encoding that contains those spaces.

In optimized paragraphs the renderer can shape adjacent words as one
run when the font has no space kerning. At a change of style it keeps a
TrueType space with the following word when they share a line. This
preserves the PDF reader's rounded space advance. A wrap discards the
space. The line breaker reuses its temporary buffers between paragraphs
and releases oversized buffers at the end of a paragraph.

Wrapping a paragraph containing a kerned space, a nonbreaking space or a
word split across external styles can require Typst. The same applies
to hard hyphens mixed with automatic breaks in a TrueType font with
fractional widths. Links and some inline objects in justified paragraphs
also require Typst.

The English and French Liang patterns come from
[hypher `181f0a9`](https://github.com/typst/hypher/tree/181f0a97bdb938b42f5557cf48cd57a38d24ae77).
The generated tables retain the English distribution notice and the French
MIT license. With this revision checked out under `$HYPHER`, regenerate
both tables and check glyph positions and 144 dpi rendering as follows.

```sh
python3 scripts/generate_hyphens.py "$HYPHER/patterns/hyph-en-us.tex" "$HYPHER/patterns/hyph-fr.tex"
TYPRST_TEST_NEWCM_DIR=/path/to/typst-assets-0.15.1/files/fonts python3 scripts/check_external.py --pixels
```

The checker uses PyMuPDF and NumPy. It always checks French in Libertinus
Serif and includes DejaVu Sans and Serif when available. Omit
`TYPRST_TEST_NEWCM_DIR` to skip the New Computer Modern cases.

## Regeneration and tests

From the checkout root, use Typst 0.15.1 on `PATH`, fontTools 4.61.1 and
zlib 1.3.2 for byte-for-byte regeneration. The checked-in assets include
the fixed lorem prefix and [font license notices](../blood/NOTICE).
The [math subset notice](../blood/NOTICE.math) records the source font's
checksum, licensing and modifications.

```sh
work=$(mktemp -d)
curl -fsSL https://static.crates.io/crates/typst-assets/typst-assets-0.15.1.crate -o "$work/fonts.crate"
echo "bcee505dac6702dd1c5e65aa2e94a6179d19ee09e2e5637d7313db91765dc4e0  $work/fonts.crate" | sha256sum -c -
tar -xzf "$work/fonts.crate" -C "$work"
python3 -m venv "$work/venv"
"$work/venv/bin/python" -m pip install fonttools==4.61.1
"$work/venv/bin/python" scripts/generate_assets.py "$work/typst-assets-0.15.1" --check
"$work/venv/bin/python" scripts/generate_text.py "$work/typst-assets-0.15.1" --check
"$work/venv/bin/python" scripts/generate_fallback.py "$work/typst-assets-0.15.1" --check
"$work/venv/bin/python" scripts/generate_modern.py --check
TYPRST_TEST_NEWCM_DIR="$work/typst-assets-0.15.1/files/fonts" \
  TYPRST_BIN=./typrst "$work/venv/bin/python" scripts/test_fonts.py
```

Omit `--check` to regenerate `blood/assets.blood` and `blood/NOTICE` from
`generate_assets.py`, `blood/text_assets.blood` from the additional Libertinus
encodings in `generate_text.py`, `blood/fallback_assets.blood` from the
marker and Arabic subsets in `generate_fallback.py`, or `blood/modern_codes.blood` from the Latin
sequences in `generate_modern.py`. Keep
`blood/NOTICE.math` with the regenerated assets. Poppler's
`pdffonts` and `pdftotext` enable additional checks. For nonstandard test
installations, point `TYPRST_TEST_FONT_DIR` at the DejaVu TTF directory and
`TYPRST_TEST_OTF` at NimbusRoman-Regular.otf.

## Measuring the font path

Use a private cache to distinguish a cold index from a warm index. With
DejaVu Sans installed, run the following from the checkout.

```sh
work=$(mktemp -d)
export XDG_CACHE_HOME="$work/cache"
./typrst fonts -v >/dev/null
./typrst fonts -v >/dev/null
printf '%s\n' '#set text(font: "DejaVu Sans")' 'AVA To Way office efficient ship façade.' > "$work/one.typ"
./typrst bench "$work/one.typ" -n 41 --json
```

A paired experiment on a shared four-CPU Linux VM compared Blood 0.0.20
release builds at `--opt 2`. The baseline opened all selected family variants
up front and rechecked the index for each family. The new renderer loads
styles on demand and keeps a checked copy of the index until the render ends.
It also reuses identical rows in the first single-subtable GPOS class lookup.
Each trial measured 41 short renders or nine larger renders, including PDF
generation and excluding CLI startup and file writes. These are medians over
nine alternating warm-cache trials on one CPU.

| Input | Baseline | On demand |
| --- | ---: | ---: |
| DejaVu Sans, regular | 0.699 ms | 0.179 ms |
| Nimbus Roman, regular | 0.377 ms | 0.136 ms |
| Latin Modern Roman, regular | 0.397 ms | 0.143 ms |
| DejaVu Sans, all four styles | 0.744 ms | 0.653 ms |
| Nimbus Roman, all four styles | 0.365 ms | 0.365 ms |
| Six families, five uses each | 3.944 ms | 0.834 ms |
| DejaVu Sans, 232 KiB with ligatures | 3.869 ms | 3.673 ms |
| Nimbus Roman, 232 KiB with ligatures | 4.935 ms | 4.958 ms |
| DejaVu Sans, 621 KiB mixed styles | 10.089 ms | 10.482 ms |
| Nimbus Roman, 621 KiB mixed styles | 11.597 ms | 12.117 ms |

Short documents benefited most. The two largest mixed-style samples ran
about 4% slower. The result varied under load. A run during concurrent
builds took 2–5% more process CPU time on those samples. A later CPU
comparison was within 2% of baseline. No sustained improvement was clear
for large mixed-style inputs.

Both builds produced identical PDFs in all ten cases. The six-family sample
used DejaVu Sans and Serif, Nimbus Roman and Sans, Latin Modern Roman and
Liberation Sans. For other inputs, run [hillclimb.py](../scripts/hillclimb.py)
with `--mode core --identical` and one `--binary name=path` per build.

With 471 installed faces, the median index time across 29 paired runs was
5.03 → 4.93 ms cold and 0.28 → 0.22 ms warm. The cold difference was small
compared with run-to-run variation. Six repeating families needed 42 path
status calls instead of 227 on a warm index. Keeping the index for the render
costs memory, about 60 KiB here.

A separate comparison checked all 65,536 byte-pair advances for each of
423 supported font files. Every entry matched. Preparing the GPOS tables
took 31.1 → 20.7 µs for DejaVu Sans and 27.6 → 16.2 µs for DejaVu Serif.
Explicit pair lists in Nimbus Roman and Latin Modern Roman changed by
less than 3%. An experimental single-pass Latin shaper sped up some
ligature-heavy samples but slowed mixed-style text in others, so the
ordinary substitution path remains in use.

### New Computer Modern subsets

A separate Linux experiment compared one reusable file buffer with the
adaptive cache. Both Blood release builds included the same timing probes.
Each median represents 51 paired fresh CLI processes in randomized order on
one CPU with a warm filesystem. Process CPU includes startup and PDF output
to a pipe or `/dev/null`. The output PDFs were identical.

| NewCM10 text | File reads | CPU before → after | Peak RSS before → after |
|---|---:|---:|---:|
| Regular | 1 → 1 | 3.82 → 3.68 ms | 6,372 → 6,336 KiB |
| Four ordinary styles | 4 → 4 | 8.62 → 7.73 ms | 7,536 → 7,720 KiB |
| All three subsets together for each style | 4 → 4 | 11.77 → 11.55 ms | 11,352 → 11,432 KiB |
| All four styles together for each subset | 12 → 7 | 20.22 → 16.16 ms | 12,992 → 12,736 KiB |
| Nine interleaved style and subset choices | 7 → 6 | 12.19 → 12.10 ms | 10,328 → 11,904 KiB |

Grouping by subset saved 20% process CPU here and 26% in an unpinned repeat.
Timings varied under concurrent builds, especially for short inputs. Smaller
differences with unchanged read counts were inconsistent. The last sample
used about 1.5 MiB more memory with little CPU benefit. It requested regular,
bold, small-caps bold, italic, small-caps italic, all-small-caps bold,
all-small-caps regular, bold italic and all-small-caps italic in that order.

To reproduce the 12-subset case, save this as `subsets.typ` with the three
lines of text in one paragraph.

```typst
#set text(font: "New Computer Modern")
Normal *Bold* _Italic_ *_Both_*
#smallcaps[Normal] *#smallcaps[Bold]* _#smallcaps[Italic]_ *_#smallcaps[Both]_*
#smallcaps(all:true)[Normal] *#smallcaps(all:true)[Bold]* _#smallcaps(all:true)[Italic]_ *_#smallcaps(all:true)[Both]_*
```

Set `TYPRST_NEWCM_DIR` as described above. On Linux, check counts with
`strace` separately from timing an untraced build.

```sh
./typrst build subsets.typ --engine native -o - >/dev/null
strace -s 4096 -e openat -o "$work/trace" ./typrst build subsets.typ --engine native -o - >/dev/null
grep -c 'NewCM10-.*otf' "$work/trace"
```

### Repeated single-word emphasis

Once an external face is loaded, short emphasized words in ordinary Latin
prose can use its existing widths and pair table directly. Labels, links,
custom spacing, and fonts with kerning around spaces use the full path.
There is no extra file or persistent cache for this optimization.

A 164 KiB sample started with `Start *alpha* _omega_ current ` followed by
200 paragraphs of `Lorem *strong* ipsum _doler_ sit *a* _cat_ ` repeated 19
times each. The two builds produced identical PDFs. In 11 paired trials of
`bench -n 19` on one CPU, median process CPU per render fell from 7.89 to
5.23 ms for DejaVu Sans and from 15.68 to 9.47 ms for New Computer Modern.
In a separate unpinned run the savings were 34% and 23%. DejaVu Sans
still allocated 115 times per render. NewCM used one more allocation
for its file buffer list. These measurements apply to dense emphasis.
Plain prose and short mixed passages had more variable results.
