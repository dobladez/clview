//! Pages drawn straight into the terminal through the kitty graphics protocol (kitty, Ghostty,
//! WezTerm and others), or in text cells where there is none, from a [`Source`]. Usage and
//! behaviour: `docs/usage.md`.

mod autosave;
mod cells;
mod clip;
mod commands;
mod config;
mod detect;
mod files;
mod fit;
mod hints;
mod icon;
mod keys;
mod kitty;
mod launch;
mod link;
mod pager;
mod path;
mod relayout;
mod search;
mod sweep;
mod tmux;
mod tty;

use std::io::{IsTerminal, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::encode::{self, PngEffort};
use cells::{Colours, Glyphs, Ground, Style};
#[cfg(test)]
pub(crate) use commands::{setting_commands, unbound_in_phrases, wrong_keys};

use crate::CliError;
use crate::args::{AUTO, Arg, By, Catalog, OptionSpec, OwnedOptions, Parsed, Settable, Shape};
use crate::source::{
    Backend, Container, Directory, Folder, Frame, Input, Job, Joined, Later, Listing, MAX_WATCHED, Numbers, Opened, Openers, Part, Ready, Request,
    Room, Setting, Source, Stamp, Value, Values,
};
use fit::{Area, Cell, Fit, Grid, Layout, Size, Zoom};
use kitty::{IdColor, Wrap};
use tty::{Tty, WindowSize};

/// The viewer's own options, whatever it shows. A backend's come from the backend.
const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        name: "--pages",
        short: None,
        value: Some("1,3-5"),
        help: "the pages to show, in this order (default: all); of a list, its tiles",
        alias: None,
        shape: Shape::Pages,
        config: Settable::No("it belongs to one run"),
    },
    OptionSpec { short: Some("-r"), ..flag("--recurse", "a directory's subdirectories' files, not folders") },
    OptionSpec {
        name: PER_ROW,
        short: None,
        value: Some("auto|width|1-8"),
        help: "auto: two side by side if they fit; width; or N pages (a list's tiles) to a row",
        alias: Some(ZOOM),
        shape: Shape::Value { named: &[AUTO, WIDTH], numbers: Some(Numbers { least: 1, most: fit::MAX_PER_ROW as u32, step: 1, unit: "" }) },
        config: Settable::Yes,
    },
    OptionSpec {
        name: TILE_WIDTH,
        short: None,
        value: Some("auto|8-65535"),
        help: "a list's tiles this many columns wide or more, as many to a row as fit; auto: up to four to a row",
        alias: None,
        shape: Shape::Value {
            named: &[AUTO],
            numbers: Some(Numbers { least: fit::MIN_TILE_WIDTH as u32, most: u16::MAX as u32, step: 1, unit: "" }),
        },
        config: Settable::Yes,
    },
    flag(AUTO_RELOAD, "reload a file or a list by itself when it changes on disk"),
    OptionSpec {
        name: AT_FILE_END,
        short: None,
        value: Some("next|stay"),
        help: "in a file opened from a list, the keys that turn pages go on into the next file, or stay",
        alias: None,
        shape: Shape::Value { named: &[NEXT, STAY], numbers: None },
        config: Settable::Yes,
    },
    flag(PAGER, "always page, even through one page"),
    flag(NO_PAGER, "never page: print the pages and exit"),
    OptionSpec {
        name: COMPRESSION,
        short: None,
        value: Some("auto|fast|small"),
        help: "fast PNGs or small ones (auto: small over SSH, else fast)",
        alias: None,
        shape: Shape::Value { named: &[AUTO, "fast", "small"], numbers: None },
        config: Settable::Yes,
    },
    OptionSpec {
        name: PROTOCOL,
        short: None,
        value: Some("auto|kitty|blocks|ascii"),
        help: "kitty: don't ask the terminal first; blocks or ascii: text cells",
        alias: None,
        shape: Shape::Value { named: &[AUTO, "kitty", "blocks", "ascii"], numbers: None },
        config: Settable::Yes,
    },
    OptionSpec {
        name: CONFIG,
        short: None,
        value: Some("FILE"),
        help: "read this config, not $XDG_CONFIG_HOME/clv/config.toml or ~/.config/clv/config.toml",
        alias: None,
        shape: Shape::Text,
        config: Settable::No(WHICH_CONFIG),
    },
    OptionSpec { config: Settable::No(WHICH_CONFIG), ..flag(NO_CONFIG, "read no config") },
    OptionSpec {
        config: Settable::No(ASKS),
        ..flag(GENERATE_CONFIG, "write a config's template where clv reads one, or beside the config there, with its settings, and exit")
    },
    OptionSpec { config: Settable::No(ASKS), ..flag(PRINT_CONFIG, "print the config in effect, and exit") },
    OptionSpec { config: Settable::No(ASKS_OF_FILES), ..flag(WHICH, "say which backend shows each file, and by what claim, and exit") },
];

/// Why a config can't set the option that asks about files.
const ASKS_OF_FILES: &str = "it asks about the files given, once";

/// Why a config can't set the options that ask for one to be written or printed.
const ASKS: &str = "it asks for a config, once";

/// Why a config can't set the options that say which config clv reads.
const WHICH_CONFIG: &str = "it says which config to read";

/// A flag of the viewer's called `name`, which a config may set.
const fn flag(name: &'static str, help: &'static str) -> OptionSpec {
    OptionSpec { name, short: None, value: None, help, alias: None, shape: Shape::Flag, config: Settable::Yes }
}

/// The viewer's options that the code asks for by name.
pub(super) const PAGER: &str = "--pager";
const AUTO_RELOAD: &str = "--auto-reload";
const AT_FILE_END: &str = "--at-file-end";
/// The values of `--at-file-end`: `next` first, the default the config's template writes.
const NEXT: &str = "next";
const STAY: &str = "stay";
pub(super) const NO_PAGER: &str = "--no-pager";
const COMPRESSION: &str = "--compression";
const PROTOCOL: &str = "--protocol";
const CONFIG: &str = "--config";
const NO_CONFIG: &str = "--no-config";
const GENERATE_CONFIG: &str = "--generate-config";
const PRINT_CONFIG: &str = "--print-config";
const WHICH: &str = "--which";
/// The value of `--per-row` for a page as wide as the window.
const WIDTH: &str = "width";

/// How many pages to a row (a list's tiles), and its old name, still taken, with a warning.
pub(super) const PER_ROW: &str = "--per-row";
const ZOOM: &str = "--zoom";
/// How wide a list's tiles are, which wins over `--per-row` in a list ([`tiles_given`]).
pub(super) const TILE_WIDTH: &str = "--tile-width";

/// What an option given by its old name is told, once, before anything else.
fn renamed(old: &str, new: &str) -> String {
    format!("{old} is now {new}; {old} will go in a later release")
}

/// What `--help` says before the options.
const ABOUT: &str = "\
clv shows the pages of files in your terminal. It uses the kitty graphics protocol.
  * Terminals: kitty, Ghostty and WezTerm. Also in tmux. Others get a preview in text cells.
  * Connections: on your computer, or through SSH.
  * Systems: macOS, Linux and FreeBSD.

If a file has more than one page, clv shows it in a pager. If the window is wide, the pager shows
two pages side by side. If you give more than one file, a directory or an archive, clv shows a
list. The list shows each file as a tile, and each subdirectory as a folder.";

/// The window assumed when there is no terminal to ask (no controlling terminal, as under CI):
/// the classic 80 × 24, at [`fit::FALLBACK_CELL`].
const FALLBACK_SIZE: WindowSize = WindowSize { cols: 80, rows: 24, xpixel: 0, ypixel: 0 };

/// The room a list's documents are laid out for, in cells: a fixed portrait page, as tiles are
/// square and a landscape page the window's shape would be a strip of small text in one. They
/// are previews, and keep it; a document gone into is laid out for the window. Printing with no
/// terminal lays out for it too.
const PREVIEW: (u16, u16) = (60, 40);

/// The cells pages go into in a window `size`, on `output`, with `cell` the cell size the terminal
/// or tmux reported where the tty reports no pixels: what the pager's draw lays its grid out in,
/// what printing lays its rows out in, and the room a document is laid out for ([`room`]), all from
/// here, so that what is laid out and what is shown agree. The last row stays free, for the status
/// line or the shell prompt.
fn area(size: WindowSize, cell: Option<Cell>, output: Output) -> Area {
    let cell = Cell::from_window(size.cols, size.rows, size.xpixel, size.ypixel).or(cell).unwrap_or(fit::FALLBACK_CELL);
    let cell = output.fitting(cell);
    let rows = size.rows.saturating_sub(1).max(1);
    let (cols, max_rows) = output.limits(size.cols);
    Area { cols, rows, cell, max_rows }
}

/// The rooms files are laid out for as they open, before the terminal is asked anything: for a
/// file shown alone, the window `size` the tty says, with `told` the cell tmux reports inside tmux,
/// on the output `protocol` and `inside_tmux` promise (text cells asked for by name take a
/// sampling cell; inside tmux, placeholders bound the columns); without a terminal, the preview's.
/// And for a list's documents, the preview's ([`PREVIEW`]), at the cell the first takes. A file alone
/// is laid out in `per_row` columns, as many as the grid draws in its room; a list's, at `auto`.
fn first_rooms(size: Option<WindowSize>, told: Option<Cell>, protocol: Protocol, inside_tmux: bool, per_row: Option<u16>) -> (Room, Room) {
    // Only the output's kind matters to the cells: text cells sample, tmux's placeholders bound.
    let output = match protocol {
        Protocol::Text(glyphs) => Output::Text(Style { glyphs, colours: Colours::None, ground: Ground::Dark }),
        _ if inside_tmux => Output::Tmux(IdColor::Indexed),
        _ => Output::Direct,
    };
    let area = area(size.unwrap_or(FALLBACK_SIZE), told, output);
    let preview = preview_room(area.cell);
    let first = if size.is_some() { room(area) } else { preview };
    let per_row = per_row.map(|n| n.clamp(1, fit::max_per_row(first.cols)));
    (Room { per_row, ..first }, preview)
}

/// How many pages to a row `zoom` lays a document out in, laid out for its room: `None` at `auto`, one
/// at the width (a reflowed page is never wider than the window).
fn columns(zoom: Zoom) -> Option<u16> {
    match zoom {
        // A list's alone, never a document's.
        Zoom::Auto | Zoom::Tiles(_) => None,
        Zoom::Width => Some(1),
        Zoom::PerRow(n) => Some(n),
    }
}

/// Whether `source` is laid out for the room it is shown in: it has one of `settings` that lays it out
/// again ([`crate::source::Effect::Relayout`]), and says it was laid out for a room
/// ([`Source::laid_at`]), which a presentation's steps aren't.
fn reflows(settings: &[&'static Setting], source: &dyn Source) -> bool {
    let has = source.settings();
    settings.iter().any(|setting| setting.effect == crate::source::Effect::Relayout && has.contains(&setting.name)) && source.laid_at().1.is_some()
}

/// `area` as a room a document is laid out for: its cells, and the gap between two pages side by
/// side.
fn room(area: Area) -> Room {
    Room { cols: area.cols, rows: area.rows, cell_w: area.cell.w, cell_h: area.cell.h, gap: fit::GAP, per_row: None }
}

/// The room a list's documents are laid out for ([`PREVIEW`]), at `cell`, the cell the run started
/// with.
fn preview_room(cell: Cell) -> Room {
    Room { cols: PREVIEW.0, rows: PREVIEW.1, cell_w: cell.w, cell_h: cell.h, gap: fit::GAP, per_row: None }
}

/// How long the terminal gets to answer a query (support, cell size). Terminals answer within
/// milliseconds, so this only matters for one that never does.
const QUERY_TIMEOUT: Duration = Duration::from_millis(500);

const NOT_A_TERMINAL: &str = "stdout is not a terminal (--protocol kitty sends the escape codes anyway; blocks or ascii write text)";
const UNSUPPORTED: &str = "this terminal doesn't show images through the kitty graphics protocol (kitty, Ghostty and WezTerm do)";
/// What is done about it, after why, and how not to be told again.
const TEXT_INSTEAD: &str = "drawing text cells instead (--protocol blocks asks for them, without this warning)";
/// As much as fits on the pager's status line, in an 80-column window.
const TEXT_INSTEAD_SHORT: &str = "no graphics protocol: drawing text cells";

/// While the pager owns the screen, panic messages aren't printed over it (see [`run`]).
static QUIET: AtomicBool = AtomicBool::new(false);

/// What to draw with: the graphics protocol, found out by asking or taken on trust, or text cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Auto,
    Kitty,
    Text(Glyphs),
}

impl Protocol {
    /// From the value of `--protocol`, one of those its option names; `auto` for any other.
    fn named(name: &str) -> Self {
        match name {
            "kitty" => Self::Kitty,
            "blocks" => Self::Text(Glyphs::Blocks),
            "ascii" => Self::Text(Glyphs::Ascii),
            _ => Self::Auto,
        }
    }
}

/// How pages reach the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Output {
    /// Shown at the cursor.
    Direct,
    /// Through tmux's passthrough, and drawn by placeholder cells whose colour names the image.
    Tmux(IdColor),
    /// No images: characters and their colours, which any terminal shows and tmux keeps.
    Text(Style),
}

impl Output {
    /// The most columns and rows a page may cover in a window `cols` wide: placeholders number
    /// at most [`kitty::MAX_CELLS`] of either.
    fn limits(self, cols: u16) -> (u16, u16) {
        match self {
            Self::Direct | Self::Text(_) => (cols, u16::MAX),
            Self::Tmux(_) => (cols.min(kitty::MAX_CELLS), kitty::MAX_CELLS),
        }
    }

    /// How an escape code reaches the terminal. Text cells don't ask tmux to pass anything on, so
    /// what else goes out with them (asking about the clipboard) takes no passthrough either.
    fn wrap(self) -> Wrap {
        match self {
            Self::Direct | Self::Text(_) => Wrap::None,
            Self::Tmux(_) => Wrap::Tmux,
        }
    }

    /// The cell pages are fitted with, on a terminal whose cells are `cell`: text cells render
    /// only what they can show ([`cells::sampling_cell`]).
    fn fitting(self, cell: Cell) -> Cell {
        match self {
            Self::Direct | Self::Tmux(_) => cell,
            Self::Text(_) => cells::sampling_cell(cell),
        }
    }

    /// What `layout` renders at for a page of `size`. A picture's own filter is smooth, and its
    /// pixels are all there is, so only a page with no natural size oversamples for text cells.
    fn rendering(self, layout: Layout, size: Size) -> Layout {
        match self {
            Self::Text(_) if !size.natural => fit::oversampled(layout, size, cells::OVERSAMPLE),
            _ => layout,
        }
    }

    /// The image ids this output can draw with: any outside tmux, as many as placeholder colours
    /// can name inside it.
    fn ids(self) -> IdColor {
        match self {
            Self::Direct | Self::Text(_) => IdColor::Rgb,
            Self::Tmux(colour) => colour,
        }
    }
}

/// Whether pages are paged through or printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paging {
    /// The pager when there is more than a page to show, or a page that stands in for its file
    /// ([`Source::stands_in`]) and asks for a key, on a terminal it can read keys from; otherwise
    /// printed, as `less -F` does when the text fits.
    Auto,
    /// `--pager`: always the pager, even for one page.
    Always,
    /// `--no-pager`: always printed.
    Never,
}

impl Paging {
    fn from_flags(pager: bool, no_pager: bool) -> Result<Self, String> {
        match (pager, no_pager) {
            (true, true) => Err("give --pager or --no-pager, not both".into()),
            (true, false) => Ok(Self::Always),
            (false, true) => Ok(Self::Never),
            (false, false) => Ok(Self::Auto),
        }
    }

    /// Whether `pages` pages are paged through, `stands_in` being whether they are a page shown in
    /// place of a file, whose keys only the pager reads, and `interactive` whether stdout is a
    /// terminal and keys can be read from one.
    fn pages(self, pages: usize, stands_in: bool, interactive: bool) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Auto => interactive && (pages > 1 || stands_in),
        }
    }
}

/// How hard pages are compressed on their way to the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Compression {
    /// `small` over SSH. On this machine, `fast`, and the pager hands pages over through
    /// temporary files when the terminal takes them (`files.rs`).
    Auto,
    /// Least CPU: for a terminal on the same machine, where encoding is most of a page's cost.
    Fast,
    /// Fewest bytes: for a terminal across a network, where the bytes are.
    Small,
}

impl Compression {
    /// From the value of `--compression`, one of those its option names; `auto` for any other.
    fn named(name: &str) -> Self {
        match name {
            "fast" => Self::Fast,
            "small" => Self::Small,
            _ => Self::Auto,
        }
    }

    /// The PNG effort, and whether the pager may try temporary files, asking `over_ssh` only
    /// when it matters. A compression asked for by name means PNGs in the stream.
    fn choose(self, over_ssh: impl FnOnce() -> bool) -> (PngEffort, bool) {
        match self {
            Self::Fast => (PngEffort::Fast, false),
            Self::Small => (PngEffort::Small, false),
            Self::Auto if over_ssh() => (PngEffort::Small, false),
            Self::Auto => (PngEffort::Fast, true),
        }
    }
}

/// Whether the terminal is at the other end of an SSH connection, so the bytes `clv` sends
/// cross a network. Inside tmux, the session knows how its client attached (`tmux_says`); the
/// pane's own environment may date from another attach.
fn over_ssh(env_ssh: bool, tmux_says: Option<bool>) -> bool {
    tmux_says.unwrap_or(env_ssh)
}

/// Whether this process's environment comes from an SSH login.
fn env_ssh() -> bool {
    ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"].iter().any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}

/// The terminal `clv` draws on.
struct Terminal {
    output: Output,
    /// The cell size tmux or the terminal reports, for a tty that reports no pixel size.
    cell: Option<Cell>,
    /// How hard pages are compressed for it.
    effort: PngEffort,
    /// Whether the pager may hand pages over through temporary files: the terminal may be on
    /// this machine.
    files: bool,
    /// Whether the terminal runs on this machine, not over SSH: the system's clipboard is the
    /// reader's then.
    local: bool,
    /// What the settings start at.
    values: Values,
    /// The colour of dark paper, when pages are on it or turned to it.
    dark: [u8; 3],
}

/// The colour of dark paper where a terminal doesn't say one, or its own is light: a dark grey like
/// many terminals', with room below it for what is darker.
const DARK_PAPER: [u8; 3] = [0x1E, 0x1E, 0x1E];

/// The settings `backends` declare ([`Backend::settings`]), each once, as the first to declare it
/// does, and no more than [`Values`] holds.
pub(super) fn settings(backends: &[&dyn Backend]) -> Vec<&'static Setting> {
    let mut settings: Vec<&'static Setting> = Vec::new();
    for setting in backends.iter().flat_map(|backend| backend.settings()) {
        if !settings.iter().any(|known| known.name == setting.name) {
            settings.push(setting);
        }
    }
    settings.truncate(crate::source::MAX_SETTINGS);
    settings
}

/// The formats whose files have each setting `backends` declare, by the setting's name: the names of
/// the formats that list it ([`crate::source::Format::settings`]), in the backends' order, each once.
/// All the viewer knows of which files have a setting before one is shown, and all it says of them
/// ([`together`], [`some_do`]). A setting no format lists isn't in it.
pub(super) fn having(backends: &[&dyn Backend]) -> Vec<(&'static str, Vec<&'static str>)> {
    let mut having: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
    for format in backends.iter().flat_map(|backend| backend.formats()) {
        for &setting in format.settings {
            match having.iter_mut().find(|(name, _)| *name == setting) {
                Some((_, formats)) if formats.contains(&format.name) => {}
                Some((_, formats)) => formats.push(format.name),
                None => having.push((setting, vec![format.name])),
            }
        }
    }
    having
}

/// `names` said shortly: the first two, and that there are others, `a`, `a and b`, `a, b and
/// others`; nothing for none. The status line has room for no more as formats come to share a
/// setting, nor has a line of `?`.
pub(super) fn shortly(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [one, two] => format!("{one} and {two}"),
        [one, two, ..] => format!("{one}, {two} and others"),
    }
}

/// `names`, said shortly ([`shortly`]), as those that do what another doesn't: `a does`, `a and b
/// do`, `a, b and others do`; nothing for none.
pub(super) fn some_do(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [_] => format!("{} does", shortly(names)),
        _ => format!("{} do", shortly(names)),
    }
}

/// Where a setting starts: a value, or by the terminal's background.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    Is(Value),
    Auto,
}

/// The catalog of this build's options: the viewer's, then those `backends` declare, each
/// backend's own and its settings' ([`Catalog`]). Everything that reads an option reads it against
/// this: the command line, `--help` and a setting's start.
fn catalog(backends: &[&dyn Backend]) -> Catalog {
    let mut catalog = Catalog::of(OPTIONS);
    for backend in backends {
        catalog.declare(backend.name(), backend.options(), backend.settings());
        if let Some(table) = backend.table() {
            catalog.declare_table(table, backend.template());
        }
    }
    catalog
}

/// Each of `backends` that reads a table of the config ([`Backend::table`]) handed that table, as
/// `config` has it (or none), and `options`: what is wrong in the table is the error, with the file
/// and the line.
fn configure(backends: &[&dyn Backend], config: &config::Config, options: &Parsed<'_>) -> Result<(), String> {
    for backend in backends {
        let Some(name) = backend.table() else { continue };
        let table = config.tables.iter().find(|(table, _)| *table == name).map(|(_, table)| table);
        backend.configure(table, options).map_err(|(line, why)| match line {
            0 => why,
            line => config.wrong(line, &why),
        })?;
    }
    Ok(())
}

