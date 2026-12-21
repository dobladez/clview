//! What the viewer shows: a source of pages, and the backends that open and render them. The
//! pager and the printer in `view` see only the traits here; each backend brings its own renderer
//! and its own threads, so one can cancel or time out work the way it knows how.

#[cfg(feature = "convert")]
mod convert;
#[cfg(feature = "slides")]
mod deckcraft;
mod dir;
#[cfg(feature = "epub")]
mod epub;
mod folder;
#[cfg(feature = "sheet")]
mod gridcraft;
#[cfg(any(feature = "word", feature = "sheet", feature = "slides"))]
mod head;
#[cfg(feature = "image")]
mod image;
mod joined;
mod later;
#[cfg(feature = "word")]
mod markup;
#[cfg(feature = "mermaid")]
mod mermaid;
#[cfg(feature = "org")]
mod org;
#[cfg(feature = "pdf")]
mod pdfcraft;
#[cfg(feature = "word")]
mod picture;
#[cfg(feature = "word")]
mod slug;
#[cfg(feature = "svg")]
mod svg;
#[cfg(feature = "tar")]
mod tar;
#[cfg(any(feature = "pdf", feature = "word", feature = "slides"))]
mod texts;
mod threads;
#[cfg(any(feature = "zip", feature = "tar"))]
mod tree;
#[cfg(feature = "word")]
mod wordcraft;
mod worker;
#[cfg(feature = "zip")]
mod zip;
#[cfg(any(feature = "zip", feature = "epub"))]
mod zipped;

use std::fs::File;
use std::io::{Read, Seek};
use std::ops::{Deref, Range};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use crate::args::{OptionSpec, OwnedOptions, Parsed};
pub(crate) use dir::Directory;
pub(crate) use folder::{Badge, Folder};
pub(crate) use joined::{Joined, Part};
pub(crate) use later::{Handle, Later, Openers};
pub(crate) use worker::{Worker, serve};

/// The backends this build has, in the order they are asked for their claim on a file. The
/// strongest claim wins ([`opener`], [`Basis`]), wherever its backend is: the order settles only
/// claims on one rung. The converters first: a tool the reader names for a fenced block's language
/// draws the block ([`fenced`]), and a tool that clv ships takes a file by its name before a
/// backend that goes by a line of its text (Org's mode line). Tar before the pictures: a tar starts
/// with its first file's name, which may start as a picture's signature does. Presentations before
/// documents: a zip that holds both `ppt/` and `word/` is a presentation. Org after the documents'
/// backend, which so names its formats first where the viewer names those that have a setting
/// (`(Markdown, HTML and others do)`): a `.md` whose first line says it is Org is Markdown.
pub(crate) const BACKENDS: &[&dyn Backend] = &[
    #[cfg(feature = "convert")]
    &convert::Converters,
    #[cfg(feature = "svg")]
    &svg::Svg,
    #[cfg(feature = "mermaid")]
    &mermaid::Mermaid,
    #[cfg(feature = "tar")]
    &tar::Tar,
    #[cfg(feature = "slides")]
    &deckcraft::Deckcraft,
    #[cfg(feature = "word")]
    &wordcraft::Wordcraft,
    #[cfg(feature = "org")]
    &org::Org,
    #[cfg(feature = "sheet")]
    &gridcraft::Gridcraft,
    #[cfg(feature = "epub")]
    &epub::Epub,
    #[cfg(feature = "pdf")]
    &pdfcraft::Pdfcraft,
    #[cfg(feature = "image")]
    &image::Images,
    #[cfg(feature = "zip")]
    &zip::Zip,
];

/// clv run again as `clv --run-capped <dir> <stdin> <program> <args…>`, to start a converter's
/// program in a session of its own and watch over it: the converters' supervisor, where this build
/// has them. Returns only when it can't run the program.
#[cfg(unix)]
pub(crate) fn run_capped(args: &[String]) -> Result<(), String> {
    #[cfg(feature = "convert")]
    return convert::run_capped(args);
    #[cfg(not(feature = "convert"))]
    {
        let _ = args;
        Err("--run-capped: this build runs no external tools".into())
    }
}

/// The worker processes this build has, by name: the work a backend does in a process of its own
/// ([`Worker`]), clv run again as `clv --worker <name>`.
pub(crate) const WORKERS: &[&'static dyn Worker] = &[
    #[cfg(feature = "svg-html")]
    &svg::LABELS,
    #[cfg(feature = "pdf")]
    &pdfcraft::TEXT,
    #[cfg(feature = "mermaid")]
    &mermaid::DIAGRAMS,
    #[cfg(feature = "epub")]
    &epub::PACKAGE,
    #[cfg(feature = "org")]
    &org::DOCUMENTS,
    #[cfg(feature = "slides")]
    &deckcraft::SLIDES,
];

/// How much of a file a backend sees to decide whether it opens it: a PDF's header may come
/// anywhere in its first 1024 bytes.
const HEAD: u64 = 1024;

/// What a backend's claim on a file rests on: the rungs that the claims on one file are ranked by,
/// from the weakest to the strongest
/// ([ADR-0050](../docs/adr/0050-the-strongest-claim-on-a-file-wins-by-what-it-rests-on.md)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(
    not(all(feature = "convert", feature = "pdf", feature = "zip", feature = "word")),
    allow(dead_code, reason = "which rungs a claim is made on depends on the backends built")
)]
pub(crate) enum Basis {
    /// Bytes that other formats' files can hold too: a PDF's header past its first byte, a
    /// picture's signature in letters at the start of what may be text.
    Mark,
    /// An extension, or a line of the text that names the format (a mode line), with or without
    /// what else the text says: that it is text, a diagram's first word.
    Name,
    /// The signature of a container that many formats share: a zip, a compound file, a
    /// compression.
    Container,
    /// Such a signature, and a name of the format.
    ContainerAndName,
    /// Bytes or a structure that only this format has: a signature where the format puts it, what
    /// a zip of its kind holds, a root element.
    Content,
    /// The reader's config names the format.
    Config,
}

/// A backend's claim on a file ([`Backend::claim`]): the format it would open it as, and how it
/// knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Claim {
    pub(crate) basis: Basis,
    /// The format, as `--help` names it ([`Format::name`]).
    pub(crate) format: &'static str,
    /// What the backend found in the file's first bytes, in a few words: `a compound file`. Empty
    /// for a claim by the name alone.
    pub(crate) found: &'static str,
    /// The extension the claim rests on, without its dot, where it rests on one.
    pub(crate) name: Option<&'static str>,
}

#[cfg_attr(
    not(all(feature = "convert", feature = "pdf", feature = "zip", feature = "word")),
    allow(dead_code, reason = "how a claim is made depends on the backends built")
)]
impl Basis {
    /// What a claim on this rung rests on, as the pager says why a file went to its backend
    /// ([`why`]): `its container and name`.
    pub(crate) fn rests_on(self) -> &'static str {
        match self {
            Self::Mark => "a mark",
            Self::Name => "its name",
            Self::Container => "its container",
            Self::ContainerAndName => "its container and name",
            Self::Content => "its content",
            Self::Config => "your config",
        }
    }

    /// The rung, as `--which` says it.
    pub(crate) fn says(self) -> &'static str {
        match self {
            Self::Mark => "mark",
            Self::Name => "name",
            Self::Container => "container",
            Self::ContainerAndName => "container and name",
            Self::Content => "content",
            Self::Config => "config",
        }
    }
}

/// The file that another wraps, and the backends that it is opened among
/// ([`Backend::unwrapped`]).
pub(crate) type Unwrapped = (Input, Vec<&'static dyn Backend>);

/// What `--which` says of a file ([`which`]): each claim on it, in the backends' order, and the
/// one chosen; and where the backend chosen unwraps the file (a compression), the same of the
/// file that it wraps, or why that can't be read.
pub(crate) struct Which {
    pub(crate) claims: Vec<Claim>,
    pub(crate) chosen: Option<usize>,
    pub(crate) wraps: Option<Result<Box<Which>, String>>,
}

/// The claims of `backends` on the file at `path`, and the one chosen, as a file is given to a
/// backend ([`opener`]), with nothing opened. A file that its backend unwraps is followed one
/// step, to the file that it wraps, and no further.
pub(crate) fn which(path: &str, backends: &[&dyn Backend]) -> Result<Which, String> {
    let bare = |claims: Vec<(&dyn Backend, Claim)>| claims.into_iter().map(|(_, claim)| claim).collect();
    let input = Input::open(path)?;
    let all = claims(backends, &input.path, &input.head);
    let at = chosen(&all, &input.path);
    let wraps = at.and_then(|at| all.get(at)).and_then(|(backend, _)| backend.unwrapped(input)).map(|unwrapped| {
        unwrapped.map(|(input, among)| {
            let all = claims(&among, &input.path, &input.head);
            Box::new(Which { chosen: chosen(&all, &input.path), claims: bare(all), wraps: None })
        })
    });
    Ok(Which { claims: bare(all), chosen: at, wraps })
}

#[cfg_attr(
    not(all(feature = "convert", feature = "pdf", feature = "zip", feature = "word")),
    allow(dead_code, reason = "how a claim is made depends on the backends built")
)]
impl Claim {
    /// A claim to open a file as `format`, on `basis`, by what was `found` in its first bytes.
    pub(crate) const fn by(basis: Basis, format: &'static str, found: &'static str) -> Self {
        Self { basis, format, found, name: None }
    }

    /// This claim, resting on the extension `name` too.
    pub(crate) const fn named(self, name: &'static str) -> Self {
        Self { name: Some(name), ..self }
    }
}

/// A kind of file the viewer shows, and how it opens one. On any thread: a list's files are opened
/// off the thread that shows them ([`Later`]).
pub(crate) trait Backend: Sync {
    /// Its name, as messages give it.
    fn name(&self) -> &'static str;
    /// What it shows, in a word or two, for `--help` and for a file no backend opens: "PDFs",
    /// "documents". Which formats, [`Backend::formats`] says.
    fn shows(&self) -> &'static str;
    /// The formats it shows, for `--help`: taken from the tables [`Backend::claim`] goes by, so
    /// that the two can't disagree.
    fn formats(&self) -> Vec<Format>;
    /// The libraries it reads and draws its files through, by their crates' names, for `--help` to
    /// credit. None for a backend that does it all itself.
    fn credits(&self) -> &[&'static str];
    /// The options it takes, beyond the viewer's own.
    fn options(&self) -> &'static [OptionSpec];
    /// Whether its options are taken for any file, whichever backend opens it: it shows what other
    /// backends' files hold (a document's blocks, a list's files), so its options hold wherever
    /// those are. Not by default: an option of a backend that opens none of the files is refused.
    fn options_apply_to_all(&self) -> bool {
        false
    }
    /// The settings it declares: what the reader may change while its files are shown, with keys of
    /// their own, and which [`Source::settings`] says a file has. None by default.
    fn settings(&self) -> &'static [Setting] {
        &[]
    }
    /// Its claim on the file at `path`, going by `head`, the file's first [`HEAD`] bytes or all of
    /// a shorter file: the format it would open the file as, and what that rests on ([`Basis`]).
    /// `None` for a file it doesn't open. Of the claims on a file, the strongest wins ([`opener`]),
    /// so a backend claims whatever it would open, and says truly how it knows.
    fn claim(&self, path: &str, head: &[u8]) -> Option<Claim>;
    /// The file that `input` wraps, where this backend's file is another file compressed, read as
    /// far as that file's first bytes, with the backends that it is opened among; or why it can't
    /// be read. What `--which` asks next of a file that this backend is chosen for. `None` by
    /// default, and for a file that wraps none.
    fn unwrapped(&self, _input: Input) -> Option<Result<Unwrapped, String>> {
        None
    }
    /// `input` opened, with the values `options` gives its own options: its pages, or for a file
    /// that holds files (an archive), a container of them. A backend that lays a file out for the
    /// room it is shown in ([`Backend::open_at`]) takes a room of its own here.
    fn open(&self, input: Input, options: &Parsed<'_>) -> Result<Opened, String>;
    /// [`Backend::open`], for a file shown in `room`: the viewer opens every file through this, and
    /// only a backend that lays a file out for the room it is shown in (a document with no page of
    /// its own) looks at it; the rest open as they do without one.
    fn open_at(&self, input: Input, options: &Parsed<'_>, _room: Room) -> Result<Opened, String> {
        self.open(input, options)
    }
    /// [`Backend::open_at`], for a list's tile, which shows the first page alone: a backend may open
    /// only what that page needs, and say so ([`Source::tile`]). The file it opens to is then opened
    /// whole when the reader goes into it. By default, the whole file.
    fn open_tile(&self, input: Input, options: &Parsed<'_>, room: Room) -> Result<Opened, String> {
        self.open_at(input, options, room)
    }
    /// What a list may know of the file at `path`, which starts with `head`, without opening it: for
    /// a backend whose [`Backend::open`] costs more than a list of hundreds should spend on files
    /// the reader may never come to, and which then opens to pages, never to a container. `None`
    /// opens it as the list is listed: it costs little, or it may hold files.
    fn deferred(&self, _path: &str, _head: &[u8]) -> Option<Deferred> {
        None
    }
    /// Whether a document may show what it opens as a picture: its first page, drawn by this backend.
    /// Not what may hold other files or refer to pictures of its own, so that a document can't come to
    /// draw itself.
    fn draws_pictures(&self) -> bool {
        false
    }
    /// Whether it runs a program of the machine to show a file. Nothing such a program made runs one
    /// in turn ([`Input::made`]): no document it wrote has its blocks drawn by such a backend, so
    /// that a program's output can't come to run it again. Not by default.
    #[cfg_attr(not(feature = "word"), expect(dead_code, reason = "only documents ask, of what draws their blocks and pictures"))]
    fn runs_programs(&self) -> bool {
        false
    }
    /// The name of the table of the config that it reads (`tool`, for `[tool.<Name>]`), if it
    /// reads one: the viewer reads that table from the reader's config and hands it over
    /// ([`Backend::configure`]). None by default.
    fn table(&self) -> Option<&'static str> {
        None
    }
    /// The table of the config that it declares ([`Backend::table`]), as the reader's config has
    /// it (`None` where it has none), with the options that the command line and the config set;
    /// or the line of the table where something is wrong in it, and what. Asked once, before any
    /// file is opened, of a backend that declares a table.
    fn configure(&self, _table: Option<&Table>, _options: &Parsed<'_>) -> Result<(), (usize, String)> {
        Ok(())
    }
    /// Examples of its table ([`Backend::table`]), which a config's template writes, commented out.
    /// None by default.
    fn template(&self) -> Table {
        Table::default()
    }
    /// What it was refused for want of the reader's consent, not yet given: a picture of a document,
    /// which can't show a page that asks ([`Consent`]). None by default.
    fn refused(&self) -> Vec<Consent> {
        Vec::new()
    }
    /// What it couldn't run for a document's pictures for want of a program, each said once in a
    /// whole message (`Graphviz not run: "dot" is not installed`). None by default.
    fn not_run(&self) -> Vec<String> {
        Vec::new()
    }
    /// What it keeps of the files that it couldn't show, let go of: the reader asks for one again, and
    /// what was wrong may have passed. Nothing by default.
    fn forget_failures(&self) {}
    /// What it still runs for the viewer, stopped as clv exits, with what it left on disk: a
    /// converter's program, which has a session of its own and would outlive clv, and its temporary
    /// files. Nothing by default.
    fn stop(&self) {}
    /// What `--help` shows of it beyond its formats, as a table, with the options `options` that
    /// the config sets. `--help` then lists its formats by name alone. None by default.
    fn tabled(&self, _options: &Parsed<'_>) -> Option<Tabled> {
        None
    }
}

/// What a backend asks the reader to allow before it shows a file: a program of the reader's
/// machine run on it. The page that asks says the key; the viewer's command allows it
/// ([`Source::consent`], [`Backend::refused`]), and keeps it in the option `option`, of names
/// ([`crate::args::Shape::Names`]), by adding `value`.
#[derive(Clone)]
pub(crate) struct Consent {
    /// What is allowed, as the reader is told: `Graphviz`.
    pub(crate) name: String,
    /// What the reader allows clv to use, as the status line names it: `"dot"`.
    pub(crate) subject: String,
    pub(crate) option: &'static str,
    pub(crate) value: String,
    /// Allows it, for this run.
    pub(crate) allow: Arc<dyn Fn() + Send + Sync>,
    /// Whether it allows it for its file alone: the viewer keeps nothing of it for the autosave
    /// file, and says so. The viewer allows it only on the file's own page, never on a list's tile,
    /// whose card says less.
    pub(crate) once: bool,
    /// Whether it is allowed now.
    pub(crate) given: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The file that asked, opened again once it is allowed, with the viewer's options and for the
    /// room given: a file held in another (an archive's), which has no path to be opened by again.
    /// None where nothing holds it.
    pub(crate) again: Option<Reopener>,
}

/// What opens the page that says why a file wasn't opened, given that ([`Source::unopened`]).
pub(crate) type Unopened = Box<dyn FnOnce(&str) -> Result<Box<dyn Source + Send>, String> + Send>;

/// Where what a file's pictures are refused for want of the reader's consent is said, for the
/// document that refers to them ([`Input::refusing_into`]).
pub(crate) type Refusals = Arc<Mutex<Vec<Consent>>>;

