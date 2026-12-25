//! The two worlds cases are compiled in: the one of the official test runner
//! (`typst/tests/src/world.rs`) and one like the CLI without system fonts.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};

use comemo::Tracked;

use typst::diag::{At, FileError, FileResult, PackageError, SourceResult, StrResult, bail};
use typst::engine::Engine;
use typst::foundations::{
    Array, Bytes, Content, Context, Datetime, Dict, Duration, IntoValue, NativeElement,
    NoneValue, Packed, Repr, Smart, StyleChain, Value, elem, func,
};
use typst::introspection::Locator;
use typst::layout::{Abs, BlockElem, Fragment, Margin, PageElem, Regions};
use typst::model::{Numbering, NumberingPattern};
use typst::syntax::{FileId, RootedPath, Source, Span, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook, TextElem, TextSize};
use typst::utils::LazyHash;
use typst::visualize::Color;
use typst::{Feature, Features, Library, LibraryExt, World};
use typst_kit::datetime::Time;
use typst_kit::files::{FileLoader, FileStore};
use typst_layout::layout_fragment;

use crate::manifest::{Case, Kind};

pub struct FontSet {
    pub book: LazyHash<FontBook>,
    pub fonts: Vec<Font>,
}

impl FontSet {
    fn new(fonts: Vec<Font>) -> Self {
        Self { book: LazyHash::new(FontBook::from_fonts(&fonts)), fonts }
    }
}

/// Things shared by all cases of a run.
#[derive(Default)]
pub struct Shared {
    suite_library: OnceLock<Arc<LazyHash<Library>>>,
    suite_fonts: OnceLock<Arc<FontSet>>,
    libraries: Mutex<BTreeMap<String, Arc<LazyHash<Library>>>>,
    fonts: Mutex<BTreeMap<Vec<String>, Arc<FontSet>>>,
}

impl Shared {
    fn library(&self, case: &Case) -> StrResult<Arc<LazyHash<Library>>> {
        if case.kind == Kind::Suite {
            return Ok(self
                .suite_library
                .get_or_init(|| Arc::new(LazyHash::new(suite_library())))
                .clone());
        }
        let key = format!("{:?}{:?}", case.features, case.inputs);
        let mut map = self.libraries.lock().unwrap();
        if let Some(lib) = map.get(&key) {
            return Ok(lib.clone());
        }
        let mut features = vec![];
        for name in &case.features {
            features.push(match name.as_str() {
                "html" => Feature::Html,
                "bundle" => Feature::Bundle,
                "a11y-extras" => Feature::A11yExtras,
                _ => bail!("unknown feature {name}"),
            });
        }
        let inputs: Dict = case
            .inputs
            .iter()
            .map(|(k, v)| (k.as_str().into(), v.as_str().into_value()))
            .collect();
        let lib = Library::builder()
            .with_inputs(inputs)
            .with_features(features.into_iter().collect::<Features>())
            .build();
        let lib = Arc::new(LazyHash::new(lib));
        map.insert(key, lib.clone());
        Ok(lib)
    }

    fn font_set(&self, case: &Case) -> Arc<FontSet> {
        let embedded = || typst_assets::fonts().flat_map(|data| Font::iter(Bytes::new(data)));
        if case.kind == Kind::Suite {
            return self
                .suite_fonts
                .get_or_init(|| {
                    let dev = typst_dev_assets::fonts()
                        .flat_map(|data| Font::iter(Bytes::new(data)));
                    Arc::new(FontSet::new(embedded().chain(dev).collect()))
                })
                .clone();
        }
        let mut map = self.fonts.lock().unwrap();
        map.entry(case.fonts.clone())
            .or_insert_with(|| {
                let mut fonts: Vec<Font> = embedded().collect();
                for path in &case.fonts {
                    let mut files = vec![];
                    font_files(Path::new(path), &mut files);
                    files.sort();
                    for file in files {
                        if let Ok(data) = std::fs::read(&file) {
                            fonts.extend(Font::iter(Bytes::new(data)));
                        }
                    }
                }
                Arc::new(FontSet::new(fonts))
            })
            .clone()
    }
}

fn font_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            font_files(&entry.path(), out);
        }
    } else if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(&*e.to_lowercase(), "ttf" | "otf" | "ttc" | "otc"))
    {
        out.push(path.into());
    }
}

pub struct CaseWorld {
    library: Arc<LazyHash<Library>>,
    fonts: Arc<FontSet>,
    main: FileId,
    source: Option<Source>,
    files: FileStore<Loader>,
    time: Time,
}

impl CaseWorld {
    pub fn new(shared: &Shared, case: &Case) -> StrResult<Self> {
        let vpath = match VirtualPath::new(&case.main) {
            Ok(path) => path,
            Err(_) => bail!("invalid main path"),
        };
        // Unique ids would leak too, but interned ones let comemo share work.
        let main = RootedPath::new(VirtualRoot::Project, vpath).intern();
        Ok(Self {
            library: shared.library(case)?,
            fonts: shared.font_set(case),
            main,
            source: case.source.as_ref().map(|text| Source::new(main, text.clone())),
            files: FileStore::new(Loader {
                suite: case.kind == Kind::Suite,
                root: PathBuf::from(&case.root),
                assets: case.assets.as_ref().map(PathBuf::from),
                packages: case.packages.iter().map(PathBuf::from).collect(),
            }),
            time: Time::fixed_timestamp(case.timestamp)?,
        })
    }
}

