//! In-process paged output for documents outside the independent engine.
//! We lower the main markup iteratively, use the Typst VM for expressions and
//! imported modules, and keep shaped page frames intact through both exports.
use std::path::Path;
use std::sync::LazyLock;

use chrono::{Datelike, Timelike};
use comemo::{Constraint, Track};
use typst_eval::{Eval, Vm};
use typst_kit::datetime::Time;
use typst_kit::files::{FileLoader, FileStore, FsRoot};
use typst_kit::fonts::FontStore;
use typst_layout::PagedDocument;
use typst_library::diag::{bail, warning, FileError, FileResult, SourceDiagnostic, SourceResult};
use typst_library::engine::{Engine, Route, Sink, Traced};
use typst_library::foundations::{
    Bytes, Content, Context, Datetime, Duration, NativeRuleMap, Output, Recipe, Scopes, StyleChain,
    Styles, Target, TargetElem, Unlabellable, Value,
};
use typst_library::introspection::{EmptyIntrospector, Introspector, MAX_ITERS};
use typst_library::layout::Abs;
use typst_library::routines::Routines;
use typst_library::text::{Font, FontBook, SpaceElem, TextElem};
use typst_library::{Library, LibraryBuilder, World, WorldExt};
use typst_pdf::{PdfOptions, Timestamp};
use typst_syntax::ast::{AstNode, Expr, Markup};
use typst_syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst_utils::{LazyHash, Protected};

use crate::{package, Build};

mod fonts;

static ROUTINES: Routines = Routines {
    rules: || {
        let mut rules = NativeRuleMap::new();
        typst_layout::register(&mut rules);
        typst_html::register(&mut rules);
        rules
    },
    eval_string: typst_eval::eval_string,
    eval_closure: typst_eval::eval_closure,
    realize: typst_realize::realize,
    layout_frame: typst_layout::layout_frame,
    html_module: typst_html::module,
    html_mathml_body: typst_html::html_mathml_body,
    html_span_filled: typst_html::html_span_filled,
};

struct Files {
    root: FsRoot,
    main: FileId,
    bytes: Bytes,
}

impl FileLoader for Files {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main {
            return Ok(self.bytes.clone());
        }
        match id.root() {
            VirtualRoot::Project => self.root.load(id.vpath()),
            VirtualRoot::Package(spec) => {
                let dir =
                    package::package_dir(&spec.namespace, &spec.name, &spec.version.to_string())
                        .map_err(|e| FileError::Other(Some(e.into())))?;
                FsRoot::new(dir).load(id.vpath())
            }
        }
    }
}

struct Project {
    files: FileStore<Files>,
    fonts: LazyLock<FontStore>,
    library: LazyHash<Library>,
    time: Time,
}

impl World for Project {
    fn main(&self) -> FileId {
        self.files.loader().main
    }
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.files.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.time.today(offset)
    }
}

pub fn render(path: &str, src: String, svg: bool) -> Result<Build, String> {
    let input = Path::new(path).canonicalize().map_err(|e| e.to_string())?;
    let root = input.parent().ok_or("no input directory")?;
    let name = VirtualPath::virtualize(root, &input).map_err(|e| e.to_string())?;
    let main = RootedPath::new(VirtualRoot::Project, name).intern();
    let files = Files {
        root: FsRoot::new(root.to_owned()),
        main,
        bytes: Bytes::from_string(src),
    };
    let (time, date) = match std::env::var_os("SOURCE_DATE_EPOCH") {
        Some(s) => {
            let n = s
                .to_str()
                .and_then(|s| s.parse().ok())
                .ok_or("invalid SOURCE_DATE_EPOCH")?;
            let date = chrono::DateTime::from_timestamp(n, 0).ok_or("timestamp out of range")?;
            (Time::fixed_timestamp(n).map_err(|e| e.to_string())?, date)
        }
        None => (Time::system(), chrono::Utc::now()),
    };
    let timestamp = Datetime::from_ymd_hms(
        date.year(),
        date.month() as u8,
        date.day() as u8,
        date.hour() as u8,
        date.minute() as u8,
        date.second() as u8,
    )
    .map(Timestamp::new_utc);
    let project = Project {
        files: FileStore::new(files),
        fonts: LazyLock::new(fonts::discover),
        library: LazyHash::new(LibraryBuilder::from_routines(&ROUTINES).build()),
        time,
    };
    let source = project.source(main).map_err(|e| e.to_string())?;
    let mut sink = Sink::new();
    let result = compose(&project, &source, &mut sink).and_then(|doc| {
        let options = PdfOptions {
            timestamp,
            ..Default::default()
        };
        let pdf = typst_pdf::pdf(&doc, &options)?;
        let svg = svg
            .then(|| typst_svg::svg_merged(&doc, &Default::default(), Abs::pt(10.0)).into_bytes());
        Ok(Build {
            pdf,
            svg,
            pages: doc.pages().len(),
            times: None,
        })
    });
    let message = |diag: &SourceDiagnostic| {
        let pos = diag.span.id().and_then(|id| {
            let source = project.source(id).ok()?;
            let offset = project.range(diag.span)?.start;
            let (line, col) = source.lines().byte_to_line_column(offset)?;
            Some(format!(
                "{}:{}:{}",
                id.vpath().get_without_slash(),
                line + 1,
                col + 1
            ))
        });
        format!("{}: {}", pos.as_deref().unwrap_or(path), diag.message)
    };
    for warning in sink.warnings() {
        eprintln!("warning: {}", message(&warning));
    }
    result.map_err(|errors| {
        errors
            .iter()
            .map(message)
            .collect::<Vec<_>>()
            .join("\nerror: ")
    })
}

