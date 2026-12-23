use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Project(PathBuf);

impl Project {
    fn new(name: &str, source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("typrst-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("main.typ"), source).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_typrst"))
            .current_dir(&self.0)
            .env("TYPST", self.0.join("no-such-compiler"))
            .env_remove("TYPRST_COMPAT_SOCKET")
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn native_shapes_fold_scoped_styles_and_paint_in_local_coordinates() {
    let project = Project::new(
        "shapes",
        r#"
#set page(width: 160pt, height: 180pt, margin: 10pt)
#set block(spacing: 0pt)
#set rect(width: 40% + 14pt, height: 30pt, fill: red, stroke: 2pt + blue)
#rect(stroke: green)[#place(right + bottom, square(size: 8pt, fill: black))]
#[#set rect(fill: none)
  #rect(radius: 6pt)]
#rect()
#box(width: 1fr, height: 16pt, inset: 2pt, fill: yellow)[#link("https://example.org")[A]]#box(width: 20pt, height: 16pt, fill: blue)
#line(end: (40pt, 10pt), stroke: (paint: red, thickness: 2pt, cap: "round", dash: (3pt, 4pt)))
#ellipse(width: 40pt, height: 20pt, fill: gradient.linear(red, blue))
"#,
    );
    let output = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let paths: Vec<_> = svg.lines().filter(|s| s.starts_with("<path ")).collect();
    assert_eq!(paths.len(), 8, "{paths:?}");
    assert!(paths[0].contains("M10 10 L80 10 L80 40 L10 40"));
    assert!(paths[0].contains("fill=\"#ff4136\" stroke=\"#2ecc40\" stroke-width=\"2\""));
    // The nested square aligns against the rect's 5pt inset, not the page.
    assert!(paths[1].contains("M67 27 L75 27 L75 35 L67 35"));
    assert!(paths[2].contains("M15 40 L75 40 C"));
    assert!(paths[2].contains("fill=\"none\" stroke=\"#0074d9\""));
    assert!(paths[3].contains("fill=\"#ff4136\" stroke=\"#0074d9\""));
    // A fractional box gets the remainder and uses its body's first baseline.
    assert!(paths[4].contains("M10 106.76 L130 106.76"));
    assert!(paths[5].contains("M130 100 L150 100"));
    assert!(paths[6].contains("M10 122.76 L50 132.76"));
    assert!(paths[6].contains("stroke-linecap=\"round\" stroke-dasharray=\"3 4\""));
    assert_eq!(paths[7].matches(" C").count(), 4);
    assert!(paths[7].contains("fill=\"url(#g1)\""));
    assert!(svg.contains("<stop offset=\"0\" stop-color=\"#ff4136\""));
    assert!(svg.contains("<stop offset=\"1\" stop-color=\"#0074d9\""));
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    for expected in [
        "/URI (https://example.org)",
        "/ShadingType 2",
        "/FunctionType 0",
    ] {
        assert!(pdf.contains(expected), "{expected}");
    }
}

#[test]
fn native_shapes_keep_cmyk_inks_in_pdf_and_preview_them_in_svg() {
    let project = Project::new(
        "shape-cmyk",
        r#"
#set page(width: 160pt, height: 120pt, margin: 10pt)
#set block(spacing: 0pt)
#square(fill: cmyk(0%, 100%, 0%, 0%), stroke: color.cmyk(30%, 50%, 70%, 20%))
#let ramp = gradient.linear(space: cmyk, angle: 90deg,
  (cmyk(0%, 0%, 0%, 0%), 0%), (cmyk(0%, 0%, 0%, 100%), 100%))
#rect(width: 100%, fill: ramp, stroke: gradient.linear(red, blue))
"#,
    );
    let output = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    for expected in [
        "0 1 0 0 k\n0.3019608 0.5019608 0.7019608 0.2 K",
        "/Pattern cs /G0 scn\n/Pattern CS /G1 SCN",
        "/ColorSpace /DeviceCMYK /Coords [80 80 80 50 ",
        "/FunctionType 2 /Domain [0 1] /C0 [0 0 0 0 ] /C1 [0 0 0 1 ] /N 1",
        "/ColorSpace /DeviceRGB",
        "/FunctionType 0",
    ] {
        assert!(pdf.contains(expected), "{expected}");
    }
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert!(svg.contains("fill=\"#ec008c\""));
    assert!(svg.contains("fill=\"url(#g1)\" stroke=\"url(#g2)\""));
    // 50% K is neither transparent nor the midpoint of the two sRGB colors.
    assert!(svg.contains("offset=\"0.5\" stop-color=\"#929497\""));
    assert!(svg.contains("offset=\"1\" stop-color=\"#231f20\""));
}

#[test]
fn repeat_distributes_only_the_gaps_that_fit_in_the_frame() {
    let project = Project::new(
        "repeat",
        r#"#set page(width: 60pt, margin: 10pt)
#let tile = rect(width: 8pt, height: 4pt, fill: red)
#set repeat(gap: 2pt)
#box(width: 1fr, repeat(tile))

#repeat(justify: false, tile)
#box(width: 7pt, repeat(tile))
#repeat[]"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let starts: Vec<_> = svg
        .lines()
        .filter_map(|line| {
            line.strip_prefix("<path d=\"M")?
                .split_once(' ')
                .map(|p| p.0)
        })
        .collect();
    assert_eq!(
        starts,
        ["10", "20.67", "31.33", "42", "10", "20", "30", "40"]
    );
}

#[test]
#[ignore = "requires Libertinus Serif regular and bold in TYPRST_FONT_PATHS"]
fn fractional_leaders_follow_kerned_text_and_keep_date_columns_aligned() {
    let project = Project::new(
        "leaders",
        r#"#set text(font: "Libertinus Serif")
#let row(title, date, note: []) = block({
  if type(date) == datetime { date = date.display() }
  strong(title) + h(0.5em) + box(width: 1fr, repeat[·]) + h(0.5em) + date
  if note != [] { [extra] }
})
#row([Sun Yat-Sen University], datetime(year: 2023, month: 9, day: 1))
#row([Software Development Intern], "2023-09-01")"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert!(!svg.contains("extra"));
    let mut rows = svg.split(">2023-09-01</text>");
    // These two title widths exercise both kerning and the ft ligature.
    for expected in ["190.61", "223.33"] {
        let row = rows.next().unwrap();
        let start = row
            .lines()
            .find(|line| line.ends_with(">·</text>"))
            .unwrap();
        assert!(start.contains(&format!("x=\"{expected}\"")), "{start}");
        assert!(row.lines().last().unwrap().contains("x=\"476.05\""));
    }
    assert!(rows.next().is_some());
}