/// How a file that asked is opened again ([`Consent::again`]).
pub(crate) type Reopener = Arc<dyn Fn(&Parsed<'_>, Room) -> Result<Box<dyn Source + Send>, String> + Send + Sync>;

/// A table that `--help` shows of a backend ([`Backend::tabled`]): a heading, the titles of its
/// columns, and its rows, a cell for each column. The viewer lays it out: every cell made printable,
/// each column as wide as its widest cell, and the last column's cells wrapped within it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tabled {
    pub(crate) heading: String,
    pub(crate) columns: Vec<&'static str>,
    pub(crate) rows: Vec<Vec<String>>,
}

/// A table of the config, as the viewer hands it to the backend that declares it
/// ([`Backend::configure`]): each key, in the order of the file, with its line and its value. Never
/// the TOML parser's own types, which only the viewer names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Table(pub(crate) Vec<Item>);

/// A key of a [`Table`]: its name, the line it is on (from 1), and its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) key: String,
    pub(crate) line: usize,
    pub(crate) value: Data,
}

/// The value of an [`Item`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Data {
    Text(String),
    Integer(i64),
    Boolean(bool),
    Array(Vec<Data>),
    Table(Table),
    /// A value of another kind (a float, a date), as the config writes it.
    Other(String),
}

impl Data {
    /// What it is, as an error says what it got: a short one as it is.
    #[cfg_attr(not(feature = "convert"), expect(dead_code, reason = "only converters read a table"))]
    pub(crate) fn got(&self) -> String {
        match self {
            Self::Text(text) => format!("{text:?}").chars().take(40).collect(),
            Self::Integer(integer) => integer.to_string(),
            Self::Boolean(on) => on.to_string(),
            Self::Array(_) => "an array".into(),
            Self::Table(_) => "a table".into(),
            Self::Other(written) => written.chars().take(40).collect(),
        }
    }
}

/// What a page is laid out for, when a document has no page of its own: the pages area of the
/// window, all of it the viewer's to say and none of it a document's. The area's columns and rows
/// (the window less the status line's row), a cell's width and height in pixels, exactly the cell
/// the pages are fitted with (for text cells a sampling cell, 1.25 × 2 for a 10 × 16 terminal cell:
/// rounding it would change its shape), the cells between two pages side by side, and how many pages
/// the reader asked to have to a row of it (`--per-row`, `,` and `.`), as the grid draws them: `None`
/// at `auto`, where the document decides (one, or two as a book). A room is input like any other: a
/// backend checks what it computes from one. Rooms are only ever compared through [`Room::same`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) cell_w: f32,
    pub(crate) cell_h: f32,
    pub(crate) gap: u16,
    pub(crate) per_row: Option<u16>,
}

/// How far two cells may differ, as a share of either side, and still be the same room: a window
/// dragged by a few pixels changes a cell's size by a fraction, and lays nothing out again.
const SAME_CELL: f32 = 0.02;

impl Room {
    /// Whether `other` is the same room: the same columns, rows, gap and pages to a row, and a cell within
    /// [`SAME_CELL`] of this one's, width and height each. A font change in the terminal, which
    /// changes the cell by more and the columns and rows with it, isn't.
    pub(crate) fn same(&self, other: &Self) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= a.abs().max(b.abs()) * SAME_CELL;
        self.cols == other.cols
            && self.rows == other.rows
            && self.gap == other.gap
            && self.per_row == other.per_row
            && near(self.cell_w, other.cell_w)
            && near(self.cell_h, other.cell_h)
    }
}

/// Where a [`Setting`]'s values sit for a document in a room ([`Source::bounds`]): both for that
/// room and the values the document is laid out with, so they change when either does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bounds {
    /// Where the setting's named value sits among its numbers (a page as wide as the window, at
    /// the characters its line holds), so that stepping up from it goes on to the next number and
    /// the steps pass through it. `None` for a named value that sits nowhere.
    pub(crate) named_at: Option<u32>,
    /// The most a number is laid out at here (the longest line the room holds): a number past it
    /// is kept, and laid out at it.
    pub(crate) most: Option<u32>,
}

/// What a list knows of a file it hasn't opened ([`Backend::deferred`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Deferred {
    /// The settings it has ([`Source::settings`]).
    pub(crate) settings: &'static [&'static str],
}

/// Something the reader may change while a file is shown, which its backend declares
/// ([`Backend::settings`]), as it declares its options: Markdown on dark paper. The viewer holds one
/// value of it for the whole run, steps it by its keys, and sends it with every render
/// ([`Request::values`]); the backend decides what it draws from it.
///
/// A setting is known by its name alone. Two backends that declare one of the same name share it:
/// one value, one set of keys and one option for the whole run, whichever backend's file is shown,
/// each backend drawing its own files by it as it likes. So they declare it alike, but for their
/// option's help, which `--help` lists under each; the viewer takes the rest from the first to
/// declare it. Which formats have it, their backends say ([`Format::settings`]), and the viewer says
/// nothing of a setting but what is declared: it knows no format
/// ([ADR-0033](../docs/adr/0033-backends-share-a-setting-by-declaring-its-name.md)).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Setting {
    /// What it is called, in [`Values`] and in what the reader is told (`width 72`).
    pub(crate) name: &'static str,
    /// Its named values, in the order its [`Keys::Cycle`] goes through them.
    pub(crate) named: &'static [Named],
    /// The numbers it takes too, if any.
    pub(crate) numbers: Option<Numbers>,
    /// Where it starts, unless its option says otherwise; and with `auto`, where a terminal that
    /// doesn't say its background starts.
    pub(crate) default: Value,
    /// Where a count of 0 before one of its keys goes (`0]`): back to the window's width, to 100%.
    /// Only a setting with numbers takes a count, so only there does it matter.
    pub(crate) zero: Value,
    /// Where it starts by the terminal's background, if it does: then its option takes `auto` too.
    pub(crate) auto: Option<Auto>,
    /// The keys it suggests for its commands in the pager, which the keymaps take.
    pub(crate) keys: Keys,
    /// The command-line option that sets it, taken whatever the files are.
    pub(crate) option: OptionSpec,
    /// What its keys do to the files that have it, as `?` lists them before the names of formats
    /// that do ([`Format::settings`]): `light on dark, or dark on light`, listed as `light on dark,
    /// or dark on light (Markdown, HTML and others)`. It writes no key: where it names one, it
    /// writes the command between braces, `72{increase-width} sets 72`, and the viewer puts the key
    /// bound to that command there, which a reader's config may have changed.
    pub(crate) help: &'static str,
    /// What the files that have it do, as said of one that doesn't and of those that do: `go dark`.
    /// Its keys say so on a file that hasn't it, with the names of formats that have
    /// ([`Format::settings`]): `this format doesn't go dark (Markdown, HTML and others do)`.
    pub(crate) does: &'static str,
    /// What a change of its value takes.
    pub(crate) effect: Effect,
    /// Whether its numbers say how wide a page is, as a count of pages to a row does on a document laid
    /// out for the room ([`Room::per_row`]): then the last of the two the reader sets wins. A count sets
    /// it back to its default, and a number of it, typed or stepped to, sets the count back to `auto`.
    pub(crate) sets_width: bool,
}

/// What a change of a [`Setting`]'s value takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    /// The pages drawn again with it, wherever they are shown, a list's tiles too: a request
    /// carries it ([`Request::values`]).
    Redraw,
    /// The document on screen laid out again at it, as a new source ([`Source::relayout`]); a
    /// list's tiles keep the layout they were opened with, and a request's value does nothing.
    Relayout,
}

/// A named value of a [`Setting`], and what the reader is told on going to it (`light on dark`).
/// Where it sits among the setting's numbers, if it does, depends on the room a document is shown
/// in, so the document says ([`Source::bounds`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) name: &'static str,
    pub(crate) says: &'static str,
}

/// The numbers a [`Setting`] takes: from `least` to `most`, its keys stepping to the multiples of
/// `step`, each said with `unit` after it (`%`; nothing for a count of characters).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Numbers {
    pub(crate) least: u32,
    pub(crate) most: u32,
    pub(crate) step: u32,
    pub(crate) unit: &'static str,
}

/// Which of a [`Setting`]'s named values it starts at by the terminal's background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Auto {
    pub(crate) light: &'static str,
    pub(crate) dark: &'static str,
}

/// The keys a [`Setting`] suggests for its commands in the pager. The viewer names the commands from
/// the setting (`cycle-theme`; `decrease-width` and `increase-width`) and binds these keys to them in its keymaps,
/// after its own: a suggestion never takes a key the viewer binds, nor another setting's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    /// One, for the command that goes to the next named value, after the last the first.
    #[cfg_attr(not(any(feature = "word", feature = "mermaid", test)), expect(dead_code, reason = "only documents and diagrams have a setting"))]
    Cycle(char),
    /// Two, for the commands that go a step down and a step up among the numbers, and the named value
    /// set among them ([`Bounds::named_at`]).
    #[cfg_attr(not(any(feature = "word", test)), expect(dead_code, reason = "only documents have a setting with numbers"))]
    Step(char, char),
    /// None of its own: the viewer's zoom commands step it among the numbers as [`Keys::Step`]'s do,
    /// with a count setting the number: a font size. They go to the setting only
    /// on a document that has it, shown by itself without `--pages`; everywhere else they zoom, as
    /// they always did. The one place a setting takes the viewer's keys
    /// ([ADR-0023](../docs/adr/0023-the-window-is-the-page-of-markdown-and-html.md)). Named by the
    /// viewer, which asks a setting whether it is on these keys, so live in every build.
    Zoom,
}

/// A [`Setting`]'s value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Named(&'static str),
    Number(u32),
}

/// The most settings a build may declare: [`Values`] holds as many, to be `Copy` as a request is.
pub(crate) const MAX_SETTINGS: usize = 8;

/// The value of each setting, by its name, as a render is asked for with them. One not in it is at
/// its default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Values([Option<(&'static str, Value)>; MAX_SETTINGS]);

impl Values {
    /// Setting `name`'s value, if it has one here.
    pub(crate) fn get(&self, name: &str) -> Option<Value> {
        self.0.iter().flatten().find(|(named, _)| *named == name).map(|(_, value)| *value)
    }

    /// Setting `name` to `value`: whether there was room, [`MAX_SETTINGS`] in all.
    pub(crate) fn set(&mut self, name: &'static str, value: Value) -> bool {
        let slot = match self.0.iter().position(|slot| slot.is_some_and(|(named, _)| named == name)) {
            Some(at) => self.0.get_mut(at),
            None => self.0.iter_mut().find(|slot| slot.is_none()),
        };
        slot.map(|slot| *slot = Some((name, value))).is_some()
    }
}

/// A format a backend shows, as `--help` lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    /// What it is called: "PDF", "Word".
    pub(crate) name: &'static str,
    /// The extensions that tell a file of it where its first bytes can't (a TGA has no
    /// signature; a compound file may as well be a workbook), in lowercase, without the dot.
    /// Empty for a format known by how a file starts alone.
    pub(crate) extensions: &'static [&'static str],
    /// The languages a document's fenced block of it is written in, in lowercase: ` ```mermaid ` in
    /// Markdown, `<pre><code class="language-mermaid">` in HTML, which a document then shows as a
    /// picture of the block rather than its code ([`fenced`]). Matched without regard to case against
    /// the first word of the block's info string (` ```Mermaid title="x" ` is `mermaid`). Listed,
    /// never taken from [`extensions`](Format::extensions) nor from how the text starts: a fence's
    /// name may differ from an extension (` ```dot `, `.gv`), and a block of a format that lists none
    /// stays code (` ```svg `). Empty for most formats: only a backend that
    /// [draws pictures](Backend::draws_pictures) lists any, and no two list the same.
    ///
    /// A backend that lists one is opened with the block's text straight through [`Backend::open`],
    /// never asked for its [claim](Backend::claim) on it, under a name ending in its format's first
    /// extension. It is opened every time the document is read: to size the block, again for the
    /// first render, again for every relayout and every time the picture is let go of and drawn
    /// again. So it keeps what it made of a text, as Mermaid's backend keeps each diagram's SVG, and
    /// answers the same text again from that.
    pub(crate) fences: &'static [&'static str],
    /// The settings its files have, by name, of those its backend declares ([`Backend::settings`]):
    /// what the viewer says of a setting names the formats that list it, in the backends' order
    /// (`this format doesn't go dark (Markdown, HTML and others do)`). What a file has is still its source's to say
    /// ([`Source::settings`]): this is what is said of the format. Empty for most formats.
    pub(crate) settings: &'static [&'static str],
    /// The extensions its files go by, in lowercase, without the dot: what the desktop picks the
    /// app that opens one by, and so what a file's real name must end in for the viewer to hand it
    /// to another app ([`named_as`]). Its [`extensions`](Format::extensions) unless said otherwise,
    /// and never empty for a format a backend lists.
    pub(crate) names: &'static [&'static str],
}

impl Format {
    /// The format called `name`, which goes by `extensions`, and lists no fence and no setting.
    #[cfg_attr(
        not(any(
            feature = "pdf",
            feature = "image",
            feature = "svg",
            feature = "mermaid",
            feature = "zip",
            feature = "tar",
            feature = "word",
            feature = "sheet",
            feature = "slides",
            test
        )),
        expect(dead_code, reason = "only a backend lists formats")
    )]
    pub(crate) const fn of(name: &'static str, extensions: &'static [&'static str]) -> Self {
        Self { name, extensions, fences: &[], settings: &[], names: extensions }
    }

    /// This format, its files going by the extensions `names` ([`Format::names`]), not only those
    /// it is told by.
    #[cfg_attr(not(any(feature = "pdf", feature = "word", test)), expect(dead_code, reason = "only PDFs and RTF go by a name they aren't told by"))]
    pub(crate) const fn named_by(self, names: &'static [&'static str]) -> Self {
        Self { names, ..self }
    }

    /// This format, its files having the settings `settings` ([`Format::settings`]).
    #[cfg_attr(not(any(feature = "mermaid", feature = "word", test)), expect(dead_code, reason = "only diagrams and documents have settings"))]
    pub(crate) const fn having(self, settings: &'static [&'static str]) -> Self {
        Self { settings, ..self }
    }

    /// This format, a document's fenced blocks in the languages `fences` drawn as pictures of it
    /// ([`Format::fences`]).
    #[cfg_attr(not(any(feature = "mermaid", test)), expect(dead_code, reason = "only diagrams are written in fenced blocks"))]
    pub(crate) const fn fenced(self, fences: &'static [&'static str]) -> Self {
        Self { fences, ..self }
    }

    /// Whether `path` ends in one of its [`extensions`](Format::extensions), in any case.
    #[cfg_attr(not(any(feature = "mermaid", feature = "org", test)), expect(dead_code, reason = "only diagrams and Org documents ask"))]
    pub(crate) fn named(&self, path: &str) -> bool {
        self.extension_of(path).is_some()
    }

    /// The one of its [`extensions`](Format::extensions) that `path` ends in, in any case.
    pub(crate) fn extension_of(&self, path: &str) -> Option<&'static str> {
        let extension = std::path::Path::new(path).extension().and_then(|e| e.to_str())?;
        self.extensions.iter().copied().find(|x| extension.eq_ignore_ascii_case(x))
    }
}

/// What a backend opened a file to.
pub(crate) enum Opened {
    #[cfg_attr(
        not(any(feature = "pdf", feature = "image", feature = "svg", feature = "word", feature = "sheet", feature = "slides", test)),
        expect(dead_code, reason = "only PDFs, images, drawings, documents, spreadsheets and presentations have pages")
    )]
    Pages(Box<dyn Source + Send>),
    #[cfg_attr(not(any(feature = "zip", feature = "tar", test)), expect(dead_code, reason = "only archives hold files"))]
    Files(Rc<dyn Container>),
}

/// A file being opened: its first bytes, read to choose a backend, and the rest still to read. A
/// file is read once, so a pipe (`/dev/stdin`) opens too.
pub(crate) struct Input {
    pub(crate) path: String,
    head: Vec<u8>,
    rest: Rest,
    /// The language of the fenced block this is, if it is one: the backend that lists it opens the
    /// block as that language's format, whatever its made-up name says ([`Input::fenced_in`]).
    fence: Option<Box<str>>,
    /// Whether a program of the machine made it, or made the file it was made from
    /// ([`Backend::runs_programs`]).
    made: bool,
    /// For a document's picture, where the backend that refuses it for want of the reader's consent
    /// says for what ([`Input::refuse`]).
    refusals: Option<Refusals>,
}

/// The rest of a file being opened.
enum Rest {
    /// A file of its own, read on from its head.
    File(File),
    /// A file held in another (an archive's), read from there: whole, again; only so far, if the
    /// holder can stop early ([`Bounded`]); its first bytes alone, if the holder can give them
    /// ([`Start`]); and what is beside it there, if the holder says ([`Beside`]).
    Held { again: Again, bounded: Option<Bounded>, start: Option<Start>, beside: Option<Arc<Beside>> },
}

/// A file held in another, read whole from it, every time it is called: within the holder's
/// limits, and on any thread, since a render reads it.
pub(crate) type Again = Arc<dyn Fn() -> Result<Vec<u8>, String> + Send + Sync>;