/// What is wrong with the options this build declares, the viewer's and those of `backends`, for a
/// build's own tests: a name that is no `--name`, a value that `--help` writes for a flag (or none
/// for an option that takes one), an option that takes nothing at all, and a setting's option
/// whose backend wrote another shape than the setting's.
#[cfg(test)]
pub(crate) fn wrong_options(backends: &[&dyn Backend]) -> Vec<String> {
    let mut wrong = Vec::new();
    for entry in catalog(backends).entries() {
        let name = entry.spec.name;
        if name.strip_prefix("--").is_none_or(|rest| rest.is_empty() || rest.starts_with('-')) {
            wrong.push(format!("{name}: an option is called --name"));
        }
        if entry.spec.value.is_none() != entry.is_flag() {
            wrong.push(format!("{name}: the value --help writes and its shape disagree"));
        }
        if matches!(entry.spec.shape, Shape::Value { .. } | Shape::Setting) && entry.named().is_empty() && entry.numbers().is_none() {
            wrong.push(format!("{name}: it takes a value, and no value at all"));
        }
        if let By::Setting(setting, backend) = entry.by
            && setting.option.shape != Shape::Setting
        {
            wrong.push(format!("{backend}: {name} is a setting's option, and says another shape"));
        }
    }
    wrong
}

/// Which config the command line asks for: its own file, none, or the reader's own.
fn which<'a>(options: &Parsed<'a>) -> Result<config::Which<'a>, String> {
    match (options.value(CONFIG), options.has(NO_CONFIG)) {
        (Some(_), true) => Err(format!("give {CONFIG} or {NO_CONFIG}, not both")),
        (Some(file), false) => Ok(config::Which::File(file)),
        (None, true) => Ok(config::Which::None),
        (None, false) => Ok(config::Which::Own),
    }
}

/// What the options ask for, each value read against the catalog: all that a run checks of its
/// options before it opens a file.
#[derive(Debug)]
struct Asked {
    /// A file's pages' zoom, and a list's tiles' ([`tiles_given`]).
    zoom: Zoom,
    tiles: Zoom,
    protocol: Protocol,
    compression: Compression,
    /// Whether the keys that turn pages go on into a list's next file at a file's end
    /// (`--at-file-end next`), or stay (`stay`).
    next_at_end: bool,
    /// Where each setting starts.
    starts: Vec<(&'static Setting, Start)>,
    /// The pages `--pages` picks, if given.
    pages: Option<Vec<usize>>,
    paging: Paging,
}

/// What `options` ask for, read against `catalog`. A value that an option doesn't take is the
/// error, and so are `--pager` and `--no-pager` together. A run and `--print-config` both check
/// their options through this, so the two refuse the same things with the same words.
fn asked(options: &Parsed<'_>, catalog: &Catalog, settings: &[&'static Setting]) -> Result<Asked, String> {
    let named = |name| given(options, catalog, name).map(|given| if let Some(Arg::Named(named)) = given { named } else { AUTO });
    let zoom = zoom_given(options, catalog)?;
    let tiles = tiles_given(options, catalog, zoom)?;
    let (protocol, compression) = (Protocol::named(named(PROTOCOL)?), Compression::named(named(COMPRESSION)?));
    let next_at_end = named(AT_FILE_END)? != STAY;
    let starts = starts(settings, options, catalog)?;
    let pages = match given(options, catalog, "--pages")? {
        Some(Arg::Pages(pages)) => Some(pages),
        _ => None,
    };
    let paging = Paging::from_flags(options.has(PAGER), options.has(NO_PAGER))?;
    Ok(Asked { zoom, tiles, protocol, compression, next_at_end, starts, pages, paging })
}

/// The width that wins over a count to a row, and the width that yields to one, of what `asked`.
///
/// A width in numbers and a count to a row disagree on a document laid out for its room. Both
/// typed, the width wins, with a warning. One typed and the other from the config, the typed one
/// wins. Both from the config, the width wins there, and the count holds for the other files.
/// With `--pages`, a document is laid out as it is opened and the count is the zoom alone.
///
/// So the first is the width given in numbers, unless it is the config's and a count was typed:
/// then it is the second, the width that is not in effect, and there is no first.
type Width = Option<(&'static Setting, Start)>;
fn widths(asked: &Asked, options: &Parsed<'_>) -> (Width, Width) {
    let numbered = |(setting, start): &&(&'static Setting, Start)| {
        setting.sets_width && options.has(setting.option.name) && matches!(start, Start::Is(Value::Number(_)))
    };
    let width = asked.starts.iter().find(numbered).copied();
    let counted = asked.zoom != Zoom::Auto && !options.by_config(PER_ROW);
    let yields = width.filter(|(setting, _)| options.by_config(setting.option.name) && counted && asked.pages.is_none());
    (width.filter(|_| yields.is_none()), yields)
}

/// `--print-config`: prints the config in effect, from `config`, the files it imports and the
/// command line, as a config that clv takes. So the options are checked first, as a run checks them
/// ([`asked`]), and every other option that a config may set with them: what a run refuses is
/// refused here, and nothing is printed. A width of the config that a count typed wins over is not
/// in effect ([`widths`]), and is printed as not set; where a file imported sets one in numbers,
/// which would come back in, as the default below the `import` line. It takes no file.
fn print_config(
    options: &Parsed<'_>,
    config: &config::Config,
    catalog: &Catalog,
    settings: &[&'static Setting],
    keymaps: &commands::Keymaps,
) -> Result<(), CliError> {
    asks_alone(options, PRINT_CONFIG)?;
    // A file saved to that nothing reads: said, since a reader may think the config reads it.
    if let Some(autosave) = config.autosave.as_ref().filter(|autosave| autosave.imported.is_none()) {
        note(&format!("warning: {}: clv saves the settings changed in the pager there, but the config does not import it", autosave.shown));
    }
    let asked = asked(options, catalog, settings)?;
    for entry in catalog.options().filter(|entry| entry.spec.config == Settable::Yes) {
        given(options, catalog, entry.spec.name)?;
    }
    let (_, yields) = widths(&asked, options);
    let default = yields.map(|(setting, _)| match setting.default {
        Value::Named(named) => named.to_owned(),
        Value::Number(number) => number.to_string(),
    });
    let in_effect = match (yields, &default) {
        (Some((setting, _)), Some(default)) => {
            let name = setting.option.name;
            let mut without = options.without_config(name);
            let numbered = |set: &config::Set| set.value.as_deref().is_some_and(|value| value.parse::<u32>().is_ok());
            if config.options.iter().any(|set| set.name == name && matches!(set.from, config::From::Imported(_)) && numbered(set)) {
                without.type_in(name, Some(default));
            }
            without
        }
        _ => options.clone(),
    };
    let written = config::written(catalog, &in_effect, config, settings, keymaps);
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(printable_lines(&written).as_bytes()).and_then(|()| stdout.flush()).map_err(CliError::Stdout)
}

/// `--generate-config`: writes the template of a config where clv reads one (the file `--config`
/// names, or the reader's own), and prints the path it wrote, whole. It takes no file, and never writes
/// over a config.
///
/// Where a config is there, it reads it as a run does, so it refuses what a run refuses, and writes
/// the config's own lines in the template beside it ([`config::merge`]): not the command line's, nor
/// what the files it imports set. It prints the path of the file to look at, whole: the one it
/// wrote, or the config where the config is the template already.
fn generate(options: &Parsed<'_>, catalog: &Catalog, settings: &[&'static Setting], backends: &[&dyn Backend]) -> Result<(), CliError> {
    asks_alone(options, GENERATE_CONFIG)?;
    let path = config::place(which(options)?).ok_or("no place for a config: HOME is not set (--config FILE names one)")?;
    let template = config::written(catalog, &Parsed::default(), &config::Config::default(), settings, &commands::Keymaps::new(settings));
    let print = |path: &std::path::Path| crate::stdout_line(format_args!("{}", printable(&config::whole(path).display().to_string())));
    if config::generate(&path, &template)? {
        return print(&path);
    }
    // A config is there: read and checked as a run reads it, with what it imports.
    let config = config::Config::read_from(&path, catalog)?;
    for warning in &config.warnings {
        note(&format!("warning: {warning}"));
    }
    let read = configured(Parsed::default(), &config)?;
    configure(backends, &config, &read)?;
    asked(&read, catalog, settings)?;
    for entry in catalog.options().filter(|entry| entry.spec.config == Settable::Yes) {
        given(&read, catalog, entry.spec.name)?;
    }
    let keymaps = commands::Keymaps::bound(settings, &config.keys).map_err(|(line, why)| config.wrong(line, &why))?;
    let own = config.own();
    let text = config::written(catalog, &configured(Parsed::default(), &own)?, &own, settings, &keymaps);
    let (old, name) = (config::named(&path), crate::NAME);
    match config::merge(&path, &config, &text)? {
        config::Merged::Same => {
            note(&format!("{name}: {old} is this release's template already, with its settings: nothing written"));
            print(&path)
        }
        config::Merged::There(new) => {
            note(&format!("{name}: {} is there already, with {old}'s settings in this release's template", config::named(&new)));
            print(&new)
        }
        config::Merged::Written(new) => {
            let new_named = config::named(&new);
            note(&format!("{name}: {old} is there already: its settings are in this release's template in {new_named}"));
            // A command for the two files only where it names them as they are.
            match (config::for_a_shell(&path), config::for_a_shell(&new)) {
                (Some(old), Some(new)) => note(&format!("{name}: compare the two, then move the new file over the config: diff {old} {new}")),
                _ => note(&format!("{name}: compare the two, then move the new file over the config")),
            }
            print(&new)
        }
    }
}

/// `--which`: says, for each file given, each backend's claim on it and what the claim rests on,
/// the one chosen first and marked, then the rest from the strongest
/// ([`crate::source::which`]). It lays nothing out and runs no external tool: it reads a file's
/// first bytes, and of a compressed file the first bytes of what it unpacks to, which it says
/// too. A directory is said as one. A file that can't be read stops it, after what it said of the
/// files before.
fn say_which(options: &Parsed<'_>, backends: &[&'static dyn Backend]) -> Result<(), CliError> {
    let mut lines = Vec::new();
    let mut failed = None;
    for path in file_args(options)? {
        if std::fs::metadata(path).is_ok_and(|meta| meta.is_dir()) {
            lines.extend([printable(path), "  a directory: its files are shown as a list".to_owned()]);
            continue;
        }
        match crate::source::which(path, backends) {
            Ok(which) => {
                lines.push(printable(path));
                claimed(&which, 2, &mut lines);
            }
            Err(why) => {
                failed = Some(why);
                break;
            }
        }
    }
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()).map_err(CliError::Stdout)?;
    failed.map_or(Ok(()), |why| Err(why.into()))
}

/// What `--which` says of the claims on a file, onto `lines`, each `indent` spaces in and made
/// printable: a line for each claim, its format, then what it rests on, the rung and in brackets
/// what the backend found and the extension; the one chosen first, marked, then the rest from the
/// strongest, those on one rung in the backends' order. Then, of a file that its backend unwraps,
/// the claims on what it wraps, two spaces further in.
fn claimed(which: &crate::source::Which, indent: usize, lines: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    if which.claims.is_empty() {
        lines.push(format!("{pad}no backend claims it"));
        return;
    }
    let rests = |claim: &crate::source::Claim| {
        let name = claim.name.map(|name| format!(".{name}"));
        let found: Vec<&str> = [Some(claim.found).filter(|found| !found.is_empty()), name.as_deref()].into_iter().flatten().collect();
        match found.is_empty() {
            true => claim.basis.says().to_owned(),
            false => format!("{} ({})", claim.basis.says(), found.join(", ")),
        }
    };
    let mut order: Vec<usize> = (0..which.claims.len()).collect();
    // A stable sort: the one chosen, then the strongest, each rung in the order asked.
    order.sort_by_key(|at| (which.chosen != Some(*at), which.claims.get(*at).map(|claim| std::cmp::Reverse(claim.basis))));
    let rows: Vec<(bool, String, String)> = order
        .iter()
        .filter_map(|at| which.claims.get(*at).map(|claim| (which.chosen == Some(*at), printable(claim.format), printable(&rests(claim)))))
        .collect();
    let widest = |cell: fn(&(bool, String, String)) -> &String| rows.iter().map(|row| cell(row).chars().count()).max().unwrap_or(0);
    let (formats, rested) = (widest(|row| &row.1), widest(|row| &row.2));
    for (chosen, format, rests) in &rows {
        lines.push(match chosen {
            true => format!("{pad}{format:<formats$}   {rests:<rested$}   chosen"),
            false => format!("{pad}{format:<formats$}   {rests}"),
        });
    }
    match &which.wraps {
        Some(Ok(wrapped)) => {
            lines.push(format!("{pad}unpacked:"));
            claimed(wrapped, indent.saturating_add(2), lines);
        }
        Some(Err(why)) => lines.push(format!("{pad}unpacked: {}", printable(why))),
        None => {}
    }
}

/// Refuses a file, or the other of `--generate-config` and `--print-config`, given with `asked`:
/// each is the whole of a run.
fn asks_alone(options: &Parsed<'_>, asked: &str) -> Result<(), String> {
    if options.has(GENERATE_CONFIG) && options.has(PRINT_CONFIG) {
        return Err(format!("give {GENERATE_CONFIG} or {PRINT_CONFIG}, not both"));
    }
    match options.operands.first() {
        Some(_) => Err(format!("{asked} takes no file")),
        None => Ok(()),
    }
}

/// `options`, the command line's, and then those `config` sets, in the order it read them: an
/// option on the command line wins over the same option in the config, and of the config's, the one
/// read later wins. `--pager` and `--no-pager` are one option for this. Either on the command line
/// wins over both in the config. Of the two, the one read later wins, so when both end up `true`,
/// the other is left out. One file that sets both to `true` is refused, with its line.
fn configured<'a>(mut options: Parsed<'a>, config: &'a config::Config) -> Result<Parsed<'a>, String> {
    let paging = |name: &str| name == PAGER || name == NO_PAGER;
    let on: Vec<&config::Set> = config.options.iter().filter(|set| paging(set.name) && set.on).collect();
    for (at, second) in on.iter().enumerate() {
        if on.iter().take(at).any(|first| first.name != second.name && config::Config::one_file(first, second)) {
            return Err(config.wrong_with(second, "pager and no-pager are both true: set one of them"));
        }
    }
    let last = |name: &str| config.options.iter().rposition(|set| set.name == name);
    let ends_on = |name: &str| last(name).and_then(|at| config.options.get(at)).is_some_and(|set| set.on);
    let left_out = match (ends_on(PAGER), ends_on(NO_PAGER)) {
        (true, true) if last(PAGER) < last(NO_PAGER) => Some(PAGER),
        (true, true) => Some(NO_PAGER),
        _ => None,
    };
    let typed_paging = options.has(PAGER) || options.has(NO_PAGER);
    for set in &config.options {
        if !(paging(set.name) && (typed_paging || left_out == Some(set.name))) {
            options.configure(set.name, set.value.as_deref(), set.on);
        }
    }
    Ok(options)
}

/// What the pager's run saves to the autosave file of `config`: each of `saved` against its base,
/// the value that the config gives without the autosave file and without the command line, its
/// other imports and the defaults counted, and `auto` by this run's `background`. A value at its
/// base is removed from the file, any other written. What something read after the autosave file
/// sets is not saved, since it could never take effect: the config below the `import` line, or a
/// file later in the array; for the list's zoom, `per-row` there too.
fn changes(
    saved: &pager::Saved,
    config: &config::Config,
    catalog: &Catalog,
    declared: &[&'static Setting],
    background: Option<[u8; 3]>,
) -> Result<Vec<(&'static str, autosave::Change)>, String> {
    use autosave::Change;
    let without = config.without_autosave();
    let base = configured(Parsed::default(), &without)?;
    let asked = asked(&base, catalog, declared)?;
    let (values, _) = starting(&asked.starts, background);
    let mut changes = Vec::new();
    let mut change = |option: &'static str, at_base: bool, written: String| {
        let key = option.trim_start_matches('-');
        changes.push((key, if at_base { Change::Remove } else { Change::Write(written) }));
    };
    for (name, value) in &saved.settings {
        let Some(setting) = declared.iter().find(|setting| setting.name == *name) else { continue };
        let (option, Some(entry)) = (setting.option.name, catalog.entry(setting.option.name)) else { continue };
        if config.read_after_autosave(&[option]) {
            continue;
        }
        let text = match value {
            Value::Named(named) => (*named).to_owned(),
            Value::Number(number) => number.to_string(),
        };
        change(option, values.get(name).unwrap_or(setting.default) == *value, config::value_written(entry, &text));
    }
    if let Some(zoom) = saved.tiles
        && !config.read_after_autosave(&[TILE_WIDTH, PER_ROW])
    {
        let written = match zoom {
            Zoom::Tiles(width) => width.to_string(),
            _ => format!("\"{AUTO}\""),
        };
        change(TILE_WIDTH, zoom == asked.tiles, written);
    }
    if let Some(on) = saved.auto_reload
        && !config.read_after_autosave(&[AUTO_RELOAD])
    {
        change(AUTO_RELOAD, on == base.has(AUTO_RELOAD), on.to_string());
    }
    // What `A` allowed, added to what the config allows with the autosave file: removed where that
    // is what the config allows without it.
    let full = configured(Parsed::default(), config)?;
    let mut options: Vec<&'static str> = saved.allowed.iter().map(|(option, _)| *option).collect();
    options.sort_unstable();
    options.dedup();
    for option in options {
        let Some(entry) = catalog.entry(option).filter(|_| !config.read_after_autosave(&[option])) else { continue };
        let names = |parsed: &Parsed<'_>| parsed.value(option).and_then(|value| crate::args::names(value).ok()).unwrap_or_default();
        let (at_base, mut now) = (names(&base), names(&full));
        for (_, name) in saved.allowed.iter().filter(|(of, _)| *of == option) {
            if !now.contains(name) {
                now.push(name.clone());
            }
        }
        let same = now.len() == at_base.len() && now.iter().all(|name| at_base.contains(name));
        change(option, same, config::value_written(entry, &now.join(",")));
    }
    Ok(changes)
}

/// What is wrong with the template of a config in a build of `backends`, for a build's own tests.
/// The template must set nothing as written. With the `# ` taken from every line that sets
/// something, clv must take it, and it must give the same options and the same keymaps as no
/// config: the keymaps in the order of their keys and in which keys `?` lists, too.
#[cfg(test)]
pub(crate) fn wrong_template(backends: &[&dyn Backend]) -> Vec<String> {
    let (catalog, settings) = (catalog(backends), settings(backends));
    let defaults = commands::Keymaps::new(&settings);
    let template = config::written(&catalog, &Parsed::default(), &config::Config::default(), &settings, &defaults);
    let mut wrong: Vec<String> = Vec::new();
    // A line is an explanation (`##`), or an example commented out (`# `), or empty, or one of the
    // three that start the tables of the keys, which set nothing by themselves.
    let tables = ["[keys]", "[keys.pages]", "[keys.list]"];
    let plain = |line: &&str| !(line.is_empty() || line.starts_with("##") || line.starts_with("# ") || tables.contains(line));
    wrong.extend(template.lines().filter(plain).map(|line| format!("neither help nor commented out: {line}")));
    for table in tables {
        if template.lines().filter(|line| *line == table).count() != 1 {
            wrong.push(format!("{table} is not there once"));
        }
    }
    // The options end where the first table does: a backend's examples, or the keys'.
    let tabled = |line: &&str| line.starts_with('[') || line.starts_with("# [");
    let options_end = template.lines().position(|line| tabled(&line)).unwrap_or(usize::MAX);
    let options: Vec<&str> = template.lines().take(options_end).collect();
    // Each option that a config may set, once, and nothing else of the catalog.
    for entry in catalog.options() {
        let lines = options.iter().filter(|line| line.starts_with(&format!("# {} = ", entry.spec.key()))).count();
        if lines != usize::from(entry.spec.config == Settable::Yes) {
            wrong.push(format!("{} has {lines} lines", entry.spec.key()));
        }
    }
    let uncommented: String = template.lines().map(|line| format!("{}\n", line.strip_prefix("# ").unwrap_or(line))).collect();
    // Only a setting's line loses its `# `: an explanation, a rule of `#` among them, is as it was.
    let explained = |text: &str| text.lines().filter(|line| line.starts_with("##")).map(str::to_owned).collect::<Vec<_>>();
    if explained(&uncommented) != explained(&template) {
        wrong.push("a line of explanation changed with the settings' lines".into());
    }
    let config = match config::Config::parse(&uncommented, &catalog) {
        Ok(config) => config,
        Err(why) => return [wrong, vec![format!("the template, uncommented, is refused: {why:?}")]].concat(),
    };
    // The two lines of the autosave file, uncommented, say their defaults: as if left out.
    let default = config::AUTOSAVE_FILE.to_owned();
    if !matches!(&config.autosave_to, Some(config::AutosaveTo::Path(path, _)) if *path == default) {
        wrong.push(format!("autosave-to, uncommented, is {:?}", config.autosave_to));
    }
    if config.import.as_ref().map(|import| &import.paths) != Some(&vec![default]) {
        wrong.push(format!("import, uncommented, is {:?}", config.import));
    }
    // And they are the last lines of the options, `autosave-to` first.
    let at = |prefix: &str| template.lines().position(|line| line.starts_with(prefix));
    let keys = template.lines().position(|line| line == "## Keys").unwrap_or(usize::MAX);
    let last = template
        .lines()
        .enumerate()
        .filter(|(at, line)| *at < keys.min(options_end) && line.starts_with("# ") && line.contains(" = "))
        .map(|(at, _)| at)
        .max();
    let (autosave, import) = (at("# autosave-to = "), at("# import = "));
    if !(autosave.is_some() && autosave < import && import == last) {
        wrong.push(format!("the two lines are not the last of the options: {autosave:?} {import:?} {last:?}"));
    }
    // The options: what they resolve to, read as `view` reads them.
    let resolved = |options: &Parsed<'_>| -> Result<String, String> {
        let Asked { zoom, tiles, protocol, compression, next_at_end, starts, pages, paging } = asked(options, &catalog, &settings)?;
        let starts: Vec<(&str, Start)> = starts.into_iter().map(|(setting, start)| (setting.name, start)).collect();
        Ok(format!("{:?}", (zoom, tiles, protocol, compression, next_at_end, starts, pages, paging, options.has("--recurse"))))
    };
    let none = Parsed::default();
    match configured(Parsed::default(), &config) {
        Ok(set) if resolved(&set) == resolved(&none) => {}
        Ok(set) => wrong.push(format!("the options differ: {:?}, not {:?}", resolved(&set), resolved(&none))),
        Err(why) => wrong.push(format!("the options are refused: {why}")),
    }
    // Every default binding that a config can write is in it, so the keymaps come out the same.
    match commands::Keymaps::bound(&settings, &config.keys) {
        Ok(keymaps) if keymaps == defaults => {}
        Ok(_) => wrong.push("the keymaps differ".into()),
        Err(why) => wrong.push(format!("the keys are refused: {why:?}")),
    }
    // Each of them once: under `[keys]` where both keymaps bind the key alike, or under its keymap's.
    for (mode, key, command) in commands::writable(&defaults) {
        let written = |binding: &&commands::Binding| binding.key == key && binding.command == command && binding.mode.is_none_or(|only| only == mode);
        let lines = config.keys.iter().filter(written).count();
        if lines != 1 {
            wrong.push(format!("{key} = {command} is written {lines} times for {mode:?}"));
        }
    }
    for binding in &config.keys {
        let twice = config.keys.iter().filter(|other| other.key == binding.key && (other.mode.is_none() != binding.mode.is_none())).count();
        if twice > 0 {
            wrong.push(format!("{} is under [keys] and under a keymap's table", binding.key));
        }
    }
    wrong
}