impl World for CaseWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.fonts.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        match &self.source {
            Some(source) if id == self.main => Ok(source.clone()),
            _ => self.files.source(id),
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        match &self.source {
            Some(source) if id == self.main => Ok(Bytes::from_string(source.clone())),
            _ => self.files.file(id),
        }
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.fonts.get(index).cloned()
    }

    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.time.today(offset)
    }
}

struct Loader {
    suite: bool,
    root: PathBuf,
    assets: Option<PathBuf>,
    packages: Vec<PathBuf>,
}

impl Loader {
    /// The path on disk and the path to show in error messages.
    fn resolve(&self, id: FileId) -> FileResult<(PathBuf, PathBuf)> {
        let vpath = id.vpath();
        match id.root() {
            VirtualRoot::Project => {
                let full: PathBuf = vpath.realize(&self.root).map_err(FileError::from)?;
                if !self.suite {
                    return Ok((full.clone(), full));
                }
                let shown: PathBuf = vpath.realize(Path::new("")).map_err(FileError::from)?;
                if let (Some(assets), Ok(rest)) = (&self.assets, shown.strip_prefix("assets/")) {
                    return Ok((assets.join(rest), shown));
                }
                Ok((full, shown))
            }
            VirtualRoot::Package(spec) => {
                if self.suite {
                    let dir = format!("tests/packages/{}-{}", spec.name, spec.version);
                    let shown: PathBuf =
                        vpath.realize(Path::new(&dir)).map_err(FileError::from)?;
                    return Ok((self.root.join(&shown), shown));
                }
                let sub = format!("{}/{}/{}", spec.namespace, spec.name, spec.version);
                for base in &self.packages {
                    let dir = base.join(&sub);
                    if dir.is_dir() {
                        let full: PathBuf = vpath.realize(&dir).map_err(FileError::from)?;
                        return Ok((full.clone(), full));
                    }
                }
                Err(FileError::Package(PackageError::NotFound(spec.clone())))
            }
        }
    }
}

impl FileLoader for Loader {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        let (path, shown) = self.resolve(id)?;
        let f = |e| FileError::from_io(e, &shown);
        if std::fs::metadata(&path).map_err(f)?.is_dir() {
            Err(FileError::IsDirectory)
        } else {
            std::fs::read(&path).map(Bytes::new).map_err(f)
        }
    }
}

/// The extended standard library for testing.
fn suite_library() -> Library {
    let mut lib = Library::builder().with_features(Features::all()).build();
    let scope = lib.global.scope_mut();
    scope.define_func::<test>();
    scope.define_func::<test_repr>();
    scope.define_func::<print>();
    scope.define_func::<lines>();
    scope.define_func::<bounds>();
    scope.define("conifer", Color::from_u8(0x9f, 0xEB, 0x52, 0xFF));
    scope.define("forest", Color::from_u8(0x43, 0xA1, 0x27, 0xFF));

    lib.styles.set(PageElem::width, Smart::Custom(Abs::pt(120.0).into()));
    lib.styles.set(PageElem::height, Smart::Auto);
    lib.styles.set(
        PageElem::margin,
        Smart::Custom(Margin::splat(Some(Smart::Custom(Abs::pt(10.0).into())))),
    );
    lib.styles.set(TextElem::size, TextSize(Abs::pt(10.0).into()));
    lib
}

#[func]
fn test(lhs: Value, rhs: Value) -> StrResult<NoneValue> {
    if lhs != rhs {
        bail!("Assertion failed: {} != {}", lhs.repr(), rhs.repr());
    }
    Ok(NoneValue)
}

#[func]
fn test_repr(lhs: Value, rhs: Value) -> StrResult<NoneValue> {
    if lhs.repr() != rhs.repr() {
        bail!("Assertion failed: {} != {}", lhs.repr(), rhs.repr());
    }
    Ok(NoneValue)
}

#[func]
fn print(#[variadic] values: Vec<Value>) -> NoneValue {
    let mut out = std::io::stderr().lock();
    let _ = writeln!(out, "> {values:?}");
    NoneValue
}

/// Generates `count` lines of text based on the numbering.
#[func]
fn lines(
    engine: &mut Engine,
    context: Tracked<Context>,
    span: Span,
    count: u64,
    #[default(Numbering::Pattern(NumberingPattern::from_str("A").unwrap()))]
    numbering: Numbering,
) -> SourceResult<Value> {
    (1..=count)
        .map(|n| numbering.apply(engine, context, span, &[n]))
        .collect::<SourceResult<Array>>()?
        .join(Some('\n'.into_value()), None, None)
        .at(span)
}

/// Display boundaries and the baseline around some content's frames.
#[func]
fn bounds(content: Content) -> SourceResult<Content> {
    Ok(BlockElem::multi_layouter(Packed::new(BoundsElem::new(content)), layout_bounds)
        .pack())
}

#[elem]
struct BoundsElem {
    #[positional]
    #[required]
    body: Content,
}

fn layout_bounds(
    elem: &Packed<BoundsElem>,
    engine: &mut Engine,
    locator: Locator,
    styles: StyleChain,
    regions: Regions,
) -> SourceResult<Fragment> {
    let mut fragment = layout_fragment(engine, &elem.body, locator, styles, regions)?;
    for frame in &mut fragment {
        frame.mark_box_in_place();
    }
    Ok(fragment)
}