fn matrix_values(values: &str) -> [f64; 6] {
    values
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

#[test]
fn native_transforms_reflow_bounds_and_preserve_the_move_footprint() {
    let project = Project::new(
        "transform-bounds",
        r#"
#set page(width: 120pt, height: 140pt, margin: 10pt)
#set block(spacing: 0pt)
#let rect = rect.with(width: 20pt, height: 10pt)
#let tile = rect(fill: red)
#rotate(2 * 45deg, reflow: true, tile)
#scale(x: -50%, y: 200%, reflow: true, tile)
#skew(ax: 45deg, ay: -45deg, reflow: true, tile)
#move(dx: 10%, dy: 25%, tile)
#tile
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let matrices: Vec<_> = svg
        .lines()
        .filter_map(|s| s.strip_prefix("<g transform=\"matrix("))
        .map(|s| matrix_values(s.split_once(')').unwrap().0))
        .collect();
    // The transformed corners include the translation that brings negative
    // extents back to the frame origin. Move percentages use the page region.
    assert_eq!(matrices.len(), 4);
    for (actual, expected) in matrices.iter().zip([
        [0., 1., -1., 0., 30., 0.],
        [-0.5, 0., 0., 2., 25., -30.],
        [1., -1., 1., 1., -50., 30.],
        [1., 0., 0., 1., 10., 30.],
    ]) {
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-8),
            "{actual:?}"
        );
    }
    assert!(svg.contains("</g>\n<path d=\"M10 90 L30 90"), "{svg}");
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("0 -1 1 0 -110 140 cm\n"));
    assert_eq!(pdf.matches(" cm\n").count(), 4);
}

