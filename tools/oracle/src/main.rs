//! Batch reference dumper around the official typst crates. See README.md.

mod dump;
mod manifest;
mod world;

use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use comemo::Track;
use typst::World;
use typst::diag::{At, SourceDiagnostic, SourceResult, Warned};
use typst::ecow::EcoVec;
use typst::engine::{Route, Sink, Traced};
use typst::foundations::{Content, Context, Scope, SequenceElem, Smart};
use typst::introspection::EmptyIntrospector;
use typst::layout::Abs;
use typst::model::{Document, PagedFormat, ParbreakElem};
use typst::routines::SpanMode;
use typst::syntax::{Span, SyntaxMode};
use typst::text::SpaceElem;
use typst_bundle::{Bundle, BundleDocument, BundleFile};
use typst_html::{HtmlDocument, HtmlOptions};
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, PdfStandard, PdfStandards};

use crate::dump::{Dumper, fnv, json};
use crate::manifest::{Case, Target};
use crate::world::{CaseWorld, Shared};

const USAGE: &str = "usage:
  typst-oracle dump --manifest FILE --out DIR [--shard i/n] [--jobs N] [--export DIR]
  typst-oracle repr CODE

dump     compile every case of a JSON lines manifest and write DIR/<name>.dump
         --export also writes <name>.pdf/.svg/-<page>.png (or .html) files there
repr     evaluate CODE in code mode and print the repr of its value";

struct Args {
    manifest: PathBuf,
    out: PathBuf,
    shard: (usize, usize),
    jobs: usize,
    export: Option<PathBuf>,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("dump") => match parse(&args[1..]) {
            Ok(args) => run(&args),
            Err(err) => fail(&err),
        },
        Some("repr") if args.len() == 2 => {
            let case: Case = serde_json::from_value(serde_json::json!({
                "name": "repr", "target": "repr", "code": args[1],
            }))
            .unwrap();
            print!("{}", dump_case(&Shared::default(), &case, None));
        }
        _ => fail(USAGE),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(2);
}

fn parse(args: &[String]) -> Result<Args, String> {
    let (mut manifest, mut out, mut export) = (None, None, None);
    let mut shard = (0, 1);
    let mut jobs = std::thread::available_parallelism().map_or(4, |n| n.get()).min(6);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let value = it.next().ok_or_else(|| format!("missing value for {arg}"))?;
        match arg.as_str() {
            "--manifest" => manifest = Some(PathBuf::from(value)),
            "--out" => out = Some(PathBuf::from(value)),
            "--export" => export = Some(PathBuf::from(value)),
            "--jobs" => jobs = value.parse().map_err(|_| "bad --jobs")?,
            "--shard" => {
                let (i, n) = value.split_once('/').ok_or("bad --shard")?;
                shard = (
                    i.parse().map_err(|_| "bad --shard")?,
                    n.parse().map_err(|_| "bad --shard")?,
                );
            }
            _ => return Err(format!("unknown argument {arg}\n{USAGE}")),
        }
    }
    Ok(Args {
        manifest: manifest.ok_or(USAGE)?,
        out: out.ok_or(USAGE)?,
        shard,
        jobs,
        export,
    })
}

