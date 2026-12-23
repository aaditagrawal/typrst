#[cfg(unix)]
mod compat;
mod eval;
mod font;
mod fontdb;
mod glyphs;
mod ir;
mod layout;
mod math;
mod package;
#[cfg(feature = "paged")]
mod paged;
mod pdf;
mod svg;
mod syntax;

use std::cell::OnceCell;
use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const USAGE: &str = "\
typrst — a fast, self-contained Typst-subset engine

USAGE:
    typrst build <input.typ> [-o <out.pdf>] [--svg <out.svg>] [--timing] [--compat]
    typrst bench <input.typ> [-n <iters>]
    typrst fonts [--verbose]
    typrst supported
    typrst --help

    --compat   Allow the paged backend, or external Typst in a native-only build.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        eprint!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match args[0].as_str() {
        "build" | "compile" => cmd_build(&args[1..]),
        "bench" => cmd_bench(&args[1..]),
        "fonts" => cmd_fonts(&args[1..]),
        "supported" => {
            print!("{}", include_str!("../SPEC.md"));
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("error: unknown command '{other}'");
            eprint!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

fn positional(args: &[String]) -> Option<&str> {
    // First bare argument that isn't the value of a preceding flag.
    args.iter()
        .enumerate()
        .find(|(i, a)| {
            !a.starts_with('-')
                && !(*i > 0 && matches!(args[*i - 1].as_str(), "-o" | "--svg" | "-n"))
        })
        .map(|(_, a)| a.as_str())
}

fn report_diags(path: &str, src: &str, diags: &[ir::Diag]) {
    for d in diags {
        match d.span {
            Some(sp) => {
                let (line, col) = ir::line_col(src, sp.start);
                eprintln!("{path}:{line}:{col}: {}: {}", d.severity.label(), d.message);
            }
            None => eprintln!("{path}: {}: {}", d.severity.label(), d.message),
        }
    }
}

fn cmd_build(args: &[String]) -> ExitCode {
    let Some(path) = positional(args) else {
        eprintln!("error: build needs an input file");
        return ExitCode::FAILURE;
    };
    let timing = args.iter().any(|a| a == "--timing");
    let out = flag_value(args, "-o").map(String::from).unwrap_or_else(|| {
        Path::new(path)
            .with_extension("pdf")
            .to_string_lossy()
            .into_owned()
    });
    let svg_path = flag_value(args, "--svg");
    if out == path || svg_path == Some(path) || svg_path == Some(&out) {
        eprintln!("error: input and output paths must be distinct");
        return ExitCode::FAILURE;
    }
    let t0 = Instant::now();
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let t_read = t0.elapsed();
    let compat = args.iter().any(|a| a == "--compat");
    let build = match compile(path, &src, &OnceCell::new(), svg_path.is_some()) {
        Ok(build) => build,
        Err(diags) if compat => match extended(path, src, svg_path.is_some(), &diags[0].message) {
            Ok(build) => build,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        },
        Err(diags) => {
            report_diags(path, &src, &diags);
            eprintln!("no output written; use --compat to allow compilation with Typst");
            return ExitCode::FAILURE;
        }
    };

    let t = Instant::now();
    if let (Some(dst), Some(svg)) = (svg_path, build.svg) {
        if let Err(e) = std::fs::write(dst, svg) {
            eprintln!("error: cannot write {dst}: {e}");
            return ExitCode::FAILURE;
        }
    }
    if let Err(e) = std::fs::write(&out, build.pdf) {
        eprintln!("error: cannot write {out}: {e}");
        return ExitCode::FAILURE;
    }
    if timing {
        if let Some([parse, eval, layout, pdf]) = build.times {
            eprintln!("timing: read {t_read:?} | parse {parse:?} | eval {eval:?} | layout {layout:?} | pdf {pdf:?} | write {:?} | total {:?} | pages {}", t.elapsed(), t0.elapsed(), build.pages);
        } else {
            eprintln!(
                "timing: typst compatibility build | total {:?}",
                t0.elapsed()
            );
        }
    } else {
        eprintln!("rendered in {:?} -> {out}", t0.elapsed());
    }
    ExitCode::SUCCESS
}

struct Build {
    pdf: Vec<u8>,
    svg: Option<Vec<u8>>,
    times: Option<[Duration; 4]>,
    pages: usize,
}

/// Capture both formats before replacing any previous exports.
fn extended(path: &str, src: String, svg: bool, reason: &str) -> Result<Build, String> {
    let socket = std::env::var_os("TYPRST_COMPAT_SOCKET");
    #[cfg(feature = "paged")]
    if socket.is_none() {
        eprintln!("compat: using paged (Typst libraries; {reason})");
        return paged::render(path, src, svg);
    }
    drop(src);
    let engine = if socket.is_some() {
        "Typst worker"
    } else {
        "typst compile"
    };
    eprintln!("compat: using {engine} ({reason})");
    let render = |format: &str| {
        if let Some(socket) = &socket {
            #[cfg(unix)]
            return compat::render(socket, path, format);
            #[cfg(not(unix))]
            return Err(format!("Typst worker {socket:?} requires Unix"));
        }
        let mut cmd = Command::new(std::env::var_os("TYPST").unwrap_or_else(|| "typst".into()));
        cmd.args(["compile", "--format", format]);
        if let Some(paths) = std::env::var_os("TYPRST_FONT_PATHS") {
            for dir in std::env::split_paths(&paths) {
                if !dir.as_os_str().is_empty() {
                    cmd.arg("--font-path").arg(dir);
                }
            }
        }
        let result = cmd
            .args(["--", path, "-"])
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| format!("cannot run typst compile: {e}; install Typst or set TYPST"))?;
        if !result.status.success() || result.stdout.is_empty() {
            return Err(format!("Typst {format} export failed"));
        }
        Ok(result.stdout)
    };
    Ok(Build {
        pdf: render("pdf")?,
        svg: svg.then(|| render("svg")).transpose()?,
        times: None,
        pages: 0,
    })
}

fn compile(
    path: &str,
    src: &str,
    db_cell: &OnceCell<fontdb::FontDb>,
    svg: bool,
) -> Result<Build, Vec<ir::Diag>> {
    let t = Instant::now();
    let (nodes, mut diags) = syntax::parse(src);
    if !diags.is_empty() {
        return Err(diags);
    }
    let t_parse = t.elapsed();

    let t = Instant::now();
    let base_dir = Path::new(path).parent().unwrap_or(Path::new("."));
    let mut fonts: Vec<ir::FontUse> = Vec::new();
    let mut loaded = HashSet::new();
    let mut doc = {
        let mut reg = fontdb::Registry::lazy(db_cell, &mut fonts);
        let mut env = eval::EvalEnv {
            base_dir,
            registry: &mut reg,
            depth: 0,
            loaded: &mut loaded,
        };
        eval::eval(nodes, &mut diags, &mut env)
    };
    doc.fonts = fonts;
    if !diags.is_empty() {
        return Err(diags);
    }
    let t_eval = t.elapsed();

    let t = Instant::now();
    let unsupported = |e: String| vec![ir::Diag::new(ir::Severity::NotImplemented, None, e)];
    let metrics = glyphs::resolve(&mut doc, db_cell).map_err(unsupported)?;
    // Specialize ordinary layout on the built-in width tables. Embedded faces
    // share their metrics across glyph selection, layout and PDF export.
    let pages = if doc.fonts.is_empty() {
        layout::layout(&doc, &font::Afm)
    } else {
        layout::layout(&doc, &metrics)
    }
    .map_err(unsupported)?;
    let t_layout = t.elapsed();

    let t = Instant::now();
    let pdf = pdf::write_pdf(&pages, &doc.fonts, &metrics.ext, &doc.paints, &doc.metadata)
        .map_err(unsupported)?;
    let t_pdf = t.elapsed();
    Ok(Build {
        pdf,
        svg: svg.then(|| svg::render(&pages, &doc.fonts, &doc.paints, &metrics).into_bytes()),
        times: Some([t_parse, t_eval, t_layout, t_pdf]),
        pages: pages.len(),
    })
}

fn cmd_bench(args: &[String]) -> ExitCode {
    let Some(path) = positional(args) else {
        eprintln!("error: bench needs an input file");
        return ExitCode::FAILURE;
    };
    let n: usize = flag_value(args, "-n")
        .and_then(|s| s.parse().ok())
        .unwrap_or(50);
    if n == 0 || args.iter().any(|a| a == "--compat") {
        eprintln!("error: bench needs a positive iteration count and native compilation");
        return ExitCode::FAILURE;
    }
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut parse_ts = Vec::new();
    let mut eval_ts = Vec::new();
    let mut layout_ts = Vec::new();
    let mut pdf_ts = Vec::new();
    let db_cell = OnceCell::new();
    for _ in 0..n {
        let build = match compile(path, &src, &db_cell, false) {
            Ok(build) => build,
            Err(diags) => {
                report_diags(path, &src, &diags);
                return ExitCode::FAILURE;
            }
        };
        let [parse, eval, layout, pdf] = build.times.unwrap();
        parse_ts.push(parse);
        eval_ts.push(eval);
        layout_ts.push(layout);
        pdf_ts.push(pdf);
        std::hint::black_box(build.pdf);
    }
    let stats = |v: &mut Vec<std::time::Duration>| {
        v.sort();
        (v[0], v[v.len() / 2])
    };
    let (p_min, p_med) = stats(&mut parse_ts);
    let (e_min, e_med) = stats(&mut eval_ts);
    let (l_min, l_med) = stats(&mut layout_ts);
    let (w_min, w_med) = stats(&mut pdf_ts);
    println!("{n} iterations of {path} ({} bytes)", src.len());
    println!("stage        min       median");
    println!("parse   {:>9?}   {:>9?}", p_min, p_med);
    println!("eval    {:>9?}   {:>9?}", e_min, e_med);
    println!("layout  {:>9?}   {:>9?}", l_min, l_med);
    println!("pdf     {:>9?}   {:>9?}", w_min, w_med);
    println!(
        "total   {:>9?}   {:>9?}",
        p_min + e_min + l_min + w_min,
        p_med + e_med + l_med + w_med
    );
    ExitCode::SUCCESS
}

fn cmd_fonts(args: &[String]) -> ExitCode {
    let t = Instant::now();
    let db = fontdb::FontDb::discover();
    let dt = t.elapsed();
    let verbose = args.iter().any(|a| a == "--verbose" || a == "-v");
    if verbose {
        for f in &db.faces {
            println!(
                "{:<40} {:<20} w={:<3}{}{} {}",
                f.family,
                f.subfamily,
                f.weight,
                if f.italic { " italic" } else { "" },
                if f.monospace { " mono" } else { "" },
                f.path.display()
            );
        }
    } else {
        let mut fams: Vec<&str> = db.faces.iter().map(|f| f.family.as_str()).collect();
        fams.sort_unstable();
        fams.dedup();
        for f in fams {
            println!("{f}");
        }
    }
    eprintln!("{} faces indexed in {:?}", db.len(), dt);
    ExitCode::SUCCESS
}
