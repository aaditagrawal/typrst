// Training input for `make optimized` (scripts/optimize.py). It exists to run many parts of the engine in
// roughly the proportions of real templates: scripting, show rules, justified text, math, tables, drawings,
// counters and references, a bibliography, code, images and a plugin. What it shows has no meaning.

#let accent = rgb("#2a4d8f")
#set document(title: "Training", author: "typrst")
#set page(
  paper: "a4",
  margin: (x: 2.2cm, y: 2.5cm),
  header: context if counter(page).get().first() > 1 [
    #let before = query(selector(heading.where(level: 1)).before(here()))
    #smallcaps(if before.len() > 0 { before.last().body } else [Training]) #h(1fr) #counter(page).display("1 / 1", both: true)
    #line(length: 100%, stroke: 0.4pt + gray)
  ],
)
#set text(size: 10.5pt, lang: "en")
#set par(justify: true, leading: 0.6em, first-line-indent: 1em)
#set heading(numbering: "1.1")
#set math.equation(numbering: "(1)")
#show heading.where(level: 1): it => { pagebreak(weak: true); block(below: 1em, text(fill: accent, size: 1.3em, it)) }
#show heading.where(level: 2): set text(fill: accent.darken(20%))
#show link: underline
#show "typrst": name => box(emph(name))
#show regex("\b[A-Z]{3,}\b"): it => text(tracking: 0.05em, size: 0.9em, it)
#show figure.caption: it => [*#it.supplement #context it.counter.display()*: #it.body]
#show raw.where(block: true): it => block(fill: luma(245), inset: 8pt, radius: 3pt, width: 100%, it)

// Deterministic pseudo-random numbers.
#let rand(seed) = calc.rem(seed * 1103515245 + 12345, 2147483648)
#let numbers(seed, n) = {
  let out = ()
  let s = seed
  for _ in range(n) { s = rand(s); out.push(calc.rem(calc.quo(s, 65536), 1000)) }
  out
}
#let words = "the measure of a page depends on how many characters fit into its lines and an even texture needs careful hyphenation where long expressions such as internationalization interoperability or characterization would otherwise leave uncomfortable gaps between neighbouring words especially in narrow columns".split(" ")
#let prose(seed, n) = {
  let out = ()
  let start = true
  for (i, x) in numbers(seed, n).enumerate() {
    let w = words.at(calc.rem(x, words.len()))
    if start { w = upper(w.first()) + w.slice(1) }
    start = calc.rem(x, 13) == 0
    out.push(if start { w + "." } else if calc.rem(x, 17) == 0 { w + "," } else { w })
  }
  out.join(" ") + "."
}
#let styled(seed, n) = for (i, part) in prose(seed, n).split(". ").enumerate() {
  if calc.rem(i, 4) == 1 [_#part._ ] else if calc.rem(i, 4) == 2 [*#part.* ] else [#part. ]
}

// A record type with methods, as templates write them.
#let item(name, price, ..tags) = (name: name, price: price, tags: tags.pos(), total: self => self.price * 1.2)
#let stock = range(40).map(i => item("Part " + str(i), calc.rem(i * 37, 91) + 0.5, "a" + str(calc.rem(i, 3)), "b"))
#let by-tag = stock.fold((:), (acc, x) => { acc.insert(x.tags.first(), acc.at(x.tags.first(), default: ()) + (x,)); acc })
#let seen = state("seen", ())
#let note(body) = { counter("note").step(); seen.update(s => s + (body,)); context super(counter("note").display("a")) }

// Drawings from closed-over coordinates, like plotting packages.
#let plot(width, height, ..series) = box(width: width, height: height, stroke: 0.5pt + gray, {
  let all = series.pos().flatten()
  let top = calc.max(..all)
  for x in range(1, 5) { place(dx: width * x / 5, line(angle: 90deg, length: height, stroke: (paint: silver, dash: "dotted"))) }
  for (k, ys) in series.pos().enumerate() {
    let paint = color.map.rainbow.at(calc.rem(k * 60, 256))
    let at(i) = (width * i / (ys.len() - 1), height * (1 - ys.at(i) / top))
    place(curve(stroke: 1pt + paint, curve.move(at(0)), ..range(1, ys.len()).map(i => {
      let (x0, y0) = at(i - 1)
      let (x1, y1) = at(i)
      curve.cubic(((x0 + x1) / 2, y0), ((x0 + x1) / 2, y1), (x1, y1))
    })))
    for i in range(ys.len()) { let (x, y) = at(i); place(dx: x - 1.5pt, dy: y - 1.5pt, circle(radius: 1.5pt, fill: paint)) }
  }
})