fn run(args: &Args) {
    let text = std::fs::read_to_string(&args.manifest)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", args.manifest.display())));
    let cases: Vec<(usize, Case)> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .enumerate()
        .filter(|(k, _)| k % args.shard.1 == args.shard.0)
        .map(|(k, line)| match serde_json::from_str(line) {
            Ok(case) => (k, case),
            Err(err) => fail(&format!("manifest line {}: {err}", k + 1)),
        })
        .collect();
    std::fs::create_dir_all(&args.out).ok();
    if let Some(dir) = &args.export {
        std::fs::create_dir_all(dir).ok();
    }

    let shared = Shared::default();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let stdout = Mutex::new(std::io::stdout());
    let say = |s: String| {
        let mut out = stdout.lock().unwrap();
        let _ = out.write_all(s.as_bytes());
        let _ = out.flush();
    };
    std::thread::scope(|scope| {
        for _ in 0..args.jobs.max(1) {
            // Debug-heavy recursion in layout needs more than the 2 MB default.
            let worker = std::thread::Builder::new().stack_size(64 << 20);
            worker
                .spawn_scoped(scope, || {
                    while let Some((k, case)) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                        say(format!("BEGIN {k} {}\n", case.name));
                        let start = Instant::now();
                        let export = args.export.as_deref();
                        let text =
                            catch_unwind(AssertUnwindSafe(|| dump_case(&shared, case, export)))
                                .unwrap_or_else(|_| {
                                    eprintln!("panicked: {}", case.name);
                                    format!(
                                        "DUMP 1\nCASE {} {}\nRESULT panic\n",
                                        json(&case.name),
                                        case.target.name()
                                    )
                                });
                        let path = args.out.join(format!("{}.dump", case.name));
                        if let Err(err) = std::fs::write(&path, text) {
                            fail(&format!("{}: {err}", path.display()));
                        }
                        say(format!("END {k} {}\n", start.elapsed().as_millis()));
                        if done.fetch_add(1, Ordering::Relaxed) % 64 == 63 {
                            comemo::evict(10);
                        }
                    }
                })
                .unwrap();
        }
    });
}

fn dump_case(shared: &Shared, case: &Case, export: Option<&Path>) -> String {
    let world = match CaseWorld::new(shared, case) {
        Ok(world) => world,
        Err(err) => fail(&format!("{}: {err}", case.name)),
    };
    let mut d = Dumper::new(&world);
    d.line("DUMP 1");
    d.line(format!("CASE {} {}", json(&case.name), case.target.name()));
    let file = |ext: &str| export.map(|dir| dir.join(format!("{}{ext}", case.name)));

    match case.target {
        Target::Paged => {
            let Warned { output, warnings } = typst::compile::<PagedDocument>(&world);
            if let Some(mut doc) = head(&mut d, output, &warnings) {
                d.info(doc.info());
                d.pages(doc.pages(), doc.introspector().clone());
                if case.pdf.is_some() || export.is_some() {
                    let standards = case.pdf.clone().unwrap_or_default();
                    if case.kind == manifest::Kind::Suite && doc.info().title.is_none() {
                        doc.info_mut().title = Some(case.name.as_str().into());
                    }
                    let pdf = export_pdf(&doc, case, &standards);
                    if case.pdf.is_some() {
                        d.line(if pdf.is_ok() { "PDF ok" } else { "PDF error" });
                        if let Err(errors) = &pdf {
                            d.diagnostics(errors);
                        }
                    }
                    if let (Some(path), Ok(data)) = (file(".pdf"), pdf) {
                        std::fs::write(path, data).unwrap();
                    }
                }
                if let Some(path) = file(".svg") {
                    let options = typst_svg::SvgOptions { pretty: true, ..Default::default() };
                    let svg = typst_svg::svg_merged(&doc, &options, Abs::pt(1.0));
                    std::fs::write(path, svg).unwrap();
                    for (i, page) in doc.pages().iter().enumerate() {
                        let options = typst_render::RenderOptions::default();
                        let png = typst_render::render(page, &options).encode_png().unwrap();
                        let path = file(&format!("-{}.png", i + 1)).unwrap();
                        std::fs::write(path, png).unwrap();
                    }
                }
            }
        }
        Target::Html => {
            let Warned { output, warnings } = typst::compile::<HtmlDocument>(&world);
            let output = output.and_then(|doc| {
                let html = typst_html::html(&doc, &HtmlOptions { pretty: true })?;
                Ok((doc, html))
            });
            if let Some((doc, html)) = head(&mut d, output, &warnings) {
                d.info(doc.info());
                d.html(&html);
                if let Some(path) = file(".html") {
                    std::fs::write(path, &html).unwrap();
                }
            }
        }
        Target::Bundle => {
            let Warned { output, warnings } = typst::compile::<Bundle>(&world);
            let output = output.and_then(|bundle| {
                let options = typst_bundle::BundleOptions {
                    html: HtmlOptions { pretty: true },
                    pdf: pdf_options(case.pdf.as_deref().unwrap_or(&[]))?,
                    ..Default::default()
                };
                let fs = typst_bundle::export(&bundle, &options)?;
                Ok((bundle, fs))
            });
            if let Some((bundle, fs)) = head(&mut d, output, &warnings) {
                for (path, file) in bundle.files.iter() {
                    let name = json(path.get_without_slash());
                    match file {
                        BundleFile::Asset(data) => {
                            d.line(format!("F {name} asset {} {}", data.len(), fnv(data)));
                        }
                        BundleFile::Document(BundleDocument::Html(doc)) => {
                            d.line(format!("F {name} html - -"));
                            d.info(doc.info());
                            d.html(&String::from_utf8_lossy(&fs[path]));
                        }
                        BundleFile::Document(BundleDocument::Paged(doc, extras)) => {
                            let kind = match extras.format {
                                PagedFormat::Pdf => "pdf",
                                PagedFormat::Png => "png",
                                PagedFormat::Svg => "svg",
                            };
                            d.line(format!("F {name} {kind} - -"));
                            d.info(doc.info());
                            d.pages(doc.pages(), doc.introspector().clone());
                        }
                    }
                }
            }
        }
        Target::Eval => {
            let mut sink = Sink::new();
            let tracked: comemo::Tracked<dyn World + '_> = (&world as &dyn World).track();
            let output = world.source(world.main()).map_err(|err| {
                EcoVec::from([SourceDiagnostic::error(
                    Span::detached(),
                    typst::ecow::EcoString::from(err),
                )])
            });
            let output = output.and_then(|main| {
                typst_eval::eval(
                    tracked,
                    world.library(),
                    Traced::default().track(),
                    sink.track_mut(),
                    Route::default().track(),
                    &main,
                )
            });
            let output = output.map(|module| module.content());
            if let Some(content) = head(&mut d, output, &sink.warnings()) {
                d.line(if is_empty(&content) { "E empty" } else { "E content" });
            }
        }
        Target::Repr => {
            let mut sink = Sink::new();
            let introspector = EmptyIntrospector;
            let output = typst_eval::eval_string(
                (&world as &dyn World).track(),
                world.library(),
                sink.track_mut(),
                (&introspector as &dyn typst::introspection::Introspector).track(),
                Context::none().track(),
                &case.code,
                SpanMode::Uniform(Span::detached()),
                SyntaxMode::Code,
                Scope::new(),
            );
            if let Some(value) = head(&mut d, output, &sink.warnings()) {
                d.line(format!("R {}", json(&typst::foundations::Repr::repr(&value))));
            }
        }
    }
    d.out
}