/// The value option `name` was given, if it was, read against `catalog` by the one parser of
/// values ([`crate::args::Entry::read`]). A value the option doesn't take is the error, which names
/// the option as the reader gave it.
fn given<'a>(options: &Parsed<'a>, catalog: &Catalog, name: &'static str) -> Result<Option<Arg<'a>>, String> {
    let (Some(value), Some(entry)) = (options.value(name), catalog.entry(name)) else { return Ok(None) };
    // The value is the reader's own text, said back made safe for the terminal.
    entry.read(value).map(Some).map_err(|why| printable(&format!("{}: {why}", options.typed(name, catalog))))
}

/// How many pages to a row `--per-row` asks for: `auto` where it isn't given.
fn zoom_given(options: &Parsed<'_>, catalog: &Catalog) -> Result<Zoom, String> {
    Ok(match given(options, catalog, PER_ROW)? {
        Some(Arg::Named(WIDTH)) => Zoom::Width,
        Some(Arg::Number(n)) => Zoom::PerRow(u16::try_from(n).unwrap_or(fit::MAX_PER_ROW)),
        _ => Zoom::Auto,
    })
}

/// Whether option `name` was typed, on the command line: not only from the config.
fn on_command_line(options: &Parsed<'_>, name: &str) -> bool {
    options.has(name) && !options.by_config(name)
}

/// How a list's tiles are zoomed, where `zoom` is what `--per-row` asks: by `--tile-width` or by
/// `--per-row`, whichever wins. Typed, `--tile-width` wins over a `--per-row` typed too, since the
/// command line has no order to go by. Otherwise the one typed, or else the config's that is set
/// later ([`Parsed::first_of`]). `auto` where neither is given.
fn tiles_given(options: &Parsed<'_>, catalog: &Catalog, zoom: Zoom) -> Result<Zoom, String> {
    // Read whether or not it wins: a value it doesn't take is refused all the same.
    let width = given(options, catalog, TILE_WIDTH)?;
    let by_width = on_command_line(options, TILE_WIDTH) || options.first_of(&[TILE_WIDTH, PER_ROW]) == Some(TILE_WIDTH);
    Ok(match width {
        _ if !by_width => zoom,
        Some(Arg::Number(n)) => Zoom::Tiles(u16::try_from(n).unwrap_or(u16::MAX)),
        _ => Zoom::Auto,
    })
}

/// Where each of `settings` starts: as its option says, if `options` give it, or else by the
/// terminal's background if it goes by that, or else at its default. A value its option doesn't
/// take is the error, saying what it does.
fn starts(settings: &[&'static Setting], options: &Parsed<'_>, catalog: &Catalog) -> Result<Vec<(&'static Setting, Start)>, String> {
    let start = |setting: &'static Setting| {
        let start = match given(options, catalog, setting.option.name)? {
            // `auto` where it goes by the terminal's background; else one of its named values.
            Some(Arg::Named(AUTO)) if setting.auto.is_some() => Start::Auto,
            Some(Arg::Named(named)) => Start::Is(Value::Named(named)),
            Some(Arg::Number(number)) => Start::Is(Value::Number(number)),
            Some(Arg::Pages(_) | Arg::Text(_)) | None if setting.auto.is_some() => Start::Auto,
            Some(Arg::Pages(_) | Arg::Text(_)) | None => Start::Is(setting.default),
        };
        Ok((setting, start))
    };
    settings.iter().copied().map(start).collect()
}

/// What the settings start at, from where `starts` says, and the colour of dark paper, for a
/// terminal whose background is `background`, if it says. One that goes by the background takes the
/// value it has for a light terminal or a dark one, or its default on one that doesn't say. On a dark
/// terminal the colour of dark paper is its own: the page is what is behind it, not a rectangle on it.
fn starting(starts: &[(&'static Setting, Start)], background: Option<[u8; 3]>) -> (Values, [u8; 3]) {
    let own = background.filter(|colour| !detect::is_light(*colour));
    let mut values = Values::default();
    for (setting, start) in starts {
        let value = match (start, setting.auto, background) {
            (Start::Is(value), _, _) => *value,
            (Start::Auto, Some(auto), Some(background)) if detect::is_light(background) => Value::Named(auto.light),
            (Start::Auto, Some(auto), Some(_)) => Value::Named(auto.dark),
            (Start::Auto, _, _) => setting.default,
        };
        // There is room: `settings` keeps no more than it holds.
        let _ = values.set(setting.name, value);
    }
    (values, own.unwrap_or(DARK_PAPER))
}

/// Runs the viewer on `args`, showing files through `backends`, this build's, which `main` hands
/// over: the viewer names none of them.
pub(super) fn run(args: &[String], backends: &'static [&'static dyn Backend]) -> Result<(), CliError> {
    // A document can make the renderer panic. The renderer catches the panic and reports the page
    // as failed, but the default hook first prints the panic's message, which the document may
    // have shaped, raw to the terminal. This hook prints it made safe, and not over the pager.
    std::panic::set_hook(Box::new(|info| {
        if !QUIET.load(Ordering::Relaxed) {
            note(&format!("{}: {info}", crate::NAME));
        }
    }));
    let viewed = view(args, backends);
    // Before clv exits: what a backend still runs for a file no one waits on now.
    backends.iter().for_each(|backend| backend.stop());
    viewed.map_err(|e| match e {
        CliError::Message(message) => CliError::Message(printable(&message)),
        other => other,
    })
}

/// Which clview this is, then what it is, in a line each: `--help`'s first two. The version is
/// `build.rs`'s, which names the commit of a build that is not a release.
const IS: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CLV_VERSION"), "\n", env!("CARGO_PKG_DESCRIPTION"));

/// Where the manual is, for someone with only the binary: `--help`'s line before the last.
const MANUAL: &str = concat!("Manual: ", env!("CARGO_PKG_REPOSITORY"), "/blob/main/docs/usage.md");

/// Where to tell of a problem or an idea: `--help`'s last line.
const REPORT: &str = concat!("Report issues and ideas to: ", env!("CARGO_PKG_REPOSITORY"));

/// What `--help` says before the formats this build shows.
const SHOWN: &str = "The files it shows, known by how they start or, where that can't tell, by the names in brackets:";

/// The columns `--help` wraps the formats it lists at.
const HELP_WIDTH: usize = 100;

/// Prints [`usage`], with the icon beside its first lines where this terminal shows it. It reads the
/// config that `args`, the options given after `--help`, ask for, as a run would: `--config`'s, none
/// with `--no-config`, or the reader's own. That is for what the backends say of it
/// ([`Backend::tabled`]). A config that is wrong is said as a warning, and `--help` prints all the
/// same. Options that a run would refuse are refused.
pub(crate) fn print_help(args: &[String], backends: &[&dyn Backend]) -> Result<(), CliError> {
    let catalog = catalog(backends);
    let typed = Parsed::parse(args, &catalog)?;
    let config = config::Config::read(which(&typed)?, &catalog).unwrap_or_else(|why| {
        note(&format!("warning: {why}"));
        config::Config::default()
    });
    let options = configured(typed, &config).unwrap_or_default();
    if let Err(why) = configure(backends, &config, &options) {
        note(&format!("warning: {why}"));
        // The backends still get the options, and what they ship.
        let _ = configure(backends, &config::Config::default(), &options);
    }
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&icon::with_icon(&usage_with(backends, &options))).and_then(|()| stdout.flush()).map_err(CliError::Stdout)
}

/// What `--help` prints: what clview is, how it is called, the viewer's options, then those of
/// each of `backends` that takes some, under what it shows, then the formats they show, under what
/// each shows and the libraries it shows them through, and last its manual and where clview comes
/// from.
#[cfg(test)]
pub(crate) fn usage(backends: &[&dyn Backend]) -> String {
    usage_with(backends, &Parsed::default())
}

/// [`usage`], with what each of `backends` says of the options `options` set ([`Backend::tabled`]),
/// after the formats.
fn usage_with(backends: &[&dyn Backend], options: &Parsed<'_>) -> String {
    let name = crate::NAME;
    let mut out = format!("{IS}\n\n{name} [options] <file>…\n{name} --help | --version\n\n{ABOUT}\n\nGeneral Options:\n");
    // A backend's options sit further in, under its heading, and every option's help starts at one
    // column, so the column counts the indent.
    const VIEWERS: &str = "  ";
    const BACKENDS: &str = "     ";
    // Made from the catalog: each option where the one that declares it is.
    let catalog = catalog(backends);
    let declared_by = |backend: Option<&str>| {
        let by = move |entry: &&crate::args::Entry| match (entry.by, backend) {
            (By::Viewer, None) => true,
            (By::Backend(name) | By::Setting(_, name), Some(backend)) => name == backend,
            _ => false,
        };
        catalog.entries().iter().filter(by).map(|entry| entry.spec).collect::<Vec<OptionSpec>>()
    };
    let indent = |by: By| if matches!(by, By::Viewer) { VIEWERS } else { BACKENDS };
    let left = |indent: &str, option: &OptionSpec| format!("{indent}{}", option.shown());
    let width = catalog.entries().iter().map(|entry| left(indent(entry.by), &entry.spec).len()).max().unwrap_or(0);
    let list = |out: &mut String, indent: &str, options: &[OptionSpec]| {
        for option in options {
            out.push_str(&format!("{:width$}  {}\n", left(indent, option), option.help));
        }
    };
    list(&mut out, VIEWERS, &declared_by(None));
    for (at, backend) in backends.iter().enumerate() {
        // A backend's options are listed once, under the first of its name.
        let options = declared_by(Some(backend.name()));
        if !options.is_empty() && !backends.iter().take(at).any(|before| before.name() == backend.name()) {
            out.push_str(&format!("\n   for {}:\n", backend.shows()));
            list(&mut out, BACKENDS, &options);
        }
    }
    // A backend's table, each once, under the first of what it shows.
    let mut tables: Vec<(&'static str, crate::source::Tabled)> = Vec::new();
    for backend in backends {
        if let Some(table) = backend.tabled(options).filter(|_| !tables.iter().any(|(shows, _)| *shows == backend.shows())) {
            tables.push((backend.shows(), table));
        }
    }
    if backends.is_empty() {
        out.push_str("\nThis build has no backends, so it shows nothing.\n");
    } else {
        out.push_str(&format!("\n{SHOWN}\n"));
        for Listed { shows, credits, formats } in shown(backends) {
            // What a table shows below is named alone here: the table says the rest.
            let below = tables.iter().any(|(tabled, _)| *tabled == shows);
            let mut named: Vec<String> = match below {
                true => formats.iter().map(|format| format.name.to_owned()).collect(),
                false => formats.iter().map(listed).collect(),
            };
            if let Some(last) = named.last_mut().filter(|_| below) {
                last.push_str(" (see below)");
            }
            // A converter's credit and its format come from the reader's config: made printable.
            let named: Vec<String> = named.iter().map(|listed| printable(listed)).collect();
            let label = if below { format!("{}:", capitalized(shows)) } else { format!("{}{}:", capitalized(shows), by(&credits)) };
            wrapped(&mut out, &printable(&label), &named);
        }
    }
    for (_, table) in &tables {
        out.push('\n');
        out.push_str(&laid_out(table));
    }
    out.push_str(&format!("\n{MANUAL}\n{REPORT}\n"));
    out
}

/// `format` as `--help` lists it: its name, then the extensions it goes by and the languages a
/// document's fenced block of it is written in, if it has any: ``Mermaid (.mmd .mermaid, ```mermaid)``.
fn listed(format: &crate::source::Format) -> String {
    let extensions = format.extensions.iter().map(|extension| format!(".{extension}")).collect::<Vec<_>>().join(" ");
    let fences = format.fences.iter().map(|fence| format!("```{fence}")).collect::<Vec<_>>().join(" ");
    match (extensions.is_empty(), fences.is_empty()) {
        (true, true) => format.name.to_string(),
        (false, true) => format!("{} ({extensions})", format.name),
        (true, false) => format!("{} ({fences})", format.name),
        (false, false) => format!("{} ({extensions}, {fences})", format.name),
    }
}

/// What backends show, as `--help` lists it: the libraries they show it through, and in which
/// formats.
struct Listed {
    shows: &'static str,
    credits: Vec<&'static str>,
    formats: Vec<crate::source::Format>,
}

/// What `backends` show, in their order, each with the libraries and the formats it lists: those
/// of backends that show the same together, each library and each format once.
fn shown(backends: &[&dyn Backend]) -> Vec<Listed> {
    let mut shown: Vec<Listed> = Vec::new();
    for backend in backends {
        let at = match shown.iter().position(|listed| listed.shows == backend.shows()) {
            Some(at) => at,
            None => {
                shown.push(Listed { shows: backend.shows(), credits: Vec::new(), formats: Vec::new() });
                shown.len().saturating_sub(1)
            }
        };
        // Found in `shown`, or just pushed to it: there is one at `at`.
        let Some(Listed { credits, formats, .. }) = shown.get_mut(at) else { continue };
        for &credit in backend.credits() {
            if !credits.contains(&credit) {
                credits.push(credit);
            }
        }
        for format in backend.formats() {
            if !formats.iter().any(|listed| listed.name == format.name) {
                formats.push(format);
            }
        }
    }
    shown.retain(|listed| !listed.formats.is_empty());
    shown
}

/// `, by a, b and c`, for the libraries `credits` names; nothing for none.
fn by(credits: &[&str]) -> String {
    match credits {
        [] => String::new(),
        [one] => format!(", by {one}"),
        [rest @ .., last] => format!(", by {} and {last}", rest.join(", ")),
    }
}

/// `items` after `label`, a comma between each two, wrapped between them at [`HELP_WIDTH`]
/// columns: the lines after the first start under the first item.
fn wrapped(out: &mut String, label: &str, items: &[String]) {
    let indent = " ".repeat(label.chars().count().saturating_add(2));
    let mut line = format!("  {label}");
    for (at, item) in items.iter().enumerate() {
        let item = if at.saturating_add(1) < items.len() { format!("{item},") } else { item.clone() };
        if at > 0 && line.chars().count().saturating_add(1).saturating_add(item.chars().count()) > HELP_WIDTH {
            out.push_str(&line);
            out.push('\n');
            line.clone_from(&indent);
        }
        line.push(' ');
        line.push_str(&item);
    }
    out.push_str(&line);
    out.push('\n');
}

/// The columns a table of `--help` fits in ([`laid_out`]).
const TABLE_WIDTH: usize = 80;
/// The least a table's last column is given, however wide the others.
const LAST_COLUMN: usize = 20;

/// `text` cut at its spaces into lines of at most `room` characters; a word longer than that on a
/// line of its own. One line at least.
fn words_within(text: &str, room: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut piece = String::new();
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        if !piece.is_empty() && chars(&piece).saturating_add(1).saturating_add(chars(word)) > room {
            lines.push(std::mem::take(&mut piece));
        }
        if !piece.is_empty() {
            piece.push(' ');
        }
        piece.push_str(word);
    }
    lines.push(piece);
    lines
}

/// The narrowest a column before the last is cut to ([`laid_out`]).
const NARROWEST: usize = 6;

/// `table` as `--help` shows it: its heading, then its columns' titles and its rows, each two
/// spaces in, every cell made printable. Each column is as wide as its widest cell, with two
/// spaces between columns. Where the columns before the last leave it less than [`LAST_COLUMN`],
/// the widest of them is narrowed, one at a time, to [`NARROWEST`] at least, and a cell wider than
/// its column is cut: its end kept, after a `…`, as a path's program is. The last column's cells
/// are wrapped at their spaces within what is left of [`TABLE_WIDTH`], and a word longer than that
/// stands on a line of its own. A heading wider than the table is wrapped into lines of a like
/// length, the fewest that fit.
fn laid_out(table: &crate::source::Tabled) -> String {
    let titles: Vec<String> = table.columns.iter().map(|title| printable(title)).collect();
    let rows: Vec<Vec<String>> =
        std::iter::once(titles).chain(table.rows.iter().map(|row| row.iter().map(|cell| printable(cell)).collect())).collect();
    let count = table.columns.len();
    let mut widths: Vec<usize> = (0..count.saturating_sub(1))
        .map(|column| rows.iter().filter_map(|row| row.get(column)).map(|cell| cell.chars().count()).max().unwrap_or(0))
        .collect();
    let starting = |widths: &[usize]| widths.iter().fold(2usize, |start, width| start.saturating_add(*width).saturating_add(2));
    while starting(&widths) > TABLE_WIDTH.saturating_sub(LAST_COLUMN) {
        let Some(widest) = widths.iter_mut().filter(|width| **width > NARROWEST).max_by_key(|width| **width) else { break };
        *widest = widest.saturating_sub(1);
    }
    let start = starting(&widths);
    let room = TABLE_WIDTH.saturating_sub(start).max(LAST_COLUMN);
    let heading = printable(&table.heading);
    let lines = chars(&heading).div_ceil(TABLE_WIDTH).max(1);
    let even = chars(&heading).div_ceil(lines).saturating_add(8).min(TABLE_WIDTH);
    let mut out: String = words_within(&heading, even).iter().map(|line| format!("{line}\n")).collect();
    for row in &rows {
        let mut line = String::from("  ");
        for (column, width) in widths.iter().enumerate() {
            let cell = row.get(column).map_or("", String::as_str);
            let cell = match cell.chars().count().checked_sub(*width) {
                None | Some(0) => cell.to_owned(),
                Some(over) => std::iter::once('…').chain(cell.chars().skip(over.saturating_add(1))).collect(),
            };
            line.push_str(&format!("{cell:<width$}  "));
        }
        let last = words_within(row.get(count.saturating_sub(1)).map_or("", String::as_str), room);
        for (at, piece) in last.iter().enumerate() {
            let lead = if at == 0 { std::mem::take(&mut line) } else { " ".repeat(start) };
            out.push_str(format!("{lead}{piece}").trim_end());
            out.push('\n');
        }
    }
    out
}