#align(center)[#text(1.8em, weight: "bold", fill: accent)[Training document] \ #datetime(year: 2025, month: 1, day: 2).display("[day] [month repr:long] [year]")]
#outline(depth: 2)

#for chapter in range(1, 7) [
  #[#heading[Chapter #numbering("I", chapter)] #label("ch-" + str(chapter))]

  #styled(chapter * 7, 130) #footnote[See #ref(label("ch-" + str(chapter))) and #link("https://example.org/" + str(chapter))[the page]. #prose(chapter, 12)]

  #styled(chapter * 11, 160) As shown in #ref(label("eq-" + str(chapter))), #note[remark #chapter] typrst follows @doe and @roe[p. #chapter].

  == Lists and text

  #for k in range(4) [
    - #prose(chapter * 31 + k, 22)
      + #styled(chapter * 5 + k, 14)
      + #strong(prose(k + 3, 5)) with `inline code` and "quotes" --- and dashes.
  ]
  / Term: #prose(chapter * 3, 18)

  #columns(2, gutter: 1em)[#set par(first-line-indent: 0pt); #set text(9pt); #prose(chapter * 13, 170) \ #text(lang: "de")[Die Silbentrennung zusammengesetzter Wörter in schmalen Spalten verändert den Zeilenumbruch erheblich.]]

  == Mathematics

  $ integral_0^infinity e^(-x^2) dif x = sqrt(pi) / 2 quad sum_(k=1)^n k^2 = (n (n + 1) (2 n + 1)) / 6 $
  #[#math.equation(block: true, $ A = mat(1, 2, dots.h, n; 0, 1, dots.h, n - 1; dots.v, dots.v, dots.down, dots.v; 0, 0, dots.h, 1) quad f(x) = cases(x^2 "if" x > 0, 0 "otherwise") $) #label("eq-" + str(chapter))]
  With $alpha_i in RR^n$, $lim_(n -> oo) a_n = hat(a)$ and $norm(bold(v))_2 <= abs(vec(1, 2, 3))$, #styled(chapter * 17, 40)

  == Tables

  #figure(caption: [Stock of chapter #chapter], table(
    columns: (auto, 1fr, 1fr, auto), align: (left, center, center, right), inset: 5pt,
    fill: (_, y) => if y == 0 { accent.lighten(70%) } else if calc.odd(y) { luma(248) },
    table.header[*Name*][*Tag*][*Numbers*][*Price*],
    ..stock.slice(chapter, chapter + 14).map(x => (x.name, x.tags.join(", "), numbers(chapter, 3).map(str).join(" "), str(calc.round((x.total)(x), digits: 2)))).flatten(),
    table.cell(colspan: 3)[Sum], strong(str(by-tag.at("a1").map(x => x.price).sum())),
  ))

  == Drawings

  #figure(caption: [A plot], grid(columns: 2, gutter: 1em,
    plot(7cm, 3.5cm, numbers(chapter, 14), numbers(chapter + 9, 14), numbers(chapter + 20, 14)),
    stack(dir: ltr, spacing: 4pt, ..range(5).map(i => rotate(i * 12deg, rect(width: 14pt, height: 30pt + i * 4pt, radius: 3pt, fill: gradient.linear(accent, red.lighten(i * 15%), angle: i * 20deg))))),
  ))

  #block(breakable: false, stroke: (left: 2pt + accent), inset: (left: 8pt, y: 4pt))[#styled(chapter * 23, 45)]

  == Code

  ```rust
  // A function with a comment.
  fn main() -> Result<(), Error> {
      let values: Vec<u64> = (0..10).map(|x| x * 2).collect();
      println!("{:?} {}", values, "text"); // done
      Ok(())
  }
  ```
  ```python
  def area(radius: float = 1.0) -> float:
      """Return the area."""
      return 3.14159 * radius ** 2
  ```
]