/// A file held in another, read from it to a bound of the reader's own: the whole file if it is no
/// more than that many bytes, else `None`, having unpacked no more than a byte past them, so a reader
/// that wants a small file doesn't unpack a large one whole. Within the holder's limits too.
pub(crate) type Bounded = Arc<dyn Fn(u64) -> Result<Option<Vec<u8>>, String> + Send + Sync>;

/// A file held in another, its first bytes: as many as asked for, or all of a shorter file, having
/// unpacked no more of it, so a reader that wants a picture's header doesn't unpack the picture.
/// Every time it is called, on any thread.
pub(crate) type Start = Arc<dyn Fn(u64) -> Result<Vec<u8>, String> + Send + Sync>;

/// What is beside a file held in another, read from its holder: the file at a path from the
/// holder's top, its names parted by `/` with no `.`, `..` or empty name among them (`docs/a.png`),
/// as a held file of its own, with its first bytes and how to read the rest; or why not. It is the
/// reader's to bring a path to that (a `..` from where it is, resolved, and refused above the top):
/// a holder finds only what it holds under that very name, so a path can't lead out of it. Every
/// time it is called, on any thread, and within the holder's limits
/// ([ADR-0037](../docs/adr/0037-what-is-beside-a-held-file-is-read-from-its-holder.md)).
pub(crate) type Near = Arc<dyn Fn(&str) -> Result<Input, String> + Send + Sync>;

/// How what is beside a held file in its holder is read ([`Near`]), and the file's own path from
/// the holder's top, as [`Near`] takes one (`docs/README.md`): what a document held in an archive
/// finds its pictures by, as one on disk does by its directory.
pub(crate) type Beside = (Near, String);

impl Input {
    fn open(path: &str) -> Result<Self, String> {
        let error = |e: std::io::Error| format!("{path}: {e}");
        let mut rest = File::open(path).map_err(error)?;
        let mut head = Vec::new();
        Read::by_ref(&mut rest).take(HEAD).read_to_end(&mut head).map_err(error)?;
        Ok(Self { path: path.to_owned(), head, rest: Rest::File(rest), fence: None, made: false, refusals: None })
    }

    /// The file at `path` in another, which starts with `head` (its first [`HEAD`] bytes, or all
    /// of a shorter file) and which `again` reads whole.
    #[cfg_attr(
        not(any(feature = "convert", feature = "mermaid", feature = "sheet", feature = "epub", feature = "org", feature = "tar", test)),
        expect(dead_code, reason = "only what a backend hands another is held so")
    )]
    fn held(path: String, head: Vec<u8>, again: Again) -> Self {
        Self { path, head, rest: Rest::Held { again, bounded: None, start: None, beside: None }, fence: None, made: false, refusals: None }
    }

    /// [`Input::held`], for a holder that can stop reading the file at a bound ([`Bounded`]).
    #[cfg_attr(
        not(any(feature = "zip", feature = "tar", feature = "epub", feature = "word", test)),
        expect(dead_code, reason = "only archives, books and documents' pictures are held so")
    )]
    fn held_bounded(path: String, head: Vec<u8>, again: Again, bounded: Bounded) -> Self {
        Self { path, head, rest: Rest::Held { again, bounded: Some(bounded), start: None, beside: None }, fence: None, made: false, refusals: None }
    }

    /// This file, made by a program of the machine if `made`, or from a file that was
    /// ([`Backend::runs_programs`]).
    #[cfg_attr(
        not(any(feature = "convert", feature = "org", feature = "epub", feature = "tar")),
        expect(dead_code, reason = "only what a program made, and what is made from it, is told")
    )]
    pub(crate) fn made_by_a_program(self, made: bool) -> Self {
        Self { made: made || self.made, ..self }
    }

    /// Whether a program of the machine made this file, or the file it was made from: what it refers
    /// to is never shown through one.
    #[cfg_attr(
        not(any(feature = "word", feature = "org", feature = "epub", feature = "tar")),
        expect(dead_code, reason = "only documents draw blocks, and what unpacks to one keeps the mark")
    )]
    pub(crate) fn made(&self) -> bool {
        self.made
    }

    /// This file, a document's picture: what it is refused for is said in `refusals`.
    #[cfg_attr(not(feature = "word"), expect(dead_code, reason = "only documents show pictures"))]
    pub(crate) fn refusing_into(self, refusals: &Refusals) -> Self {
        Self { refusals: Some(refusals.clone()), ..self }
    }

    /// Say that this file, a document's picture, is refused until the reader gives `consent`: the
    /// document is opened again once it is given ([`Source::allowed_since`]).
    #[cfg_attr(not(feature = "convert"), expect(dead_code, reason = "only external tools ask for a consent"))]
    pub(crate) fn refuse(&self, consent: Consent) {
        let Some(refusals) = &self.refusals else { return };
        let mut refusals = refusals.lock().unwrap_or_else(PoisonError::into_inner);
        // Once for each, however many pictures ask for it.
        if !refusals.iter().any(|known| known.option == consent.option && known.value == consent.value) {
            refusals.push(consent);
        }
    }

    /// This held file, a document's fenced block in `language` ([`Input::fence`]).
    #[cfg_attr(not(feature = "word"), expect(dead_code, reason = "only documents' blocks are fenced"))]
    pub(crate) fn fenced_in(self, language: &str) -> Self {
        Self { fence: Some(language.into()), ..self }
    }

    /// The language of the fenced block this is, if it is one: what a backend that lists several
    /// formats goes by, before the block's name.
    #[cfg_attr(not(feature = "convert"), expect(dead_code, reason = "only converters list a format for each fence"))]
    pub(crate) fn fence(&self) -> Option<&str> {
        self.fence.as_deref()
    }

    /// This held file, for a holder that can give its first bytes alone ([`Start`]). A file of its
    /// own is read from its start as it is.
    #[cfg_attr(
        not(any(feature = "zip", feature = "tar", feature = "epub", test)),
        expect(dead_code, reason = "only archives and books give a file's first bytes")
    )]
    fn starting(mut self, start: Start) -> Self {
        if let Rest::Held { start: first, .. } = &mut self.rest {
            *first = Some(start);
        }
        self
    }

    /// This held file, at `path` from its holder's top, where `near` reads what is beside it
    /// ([`Beside`]). A file of its own has its directory.
    #[cfg_attr(
        not(any(feature = "zip", feature = "tar", feature = "epub", feature = "org", feature = "convert", test)),
        expect(dead_code, reason = "only archives, books, Org documents and external tools say what is beside a file")
    )]
    fn held_near(mut self, near: Near, path: String) -> Self {
        if let Rest::Held { beside, .. } = &mut self.rest {
            *beside = Some(Arc::new((near, path)));
        }
        self
    }

    /// What is beside this file in its holder, if it is held in one that says ([`Input::held_near`]).
    pub(crate) fn near(&self) -> Option<Arc<Beside>> {
        match &self.rest {
            Rest::File(_) => None,
            Rest::Held { beside, .. } => beside.clone(),
        }
    }

    /// What is beside this file, for a document made from it to read its pictures from
    /// ([`Input::held_near`]): in the file holding it, if it is held in one that says. Else on disk,
    /// if it is a file of its own: any file, by its path from the root of the file system, as a
    /// held file's are by theirs from its holder's top
    /// ([ADR-0037](../docs/adr/0037-what-is-beside-a-held-file-is-read-from-its-holder.md)), with
    /// this file's own path. So a picture's path is read from this file's directory, `..` included,
    /// as a document's on disk is. `None` for a file come through a pipe.
    #[cfg_attr(
        not(any(feature = "convert", feature = "org")),
        expect(dead_code, reason = "only what an external tool or the Org backend makes is read as its input's neighbour")
    )]
    pub(crate) fn beside(&self) -> Option<Beside> {
        if let Some(beside) = self.near() {
            return Some((beside.0.clone(), beside.1.clone()));
        }
        let real = self.on_disk().ok()?;
        let from_top = real.to_str()?.strip_prefix('/')?.to_owned();
        let near: Near = Arc::new(|path: &str| Self::open(&format!("/{path}")));
        Some((near, from_top))
    }

    /// How to read this file's first bytes alone, if it is held in a file that can give them
    /// ([`Input::starting`]).
    #[cfg_attr(not(any(feature = "image", test)), expect(dead_code, reason = "only a picture is measured by its first bytes"))]
    pub(crate) fn start(&self) -> Option<Start> {
        match &self.rest {
            Rest::File(_) => None,
            Rest::Held { start, .. } => start.clone(),
        }
    }

    /// How this file is read again from the file holding it, if it is held in one: whole, and to a
    /// bound where the holder can stop early ([`Bounded`]).
    #[cfg_attr(
        not(any(feature = "org", feature = "slides")),
        expect(dead_code, reason = "only Org documents and presentations read a held file to a bound again")
    )]
    pub(crate) fn holder(&self) -> Option<(Again, Option<Bounded>)> {
        match &self.rest {
            Rest::File(_) => None,
            Rest::Held { again, bounded, .. } => Some((again.clone(), bounded.clone())),
        }
    }

    /// Whether this is a regular file of its own, which can be read again by its path, as a pipe or
    /// a device can't. Nor can a file read through `/dev` or `/proc` ([`Input::on_disk`]): its path
    /// opened again (`/dev/stdin`, even redirected from a file) may share the offset this read has
    /// moved past the head.
    #[cfg_attr(not(any(feature = "org", feature = "slides")), expect(dead_code, reason = "only Org documents and presentations ask"))]
    pub(crate) fn is_a_file(&self) -> bool {
        self.on_disk().is_ok()
    }

    /// The whole file.
    pub(crate) fn bytes(self) -> Result<Vec<u8>, String> {
        match self.rest {
            Rest::File(mut rest) => {
                let mut head = self.head;
                rest.read_to_end(&mut head).map_err(|e| format!("{}: {e}", self.path))?;
                Ok(head)
            }
            Rest::Held { again, .. } => again().map_err(|e| format!("{}: {e}", self.path)),
        }
    }

    /// The whole file, if it is no more than `most` bytes, else `None`: reading stops past them, so
    /// a pipe or a device is never read whole, nor an archive's file unpacked whole where its holder
    /// can stop early ([`Bounded`]); otherwise, a file held in another is read within the holder's
    /// limits.
    #[cfg_attr(
        not(any(feature = "convert", feature = "mermaid", feature = "org", feature = "slides", test)),
        expect(dead_code, reason = "only converters, diagrams, Org documents and presentations are read so")
    )]
    pub(crate) fn at_most(self, most: u64) -> Result<Option<Vec<u8>>, String> {
        let bytes = match self.rest {
            Rest::File(rest) => {
                let mut bytes = self.head;
                let left = most.saturating_add(1).saturating_sub(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
                rest.take(left).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", self.path))?;
                bytes
            }
            Rest::Held { bounded: Some(bounded), .. } => match bounded(most).map_err(|e| format!("{}: {e}", self.path))? {
                Some(bytes) => bytes,
                None => return Ok(None),
            },
            Rest::Held { again, .. } => again().map_err(|e| format!("{}: {e}", self.path))?,
        };
        Ok((u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= most).then_some(bytes))
    }

    /// The file for a backend that reads it again when it renders, and so keeps only what it
    /// needs meanwhile: on disk, from its start; held in another, how to read it from there;
    /// otherwise the whole of it, read now.
    #[cfg_attr(
        all(
            not(feature = "image"),
            not(feature = "svg"),
            not(feature = "zip"),
            not(feature = "tar"),
            not(feature = "word"),
            not(feature = "sheet"),
            not(test)
        ),
        expect(dead_code, reason = "only images, drawings, documents and archives read their file again")
    )]
    pub(crate) fn reopenable(self) -> Result<Reopenable, String> {
        let Self { path, head, rest, fence, made, refusals } = self;
        match rest {
            Rest::File(mut file) if file.metadata().is_ok_and(|m| m.is_file()) => {
                file.rewind().map_err(|e| format!("{path}: {e}"))?;
                Ok(Reopenable::Disk(file))
            }
            Rest::File(file) => Self { path, head, rest: Rest::File(file), fence, made, refusals }.bytes().map(Reopenable::Bytes),
            Rest::Held { again, .. } => Ok(Reopenable::Again(again)),
        }
    }
}

/// Why a file has no path of its own to be opened by: it is held in another (an archive).
const HELD: &str = "it is in an archive, with no file of its own to open";
/// Why a file has no path of its own to be opened by: it came through a pipe, or is a device.
const NOT_A_FILE: &str = "it isn't a file of its own (a pipe or a device), so there is none to open";
/// Why a file has no path of its own to be opened by: it is read through one of these
/// ([`SYSTEM`]), as `/dev/stdin`, even redirected from a file, is.
const THROUGH_SYSTEM: &str = "it is read through /dev or /proc, not from a file of its own, so there is none to open";
/// Where what is read isn't a file of its own, but a way to one: `/dev/stdin`, `/dev/fd/0`,
/// `/proc/self/fd/0`.
const SYSTEM: &[&str] = &["/dev", "/proc"];

impl Input {
    /// Where this file is, which tells it from the run's other files: its real path on disk
    /// ([`Input::on_disk`]), or its path in the file that holds it. None for a pipe, a device or
    /// a fenced block, which can't be opened again by it.
    #[cfg_attr(not(feature = "convert"), expect(dead_code, reason = "only an external tool is approved for one file"))]
    pub(crate) fn place(&self) -> Option<String> {
        match &self.rest {
            _ if self.fence.is_some() => None,
            Rest::File(_) => self.on_disk().ok()?.to_str().map(str::to_owned),
            Rest::Held { .. } => Some(self.path.clone()),
        }
    }

    /// The file's own path, for another app to open it by: real (absolute, every link followed), and
    /// a regular file's; or why it has none. Held in another (an archive), not a regular file (a
    /// pipe, a device), or given or resolved under `/dev` or `/proc` (`/dev/stdin`, even redirected
    /// from a file), it has none. Asked as the file is opened: the reader may move it later, and
    /// the opener then says it isn't there.
    pub(crate) fn on_disk(&self) -> Result<PathBuf, String> {
        let Rest::File(file) = &self.rest else { return Err(HELD.into()) };
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(NOT_A_FILE.into());
        }
        let real = real(&self.path)?;
        match std::fs::metadata(&real).is_ok_and(|m| m.is_file()) {
            true => Ok(real),
            false => Err(NOT_A_FILE.into()),
        }
    }
}

/// `path` resolved ([`std::fs::canonicalize`]: absolute, every link followed), for another app to open
/// it by; or why not: it isn't there, or it is given or resolves under `/dev` or `/proc`
/// ([`SYSTEM`]), which only lead to files.
pub(crate) fn real(path: &str) -> Result<PathBuf, String> {
    let given = std::path::absolute(path).map_err(|e| format!("its path is no path ({e})"))?;
    let real = std::fs::canonicalize(path).map_err(|e| format!("it can't be found again ({e})"))?;
    let system = |path: &Path| SYSTEM.iter().any(|system| path.starts_with(system));
    match system(&given) || system(&real) {
        true => Err(THROUGH_SYSTEM.into()),
        false => Ok(real),
    }
}

/// Whether the file at `path`, its real path ([`real`]), goes by a name that one of `backend`'s
/// formats' files go by ([`Format::names`]), in any case: any of them, not only the one it was
/// read as, so a `.md` read as HTML still is. The desktop picks the app that opens a file by its
/// name, so a file whose name says another kind of file isn't handed to it: a `photo.command` that
/// starts as a PNG does, or a `photo.png` linked to it, would run as a script. Otherwise why not,
/// in the backend's own words for what it shows.
pub(crate) fn named_as(backend: &dyn Backend, path: &Path) -> Result<(), String> {
    match goes_by(backend, path) {
        true => Ok(()),
        false => Err(format!("its name doesn't say {}, so it isn't opened", backend.shows())),
    }
}

/// Whether the file at `path` goes by a name one of `backend`'s formats' files go by
/// ([`Format::names`]), in any case.
fn goes_by(backend: &dyn Backend, path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str());
    let says = |format: &Format| extension.is_some_and(|e| format.names.iter().any(|name| e.eq_ignore_ascii_case(name)));
    backend.formats().iter().any(says)
}

/// A file as [`Input::reopenable`] gives it.
#[cfg_attr(
    not(any(feature = "image", feature = "svg", feature = "zip", feature = "tar", feature = "word", feature = "sheet")),
    expect(dead_code, reason = "only images, drawings, documents and archives read their file again")
)]
pub(crate) enum Reopenable {
    /// On disk, from its start: its path opens it again.
    Disk(File),
    /// A pipe or a device, which can't be read again: all of it.
    Bytes(Vec<u8>),
    /// Held in another: how to read it whole from there.
    Again(Again),
}

/// `path` opened, with the one of `backends` that opens it ([`opener`]).
pub(crate) fn choose<'b>(path: &str, backends: &[&'b dyn Backend]) -> Result<(&'b dyn Backend, Input), String> {
    if backends.is_empty() {
        return Err(format!("{path}: this {} was built without backends (cargo features such as `pdf`), so it shows nothing", crate::NAME));
    }
    let input = Input::open(path)?;
    Ok((pick(backends, path, &input.head)?, input))
}

