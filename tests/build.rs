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
fn unsupported_input_preserves_previous_exports_and_cannot_be_benchmarked() {
    let project = Project::new("failure", "Before $a^2$ after");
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
        assert!(err.contains("math"), "{err}");
        assert_eq!(err.contains("cannot run typst"), args.contains(&"--compat"));
        for file in ["main.pdf", "out.svg"] {
            assert_eq!(fs::read_to_string(project.0.join(file)).unwrap(), "keep");
        }
    }
}

#[cfg(unix)]
#[test]
fn truncated_worker_svg_does_not_replace_either_export() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    let project = Project::new("worker", "$a^2$");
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