/// `text`, its first letter a capital.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn view(args: &[String], backends: &'static [&'static dyn Backend]) -> Result<(), CliError> {
    let settings = settings(backends);
    let catalog = catalog(backends);
    let typed = Parsed::parse(args, &catalog)?;
    for &name in typed.aliased() {
        note(&format!("warning: {}", renamed(typed.typed(name, &catalog), name)));
    }
    if typed.has(GENERATE_CONFIG) {
        return generate(&typed, &catalog, &settings, backends);
    }
    // The config is read before anything is shown, when clv prints too: whatever is wrong with it
    // stops clv here.
    let config = config::Config::read(which(&typed)?, &catalog)?;
    // What clv left out of the autosave file: said, and never a reason to stop.
    for warning in &config.warnings {
        note(&format!("warning: {warning}"));
    }
    let options = configured(typed, &config)?;
    configure(backends, &config, &options)?;
    let keymaps = commands::Keymaps::bound(&settings, &config.keys).map_err(|(line, why)| config.wrong(line, &why))?;
    if options.has(PRINT_CONFIG) {
        return print_config(&options, &config, &catalog, &settings, &keymaps);
    }
    if options.has(WHICH) {
        return say_which(&options, backends);
    }
    let paths = file_args(&options)?;
    let asked = asked(&options, &catalog, &settings)?;
    let (width, yields) = widths(&asked, &options);
    let Asked { zoom, tiles, protocol, compression, next_at_end, starts, pages: given, paging } = asked;
    let tty = Tty::open().ok();
    let inside_tmux = tmux::inside();
    let client = inside_tmux.then(tmux::client);
    // Files open before the terminal is asked anything and before raw mode, so Ctrl-C stops a long
    // layout and leaves the terminal as it was. A document is laid out for the room the tty says
    // without a question: its cell from the pixels it reports, or tmux's, or the one assumed; where
    // the cell asked later makes another room, the pager lays the document out once more.
    let told = client.as_ref().and_then(|c| c.as_ref().ok()).and_then(|c| c.cell).map(|(w, h)| Cell { w: f32::from(w), h: f32::from(h) });
    // The config's width, where a count typed wins over it ([`widths`]): a file alone is opened
    // without it.
    let alone_options = yields.map_or_else(|| options.clone(), |(setting, _)| options.without_config(setting.option.name));
    let per_row = columns(zoom).filter(|_| given.is_none() && width.is_none());
    let (first, preview) = first_rooms(tty.as_ref().and_then(Tty::size), told, protocol, inside_tmux, per_row);
    let opener = Opener::new(backends, &options, &alone_options, first, preview);
    let Given { shown, left_out, warnings } = opener.open(paths, options.has("--recurse"))?;
    warn(&warnings, &left_out);
    // Said first, what was left out may be why there are fewer than asked for.
    let shown = shown.pick(given.as_deref())?;
    let alone = !shown.is_list() && !shown.pages.picked && reflows(&settings, &*shown.pages.source);
    // Such a document, opened without the config's width, starts at the width it was laid out at.
    let starts: Vec<(&'static Setting, Start)> = match yields {
        Some((yielded, _)) if alone => {
            starts.into_iter().map(|(s, start)| if s.name == yielded.name { (s, Start::Is(s.default)) } else { (s, start) }).collect()
        }
        _ => starts,
    };
    let zoom = match (zoom, width) {
        _ if !alone => zoom,
        (Zoom::Auto, _) => zoom,
        (_, Some((setting, _))) => {
            // Said only of what the reader typed: a config may set both, each for its files.
            if !options.by_config(setting.option.name) && !options.by_config(PER_ROW) {
                let per_row = options.typed(PER_ROW, &catalog);
                note(&format!("warning: {} and {per_row} disagree on {}: the width wins", setting.option.name, shown.pages.name));
            }
            Zoom::Auto
        }
        // A reflowed page is never wider than the window: the width is one to a row.
        (Zoom::Width, None) => Zoom::PerRow(1),
        (_, None) => zoom,
    };
    // A list goes by its tiles' zoom; a file opened from it starts at `auto`.
    let zoom = match shown.is_list() {
        true => {
            if on_command_line(&options, TILE_WIDTH) && on_command_line(&options, PER_ROW) {
                note(&format!("warning: {TILE_WIDTH} and {} disagree on a list's tiles: the tile width wins", options.typed(PER_ROW, &catalog)));
            }
            tiles
        }
        false => zoom,
    };
    // A terminal that takes no escape codes gets no pager, unless told it takes images all the same.
    let plain = protocol != Protocol::Kitty && !inside_tmux && term_says_plain();
    let stands_in = !shown.is_list() && shown.pages.source.stands_in().is_some();
    let paging = paging.pages(shown.pages.pages.len(), stands_in, std::io::stdout().is_terminal() && tty.is_some() && !plain);
    // Paging, the terminal stays in raw mode from the first question on (outside tmux, which is
    // asked instead), never back in canonical mode between a question and the pager. On FreeBSD a
    // read begun in canonical mode stays a line read after raw mode returns: the reader thread,
    // its next read begun in between, would hold every key until Enter.
    // Only what has a setting that goes by the background (dark paper), or may hold one, asks for
    // it; and not when told not to ask, or when the output is no terminal's. Asking inside tmux is why
    // raw mode is wanted there too. A page in place of a file (a card that asks for a consent) may
    // hold one: the file that `A` or `r` shows in its place.
    let by_background = |name: &str| settings.iter().any(|setting| setting.name == name && setting.auto.is_some());
    let stands_in = shown.pages.source.stands_in().is_some();
    let may_go_by_background = shown.pages.source.settings().iter().any(|name| by_background(name)) || shown.is_list() || stands_in;
    let asks_background = may_go_by_background && protocol != Protocol::Kitty && !plain && std::io::stdout().is_terminal();
    let _raw = match (&tty, paging && (!inside_tmux || asks_background)) {
        (Some(tty), true) => Some(tty.raw()?),
        _ => None,
    };
    // What the terminal can't show is said once, not stopped at: `instead` says why it is text.
    let text = |glyphs| text_terminal(glyphs, tty.as_ref(), inside_tmux, client.as_ref().and_then(|c| c.as_ref().ok()));
    let (terminal, instead) = match protocol {
        Protocol::Text(glyphs) => (text(glyphs), None),
        _ if inside_tmux => match tmux_terminal(protocol, client.clone().unwrap_or_else(|| Err("not inside tmux".into())))? {
            Ok(terminal) => (terminal, None),
            Err(why) => (text(Glyphs::Blocks), Some(why)),
        },
        _ if check_terminal(protocol, tty.as_ref())? => {
            let cell = tty.as_ref().and_then(ask_cell);
            (
                Terminal {
                    output: Output::Direct,
                    cell,
                    effort: PngEffort::Fast,
                    files: false,
                    local: true,
                    values: Values::default(),
                    dark: DARK_PAPER,
                },
                None,
            )
        }
        _ => (text(Glyphs::Blocks), Some(UNSUPPORTED.to_owned())),
    };
    let remote = over_ssh(env_ssh(), inside_tmux.then(tmux::attached_over_ssh).flatten());
    let (effort, files) = compression.choose(|| remote);
    let background = tty.as_ref().filter(|_| asks_background).and_then(ask_background);
    let (values, dark) = starting(&starts, background);
    let terminal = Terminal { effort, files, local: !remote, values, dark, ..terminal };
    // Inside tmux, what this run prints stays in the terminal after it, for tmux's placeholder
    // cells (`sweep.rs`): so it is recorded, and first the pictures no pane holds any more go.
    // Only when the output is this pane's, not a file `cat` shows later.
    let tidies = inside_tmux && std::io::stdout().is_terminal() && !matches!(terminal.output, Output::Text(_));
    if tidies {
        let mut out = Vec::new();
        sweep::forget(&mut out);
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(&out).and_then(|()| stdout.flush()).map_err(CliError::Stdout)?;
    }
    let first_id = fresh_index();
    let said = left_out_note(&left_out);
    if paging {
        let tty = tty.as_ref().ok_or("--pager needs a terminal to read keys from")?;
        let said = said.or_else(|| instead.is_some().then(|| TEXT_INSTEAD_SHORT.to_owned()));
        let (later, saved) = pager::run(
            tty,
            shown,
            said,
            &terminal,
            zoom,
            first_id,
            &opener,
            first,
            keymaps,
            options.has(AUTO_RELOAD),
            next_at_end,
            config.autosave.is_some(),
        )?;
        // Said once the screen is back: what the directories gone into left out.
        warn(&later, &[]);
        // The pager quit, as the reader asked: what they set in it is saved.
        if let Some(autosave) = &config.autosave {
            let saving = changes(&saved, &config, &catalog, &settings, background)
                .and_then(|changes| autosave::save(autosave, &changes, &catalog, &config.name));
            if let Err(why) = saving {
                note(&format!("warning: {why}"));
            }
        }
        return Ok(());
    }
    if let Some(why) = instead {
        note(&format!("warning: {why}; {TEXT_INSTEAD}"));
    }
    // A file shown as a page in its place, which may ask the reader for what a key can't answer
    // here: the page's line says why.
    if let Some(why) = shown.pages.source.stands_in().filter(|_| !shown.is_list()) {
        return Err(format!("{}: {why}", shown.pages.name).into());
    }
    let size = tty.as_ref().and_then(Tty::size).unwrap_or(FALLBACK_SIZE);
    let names: Option<Vec<String>> = shown.is_list().then(|| shown.items.iter().map(|item| item.name().to_owned()).collect());
    let mut sent = Vec::new();
    let printed = print_pages(&*shown.pages.source, &shown.pages.pages, names.as_deref(), zoom, size, &terminal, first_id, &mut sent);
    if tidies {
        sweep::remember(&sent);
    }
    // What a document's blocks were refused for: no key can approve it here, so the option is said,
    // once for each refused. The page's own warning says which page.
    for consent in opener.refused() {
        let option = consent.option.trim_start_matches('-');
        note(&format!("warning: {} not run: give {} {}, or set {option} in the config", consent.name, consent.option, consent.value));
    }
    for why in opener.not_run() {
        note(&format!("warning: {why}"));
    }
    printed?;
    // Each was said before the pages; the exit status says it too, as for a page that failed.
    said.map_or(Ok(()), |said| Err(said.into()))
}

/// What is shown: pages of a source, and for a list, the items its pages are the tiles of. A
/// file's pages and a list's tiles are both pages, which `--pages` picks from.
pub(super) struct Shown {
    pub(super) pages: Pages,
    /// A list's files and directories, in the order of its tiles; none for a file.
    pub(super) items: Vec<Item>,
    /// A list's directories on disk, with their stamps, for the pager to look at
    /// ([`Listing::directories`]); none for a file.
    pub(super) directories: Watched,
    /// How a list was made, to make it again (`r`); none for a file.
    pub(super) recipe: Option<Recipe>,
}

/// Directories on disk, by their real paths, each with its stamp taken before it was read.
pub(super) type Watched = Vec<(std::path::PathBuf, Option<Stamp>)>;

impl Shown {
    /// A list of `items`, every tile, its items' names following `name`, read from `directories`.
    pub(super) fn list(items: Vec<Item>, name: String, directories: Watched) -> Self {
        // Never opened in another app as a whole: its tiles each are, as what they are.
        Self { pages: Pages::all(Rc::new(tiles(&items)), name, Err(Elsewhere::default())), items, directories, recipe: None }
    }

    /// A file's `pages`.
    pub(super) fn file(pages: Pages) -> Self {
        Self { pages, items: Vec::new(), directories: Vec::new(), recipe: None }
    }

    /// Whether this is a list: it has items.
    pub(super) fn is_list(&self) -> bool {
        !self.items.is_empty()
    }

    /// The pages `given`, in their order, if any, of all there are; one that isn't there is the
    /// error.
    fn pick(self, given: Option<&[usize]>) -> Result<Self, String> {
        let Some(given) = given else { return Ok(self) };
        let count = self.pages.source.pages();
        let Some(missing) = given.iter().find(|page| **page >= count) else {
            return Ok(Self { pages: Pages { pages: given.to_vec(), picked: true, ..self.pages }, ..self });
        };
        let (unit, whole) = if self.is_list() { ("tile", "the list") } else { ("page", self.pages.name.as_str()) };
        Err(format!("no {unit} {} ({whole} has {})", missing.saturating_add(1), counted(count, unit)))
    }
}

/// A file's pages to page through, in order, at least one.
#[derive(Clone)]
pub(super) struct Pages {
    pub(super) source: Rc<dyn Source>,
    /// What the status line calls the file.
    pub(super) name: String,
    pub(super) pages: Vec<usize>,
    /// Whether `--pages` picked them: pages as laid out, so the document isn't laid out again.
    pub(super) picked: bool,
    /// The file on disk, for another app to open (`o`), or why there is none.
    pub(super) on_disk: Place,
    /// Why its backend opens it, where a claim on its name lost ([`crate::source::why`]): said
    /// when the file opens.
    pub(super) why: Option<String>,
}

impl Pages {
    /// All of `source`'s pages, in order, called `name`, opened from `on_disk`.
    pub(super) fn all(source: Rc<dyn Source>, name: String, on_disk: Place) -> Self {
        let pages = (0..source.pages()).collect();
        Self { source, name, pages, picked: false, on_disk, why: None }
    }
}

/// A file of its own on disk, as another app opens it (the pager's `o`): its real path, absolute
/// and every link followed ([`Input::on_disk`]), and whether its name says a format of the backend
/// that showed it ([`crate::source::named_as`]), or why not. Kept from the moment it is opened, through
/// all the levels its pages are shown in, since its `Input` is consumed by then. Its stamp, taken
/// before its bytes are read, tells the pager when the file changes on disk (`r` reloads it). The
/// path it was opened by, as given or as its container listed it, may differ from its real path: a
/// document finds what it draws from beside that path, and a list made again knows the file by both.
#[derive(Clone, Debug)]
pub(super) struct OnDisk {
    pub(super) path: std::path::PathBuf,
    pub(super) opened: std::path::PathBuf,
    pub(super) named: Result<(), String>,
    pub(super) stamp: Option<Stamp>,
}

impl OnDisk {
    /// Where `input`, which `backend` opens, is on disk, asked before its bytes are read; or why it
    /// has no file there, and the path it was opened by.
    fn of(backend: &dyn Backend, input: &Input) -> Place {
        let opened = std::path::PathBuf::from(&input.path);
        match input.on_disk() {
            Ok(path) => Ok(Self { named: crate::source::named_as(backend, &path), stamp: Stamp::of(&path), path, opened }),
            Err(why) => Err(Elsewhere { why, opened }),
        }
    }

    /// The file that the path it was opened by leads to now, with its stamp: [`OnDisk::path`] until
    /// a link is given a new target. Neither for a path that leads to no file.
    pub(super) fn now(&self) -> (Option<std::path::PathBuf>, Option<Stamp>) {
        match std::fs::canonicalize(&self.opened) {
            Ok(real) => {
                let stamp = Stamp::of(&real);
                (Some(real), stamp)
            }
            Err(_) => (None, None),
        }
    }
}

/// Where a file opened again is on disk ([`OnDisk::of`]), set by the job that opens it before it
/// reads the file's bytes ([`Opener::reload`]).
pub(super) type Placed = Arc<std::sync::OnceLock<Place>>;

/// A file on disk, for another app to open, or why there is none: it is in an archive, it came
/// through a pipe.
pub(super) type Place = Result<OnDisk, Elsewhere>;

/// Why a file has no file of its own on disk ([`Place`]), and the path it was opened by: the
/// archive's path and the file's in it (`photos.zip/2024/beach.jpg`), for `P` to copy
/// ([`path::copied`]).
#[derive(Clone, Debug, Default)]
pub(super) struct Elsewhere {
    pub(super) why: String,
    pub(super) opened: std::path::PathBuf,
}

impl std::fmt::Display for Elsewhere {
    /// Why it has none, as the status line says it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// A tile of a list: a file, shown by its first page and opened to its pages, or a container (a
/// directory), shown as a folder and opened to a list of its own.
#[derive(Clone)]
pub(super) enum Item {
    File(Pages),
    /// A file not opened until its tile is wanted.
    Later {
        name: String,
        later: Rc<Later>,
        on_disk: Place,
        /// As [`Pages::why`].
        why: Option<String>,
    },
    /// Its name ends with `/`.
    Container {
        name: String,
        container: Rc<dyn Container>,
    },
}

impl Item {
    /// As the list names it, from the list's directory: `beach.jpg`, `2024/` (`2024/beach.jpg`,
    /// recursing).
    pub(super) fn name(&self) -> &str {
        match self {
            Self::File(pages) => &pages.name,
            Self::Later { name, .. } | Self::Container { name, .. } => name,
        }
    }

    /// Its file on disk, and the stamp taken when it was opened; none for a container, or a file
    /// that has no path of its own.
    pub(super) fn on_disk(&self) -> Option<&OnDisk> {
        match self {
            Self::File(Pages { on_disk: Ok(on_disk), .. }) | Self::Later { on_disk: Ok(on_disk), .. } => Some(on_disk),
            _ => None,
        }
    }

    /// The same, called `name`.
    fn named(mut self, name: &str) -> Self {
        match &mut self {
            Self::File(Pages { name: named, .. }) | Self::Later { name: named, .. } | Self::Container { name: named, .. } => *named = name.to_owned(),
        }
        self
    }
}

/// How a list was made, to make it again (`r`, [`Opener::make`]).
#[derive(Clone)]
pub(super) enum Recipe {
    /// From the command line: the paths given, and whether `-r` was.
    Given { paths: Vec<GivenPath>, recurse: bool },
    /// A container gone into, or reached by a link: listed without `-r`.
    Container(Rc<dyn Container>),
}

/// A path given on the command line, and the real path it led to when the list was last made: a
/// file gone since is found by it among the old items, and kept. A path that can't be read twice
/// (`/dev/stdin`, a pipe: [`read_once`]) keeps here what it added to the list, whatever it opened as
/// (a file, a folder, or an archive's files), and is never read again.
#[derive(Clone)]
pub(super) struct GivenPath {
    path: String,
    real: Option<std::path::PathBuf>,
    once: Option<Vec<Item>>,
}

impl Recipe {
    /// The list of `paths`, given on the command line, with `-r` if `recurse`, and what each that
    /// can't be read twice added to the list, by their places among the paths.
    fn given(paths: &[&str], recurse: bool, once: Vec<Option<Vec<Item>>>) -> Self {
        let once = once.into_iter().chain(std::iter::repeat_with(|| None));
        let paths = paths.iter().zip(once).map(|(path, once)| GivenPath { path: (*path).to_owned(), real: crate::source::real(path).ok(), once });
        Self::Given { paths: paths.collect(), recurse }
    }

    /// What messages call the list: the path given, if there is one; the paths given, if there are more.
    pub(super) fn name(&self) -> String {
        match self {
            Self::Given { paths, .. } => match paths.as_slice() {
                [one] => file_name(&one.path),
                _ => "the paths given".into(),
            },
            Self::Container(container) => file_name(container.path()),
        }
    }
}

/// A list's items before it was made again, by the real paths of their files and the paths they were
/// opened by ([`OnDisk::opened`]): each one whose file is as it was is kept, not opened again
/// ([`Opener::step`]). Two paths to one file (`notes.md` and `notes.org`, or `one/notes.md` and
/// `two/notes.md`, linked to one text) are two items, which their backends may read differently.
pub(super) type Old = std::collections::HashMap<(std::path::PathBuf, std::path::PathBuf), Item>;

/// `items`, by the real paths of their files and the paths they were opened by ([`Old`]).
pub(super) fn old(items: &[Item]) -> Old {
    items.iter().filter_map(|item| Some(((item.on_disk()?.path.clone(), item.on_disk()?.opened.clone()), item.clone()))).collect()
}

/// The item of `old` opened by `path`, if its file is as it was opened: its real path and its stamp
/// the same. Called `name`. A stamp missing then (a file not found) keeps nothing.
fn kept(old: &Old, path: &std::path::Path, name: &str) -> Option<Item> {
    if old.is_empty() {
        return None;
    }
    let real = std::fs::canonicalize(path).ok()?;
    let item = old.get(&(real, path.to_path_buf()))?;
    let stamp = item.on_disk()?.stamp;
    (stamp.is_some() && stamp == Stamp::of(&item.on_disk()?.path)).then(|| item.clone().named(name))
}

/// The tiles of `items` as one source, a page each, in order: a file's first page, a folder for a
/// container.
fn tiles(items: &[Item]) -> Joined {
    let part = |item: &Item| match item {
        Item::File(p) => Part { name: p.name.clone(), source: p.source.clone(), pages: vec![p.pages.first().copied().unwrap_or(0)] },
        Item::Later { name, later, .. } => Part { name: name.clone(), source: later.clone(), pages: vec![0] },
        Item::Container { name, container } => Part { name: name.clone(), source: Rc::new(Folder(container.badge())), pages: vec![0] },
    };
    Joined::new(items.iter().map(part).collect())
}

/// A container's files being opened, a few at a time ([`Opener::step`]), so that the pager can say
/// how far it has got and the reader can stop it.
pub(super) struct Opening {
    container: Rc<dyn Container>,
    prefix: String,
    listing: Listing,
    /// The order its entries are opened in: the container's quickest, or as listed.
    order: Vec<usize>,
    /// How many of `order` are opened.
    next: usize,
    /// Each entry's file, by its place in the listing, once opened or kept.
    opened: Vec<Option<Slot>>,
    /// The items of the list made before, kept where their files are as they were.
    old: Rc<Old>,
}

/// A file as [`Opener::file`] opens it: with the backend that opened it, a tile; `None` for a file
/// no backend opens; or why it can't be shown.
type Chosen = Result<Option<(&'static dyn Backend, Item)>, String>;

/// A container's file in the list being made: opened, or kept from the list made before.
enum Slot {
    Opened(Chosen),
    Kept(Item),
}

impl Opening {
    /// How many of its entries are opened, and of how many.
    pub(super) fn done(&self) -> (usize, usize) {
        (self.next, self.order.len())
    }
}

/// What a path given adds to a list ([`Opener::piece`]).
enum Piece {
    /// A file opened, or why not, by its name.
    File(Chosen, String),
    /// A container to list: its files named with this prefix, its containers' too if recursing.
    List(Rc<dyn Container>, String, bool),
    /// A folder among other paths, or a file kept from the list made before.
    Item(Item),
    /// A file given kept from the list made before, as it can't be opened again now, and why.
    Kept(Item, String),
}

/// Whether the path given `path` can be read only once: it is there, isn't a directory, and is no
/// regular file of its own (a pipe, a device, or anything given or resolved under `/dev` or `/proc`,
/// as `/dev/stdin` is even redirected from a file).
fn read_once(path: &str) -> bool {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => false,
        Ok(meta) => !meta.is_file() || crate::source::real(path).is_err(),
        Err(_) => false,
    }
}

/// A list being made again ([`Opener::make`]): from its recipe, the next path given, the container
/// waiting to be listed (with its prefix, and whether recursing) while it reads itself, its files
/// being opened, and what is found so far.
pub(super) struct Making {
    recipe: Recipe,
    next: usize,
    waiting: Option<(Rc<dyn Container>, String, bool)>,
    opening: Option<Opening>,
    found: Found,
    old: Rc<Old>,
    /// The path given being gone through that can be read only once, and where its items start
    /// among those found: what it adds is kept in the recipe once it is all there.
    once: Option<(usize, usize)>,
}

impl Making {
    /// Let go of what the containers it lists from the paths given read: it is stopped. A container
    /// gone into is the list's own, and stays.
    pub(super) fn release(&self) {
        if let Recipe::Given { .. } = self.recipe {
            let opening = self.opening.as_ref().map(|opening| &opening.container);
            for container in self.waiting.as_ref().map(|(container, ..)| container).into_iter().chain(opening) {
                container.release();
            }
        }
    }