/// `input`, with the one of `backends` that opens it ([`opener`]), or `None` when none does: for
/// a container's files, where what nothing shows is no error.
pub(crate) fn shown_by<'b>(input: Input, backends: &[&'b dyn Backend]) -> Option<(&'b dyn Backend, Input)> {
    opener(backends, &input.path, &input.head).map(|backend| (backend, input))
}

/// `input` opened by `backend`, for a backend that shows its file as another's (an Org document as
/// the HTML that it is written as): for `room` if the viewer gave one, and as a list's tile if `tile`.
/// A tile goes on as a tile, so that the other backend keeps of it only what it keeps of a tile:
/// the documents' backend keeps no layout of one.
#[cfg_attr(not(any(feature = "org", feature = "epub", test)), expect(dead_code, reason = "only Org documents and books are shown as another's file"))]
pub(crate) fn opened_through(backend: &dyn Backend, input: Input, options: &Parsed<'_>, room: Option<Room>, tile: bool) -> Result<Opened, String> {
    match room {
        Some(room) if tile => backend.open_tile(input, options, room),
        Some(room) => backend.open_at(input, options, room),
        None => backend.open(input, options),
    }
}

/// `options`, with each relayout setting that `backends` declare given as `values` have it: its
/// option, at that value alone, as the reader would type it. A backend that shows its file as
/// another's opens the file with these to have it laid out at `values` at once: opened with
/// `options` and then laid out again ([`Source::relayout`]), it is laid out twice, and the first
/// layout is never shown. A setting that `values` say nothing of stays as `options` give it.
#[cfg_attr(not(any(feature = "epub", test)), expect(dead_code, reason = "only a book opened whole from its tile is opened at values"))]
pub(crate) fn options_at(backends: &[&dyn Backend], options: &Parsed<'_>, values: Values) -> OwnedOptions {
    let settings = backends.iter().flat_map(|backend| backend.settings()).filter(|setting| setting.effect == Effect::Relayout);
    settings.fold(options.owned(), |options, setting| match values.get(setting.name) {
        Some(Value::Named(named)) => options.with(setting.option.name, named.to_owned()),
        Some(Value::Number(number)) => options.with(setting.option.name, number.to_string()),
        None => options,
    })
}

/// The one of `backends` that opens the file at `path`, which starts with `head`: the one whose
/// claim on it is the strongest ([`claims`], [`chosen`]).
pub(crate) fn opener<'b>(backends: &[&'b dyn Backend], path: &str, head: &[u8]) -> Option<&'b dyn Backend> {
    let claims = claims(backends, path, head);
    chosen(&claims, path).and_then(|at| claims.get(at)).map(|(backend, _)| *backend)
}

/// Each claim on the file at `path`, which starts with `head`, with the one of `backends` that
/// makes it, in their order.
pub(crate) fn claims<'b>(backends: &[&'b dyn Backend], path: &str, head: &[u8]) -> Vec<(&'b dyn Backend, Claim)> {
    backends.iter().filter_map(|backend| backend.claim(path, head).map(|claim| (*backend, claim))).collect()
}

/// Which of `claims`, on the file at `path`, wins: the one on the strongest [`Basis`], and of those
/// on one rung the first, in the backends' order. Of marks, which say the least, first the one
/// whose backend's formats go by the file's name. So the order settles only claims on one rung: a
/// mark never wins over a signature, nor a name over a container's.
pub(crate) fn chosen(claims: &[(&dyn Backend, Claim)], path: &str) -> Option<usize> {
    let strongest = claims.iter().map(|(_, claim)| claim.basis).max()?;
    let mut on_it = claims.iter().enumerate().filter(|(_, (_, claim))| claim.basis == strongest);
    let first = on_it.next()?;
    let by_name = |(_, (backend, _)): &(usize, &(&dyn Backend, Claim))| goes_by(*backend, Path::new(path));
    let named = (strongest == Basis::Mark && !by_name(&first)).then(|| on_it.find(by_name)).flatten();
    Some(named.unwrap_or(first).0)
}

/// What the pager says, when `input` opens, of the backend
/// that `backends` give it to: the format chosen, what its claim rests on, and the formats whose
/// claims rest on the file's extension and lost (`Word, by its container and name, over
/// Graphviz`). `None` where no claim on the extension lost: the file went where its name says, or
/// its name says nothing that another backend took up, as a docx's that the zip backend claims as
/// a container.
pub(crate) fn why(backends: &[&dyn Backend], input: &Input) -> Option<String> {
    let claims = claims(backends, &input.path, &input.head);
    let at = chosen(&claims, &input.path)?;
    let (_, won) = claims.get(at)?;
    let mut over: Vec<&str> = Vec::new();
    for (other, (_, claim)) in claims.iter().enumerate() {
        if other != at && claim.name.is_some() && claim.format != won.format && !over.contains(&claim.format) {
            over.push(claim.format);
        }
    }
    let over = match over.split_last()? {
        (last, []) => (*last).to_owned(),
        (last, rest) => format!("{} and {last}", rest.join(", ")),
    };
    Some(format!("{}, by {}, over {over}", won.format, won.basis.rests_on()))
}

/// The first of `backends` that draws a fenced block written in `language` as a picture, and the
/// format of its that lists it ([`Format::fences`]), in any case; `None` for a language none lists,
/// whose blocks stay code. Only a backend that [draws pictures](Backend::draws_pictures) is asked.
#[cfg_attr(not(any(feature = "word", test)), expect(dead_code, reason = "only documents have fenced blocks"))]
pub(crate) fn fenced<'b>(language: &str, backends: &[&'b dyn Backend]) -> Option<(&'b dyn Backend, Format)> {
    backends.iter().filter(|backend| backend.draws_pictures()).find_map(|backend| {
        let lists = |format: &Format| format.fences.iter().any(|fence| fence.eq_ignore_ascii_case(language));
        backend.formats().into_iter().find(lists).map(|format| (*backend, format))
    })
}

/// Files held together, shown as a list: a directory's. Each file is opened from it, and each
/// container it holds is listed from that one, when the reader goes into it.
pub(crate) trait Container {
    /// Where it is, as messages give it: a directory's path.
    fn path(&self) -> &str;
    /// What it holds to show, in order: its files and the containers in it, or with `recurse`,
    /// those containers' files at their place instead.
    fn list(&self, recurse: bool) -> Result<Listing, String>;
    /// The file it listed as `name`, opened.
    fn open(&self, name: &str) -> Result<Input, String>;
    /// What its folder carries, saying what kind of container it is: nothing, for a directory.
    fn badge(&self) -> Badge {
        Badge::None
    }
    /// Whether it lists without waiting, or how far it has got reading itself first: a compressed
    /// tar is read through, start to end, to find its files. The first call starts that, on a
    /// thread of its own; [`Container::release`] stops it, and [`Container::list`] waits for it.
    fn ready(&self) -> Ready {
        Ready::Now
    }
    /// Let go of all that reading it keeps (a compressed tar's unpacked copy and decompressor), a
    /// reading of itself under way stopped: the reader left it, or stopped going into it. Asked
    /// again, it reads itself again.
    fn release(&self) {}
    /// Its own folder on disk, real ([`real`]), for the file manager to show; or why it has none.
    /// None for an archive or a folder in one, by default.
    fn on_disk(&self) -> Result<PathBuf, String> {
        Err(ARCHIVES_FOLDER.into())
    }
    /// Where the file it listed as `name` is on disk, for the viewer to stat before it opens the
    /// file again: a file as it was is not opened again. None for an archive's file, by default.
    fn file_on_disk(&self, _name: &str) -> Option<PathBuf> {
        None
    }
}

/// Why a container has no folder of its own to show: it is an archive, or a folder in one.
const ARCHIVES_FOLDER: &str = "it is an archive's folder, not one of its own to show";

/// How far a container has got reading itself before it lists ([`Container::ready`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ready {
    /// It lists without waiting.
    Now,
    /// Still reading: `read` bytes of `of`, when it knows how many it has.
    #[cfg_attr(not(feature = "tar"), expect(dead_code, reason = "only compressed tars read themselves first"))]
    Reading { read: u64, of: Option<u64> },
}

impl std::fmt::Debug for dyn Container + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Container({:?})", self.path())
    }
}

/// The most directories a list looks at on disk ([`Listing::directories`]), for the whole list: a
/// stat each, once a second.
pub(crate) const MAX_WATCHED: usize = 1024;

/// What tells one version of a file or a directory from another on disk: when it was last
/// written, and its size. A directory's changes when a file is added to it, removed or renamed.
/// `None` from [`Stamp::of`] for what can't be found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    modified: Option<std::time::SystemTime>,
    len: u64,
}

impl Stamp {
    /// The stamp of the file or the directory at `path` now, or `None` if it isn't there.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        std::fs::metadata(path).ok().map(|m| Self { modified: m.modified().ok(), len: m.len() })
    }
}

/// What a container holds to show.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    /// Each file, and each container in it unless recursing, in order.
    pub(crate) entries: Vec<Listed>,
    /// What couldn't be read, by its name in the container, and why: a subdirectory, a name that
    /// isn't UTF-8.
    pub(crate) unread: Vec<(String, String)>,
    /// Whether the listing stopped at one of the container's limits before the end.
    pub(crate) cut: bool,
    /// The order its entries are quickest opened in, by their place in `entries`, when that isn't
    /// the order they are listed in: a compressed tar's, as its files come in it. Empty otherwise.
    pub(crate) quickest: Vec<usize>,
    /// The directories on disk that the listing read, for the viewer to look at: the real path of
    /// each, and its stamp taken before it was read, so that a file added meanwhile shows as a
    /// change. Empty for what isn't on disk (an archive's folder): nothing is looked at.
    pub(crate) directories: Vec<(PathBuf, Option<Stamp>)>,
    /// Whether the listing read more directories than it gives in `directories`, which holds the
    /// first ones read.
    pub(crate) unwatched: bool,
}

/// A file or a container listed.
#[derive(Debug)]
pub(crate) struct Listed {
    /// In the container listed: `2024/beach.jpg`, recursing. A file opens by it.
    pub(crate) name: String,
    /// A container's own, to list; `None` for a file.
    pub(crate) container: Option<Rc<dyn Container>>,
}

/// The one of `backends` that opens the file at `path`, which starts with `head` ([`opener`]).
fn pick<'b>(backends: &[&'b dyn Backend], path: &str, head: &[u8]) -> Result<&'b dyn Backend, String> {
    if let Some(backend) = opener(backends, path, head) {
        return Ok(backend);
    }
    let mut shown: Vec<&str> = Vec::new();
    // A backend whose formats the config names (converters) shows nothing where it names none.
    for backend in backends.iter().filter(|backend| backend.table().is_none() || !backend.formats().is_empty()) {
        if !shown.contains(&backend.shows()) {
            shown.push(backend.shows());
        }
    }
    let list = match shown.split_last() {
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => "nothing".into(),
    };
    Err(format!("{path}: not a file {} shows (it shows {list})", crate::NAME))
}

/// A render asked of a source: `page` (0-based) at `scale` output pixels per unit of its
/// [`Source::size`], with the settings at `values`. `tag` tells the result apart from others of the
/// same page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Request {
    pub(crate) page: usize,
    pub(crate) scale: f32,
    pub(crate) tag: u64,
    /// The settings' values: a backend draws by those it declares, for a file that has them.
    pub(crate) values: Values,
    /// The colour of dark paper here: the terminal's own background where it is dark.
    pub(crate) dark: [u8; 3],
    /// For a list's tile, or its copy: drawn as a tile, which may leave out what costs more than a
    /// list's tiles should (an SVG's HTML labels). Only the pager sets it.
    pub(crate) tile: bool,
    /// For a picture a document shows on dark paper, of the colour [`Request::dark`]: a backend with a
    /// dark form of what it draws (a diagram's dark theme) draws that, with nothing behind it, so that
    /// the paper shows through, and at the size of its light form, since the document is laid out
    /// around the picture once. Asked of a [`Source::renderer`] alone, never of a pool, and only for
    /// a document's picture whose source has a dark form ([`Source::dark_form`]), a fenced block's
    /// ([`Format::fences`]) or a picture by path: a file shown by itself is never asked so.
    pub(crate) on_dark: bool,
}

/// Premultiplied RGBA, row by row, top to bottom: a backend's own buffer, read as bytes, so its
/// pixels reach the terminal without a copy.
pub(crate) struct Pixels(Box<dyn AsRef<[u8]> + Send>);

impl Pixels {
    pub(crate) fn new(pixels: impl AsRef<[u8]> + Send + 'static) -> Self {
        Self(Box::new(pixels))
    }
}

impl Deref for Pixels {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        (*self.0).as_ref()
    }
}

/// A rendered page, or why there is none.
pub(crate) struct Frame {
    pub(crate) request: Request,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Pixels,
    pub(crate) error: Option<String>,
    /// What the reader should know about the page, each once: content left out, a colour that
    /// had to be guessed. In words for the reader, without the page number.
    pub(crate) warnings: Vec<String>,
    /// No page, as the request was made for a size that turned out otherwise ([`Later`]): the viewer
    /// is to ask the source its size again, and ask again for the page at that.
    pub(crate) again: bool,
}

impl Frame {
    /// No page for `request`, and why.
    pub(crate) fn failed(request: Request, error: String) -> Self {
        Self { request, width: 0, height: 0, rgba: Pixels::new(Vec::new()), error: Some(error), warnings: Vec::new(), again: false }
    }

    /// No page for `request`, to be asked for again ([`Frame::again`](field@Frame::again)).
    pub(crate) fn asked_again(request: Request) -> Self {
        Self { request, width: 0, height: 0, rgba: Pixels::new(Vec::new()), error: None, warnings: Vec::new(), again: true }
    }
}

/// What `render` returns, or a failed page if it panics: a backend's bug costs the page, not the
/// viewer.
pub(crate) fn guarded(request: Request, render: impl FnOnce() -> Frame) -> Frame {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(render));
    caught.unwrap_or_else(|_| Frame::failed(request, "the renderer failed on this page".into()))
}

/// Something with pages to show: a PDF's pages, or an image as one page.
pub(crate) trait Source {
    /// How many pages: at least one, since a source with none fails to open.
    fn pages(&self) -> usize;
    /// Page `page`'s size as shown, in the source's own unit (points for a PDF), or `None` past
    /// the last page. A render at scale `s` is about `s` times as many pixels on each side.
    fn size(&self, page: usize) -> Option<(f32, f32)>;
    /// Whether page `page`'s size is its natural size, in pixels of its own (an image's): fitted
    /// to the window, it is never drawn larger, unless the reader zooms to the width. A PDF's
    /// points are a unit for any scale.
    fn natural(&self, page: usize) -> bool;
    /// The settings it has, by name, of those its backend declares ([`Backend::settings`]): dark
    /// paper for a page that is just text with no paper of its own, never for a PDF or a Word
    /// document, a page as printed, white in its design. None by default.
    fn settings(&self) -> Vec<&'static str> {
        Vec::new()
    }
    /// Whether it has a dark form, drawn for a render [`Request::on_dark`] (a diagram's dark theme):
    /// then a document that shows it as a picture asks for that on dark paper. None by default.
    #[cfg_attr(not(feature = "word"), expect(dead_code, reason = "only documents show pictures"))]
    fn dark_form(&self) -> bool {
        false
    }
    /// Find out page `page`'s true size, for a caller that may wait for it: printing. The pager never
    /// waits: until it is known, [`Source::size`] may be a stand-in ([`Later`]).
    fn settle(&self, _page: usize) {}
    /// A renderer on this thread, for pages printed one after another.
    fn renderer(&self) -> Result<Box<dyn Render + '_>, String>;
    /// Renders on threads of their own, for the pager: keys still work while pages render, and
    /// a page that takes too long is given up on. The pool holds what it needs of the source,
    /// so the pager can keep both.
    fn pool(&self, threads: usize) -> Box<dyn Pool>;
    /// The values of the relayout settings ([`Effect::Relayout`]) it was laid out at, a document's
    /// width, and the room it was laid out for, both exactly as asked ([`Backend::open_at`],
    /// [`Source::relayout`]), never what the source made of them: the viewer compares them with what
    /// it wants, and a source that answered otherwise would be laid out again on every pass. No
    /// values and no room for what is laid out once and for all; values and no room for what is laid
    /// out again at its values but the same in any room (a presentation's steps), which the viewer
    /// then zooms as any page.
    fn laid_at(&self) -> (Values, Option<Room>) {
        (Values::default(), None)
    }
    /// A job that lays this out again at `values`, for `room`, for a source laid out at others: it
    /// owns what it needs (the bytes the source keeps, the values, the room), nothing of the viewer's,
    /// and gives a new source laid out at them, or why not. It may run on any thread, and a panic in it
    /// costs the relayout alone. `None` when the layout is at `values` in that room already, or
    /// nothing here lays out again.
    fn relayout(&self, _values: Values, _room: Room) -> Option<Job> {
        None
    }
    /// Whether this is a file opened for a list's tile only ([`Backend::open_tile`]): its first page,
    /// and what follows it left out. Gone into, it is laid out again whatever its values and its room,
    /// and its [`Source::relayout`] then gives the whole file.
    fn tile(&self) -> bool {
        false
    }
    /// The largest scale (pixels per unit of [`Source::size`]) page `page` is shown at, fitted to the
    /// window: for a page laid out for a room, the scale at which it is as tall as that room, so that
    /// its text is never larger than its font size. `None` for a page shown at any scale.
    fn largest_scale(&self, _page: usize) -> Option<f32> {
        None
    }
    /// Where setting `setting`'s values sit for this source shown in `room`, laid out with `values`:
    /// where its named value sits among its numbers, and the most a number is laid out at there.
    /// `None` for a setting this source has no say over.
    fn bounds(&self, _setting: &str, _room: Room, _values: Values) -> Option<Bounds> {
        None
    }
    /// Where the reader is, for a source laid out again to find it: the paragraph at `y` points down
    /// page `page`, or the page's last if `y` is below them all. `None` where there is no paragraph to
    /// go by (a page of pictures, a source that doesn't lay out again).
    fn anchor(&self, _page: usize, _y: f32) -> Option<Anchor> {
        None
    }
    /// Where `anchor`, from this source or one it was laid out again from, is in this layout: the page
    /// it starts on, and how far down it, in points. `None` for one this source doesn't know.
    fn find(&self, _anchor: &Anchor) -> Option<(usize, f32)> {
        None
    }
    /// The name of page `page`, for the status line to say after the page's number (`slide 7, step 2
    /// of 3`): asked once for each page when the source is shown. `None` for a page that has no name
    /// beside its number, the default.
    fn label(&self, _page: usize) -> Option<String> {
        None
    }
    /// Its text, for the reader to search (`/`): read on threads or in a process of the source's
    /// own from here on, so asked for only when a search starts, and let go of when it ends.
    /// `None` for a source with no text to search (a picture, a drawing), the default.
    /// What the reader must allow before it shows the file, where it is a page that asks for that
    /// ([`Consent`]) and not the file. None by default.
    fn consent(&self) -> Option<Consent> {
        None
    }
    /// Whether the reader has allowed, since it was opened, what it was opened without: what its page
    /// asks for ([`Source::consent`]), or what a document's picture was refused for. It is no longer
    /// what its file shows, and the viewer opens it again.
    fn allowed_since(&self) -> bool {
        self.consent().is_some_and(|consent| (consent.given)())
    }
    /// For a page in place of the file ([`Source::stands_in`]), what opens another in its place, laid
    /// out for `room`, once the file can't be opened: one that says why, where this one would go on
    /// asking for what is allowed. None by default: this one stays, and the status line says why.
    fn unopened(&self, _room: Room) -> Option<Unopened> {
        None
    }
    /// Why it shows a page in place of the file, where it does (a card that asks for a consent, or
    /// says that a program is missing): in one line, for the reader told where no page is drawn.
    /// `r` opens the file again, changed on disk or not. None by default.
    fn stands_in(&self) -> Option<String> {
        None
    }
    fn texts(&self) -> Option<Box<dyn Texts>> {
        None
    }
    /// Its links, for the reader to follow (`f`): found on a thread of the source's own from here
    /// on, so asked for only when the reader asks for them, and let go of with the file. `None` for
    /// a source with no links (a picture, a drawing), the default.
    fn links(&self) -> Option<Box<dyn Links>> {
        None
    }
    /// Where its contents are listed, for the reader to go to from any page: a place its links
    /// know by name ([`Links`], [`Ask::Name`]), so one only of a source that has links. `None` for
    /// a source with no such place, the default: the viewer offers the command only where one is
    /// declared.
    fn contents(&self) -> Option<Landmark> {
        None
    }
}