fn compose(world: &dyn World, source: &Source, sink: &mut Sink) -> SourceResult<PagedDocument> {
    let (errors, warnings) = source.root().errors_and_warnings();
    for warning in warnings {
        sink.warn(warning.into());
    }
    if !errors.is_empty() {
        return Err(errors.into_iter().map(Into::into).collect());
    }
    let library = world.library();
    let traced = Traced::default();
    let empty: &dyn Introspector = &EmptyIntrospector;
    let engine = Engine {
        world: world.track(),
        library,
        traced: traced.track(),
        sink: sink.track_mut(),
        introspector: Protected::new(empty.track()),
        route: Route::default().with_id(source.id()),
    };
    let context = Context::none();
    let mut vm = Vm::new(
        engine,
        context.track(),
        Scopes::new(Some(library)),
        source.root().span(),
    );
    let body = lower(&mut vm, source.root().cast::<Markup>().unwrap())?;
    let target = TargetElem::target.set(Target::Paged).wrap();
    let base = StyleChain::new(&library.styles);
    let styles = base.chain(&target);

    // Only the previous layout is needed for page references and counters.
    // Keep delayed errors from the final pass, not provisional missing labels.
    let mut previous = None;
    for pass in 1..=MAX_ITERS {
        let mut diagnostics = Sink::new();
        let observed = Constraint::new();
        let introspector = previous.as_ref().map_or(empty, Output::introspector);
        let mut engine = Engine {
            world: world.track(),
            library,
            traced: traced.track(),
            sink: diagnostics.track_mut(),
            introspector: Protected::new(introspector.track_with(&observed)),
            route: Route::default(),
        };
        let pages = typst_layout::layout_document(&mut engine, &body, styles)?;
        if !observed.validate(Output::introspector(&pages)) {
            if pass < MAX_ITERS {
                previous = Some(pages);
                continue;
            }
            sink.warn(warning!(
                source.root().span(),
                "page layout did not converge"
            ));
        }
        sink.extend_from_sink(diagnostics);
        let delayed = sink.delayed();
        return if delayed.is_empty() {
            Ok(pages)
        } else {
            Err(delayed)
        };
    }
    unreachable!()
}

/// Set and show rules apply to the rest of the sequence. Record each boundary
/// and fold from the inside out instead of recursing once for each rule.
fn lower(vm: &mut Vm, markup: Markup<'_>) -> SourceResult<Content> {
    enum Rule {
        Set(Styles),
        Show(Recipe),
    }
    let mut rules = Vec::new();
    let mut items = Vec::<Content>::new();
    for expr in markup.exprs() {
        let span = expr.span();
        match expr {
            Expr::SetRule(set) => rules.push((items.len(), Rule::Set(set.eval(vm)?))),
            Expr::ShowRule(show) => rules.push((items.len(), Rule::Show(show.eval(vm)?))),
            Expr::Text(text) => items.push(TextElem::packed(text.get().clone()).spanned(span)),
            Expr::Space(_) => items.push(SpaceElem::shared().clone().spanned(span)),
            _ => match expr.eval(vm)? {
                Value::Label(label) => {
                    let start = rules.last().map_or(0, |(start, _)| *start);
                    let target = items[start..]
                        .iter_mut()
                        .rev()
                        .find(|c| !c.can::<dyn Unlabellable>());
                    if let Some(item) = target {
                        if item.label().is_some() {
                            vm.engine
                                .sink
                                .warn(warning!(span, "content labelled multiple times"));
                        }
                        *item = std::mem::take(item).labelled(label);
                    } else {
                        vm.engine
                            .sink
                            .warn(warning!(span, "label is not attached to anything"));
                    }
                }
                value => items.push(value.display().spanned(span)),
            },
        }
        if let Some(flow) = &vm.flow {
            bail!(flow.forbidden());
        }
    }
    for (start, rule) in rules.into_iter().rev() {
        let tail = Content::sequence(items.drain(start..));
        items.push(match rule {
            Rule::Set(styles) => tail.styled_with_map(styles),
            Rule::Show(recipe) => tail.styled_with_recipe(&mut vm.engine, vm.context, recipe)?,
        });
    }
    Ok(Content::sequence(items))
}