    /// The recipe it makes the list from.
    pub(super) fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    /// Whether it is opening a container's files, which it does a few at a time.
    pub(super) fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// Whether it waits for a container that reads itself on a thread of its own.
    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }
}

/// How far making a list has got ([`Opener::make_on`]).
pub(super) enum Made {
    /// A container still reads itself: `read` bytes of `of`, when it knows.
    Reading {
        read: u64,
        of: Option<u64>,
    },
    /// A container's files being opened: how many of how many.
    Opening((usize, usize)),
    Done,
}

/// The file arguments: the arguments that are neither an option nor an option's value.
fn file_args<'o, 'a>(options: &'o Parsed<'a>) -> Result<&'o [&'a str], String> {
    match options.operands.as_slice() {
        [] => Err("missing file".into()),
        files => Ok(files),
    }
}

/// Opens files for the viewer: with the one of `backends` whose claim on each is the strongest, with `options`, each
/// laid out for the room it is shown in: a file alone for `room`, the window's, a list's files for
/// `preview`, a fixed portrait page ([`PREVIEW`]).
pub(super) struct Opener<'o, 'a> {
    backends: &'o [&'static dyn Backend],
    options: &'o Parsed<'a>,
    /// The options a file shown alone is opened with: `options`, but for the width a config sets
    /// where a count typed wins over it ([`view`]). A list's files are opened with them all.
    alone: &'o Parsed<'a>,
    /// The options again, for the threads that open a list's files, and those threads.
    owned: Arc<OwnedOptions>,
    openers: Rc<Openers>,
    room: Room,
    preview: Room,
}

/// What the files given show, and what of them couldn't be shown, with why.
struct Given {
    shown: Shown,
    left_out: Vec<(String, String)>,
    /// What else the reader should know first: a listing cut short.
    warnings: Vec<String>,
}

impl<'o, 'a> Opener<'o, 'a> {
    fn new(backends: &'o [&'static dyn Backend], options: &'o Parsed<'a>, alone: &'o Parsed<'a>, room: Room, preview: Room) -> Self {
        Self { backends, options, alone, owned: Arc::new(options.owned()), openers: Rc::default(), room, preview }
    }

    /// What `paths` show: one file's pages, or a list. A file alone that can't be shown is the
    /// error. Several files, or a container (a directory, or a file that holds files, an
    /// archive), are a list: a tile for each file, by its first page, and for each container (a
    /// container alone, its files and the containers in it); recursing, a container's files and
    /// its containers' are tiles instead. Among several, a file that can't be shown is left out,
    /// and only nothing at all to show is an error; but one whose backend defers opening it isn't
    /// known not to open until its tile is wanted, which keeps its tile. In a container, a file that
    /// nothing shows is passed over. An option that none of the files' backends takes is refused,
    /// since it would do nothing.
    fn open(&self, paths: &[&str], recurse: bool) -> Result<Given, String> {
        let mut found = Found::default();
        let old = Old::default();
        let mut once = Vec::new();
        for path in paths {
            let start = found.items.len();
            match self.piece(path, paths.len(), recurse, &old, None) {
                Piece::File(Ok(Some((backend, Item::File(pages)))), _) if paths.len() == 1 => {
                    takes_all(self.backends, &[backend], self.options, path)?;
                    return Ok(Given { shown: Shown::file(pages), left_out: Vec::new(), warnings: Vec::new() });
                }
                Piece::File(Err(why), _) if paths.len() == 1 => return Err(why),
                Piece::File(opened, name) => found.file(opened, name),
                Piece::List(container, prefix, recurse) => self.list(&mut found, container, &prefix, recurse),
                Piece::Item(item) => found.items.push(item),
                Piece::Kept(item, why) => {
                    found.items.push(item);
                    found.unreopened.push(why);
                }
            }
            once.push(read_once(path).then(|| found.items.get(start..).unwrap_or_default().to_vec()));
        }
        let Found { items, used, left_out, warnings, directories, .. } = found;
        if items.is_empty() {
            if let ([(_, why)], []) = (left_out.as_slice(), warnings.as_slice()) {
                return Err(why.clone());
            }
            warn(&warnings, &left_out);
            return Err(match paths.iter().any(|p| std::fs::metadata(p).is_ok_and(|m| m.is_dir())) {
                false => format!("none of the {} files can be shown", paths.len()),
                true => "nothing given can be shown".into(),
            });
        }
        // A container not gone into yet may hold files that take it.
        if !items.iter().any(|item| matches!(item, Item::Container { .. })) {
            takes_all(self.backends, &used, self.options, "any of these files")?;
        }
        let shown = Shown { recipe: Some(Recipe::given(paths, recurse, once)), ..Shown::list(items, String::new(), directories) };
        Ok(Given { shown, left_out, warnings })
    }

    /// What the path given `path`, one of `count` given, adds to a list, with `-r` if `recurse`: a
    /// directory, or a file that holds files, to list (alone, its contents; among others, recursing,
    /// its files named from its name; among others, a folder); or a file. A file alone is shown at
    /// once, so it is opened at once. A file of `old` as it was is kept, not opened again; one that
    /// can't be opened now, but was at `real`, is kept as it was: a file given is never dropped.
    fn piece(&self, path: &str, count: usize, recurse: bool, old: &Old, real: Option<&std::path::Path>) -> Piece {
        let name = file_name(path);
        let container: Rc<dyn Container> = if std::fs::metadata(path).is_ok_and(|m| m.is_dir()) {
            Rc::new(Directory::new(path))
        } else if let Some(item) = kept(old, std::path::Path::new(path), &name) {
            return Piece::Item(item);
        } else {
            match crate::source::choose(path, self.backends).and_then(|chosen| self.file(Some(chosen), &name, count > 1)) {
                Ok(Some((_, Item::Container { container, .. }))) => container,
                Err(why) => match real.and_then(|real| old.get(&(real.to_path_buf(), std::path::PathBuf::from(path)))) {
                    Some(item) => return Piece::Kept(item.clone().named(&name), why),
                    None => return Piece::File(Err(why), name),
                },
                opened => return Piece::File(opened, name),
            }
        };
        match (count, recurse) {
            (1, _) => Piece::List(container, String::new(), recurse),
            (_, true) => Piece::List(container, format!("{name}/"), true),
            (_, false) => Piece::Item(Item::Container { name: format!("{name}/"), container }),
        }
    }

    /// A list made again from `recipe`, a step at a time ([`Opener::make_on`]), keeping the items of
    /// `old` whose files are as they were.
    pub(super) fn make(&self, recipe: Recipe, old: Old) -> Making {
        Making { recipe, next: 0, waiting: None, opening: None, found: Found::default(), old: Rc::new(old), once: None }
    }

    /// Make `making` on until `until`, or to its end: how far it has got. A container still reading
    /// itself is waited for, and a container's files are opened a few at a time.
    pub(super) fn make_on(&self, making: &mut Making, until: Option<Instant>) -> Made {
        loop {
            if let Some(opening) = making.opening.as_mut() {
                if !self.step(opening, until) {
                    return Made::Opening(opening.done());
                }
                if let Some(opening) = making.opening.take() {
                    self.finish(&mut making.found, opening);
                }
                continue;
            }
            if let Some((container, ..)) = &making.waiting {
                if let Ready::Reading { read, of } = container.ready() {
                    return Made::Reading { read, of };
                }
                if let Some((container, prefix, recurse)) = making.waiting.take() {
                    match self.begin(container, &prefix, recurse, making.old.clone()) {
                        Ok(opening) => making.opening = Some(opening),
                        Err(left) => {
                            making.found.unlisted = Some(left.1.clone());
                            making.found.left_out.push(left);
                        }
                    }
                }
                continue;
            }
            // The path before, read once, keeps what it added, now that it is all there.
            if let (Some((at, start)), Recipe::Given { paths, .. }) = (making.once.take(), &mut making.recipe)
                && let Some(named) = paths.get_mut(at)
            {
                named.once = Some(making.found.items.get(start..).unwrap_or_default().to_vec());
            }
            if until.is_some_and(|until| Instant::now() >= until) {
                return Made::Opening((0, 0));
            }
            let at = making.next;
            making.next = making.next.saturating_add(1);
            let piece = match &mut making.recipe {
                Recipe::Container(container) if at == 0 => Piece::List(container.clone(), String::new(), false),
                Recipe::Container(_) => return Made::Done,
                Recipe::Given { paths, recurse } => {
                    let count = paths.len();
                    let Some(named) = paths.get_mut(at) else { return Made::Done };
                    // A path read once gives again what it gave then, and is never read again.
                    if let Some(items) = &named.once {
                        making.found.items.extend(items.iter().cloned());
                        continue;
                    }
                    if read_once(&named.path) {
                        making.once = Some((at, making.found.items.len()));
                    }
                    let piece = self.piece(&named.path, count, *recurse, &making.old, named.real.as_deref());
                    if let Ok(real) = crate::source::real(&named.path) {
                        named.real = Some(real);
                    }
                    piece
                }
            };
            match piece {
                Piece::File(opened, name) => making.found.file(opened, name),
                Piece::List(container, prefix, recurse) => making.waiting = Some((container, prefix, recurse)),
                Piece::Item(item) => making.found.items.push(item),
                Piece::Kept(item, why) => {
                    making.found.items.push(item);
                    making.found.unreopened.push(why);
                }
            }
        }
    }

    /// What `making` found, once made, and its recipe, the real paths of the paths given as they are now.
    pub(super) fn made(&self, making: Making) -> (Found, Recipe) {
        (making.found, making.recipe)
    }

    /// Whether `item`'s file changed on disk since it was opened, and is still there: [`Opener::again`]
    /// opens it anew, so a file that did not open may open now. A `stat`, no more.
    pub(super) fn changed(item: &Item) -> bool {
        item.on_disk().is_some_and(|on_disk| {
            let now = Stamp::of(&on_disk.path);
            now.is_some() && now != on_disk.stamp
        })
    }

    /// `item` opened again, as a list opens a file, if its file changed on disk since it was opened,
    /// or if it opened as a page that asked for what the reader has allowed since
    /// ([`pager::allowed_since`]): for a tile gone into, whose list isn't made again before. `None`
    /// for one as it was, gone, or that can't be opened now, which is gone into as it is.
    pub(super) fn again(&self, item: &Item) -> Option<Item> {
        if !Self::changed(item) {
            if !pager::allowed_since(item) {
                return None;
            }
            // From where the list had it, which a file held in another has no path for.
            if let Item::Later { name, later, on_disk, why } = item {
                let (name, on_disk, why) = (name.clone(), on_disk.clone(), why.clone());
                return Some(Item::Later { name, later: Rc::new(later.anew()), on_disk, why });
            }
        }
        let path = item.on_disk()?.path.to_str()?;
        match crate::source::choose(path, self.backends).and_then(|chosen| self.file(Some(chosen), item.name(), true)) {
            Ok(Some((_, again @ (Item::File(_) | Item::Later { .. })))) => Some(again),
            _ => None,
        }
    }

    /// Into `found`, `container`'s files (its containers' too if `recurse`; its containers
    /// otherwise), each named `prefix` and its name in the container: read, listed and opened at
    /// once (as far as each backend opens a file before its tile is wanted), saying how far it has
    /// got on stderr while that takes a while.
    fn list(&self, found: &mut Found, container: Rc<dyn Container>, prefix: &str, recurse: bool) {
        let mut progress = Progress::new();
        let name = file_name(container.path());
        while let Ready::Reading { read, of } = container.ready() {
            progress.say(&reading(&name, read, of));
            std::thread::sleep(PROGRESS_EVERY);
        }
        match self.begin(container, prefix, recurse, Rc::default()) {
            Ok(mut opening) => {
                while !self.step(&mut opening, Some(Instant::now() + PROGRESS_EVERY)) {
                    progress.say(&opened(&name, opening.done()));
                }
                self.finish(found, opening);
            }
            Err(left) => found.left_out.push(left),
        }
        progress.done();
    }

    /// `container` listed, to open its files (its containers' too if `recurse`; its containers
    /// otherwise), each named `prefix` and its name in it, keeping those of `old` whose files are as
    /// they were; or the container's name and why it can't be listed.
    fn begin(&self, container: Rc<dyn Container>, prefix: &str, recurse: bool, old: Rc<Old>) -> Result<Opening, (String, String)> {
        let listing = container.list(recurse).map_err(|why| (file_name(container.path()), why))?;
        let count = listing.entries.len();
        // The container's order, if it is one: each entry once.
        let mut sorted = listing.quickest.clone();
        sorted.sort_unstable();
        let order = match sorted.into_iter().eq(0..count) {
            true => listing.quickest.clone(),
            false => (0..count).collect(),
        };
        Ok(Opening { container, prefix: prefix.to_owned(), opened: (0..count).map(|_| None).collect(), order, next: 0, listing, old })
    }

    /// Open `opening`'s files until `until`, or all of them: whether all are. A file is stat-ed
    /// first, where it is on disk: one as it was in the list made before is kept, not opened again.
    fn step(&self, opening: &mut Opening, until: Option<Instant>) -> bool {
        while let Some(&at) = opening.order.get(opening.next) {
            if until.is_some_and(|until| Instant::now() >= until) {
                return false;
            }
            opening.next = opening.next.saturating_add(1);
            let (Some(entry), Some(slot)) = (opening.listing.entries.get(at), opening.opened.get_mut(at)) else { continue };
            // A file that nothing shows is passed over: a directory holds all sorts.
            if entry.container.is_none() {
                let name = format!("{}{}", opening.prefix, entry.name);
                let on_disk = opening.container.file_on_disk(&entry.name);
                if let Some(item) = on_disk.and_then(|path| kept(&opening.old, &path, &name)) {
                    *slot = Some(Slot::Kept(item));
                    continue;
                }
                let shown = opening.container.open(&entry.name).map(|input| crate::source::shown_by(input, self.backends));
                *slot = Some(Slot::Opened(shown.and_then(|chosen| self.file(chosen, &name, true))));
            }
        }
        true
    }

    /// Into `found`, in the order listed, the files `opening` opened and the containers in it,
    /// and what it left out.
    /// The threads a list's files open on, which run a relayout too ([`Openers::run`]).
    pub(super) fn openers(&self) -> Rc<Openers> {
        self.openers.clone()
    }

    fn finish(&self, found: &mut Found, opening: Opening) {
        let Opening { container, prefix, listing, opened, .. } = opening;
        let path = container.path();
        let (before, listed) = (found.items.len(), listing.entries.len());
        for (entry, opened) in listing.entries.into_iter().zip(opened) {
            let name = format!("{prefix}{}", entry.name);
            match (entry.container, opened) {
                (Some(inner), _) => found.items.push(Item::Container { name: format!("{name}/"), container: inner }),
                (None, Some(Slot::Opened(opened))) => found.file(opened, name),
                (None, Some(Slot::Kept(item))) => found.items.push(item),
                (None, None) => {}
            }
        }
        found.left_out.extend(listing.unread);
        if listing.cut {
            found.warnings.push(format!("{path}: the listing stopped at {listed} files, as many as {} lists", crate::NAME));
        }
        found.watch(path, listing.directories, listing.unwatched);
        if found.items.len() == before {
            found.left_out.push((file_name(path), format!("{path}: nothing in it that {} shows", crate::NAME)));
        }
    }

    /// What a link leads to, the file or the directory at `path`, real and checked
    /// ([`link::local`]), as a list's tile would be: a directory as a folder to list, a file with the
    /// backend whose claim on it is the strongest, to its pages or, for a file that holds files, to a container;
    /// one whose backend defers opening it, when it is gone into, on the openers' threads, as a
    /// tile's file is. Or why it can't be shown.
    fn link(&self, local: &link::Local) -> Result<Item, String> {
        let (path, directory) = match local {
            link::Local::File(path) => (path, false),
            link::Local::Directory(path) => (path, true),
        };
        let path = path.to_str().ok_or("its path isn't UTF-8")?;
        let name = file_name(path);
        if directory {
            return Ok(Item::Container { name: format!("{name}/"), container: Rc::new(Directory::new(path)) });
        }
        let chosen = crate::source::choose(path, self.backends)?;
        match self.file(Some(chosen), &name, true)? {
            Some((_, item)) => Ok(item),
            None => Err(format!("{path}: not a file {} shows", crate::NAME)),
        }
    }

    /// What the backends' pictures were refused for want of the reader's consent, not yet given
    /// ([`Backend::refused`]).
    pub(super) fn refused(&self) -> Vec<crate::source::Consent> {
        self.backends.iter().flat_map(|backend| backend.refused()).collect()
    }

    /// What the backends couldn't run for a document's pictures for want of a program
    /// ([`Backend::not_run`]).
    pub(super) fn not_run(&self) -> Vec<String> {
        self.backends.iter().flat_map(|backend| backend.not_run()).collect()
    }

    /// A job that opens the file at `path` again, as a file shown alone is opened, laid out for
    /// `room`: for the file on screen once it has changed on disk (`r`). The backend is chosen
    /// again, from what the file starts with now. A file that now holds files, or has no pages,
    /// is the job's error; so is a panic in its backend. With it, where the job finds the file on
    /// disk: where `path` leads now, which a link given a new target changes.
    fn reload(&self, path: String, room: Room) -> (Job, Placed) {
        let (backends, options) = (self.backends.to_vec(), self.alone.owned());
        let placed = Placed::default();
        let place = placed.clone();
        let job: Job = Box::new(move || {
            let open = || -> Result<Box<dyn Source + Send>, String> {
                let (backend, input) = crate::source::choose(&path, &backends)?;
                let _ = place.set(OnDisk::of(backend, &input));
                match backend.open_at(input, &options.parsed(), room)? {
                    Opened::Pages(source) if source.pages() == 0 => Err(format!("{path}: no pages to show")),
                    Opened::Pages(source) => Ok(source),
                    Opened::Files(_) => Err(format!("{path}: it holds files now, so it is no longer shown as pages")),
                }
            };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(open)).unwrap_or_else(|_| Err(format!("{path}: it couldn't be opened again")))
        });
        (job, placed)
    }

    /// A file that asked for the reader's consent, now given, opened again by `again` for `room`
    /// ([`Consent::again`](crate::source::Consent)): one held in another, which has no path.
    pub(super) fn reopen(&self, again: crate::source::Reopener, room: Room) -> Job {
        let options = self.alone.owned();
        Box::new(move || {
            let open = || again(&options.parsed(), room);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(open)).unwrap_or_else(|_| Err("it couldn't be opened again".into()))
        })
    }

    /// The file `chosen`, with the backend that opens it, as a tile called `name`: opened to all
    /// its pages, or for a file that holds files, to a container of them; or if `defer` and the
    /// backend says what it costs is better spent later, not opened until its tile is wanted. A file
    /// no backend opens, `None`, is none. `defer` says the file is one of a list, laid out for the
    /// preview's room; alone, it is laid out for the window's.
    fn file(&self, chosen: Option<(&'static dyn Backend, Input)>, name: &str, defer: bool) -> Chosen {
        let Some((backend, input)) = chosen else { return Ok(None) };
        let path = input.path.clone();
        let room = if defer { self.preview } else { self.room };
        // Asked before the input is consumed, which it is opened through.
        let why = crate::source::why(self.backends, &input);
        let on_disk = OnDisk::of(backend, &input);
        let input = match input.deferred_by(backend).filter(|_| defer) {
            Some(deferred) => match input.later() {
                Ok(file) => {
                    let later = Later::new(file, path, deferred.settings, backend, self.owned.clone(), self.openers.clone(), room);
                    return Ok(Some((backend, Item::Later { name: name.to_owned(), later: Rc::new(later), on_disk, why })));
                }
                // A pipe, which can't be read twice.
                Err(input) => *input,
            },
            None => input,
        };
        let options = if defer { self.options } else { self.alone };
        // A list's tile is its first page, whatever the settings: opened whole when gone into.
        let opened = if defer { backend.open_tile(input, options, room) } else { backend.open_at(input, options, room) };
        let item = match opened? {
            Opened::Files(container) => Item::Container { name: format!("{name}/"), container },
            Opened::Pages(source) if source.pages() == 0 => return Err(format!("{path}: no pages to show")),
            Opened::Pages(source) => {
                let source: Box<dyn Source> = source;
                Item::File(Pages { why, ..Pages::all(Rc::from(source), name.to_owned(), on_disk) })
            }
        };
        Ok(Some((backend, item)))
    }
}