/// A place in a source that the reader goes to by a command of its own, from any page
/// ([`Source::contents`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Landmark {
    /// What it is, for the reader, as the status line says it before the key that goes there:
    /// `Contents`.
    pub(crate) called: &'static str,
    /// Its name, as a link's `#name` names a place, without its `#`: at most [`MAX_NAME`] bytes.
    pub(crate) name: String,
}

/// The most links a page gives ([`Told::Page`]): a source stops there, and says how many more
/// there were; the viewer keeps no more of what it is given either.
pub(crate) const MAX_LINKS: usize = 1024;
/// The most rectangles a link has ([`Link::rects`]): one for each line it runs over.
pub(crate) const MAX_LINK_RECTS: usize = 64;
/// The longest address or path of a link ([`Link::address`], [`Target::Web`], [`Target::File`]),
/// in bytes: a link with a longer one isn't followed.
pub(crate) const MAX_ADDRESS: usize = 4 << 10;
/// The longest name of a place ([`Ask::Name`], a [`Target::File`]'s fragment), in bytes.
pub(crate) const MAX_NAME: usize = 256;

/// A source's links, for the viewer to follow ([`Source::links`]): where each page's are and where
/// they lead, and where the place a `#name` names is. The viewer labels them, checks where they
/// lead and goes there, the same for every backend.
///
/// The work keeps [`Pool`]'s contract: [`Links::set_queue`] replaces what is wanted,
/// [`Links::try_recv`] never blocks, a result arrives only while it is wanted, and dropping this
/// ends its work without waiting for it. Whatever it gives is input like any other: the viewer
/// checks it, against the limits here ([`MAX_LINKS`], [`MAX_LINK_RECTS`], [`MAX_ADDRESS`],
/// [`MAX_NAME`]), which a source keeps to as it makes its answer.
pub(crate) trait Links {
    /// Replace what is wanted, the most urgent first. One still waited for is listed again every
    /// time; one given isn't given again while it stays listed.
    fn set_queue(&self, wanted: Vec<Ask>);
    /// Something wanted, if it is ready. Never blocks.
    fn try_recv(&self) -> Option<Told>;
}

/// What the viewer wants of a source's links ([`Links::set_queue`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Ask {
    /// The links on a page (0-based).
    Page(usize),
    /// Where the place called this is: a link's `#fragment`, without its `#`, once the file it
    /// names is open.
    Name(String),
}

/// What a source gives of its links ([`Links::try_recv`]), or why not, in words for the reader.
#[cfg_attr(
    not(any(feature = "pdf", feature = "word", feature = "slides")),
    expect(dead_code, reason = "only PDFs, documents and presentations have links")
)]
pub(crate) enum Told {
    /// A page's links, in any order, at most [`MAX_LINKS`], and how many more it has that were
    /// left out. Why not costs that page's links alone.
    Page { page: usize, links: Result<Vec<Link>, String>, more: usize },
    /// Where the place called `name` is ([`Ask::Name`]): its page (0-based) and how far down it,
    /// in the page's unit from its top; `None` for a name the document doesn't have.
    Name { name: String, at: Result<Option<(usize, f32)>, String> },
}

/// A link on a page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    /// The page it is on (0-based).
    pub(crate) page: usize,
    /// Where it is on that page, one rectangle for each line it runs over, at most
    /// [`MAX_LINK_RECTS`]: left, top, right and bottom, in the page's unit from its top left, y
    /// down, as [`Source::size`] measures it ([`Got::Rects`]'s).
    pub(crate) rects: Vec<[f32; 4]>,
    /// Its address as the document writes it, for the reader to copy (`F`): a web address, a file's
    /// path with its `#fragment`, a place in the document as its `#name`. `None` where the
    /// document writes none (a PDF's link to a page).
    pub(crate) address: Option<String>,
    /// Where it leads.
    pub(crate) target: Target,
}

/// Where a link leads, as the source reads it: nothing here is checked, nor opened.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    not(any(feature = "pdf", feature = "word", feature = "slides", test)),
    expect(dead_code, reason = "only PDFs, documents and presentations have links")
)]
pub(crate) enum Target {
    /// A place in this document: its page (0-based), and how far down it, in the page's unit from
    /// its top.
    Place { page: usize, y: f32 },
    /// Another file: its path as the document writes it, to be found beside the document; and
    /// where in it, the place a `#fragment` names (without its `#`), or a page (0-based).
    File { path: String, fragment: Option<String>, page: Option<usize> },
    /// A web address, as the document writes it.
    Web(String),
    /// Anything else, never followed: what the reader is told of it, whole (`a script, which clv
    /// doesn't run`, `no #usage in this document`).
    Other(String),
}

/// A source's text, for the viewer to search ([`Source::texts`]): in chunks, in the document's
/// order, each whatever the backend's text comes in (a PDF's page, a document's paragraph). The
/// viewer folds case, matches and tints, the same for every backend; a match never runs from one
/// chunk onto the next.
///
/// A chunk's text is the text as it should be searched: what the end of a line, a hyphen there or
/// a ligature becomes is the backend's to decide, and the viewer never corrects it. A place in it
/// is a count of its characters (`char`s) from its start.
///
/// The work keeps [`Pool`]'s contract: [`Texts::set_queue`] replaces what is wanted,
/// [`Texts::try_recv`] never blocks, a result arrives only while it is wanted, and dropping this
/// ends its work without waiting for it. Whatever it gives is input like any other: the viewer
/// checks it.
pub(crate) trait Texts {
    /// How many chunks the text comes in.
    fn chunks(&self) -> usize;
    /// The chunks with text on page `page` (0-based), first to last: none for a page without
    /// text. Two pages share a chunk that runs from one onto the other, so a page's first may be
    /// the last of the page before; neither ever comes before an earlier page's. Where chunks
    /// aren't in the pages' order (a table's cells, side by side on a page and one after another
    /// in the text), the range may take in chunks with no text on that page.
    fn chunks_on(&self, page: usize) -> Range<usize>;
    /// What the text was read from, as a number the same for the same text and, near enough,
    /// never for another: a search of a document laid out again keeps what it read only if the new
    /// text's is the same. `None` where the source can't say, the default: a PDF's, which is never
    /// laid out again, and whose search would start over.
    fn fingerprint(&self) -> Option<u64> {
        None
    }
    /// Replace what is wanted, the most urgent first. One still waited for is listed again every
    /// time; one given isn't given again while it stays listed.
    fn set_queue(&self, wanted: Vec<Want>);
    /// Something wanted, if it is ready. Never blocks.
    fn try_recv(&self) -> Option<Got>;
}

/// What the viewer wants of a source's text ([`Texts::set_queue`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Want {
    /// A chunk's text.
    Text(usize),
    /// Where the characters `from..to` of a chunk's text are on its pages.
    Rects { chunk: usize, from: usize, to: usize },
}

/// What a source gives of its text ([`Texts::try_recv`]), or why not, in words for the reader.
#[cfg_attr(
    not(any(feature = "pdf", feature = "word", feature = "slides", test)),
    expect(dead_code, reason = "only PDFs, documents and presentations give their text")
)]
pub(crate) enum Got {
    /// A chunk's text. Why not costs the search that chunk alone.
    Text(usize, Result<String, String>),
    /// The rectangles a [`Want::Rects`] covers, one for each line: the page (0-based) each is on,
    /// and its left, top, right and bottom there, in the page's unit from its top left, y down,
    /// as [`Source::size`] measures it.
    Rects(Want, Result<Vec<(usize, [f32; 4])>, String>),
}

/// A place in a document as its source knows it ([`Source::anchor`]), meaning nothing to the viewer,
/// which only hands it back ([`Source::find`]) to a source laid out again from the same document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Anchor(pub(crate) u64);

/// A source laid out again ([`Source::relayout`]), once run: the new source, or why there is none.
pub(crate) type Job = Box<dyn FnOnce() -> Result<Box<dyn Source + Send>, String> + Send>;

/// Renders on the caller's thread.
pub(crate) trait Render {
    fn render(&mut self, request: Request) -> Frame;
}

/// Renders on threads of the pool's own, the most urgent first.
pub(crate) trait Pool {
    /// Replace the renders wanted, the most urgent first. A result is delivered only while its
    /// request is in the latest queue: one still waited for must be listed again every time.
    fn set_queue(&self, requests: Vec<Request>);
    /// A finished render, if one is ready. Never blocks.
    fn try_recv(&self) -> Option<Frame>;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::args::{Settable, Shape};