/// Writes the result line and diagnostics.
fn head<T>(
    d: &mut Dumper,
    output: SourceResult<T>,
    warnings: &EcoVec<SourceDiagnostic>,
) -> Option<T> {
    d.line(if output.is_ok() { "RESULT ok" } else { "RESULT error" });
    let output = match output {
        Ok(output) => Some(output),
        Err(errors) => {
            // `typst::compile` does this for its own errors.
            let mut seen = rustc_hash::FxHashSet::default();
            let mut errors = errors;
            errors.retain(|e| seen.insert(typst::utils::hash128(&(&e.span, &e.message))));
            d.diagnostics(&errors);
            None
        }
    };
    d.diagnostics(warnings);
    output
}

fn is_empty(content: &Content) -> bool {
    match content.to_packed::<SequenceElem>() {
        Some(sequence) => sequence.children.iter().all(is_empty),
        None => content.is::<SpaceElem>() || content.is::<ParbreakElem>(),
    }
}

fn export_pdf(doc: &PagedDocument, case: &Case, standards: &[String]) -> SourceResult<Vec<u8>> {
    let mut options = pdf_options(standards)?;
    if case.kind == manifest::Kind::Suite {
        options.creator = Smart::Custom(Some("Typst Test Runner".into()));
    }
    typst_pdf::pdf(doc, &options)
}

fn pdf_options(standards: &[String]) -> SourceResult<PdfOptions> {
    let list: Vec<PdfStandard> = standards
        .iter()
        .map(|s| {
            serde_json::from_value(serde_json::Value::String(s.clone()))
                .unwrap_or_else(|e| fail(&format!("pdf standard {s}: {e}")))
        })
        .collect();
    let standards = PdfStandards::new(&list).at(Span::detached())?;
    Ok(PdfOptions { standards, ..Default::default() })
}