/// `count` of `unit`, in words: `1 page`, `3 pages`.
fn counted(count: usize, unit: &str) -> String {
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// How often a container being read or opened says how far it has got.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// How long listing a container takes before it says how far it has got.
const PROGRESS_AFTER: Duration = Duration::from_millis(300);

/// What a container still reading itself has got to: `reading photos.tar.gz… 40%`.
pub(super) fn reading(name: &str, read: u64, of: Option<u64>) -> String {
    match of.filter(|of| *of > 0) {
        Some(of) => format!("reading {name}… {}%", read.saturating_mul(100).checked_div(of).unwrap_or(0).min(100)),
        None => format!("reading {name}… {} MB", read >> 20),
    }
}

/// What opening a container's files has got to: `opening photos.tar.gz… 120 of 500`.
pub(super) fn opened(name: &str, (done, of): (usize, usize)) -> String {
    format!("opening {name}… {done} of {of}")
}

/// Says on stderr, over and over on one line, how far listing a container has got: once it has
/// taken [`PROGRESS_AFTER`], when stderr is a terminal. Gone once done.
struct Progress {
    since: Instant,
    said: bool,
}

impl Progress {
    fn new() -> Self {
        Self { since: Instant::now(), said: false }
    }

    fn say(&mut self, what: &str) {
        if self.since.elapsed() >= PROGRESS_AFTER && std::io::stderr().is_terminal() {
            let _ = write!(std::io::stderr().lock(), "\r\x1b[K{}: {}", crate::NAME, printable(what));
            self.said = true;
        }
    }

    fn done(&self) {
        if self.said {
            let _ = write!(std::io::stderr().lock(), "\r\x1b[K");
        }
    }
}

/// What [`Opener::open`] has found so far: the tiles, the backends that opened their files, the
/// files left out, with why, what else to say, and the directories on disk read, to look at.
#[derive(Default)]
pub(super) struct Found {
    pub(super) items: Vec<Item>,
    used: Vec<&'static dyn Backend>,
    pub(super) left_out: Vec<(String, String)>,
    pub(super) warnings: Vec<String>,
    pub(super) directories: Watched,
    /// Why each file given that couldn't be opened again, and kept its old item, couldn't: a list
    /// made again with one has not reloaded.
    pub(super) unreopened: Vec<String>,
    /// Whether more directories were read than are looked at, which is said once.
    unwatched: bool,
    /// Why a container couldn't be listed at all, the last one that couldn't: apart from one that
    /// holds nothing to show.
    pub(super) unlisted: Option<String>,
}

impl Found {
    /// The `directories` that listing the container at `path` read, to look at, as far as
    /// [`MAX_WATCHED`] for the whole list; past that, said once. `unwatched` says the container read
    /// more than it gave.
    fn watch(&mut self, path: &str, directories: Watched, unwatched: bool) {
        let room = MAX_WATCHED.saturating_sub(self.directories.len());
        if (unwatched || directories.len() > room) && !self.unwatched {
            self.unwatched = true;
            self.warnings.push(format!("{path}: {} looks for changes in the first {MAX_WATCHED} directories read, no more", crate::NAME));
        }
        self.directories.extend(directories.into_iter().take(room));
    }

    /// The file called `name`, as [`Opener::file`] opened it.
    fn file(&mut self, opened: Chosen, name: String) {
        match opened {
            Ok(Some((backend, item))) => {
                if !self.used.iter().any(|b| b.name() == backend.name()) {
                    self.used.push(backend);
                }
                self.items.push(item);
            }
            Ok(None) => {}
            Err(why) => self.left_out.push((name, why)),
        }
    }
}

/// The name of the file at `path`, without its directories, as the status line gives it.
fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// Says `warnings`, then why each of the files `left_out` was, on stderr.
fn warn(warnings: &[String], left_out: &[(String, String)]) {
    for warning in warnings.iter().chain(left_out.iter().map(|(_, why)| why)) {
        note(&format!("warning: {warning}"));
    }
}

/// What the reader is told about the files left out, if any, once the reasons were said: how
/// many, and the first one's name.
pub(super) fn left_out_note(files: &[(String, String)]) -> Option<String> {
    match files {
        [] => None,
        [(name, _)] => Some(format!("1 file left out: {name}")),
        [(name, _), ..] => Some(format!("{} files left out: {name}, …", files.len())),
    }
}

/// Refuses an option that none of `backends` takes, nor the viewer: it would do nothing for
/// `files`, which those backends open. A setting's option, of any backend `built`, is taken for any
/// file: the value holds for the whole run, and a file that hasn't the setting is shown as ever.
/// So is the option of a backend `built` that says its options apply to all
/// ([`Backend::options_apply_to_all`]).
fn takes_all(built: &[&dyn Backend], backends: &[&dyn Backend], options: &Parsed<'_>, files: &str) -> Result<(), String> {
    let setting = |name: &str| {
        built.iter().flat_map(|b| b.settings()).any(|s| s.option.name == name)
            || built.iter().filter(|b| b.options_apply_to_all()).flat_map(|b| b.options()).any(|o| o.name == name)
    };
    let takes = |name: &str| OPTIONS.iter().chain(backends.iter().flat_map(|b| b.options())).any(|o| o.name == name) || setting(name);
    let Some(name) = options.names().find(|name| !takes(name)) else { return Ok(()) };
    let names: Vec<&str> = backends.iter().map(|b| b.name()).collect();
    let (opens, verb) = match names.split_last() {
        Some((last, [])) => ((*last).to_string(), "opens"),
        Some((last, rest)) => (format!("{} and {last}", rest.join(", ")), "open"),
        None => ("nothing".into(), "opens"),
    };
    Err(format!("{name} doesn't apply to {files}, which {opens} {verb}"))
}

/// Whether stdout is a terminal that shows kitty images, or `--protocol kitty` says to trust it.
/// The environment answers for kitty and Ghostty; any other terminal is asked. Output that goes
/// elsewhere has no terminal to go by, and stops.
fn check_terminal(protocol: Protocol, tty: Option<&Tty>) -> Result<bool, CliError> {
    if protocol == Protocol::Kitty {
        return Ok(true);
    }
    if !std::io::stdout().is_terminal() {
        return Err(NOT_A_TERMINAL.into());
    }
    let var = |name| std::env::var(name).ok();
    if detect::env_says_kitty(var("TERM").as_deref(), var("TERM_PROGRAM").as_deref(), std::env::var_os("KITTY_WINDOW_ID").is_some()) {
        return Ok(true);
    }
    match tty {
        // One that takes no escape codes would show the question: it has its answer.
        Some(tty) if !term_says_plain() => Ok(ask_terminal(tty)?),
        _ => Ok(false),
    }
}

/// Whether `TERM` says the terminal takes no escape codes ([`detect::term_name_says_plain`]).
fn term_says_plain() -> bool {
    detect::term_name_says_plain(std::env::var("TERM").ok().as_deref())
}

/// The terminal, for pages drawn in text cells with `glyphs`. Only their shape needs the cell's
/// size, which is asked for as for images; its background is asked for when what is drawn depends
/// on it. Output to a file or a pipe has no terminal to ask: ASCII is plain text there, for logs
/// and mail and whatever else reads it, and blocks keep the colours the environment says, as they
/// are only of use shown later on a terminal.
fn text_terminal(glyphs: Glyphs, tty: Option<&Tty>, inside_tmux: bool, client: Option<&tmux::Client>) -> Terminal {
    let to_terminal = std::io::stdout().is_terminal();
    // One that takes no escape codes would show the questions, and it doesn't answer them.
    let tty = tty.filter(|_| inside_tmux || !term_says_plain());
    let var = |name| std::env::var(name).ok();
    let colours = match (glyphs, to_terminal) {
        (Glyphs::Ascii, false) => Colours::None,
        _ => {
            let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
            Colours::from_env(no_color, var("COLORTERM").as_deref(), var("TERM").as_deref(), client.is_some_and(|c| c.rgb))
        }
    };
    let mut style = Style { glyphs, colours, ground: Ground::Dark };
    if style.inks() && to_terminal {
        style.ground = tty.and_then(ask_light).map_or(Ground::Dark, |light| if light { Ground::Light } else { Ground::Dark });
    }
    let told = client.and_then(|c| c.cell).map(|(w, h)| Cell { w: f32::from(w), h: f32::from(h) });
    let cell = if inside_tmux { told } else { tty.and_then(ask_cell) };
    Terminal { output: Output::Text(style), cell, effort: PngEffort::Fast, files: false, local: true, values: Values::default(), dark: DARK_PAPER }
}

/// Whether the terminal's background is light, if it says.
fn ask_light(tty: &Tty) -> Option<bool> {
    let reply = ask(tty, detect::BACKGROUND_QUERY, |reply| detect::parse_background_reply(reply).done).ok()?;
    detect::parse_background_reply(&reply).light
}

/// The terminal's background colour, if it says.
fn ask_background(tty: &Tty) -> Option<[u8; 3]> {
    let reply = ask(tty, detect::BACKGROUND_QUERY, |reply| detect::parse_background_reply(reply).done).ok()?;
    detect::parse_background_reply(&reply).colour
}

/// Send the support query and read the answer.
fn ask_terminal(tty: &Tty) -> Result<bool, String> {
    let reply = ask(tty, detect::QUERY, |reply| detect::parse_reply(reply).done)?;
    Ok(detect::parse_reply(&reply).graphics)
}

/// The cell size, from the terminal, when its tty reports no pixel size: `docker exec` and
/// `kubectl exec` pass on rows and columns only. `None` when the tty reports pixels, stdout is
/// somewhere else, or the terminal doesn't say; tmux says for its client instead
/// ([`tmux_terminal`]).
fn ask_cell(tty: &Tty) -> Option<Cell> {
    let size = tty.size()?;
    if Cell::from_window(size.cols, size.rows, size.xpixel, size.ypixel).is_some() || !std::io::stdout().is_terminal() {
        return None;
    }
    let reply = ask(tty, detect::CELL_QUERY, |reply| detect::parse_cell_reply(reply).done).ok()?;
    detect::parse_cell_reply(&reply).cell.map(|(w, h)| Cell { w: f32::from(w), h: f32::from(h) })
}

/// Send `query` and read the answer until `done` says it is all there, or for [`QUERY_TIMEOUT`]
/// at most. Raw mode keeps the reply off the screen and hands it over without waiting for Enter.
fn ask(tty: &Tty, query: &[u8], done: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, String> {
    let _raw = tty.raw()?;
    tty.write_all(query)?;
    let deadline = Instant::now() + QUERY_TIMEOUT;
    let mut reply = Vec::new();
    while reply.len() < detect::MAX_REPLY {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let Some(bytes) = tty.read_timeout(left)? else { break };
        reply.extend_from_slice(&bytes);
        if done(&reply) {
            break;
        }
    }
    Ok(reply)
}

/// Inside tmux: ask tmux which terminal its client runs in (`TERM` names tmux itself), and
/// whether the pane passes escape codes through. A terminal not known to show images is the inner
/// `Err`, saying why, for text cells to go instead. When the pane doesn't pass them, `clv` stops,
/// though text cells would show: one command gets images, and it leaves the setting as it is
/// ([`tmux::passthrough`]).
fn tmux_terminal(protocol: Protocol, client: Result<tmux::Client, String>) -> Result<Result<Terminal, String>, CliError> {
    let to_terminal = std::io::stdout().is_terminal();
    if protocol == Protocol::Auto && !to_terminal {
        return Err(NOT_A_TERMINAL.into());
    }
    let colour = match tmux_colour(protocol, &client) {
        Ok(colour) => colour,
        Err(why) => return Ok(Err(why)),
    };
    match tmux::passthrough() {
        Ok(true) => {}
        // Nothing would show. Written elsewhere, the output may yet be shown where it is on.
        Ok(false) if to_terminal => return Err(tmux::passthrough_off().into()),
        Ok(false) => note(&format!("warning: {}", tmux::passthrough_off())),
        Err(e) => note(&format!("warning: couldn't check tmux's allow-passthrough ({e}); images may not show")),
    }
    let cell = client.ok().and_then(|c| c.cell).map(|(w, h)| Cell { w: f32::from(w), h: f32::from(h) });
    Ok(Ok(Terminal {
        output: Output::Tmux(colour),
        cell,
        effort: PngEffort::Fast,
        files: false,
        local: true,
        values: Values::default(),
        dark: DARK_PAPER,
    }))
}

/// The colour placeholder cells name images with, once the terminal outside tmux is known to
/// speak the protocol (or `--protocol kitty` says to trust it): 24-bit when tmux passes it
/// through unchanged, the 256-colour palette otherwise.
fn tmux_colour(protocol: Protocol, client: &Result<tmux::Client, String>) -> Result<IdColor, String> {
    match (protocol, client) {
        (Protocol::Auto, Err(e)) => Err(format!("inside tmux, but tmux didn't say which terminal it runs in ({e}); --protocol kitty tries anyway")),
        (Protocol::Auto, Ok(c)) if !detect::term_name_says_kitty(&c.termname) => {
            let name = if c.termname.is_empty() { "unknown" } else { &c.termname };
            Err(format!(
                "tmux runs in a terminal ({name}) not known to show images through the kitty graphics protocol \
                 (kitty and Ghostty are); --protocol kitty tries anyway"
            ))
        }
        (_, Ok(c)) if c.rgb => Ok(IdColor::Rgb),
        _ => Ok(IdColor::Indexed),
    }
}

/// `text` made safe to write to a terminal: no control characters, so none of the ESC, CSI or
/// OSC introducers that start escape sequences (a clipboard write, a title change, a graphics
/// command). Line breaks and tabs become spaces, the others U+FFFD. Everything a document or a
/// file name can shape goes through this on its way to the terminal.
pub(crate) fn printable(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            c if c.is_control() => '\u{FFFD}',
            c => c,
        })
        .collect()
}

/// `text` made safe to write to a terminal, its lines kept: each made [`printable`].
fn printable_lines(text: &str) -> String {
    text.lines().map(|line| printable(line) + "\n").collect()
}

/// A line on stderr that doesn't stop `clv`, made safe for the terminal.
fn note(line: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{}", printable(line));
}

/// Draw `pages` at the cursor, one row of them under another, like `cat`: as many to a row as the
/// pager shows at `zoom` from the first page, each row fitted the way the pager fits the reader's
/// row. A list's tiles come with `labels`, the names of `source`'s pages, each under its tile, as in
/// the pager. A page that fails is reported at the end; the others are still drawn. Inside tmux,
/// the ids of the images written to the terminal go into `sent`.
#[expect(clippy::too_many_arguments, reason = "each is a different part of what is printed, and where")]
fn print_pages(
    source: &dyn Source,
    pages: &[usize],
    labels: Option<&[String]>,
    zoom: Zoom,
    size: WindowSize,
    terminal: &Terminal,
    first_id: u64,
    sent: &mut Vec<u32>,
) -> Result<(), CliError> {
    let mut renderer = source.renderer()?;
    // The same cells the pager draws in: one row stays free for the shell prompt after the last page.
    let area = self::area(size, terminal.cell, terminal.output);
    let (cell, max_rows) = (area.cell, area.max_rows);
    let size_of = |i: usize| pages.get(i).and_then(|p| page_size(source, *p));
    let grid_at = |zoom: Zoom, start: usize| match labels {
        Some(_) => fit::tiles(zoom, pages.len(), area),
        None => fit::grid(zoom, pages.len(), start, size_of, area),
    };
    // Every row has as many pages as the first: `auto` decides once.
    let first = grid_at(zoom, 0);
    let zoom = if first.fit == Fit::Width { Zoom::Width } else { Zoom::PerRow(first.per_row) };
    let per_row = usize::from(first.per_row.max(1));
    let (mut failed, mut drawn_rows) = (Vec::new(), 0usize);
    let mut stdout = std::io::stdout().lock();
    for (row, chunk) in pages.chunks(per_row).enumerate() {
        let start = row.saturating_mul(per_row);
        let grid = grid_at(zoom, start);
        let mut printed = Vec::new();
        for (slot, &page) in (0u16..).zip(chunk) {
            let place = Area { cols: grid.cols, rows: grid.page_rows, cell, max_rows };
            // Printing waits for a file not opened yet: it is printed next.
            source.settle(page);
            let drawn = page_layout(source, page, grid.fit, place, terminal.output).and_then(|layout| {
                encode(&renderer.render(request(page, &layout, 0, terminal.values, terminal.dark)), &layout, terminal).map(|image| (layout, image))
            });
            match drawn {
                Ok((layout, image)) => {
                    if let Some(warning) = &image.warning {
                        note(&format!("warning: {warning}"));
                    }
                    let index = u64::try_from(start.saturating_add(usize::from(slot))).unwrap_or(u64::MAX);
                    printed.push(Printed { slot, index, layout, png: image.png, text: image.text });
                }
                Err(e) => failed.push(e),
            }
        }
        if printed.is_empty() {
            continue;
        }
        let mut out = Vec::new();
        // Rows of pages side by side, or of tiles, have a row between them, as in the pager.
        if drawn_rows > 0 && (grid.per_row > 1 || labels.is_some()) {
            out.extend(std::iter::repeat_n(b'\n', usize::from(fit::ROW_GAP)));
        }
        drawn_rows = drawn_rows.saturating_add(1);
        print_row(&mut out, &printed, grid, terminal.output, first_id);
        if let Output::Tmux(colour) = terminal.output {
            sent.extend(printed.iter().map(|p| colour.id(first_id.wrapping_add(p.index))));
        }
        if let Some(labels) = labels {
            let names = chunk.iter().map(|page| labels.get(*page).map_or("", String::as_str));
            let line: Vec<String> = names.map(|name| label(name, grid.cols)).collect();
            out.extend_from_slice(printable(line.join(&" ".repeat(usize::from(fit::GAP))).trim_end()).as_bytes());
            out.push(b'\n');
        }
        stdout.write_all(&out).and_then(|()| stdout.flush()).map_err(CliError::Stdout)?;
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join("; ").into()) }
}

/// A page of a printed row: its place in the row, its place in the list (which picks its image
/// id inside tmux), the cells it covers, and its image or its text.
struct Printed {
    slot: u16,
    index: u64,
    layout: Layout,
    png: Vec<u8>,
    text: Vec<Vec<u8>>,
}

/// Draw a row of printed pages, at least one, at the cursor where `grid` puts them, and leave the
/// cursor at the start of the line after it. A page alone in its row is drawn the way text is, the cursor and
/// the screen moving down with it, so a page taller than the window scrolls by. Pages side by side
/// go into a band of lines made first, each placed from the band's top with the cursor left
/// where it is; the band is never taller than the window, so going back up to it always works.
fn print_row(out: &mut Vec<u8>, row: &[Printed], grid: Grid, output: Output, first_id: u64) {
    // A tile is as tall as its place, which is never taller than the window.
    let alone = grid.per_row <= 1 && grid.label == 0;
    // Where a page goes in the band: across, and down to centre it in its place.
    let at = |p: &Printed| {
        let across = p.slot.saturating_mul(grid.cols.saturating_add(fit::GAP)).saturating_add(grid.cols.saturating_sub(p.layout.cols) / 2);
        if alone { (0, 0) } else { (across, grid.page_rows.saturating_sub(p.layout.rows) / 2) }
    };
    // A line of text for each row of cells, where the cells are text to tmux or to the terminal.
    let lines = if alone { row.first().map_or(0, |p| p.layout.rows) } else { grid.page_rows };
    match output {
        Output::Direct if alone => {
            for p in row {
                kitty::show_png(out, &p.png, p.layout.cols, p.layout.rows);
                out.push(b'\n');
            }
        }
        Output::Direct => {
            let band = grid.page_rows;
            out.extend(std::iter::repeat_n(b'\n', usize::from(band)));
            cursor_by(out, band, 'A');
            for p in row {
                let (x, y) = at(p);
                out.push(b'\r');
                cursor_by(out, x, 'C');
                cursor_by(out, y, 'B');
                kitty::show_png_in_place(out, &p.png, p.layout.cols, p.layout.rows);
                cursor_by(out, y, 'A');
            }
            cursor_by(out, band, 'B');
            out.push(b'\r');
        }
        Output::Tmux(colour) => {
            let id = |p: &Printed| colour.id(first_id.wrapping_add(p.index));
            for p in row {
                kitty::transmit(out, id(p), &p.png, Wrap::Tmux);
                kitty::place_virtual(out, id(p), p.layout.cols, p.layout.rows, Wrap::Tmux);
            }
            // The layout keeps rows and columns within the placeholders' table.
            lines_of_cells(out, row, lines, at, |out, p, cells| kitty::placeholder_row(out, id(p), colour, cells, p.layout.cols));
        }
        Output::Text(_) => lines_of_cells(out, row, lines, at, |out, p, cells| match p.text.get(usize::from(cells)) {
            Some(text) => {
                out.extend_from_slice(text);
                true
            }
            None => false,
        }),
    }
}

/// `lines` lines of text, each with every page of `row` that reaches it in its place (`at`, across
/// and down), as `write` writes its row of cells, saying whether it did.
fn lines_of_cells(
    out: &mut Vec<u8>,
    row: &[Printed],
    lines: u16,
    at: impl Fn(&Printed) -> (u16, u16),
    write: impl Fn(&mut Vec<u8>, &Printed, u16) -> bool,
) {
    for line in 0..lines {
        let mut written = 0u16;
        for p in row {
            let (x, y) = at(p);
            let Some(cells) = line.checked_sub(y).filter(|r| *r < p.layout.rows) else { continue };
            out.extend(std::iter::repeat_n(b' ', usize::from(x.saturating_sub(written))));
            if write(out, p, cells) {
                written = x.max(written).saturating_add(p.layout.cols);
            }
        }
        out.push(b'\n');
    }
}

/// Characters, as the terminal shows them one to a cell.
fn chars(text: &str) -> usize {
    text.chars().count()
}

/// `text` in at most `room` characters: whole, or its start and its end around `…`, the end the
/// longer, so names that differ only at the end (`IMG_2041.jpg`, `IMG_2042.jpg`) still differ.
fn cut(text: &str, room: usize) -> String {
    match cut_at(chars(text), room) {
        None => text.to_owned(),
        Some(_) if room == 0 => String::new(),
        Some((start, end)) => text.chars().take(start).chain(['…']).chain(text.chars().skip(end)).collect(),
    }
}