= Images and data

#let drawing = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 60'><defs><linearGradient id='g'><stop offset='0' stop-color='#246'/><stop offset='1' stop-color='#fa4'/></linearGradient><filter id='b'><feGaussianBlur stdDeviation='2'/></filter></defs><rect width='100' height='60' fill='url(#g)'/><circle cx='30' cy='30' r='18' fill='white' opacity='0.6' filter='url(#b)'/><path d='M10 50 C 30 0 60 60 90 10' fill='none' stroke='black' stroke-width='2' stroke-dasharray='6 3'/></svg>"
#image(bytes(drawing), width: 6cm)
#image(bytes(range(64 * 64 * 3).map(i => calc.rem(i * 7, 256))), format: (encoding: "rgb8", width: 64, height: 64), width: 3cm)
#let data = json(bytes(json.encode(stock.map(x => (name: x.name, price: x.price)))))
#data.filter(x => x.price > 40).sorted(key: x => -x.price).map(x => [#x.name: #x.price]).join([; ])

#context [#seen.final().len() remarks, #query(figure).len() figures.]

// A plugin that computes a checksum of its argument 200 times.
#let checksum = plugin(bytes((
  0, 97, 115, 109, 1, 0, 0, 0, 1, 15, 3, 96, 2, 127, 127, 0, 96, 1, 127, 0, 96, 1, 127, 1, 127, 2, 110, 2, 9, 116,
  121, 112, 115, 116, 95, 101, 110, 118, 41, 119, 97, 115, 109, 95, 109, 105, 110, 105, 109, 97, 108, 95, 112, 114,
  111, 116, 111, 99, 111, 108, 95, 115, 101, 110, 100, 95, 114, 101, 115, 117, 108, 116, 95, 116, 111, 95, 104, 111,
  115, 116, 0, 0, 9, 116, 121, 112, 115, 116, 95, 101, 110, 118, 42, 119, 97, 115, 109, 95, 109, 105, 110, 105, 109,
  97, 108, 95, 112, 114, 111, 116, 111, 99, 111, 108, 95, 119, 114, 105, 116, 101, 95, 97, 114, 103, 115, 95, 116,
  111, 95, 98, 117, 102, 102, 101, 114, 0, 1, 3, 2, 1, 2, 5, 3, 1, 0, 1, 7, 14, 2, 6, 109, 101, 109, 111, 114, 121, 2,
  0, 1, 102, 0, 2, 10, 119, 1, 117, 1, 3, 127, 65, 0, 16, 1, 65, 133, 42, 33, 1, 3, 64, 65, 0, 33, 3, 2, 64, 3, 64,
  32, 3, 32, 0, 79, 13, 1, 32, 1, 65, 33, 108, 32, 3, 45, 0, 0, 115, 33, 1, 32, 3, 65, 1, 106, 33, 3, 12, 0, 11, 11,
  32, 2, 65, 1, 106, 34, 2, 65, 200, 1, 73, 13, 0, 11, 65, 0, 33, 3, 3, 64, 32, 3, 32, 1, 32, 3, 65, 2, 116, 118, 65,
  15, 113, 65, 225, 0, 106, 58, 0, 128, 8, 32, 3, 65, 1, 106, 34, 3, 65, 8, 73, 13, 0, 11, 65, 128, 8, 65, 8, 16, 0,
  65, 0, 11,
)))
#str(checksum.f(bytes(prose(5, 400)))) #str(checksum.f(bytes(prose(6, 400))))

#bibliography(bytes("@article{doe, title={Measures of Pages}, author={Doe, Jane and Smith, John}, journal={Journal of Lines}, year={2020}, volume={3}, pages={1--9}}
@book{roe, title={On Columns}, author={Roe, Richard}, publisher={Example Press}, year={1999}}"), style: "ieee")