    /// The core never depends on an extension (CONTRIBUTING's rule): nothing in `src/view/`,
    /// `src/main.rs`, `src/args.rs` or `src/encode.rs` names a module of `src/source/`, a backend
    /// or the threads lent to one. The viewer knows sources only through the items here, and takes
    /// the backends built from `main`, the one file that names `source::BACKENDS`. (What a backend
    /// renders with is named only by the backend and its own tests, which check it.)
    #[test]
    fn the_viewer_names_no_backend() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let modules: Vec<String> = std::fs::read_dir(root.join("src/source"))
            .unwrap()
            .filter_map(|e| e.unwrap().path().file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        assert!(modules.len() >= 3, "{modules:?}");
        let mut core: Vec<std::path::PathBuf> = ["src/main.rs", "src/args.rs", "src/encode.rs"].iter().map(|f| root.join(f)).collect();
        let dir = root.join("src/view");
        core.extend(std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "rs")));
        assert!(core.len() >= 12, "read {} files, {} of them in {}", core.len(), core.len() - 3, dir.display());
        for path in &core {
            let text = std::fs::read_to_string(path).unwrap();
            for module in &modules {
                assert!(!text.contains(&format!("source::{module}")), "{} names source::{module}", path.display());
            }
            // A backend's feature is the contract's to name: `--run-capped` goes through `source.rs`.
            assert!(!text.contains("feature = \""), "{} names a cargo feature, which belongs to the backends", path.display());
            if !path.ends_with("main.rs") {
                assert!(!text.contains("source::BACKENDS"), "{} names the backends built: main's to hand over", path.display());
                assert!(!text.contains("source::WORKERS"), "{} names the workers built: main's to hand over", path.display());
            }
        }
    }

    /// A backend that opens files starting with `magic`: to a page (a folder's), or if it
    /// `holds` files, to the directory beside the file, named as it is with `.d` after. It lists
    /// one format, and credits one library, named as it is.
    pub(crate) struct Fake {
        pub(crate) name: &'static str,
        pub(crate) shows: &'static str,
        pub(crate) magic: &'static [u8],
        pub(crate) options: &'static [OptionSpec],
        pub(crate) holds: bool,
    }

    impl Backend for Fake {
        fn name(&self) -> &'static str {
            self.name
        }
        fn shows(&self) -> &'static str {
            self.shows
        }
        fn formats(&self) -> Vec<Format> {
            vec![Format::of(self.name, &[])]
        }
        fn credits(&self) -> &[&'static str] {
            std::slice::from_ref(&self.name)
        }
        fn options(&self) -> &'static [OptionSpec] {
            self.options
        }
        fn claim(&self, _path: &str, head: &[u8]) -> Option<Claim> {
            head.starts_with(self.magic).then_some(Claim::by(Basis::Content, self.name, "its signature"))
        }
        fn open(&self, input: Input, _options: &Parsed<'_>) -> Result<Opened, String> {
            Ok(match self.holds {
                true => Opened::Files(Rc::new(Directory::new(&format!("{}.d", input.path)))),
                false => Opened::Pages(Box::new(Folder(Badge::None))),
            })
        }
    }

    pub(crate) const PDF: Fake = Fake { name: "pdf-one", shows: "PDFs", magic: b"%PDF-", options: &[], holds: false };
    const PDF_TOO: Fake = Fake { name: "pdf-two", shows: "PDFs", magic: b"%PDF-", options: &[], holds: false };
    const PNG: Fake = Fake { name: "png", shows: "images", magic: b"\x89PNG", options: &[], holds: false };
    const DIR: Fake = Fake { name: "dir", shows: "directories", magic: b"\0dir", options: &[], holds: false };
    /// Files that hold files.
    pub(crate) const ARCHIVE: Fake = Fake { name: "archive", shows: "archives", magic: b"\0arc", options: &[], holds: true };

    /// A backend that opens nothing, and says which way it was asked to.
    struct Asked;

    impl Backend for Asked {
        fn name(&self) -> &'static str {
            "asked"
        }
        fn shows(&self) -> &'static str {
            "nothing"
        }
        fn formats(&self) -> Vec<Format> {
            Vec::new()
        }
        fn credits(&self) -> &[&'static str] {
            &[]
        }
        fn options(&self) -> &'static [OptionSpec] {
            &[]
        }
        fn claim(&self, _path: &str, _head: &[u8]) -> Option<Claim> {
            None
        }
        fn open(&self, _input: Input, _options: &Parsed<'_>) -> Result<Opened, String> {
            Err("with no room".into())
        }
        fn open_at(&self, _input: Input, _options: &Parsed<'_>, room: Room) -> Result<Opened, String> {
            Err(format!("at {} columns", room.cols))
        }
        fn open_tile(&self, _input: Input, _options: &Parsed<'_>, room: Room) -> Result<Opened, String> {
            Err(format!("a tile at {} columns", room.cols))
        }
    }

    /// A backend that shows its file as another's passes on how it was asked to open it: a list's
    /// tile as a tile, which the other backend may keep less of.
    #[test]
    fn a_file_shown_as_anothers_is_opened_the_way_it_was_asked_for() {
        let room = Room { cols: 100, rows: 40, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None };
        let asked = |room: Option<Room>, tile: bool| {
            let input = Input::held("a.html".into(), Vec::new(), Arc::new(|| Ok(Vec::new())));
            opened_through(&Asked, input, &Parsed::default(), room, tile).err()
        };
        assert_eq!(asked(Some(room), true).as_deref(), Some("a tile at 100 columns"));
        assert_eq!(asked(Some(room), false).as_deref(), Some("at 100 columns"));
        assert_eq!(asked(None, false).as_deref(), Some("with no room"));
        assert_eq!(asked(None, true).as_deref(), Some("with no room"), "a tile is shown in a room");
    }

    /// The options that give a relayout's values have each relayout setting's option at its value
    /// alone, whatever the command line and a config gave it. A setting that is drawn again, one
    /// that the values say nothing of, and every other option stay as they were.
    #[test]
    fn options_at_some_values_give_each_relayout_setting_its_value() {
        static SETTINGS: [Setting; 4] = [
            Setting {
                effect: Effect::Relayout,
                numbers: Some(Numbers { least: 20, most: 200, step: 4, unit: "" }),
                ..cycled("width", '[', "--width")
            },
            Setting { effect: Effect::Relayout, ..cycled("paper", 'p', "--paper") },
            Setting { effect: Effect::Relayout, ..cycled("margin", '}', "--margin") },
            cycled("theme", 'D', "--theme"),
        ];
        static HAVING: Having = Having(&SETTINGS, &[]);
        let mut options = Parsed::default();
        options.type_in("--width", Some("60"));
        options.type_in("--margin", Some("3"));
        options.type_in("--theme", Some("light"));
        options.type_in("--password", Some("84"));
        options.configure("--width", Some("72"), true);
        options.configure("--paper", Some("light"), true);
        let mut values = Values::default();
        assert!(values.set("width", Value::Number(84)) && values.set("paper", Value::Named("dark")) && values.set("theme", Value::Named("dark")));
        let at = options_at(&[&HAVING, &HAVING], &options, values);
        let at = at.parsed();
        assert_eq!((at.value("--width"), at.value("--paper")), (Some("84"), Some("dark")));
        assert_eq!(at.names().filter(|name| *name == "--width").count(), 1, "what gave it before is left out");
        assert_eq!((at.value("--margin"), at.value("--theme"), at.value("--password")), (Some("3"), Some("light"), Some("84")));
        // Nothing to give: the options as they were.
        let same = options_at(&[&HAVING], &options, Values::default());
        assert_eq!(same.parsed().names().collect::<Vec<_>>(), options.names().collect::<Vec<_>>());
        assert_eq!(same.parsed().value("--width"), Some("60"));
    }

    #[test]
    fn the_first_backend_that_opens_a_file_opens_it() {
        let backends: [&dyn Backend; 3] = [&PNG, &PDF, &PDF_TOO];
        assert_eq!(pick(&backends, "a.pdf", b"%PDF-1.7\n").map(|b| b.name()), Ok("pdf-one"));
        assert_eq!(pick(&backends, "a.png", b"\x89PNG\r\n").map(|b| b.name()), Ok("png"));
        assert_eq!(pick(&[&PDF_TOO, &PDF], "a.pdf", b"%PDF-2.0").map(|b| b.name()), Ok("pdf-two"));
    }

    /// A backend that claims, on `basis`, the files holding `mark` anywhere, its format's files
    /// named `extensions`.
    struct Loose {
        name: &'static str,
        basis: Basis,
        mark: &'static [u8],
        extensions: &'static [&'static str],
    }

    impl Backend for Loose {
        fn name(&self) -> &'static str {
            self.name
        }
        fn shows(&self) -> &'static str {
            self.name
        }
        fn formats(&self) -> Vec<Format> {
            vec![Format::of(self.name, self.extensions)]
        }
        fn credits(&self) -> &[&'static str] {
            &[]
        }
        fn options(&self) -> &'static [OptionSpec] {
            &[]
        }
        fn claim(&self, _path: &str, head: &[u8]) -> Option<Claim> {
            head.windows(self.mark.len()).any(|w| w == self.mark).then_some(Claim::by(self.basis, self.name, "its mark"))
        }
        fn open(&self, _input: Input, _options: &Parsed<'_>) -> Result<Opened, String> {
            Ok(Opened::Pages(Box::new(Folder(Badge::None))))
        }
    }

    /// The strongest claim on a file wins, wherever its backend is in the order: each rung over
    /// every rung below it. The order settles only claims on one rung, where the first asked wins.
    #[test]
    fn the_strongest_claim_on_a_file_wins_wherever_its_backend_is_asked() {
        const fn on(name: &'static str, basis: Basis) -> Loose {
            Loose { name, basis, mark: b"x", extensions: &[] }
        }
        static RUNGS: [Loose; 6] = [
            on("mark", Basis::Mark),
            on("name", Basis::Name),
            on("container", Basis::Container),
            on("container and name", Basis::ContainerAndName),
            on("content", Basis::Content),
            on("config", Basis::Config),
        ];
        let named = |backends: &[&dyn Backend], head: &[u8]| opener(backends, "a", head).map(|backend| backend.name());
        for top in 0..RUNGS.len() {
            let below: Vec<&dyn Backend> = RUNGS[..=top].iter().map(|rung| rung as &dyn Backend).collect();
            let above: Vec<&dyn Backend> = below.iter().rev().copied().collect();
            assert_eq!(named(&below, b"x"), Some(RUNGS[top].name), "asked last");
            assert_eq!(named(&above, b"x"), Some(RUNGS[top].name), "asked first");
        }
        static AGAIN: Loose = on("content again", Basis::Content);
        assert_eq!(named(&[&RUNGS[1], &AGAIN, &RUNGS[4]], b"x"), Some("content again"), "on one rung, the first asked");
        assert_eq!(named(&[&RUNGS[4], &RUNGS[1], &AGAIN], b"x"), Some("content"));
        assert_eq!(named(&[&RUNGS[0], &RUNGS[5]], b"nothing"), None, "no claim, no backend");
        // The claims come in the backends' order, each with its backend, and the one chosen is among them.
        let all = claims(&[&RUNGS[1], &RUNGS[4], &AGAIN], "a", b"x");
        assert_eq!(
            all.iter().map(|(backend, claim)| (backend.name(), claim.basis)).collect::<Vec<_>>(),
            [("name", Basis::Name), ("content", Basis::Content), ("content again", Basis::Content)]
        );
        assert_eq!((chosen(&all, "a"), chosen(&[], "a")), (Some(1), None));
    }

    /// Of this build's backends, a file goes to the one whose claim says the most, as the format
    /// that it claims: what a zip holds over a name of another format's, a container and a name
    /// over the container, a container over a name, and a name over a mark. A picture's signature
    /// in letters is a mark only where the file may be text. The order settles what is left: a
    /// tar's first file named as a picture's signature starts, and a mode line in a Markdown file.
    #[cfg(all(
        feature = "pdf",
        feature = "image",
        feature = "svg",
        feature = "mermaid",
        feature = "zip",
        feature = "tar",
        feature = "word",
        feature = "sheet",
        feature = "epub",
        feature = "org",
        feature = "slides"
    ))]
    #[test]
    fn a_file_goes_to_the_backend_whose_claim_says_the_most() {
        use head::zip_head;
        let went = |path: &str, head: &[u8]| {
            let all = claims(BACKENDS, path, head);
            chosen(&all, path).and_then(|at| all.get(at)).map(|(_, claim)| (claim.format, claim.basis))
        };
        let slides = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("ppt/presentation.xml", b"<p/>")]);
        let workbook = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("xl/workbook.xml", b"<w/>")]);
        let document = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("word/document.xml", b"<w/>")]);
        let book = zip_head(&[("mimetype", b"application/epub+zip"), ("META-INF/container.xml", b"<c/>")]);
        let ods = zip_head(&[("mimetype", b"application/vnd.oasis.opendocument.spreadsheet")]);
        let plain = zip_head(&[("readme.txt", b"hello")]);
        assert_eq!(went("misnamed.docx", &slides), Some(("PowerPoint", Basis::Content)));
        assert_eq!(went("misnamed.docx", &workbook), Some(("Excel", Basis::Content)));
        assert_eq!(went("misnamed.docx", &book), Some(("EPUB", Basis::Content)));
        assert_eq!(went("misnamed.odt", &ods), Some(("OpenDocument spreadsheet", Basis::Content)));
        assert_eq!(went("misnamed.ods", &workbook), Some(("Excel", Basis::Content)), "within one backend too");
        assert_eq!(went("misnamed.odt", &document), Some(("Word", Basis::Content)));
        // A zip of nothing known: a document by a name of Word's, else an archive, whatever the name.
        assert_eq!(went("notes.docx", &plain), Some(("Word", Basis::ContainerAndName)));
        assert_eq!(went("notes.zip", &plain), Some(("zip", Basis::Container)));
        assert_eq!(went("notes.tga", &plain), Some(("zip", Basis::Container)), "a name alone is less");
        assert_eq!(went("notes.md", &plain), Some(("zip", Basis::Container)));
        let compound = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0];
        assert_eq!(went("template.dot", &compound), Some(("Word", Basis::ContainerAndName)));
        assert_eq!(went("template.bin", &compound), None);
        // A picture's signature in letters: a mark at the start of text, content before a NUL.
        assert_eq!(went("notes.md", b"BMW builds cars.\n"), Some(("Markdown", Basis::Name)));
        assert_eq!(went("grid.csv", b"P1,P2,P3\n1,2,3\n"), Some(("CSV", Basis::Name)));
        assert_eq!(went("notes.org", b"GIF89a is a format.\n"), Some(("Org", Basis::Name)));
        assert_eq!(went("notes.txt", b"BMW builds cars.\n"), Some(("BMP", Basis::Mark)), "claimed by no name");
        assert_eq!(went("photo.md", b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0"), Some(("BMP", Basis::Content)));
        assert_eq!(went("photo.md", b"\x89PNG\r\n\x1a\n"), Some(("PNG", Basis::Content)), "no letters, no doubt");
        assert_eq!(went("photo.tga", b"\0\0\x02\0"), Some(("TGA", Basis::Name)));
        // A tar starts with its first file's name: content against a picture's, and tar is asked first.
        let mut tar = [0u8; 512];
        tar[..8].copy_from_slice(b"P1/a.txt");
        tar[100..108].copy_from_slice(b"0000644\0");
        tar[124..136].copy_from_slice(b"00000000002\0");
        tar[156] = b'0';
        tar[257..265].copy_from_slice(b"ustar\x0000");
        tar[148..156].fill(b' ');
        let sum: u32 = tar.iter().map(|byte| u32::from(*byte)).sum();
        tar[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        assert_eq!(went("P1.tar", &tar), Some(("tar", Basis::Content)));
        assert_eq!(went("P1.pnm", &tar), Some(("tar", Basis::Content)));
        // What a compressed file holds, where a backend knows it, over the compression.
        let drawing = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\xff\xb3).KW\xa8\xc8\xcd\xc9+\xb6U\xca())\xb0\xd2\xd7///\xd7+7\xd6\xcb/J\xd77200\xd0/.KW\xd2\xb7\x03\x00\xc4\xf7\x91\x93)\x00\x00\x00";
        let paper = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\xffS\x0dpq\xd35\xd43\xe7\x02\x00.\xce\xcb!\x09\x00\x00\x00";
        assert_eq!(went("drawing.gz", drawing), Some(("svgz", Basis::Content)));
        assert_eq!(went("paper.pdf.gz", paper), Some(("gzip", Basis::Container)));
        assert_eq!(went("paper.csv", paper), Some(("gzip", Basis::Container)));
        // How a file starts over its name; a line of its text on the same rung as its name.
        assert_eq!(went("page.mermaid", b"<!DOCTYPE html>\n<html></html>\n"), Some(("HTML", Basis::Content)));
        assert_eq!(went("notes.md", b"# -*- mode: org -*-\n* A heading\n"), Some(("Markdown", Basis::Name)));
        assert_eq!(went("notes.txt", b"# -*- mode: org -*-\n* A heading\n"), Some(("Org", Basis::Name)));
        // A PDF's header past the start is a mark.
        assert_eq!(went("notes.md", b"junk\n%PDF-1.7\n"), Some(("Markdown", Basis::Name)));
        assert_eq!(went("notes.bin", b"junk\n%PDF-1.7\n"), Some(("PDF", Basis::Mark)));
        assert_eq!(went("notes.bmp", b"BM junk\n%PDF-1.7\n"), Some(("BMP", Basis::Mark)), "of two marks, the name's");
        assert_eq!(went("notes.bin", b"BM junk\n%PDF-1.7\n"), Some(("PDF", Basis::Mark)), "else the first asked");
    }

    /// Why a file went to its backend is said where a claim on the file's extension lost: the
    /// format chosen, what its claim rests on, and the formats that its name said. A file that
    /// goes where its name says, or whose name no backend took up, says nothing.
    /// The external tools claim nothing here, unconfigured.
    #[cfg(all(feature = "image", feature = "mermaid", feature = "zip", feature = "word", feature = "sheet"))]
    #[test]
    fn why_says_the_claim_that_won_over_those_on_the_files_name() {
        use head::zip_head;
        let why = |path: &str, head: &[u8]| why(BACKENDS, &Input::held(path.into(), head.to_vec(), Arc::new(|| Ok(Vec::new()))));
        let workbook = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("xl/workbook.xml", b"<w/>")]);
        let document = zip_head(&[("[Content_Types].xml", b"<Types/>"), ("word/document.xml", b"<w/>")]);
        let plain = zip_head(&[("readme.txt", b"hello")]);
        assert_eq!(why("misnamed.docx", &workbook).as_deref(), Some("Excel, by its content, over Word"));
        assert_eq!(why("notes.tga", &plain).as_deref(), Some("zip, by its container, over TGA"));
        assert_eq!(why("page.mermaid", b"<!DOCTYPE html>\n<html></html>\n").as_deref(), Some("HTML, by its content, over Mermaid"));
        // The zip backend claims a docx too, as a container, by no name.
        assert_eq!(why("letter.docx", &document), None);
        assert_eq!(why("notes.md", b"BMW builds cars.\n"), None, "a mark lost, by no name");
        assert_eq!(why("photo.png", b"\x89PNG\r\n\x1a\n"), None, "one claim");
        assert_eq!(why("notes.bin", b"nothing"), None, "no claim");
    }

    /// A claim by a signature wins over one by a mark, wherever each backend is in the order;
    /// among marks, the one its name says, else the first.
    #[test]
    fn a_backend_sure_of_a_file_wins_over_one_that_finds_a_mark_in_it() {
        static ANYWHERE: Loose = Loose { name: "anywhere", basis: Basis::Mark, mark: b"%PDF-", extensions: &["pdf"] };
        static ALSO: Loose = Loose { name: "also", basis: Basis::Mark, mark: b"%PDF-", extensions: &["also"] };
        let marked = b"\x89PNG and then %PDF-1.7";
        assert_eq!(pick(&[&ANYWHERE, &PNG], "a.png", marked).map(|b| b.name()), Ok("png"));
        assert_eq!(pick(&[&PNG, &ANYWHERE], "a.pdf", marked).map(|b| b.name()), Ok("png"), "a name never beats a signature");
        let late = b"junk, then %PDF-1.7";
        assert_eq!(pick(&[&PNG, &ANYWHERE, &ALSO], "a", late).map(|b| b.name()), Ok("anywhere"));
        assert_eq!(pick(&[&PNG, &ANYWHERE, &ALSO], "a.ALSO", late).map(|b| b.name()), Ok("also"));
        assert_eq!(pick(&[&PNG, &ANYWHERE, &ALSO], "a.pdf", late).map(|b| b.name()), Ok("anywhere"));
        assert!(pick(&[&PNG, &ANYWHERE], "a.pdf", b"nothing").is_err());
        assert!(
            shown_by(Input::held("a".into(), late.to_vec(), Arc::new(|| Ok(Vec::new()))), &[&PNG, &ALSO]).is_some_and(|(b, _)| b.name() == "also")
        );
    }

    #[test]
    fn a_file_no_backend_opens_is_refused_with_what_would_be_shown() {
        let refused = |backends: &[&dyn Backend]| pick(backends, "notes.txt", b"hello").err();
        let said = |shows: &str| Some(format!("notes.txt: not a file {} shows (it shows {shows})", crate::NAME));
        assert_eq!(refused(&[&PDF, &PDF_TOO]), said("PDFs"));
        assert_eq!(refused(&[&PDF, &PNG]), said("PDFs and images"));
        assert_eq!(refused(&[&PDF, &PNG, &PDF_TOO, &DIR]), said("PDFs, images and directories"));
        assert!(pick(&[&PDF], "empty", b"").is_err());
    }

    #[test]
    fn a_file_is_read_once_its_head_and_then_the_rest() {
        let path = std::env::temp_dir().join(format!("clview-input-{}", std::process::id()));
        let bytes: Vec<u8> = (0..3000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let path = path.to_str().unwrap();
        let input = Input::open(path).unwrap();
        assert_eq!(input.head, bytes[..1024]);
        assert_eq!(input.bytes().unwrap(), bytes);
        // On disk, a backend gets the file back from its start.
        let Ok(Reopenable::Disk(mut file)) = Input::open(path).unwrap().reopenable() else { panic!("not on disk") };
        let mut again = Vec::new();
        file.read_to_end(&mut again).unwrap();
        assert_eq!(again, bytes);
        std::fs::write(path, b"%PDF").unwrap();
        assert_eq!(Input::open(path).unwrap().head, b"%PDF");
        std::fs::remove_file(path).unwrap();
        assert!(Input::open(path).is_err_and(|e| e.starts_with(path)));
    }

    /// A file read to a cap is read whole within it, and found larger past it, without reading on:
    /// on disk, through a pipe, held in another (by a holder that can stop early, only so far).
    #[test]
    fn a_file_is_read_whole_only_within_a_cap() {
        let path = std::env::temp_dir().join(format!("clview-at-most-{}", std::process::id()));
        std::fs::write(&path, vec![b'x'; 3000]).unwrap();
        let path = path.to_str().unwrap();
        assert_eq!(Input::open(path).unwrap().at_most(3000).unwrap().map(|b| b.len()), Some(3000));
        assert_eq!(Input::open(path).unwrap().at_most(2999).unwrap().map(|b| b.len()), None);
        assert_eq!(Input::open(path).unwrap().at_most(10).unwrap().map(|b| b.len()), None, "within the head");
        std::fs::remove_file(path).unwrap();
        // `yes` writes without end: only a little past the cap is read.
        let mut yes = std::process::Command::new("yes").stdout(std::process::Stdio::piped()).spawn().unwrap();
        let stdout = yes.stdout.take().unwrap();
        let mut head = Vec::new();
        let mut rest = File::from(std::os::fd::OwnedFd::from(stdout));
        Read::by_ref(&mut rest).take(HEAD).read_to_end(&mut head).unwrap();
        let piped = Input { path: "yes".into(), head, rest: Rest::File(rest), fence: None, made: false, refusals: None };
        assert_eq!(piped.at_most(1 << 20).unwrap().map(|b| b.len()), None);
        yes.kill().unwrap();
        yes.wait().unwrap();
        // A holder that can stop early is asked to, never for the whole file.
        let whole: Again = Arc::new(|| panic!("read whole"));
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let told = asked.clone();
        let bounded: Bounded = Arc::new(move |most| {
            told.lock().unwrap().push(most);
            Ok((most >= 100).then(|| vec![b'x'; 100]))
        });
        let input = |most| Input::held_bounded("a.zip/b".into(), Vec::new(), whole.clone(), bounded.clone()).at_most(most);
        assert_eq!((input(99).unwrap().map(|b| b.len()), input(100).unwrap().map(|b| b.len())), (None, Some(100)));
        assert_eq!(*asked.lock().unwrap(), [99, 100]);
        let again: Again = Arc::new(|| Ok(vec![b'x'; 100]));
        assert_eq!(Input::held("a.zip/b".into(), Vec::new(), again.clone()).at_most(100).unwrap().map(|b| b.len()), Some(100));
        assert_eq!(Input::held("a.zip/b".into(), Vec::new(), again).at_most(99).unwrap().map(|b| b.len()), None);
    }

    #[test]
    fn a_file_held_in_another_is_read_from_it_again_each_time() {
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = reads.clone();
        let again: Again = Arc::new(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(b"%PDF-1.7 whole".to_vec())
        });
        let input = Input::held("a.zip/b.pdf".into(), b"%PDF-1.7".to_vec(), again.clone());
        assert_eq!(pick(&[&PNG, &PDF], &input.path, &input.head).map(|b| b.name()), Ok("pdf-one"));
        assert_eq!(input.bytes().unwrap(), b"%PDF-1.7 whole");
        let Ok(Reopenable::Again(again)) = Input::held("a.zip/b.pdf".into(), Vec::new(), again).reopenable() else { panic!("held") };
        assert_eq!(again().unwrap(), b"%PDF-1.7 whole");
        assert_eq!(reads.load(std::sync::atomic::Ordering::Relaxed), 2, "read when asked, not before");
        let failing: Again = Arc::new(|| Err("gone".into()));
        assert_eq!(Input::held("a.zip/c.pdf".into(), Vec::new(), failing).bytes().err().as_deref(), Some("a.zip/c.pdf: gone"));
    }

    #[test]
    fn a_name_is_matched_by_its_extension_in_any_case() {
        let format = |extensions| Format::of("a format", extensions);
        assert!(format(&["docx"]).named("a/b.DocX") && format(&["csv", "xlsx"]).named("b.tar.xlsx"));
        assert!(!format(&["docx"]).named("docx") && !format(&["docx"]).named("a.docx.gz") && !format(&[]).named("a.docx"));
    }

    #[test]
    fn a_formats_files_are_named_by_its_extensions_unless_said_otherwise() {
        let told = Format::of("a format", &["md", "markdown"]);
        assert_eq!(told.names, ["md", "markdown"]);
        let named = Format::of("PDF", &[]).named_by(&["pdf"]);
        assert_eq!((named.names, named.extensions), (&["pdf"][..], &[][..]), "told by how it starts, named all the same");
    }

    /// Every format a backend of this build lists says what its files are named: a file is handed
    /// to another app only if its name says one ([`named_as`]).
    #[test]
    fn named_every_backends_formats_say_what_their_files_are_named() {
        for backend in BACKENDS {
            for format in backend.formats() {
                assert!(!format.names.is_empty(), "{}'s {}", backend.name(), format.name);
                assert!(format.names.iter().all(|n| !n.is_empty() && !n.contains('.') && *n == n.to_lowercase()), "{:?}", format.names);
            }
        }
    }

    /// A real name agrees with what a backend shows when it ends in an extension of any of its
    /// formats, in any case, the last extension alone counting; otherwise it is refused in the
    /// backend's words.
    #[test]
    fn named_as_goes_by_the_real_names_last_extension_in_any_case() {
        let sketches = Sketches { fences: &[], pictures: false };
        for agrees in ["/a/b.sk", "/a/b.SKETCH", "/a/b.txt", "/a/b.pdf.sk", "/a b/-x 'q.Sk"] {
            assert_eq!(named_as(&sketches, Path::new(agrees)), Ok(()), "{agrees}");
        }
        let refused = Err("its name doesn't say sketches, so it isn't opened".to_owned());
        for not in ["/a/photo.command", "/a/b.sk.command", "/a/sk", "/a/.sk", "/a/b", "/a/b."] {
            assert_eq!(named_as(&sketches, Path::new(not)), refused, "{not}");
        }
    }

    /// A file's place on disk is its real path, every link followed, made absolute; a file in an
    /// archive, a device, or one read through `/dev` (`/dev/fd/3`, as `/dev/stdin` is) has none.
    #[test]
    fn a_files_place_on_disk_is_its_real_path_and_only_a_regular_files() {
        use std::os::fd::AsRawFd as _;
        let dir = std::env::temp_dir().join(format!("clview-on-disk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/real.png"), b"\x89PNG").unwrap();
        std::os::unix::fs::symlink(dir.join("sub/real.png"), dir.join("link.png")).unwrap();
        let real = std::fs::canonicalize(dir.join("sub/real.png")).unwrap();
        let on_disk = |path: &Path| Input::open(path.to_str().unwrap()).unwrap().on_disk();
        assert_eq!(on_disk(&dir.join("link.png")), Ok(real.clone()));
        assert_eq!(on_disk(&dir.join("sub/../sub/real.png")), Ok(real.clone()));
        assert!(real.is_absolute());
        // Through `/dev`, a regular file all the same: the way to a file, not the file's own path.
        let open = File::open(&real).unwrap();
        assert_eq!(on_disk(&PathBuf::from(format!("/dev/fd/{}", open.as_raw_fd()))), Err(THROUGH_SYSTEM.into()));
        // A link to a device, or a device.
        std::os::unix::fs::symlink("/dev/null", dir.join("null.png")).unwrap();
        assert_eq!(on_disk(&dir.join("null.png")), Err(NOT_A_FILE.into()));
        assert_eq!(on_disk(Path::new("/dev/null")), Err(NOT_A_FILE.into()));
        let again: Again = Arc::new(|| Ok(Vec::new()));
        assert_eq!(Input::held("a.zip/b.png".into(), Vec::new(), again).on_disk(), Err(HELD.into()));
        // Removed after it was opened, it can't be found again.
        let gone = Input::open(real.to_str().unwrap()).unwrap();
        std::fs::remove_file(&real).unwrap();
        assert!(gone.on_disk().is_err_and(|e| e.starts_with("it can't be found again")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The extensions a backend lists are the names it opens a file by: each opens one whose first
    /// bytes leave it unsaid, in any case, and no other name does, of those listed by any backend
    /// and others files are often named with. Tried on the first bytes of each kind of file that
    /// goes by its name: none (a TGA, an SVG whose root element comes later), text (a CSV), a zip
    /// of nothing it knows, a compound file, a Mermaid diagram.
    #[test]
    fn the_extensions_a_backend_lists_are_the_names_it_opens_by() {
        let header = [&b"PK\x03\x04\x14\0"[..], &[0; 12], &4u32.to_le_bytes(), &4u32.to_le_bytes(), &9u16.to_le_bytes(), &[0, 0]].concat();
        let zip = [&header[..], b"notes.txt", b"text"].concat();
        let compound = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0];
        let heads: [&[u8]; 5] = [b"", b"date,item\n2026-03-01,widget\n", &zip, &compound, b"%% a flow\nflowchart LR\n  a --> b\n"];
        let extensions = |backend: &dyn Backend| -> Vec<&str> { backend.formats().iter().flat_map(|f| f.extensions.iter().copied()).collect() };
        let listed: Vec<&str> = BACKENDS.iter().flat_map(|b| extensions(*b)).collect();
        let others = [
            "pdf", "ps", "eps", "xps", "djvu", "png", "jpg", "jpeg", "gif", "webp", "tif", "tiff", "bmp", "ico", "tga", "icb", "vda", "vst", "dds",
            "pcx", "avif", "heic", "jxl", "exr", "hdr", "ppm", "qoi", "ff", "psd", "svg", "svgz", "txt", "md", "xml", "html", "json", "rtf", "doc",
            "docx", "odt", "fodt", "xls", "xlsx", "ods", "fods", "csv", "tsv", "ppt", "pptx", "odp", "pages", "numbers", "key", "zip", "jar", "cbz",
            "epub", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar",
        ];
        for backend in BACKENDS {
            let own = extensions(*backend);
            // A backend whose formats the config names (converters) may list none without one.
            assert!(!backend.formats().is_empty() || backend.table().is_some(), "{} lists no format", backend.name());
            let claims = |path: &str, head: &[u8]| backend.claim(path, head).is_some();
            let tells = |name: &str| heads.iter().any(|head| claims(&format!("a.{name}"), head) != claims("a", head));
            for name in listed.iter().chain(&others) {
                assert_eq!(tells(name), own.contains(name), "{}: .{name}", backend.name());
            }
            for name in own {
                assert!(tells(&name.to_uppercase()), "{}: .{}", backend.name(), name.to_uppercase());
            }
        }
    }

    /// A backend that lists the fences `fences`, and draws pictures or not: a block whose text is two
    /// numbers, `40 20`, opens to one page that size, drawn opaque red, or opaque blue for dark paper
    /// ([`Request::on_dark`]); with `day` after them, `40 20 day`, it can't be drawn for dark paper.
    /// Any other text is refused.
    pub(crate) struct Sketches {
        pub(crate) fences: &'static [&'static str],
        pub(crate) pictures: bool,
    }

    impl Backend for Sketches {
        fn name(&self) -> &'static str {
            "sketches"
        }
        fn shows(&self) -> &'static str {
            "sketches"
        }
        fn formats(&self) -> Vec<Format> {
            vec![Format::of("Plain", &["txt"]), Format::of("Sketch", &["sk", "sketch"]).fenced(self.fences)]
        }
        fn credits(&self) -> &[&'static str] {
            &[]
        }
        fn options(&self) -> &'static [OptionSpec] {
            &[]
        }
        fn claim(&self, _path: &str, _head: &[u8]) -> Option<Claim> {
            None
        }
        fn open(&self, input: Input, _options: &Parsed<'_>) -> Result<Opened, String> {
            let path = input.path.clone();
            let text = String::from_utf8(input.bytes()?).map_err(|e| e.to_string())?;
            let words: Vec<&str> = text.split_whitespace().collect();
            let side = |word: Option<&&str>| word.and_then(|word| word.parse::<f32>().ok());
            match (side(words.first()), side(words.get(1)), words.get(2..)) {
                (Some(width), Some(height), Some([])) => Ok(Opened::Pages(Box::new(Sketch(width, height, false)))),
                (Some(width), Some(height), Some(["day"])) => Ok(Opened::Pages(Box::new(Sketch(width, height, true)))),
                _ => Err(format!("{path}: not a sketch")),
            }
        }
        fn draws_pictures(&self) -> bool {
            self.pictures
        }
    }

    /// What [`Sketches`] opens: a page of a size, drawn opaque red, or blue for dark paper, unless it
    /// is one that can't be drawn for it.
    struct Sketch(f32, f32, bool);

    impl Source for Sketch {
        fn pages(&self) -> usize {
            1
        }
        fn size(&self, page: usize) -> Option<(f32, f32)> {
            (page == 0).then_some((self.0, self.1))
        }
        fn natural(&self, _page: usize) -> bool {
            false
        }
        fn dark_form(&self) -> bool {
            true
        }
        fn renderer(&self) -> Result<Box<dyn Render + '_>, String> {
            Ok(Box::new(Sketch(self.0, self.1, self.2)))
        }
        fn pool(&self, _threads: usize) -> Box<dyn Pool> {
            Box::new(Sketch(self.0, self.1, self.2))
        }
    }

    impl Render for Sketch {
        fn render(&mut self, request: Request) -> Frame {
            if request.on_dark && self.2 {
                return Frame::failed(request, "a sketch for the day".into());
            }
            let side = |points: f32| ((points * request.scale).ceil() as u32).clamp(1, 4096);
            let (width, height) = (side(self.0), side(self.1));
            let colour = if request.on_dark { [0, 0, 255, 255] } else { [255, 0, 0, 255] };
            let rgba = colour.repeat(width as usize * height as usize);
            Frame { request, width, height, rgba: Pixels::new(rgba), error: None, warnings: Vec::new(), again: false }
        }
    }

    /// A pool no test asks.
    impl Pool for Sketch {
        fn set_queue(&self, _requests: Vec<Request>) {}
        fn try_recv(&self) -> Option<Frame> {
            None
        }
    }

    /// What is wrong with the fences `backends` list: one listed by a backend that draws no pictures,
    /// one that isn't a lowercase word, or one listed twice.
    fn wrong_fences(backends: &[&dyn Backend]) -> Vec<String> {
        let mut seen: Vec<&str> = Vec::new();
        let mut wrong = Vec::new();
        for backend in backends {
            for fence in backend.formats().iter().flat_map(|format| format.fences.iter().copied()) {
                if !backend.draws_pictures() {
                    wrong.push(format!("{} lists {fence}, and draws no pictures", backend.name()));
                }
                if fence.is_empty() || fence.chars().any(|c| c.is_whitespace() || c.is_uppercase()) {
                    wrong.push(format!("{}: {fence:?} is no lowercase word", backend.name()));
                }
                match seen.iter().any(|other| other.eq_ignore_ascii_case(fence)) {
                    true => wrong.push(format!("{fence} is listed twice")),
                    false => seen.push(fence),
                }
            }
        }
        wrong
    }

    /// Only a backend that draws pictures lists fences, each a lowercase word, and no language is
    /// listed twice among the backends built: a block is drawn by one backend, and a document can't
    /// come to draw itself.
    #[test]
    fn a_fence_is_listed_once_and_only_by_a_backend_that_draws_pictures() {
        assert_eq!(wrong_fences(BACKENDS), Vec::<String>::new());
        // What it would say.
        static DRAWS: Sketches = Sketches { fences: &["sketch", "sk"], pictures: true };
        static HOLDS: Sketches = Sketches { fences: &["sketch"], pictures: false };
        static SHOUTS: Sketches = Sketches { fences: &["Sketch"], pictures: true };
        static WORDS: Sketches = Sketches { fences: &["a sketch", ""], pictures: true };
        static NONE: Sketches = Sketches { fences: &[], pictures: false };
        assert!(wrong_fences(&[&DRAWS, &NONE, &PDF]).is_empty());
        assert_eq!(wrong_fences(&[&HOLDS]).len(), 1, "it draws no pictures");
        assert_eq!(wrong_fences(&[&DRAWS, &DRAWS]).len(), 2, "each of the two, twice");
        assert_eq!(wrong_fences(&[&DRAWS, &SHOUTS]).len(), 2, "twice whatever the case, and not lowercase");
        assert_eq!(wrong_fences(&[&WORDS]).len(), 2, "two words, and none");
    }

    /// A fenced block's language finds the backend that lists it and the format it is of, in any
    /// case; a language none lists finds none, nor one listed by a backend that draws no pictures.
    #[test]
    fn a_fences_language_finds_the_backend_that_draws_it() {
        static DRAWS: Sketches = Sketches { fences: &["sketch", "sk"], pictures: true };
        static HOLDS: Sketches = Sketches { fences: &["held"], pictures: false };
        let backends: [&dyn Backend; 3] = [&PDF, &HOLDS, &DRAWS];
        let found =
            |language: &str| fenced(language, &backends).map(|(backend, format)| (backend.name(), format.name, format.extensions.first().copied()));
        assert_eq!(found("sketch"), Some(("sketches", "Sketch", Some("sk"))));
        assert_eq!(found("SK"), Some(("sketches", "Sketch", Some("sk"))), "in any case");
        for language in ["", "sketches", "ske", "txt", "plain", "pdf-one", "held", "sketch "] {
            assert_eq!(found(language), None, "{language:?}");
        }
        assert!(fenced("sketch", &[]).is_none());
    }

    /// A backend that declares `settings`, and opens what [`PDF`] does.
    pub(crate) struct Declaring(pub(crate) &'static [Setting]);

    impl Backend for Declaring {
        fn name(&self) -> &'static str {
            "declaring"
        }
        fn shows(&self) -> &'static str {
            PDF.shows()
        }
        fn formats(&self) -> Vec<Format> {
            PDF.formats()
        }
        fn credits(&self) -> &[&'static str] {
            &[]
        }
        fn options(&self) -> &'static [OptionSpec] {
            &[]
        }
        fn settings(&self) -> &'static [Setting] {
            self.0
        }
        fn claim(&self, path: &str, head: &[u8]) -> Option<Claim> {
            PDF.claim(path, head)
        }
        fn open(&self, input: Input, options: &Parsed<'_>) -> Result<Opened, String> {
            PDF.open(input, options)
        }
    }

    /// A backend whose options, `.0`, apply to every file ([`Backend::options_apply_to_all`]), as
    /// one that draws other files' blocks says. It opens nothing.
    pub(crate) struct ForAll(pub(crate) &'static [OptionSpec]);

    impl Backend for ForAll {
        fn name(&self) -> &'static str {
            "for-all"
        }
        fn shows(&self) -> &'static str {
            "drawings"
        }
        fn formats(&self) -> Vec<Format> {
            Vec::new()
        }
        fn credits(&self) -> &[&'static str] {
            &[]
        }
        fn options(&self) -> &'static [OptionSpec] {
            self.0
        }
        fn options_apply_to_all(&self) -> bool {
            true
        }
        fn claim(&self, _path: &str, _head: &[u8]) -> Option<Claim> {
            None
        }
        fn open(&self, _input: Input, _options: &Parsed<'_>) -> Result<Opened, String> {
            Err("opens nothing".into())
        }
    }

    /// A setting the tests declare, cycled by `key`, its option `option`.
    pub(crate) const fn cycled(name: &'static str, key: char, option: &'static str) -> Setting {
        Setting {
            name,
            named: &[Named { name: "light", says: "dark on light" }, Named { name: "dark", says: "light on dark" }],
            numbers: None,
            default: Value::Named("light"),
            zero: Value::Named("light"),
            auto: Some(Auto { light: "light", dark: "dark" }),
            keys: Keys::Cycle(key),
            option: OptionSpec {
                name: option,
                short: None,
                value: Some("auto|light|dark"),
                help: "",
                alias: None,
                shape: Shape::Setting,
                config: Settable::Yes,
            },
            help: "",
            does: "do this",
            effect: Effect::Redraw,
            sets_width: false,
        }
    }

    /// A backend that declares `settings`, and lists a format for each of `formats`: its name, and the
    /// settings its files have.
    pub(crate) struct Having(pub(crate) &'static [Setting], pub(crate) &'static [(&'static str, &'static [&'static str])]);

    impl Backend for Having {
        fn name(&self) -> &'static str {
            "having"
        }
        fn shows(&self) -> &'static str {
            "what has settings"
        }
        fn formats(&self) -> Vec<Format> {
            self.1.iter().map(|(name, settings)| Format::of(name, &[]).having(settings)).collect()
        }
        fn credits(&self) -> &[&'static str] {
            &[]
        }
        fn options(&self) -> &'static [OptionSpec] {
            &[]
        }
        fn settings(&self) -> &'static [Setting] {
            self.0
        }
        fn claim(&self, _path: &str, _head: &[u8]) -> Option<Claim> {
            None
        }
        fn open(&self, input: Input, _options: &Parsed<'_>) -> Result<Opened, String> {
            Err(format!("{}: never opened", input.path))
        }
    }

    /// What is wrong with what `backends` say of their settings: a format that lists one its backend
    /// doesn't declare, a setting no format of its backend lists, or one two backends declare
    /// otherwise than alike, their option's help apart.
    fn wrong_settings(backends: &[&dyn Backend]) -> Vec<String> {
        let alike = |setting: &Setting| format!("{:?}", Setting { option: OptionSpec { help: "", ..setting.option }, ..*setting });
        let mut seen: Vec<(&str, String)> = Vec::new();
        let mut wrong = Vec::new();
        for backend in backends {
            let (declared, formats) = (backend.settings(), backend.formats());
            for format in &formats {
                for name in format.settings.iter().filter(|name| !declared.iter().any(|setting| setting.name == **name)) {
                    wrong.push(format!("{}: {} lists {name}, which its backend doesn't declare", backend.name(), format.name));
                }
            }
            for setting in declared {
                if !formats.iter().any(|format| format.settings.contains(&setting.name)) {
                    wrong.push(format!("{}: no format lists {}", backend.name(), setting.name));
                }
                match seen.iter().find(|(name, _)| *name == setting.name) {
                    Some((_, known)) if *known != alike(setting) => wrong.push(format!("{}: {} is declared otherwise", backend.name(), setting.name)),
                    Some(_) => {}
                    None => seen.push((setting.name, alike(setting))),
                }
            }
        }
        wrong
    }

    /// A format lists only settings its backend declares, every setting declared is listed by a format
    /// of its backend, so that what the viewer says of it names one, and a setting two backends declare
    /// is the same in both, but for their option's help: the viewer takes the first's.
    #[test]
    fn a_setting_is_listed_by_its_backends_formats_and_alike_in_every_backend() {
        assert_eq!(wrong_settings(BACKENDS), Vec::<String>::new());
        // What it would say.
        const THEME: Setting = cycled("theme", 'D', "--theme");
        const HELPED: Setting = Setting { option: OptionSpec { help: "its own", ..THEME.option }, ..THEME };
        static INKS: Having = Having(&[THEME], &[("Ink", &["theme"]), ("Plain", &[])]);
        static WASHES: Having = Having(&[HELPED], &[("Wash", &["theme"])]);
        static UNLISTED: Having = Having(&[THEME], &[("Ink", &[])]);
        static UNDECLARED: Having = Having(&[], &[("Ink", &["theme"])]);
        static OTHERWISE: Having = Having(&[Setting { does: "do that", ..THEME }], &[("Wash", &["theme"])]);
        static SAYS: Having = Having(&[Setting { help: "another line", ..THEME }], &[("Wash", &["theme"])]);
        assert!(wrong_settings(&[&INKS, &WASHES, &PDF]).is_empty(), "one setting in two backends, each with its option's help");
        assert_eq!(wrong_settings(&[&UNLISTED]).len(), 1, "no format lists it");
        assert_eq!(wrong_settings(&[&UNDECLARED]).len(), 1, "listed, and not declared");
        assert_eq!(wrong_settings(&[&INKS, &OTHERWISE]).len(), 1, "what its files do, said otherwise");
        assert_eq!(wrong_settings(&[&INKS, &SAYS]).len(), 1, "its line in `?`, said otherwise");
    }

    /// What is wrong with the keys `backends` suggest for their settings: a setting given two sets of
    /// keys, and what the viewer's keymaps refuse of them (`view::wrong_keys`), a key that is the
    /// viewer's by default or that means two settings.
    fn wrong_keys(backends: &[&dyn Backend]) -> Vec<String> {
        let mut settings: Vec<&'static Setting> = Vec::new();
        let mut wrong = Vec::new();
        for backend in backends {
            for setting in backend.settings() {
                match settings.iter().find(|known| known.name == setting.name) {
                    Some(known) if known.keys != setting.keys => wrong.push(format!("{}: {} has other keys", backend.name(), setting.name)),
                    Some(_) => {}
                    None => settings.push(setting),
                }
            }
        }
        wrong.extend(crate::view::wrong_keys(&settings));
        wrong
    }

    /// No backend's setting suggests a key the viewer's keymaps bind by default, a key means the same
    /// setting in every backend that declares it, and the build declares no more settings than a
    /// request carries.
    #[test]
    fn a_settings_keys_are_its_own_in_every_backend() {
        assert_eq!(wrong_keys(BACKENDS), Vec::<String>::new());
        let mut names: Vec<&str> = BACKENDS.iter().flat_map(|b| b.settings()).map(|s| s.name).collect();
        names.sort_unstable();
        names.dedup();
        assert!(names.len() <= MAX_SETTINGS, "{names:?}");
        // What it would say.
        static THEME: Declaring = Declaring(&[cycled("theme", 'D', "--theme")]);
        static QUITS: Declaring = Declaring(&[cycled("theme", 'q', "--theme")]);
        static OTHER: Declaring = Declaring(&[cycled("tint", 'D', "--tint")]);
        static STEPS: Declaring = Declaring(&[Setting { keys: Keys::Step('[', ']'), ..cycled("theme", 'D', "--theme") }]);
        static ZOOMS: Declaring = Declaring(&[Setting { keys: Keys::Zoom, ..cycled("font", '+', "--font") }]);
        static PLUS: Declaring = Declaring(&[Setting { keys: Keys::Step('-', '+'), ..cycled("font", '+', "--font") }]);
        assert!(wrong_keys(&[&THEME, &THEME]).is_empty(), "one setting in two backends");
        assert_eq!(wrong_keys(&[&QUITS]).len(), 1, "the viewer's");
        assert!(wrong_keys(&[&THEME, &ZOOMS]).is_empty(), "the zoom keys, as Keys::Zoom alone");
        assert_eq!(wrong_keys(&[&PLUS]).len(), 2, "the zoom keys as a Step are the viewer's");
        assert_eq!(wrong_keys(&[&THEME, &OTHER]).len(), 1, "two settings");
        assert_eq!(wrong_keys(&[&THEME, &STEPS]).len(), 1, "two sets of keys");
    }

    /// Every option of the build says what its value is, in a way the catalog can read
    /// (`view::wrong_options`): a flag has no value in `--help`, an option that takes a value takes
    /// some, and a setting's option leaves its shape to the setting.
    #[test]
    fn every_option_says_what_its_value_is() {
        assert_eq!(crate::view::wrong_options(BACKENDS), Vec::<String>::new());
        // What it would say.
        const BASE: OptionSpec =
            OptionSpec { name: "--it", short: None, value: None, help: "", alias: None, shape: Shape::Flag, config: Settable::Yes };
        static WRONG: Fake = Fake {
            name: "wrong",
            shows: "nothing",
            magic: b"%",
            options: &[
                OptionSpec { value: Some("X"), ..BASE },
                OptionSpec { shape: Shape::Text, ..BASE },
                OptionSpec { value: Some("X"), shape: Shape::Value { named: &[], numbers: None }, ..BASE },
                OptionSpec { name: "-i", ..BASE },
            ],
            holds: false,
        };
        static FREE: Declaring = Declaring(&[Setting {
            option: OptionSpec { shape: Shape::Text, ..cycled("theme", 'D', "--theme").option },
            ..cycled("theme", 'D', "--theme")
        }]);
        assert_eq!(crate::view::wrong_options(&[&WRONG]).len(), 4, "{:?}", crate::view::wrong_options(&[&WRONG]));
        assert_eq!(crate::view::wrong_options(&[&FREE]), ["declaring: --theme is a setting's option, and says another shape"]);
    }

    /// The template that `--generate-config` writes, made from this build's catalogs, sets nothing
    /// as written. With the `# ` taken from every line that sets something, clv takes it, and it
    /// gives the same options and keymaps as no config (`view::wrong_template`).
    #[test]
    fn the_template_uncommented_is_no_config() {
        assert_eq!(crate::view::wrong_template(BACKENDS), Vec::<String>::new());
        // And in a build that declares other settings, or none.
        static WIDTH: Setting = Setting {
            named: &[Named { name: "window", says: "" }],
            numbers: Some(Numbers { least: 20, most: 200, step: 4, unit: "" }),
            default: Value::Number(72),
            auto: None,
            keys: Keys::Step('[', ']'),
            help: "narrower, or wider; 72{increase-width} sets 72",
            ..cycled("width", '[', "--width")
        };
        static SOME: Declaring = Declaring(&[cycled("theme", 'D', "--theme"), WIDTH]);
        assert_eq!(crate::view::wrong_template(&[&SOME]), Vec::<String>::new());
        assert_eq!(crate::view::wrong_template(&[&PDF]), Vec::<String>::new());
        assert_eq!(crate::view::wrong_template(&[]), Vec::<String>::new());
    }

    /// What is wrong with the names of the settings `backends` declare: a setting that is not called
    /// as its option is, so that its commands are not `cycle-`, `decrease-` or `increase-` and the
    /// name of the option, which a config sets it by; and a phrase that names a command no key is
    /// bound to.
    fn wrong_names(backends: &[&dyn Backend]) -> Vec<String> {
        let mut wrong = Vec::new();
        let mut settings: Vec<&'static Setting> = Vec::new();
        for backend in backends {
            for setting in backend.settings() {
                let option = setting.option.name.strip_prefix("--").unwrap_or(setting.option.name);
                if setting.name != option {
                    wrong.push(format!("{}: the setting {} has the option {}", backend.name(), setting.name, setting.option.name));
                }
                for command in crate::view::setting_commands(setting) {
                    if !["cycle-", "decrease-", "increase-"].iter().any(|turn| command.strip_prefix(turn) == Some(option)) {
                        wrong.push(format!("{}: the command {command} is not named from the option {}", backend.name(), setting.option.name));
                    }
                }
                if !settings.iter().any(|known| known.name == setting.name) {
                    settings.push(setting);
                }
            }
        }
        wrong.extend(crate::view::unbound_in_phrases(&settings).into_iter().map(|name| format!("a phrase names {name}, which no key is bound to")));
        wrong
    }

    /// The commands of each setting have the name of its option: a config sets the option by that
    /// name and binds keys to the commands by theirs. And a setting's phrase names its keys by the
    /// commands they are bound to.
    #[test]
    fn the_commands_of_each_setting_have_the_name_of_its_option() {
        assert_eq!(wrong_names(BACKENDS), Vec::<String>::new());
        // What it would say.
        static PAPER: Declaring = Declaring(&[cycled("paper", 'D', "--theme")]);
        static WIDTH: Declaring = Declaring(&[Setting { keys: Keys::Step('[', ']'), ..cycled("columns", '[', "--width") }]);
        static THEME: Declaring = Declaring(&[cycled("theme", 'D', "--theme")]);
        static PHRASE: Declaring =
            Declaring(&[Setting { help: "72{increase-width} sets 72; {cycle-theme} turns it", ..cycled("theme", 'D', "--theme") }]);
        assert_eq!(
            wrong_names(&[&PAPER]),
            ["declaring: the setting paper has the option --theme", "declaring: the command cycle-paper is not named from the option --theme"]
        );
        assert_eq!(wrong_names(&[&WIDTH]).len(), 3, "{:?}", wrong_names(&[&WIDTH]));
        assert_eq!(wrong_names(&[&THEME, &THEME]), Vec::<String>::new());
        assert_eq!(wrong_names(&[&PHRASE]), ["a phrase names increase-width, which no key is bound to"]);
    }

    #[test]
    fn a_value_is_held_by_its_settings_name_and_values_hold_so_many() {
        let mut values = Values::default();
        assert_eq!(values.get("theme"), None);
        assert!(values.set("theme", Value::Named("dark")) && values.set("width", Value::Number(72)));
        assert!(values.set("theme", Value::Named("light")));
        assert_eq!((values.get("theme"), values.get("width")), (Some(Value::Named("light")), Some(Value::Number(72))));
        let names = ["a", "b", "c", "d", "e", "f"];
        assert!(names.iter().all(|name| values.set(name, Value::Number(1))));
        assert!(!values.set("g", Value::Number(1)), "past {MAX_SETTINGS}");
        assert_eq!(values.get("g"), None);
    }

    #[test]
    fn without_backends_nothing_opens() {
        assert!(choose("a.pdf", &[]).is_err_and(|e| e.contains("built without backends")));
    }

    /// Two rooms are the same with the same columns, rows and gap and a cell within 2% each way: a
    /// window dragged a few pixels is the same room, a font change isn't, and a text cell's sampling
    /// cell is kept as it is, never rounded to a whole pixel.
    #[test]
    fn a_room_is_the_same_within_a_little_of_its_cell() {
        let room = Room { cols: 100, rows: 40, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None };
        assert!(room.same(&room));
        assert!(room.same(&Room { cell_w: 10.1, cell_h: 19.8, ..room }), "1% off");
        assert!(!room.same(&Room { cell_w: 10.3, ..room }) && !room.same(&Room { cell_h: 20.6, ..room }), "3% off");
        assert!(!room.same(&Room { cols: 101, ..room }) && !room.same(&Room { rows: 39, ..room }) && !room.same(&Room { gap: 1, ..room }));
        assert!(
            !room.same(&Room { per_row: Some(3), ..room })
                && Room { per_row: Some(3), ..room }.same(&Room { per_row: Some(3), cell_w: 10.1, ..room })
        );
        let sampling = Room { cell_w: 1.25, cell_h: 2.0, ..room };
        assert!(sampling.same(&sampling) && !sampling.same(&Room { cell_w: 1.0, ..sampling }));
        let odd = Room { cell_w: f32::NAN, cell_h: 0.0, ..room };
        assert!(!odd.same(&odd) && Room { cell_w: 0.0, cell_h: 0.0, ..room }.same(&Room { cell_w: 0.0, cell_h: 0.0, ..room }));
    }
}