/// What [`cut`] keeps of `count` characters in `room`: `None` for all of them, else the characters
/// before `start` and from `end` on, around the `…`. In no room at all, it keeps nothing.
fn cut_at(count: usize, room: usize) -> Option<(usize, usize)> {
    if count <= room {
        return None;
    }
    let Some(kept) = room.checked_sub(1) else { return Some((0, count)) };
    let start = kept / 2;
    Some((start, count.saturating_sub(kept.saturating_sub(start))))
}

/// The characters `from` to `to` of `text`, as [`cut`] in `room` shows them: those it keeps, with a
/// `…` where it left some out between them.
fn shown_of(text: &str, room: usize, from: usize, to: usize) -> String {
    let Some((start, end)) = cut_at(chars(text), room) else { return text.chars().skip(from).take(to.saturating_sub(from)).collect() };
    let mut shown = String::new();
    for (at, c) in text.chars().enumerate().skip(from).take(to.saturating_sub(from)) {
        if at < start || at >= end {
            shown.push(c);
        } else if !shown.ends_with('…') {
            shown.push('…');
        }
    }
    shown
}

/// A tile's name as it goes under the tile, `cols` wide: cut to fit, in the middle of them.
fn label(name: &str, cols: u16) -> String {
    let cols = usize::from(cols);
    let name = cut(name, cols);
    let left = cols.saturating_sub(chars(&name)) / 2;
    format!("{}{name}{}", " ".repeat(left), " ".repeat(cols.saturating_sub(left).saturating_sub(chars(&name))))
}

/// Move the cursor `n` cells (`code`: `A` up, `B` down, `C` right); nothing for 0, which the
/// terminal would take as 1.
fn cursor_by(out: &mut Vec<u8>, n: u16, code: char) {
    if n > 0 {
        out.extend_from_slice(format!("\x1b[{n}{code}").as_bytes());
    }
}

/// Where this run's image ids start ([`IdColor::id`]): mixed from the clock and the process id,
/// so runs in the same terminal are unlikely to draw over each other's images.
fn fresh_index() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    now.as_secs().wrapping_mul(1_000_000_007) ^ u64::from(now.subsec_nanos()) ^ u64::from(std::process::id()).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// A page rendered for the terminal, as a PNG.
struct Image {
    /// What the terminal is sent: empty when the page is drawn as `text`.
    png: Vec<u8>,
    text: Vec<Vec<u8>>,
    /// Something the reader should know about the page, such as content left out.
    warning: Option<String>,
}

/// `source`'s `page`'s size, whether it is a natural one, and the largest scale it is shown at, if it
/// has one; `None` past its last page.
fn page_size(source: &dyn Source, page: usize) -> Option<Size> {
    source.size(page).map(|(w, h)| Size { w, h, natural: source.natural(page), largest: source.largest_scale(page) })
}

/// Where `source`'s `page` goes in `place`, and what it renders at for `output`. Errors name the
/// page.
fn page_layout(source: &dyn Source, page: usize, fit: Fit, place: Area, output: Output) -> Result<Layout, String> {
    let number = page.saturating_add(1);
    let size = page_size(source, page).ok_or_else(|| format!("no page {number}"))?;
    let layout = fit::layout(size, place.cols, place.rows, place.cell, fit, place.max_rows).map_err(|e| format!("page {number}: {e}"))?;
    Ok(output.rendering(layout, size))
}

/// The render of `page` at `layout`'s scale, with the settings at `values` and dark paper `dark`,
/// tagged so its result can be told from others.
fn request(page: usize, layout: &Layout, tag: u64, values: Values, dark: [u8; 3]) -> Request {
    Request { page, scale: layout.scale, tag, values, dark, tile: false, on_dark: false }
}

/// A rendered page as this terminal is sent it, a PNG or text, or why there is none. Errors name
/// the page.
fn encode(p: &Frame, layout: &Layout, terminal: &Terminal) -> Result<Image, String> {
    let warning = checked(p)?;
    match terminal.output {
        Output::Text(style) => Ok(Image { png: Vec::new(), text: cell_lines(p, layout, style)?, warning }),
        Output::Direct | Output::Tmux(_) => Ok(Image { png: png(p, terminal.effort)?, text: Vec::new(), warning }),
    }
}

/// A rendered page's pixels as a line of text for each row of cells `layout` gives it. Errors name
/// the page.
fn cell_lines(p: &Frame, layout: &Layout, style: Style) -> Result<Vec<Vec<u8>>, String> {
    let number = p.request.page.saturating_add(1);
    cells::lines(p.width, p.height, &p.rgba, layout.cols, layout.rows, style).map_err(|e| format!("page {number}: {e}"))
}

/// Why a page failed to render, or what the reader should know about it, if anything, in the
/// backend's words. Both name the page.
fn checked(p: &Frame) -> Result<Option<String>, String> {
    let number = p.request.page.saturating_add(1);
    if let Some(e) = &p.error {
        return Err(format!("page {number}: {e}"));
    }
    Ok((!p.warnings.is_empty()).then(|| format!("page {number}: {}", p.warnings.join("; "))))
}