#[test]
fn native_transforms_keep_origins_page_offsets_and_nested_pdf_resources() {
    let project = Project::new(
        "transform-groups",
        r#"
#set page(width: 120pt, height: 140pt, margin: 10pt)
#set text(font: "Times")
#set block(spacing: 0pt)
#set rotate(90deg, origin: top + left)
#let tile = rect(width: 20pt, height: 10pt, fill: red)
#box(rotate(tile))#box(width: 4pt, height: 10pt, fill: blue) \
#box(scale(x: 10pt, y: auto, origin: bottom + right, tile))#box(width: 4pt, height: 10pt, fill: blue)
#pagebreak()
#move(dx: 10pt, dy: 5pt, scale(200%, origin: top + left,
  rect(width: 30pt, height: 10pt, fill: gradient.linear(red, blue), inset: 0pt)[#link("https://example.org")[X]]))
End
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    // No reflow: the adjacent boxes still start 20pt from the margin.
    assert!(svg.contains("matrix(0 1 -1 0 20 0)"));
    assert!(svg.contains("matrix(0.5 0 0 0.5 15 18.575)"));
    assert_eq!(svg.matches("</g>\n<path d=\"M30 ").count(), 2);
    // SVG page 2 starts at y=150. PDF starts over in bottom-up page space.
    assert!(svg.contains("matrix(2 0 0 2 -10 -160)"));
    assert!(svg.contains("</g>\n</g>\n<text "));
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    let (_, pattern) = pdf.split_once("/Matrix [").unwrap();
    assert_eq!(
        matrix_values(pattern.split_once(']').unwrap().0),
        [2., 0., 0., 2., 0., -135.]
    );
    assert!(pdf.contains("/Rect [20 105.02 35.88 124.71 "));
    assert!(pdf.contains("(X) Tj ET\nQ\nQ\nBT"));
}

#[test]
fn native_transforms_wrap_in_the_pretransform_region() {
    let project = Project::new(
        "transform-wrap",
        r#"
#set page(width: 80pt, height: 180pt, margin: 10pt)
#set text(font: "Courier", size: 10pt)
#set block(spacing: 0pt)
#scale(200%, reflow: true)[AA BB CC DD]
#scale(50%, reflow: true)[AA BB CC DD]
#rotate(90deg, reflow: true)[AA BB CC DD]
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    // The 66pt line only fits intact in the downscaled and rotated regions.
    assert_eq!(svg.matches(">AA BB</text>").count(), 1, "{svg}");
    assert_eq!(svg.matches(">CC DD</text>").count(), 1, "{svg}");
    assert_eq!(svg.matches(">AA BB CC DD</text>").count(), 2, "{svg}");
}

#[test]
fn native_transforms_diagnose_invalid_or_unsupported_frames() {
    for (source, reason) in [
        ("#move(reflow: true)[X]", "unsupported #move"),
        ("#rotate(1deg, origin: 3pt)[X]", "unsupported #rotate"),
        ("#scale(x: auto, y: auto)[X]", "unsupported #scale"),
        ("#scale(0%)[X]", "singular"),
        ("#skew(ax: 90deg)[X]", "undefined skew"),
        ("#skew(ax: 45deg, ay: 45deg)[X]", "singular"),
        ("#rotate(45deg)[A#pagebreak()B]", "page break"),
    ] {
        let project = Project::new("bad-transform", source);
        let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
        assert!(!result.status.success(), "{source}");
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(err.contains(reason), "{err}");
        assert!(!project.0.join("main.pdf").exists());
        assert!(!project.0.join("out.svg").exists());
    }
}

#[test]
fn native_shapes_stay_inside_table_cells() {
    let project = Project::new(
        "table-shapes",
        r#"
#set page(width: 120pt, height: 90pt, margin: 10pt)
#table(columns: (50pt, 50pt), stroke: none, inset: 2pt,
  [A], box(width: 100%, rect(width: 100%, height: 10pt, fill: green)),
  box(width: 100%, height: 8pt, fill: blue), [B])
"#,
    );
    let output = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert!(svg.contains("M62 12 L108 12 L108 22 L62 22"), "{svg}");
    assert!(svg.contains("M12 26 L58 26 L58 34 L12 34"), "{svg}");
}

#[test]
fn native_curves_size_by_extrema_and_resolve_reused_segments() {
    let project = Project::new(
        "curve-size",
        r#"
#set page(width: 120pt, height: 180pt, margin: 10pt)
#set block(spacing: 0pt)
#set curve(stroke: (paint: blue, thickness: 2pt, join: "round"))
#curve(curve.quad((30pt, 60pt), (60pt, 0pt)))
#set polygon(stroke: red, fill: yellow)
#polygon((0pt, 0pt), (75%, 0pt), (0pt, 20pt))
#polygon.regular(vertices: 4, size: 20pt)
#let step = curve.line((25%, -1em), relative: true)
#set text(size: 10pt)
#curve(curve.move((0pt, 20pt)), step, step,
  curve.cubic(none, (10pt, 0pt), (20pt, 20pt), relative: true),
  curve.cubic(auto, none, (90pt, 20pt)))
"#,
    );
    let output = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let paths: Vec<_> = svg.lines().filter(|s| s.starts_with("<path ")).collect();
    assert_eq!(paths.len(), 4, "{paths:?}");
    assert!(paths[0].contains("M10 10 C30 50 50 50 70 10"));
    assert!(paths[0].contains("stroke-width=\"2\" stroke-linejoin=\"round\""));
    // The quadratic is only 30pt high despite its control point being at 60pt.
    assert!(paths[1].contains("M10 40 L85 40 L10 60 Z"));
    assert!(paths[2].contains("M24.14 74.14 L10 74.14 L10 60 L24.14 60 L24.14 74.14 Z"));
    assert!(paths[2].contains("fill=\"#ffdc00\" stroke=\"#ff4136\""));
    assert!(paths[3].contains(
        "M10 94.14 L35 84.14 L60 74.14 C60 74.14 70 74.14 80 94.14 C90 114.14 100 94.14 100 94.14"
    ));
}

#[test]
fn native_curves_keep_subpaths_and_gradient_paints_together() {
    let project = Project::new(
        "curve-paint",
        r#"
#set page(width: 150pt, height: 180pt, margin: 10pt)
#let draw = curve.with(
  fill: gradient.linear(red, yellow), stroke: 3pt + gradient.linear(blue, green),
  curve.line((60pt, 0pt)), curve.cubic(none, (50pt, 60pt), (30pt, 60pt)),
  curve.close(), curve.move((20pt, 10pt)), curve.line((40pt, 10pt)),
  curve.line((30pt, 25pt)), curve.close(mode: "straight"))
#draw(fill-rule: "even-odd")
#set square(stroke: (join: "bevel"))
#square()
"#,
    );
    let output = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert!(svg.contains("C20 70 10 10 10 10 Z M30 20 L50 20 L40 35 Z"));
    assert!(svg.contains("fill=\"url(#g1)\" fill-rule=\"evenodd\" stroke=\"url(#g2)\""));
    assert!(svg.contains("stroke-linejoin=\"bevel\""));
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert_eq!(pdf.matches("/ShadingType 2").count(), 2);
    for expected in [
        "/Pattern cs /G0 scn",
        "/Pattern CS /G1 SCN",
        "h\nB*\n",
        "2 j\n",
    ] {
        assert!(pdf.contains(expected), "{expected}");
    }
}

#[test]
fn native_shapes_reject_unsupported_paint_and_clipping() {
    for (source, diagnostic) in [
        (
            "#set square(stroke: (join: \"arcs\"))\n#square()",
            "unsupported set square",
        ),
        ("#curve(curve.line((12pt,)))", "curve.line"),
        ("#curve(curve.close(mode: \"unknown\"))", "curve.close"),
        ("#curve(curve.cubic(none, auto, (0pt, 0pt)))", "curve.cubic"),
        ("#polygon((2pt, 4pt), (1pt, false))", "unsupported #polygon"),
        (
            "#polygon.regular(vertices: 100000000)",
            "unsupported #polygon.regular",
        ),
        ("#box(clip: true)[content]", "unsupported #box"),
        ("#rect(fill: gradient.radial(red, blue))", "gradient.radial"),
    ] {
        let project = Project::new("bad-shape", source);
        let output = project.run(&["build", "main.typ", "--svg", "out.svg"]);
        assert!(!output.status.success(), "{source}");
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(err.contains(diagnostic), "{err}");
        assert!(!project.0.join("out.svg").exists());
        assert!(!project.0.join("main.pdf").exists());
    }
}

