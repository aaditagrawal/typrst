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