/// A rendered page's pixels as a PNG. Errors name the page.
fn png(p: &Frame, effort: PngEffort) -> Result<Vec<u8>, String> {
    let number = p.request.page.saturating_add(1);
    encode::encode_png(p.width, p.height, &p.rgba, effort).map_err(|e| format!("page {number}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the status line shows of a message cut in its middle: what `cut` keeps of it, a `…`
    /// where it left some out.
    #[test]
    fn a_messages_part_shown_is_what_cut_keeps_of_it() {
        let said = "/word 1/3  Graphviz not run: A approves it";
        let message = (11, chars(said));
        assert_eq!(cut(said, 20), "/word 1/3…pproves it");
        assert_eq!(shown_of(said, 20, message.0, message.1), "…pproves it", "the name left out");
        assert_eq!(shown_of(said, 40, message.0, message.1), "Graphviz…t run: A approves it");
        assert_eq!(shown_of(said, 100, message.0, message.1), "Graphviz not run: A approves it", "whole");
        assert_eq!(cut(said, 0), "");
        assert_eq!(shown_of(said, 0, message.0, message.1), "…");
    }

    /// A setting declared as the documents' paper is: `auto` by the background.
    static THEME: Setting = crate::source::tests::cycled("theme", 'D', "--theme");
    /// One with numbers, and no `auto`.
    static WIDTH: Setting = Setting {
        numbers: Some(crate::source::Numbers { least: 20, most: 200, step: 4, unit: "" }),
        auto: None,
        named: &[crate::source::Named { name: "page", says: "as laid out" }],
        default: Value::Named("page"),
        ..crate::source::tests::cycled("width", 'w', "--width")
    };

    /// `auto` goes by the terminal's background: the value for a dark one, or for a light one, or
    /// the default where it doesn't say. Dark paper is a dark terminal's own colour.
    #[test]
    fn auto_says_where_a_setting_starts_by_the_background() {
        const OWN: [u8; 3] = [0x1E, 0x2E, 0x3E];
        const LIGHT: [u8; 3] = [0xFD, 0xF6, 0xE3];
        let start = |start, background| {
            let (values, dark) = starting(&[(&THEME, start)], background);
            (values.get("theme"), dark)
        };
        let (light, dark) = (Some(Value::Named("light")), Some(Value::Named("dark")));
        assert_eq!(start(Start::Auto, Some(OWN)), (dark, OWN), "a dark terminal: its own colour");
        assert_eq!(start(Start::Auto, Some(LIGHT)), (light, DARK_PAPER), "a light one");
        assert_eq!(start(Start::Auto, None), (light, DARK_PAPER), "one that doesn't say");
        assert_eq!(start(Start::Is(Value::Named("light")), Some(OWN)), (light, OWN), "turned, it has that colour to go to");
        assert_eq!(start(Start::Is(Value::Named("dark")), Some(OWN)), (dark, OWN));
        assert_eq!(start(Start::Is(Value::Named("dark")), Some(LIGHT)), (dark, DARK_PAPER), "not a light colour for dark paper");
        assert_eq!(start(Start::Is(Value::Named("dark")), None), (dark, DARK_PAPER));
    }

    /// A setting's option takes `auto` if it goes by the background, its named values and its
    /// numbers, and refuses anything else saying what it takes, made printable.
    #[test]
    fn a_settings_option_takes_what_it_declares() {
        assert_eq!(started(&THEME, "auto"), Ok(Start::Auto));
        assert_eq!(started(&THEME, "light"), Ok(Start::Is(Value::Named("light"))));
        assert_eq!(started(&THEME, "dark"), Ok(Start::Is(Value::Named("dark"))));
        assert_eq!(started(&THEME, "sepia"), Err("--theme: expected auto, light or dark, got sepia".into()));
        assert_eq!(started(&THEME, "72"), Err("--theme: expected auto, light or dark, got 72".into()));
        assert!(started(&THEME, "\x1b[2J").is_err_and(|e| !e.contains('\x1b')));
        assert_eq!(started(&WIDTH, "72"), Ok(Start::Is(Value::Number(72))));
        assert_eq!(started(&WIDTH, "20"), Ok(Start::Is(Value::Number(20))));
        assert_eq!(started(&WIDTH, "page"), Ok(Start::Is(Value::Named("page"))));
        assert_eq!(started(&WIDTH, "300"), Err("--width: expected page or 20–200, got 300".into()));
        assert!(started(&WIDTH, "19").is_err() && started(&WIDTH, "auto").is_err() && started(&WIDTH, "-4").is_err());
        let given = args(&["a.md", "--width", "72"]);
        let catalog = declaring(&DOCUMENT);
        let options = Parsed::parse(&given, &catalog).unwrap();
        let started: Vec<(&str, Start)> =
            starts(&[&THEME, &WIDTH], &options, &catalog).unwrap().into_iter().map(|(s, start)| (s.name, start)).collect();
        assert_eq!(started, [("theme", Start::Auto), ("width", Start::Is(Value::Number(72)))]);
    }

    /// The two settings of the tests, as a backend declares them.
    static DOCUMENT: [Setting; 2] = [THEME, WIDTH];

    /// The catalog of a build whose one backend declares `settings`.
    fn declaring(settings: &'static [Setting]) -> Catalog {
        let mut catalog = Catalog::of(OPTIONS);
        catalog.declare("tests", &[], settings);
        catalog
    }

    /// Where `setting` starts when its option is given `given`, read against a catalog that holds it.
    fn started(setting: &'static Setting, given: &str) -> Result<Start, String> {
        let catalog = declaring(std::slice::from_ref(setting));
        let given = args(&["a.md", setting.option.name, given]);
        let options = Parsed::parse(&given, &catalog).unwrap();
        starts(&[setting], &options, &catalog).map(|starts| starts[0].1)
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// The room the tests open files for: 80 × 23 cells of the cell assumed.
    const ROOM: Room = Room { cols: 80, rows: 23, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None };

    const PASSWORD: OptionSpec = OptionSpec {
        name: "--password",
        short: None,
        value: Some("PW"),
        help: "a password",
        alias: None,
        shape: Shape::Text,
        config: Settable::No("a secret"),
    };

    /// The viewer's options, and a backend's `--password`.
    fn parsed(given: &[String]) -> Parsed<'_> {
        Parsed::parse(given, &Catalog::of(&[OPTIONS, &[PASSWORD]].concat())).unwrap()
    }

    #[test]
    fn an_option_that_none_of_the_files_backends_takes_is_refused() {
        use crate::source::tests::{Fake, PDF};
        const LOCKED: Fake = Fake { name: "locked", shows: "PDFs", magic: b"%PDF-", options: &[PASSWORD], holds: false };
        const PNG: Fake = Fake { name: "png", shows: "images", magic: b"\x89PNG", options: &[], holds: false };
        let built: [&dyn Backend; 3] = [&LOCKED, &PNG, &PDF];
        let given = args(&["a.pdf", "--per-row", "2", "--password", "pw"]);
        assert_eq!(takes_all(&built, &[&LOCKED], &parsed(&given), "a.pdf"), Ok(()));
        assert_eq!(takes_all(&built, &[&PDF], &parsed(&given), "a.pdf"), Err("--password doesn't apply to a.pdf, which pdf-one opens".into()));
        let given_too = args(&["a.pdf", "--zoom", "2", "--no-pager"]);
        assert_eq!(takes_all(&built, &[&PDF], &parsed(&given_too), "a.pdf"), Ok(()), "the viewer's own apply to all");
        // Among several files, it is enough that one of them takes it.
        assert_eq!(takes_all(&built, &[&PNG, &LOCKED], &parsed(&given), "any of these files"), Ok(()));
        assert_eq!(
            takes_all(&built, &[&PNG, &PDF], &parsed(&given), "any of these files"),
            Err("--password doesn't apply to any of these files, which png and pdf-one open".into())
        );
    }

    /// The option of a backend that says its options apply to all is taken whatever the files, as a
    /// setting's is: `--approve-tools` for a Markdown document, whose blocks it may draw. Without
    /// the backend in the build, it is refused as one no backend takes.
    #[test]
    fn an_option_that_applies_to_all_is_taken_for_any_file() {
        use crate::source::tests::{Fake, ForAll, PDF};
        const APPROVE: OptionSpec = OptionSpec { name: "--approve", ..PASSWORD };
        static TOOLS: ForAll = ForAll(&[APPROVE]);
        const PNG: Fake = Fake { name: "png", shows: "images", magic: b"\x89PNG", options: &[], holds: false };
        let given = args(&["a.md", "--approve", "dot"]);
        let options = Parsed::parse(&given, &Catalog::of(&[OPTIONS, &[APPROVE]].concat())).unwrap();
        assert_eq!(takes_all(&[&TOOLS, &PDF], &[&PDF], &options, "a.pdf"), Ok(()));
        assert_eq!(takes_all(&[&TOOLS, &PNG, &PDF], &[&PNG, &PDF], &options, "any of these files"), Ok(()));
        assert!(takes_all(&[&PDF], &[&PDF], &options, "a.pdf").is_err(), "not this build's");
    }

    /// A setting's option is taken whatever the files: a PDF given `--theme dark` is shown as ever.
    /// Only a build without the setting refuses it, as an option it doesn't know.
    #[test]
    fn a_settings_option_is_taken_for_a_file_that_hasnt_the_setting() {
        use crate::source::tests::{Declaring, PDF};
        static DOCUMENTS: Declaring = Declaring(std::slice::from_ref(&THEME));
        let given = args(&["a.pdf", "--theme", "dark"]);
        let options = Parsed::parse(&given, &Catalog::of(&[OPTIONS, &[THEME.option]].concat())).unwrap();
        assert_eq!(takes_all(&[&PDF, &DOCUMENTS], &[&PDF], &options, "a.pdf"), Ok(()));
        assert_eq!(takes_all(&[&PDF, &DOCUMENTS], &[&PDF, &PDF], &options, "any of these files"), Ok(()));
        assert!(takes_all(&[&PDF], &[&PDF], &options, "a.pdf").is_err(), "not this build's");
        let built: [&dyn Backend; 2] = [&PDF, &DOCUMENTS];
        assert!(usage(&built).contains("   for PDFs:\n     --theme auto|light|dark"), "listed with its backend's options");
        assert_eq!(settings(&[&DOCUMENTS, &DOCUMENTS]).iter().map(|s| s.name).collect::<Vec<_>>(), ["theme"], "once");
    }

    /// Which formats have a setting is what their backends list, said together in the backends' order,
    /// each format once: two backends that declare a setting of one name share it, and the formats of
    /// both are said. A setting no format lists is said of none.
    #[test]
    fn the_formats_that_have_a_setting_are_those_their_backends_list() {
        use crate::source::tests::{Having, PDF};
        const TINT: Setting = crate::source::tests::cycled("tint", 't', "--tint");
        static DIAGRAMS: Having = Having(std::slice::from_ref(&THEME), &[("Diagram", &["theme"])]);
        static DOCUMENTS: Having =
            Having(&[THEME, TINT], &[("Print", &[]), ("Marked", &["theme", "tint"]), ("Hyper", &["theme"]), ("Marked", &["theme"])]);
        static UNLISTED: Having = Having(std::slice::from_ref(&TINT), &[("Plain", &[])]);
        let said = |backends: &[&dyn Backend]| having(backends);
        assert_eq!(said(&[&PDF, &DOCUMENTS]), [("theme", vec!["Marked", "Hyper"]), ("tint", vec!["Marked"])]);
        assert_eq!(said(&[&DIAGRAMS, &PDF, &DOCUMENTS]), [("theme", vec!["Diagram", "Marked", "Hyper"]), ("tint", vec!["Marked"])]);
        assert_eq!(said(&[&DOCUMENTS, &DIAGRAMS]).first(), Some(&("theme", vec!["Marked", "Hyper", "Diagram"])), "in the backends' order");
        assert_eq!(said(&[&DIAGRAMS]), [("theme", vec!["Diagram"])]);
        assert!(said(&[&PDF, &UNLISTED]).is_empty() && said(&[]).is_empty());
        // Said shortly: the first two, and that there are others; and as those that do what another
        // doesn't.
        let names = |backends: &[&dyn Backend]| having(backends).first().map(|(_, formats)| (shortly(formats), some_do(formats)));
        assert_eq!(names(&[&DIAGRAMS]), Some(("Diagram".to_owned(), "Diagram does".to_owned())));
        assert_eq!(names(&[&PDF, &DOCUMENTS]), Some(("Marked and Hyper".to_owned(), "Marked and Hyper do".to_owned())));
        assert_eq!(
            names(&[&DIAGRAMS, &PDF, &DOCUMENTS]),
            Some(("Diagram, Marked and others".to_owned(), "Diagram, Marked and others do".to_owned()))
        );
        assert_eq!((shortly(&[]), some_do(&[])), (String::new(), String::new()));
        assert_eq!(settings(&[&DIAGRAMS, &DOCUMENTS]).iter().map(|s| s.name).collect::<Vec<_>>(), ["theme", "tint"], "one setting, shared");
    }

    /// Among others or in a container, a backend's file may wait until its tile is wanted, its
    /// backend still counted for the options it takes. Alone it is shown at once, so opened at once.
    #[test]
    fn a_file_is_left_unopened_only_where_a_list_may_never_come_to_it() {
        use crate::source::tests::Fake;
        struct Deferring(Fake);
        impl Backend for Deferring {
            fn name(&self) -> &'static str {
                self.0.name()
            }
            fn shows(&self) -> &'static str {
                self.0.shows()
            }
            fn formats(&self) -> Vec<crate::source::Format> {
                self.0.formats()
            }
            fn credits(&self) -> &[&'static str] {
                self.0.credits()
            }
            fn options(&self) -> &'static [OptionSpec] {
                self.0.options()
            }
            fn claim(&self, path: &str, head: &[u8]) -> Option<crate::source::Claim> {
                self.0.claim(path, head)
            }
            fn open(&self, input: Input, options: &Parsed<'_>) -> Result<Opened, String> {
                self.0.open(input, options)
            }
            fn deferred(&self, path: &str, _head: &[u8]) -> Option<crate::source::Deferred> {
                Some(crate::source::Deferred { settings: if path.ends_with("dark.pdf") { &["theme"] } else { &[] } })
            }
        }
        static LATER: Deferring = Deferring(Fake { name: "later", shows: "PDFs", magic: b"%PDF-", options: &[], holds: false });
        let dir = std::env::temp_dir().join(format!("clview-deferred-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.pdf"), dir.join("dark.pdf"));
        std::fs::write(&a, b"%PDF-").unwrap();
        std::fs::write(&b, b"%PDF-").unwrap();
        let given = args(&[]);
        let options = parsed(&given);
        let backends: [&'static dyn Backend; 1] = [&LATER];
        let opener = Opener::new(&backends, &options, &options, ROOM, ROOM);
        let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
        let is_later = |shown: &Shown| shown.items.iter().map(|item| matches!(item, Item::Later { .. })).collect::<Vec<_>>();
        let several = opener.open(&[a, b], false).unwrap();
        assert_eq!(is_later(&several.shown), [true, true]);
        assert_eq!(several.shown.pages.source.settings(), ["theme"], "said unopened");
        assert_eq!(is_later(&opener.open(&[dir.to_str().unwrap()], false).unwrap().shown), [true, true]);
        let alone = opener.open(&[a], false).unwrap();
        assert!(!alone.shown.is_list());
        assert!(alone.shown.pages.source.settings().is_empty());
    }

    /// The room a file alone is laid out for as it opens is the window the tty says, before anything is
    /// asked of the terminal: its columns and its rows less the status line's, and its cell from the
    /// pixels it reports, else the one tmux told, else the one assumed; text cells asked for by name
    /// take their sampling cell, and inside tmux the placeholders bound the columns. Without a terminal
    /// it is the preview's, which a list's documents always get, at the cell the first takes. The same
    /// cells the pager draws its grid in, from one function.
    #[test]
    fn the_first_room_is_the_window_the_tty_says_and_a_lists_is_the_preview() {
        let size = |cols, rows, xpixel, ypixel| WindowSize { cols, rows, xpixel, ypixel };
        let (first, preview) = first_rooms(Some(size(120, 40, 1080, 920)), None, Protocol::Auto, false, None);
        assert_eq!(first, Room { cols: 120, rows: 39, cell_w: 9.0, cell_h: 23.0, gap: fit::GAP, per_row: None });
        assert_eq!(preview, Room { cols: 60, rows: 40, cell_w: 9.0, cell_h: 23.0, gap: fit::GAP, per_row: None });
        assert_eq!(first, room(area(size(120, 40, 1080, 920), None, Output::Direct)), "what the pager draws in");
        // No pixels: the cell tmux told, else the one assumed.
        let told = Cell { w: 8.0, h: 17.0 };
        let in_tmux = first_rooms(Some(size(120, 40, 0, 0)), Some(told), Protocol::Auto, true, None).0;
        assert_eq!(in_tmux, Room { cols: 120, rows: 39, cell_w: 8.0, cell_h: 17.0, gap: 2, per_row: None });
        let assumed = first_rooms(Some(size(120, 40, 0, 0)), None, Protocol::Kitty, false, None).0;
        assert_eq!(assumed, Room { cols: 120, rows: 39, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None });
        // Text cells: the sampling cell, the shape kept. Inside tmux: at most 297 columns.
        let text = first_rooms(Some(size(120, 40, 1200, 640)), None, Protocol::Text(Glyphs::Ascii), false, None).0;
        assert_eq!((text.cell_w, text.cell_h), (1.25, 2.0));
        assert_eq!(first_rooms(Some(size(400, 40, 0, 0)), None, Protocol::Auto, true, None).0.cols, kitty::MAX_CELLS);
        assert_eq!(first_rooms(Some(size(400, 40, 0, 0)), None, Protocol::Auto, false, None).0.cols, 400);
        // No terminal: the preview's, at the cell assumed.
        let (none, preview) = first_rooms(None, None, Protocol::Auto, false, None);
        assert_eq!(none, preview);
        assert_eq!(none, Room { cols: 60, rows: 40, cell_w: 10.0, cell_h: 20.0, gap: 2, per_row: None });
        // A window of one row still has a row of pages.
        assert_eq!(first_rooms(Some(size(80, 1, 0, 0)), None, Protocol::Auto, false, None).0.rows, 1);
    }

    #[test]
    fn the_reader_is_told_how_many_files_were_left_out_and_the_first_ones_name() {
        let file = |name: &str| (name.to_string(), format!("dir/{name}: no"));
        assert_eq!(left_out_note(&[file("a.txt"), file("b")]).as_deref(), Some("2 files left out: a.txt, …"));
    }

    /// A file that holds files (an archive) is a container: alone, a list of its files, as a
    /// directory alone; among others, a folder; recursing among others, its files, named from it.
    #[test]
    fn a_file_that_holds_files_is_listed_as_a_directory_is() {
        use crate::source::tests::{ARCHIVE, PDF};
        let dir = std::env::temp_dir().join(format!("clview-holds-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("book.arc.d/ch")).unwrap();
        for (name, bytes) in [("book.arc", &b"\0arc"[..]), ("book.arc.d/a.pdf", b"%PDF-"), ("book.arc.d/ch/b.pdf", b"%PDF-"), ("c.pdf", b"%PDF-")] {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let (book, c) = (dir.join("book.arc"), dir.join("c.pdf"));
        let (book, c) = (book.to_str().unwrap(), c.to_str().unwrap());
        let given = args(&[]);
        let options = parsed(&given);
        let opener = Opener::new(&[&PDF, &ARCHIVE], &options, &options, ROOM, ROOM);
        let names = |paths: &[&str], recurse: bool| {
            let shown = opener.open(paths, recurse).map_err(|e| e.to_string()).unwrap().shown;
            shown.items.iter().map(|item| item.name().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(names(&[book], false), ["a.pdf", "ch/"]);
        assert_eq!(names(&[book], true), ["a.pdf", "ch/b.pdf"]);
        assert_eq!(names(&[book, c], false), ["book.arc/", "c.pdf"]);
        assert_eq!(names(&[book, c], true), ["book.arc/a.pdf", "book.arc/ch/b.pdf", "c.pdf"]);
        // A file alone is its pages, not a list.
        assert!(!opener.open(&[c], false).map_err(|e| e.to_string()).unwrap().shown.is_list());
        // In a directory, a folder, even recursing.
        std::fs::remove_dir_all(dir.join("book.arc.d/ch")).unwrap();
        let top = dir.to_str().unwrap();
        assert_eq!(names(&[top], true), ["book.arc/", "book.arc.d/a.pdf", "c.pdf"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A list looks at [`MAX_WATCHED`] directories at most, the first ones read, whatever its
    /// listings gave, and says once that there were more.
    #[test]
    fn a_list_looks_at_the_first_directories_read_and_says_once_there_were_more() {
        let dirs =
            |from: usize, count: usize| -> Watched { (from..from + count).map(|n| (std::path::PathBuf::from(format!("/d{n}")), None)).collect() };
        let mut found = Found::default();
        found.watch("a", dirs(0, 1000), false);
        assert!(found.warnings.is_empty());
        found.watch("b", dirs(1000, 30), false);
        found.watch("c", dirs(2000, 5), true);
        assert_eq!(found.directories.len(), MAX_WATCHED);
        assert_eq!(found.directories.last().map(|(path, _)| path.clone()), Some(std::path::PathBuf::from("/d1023")));
        assert_eq!(found.warnings, [format!("b: clv looks for changes in the first {MAX_WATCHED} directories read, no more")]);
        let mut cut = Found::default();
        cut.watch("d", dirs(0, 3), true);
        assert_eq!((cut.directories.len(), cut.warnings.len()), (3, 1), "a listing that read more says so");
    }

    /// A container of `a.pdf`, `b.pdf` and `c.pdf` in `dir`, quickest opened in the order
    /// `quickest`, which records the files it opens.
    struct Ordered {
        dir: std::path::PathBuf,
        quickest: Vec<usize>,
        opened: std::cell::RefCell<Vec<String>>,
    }

    impl Container for Ordered {
        fn path(&self) -> &str {
            "ordered"
        }
        fn list(&self, _recurse: bool) -> Result<Listing, String> {
            let entries = ["a.pdf", "b.pdf", "c.pdf"].map(|name| crate::source::Listed { name: name.into(), container: None }).into();
            Ok(Listing { entries, quickest: self.quickest.clone(), ..Listing::default() })
        }
        fn open(&self, name: &str) -> Result<Input, String> {
            self.opened.borrow_mut().push(name.to_owned());
            crate::source::choose(self.dir.join(name).to_str().unwrap(), &[&crate::source::tests::PDF]).map(|(_, input)| input)
        }
        fn file_on_disk(&self, name: &str) -> Option<std::path::PathBuf> {
            Some(self.dir.join(name))
        }
    }

    /// A list made again keeps each item whose file is as it was, by its path and its stamp, and
    /// opens only the files that changed: the container is never asked for the others.
    #[test]
    fn an_unchanged_file_is_not_opened_again() {
        use crate::source::tests::PDF;

        let dir = std::env::temp_dir().join(format!("clview-unchanged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.pdf", "b.pdf", "c.pdf"] {
            std::fs::write(dir.join(name), b"%PDF-").unwrap();
        }
        let given = args(&[]);
        let options = parsed(&given);
        let opener = Opener::new(&[&PDF], &options, &options, ROOM, ROOM);
        let container = Rc::new(Ordered { dir: dir.clone(), quickest: Vec::new(), opened: std::cell::RefCell::default() });
        let made = |old: Old| {
            let mut making = opener.make(Recipe::Container(container.clone()), old);
            while !matches!(opener.make_on(&mut making, None), Made::Done) {}
            opener.made(making).0.items
        };
        let first = made(Old::default());
        assert_eq!(*container.opened.borrow(), ["a.pdf", "b.pdf", "c.pdf"]);
        container.opened.borrow_mut().clear();
        std::fs::write(dir.join("b.pdf"), b"%PDF-1.7").unwrap();
        let again = made(old(&first));
        assert_eq!(*container.opened.borrow(), ["b.pdf"], "only the file that changed");
        assert_eq!(again.iter().map(Item::name).collect::<Vec<_>>(), ["a.pdf", "b.pdf", "c.pdf"]);
        let source = |item: &Item| match item {
            Item::File(pages) => Rc::as_ptr(&pages.source).cast::<()>(),
            Item::Later { later, .. } => Rc::as_ptr(later).cast::<()>(),
            Item::Container { .. } => std::ptr::null(),
        };
        assert_eq!(source(&again[0]), source(&first[0]), "a.pdf kept, its source with it");
        assert_ne!(source(&again[1]), source(&first[1]), "b.pdf opened again");
        // A file gone is dropped; nothing else is opened.
        container.opened.borrow_mut().clear();
        std::fs::remove_file(dir.join("c.pdf")).unwrap();
        let after = made(old(&again));
        assert_eq!(*container.opened.borrow(), ["c.pdf"], "c.pdf, asked for, isn't there");
        assert_eq!(after.iter().map(Item::name).collect::<Vec<_>>(), ["a.pdf", "b.pdf"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A container's files are opened in the order it says is quickest (a compressed tar's, as they
    /// come in it), and shown in the order listed; an order that isn't each entry once is passed
    /// over.
    #[test]
    fn a_containers_files_are_opened_in_its_quickest_order() {
        use crate::source::tests::PDF;

        let dir = std::env::temp_dir().join(format!("clview-quickest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a.pdf", "b.pdf", "c.pdf"] {
            std::fs::write(dir.join(name), b"%PDF-").unwrap();
        }
        let given = args(&[]);
        let options = parsed(&given);
        let opener = Opener::new(&[&PDF], &options, &options, ROOM, ROOM);
        for (quickest, opened) in [(vec![2, 0, 1], ["c.pdf", "a.pdf", "b.pdf"]), (vec![0, 0, 1], ["a.pdf", "b.pdf", "c.pdf"])] {
            let container = Rc::new(Ordered { dir: dir.clone(), quickest, opened: std::cell::RefCell::default() });
            let mut found = Found::default();
            opener.list(&mut found, container.clone(), "", false);
            assert_eq!(*container.opened.borrow(), opened);
            assert_eq!(found.items.iter().map(Item::name).collect::<Vec<_>>(), ["a.pdf", "b.pdf", "c.pdf"]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn help_lists_the_options_each_backend_takes_then_the_formats_they_show_and_through_what() {
        use crate::source::tests::{Fake, PDF};
        use crate::source::{Claim, Format};
        /// A backend that shows `.0` through the libraries `.1`, in the formats `.2`, and opens
        /// nothing.
        struct Lists(&'static str, &'static [&'static str], &'static [Format]);
        impl Backend for Lists {
            fn name(&self) -> &'static str {
                "lists"
            }
            fn shows(&self) -> &'static str {
                self.0
            }
            fn formats(&self) -> Vec<Format> {
                self.2.to_vec()
            }
            fn credits(&self) -> &[&'static str] {
                self.1
            }
            fn options(&self) -> &'static [OptionSpec] {
                &[]
            }
            fn claim(&self, _path: &str, _head: &[u8]) -> Option<Claim> {
                None
            }
            fn open(&self, input: Input, _options: &Parsed<'_>) -> Result<Opened, String> {
                Err(input.path)
            }
        }
        const fn format(name: &'static str, extensions: &'static [&'static str]) -> Format {
            Format::of(name, extensions)
        }
        const LOCKED: Fake = Fake { name: "locked", shows: "locked PDFs", magic: b"%PDF-", options: &[PASSWORD], holds: false };
        const PICTURES: Lists = Lists(
            "images",
            &["lib-a"],
            &[
                format("PNG", &[]),
                format("TGA", &["tga", "icb", "vda", "vst"]),
                format("a format with a long name", &[]),
                format("another format with a long name", &["one", "two"]),
            ],
        );
        const MORE: Lists = Lists("images", &["lib-a", "lib-b"], &[format("PNG", &[]), format("WebP", &[])]);
        const NONE: Lists = Lists("nothing", &["lib-c"], &[]);
        const OWN: Lists = Lists("drawings", &[], &[format("SVG", &[])]);
        let help = usage(&[&LOCKED, &PDF, &NONE, &OWN, &PICTURES, &MORE]);
        // Under their heading, right after the words about clv.
        assert!(help.contains(&format!("\n\n{ABOUT}\n\nGeneral Options:\n  --pages ")), "{help}");
        // Aligned under the longest, `--protocol auto|kitty|blocks|ascii`.
        for option in OPTIONS {
            assert!(help.contains(&format!("\n  {:34}  {}\n", option.shown(), option.help)), "{help}");
        }
        // A backend's options further in, under what it shows, their help in the same column, and
        // nothing for one that takes none.
        assert!(help.contains(&format!("\n\n   for locked PDFs:\n     {:31}  a password\n\n", "--password PW")), "{help}");
        assert!(!help.contains("for PDFs:") && !help.contains("for images:") && !help.contains("no options"), "{help}");
        // An option that needs it widens the column, its indent counted.
        const LONG: OptionSpec = OptionSpec {
            name: "--a-rather-long-option-indeed",
            short: None,
            value: Some("VALUE"),
            help: "long",
            alias: None,
            shape: Shape::Text,
            config: Settable::Yes,
        };
        const TAKES_IT: Fake = Fake { name: "long", shows: "long things", magic: b"%PDF-", options: &[LONG], holds: false };
        let wide = usage(&[&TAKES_IT]);
        assert!(wide.contains("\n     --a-rather-long-option-indeed VALUE  long\n"), "{wide}");
        assert!(wide.contains(&format!("\n  {:38}  {}\n", OPTIONS[0].shown(), OPTIONS[0].help)), "{wide}");
        // Last, the formats, under what their backend shows and the libraries it credits: those of
        // backends that show the same together, each once, with the names a file of it goes by,
        // wrapped at 100 columns; no credit for a backend that credits none, and no row for one
        // that lists no format.
        let shown = help.split_once(&format!("\n\n{SHOWN}\n")).map_or("", |(_, shown)| shown);
        let images = format!(
            "  Images, by lib-a and lib-b: PNG, TGA (.tga .icb .vda .vst), a format with a long name,\n{}another format with a long name (.one .two), WebP\n",
            " ".repeat(30)
        );
        assert_eq!(
            shown,
            format!("  Locked PDFs, by locked: locked\n  PDFs, by pdf-one: pdf-one\n  Drawings: SVG\n{images}\n{MANUAL}\n{REPORT}\n"),
            "{help}"
        );
        assert!(!help.contains("lib-c"), "{help}");
        // The languages of the fenced blocks a format draws, after its extensions.
        assert_eq!(listed(&format("Diagram", &["dg", "diagram"]).fenced(&["dg"])), "Diagram (.dg .diagram, ```dg)");
        assert_eq!(listed(&format("Sums", &[]).fenced(&["sum", "calc"])), "Sums (```sum ```calc)");
        assert_eq!([by(&[]), by(&["a"]), by(&["a", "b"]), by(&["a", "b", "c"])], ["", ", by a", ", by a and b", ", by a, b and c"]);
        assert!(shown.lines().all(|line| line.chars().count() <= HELP_WIDTH), "{help}");
        // An item longer than a line has one to itself.
        let mut out = String::new();
        wrapped(&mut out, "Long:", &["x".repeat(HELP_WIDTH), "y".into()]);
        assert_eq!(out, format!("  Long: {},\n        y\n", "x".repeat(HELP_WIDTH)));
        let nothing = usage(&[]);
        let last = OPTIONS.last().map_or("", |option| option.help);
        assert!(
            nothing.contains(&format!(" {last}\n\nThis build has no backends, so it shows nothing.\n\n")) && !nothing.contains(SHOWN),
            "{nothing}"
        );
        // The options that say which config clv reads, and where it reads one when neither is given.
        assert!(
            help.contains(
                "\n  --config FILE                       read this config, not $XDG_CONFIG_HOME/clv/config.toml or ~/.config/clv/config.toml\n"
            ),
            "{help}"
        );
        assert!(help.contains("\n  --no-config                         read no config\n"), "{help}");
        assert!(help.contains(
            "\n  --generate-config                   write a config's template where clv reads one, or beside the config there, with its settings, and exit\n"
        ));
        assert!(help.contains("\n  --print-config                      print the config in effect, and exit\n"), "{help}");
    }

    #[test]
    fn nothing_written_out_can_start_an_escape_sequence() {
        // OSC 52 (a clipboard write), a title change, a kitty graphics command, 8-bit CSI and OSC.
        let hostile = "a\x1b]52;c;cHduZWQ=\x07b\x1b]0;title\x1b\\c\x1b_Ga=d\x1b\\d\u{9b}2J\u{9d}0;t\u{7}";
        let safe = printable(hostile);
        assert!(!safe.chars().any(char::is_control), "{safe:?}");
        assert!(safe.starts_with("a\u{FFFD}]52;c;cHduZWQ=\u{FFFD}b"), "{safe:?}");
        assert_eq!(printable("two\nlines\tand\r"), "two lines and ");
        assert_eq!(printable("rapport-été.pdf"), "rapport-été.pdf");
    }

    #[test]
    fn inside_tmux_the_client_terminal_decides() {
        let client = |termname: &str, rgb| Ok(tmux::Client { termname: termname.into(), rgb, cell: None });
        assert_eq!(tmux_colour(Protocol::Auto, &client("xterm-kitty", true)), Ok(IdColor::Rgb));
        assert_eq!(tmux_colour(Protocol::Auto, &client("xterm-ghostty", false)), Ok(IdColor::Indexed));
        let other = tmux_colour(Protocol::Auto, &client("xterm-256color", true));
        assert!(other.is_err_and(|e| e.contains("(xterm-256color)") && e.contains("--protocol kitty")));
        let unknown = tmux_colour(Protocol::Auto, &Err("tmux: not found".into()));
        assert!(unknown.is_err_and(|e| e.contains("tmux: not found")));
        // Trusted: whatever tmux says, or when it can't say.
        assert_eq!(tmux_colour(Protocol::Kitty, &client("xterm-256color", true)), Ok(IdColor::Rgb));
        assert_eq!(tmux_colour(Protocol::Kitty, &Err("tmux: not found".into())), Ok(IdColor::Indexed));
    }

    #[test]
    fn placeholders_limit_the_size_of_a_page() {
        assert_eq!(Output::Direct.limits(400), (400, u16::MAX));
        assert_eq!(Output::Tmux(IdColor::Rgb).limits(400), (297, 297));
        assert_eq!(Output::Tmux(IdColor::Rgb).limits(80), (80, 297));
    }

    /// tmux's session knows better than a pane's environment, which may be from another attach.
    #[test]
    fn inside_tmux_the_session_says_whether_the_terminal_is_over_ssh() {
        assert!(over_ssh(true, None));
        assert!(!over_ssh(false, None));
        assert!(!over_ssh(true, Some(false)));
        assert!(over_ssh(false, Some(true)));
    }

    /// Page 3 rendered with `warnings`, or failed with `error`.
    fn rendered(warnings: &[&str], error: Option<&str>) -> Frame {
        let request = Request { page: 2, scale: 1.0, tag: 0, ..Default::default() };
        let rgba = crate::source::Pixels::new(Vec::new());
        Frame {
            request,
            width: 0,
            height: 0,
            rgba,
            error: error.map(String::from),
            warnings: warnings.iter().map(|w| w.to_string()).collect(),
            again: false,
        }
    }

    #[test]
    fn a_page_says_everything_the_backend_warned_about() {
        assert_eq!(checked(&rendered(&[], None)), Ok(None));
        assert_eq!(checked(&rendered(&["a colour was guessed"], None)), Ok(Some("page 3: a colour was guessed".into())));
        assert_eq!(
            checked(&rendered(&["content was skipped", "a colour was guessed"], None)),
            Ok(Some("page 3: content was skipped; a colour was guessed".into()))
        );
        // A page that failed says only that.
        assert_eq!(checked(&rendered(&["a colour was guessed"], Some("no page box"))), Err("page 3: no page box".into()));
    }

    /// As text, a page keeps the cells it would have and renders four times over, and a picture
    /// renders what it has: nothing a reader can tell from the cells. A source past its last page
    /// has no layout.
    #[test]
    fn a_page_is_laid_out_from_its_sources_size() {
        struct Sizes(Vec<(f32, f32)>);
        impl Source for Sizes {
            fn pages(&self) -> usize {
                self.0.len()
            }
            fn size(&self, page: usize) -> Option<(f32, f32)> {
                self.0.get(page).copied()
            }
            fn natural(&self, page: usize) -> bool {
                page == 1
            }
            fn renderer(&self) -> Result<Box<dyn crate::source::Render + '_>, String> {
                Err("not here".into())
            }
            fn pool(&self, _threads: usize) -> Box<dyn crate::source::Pool> {
                Box::new(Idle)
            }
        }
        struct Idle;
        impl crate::source::Pool for Idle {
            fn set_queue(&self, _requests: Vec<Request>) {}
            fn try_recv(&self) -> Option<Frame> {
                None
            }
        }
        let source = Sizes(vec![(612.0, 792.0), (100.0, 100.0)]);
        let cell = Cell { w: 10.0, h: 20.0 };
        let window = Area { cols: 80, rows: 24, cell, max_rows: 24 };
        assert_eq!(page_layout(&source, 2, Fit::Page, window, Output::Direct).map(|_| ()), Err("no page 3".into()));
        let text = Output::Text(Style { glyphs: Glyphs::Blocks, colours: Colours::Rgb, ground: Ground::Dark });
        let sampled = Area { cell: text.fitting(cell), ..window };
        let page = page_layout(&source, 0, Fit::Page, sampled, text).unwrap();
        let once = fit::layout(page_size(&source, 0).unwrap(), 80, 24, sampled.cell, Fit::Page, 24).unwrap();
        assert_eq!((page.scale, page.cols, page.rows), (once.scale * cells::OVERSAMPLE, once.cols, once.rows));
        let small = page_layout(&source, 1, Fit::Page, sampled, text).unwrap();
        assert_eq!(small, fit::layout(page_size(&source, 1).unwrap(), 80, 24, sampled.cell, Fit::Page, 24).unwrap());
    }
}