#[test]
fn imported_template_keeps_definition_and_caller_bindings_separate() {
    let project = Project::new(
        "template",
        r#"
#import "lib.typ": wrap
#let label = "caller"
#show: wrap.with(year: 2026)
#label
"#,
    );
    fs::write(
        project.0.join("lib.typ"),
        r#"
#let label = "library"
#let row(body, prefix: label) = [#upper(prefix)#h(1fr)#body]
#let wrap(body, year: 0) = [#block(inset: 4pt)[#row[#year]]#line(length: 100%)#body]
"#,
    )
    .unwrap();
    let result = project.run(&["build", "main.typ", "--compat", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    for text in [">LIBRARY<", ">2026<", ">caller<"] {
        assert!(svg.contains(text), "{svg}");
    }
    assert_eq!(svg.matches("<rect ").count(), 3); // Page, shadow and rule.
}

#[test]
fn template_filters_optional_contacts_and_replaces_only_matching_headings() {
    let project = Project::new(
        "contacts",
        r#"
#let contact(address) = {
  if address != "" { link("mailto:" + address)[#address] }
}
#let items = (contact("a@example.org"), contact(""), contact("b@example.org"))
#show heading.where(level: 2): it => [#pad(left: 2pt)[#upper(it.body)]#line(length: 100%)]
#show heading: set text(fill: blue)
#show heading.where(level: 1): it => [#it]
= Alex
#set text(size: 23pt) if false and missing
#items.filter(x => x != none).join(" | ")
#heading(level: 2)[Work]
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    for label in ["Alex", "WORK"] {
        assert!(
            svg.lines()
                .any(|line| line.contains(&format!(">{label}<"))
                    && line.contains("fill=\"#0074d9\"")),
            "{svg}"
        );
    }
    assert_eq!(svg.matches('|').count(), 1);
    assert!(!svg.contains("font-size=\"23\""));
    assert_eq!(svg.matches("<rect ").count(), 3);
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert_eq!(pdf.matches("/Subtype /Link").count(), 2);
    for expected in [
        "/URI (mailto:a@example.org)",
        "/URI (mailto:b@example.org)",
        "/Title (Alex)",
        "/Title (Work)",
    ] {
        assert!(pdf.contains(expected), "{expected}");
    }
}

#[test]
fn imported_rows_combine_conditional_paint_styled_content_and_dates() {
    let project = Project::new(
        "rows",
        r#"
#import "lib.typ" as cv: (
  period as dates,
)
#let label = "caller"
#show link: set text(fill: if false { missing } else { rgb("1234ab") })
#(cv.role("Engineer") + " | " + link("https://example.org")[Portfolio])
#h(1fr)#dates("2021", "2025")
"#,
    );
    fs::write(
        project.0.join("lib.typ"),
        r#"
#let label = "Studio"
#let role(name) = strong(label) + ": " + emph(name)
#let period(start, end) = start + " " + $dash.em$ + " " + end
"#,
    )
    .unwrap();
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    for (text, attr) in [
        ("Studio", "font-weight=\"bold\""),
        ("Engineer", "font-style=\"italic\""),
        ("Portfolio", "fill=\"#1234ab\""),
    ] {
        assert!(
            svg.lines().any(|s| s.contains(text) && s.contains(attr)),
            "{svg}"
        );
    }
    assert!(svg.contains("2021 — 2025"), "{svg}");
}

#[test]
fn cv_grid_keeps_colored_rules_and_scoped_list_indents() {
    let project = Project::new(
        "grid",
        r#"
#set page(width: 270pt, height: 300pt, margin: 20pt)
#block(width: 100%)[
  #stack(spacing: 2pt, strong("Work"), line(length: 100%, stroke: 0.6pt + rgb("802020")))
  #set list(indent: 8pt, body-indent: 3pt, marker: [!])
  #let items = ([Alpha], [Beta])
  #grid(columns: (1fr, 1fr), column-gutter: 10pt, list(..items), [#text(size: 9pt)[- Gamma]])
]
- Delta
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert!(
        svg.contains("width=\"230\" height=\"0.6\" fill=\"#802020\""),
        "{svg}"
    );
    let markers: Vec<_> = svg.lines().filter(|s| s.contains(">!<")).collect();
    assert_eq!(markers.len(), 3, "{svg}");
    assert!(markers[..2].iter().all(|s| s.contains("x=\"28\"")), "{svg}");
    assert!(
        markers[2].contains("x=\"148\"") && markers[2].contains("font-size=\"9\""),
        "{svg}"
    );
    assert!(
        svg.lines()
            .any(|s| s.contains("x=\"20\"") && s.contains(">•<")),
        "{svg}"
    );
}

#[test]
fn links_follow_line_wrapping_in_both_exports() {
    let project = Project::new(
        "links",
        r#"
#set page(width: 90pt, height: 150pt, margin: 10pt)
#show link: set text(fill: blue)
#show link: underline
#link("https://example.org/?a=1&b=2")[first second third fourth]

Plain
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert_eq!(
        svg.matches("<a href=\"https://example.org/?a=1&amp;b=2\">")
            .count(),
        2
    );
    assert_eq!(svg.matches("fill=\"#0074d9\"").count(), 2);
    assert_eq!(svg.matches("text-decoration=\"underline\"").count(), 2);
    assert_eq!(pdf.matches(" re f\n").count(), 2);
    assert_eq!(
        pdf.matches("/URI (https://example.org/?a=1&b=2)").count(),
        2
    );
    assert_eq!(pdf.matches("/Subtype /Link").count(), 2);
}

#[test]
fn decorations_keep_text_searchable_and_mark_both_exports() {
    let project = Project::new(
        "marks",
        r#"
#set underline(stroke: 2pt + blue, evade: false)
#show link: underline
#highlight(stroke: red, radius: 3pt)[#link("https://example.org")[visible]]
#hide[#strike[secret]]
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let bytes = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    assert_eq!(pdf.matches("(visible) Tj").count(), 1);
    assert_eq!(pdf.matches("/Subtype /Link").count(), 1);
    assert!(pdf.contains("/ca 0.631373") && pdf.contains("/HL gs"));
    assert!(pdf.contains("c h B Q") && pdf.contains("l S Q"));
    assert!(svg.contains("rx=\"3\" fill=\"#fffd11\" fill-opacity=\"0.631373\" stroke=\"#ff4136\""));
    assert!(svg.contains("stroke=\"#0074d9\" stroke-width=\"2\""));
    assert_eq!(svg.matches("<line ").count(), 1);
    assert!(svg.find("fill-opacity").unwrap() < svg.find(">visible<").unwrap());
    assert!(svg.find(">visible<").unwrap() < svg.find("<line ").unwrap());
    assert!(!svg.contains("secret") && !pdf.contains("secret"));
}

#[test]
fn heading_bookmarks_distinguish_typed_quotes_from_localized_marks() {
    let project = Project::new(
        "quoted-headings",
        r#"#set text(lang: "de")
= "Start"
#set smartquote(quotes: "[]")
#heading["Two *parts*"]
#show heading: it => upper(it.body)
= #smartquote()End#smartquote()
= “Literal”"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert!(svg.contains("„Start“") && svg.contains("[END]"), "{svg}");
    let bytes = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    for title in ["Start", "Two parts", "End"] {
        assert!(pdf.contains(&format!("/Title (\"{title}\")")), "{title}");
    }
    // Literal curly punctuation stays Unicode in the outline.
    assert!(pdf.contains(r"/Title (\376\377 \034\000L"));
}

#[test]
fn hidden_headings_advance_counters_and_close_outline_branches() {
    let project = Project::new(
        "hidden-headings",
        r#"#set heading(numbering: "1.1")
= Start
#heading(bookmarked: false)[Hidden]
#heading(depth: 2)[Child]
#set heading(outlined: false)
== Omitted
#heading(depth: 3, bookmarked: true)[Forced]
#set heading(outlined: true, bookmarked: false)
#show heading: it => upper(it.body)
= Secret
#heading(bookmarked: auto)[Restored]"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    for text in ["2 Hidden", "2.1 Child", "2.2 Omitted", "SECRET", "RESTORED"] {
        assert!(svg.contains(text), "{svg}");
    }
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert_eq!(pdf.matches("/Title (").count(), 4);
    let root = pdf
        .split_once("/Outlines ")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    for title in ["1 Start", "2.1 Child", "2.2.1 Forced", "4 Restored"] {
        assert!(
            pdf.contains(&format!("/Title ({title}) /Parent {root} 0 R")),
            "{title}"
        );
    }
}

#[test]
fn transformed_heading_keeps_its_bookmark_and_moves_with_the_text() {
    let project = Project::new(
        "headings",
        r#"
#set document(title: "Work", author: "Alex")
#set page(width: 240pt, height: 160pt, margin: 20pt)
#show heading: it => upper(it.body)
= Resume
#pagebreak()
#place(right + bottom, dy: -5pt)[Date]
Top#v(1fr)
== Experience
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/Title (Work) /Author (Alex)"));
    assert!(pdf.contains("/Title (Experience)"));
    assert!(pdf.contains("/Dest [5 0 R /FitH 28.51]"));
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    // The second page starts at 170pt in the SVG, including the preview gap.
    assert!(
        svg.lines()
            .any(|l| l.contains("y=\"310\"") && l.contains(">EXPERIENCE<")),
        "{svg}"
    );
    assert!(
        svg.lines()
            .any(|l| l.contains("y=\"305\"") && l.contains(">Date<")),
        "{svg}"
    );
}

#[test]
fn title_uses_captured_markup_without_becoming_a_heading() {
    let project = Project::new(
        "title",
        r#"
#let topic = "Ice"
#set document(title: [#topic _Flow_], author: ("Alex", "Sam"),
  description: [A *study*], keywords: ("glacier", "water"))
#let topic = "Water"
#show title: set align(center)
#show title: set text(size: 17pt)
#show title: set block(below: 1.2em)
#title()
#topic
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    for field in [
        "/Title (Ice Flow)",
        "/Author (Alex, Sam)",
        "/Subject (A study)",
        "/Keywords (glacier, water)",
    ] {
        assert!(pdf.contains(field), "{field}");
    }
    assert!(!pdf.contains("/Outlines"));
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let flow = svg.lines().find(|l| l.contains(">Flow<")).unwrap();
    assert!(flow.contains("font-size=\"17\"") && flow.contains("font-style=\"italic\""));
    let water = svg.lines().find(|l| l.contains(">Water<")).unwrap();
    assert!(water.contains("font-size=\"11\"") && !water.contains("bold"));
}

#[test]
fn quote_computes_amounts_and_due_date_without_typst() {
    let project = Project::new(
        "quote",
        r#"
#let entries = ((item: "Print", price: 14.25), (item: "Postage", price: 5))
#let issue = datetime(year: 2024, month: 2, day: 27)
#let due = issue + duration(days: 3)
= Estimate
Due: #due.display("[year]-[month]-[day]")

#table(columns: (1fr, auto), inset: 6pt, stroke: 0.5pt + gray,
  ..entries.map(e => ([#e.item], [#e.price])).flatten(),
  [*Total*], [#calc.round(entries.map(e => e.price).sum(), digits: 1)],
)
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    for text in ["2024-03-01", "Print", "14.25", "Postage", "Total", "19.3"] {
        assert!(svg.contains(text), "missing {text}: {svg}");
    }
}

#[test]
fn nested_numbering_continues_across_loop_iterations_and_resets_at_text() {
    let project = Project::new(
        "numbers",
        r#"
#set heading(numbering: "1.a)")
= Methods
== Sampling
#set enum(numbering: "1.a)", full: true)
3. Test
   + Run
   - Log
+ Review

/ Input: Data
#for i in range(1, 7).filter(calc.even) [+ Sample #i]
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let mut rest = svg.as_str();
    for label in [
        "1) Methods",
        "1.a) Sampling",
        "3)",
        "3.a)",
        "•",
        "4)",
        "Input",
        "Data",
        "1)",
        "Sample 2",
        "2)",
        "Sample 4",
        "3)",
        "Sample 6",
    ] {
        rest = rest
            .split_once(label)
            .unwrap_or_else(|| panic!("missing {label}: {svg}"))
            .1;
    }
}

#[test]
fn page_parity_counts_the_blank_page_on_short_paper() {
    let project = Project::new(
        "parity",
        r#"
#set page(height: 30pt)
First.
#pagebreak(to: "odd")
Third.
#pagebreak(to: "even")
Fourth.
#pagebreak(weak: true)
"#,
    );
    let result = project.run(&["build", "main.typ"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/Count 4"));
    for text in ["First.", "Third.", "Fourth."] {
        assert!(pdf.contains(text));
    }
}

#[test]
fn page_numbers_include_parity_pages_and_yield_to_explicit_footers() {
    let project = Project::new(
        "margins",
        r#"
#set page("iso-b6", margin: 30pt, header: [Lab #h(1fr) Notes],
  numbering: "i / I", number-align: right, fill: rgb("eeeeff"))
First.
#pagebreak(to: "odd")
Third.
#set page(footer: [Private])
Fourth.
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert_eq!(svg.matches("fill=\"#eeeeff\"").count(), 4);
    assert_eq!(svg.matches(">Lab<").count(), 4);
    assert_eq!(svg.matches(">Notes<").count(), 4);
    for label in ["i / IV", "ii / IV", "iii / IV", "Private"] {
        assert_eq!(svg.matches(&format!(">{label}<")).count(), 1);
    }
    assert!(!svg.contains(">iv / IV<"));
}

#[test]
fn letter_margins_use_the_physical_page_and_captured_sender() {
    let project = Project::new(
        "letter",
        r#"
#let sent = datetime(year: 2024, month: 2, day: 29)
#set document(title: [Reminder], date: sent) if type(sent) == datetime
#let first = 1
#let sender = [Alice]
#set page(width: 240pt, height: 160pt, margin: 30pt,
  header-ascent: 8pt, footer-descent: 20%,
  header: context if here().page() == first { text(size: 9pt, sender) } else [Copy #here().page()],
  footer: context [#set align(right); #counter(page).display("1 of I", both: true)],
)
#set text(size: 10pt)
#let sender = [Bob]
#show title: set text(size: 10pt)
#show title: set block(below: auto, inset: (left: 10%))
#v(12pt)
#title()
#sender
#pagebreak(to: "odd")
Third
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/CreationDate (D:20240229000000Z)"));
    assert!(pdf.contains("/ModDate (D:20240229000000Z)"));
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let line = |s: &str| svg.lines().find(|l| l.contains(s)).unwrap();
    assert_eq!(svg.matches("Alice").count(), 1);
    assert!(line("Alice").contains("y=\"22\""));
    // Auto-width title: the inset is 10% of the padded title, not the page.
    assert!(line("Reminder").contains("x=\"34.75\" y=\"48.45\""));
    assert!(line("Bob").contains("y=\"67.03\""));
    assert!(line("1 of III").contains("y=\"142.58\""));
    for label in ["Copy 2", "2 of III", "Copy 3", "3 of III"] {
        assert_eq!(svg.matches(label).count(), 1, "{svg}");
    }
}

#[test]
fn margin_context_combines_placement_styles_with_late_page_numbers() {
    let project = Project::new(
        "margin-context",
        r#"#set page(header: context if text.lang == "fr" [Bonjour],
            footer: context [#text.lang: #counter(page).display("1/1", both: true)])
        #set text(lang: "fr")
        First
        #pagebreak()
        Second"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert_eq!(svg.matches("Bonjour").count(), 2, "{svg}");
    for label in ["fr: 1/2", "fr: 2/2"] {
        assert!(svg.contains(label), "{svg}");
    }
}

#[test]
fn type_tests_distinguish_values_from_their_text() {
    let project = Project::new(
        "types",
        r#"
#if type(none) != type(auto) and type(blue) == color and type("blue") == str [Paint]
#if type(<note>) == label and type((k: 1)) == dictionary and type(int) == type [Kinds]
#if type(sym.dash.en) == symbol and type("x" + sym.dash.en) == str [Symbol]
#if type("datetime") == datetime or type([body]) == "content" [Wrong]
#let sequence = (1, 2, 3).map(str).join("/")
#if type(sequence) == str [#sequence]
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    for label in ["Paint", "Kinds", "Symbol", "1/2/3"] {
        assert!(svg.contains(label), "{svg}");
    }
    assert!(!svg.contains("Wrong"));
}

#[test]
fn optional_dateline_keeps_its_line_without_exporting_hidden_text_or_links() {
    let project = Project::new(
        "dateline",
        r#"
#set page(margin: 30pt, header: context if counter(page).get().first() > 1 [Continued],
  footer: context counter(page).display(both: true))
#let fields = (none, none).filter(x => x != none).join(", ")
Before

#if fields == none { hide(" ") } else { fields }

After
#pagebreak()
#hide[#link("https://example.org/")[Hidden]] Text
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let baseline = |label: &str| {
        let line = svg.lines().find(|l| l.contains(label)).unwrap();
        let y = line
            .split_once(" y=\"")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0;
        y.parse::<f64>().unwrap()
    };
    // Two paragraph advances, even when the dateline is invisible.
    assert!((baseline("After") - baseline("Before") - 2. * (14.39 + 6.05)).abs() < 0.01);
    assert!(svg.contains(">1.2<") && svg.contains(">2.2<"));
    assert_eq!(svg.matches("Continued").count(), 1);
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    for text in [svg.as_str(), pdf.as_ref()] {
        assert!(text.contains("Text"));
        assert!(!text.contains("Hidden") && !text.contains("example.org"));
    }
}

#[test]
fn native_text_spacing_wraps_whole_words_and_keeps_linked_runs_selectable() {
    let project = Project::new(
        "text-spacing",
        r#"
#set page(width: 70pt, height: 110pt, margin: 10pt)
#set text(font: "mono", size: 10pt)
#text(tracking: 0.1em, spacing: 200%)[#link("https://example.org")[AB CD EF]]!

#text(tracking: -0.5pt, spacing: 3pt)[é f]X

#text(tracking: 1pt)[a #("bc") d]Y
"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    // Eight regular Courier glyphs fit 50pt, but the adjusted run must wrap.
    // The 12pt word space has tracking on both sides, not after the final F.
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let check = |word: &str, x: &str| {
        let line = svg
            .lines()
            .find(|line| line.ends_with(&format!(">{word}</text>")))
            .unwrap();
        assert!(line.contains(&format!("x=\"{x}\"")), "{line}");
    };
    check("AB CD", "10 17 24 37 44");
    check("EF", "10 17");
    check("!", "23");
    check("é f", "10 15.5 18");
    check("X", "24");
    check("a bc d", "10 17 24 31 38 45");
    check("Y", "51");
    assert_eq!(svg.matches("<a href=\"https://example.org\">").count(), 2);

    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("[(A)-100(B)-100( )-700(C)-100(D)] TJ"));
    assert!(pdf.contains("[(E)-100(F)] TJ"));
    assert!(pdf.contains(r"[(\351)50( )350(f)] TJ"));
    assert_eq!(pdf.matches("/URI (https://example.org)").count(), 2);
    let widths: Vec<f64> = pdf
        .split("/Rect [")
        .skip(1)
        .map(|rect| {
            let coords: Vec<f64> = rect
                .split_whitespace()
                .take(4)
                .map(|v| v.parse().unwrap())
                .collect();
            coords[2] - coords[0]
        })
        .collect();
    // The first line keeps tracking up to the trimmed break space.
    assert_eq!(widths, [41., 13.]);
}

#[test]
fn native_text_shifts_keep_the_source_and_restore_the_baseline() {
    let project = Project::new(
        "text-shifts",
        "#set text(size: 10pt)\n#set super(typographic: false, baseline: -0.4em)\n\
         A#text(baseline: 3pt)[low]B#super[up]C#sub(typographic: false)[down]D",
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    let y = |word: &str| {
        let line = svg
            .lines()
            .find(|line| line.ends_with(&format!(">{word}</text>")))
            .unwrap();
        line.split_once(" y=\"")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0
            .parse::<f64>()
            .unwrap()
    };
    let base = y("A");
    for (word, delta) in [("low", 3.), ("up", -4.), ("down", 0.75), ("D", 0.)] {
        assert!((y(word) - base - delta).abs() < 0.01, "{svg}");
        assert!(pdf.contains(&format!("({word})")));
    }
    assert_eq!(svg.matches("font-size=\"6\"").count(), 2);
}

#[test]
#[ignore = "requires NewCMMath-Book.otf in TYPRST_FONT_PATHS"]
fn native_math_has_selectable_glyphs_and_distinct_baselines() {
    let project = Project::new(
        "equations",
        "Before $x_i^2$ after.\n\n$ sum_(k=1)^n k = (n(n+1))/2 $\n\n\
         #set par(spacing: 4pt)\nStart\n$ x $\nEnd",
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let baseline = |glyph: &str| {
        svg.lines()
            .find(|line| line.ends_with(&format!(">{glyph}</text>")))
            .unwrap()
            .split_once(" y=\"")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0
            .parse::<f64>()
            .unwrap()
    };
    assert_eq!(baseline("Before "), baseline("𝑥"));
    assert_eq!(baseline(" after."), baseline("𝑥"));
    assert!(baseline("𝑖") > baseline("𝑥") && baseline("2") < baseline("𝑥"));
    // New CM Book, 11pt. The tall display stacks both limits above/below
    // the sum, and reserves the whole numerator rather than a slash glyph.
    assert!(
        (baseline("∑") - baseline("𝑥") - 29.32).abs() < 0.02,
        "{svg}"
    );
    assert!((baseline("∑") - baseline("𝑛") - 12.73).abs() < 0.02);
    assert!((baseline("𝑘") - baseline("∑") - 12.13).abs() < 0.02);
    // Display spacing replaces leading on both sides, even with base-14 text.
    assert!((baseline("End") - baseline("Start") - 20.22).abs() < 0.02);
    assert!(svg.contains("width=\"40.7\" height=\"0.53\""));
    assert!(svg.contains("font-size=\"7.7\""));
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/NewCMMath-Book") && pdf.contains("<D835DC65>"));
    assert!(pdf.contains("/summation.v1") && pdf.contains("/two.st"));
    assert_eq!(pdf.matches("/Subtype /Type1C").count(), 1);
}

#[test]
#[ignore = "requires NewCMMath-Book.otf in TYPRST_FONT_PATHS"]
fn native_math_accents_select_variants_and_preserve_source_symbols() {
    let project = Project::new(
        "accents",
        r#"$ overbrace(0 + 1 + dots.c + n, n + 1 "numbers") $

$hat(i) + hat(dotless: #false, i) + arrow(A B C)$

$ underbracket(x, a) $"#,
    );
    let result = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    // 11pt New CM Book: the wide brace spans the body, and the annotation
    // uses the smaller script size with a real space before the quoted word.
    let glyph = |c: char| {
        svg.lines()
            .find(|line| line.ends_with(&format!(">{c}</text>")))
            .unwrap()
    };
    assert!(glyph('⏞').contains("textLength=\"66.48\""));
    assert!(glyph('⏞').contains("y=\"88.4\""));
    assert!(glyph('n').contains("x=\"292.46\" y=\"76.21\""));
    assert!(glyph('n').contains("font-size=\"7.7\""));
    assert_eq!(svg.matches(">𝑖</text>").count(), 2);
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/u1D6A4") && pdf.contains("/u1D456"));
    assert!(pdf.contains("/uni23B5.h1"));
    assert!(pdf.contains("/uni23DE.md") && pdf.contains("/uni20D7.ex"));
    assert_eq!(pdf.matches("/ActualText <FEFF23DE>").count(), 1);
    assert_eq!(pdf.matches("/ActualText <FEFF20D7>").count(), 1);
    assert_eq!(pdf.matches("<D835DC56>").count(), 2);
    assert_eq!(pdf.matches("/Subtype /Type1C").count(), 1);
}

#[test]
#[ignore = "requires NewCMMath-Book.otf in TYPRST_FONT_PATHS"]
fn native_math_matrix_rules_positions_and_assemblies() {
    let project = Project::new(
        "matrices",
        r#"
#let data = ((1, 2), (3, 4))
#let entries = math.mat(..data)
#set math.mat(delim: "[", column-gap: 1em)
$ entries $
#set math.vec(align: right)
$ vec(-5, 6, -7) $
#[#set math.cases(reverse: true)
$ cases(a, b) $]
$ cases(c, d) $
"#,
    );
    let output = project.run(&["build", "main.typ", "--svg", "out.svg"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    let glyphs: String = svg
        .lines()
        .filter_map(|line| {
            line.strip_suffix("</text>")?
                .rsplit_once('>')?
                .1
                .chars()
                .next()
        })
        .collect();
    // Reading order, right-only cases inside a scope, then left-only again.
    assert_eq!(glyphs, "[1324]⎝⎜⎜⎛−56−7⎠⎟⎟⎞𝑎𝑏}{𝑐𝑑");
    let position = |glyph: char| {
        let line = svg
            .lines()
            .find(|l| l.ends_with(&format!(">{glyph}</text>")))
            .unwrap();
        let mut fields = line.split('"');
        let x = fields.nth(1).unwrap().parse::<f64>().unwrap();
        let y = fields.nth(1).unwrap().parse::<f64>().unwrap();
        (x, y)
    };
    assert!((position('2').0 - position('1').0 - 16.5).abs() < 0.01);
    assert!((position('3').1 - position('1').1 - 13.156).abs() < 0.01);
    assert_eq!(position('5').0, position('6').0);
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    let pdf = String::from_utf8_lossy(&pdf);
    assert!(pdf.contains("/uni239D") && pdf.contains("/uni239C") && pdf.contains("/uni239B"));
    // Each four-piece parenthesis is one selectable character, including
    // all three continuations within its ActualText span.
    for span in ["/ActualText <FEFF0028>", "/ActualText <FEFF0029>"] {
        assert_eq!(pdf.matches(span).count(), 1);
        let (_, rest) = pdf.split_once(span).unwrap();
        let (body, _) = rest.split_once(" EMC").unwrap();
        assert_eq!(body.matches(" Tj").count(), 4);
    }
    assert_eq!(pdf.matches("/Subtype /Type1C").count(), 1);
}

#[test]
fn native_math_rejects_unknown_matrix_options_and_bindings() {
    let project = Project::new("bad-matrix", "");
    for input in [
        "#set math.mat(augment: 1)",
        "#set math.cases(align: center)",
        "#set math.vec(delim: \"!\")",
        "#let entries = math.mat((1, 2), (3,))",
        "$x+unknown$",
    ] {
        fs::write(project.0.join("main.typ"), input).unwrap();
        let output = project.run(&["build", "main.typ"]);
        assert!(!output.status.success(), "{input}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("math"),
            "{input}"
        );
        assert!(!project.0.join("main.pdf").exists());
    }
}

#[test]
fn unsupported_input_preserves_previous_exports_and_cannot_be_benchmarked() {
    let project = Project::new("failure", "Before @missing after");
    for file in ["main.pdf", "out.svg"] {
        fs::write(project.0.join(file), "keep").unwrap();
    }
    for args in [
        &["build", "main.typ", "--svg", "out.svg"][..],
        &["build", "main.typ", "--svg", "out.svg", "--compat"],
        &["bench", "main.typ", "-n", "1"],
    ] {
        let result = project.run(args);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(err.contains("references"), "{err}");
        assert_eq!(
            err.contains("cannot run typst"),
            args.contains(&"--compat") && !cfg!(feature = "paged")
        );
        if cfg!(feature = "paged") && args.contains(&"--compat") {
            assert!(
                err.contains("missing") && err.contains("main.typ:1:8"),
                "{err}"
            );
        }
        for file in ["main.pdf", "out.svg"] {
            assert_eq!(fs::read_to_string(project.0.join(file)).unwrap(), "keep");
        }
    }
}

#[cfg(feature = "paged")]
#[test]
fn paged_resolves_forward_references_and_imports_without_an_executable() {
    let project = Project::new(
        "paged",
        r#"#import "theme.typ": wrap
#show: wrap
#set heading(numbering: "1.")
See @end.
#pagebreak()
= Last <end>
#context assert.eq(here().page(), 2)
#context assert.eq(counter(heading).get(), (1,))
"#,
    );
    fs::write(
        project.0.join("theme.typ"),
        "#let wrap(body) = { set page(width: 150pt, height: 220pt); body }",
    )
    .unwrap();
    let result = project.run(&["build", "main.typ", "--compat", "--svg", "out.svg"]);
    let err = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && err.contains("compat: using paged "),
        "{err}"
    );
    let pdf = fs::read(project.0.join("main.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-") && pdf.trim_ascii_end().ends_with(b"%%EOF"));
    let svg = fs::read_to_string(project.0.join("out.svg")).unwrap();
    assert!(
        svg.contains("viewBox=\"0 0 150 450\""),
        "{}",
        &svg[..svg.len().min(200)]
    );
}

#[cfg(unix)]
#[test]
fn truncated_worker_svg_does_not_replace_either_export() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    let project = Project::new("worker", "#context here().page()");
    for file in ["main.pdf", "out.svg"] {
        fs::write(project.0.join(file), "keep").unwrap();
    }
    let socket = project.0.join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    let worker = std::thread::spawn(move || {
        for (format, data) in [("pdf", "%PDF-1.7\n%%EOF"), ("svg", "<svg ")] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            assert!(request.starts_with(format.as_bytes()));
            let len = data.len() as u32 + u32::from(format == "svg");
            stream.write_all(&0u32.to_le_bytes()).unwrap();
            stream.write_all(&len.to_le_bytes()).unwrap();
            stream.write_all(data.as_bytes()).unwrap();
        }
    });
    let result = Command::new(env!("CARGO_BIN_EXE_typrst"))
        .current_dir(&project.0)
        .env_remove("TYPRST_FONT_PATHS")
        .env_remove("TYPST_FONT_PATHS")
        .env("TYPRST_COMPAT_SOCKET", socket)
        .args(["build", "main.typ", "--compat", "--svg", "out.svg"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let err = String::from_utf8_lossy(&result.stderr);
    assert!(err.contains("wrong response length"), "{err}");
    worker.join().unwrap();
    for file in ["main.pdf", "out.svg"] {
        assert_eq!(fs::read_to_string(project.0.join(file)).unwrap(), "keep");
    }
}
