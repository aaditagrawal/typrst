#set page(paper: "us-letter", margin: (x: 36pt, y: 30pt))
#set text(font: "Latin Modern Roman", size: 11pt)
#set par(leading: 3pt, spacing: 4pt)
#show link: set text(fill: blue)
#let bl(body) = [#text(weight: "bold")[#body]]
#let section(title) = [
  #block(above: 7pt, below: 2pt)[#bl[#upper(title)]]
  #line(length: 100%, stroke: 0.4pt)
]
#let bullet(body) = [#block(inset: (left: 10pt))[#place(left, dx: -10pt)[•]#body]]
#let achievement(role, dates) = [#bl[#role]#h(1fr)#dates]

#align(center)[#text(size: 20pt, weight: "bold")[Alex Sample]]
#align(center)[#link("mailto:alex@example.org")[Email] | #link("https://example.org")[Portfolio]]
#section[Experience]
#achievement([Compiler engineer], [2023–2026])
#bullet[Reduced compile time from 40 ms #sym.arrow.r 9 ms.]
#bullet[Shipped the _Atlas_ renderer.]
#section[Education]
#achievement([Example University], [2023])
