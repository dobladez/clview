//! The reader's config: a TOML file that sets options, by the names of the options catalog
//! ([`crate::args::Catalog`]), and binds keys to commands, by the names of the catalog of commands
//! ([`super::commands`]).
//!
//! clv reads `$XDG_CONFIG_HOME/clv/config.toml` when that variable holds an absolute path, and
//! `$HOME/.config/clv/config.toml` otherwise, on macOS too. `--config FILE` reads another file, and
//! `--no-config` none ([`Which`]). The file is untrusted input, as every file is: clv reads at most
//! [`MAX_SIZE`] of it, and whatever is wrong with it is an error that names the file and the line.
//!
//! The config is also written here, as text ([`written`]): the config in effect, for
//! `--print-config`, and with nothing set the template that `--generate-config` puts where there
//! is no config yet ([`generate`]). Where a config is there, `--generate-config` writes its own
//! lines in the template beside it, never over it ([`merge`]). clv writes a config at no other time.
//! Why TOML, and why the file is flat:
//! [ADR-0043](../../docs/adr/0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md).

use std::io::Read;
use std::path::{Path, PathBuf};

use toml::de::{DeTable, DeValue};

use super::commands::{self, Binding, Keymaps, Mode};
use super::keys::{self, Key};
use crate::args::{Arg, Catalog, Entry, Parsed, Settable, Shape};
use crate::source::{Data, Item, Setting, Table};

/// The most of a config that clv reads, in bytes: 1 MiB. A config of a few options and keys is a
/// few hundred bytes, and a larger file is refused before it is parsed.
pub(super) const MAX_SIZE: u64 = 1 << 20;

/// Where the config is, under the directory of configs.
const FILE: &str = "config.toml";

/// The table of the keys, at the top level, and its two tables of the keys of one keymap.
const KEYS: &str = "keys";
const KEYMAPS: [(&str, Mode); 2] = [("pages", Mode::Pages), ("list", Mode::List)];

/// What unbinds a key, in place of the name of a command.
pub(super) const NONE: &str = "none";

/// The line of a config that reads other files at its place, as if their lines were written there.
const IMPORT: &str = "import";

/// The most files that one `import` line names.
const MAX_IMPORTS: usize = 16;

/// The line of a config that names the file clv writes the settings changed in the pager to, when
/// the pager quits ([`super::autosave`]).
const AUTOSAVE_TO: &str = "autosave-to";

/// The most lines of the autosave file that clv says it left out, one by one: past them, one line
/// says how many more. A file of many lines that this build cannot read costs a few lines of
/// warning, never one for each.
const MAX_WARNINGS: usize = 10;

/// The file that a config saves to, and imports after its last option, when it leaves out its
/// `autosave-to` line and its `import` line: beside it.
pub(super) const AUTOSAVE_FILE: &str = "config-autosave.toml";

/// Why a line of an imported file is refused when it is no option: an import never leads to
/// another, and keys are the config's own.
const OPTIONS_ONLY: &str = "an imported file holds options only";

/// Which config to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which<'a> {
    /// The reader's own, where there is one: none is not an error.
    Own,
    /// `--config FILE`: this file, which must be there.
    File(&'a str),
    /// `--no-config`: none.
    None,
}

/// An option that a config sets: the option's name in the catalog (`--per-row`), its value as the
/// command line would give it (none for a flag), whether it is on (a flag set to `false` is not),
/// the line that sets it, and where that line is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Set {
    pub(super) name: &'static str,
    pub(super) value: Option<String>,
    pub(super) on: bool,
    pub(super) line: usize,
    pub(super) from: From,
}

/// Where the line of a [`Set`] is: in the config, above its `import` line (or in a config with
/// none), in the file at this place of `import`'s array, or in the config below the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum From {
    Above,
    Imported(usize),
    Below,
}

/// The `import` line of a config: the paths it names, as written, and its line, from 1. The line
/// is 0 where the config leaves it out and [`Config::read`] fills in its default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Import {
    pub(super) paths: Vec<String>,
    pub(super) line: usize,
}

/// What a config's `autosave-to` line says: a path as written, and its line, or `false`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AutosaveTo {
    Path(String, usize),
    Off,
}

/// The file that clv writes the settings changed in the pager to: as a message names it, as clv
/// opens it, from the directory of the config, and its place among the files that the config
/// imports, where it imports it: the last, which wins over what is read before it, and every
/// place, all left out of what the config gives without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Autosave {
    pub(super) shown: String,
    pub(super) path: PathBuf,
    pub(super) imported: Option<usize>,
    pub(super) places: Vec<usize>,
    /// The config that saves to it, which clv never writes ([`super::autosave::save`] checks it
    /// again at quit).
    pub(super) config: PathBuf,
}

/// A file that a config imports: its path as `import` writes it, as a message names it, and as clv
/// opens it, from the directory of the config. Listed whether or not it is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Imported {
    pub(super) written: String,
    pub(super) shown: String,
    pub(super) path: PathBuf,
}

/// What is wrong with a config, and on which line, where a line says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Wrong {
    pub(super) line: Option<usize>,
    pub(super) why: String,
}

impl Wrong {
    fn at(line: usize, why: impl Into<String>) -> Self {
        Self { line: Some(line), why: why.into() }
    }
}

/// A config as read: what it sets. One that was not read (none there, or `--no-config`) sets
/// nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Config {
    /// The file, as a message names it: `~/.config/clv/config.toml`. Empty where none was read.
    pub(super) file: String,
    /// The file's own name, as `--print-config` says what it gives: `config.toml`.
    pub(super) name: String,
    /// The options it sets, in the order clv reads them: the file's, with what the files it imports
    /// set at the place of its `import` line, in the order of the array.
    pub(super) options: Vec<Set>,
    /// The keys it binds, in the order of the file, as it writes them: the keymaps say which are
    /// keys and commands ([`super::commands::Keymaps::bound`]).
    pub(super) keys: Vec<Binding>,
    /// Its `import` line, if it has one, and the files that the line names.
    pub(super) import: Option<Import>,
    pub(super) imported: Vec<Imported>,
    /// Its `autosave-to` line, if it has one, and the file that clv writes to, if any.
    pub(super) autosave_to: Option<AutosaveTo>,
    pub(super) autosave: Option<Autosave>,
    /// What clv left out of the autosave file as it read it, each with the file and the line: said
    /// on stderr, and never a reason to stop.
    pub(super) warnings: Vec<String>,
    /// The tables that backends read ([`Catalog::tables`]), each by its name, as the file has it.
    pub(super) tables: Vec<(&'static str, Table)>,
}

impl Config {
    /// The config `which` says, read against `catalog`. Whatever is wrong is the error, which
    /// names the file, and the line where one says it: clv stops before it shows anything.
    ///
    /// A config that leaves out `autosave-to` saves to [`AUTOSAVE_FILE`] beside it, and one that
    /// leaves out `import` imports the file it saves to, after its last option: no config at all
    /// does both, where clv looks for one. `--no-config` reads nothing, so it saves nothing.
    pub(super) fn read(which: Which<'_>, catalog: &Catalog) -> Result<Self, String> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let (path, must) = match which {
            Which::None => return Ok(Self::default()),
            Which::File(path) => (PathBuf::from(path), true),
            Which::Own => match own(std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from), home.clone()) {
                Some(path) => (path, false),
                None => return Ok(Self::default()),
            },
        };
        Self::read_at(&path, must, home.as_deref(), catalog)
    }

    /// The config at `path`, which must be there, as [`Config::read`] reads it: the config that
    /// `--generate-config` brings up to the template, at the place where it writes one
    /// ([`place`]), whatever `--no-config` says.
    pub(super) fn read_from(path: &Path, catalog: &Catalog) -> Result<Self, String> {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Self::read_at(path, true, home.as_deref(), catalog)
    }

    /// The config at `path`, which `must` be there or else is one that sets nothing, with what it
    /// imports and saves to, as [`Config::read`] reads it; messages name a file from `home`.
    fn read_at(path: &Path, must: bool, home: Option<&Path>, catalog: &Catalog) -> Result<Self, String> {
        let path = path.to_path_buf();
        let file = shown(&path, home);
        // None there is a config that sets nothing, with the defaults of the two lines.
        let text = load(&path, must).map_err(|why| format!("{file}: {why}"))?.unwrap_or_default();
        let config = Self::parse(&text, catalog).map_err(|wrong| said(&file, &wrong))?;
        let name = path.file_name().map_or_else(|| file.clone(), |name| name.to_string_lossy().into_owned());
        let mut config = Self { file, name, ..config };
        config.autosave = config.autosave_at(&path, home)?;
        if config.import.is_none()
            && let Some(written) = config.saved_as()
        {
            config.import = Some(Import { paths: vec![written], line: 0 });
        }
        config.read_imports(&path, home, catalog)?;
        Ok(config)
    }

    /// The path of the file that the config saves to, as its `autosave-to` line writes it, or the
    /// default's; none with `autosave-to = false`.
    fn saved_as(&self) -> Option<String> {
        match &self.autosave_to {
            Some(AutosaveTo::Path(written, _)) => Some(written.clone()),
            Some(AutosaveTo::Off) => None,
            None => Some(AUTOSAVE_FILE.to_owned()),
        }
    }

    /// The file that the config at `path` saves to, from its `autosave-to` line. One that names the
    /// config itself is refused, with the line.
    fn autosave_at(&self, path: &Path, home: Option<&Path>) -> Result<Option<Autosave>, String> {
        let Some(written) = self.saved_as() else { return Ok(None) };
        let at = path.parent().unwrap_or(Path::new("")).join(&written);
        if same_file(&at, path) {
            let line = if let Some(AutosaveTo::Path(_, line)) = &self.autosave_to { Some(*line) } else { None };
            return Err(said(&self.file, &Wrong { line, why: format!("{AUTOSAVE_TO}: {written} is this config: name another file") }));
        }
        Ok(Some(Autosave { shown: shown(&at, home), path: at, imported: None, places: Vec::new(), config: path.to_path_buf() }))
    }

    /// The files that the config at `path` imports, read against `catalog`, their options put at
    /// the place of its `import` line. A path is relative to the config's directory, as clv opened
    /// it. A file that is not there sets nothing, and says nothing. Whatever else is wrong with one
    /// is the error, which names that file.
    fn read_imports(&mut self, path: &Path, home: Option<&Path>, catalog: &Catalog) -> Result<(), String> {
        let Some(import) = &self.import else { return Ok(()) };
        let dir = path.parent().unwrap_or(Path::new(""));
        let mut read = Vec::new();
        for (at, written) in import.paths.iter().enumerate() {
            // A whole path takes the place of the directory.
            let path = dir.join(written);
            let shown = shown(&path, home);
            let autosave = self.autosave.as_mut().filter(|autosave| same_file(&path, &autosave.path));
            let sets = match (load(&path, false), autosave) {
                // The autosave file, which clv wrote: what is wrong with it is left out, and said.
                // What is wrong with it is said once, at its first place.
                (Ok(text), Some(autosave)) => {
                    let first = autosave.places.is_empty();
                    autosave.imported = Some(at);
                    autosave.places.push(at);
                    let (sets, warnings) = text.map(|text| leniently(&text, catalog, &shown)).unwrap_or_default();
                    if first {
                        self.warnings.extend(warnings);
                    }
                    sets
                }
                (Err(why), Some(autosave)) => {
                    if autosave.places.is_empty() {
                        self.warnings.push(format!("{shown}: {why}: left out, and written again at quit"));
                    }
                    autosave.imported = Some(at);
                    autosave.places.push(at);
                    Vec::new()
                }
                (Ok(Some(text)), None) => Self::part(&text, catalog, true).map_err(|wrong| said(&shown, &wrong))?.options,
                (Ok(None), None) => Vec::new(),
                (Err(why), None) => return Err(format!("{shown}: {why}")),
            };
            read.extend(sets.into_iter().map(|set| Set { from: From::Imported(at), ..set }));
            self.imported.push(Imported { written: written.clone(), shown, path });
        }
        let below = self.options.iter().position(|set| set.from == From::Below).unwrap_or(self.options.len());
        self.options.splice(below..below, read);
        Ok(())
    }

    /// This config without what the autosave file sets: what the reader's own files give.
    pub(super) fn without_autosave(&self) -> Self {
        let places = self.autosave.as_ref().map(|autosave| autosave.places.as_slice()).unwrap_or_default();
        let read = |set: &&Set| matches!(set.from, From::Imported(at) if places.contains(&at));
        let options = self.options.iter().filter(|set| !read(set)).cloned().collect();
        Self { options, ..self.clone() }
    }

    /// This config's own lines, as its file writes them: what the files that it imports set left
    /// out, and its `import` line only where the file writes one, not the default that
    /// [`Config::read`] fills in. What `--generate-config` writes in the template ([`merge`]).
    pub(super) fn own(&self) -> Self {
        let options = self.options.iter().filter(|set| !matches!(set.from, From::Imported(_))).cloned().collect();
        let import = self.import.clone().filter(|import| import.line > 0);
        Self { options, import, imported: Vec::new(), ..self.clone() }
    }

    /// Whether something read after the autosave file sets one of `names`: the config below its
    /// `import` line, or a file later in the array. Nothing, where the config does not import it.
    pub(super) fn read_after_autosave(&self, names: &[&str]) -> bool {
        let Some(read) = self.autosave.as_ref().and_then(|autosave| autosave.imported) else { return false };
        let after = |set: &Set| match set.from {
            From::Below => true,
            From::Imported(at) => at > read,
            From::Above => false,
        };
        self.options.iter().any(|set| names.contains(&set.name) && after(set))
    }

    /// What is wrong on `line` of this config, as the reader is told.
    pub(super) fn wrong(&self, line: usize, why: &str) -> String {
        said(&self.file, &Wrong::at(line, why))
    }

    /// What is wrong with what `set` sets, as the reader is told: in the file whose line it is.
    pub(super) fn wrong_with(&self, set: &Set, why: &str) -> String {
        said(self.file_of(set), &Wrong::at(set.line, why))
    }

    /// The file whose line `set` is, as a message names it.
    pub(super) fn file_of(&self, set: &Set) -> &str {
        match set.from {
            From::Imported(at) => self.imported.get(at).map_or(&self.file, |imported| &imported.shown),
            From::Above | From::Below => &self.file,
        }
    }

    /// Whether `a` and `b` are lines of one file: the config's own, above and below its `import`
    /// line, are.
    pub(super) fn one_file(a: &Set, b: &Set) -> bool {
        let file = |set: &Set| if let From::Imported(at) = set.from { Some(at) } else { None };
        file(a) == file(b)
    }

    /// `text` as a config, read against `catalog`: what its top level sets, the files that its
    /// `import` line names, and what `[keys]`, `[keys.pages]` and `[keys.list]` bind. The options
    /// below the `import` line are [`From::Below`] it; the files are not read here.
    pub(super) fn parse(text: &str, catalog: &Catalog) -> Result<Self, Wrong> {
        Self::part(text, catalog, false)
    }

    /// `text` as a config, or as a file that a config imports (`imported`), which holds options
    /// only: no `import` line, and no table, `[keys]` or another, whatever is in it.
    fn part(text: &str, catalog: &Catalog, imported: bool) -> Result<Self, Wrong> {
        let lines = Lines::of(text);
        let table = DeTable::parse(text).map_err(|e| Wrong { line: e.span().map(|span| lines.at(span.start)), why: e.message().to_owned() })?;
        // A table is kept in the order of its keys' names: the order of the file is by where each is.
        let mut entries: Vec<_> = table.get_ref().iter().collect();
        entries.sort_by_key(|(key, _)| key.span().start);
        let mut config = Self::default();
        for (key, value) in entries {
            let (name, at) = (key.get_ref().as_ref(), lines.at(key.span().start));
            if imported && holds_no_option(name, value.get_ref()) {
                return Err(Wrong::at(at, format!("{name}: {OPTIONS_ONLY}")));
            }
            if name == AUTOSAVE_TO {
                config.autosave_to = Some(autosave_to(value.get_ref(), at).map_err(|why| Wrong::at(at, format!("{AUTOSAVE_TO}: {why}")))?);
                continue;
            }
            if name == IMPORT {
                config.import = Some(Import { paths: imports(value.get_ref()).map_err(|why| Wrong::at(at, format!("{IMPORT}: {why}")))?, line: at });
                continue;
            }
            if let Some(declared) = catalog.tables().find(|table| *table == name) {
                let DeValue::Table(table) = value.get_ref() else { return Err(Wrong::at(at, format!("{name}: expected a table, [{name}.…]"))) };
                config.tables.push((declared, neutral(table, text, &lines, 0)));
                continue;
            }
            if name == KEYS {
                let DeValue::Table(keys) = value.get_ref() else { return Err(Wrong::at(at, format!("{KEYS}: expected a table of keys"))) };
                bindings(keys, None, text, &lines, catalog, &mut config.keys)?;
                continue;
            }
            // A line that binds a key, written above the tables: said, with where it goes.
            let binds = matches!(value.get_ref(), DeValue::String(_)) && keys::named(name).is_ok();
            let misplaced =
                |why: String| if binds && why == unknown(name) { format!("{why}: {name} is a key, and a key is bound under [{KEYS}]") } else { why };
            let entry = option(catalog, name).map_err(|why| Wrong::at(at, misplaced(why)))?;
            let wrong = |why: String| Wrong::at(at, format!("{name}: {why}"));
            let (value, on) = given(entry, value.get_ref(), text.get(value.span()).unwrap_or_default()).map_err(wrong)?;
            let from = if config.import.is_some() { From::Below } else { From::Above };
            config.options.push(Set { name: entry.spec.name, value, on, line: at, from });
        }
        // In the order of the file, whichever table each is in.
        config.keys.sort_by_key(|binding| binding.at);
        Ok(config)
    }
}

/// How deep a table that a backend reads is read: past it, a value is handed on as it is written.
const MAX_DEPTH: usize = 8;

/// `table`, a table of `text` that a backend reads, as the backend is handed it ([`Table`]): each key
/// in the order of the file, with its line, `depth` tables down.
fn neutral(table: &DeTable<'_>, text: &str, lines: &Lines, depth: usize) -> Table {
    let mut entries: Vec<_> = table.iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    Table(
        entries
            .into_iter()
            .map(|(key, value)| Item {
                key: key.get_ref().to_string(),
                line: lines.at(key.span().start),
                value: data(value.get_ref(), text.get(value.span()).unwrap_or_default(), text, lines, depth),
            })
            .collect(),
    )
}

/// `value`, written as `written` in `text`, as a backend is handed it ([`Data`]), `depth` tables down.
fn data(value: &DeValue<'_>, written: &str, text: &str, lines: &Lines, depth: usize) -> Data {
    if depth >= MAX_DEPTH {
        return Data::Other(written.to_owned());
    }
    match value {
        DeValue::String(string) => Data::Text(string.to_string()),
        DeValue::Integer(integer) => {
            i64::from_str_radix(integer.as_str(), integer.radix()).map_or_else(|_| Data::Other(written.to_owned()), Data::Integer)
        }
        DeValue::Boolean(on) => Data::Boolean(*on),
        DeValue::Array(items) => Data::Array(
            items.iter().map(|item| data(item.get_ref(), text.get(item.span()).unwrap_or_default(), text, lines, depth.saturating_add(1))).collect(),
        ),
        DeValue::Table(table) => Data::Table(neutral(table, text, lines, depth.saturating_add(1))),
        _ => Data::Other(written.to_owned()),
    }
}

/// The table `table`, called `path` (`tool.Graphviz`), as a config writes it: a line for its
/// header and one for each of its values, then each table in it, under its own header; each line
/// after `# ` where `commented`. A table of nothing but tables has no header of its own.
pub(super) fn table_written(path: &str, table: &Table, commented: bool) -> String {
    let start = if commented { "# " } else { "" };
    let (tables, values): (Vec<&Item>, Vec<&Item>) = table.0.iter().partition(|item| matches!(item.value, Data::Table(_)));
    let mut out = String::new();
    if !values.is_empty() || tables.is_empty() {
        out.push_str(&format!("{start}[{path}]\n"));
        for item in values {
            out.push_str(&format!("{start}{} = {}\n", key_written(&item.key), data_written(&item.value)));
        }
    }
    for item in tables {
        if let Data::Table(inner) = &item.value {
            out.push_str(&table_written(&format!("{path}.{}", key_written(&item.key)), inner, commented));
        }
    }
    out
}

/// The table `name` as [`written`] writes it, from the examples that a backend declares
/// (`template`, each a table) and the config's table of that name (`own`). The config's tables keep
/// their order, which can choose among them: of two external tools that claim a file alike, the
/// first runs. A table of the config's with an example's name, in any case (`[tool.graphviz]`),
/// goes in that example's place, where the order allows it, and no example is written beside it.
/// The other examples are written in their order, commented out, each before the config's tables
/// that come after it in the template. No line between them, as in the template, so a reader who
/// takes the `# ` from an example's lines has the file that clv writes.
fn tables_written(name: &str, template: &Table, own: Option<&Table>) -> String {
    let own = own.map_or(&[][..], |own| own.0.as_slice());
    // The place in the template of the example that an item of the config's takes the place of.
    let place = |item: &Item| match item.value {
        Data::Table(_) => template.0.iter().position(|example| example.key.eq_ignore_ascii_case(&item.key)),
        _ => None,
    };
    let taken: Vec<bool> = (0..template.0.len()).map(|at| own.iter().any(|item| place(item) == Some(at))).collect();
    // The examples from `from` up to `to` that no table of the config's takes the place of.
    let examples = |from: usize, to: usize| -> String {
        let examples = template.0.iter().zip(&taken).take(to).skip(from);
        examples.filter(|(_, taken)| !**taken).map(|(example, _)| table_written(name, &Table(vec![example.clone()]), true)).collect()
    };
    let (values, tables): (Vec<&Item>, Vec<&Item>) = own.iter().partition(|item| !matches!(item.value, Data::Table(_)));
    let mut out = String::new();
    if !own.is_empty() || !template.0.is_empty() {
        out.push('\n');
    }
    // A value of the table's own, under its header, before its tables.
    if !values.is_empty() {
        out.push_str(&table_written(name, &Table(values.into_iter().cloned().collect()), false));
    }
    let mut next = 0;
    for item in tables {
        if let Some(at) = place(item).filter(|at| *at >= next) {
            out.push_str(&examples(next, at));
            next = at.saturating_add(1);
        }
        out.push_str(&table_written(name, &Table(vec![item.clone()]), false));
    }
    out.push_str(&examples(next, template.0.len()));
    out
}

/// `data` as a config writes it.
fn data_written(data: &Data) -> String {
    match data {
        Data::Text(text) => quoted(text),
        Data::Integer(integer) => integer.to_string(),
        Data::Boolean(on) => on.to_string(),
        Data::Array(items) => format!("[{}]", items.iter().map(data_written).collect::<Vec<_>>().join(", ")),
        Data::Table(table) => {
            let items: Vec<String> = table.0.iter().map(|item| format!("{} = {}", key_written(&item.key), data_written(&item.value))).collect();
            format!("{{ {} }}", items.join(", "))
        }
        Data::Other(written) => written.clone(),
    }
}

/// Whether the line `name = value` of an imported file is one that no imported file may hold:
/// `import`, `autosave-to`, or a table, `[keys]` or another, whatever is in it.
pub(super) fn holds_no_option(name: &str, value: &DeValue<'_>) -> bool {
    [IMPORT, AUTOSAVE_TO, KEYS].contains(&name) || matches!(value, DeValue::Table(_))
}

/// What an `autosave-to` line's `value`, on line `at`, says: a path, or `false`.
fn autosave_to(value: &DeValue<'_>, at: usize) -> Result<AutosaveTo, String> {
    match value {
        DeValue::String(path) => Ok(AutosaveTo::Path(path.to_string(), at)),
        DeValue::Boolean(false) => Ok(AutosaveTo::Off),
        DeValue::Boolean(true) => Err("expected a path or false, got true".into()),
        _ => Err("expected a path or false".into()),
    }
}

/// `text`, the autosave file, read one option at a time against `catalog`: the options that it
/// sets, and what is left out, each said with the file (`shown`) and the line. A line that clv
/// cannot read (a name that this build does not know, a bad value, a line that no imported file may
/// hold) is left out, and the rest are read. Text that is not TOML is left out whole. clv wrote the
/// file, so nothing in it stops the reader.
pub(super) fn leniently(text: &str, catalog: &Catalog, shown: &str) -> (Vec<Set>, Vec<String>) {
    let lines = Lines::of(text);
    let table = match DeTable::parse(text) {
        Ok(table) => table,
        Err(e) => {
            let wrong = Wrong { line: e.span().map(|span| lines.at(span.start)), why: e.message().to_owned() };
            return (Vec::new(), vec![format!("{}: the file is left out, and written again at quit", said(shown, &wrong))]);
        }
    };
    let mut entries: Vec<_> = table.get_ref().iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    let (mut sets, mut warnings, mut more) = (Vec::new(), Vec::new(), 0usize);
    for (key, value) in entries {
        let (name, at) = (key.get_ref().as_ref(), lines.at(key.span().start));
        let read = match holds_no_option(name, value.get_ref()) {
            true => Err(format!("{name}: {OPTIONS_ONLY}")),
            false => option(catalog, name).and_then(|entry| {
                let (value, on) =
                    given(entry, value.get_ref(), text.get(value.span()).unwrap_or_default()).map_err(|why| format!("{name}: {why}"))?;
                Ok(Set { name: entry.spec.name, value, on, line: at, from: From::Above })
            }),
        };
        match read {
            Ok(set) => sets.push(set),
            Err(why) if warnings.len() < MAX_WARNINGS => warnings.push(format!("{}: left out", said(shown, &Wrong::at(at, why)))),
            Err(_) => more = more.saturating_add(1),
        }
    }
    if more > 0 {
        warnings.push(format!("{shown}: {more} more lines left out"));
    }
    // `pager` and `no-pager` both `true` in one file stop a config (`view::configured`): here the
    // later of the two is left out.
    let on = |name: &str| sets.iter().position(|set| set.name == name && set.on);
    if let (Some(pager), Some(no_pager)) = (on(super::PAGER), on(super::NO_PAGER))
        && pager.max(no_pager) < sets.len()
    {
        // In range, as just checked: `remove` can't panic.
        let later = sets.remove(pager.max(no_pager));
        warnings.push(format!("{}: left out", said(shown, &Wrong::at(later.line, "pager and no-pager are both true"))));
    }
    (sets, warnings)
}

/// Whether `a` and `b` name the same file: each followed through its links to the file it leads
/// to ([`target`]), the same device and inode where both are there, and otherwise the same place,
/// its directory as the system resolves it where that is there. So a link that leads nowhere is
/// the file it names, made or not.
pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let (a, b) = (target(a).unwrap_or_else(|_| a.to_path_buf()), target(b).unwrap_or_else(|_| b.to_path_buf()));
    match (std::fs::metadata(&a), std::fs::metadata(&b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => located(&a) == located(&b),
    }
}

/// Where `path` is, for [`same_file`] to compare a file that is not there: its directory as the
/// system resolves it, `..` and links in it undone, and its name; or the path made absolute where
/// the directory is not there either.
fn located(path: &Path) -> PathBuf {
    let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    match (std::fs::canonicalize(dir), path.file_name()) {
        (Ok(dir), Some(name)) => dir.join(name),
        _ => whole(path),
    }
}

/// The most links that [`target`] follows, one to the next: past them, a loop is likelier than a
/// chain of the reader's.
const MAX_LINKS: usize = 40;

/// The file that `path` leads to, when it is a symbolic link, or a link to one, and so on: each
/// link read where it is, a relative one from the link's own directory. Only the last part of each
/// path is followed, so the file found is the one a read of `path` reaches. `path` itself where it is
/// no link, or is not there. A link that leads nowhere leads to the path it names, where the file is
/// made. Past [`MAX_LINKS`] links, the error.
pub(super) fn target(path: &Path) -> std::io::Result<PathBuf> {
    let mut at = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        match std::fs::symlink_metadata(&at) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                let to = std::fs::read_link(&at)?;
                at = at.parent().map_or_else(|| to.clone(), |dir| dir.join(&to));
            }
            _ => return Ok(at),
        }
    }
    Err(std::io::Error::other("too many links"))
}

/// The paths of an `import` line's `value`: an array of strings, at most [`MAX_IMPORTS`] of them.
fn imports(value: &DeValue<'_>) -> Result<Vec<String>, String> {
    let expected = "expected an array of paths, each a string";
    let DeValue::Array(items) = value else { return Err(expected.into()) };
    if items.len() > MAX_IMPORTS {
        return Err(format!("expected at most {MAX_IMPORTS} paths, got {}", items.len()));
    }
    items.iter().map(|item| if let DeValue::String(path) = item.get_ref() { Ok(path.to_string()) } else { Err(expected.to_owned()) }).collect()
}

/// Into `into`, what the table `keys` binds in `mode` (`None`, in every keymap where the command
/// applies): each key and the name of its command, or [`NONE`], as written. The tables of the
/// keymaps, in the table of them all, are read in turn.
fn bindings(keys: &DeTable<'_>, mode: Option<Mode>, text: &str, lines: &Lines, catalog: &Catalog, into: &mut Vec<Binding>) -> Result<(), Wrong> {
    for (key, value) in keys.iter() {
        let (name, at) = (key.get_ref().as_ref(), key.span().start);
        let keymap = KEYMAPS.iter().find(|(keymap, _)| mode.is_none() && *keymap == name);
        // An option written under a table of keys, as a line added at the file's end is: said, with
        // where it goes. No key is called as an option is.
        if keymap.is_none() && catalog.options().any(|entry| entry.spec.key() == name) {
            return Err(Wrong::at(lines.at(at), format!("{name} is an option, not a key: write it above [{KEYS}], before the first table")));
        }
        match (value.get_ref(), keymap) {
            (DeValue::Table(keys), Some((_, mode))) => bindings(keys, Some(*mode), text, lines, catalog, into)?,
            (DeValue::String(command), _) => into.push(Binding { mode, key: name.to_owned(), command: command.to_string(), line: lines.at(at), at }),
            (other, _) => {
                let got: String = match other {
                    DeValue::Array(_) => "an array".to_owned(),
                    DeValue::Table(_) => "a table".to_owned(),
                    _ => text.get(value.span()).unwrap_or_default().chars().take(40).collect(),
                };
                return Err(Wrong::at(lines.at(at), format!("{name}: expected the name of a command or \"{NONE}\", got {got}")));
            }
        }
    }
    Ok(())
}

/// What a config's template starts with: how to read it. True of the config in effect as
/// `--print-config` writes it too, where a line that something set has no `#`.
const ABOUT: &str = "\
The config of clv. clv reads this file when it starts, and never changes it.

A line that starts with \"##\" is an explanation.
A line that starts with one \"#\" is an example: it shows the default.
To change a setting, remove the \"# \" from its line and edit the value.
A line that keeps its \"#\" changes nothing.";

/// How many `#` make a rule: the line above and below the title of each part of the template.
const RULE: usize = 78;

/// The titles of the template's parts: its options, its keys, and each of the three tables of
/// the keys.
const OPTIONS_TITLE: &str = "Options";
const KEYS_TITLE: &str = "Keys";
const BOTH_TITLE: &str = "Keys in the pages of a file and in a list";
const KEYMAP_TITLES: [&str; 2] = ["Keys in the pages of a file only", "Keys in a list only"];

/// What the template says under the title of the options.
const ABOUT_OPTIONS: &str = "An option on the command line wins over the same option here.";

/// What the template says above the `autosave-to` line.
const ABOUT_AUTOSAVE_TO: &str = "\
The file that clv writes when the pager quits: the settings that you changed
in the pager, where they differ from this file. clv never changes this file.
autosave-to = false saves nothing.
Takes a path, from the directory of this file, or false.";

/// What the template says above the `import` line.
const ABOUT_IMPORT: &str = "\
The files that clv reads here, as if their lines were written here: the file
that clv saves to, by default. An option above this line gives way to them.
To keep an option of yours whatever is saved, write it below this line.
Takes an array of paths, from the directory of this file.";

/// What the template says under the title of the keys.
const ABOUT_KEYS: &str = "\
Each line binds a key to a command: key = \"command\".
Write \"none\" in place of the command to unbind the key.
A key that you bind comes first among the keys of its command. The other keys stay.
A punctuation key needs quotes: \"/\" = \"search\".

The three lines in brackets start the tables of the keys. Leave them as they are.
  [keys]        binds a key in the pages of a file and in a list
  [keys.pages]  binds a key in the pages of a file only
  [keys.list]   binds a key in a list only

A config cannot change two bindings: ctrl-c always quits, and a number
before enter goes to that page or tile.";

/// The config in effect, as a config: the template that `--generate-config` writes, with what
/// `options` give and what `keymaps` bind in place of the defaults. Made from the two catalogs of
/// this build: every option that a config may set, under its help lines, and every key that a
/// config can write, under what its command does.
///
/// A line that sets something is `# name = value` when it is the default, an example for the
/// reader to take the `# ` from and edit, and has no `# ` when the config or the command line set
/// it, a flag set to `false` too. A line of explanation starts with `##`. The three lines that
/// start the tables of the keys are as they are, since an empty table sets nothing. So with
/// nothing set, the file sets nothing, and one `# ` taken away sets one thing.
///
/// Where `config` has an `import` line, the options are in two groups, above it and below it, as
/// they are read: below it what the command line set and what the config sets below the line, so
/// that the files imported don't win over them when the text is read back; above it the rest. A
/// value that an imported file set says so after it, with what the config gives without it.
pub(super) fn written(catalog: &Catalog, options: &Parsed<'_>, config: &Config, settings: &[&'static Setting], keymaps: &Keymaps) -> String {
    let mut out = String::new();
    help(&mut out, ABOUT);
    out.push('\n');
    banner(&mut out, OPTIONS_TITLE);
    help(&mut out, ABOUT_OPTIONS);
    let entries: Vec<&Entry> = catalog.options().filter(|entry| entry.spec.config == Settable::Yes).collect();
    let placed: Vec<(bool, String)> = entries.iter().map(|entry| option_written(catalog, entry, options, config)).collect();
    let mut order: Vec<usize> = (0..entries.len()).collect();
    // A count and a tile width in one group: the one that wins in a list goes after the other, so
    // that it wins again when the text is read back.
    let at = |name: &str| entries.iter().position(|entry| entry.spec.name == name);
    if let (Some(count), Some(width)) = (at(super::PER_ROW), at(super::TILE_WIDTH)) {
        let typed = |name: &str| options.stated(name) && !options.by_config(name);
        let both = options.stated(super::PER_ROW) && options.stated(super::TILE_WIDTH);
        let one_group = placed.get(count).map(|(below, _)| below) == placed.get(width).map(|(below, _)| below);
        let count_wins =
            !(typed(super::PER_ROW) && typed(super::TILE_WIDTH)) && options.first_of(&[super::PER_ROW, super::TILE_WIDTH]) == Some(super::PER_ROW);
        if both && one_group && count_wins && count < width {
            order.retain(|at| *at != count);
            let after = order.iter().position(|at| *at == width).map_or(order.len(), |at| at.saturating_add(1));
            order.insert(after, count);
        }
    }
    let group = |out: &mut String, below: bool| {
        for (_, text) in order.iter().filter_map(|at| placed.get(*at)).filter(|(under, _)| *under == below) {
            out.push('\n');
            out.push_str(text);
        }
    };
    group(&mut out, false);
    out.push('\n');
    help(&mut out, ABOUT_AUTOSAVE_TO);
    out.push_str(&match &config.autosave_to {
        Some(AutosaveTo::Path(path, _)) => format!("{AUTOSAVE_TO} = {}\n", quoted(path)),
        Some(AutosaveTo::Off) => format!("{AUTOSAVE_TO} = false\n"),
        None => format!("# {AUTOSAVE_TO} = {}\n", quoted(AUTOSAVE_FILE)),
    });
    out.push('\n');
    help(&mut out, ABOUT_IMPORT);
    // Set where the config sets it, or the default imports a file: an option below it has a line to
    // be below. Commented out only where nothing is imported, so that read back nothing is.
    out.push_str(&match &config.import {
        Some(import) => format!("{IMPORT} = [{}]\n", import.paths.iter().map(|path| quoted(path)).collect::<Vec<_>>().join(", ")),
        None => format!("# {IMPORT} = [{}]\n", quoted(AUTOSAVE_FILE)),
    });
    if config.import.is_some() {
        group(&mut out, true);
    }
    // The tables that backends read, after every option: a table's header ends the options. Each as
    // the config has it, among the examples that it has no table of, commented out.
    for (name, template) in catalog.templates() {
        let own = config.tables.iter().find(|(table, _)| table == name).map(|(_, table)| table);
        out.push_str(&tables_written(name, template, own));
    }
    out.push('\n');
    banner(&mut out, KEYS_TITLE);
    help(&mut out, ABOUT_KEYS);
    out.push('\n');
    out.push_str(&keys_written(settings, keymaps, &Keymaps::new(settings)));
    out
}

/// Option `entry` as [`written`] writes it, under its lines of help, and whether it goes below the
/// `import` line of `config`.
fn option_written(catalog: &Catalog, entry: &Entry, options: &Parsed<'_>, config: &Config) -> (bool, String) {
    let mut out = String::new();
    // Each line of help it has: a setting that two backends declare has one from each.
    let mut said: Vec<&str> = Vec::new();
    for other in catalog.entries().iter().filter(|other| other.spec.name == entry.spec.name) {
        if !said.contains(&other.spec.help) && !other.spec.help.is_empty() {
            said.push(other.spec.help);
        }
    }
    said.iter().for_each(|said| help(&mut out, said));
    let takes = if entry.is_flag() { "true or false".to_owned() } else { entry.takes() };
    help(&mut out, &format!("Takes {takes}."));
    let name = entry.spec.name;
    let (key, given) = (entry.spec.key(), options.stated(name));
    let written_as = |value: Option<&str>, on: bool| match (entry.is_flag(), value) {
        (true, _) => on.to_string(),
        (false, Some(value)) => value_written(entry, value),
        (false, None) => value_written(entry, &entry.default().unwrap_or_default()),
    };
    let value = written_as(options.value(name), options.has(name));
    // The config's line that the value in effect comes from, where it comes from the config.
    let read = (given && options.by_config(name)).then(|| config.options.iter().rposition(|set| set.name == name)).flatten();
    let set = read.and_then(|at| config.options.get(at));
    let below = config.import.is_some() && given && set.is_none_or(|set| set.from == From::Below);
    // From an imported file: which, and what the config gives without it, the value read before it
    // elsewhere than in that file, which may be imported at other places too.
    let comment = match set.map(|set| set.from) {
        Some(From::Imported(at)) => {
            let path = |place: usize| config.imported.get(place).map(|imported| imported.path.as_path());
            let elsewhere = |set: &&Set| match (set.from, path(at)) {
                (From::Imported(other), Some(this)) => path(other).is_none_or(|other| !same_file(other, this)),
                _ => true,
            };
            let before = read
                .and_then(|read| config.options.get(..read))
                .and_then(|before| before.iter().rev().filter(elsewhere).find(|set| set.name == name));
            let without = before.map_or_else(|| written_as(None, false), |set| written_as(set.value.as_deref(), set.on));
            let file = config.imported.get(at).map_or("", |imported| imported.written.as_str());
            format!("  # {}", super::printable(&format!("from {file}; {} gives {without}", config.name)))
        }
        _ => String::new(),
    };
    out.push_str(&format!("{}{key} = {value}{comment}\n", if given { "" } else { "# " }));
    (below, out)
}

/// Into `out`, the banner that starts a part of the template: a rule of [`RULE`] `#`, the part's
/// `title`, and a rule, so that a reader sees where each part starts. A rule starts with `##`, so
/// it is a line of explanation as the file says, and no setting's line.
fn banner(out: &mut String, title: &str) {
    let rule = "#".repeat(RULE);
    out.push_str(&format!("{rule}\n"));
    help(out, title);
    out.push_str(&format!("{rule}\n"));
}

/// Into `out`, `text` as lines of explanation: each after `## `, and an empty one as `##` alone,
/// so that no line ends with a space.
fn help(out: &mut String, text: &str) {
    for line in text.lines() {
        out.push_str(if line.is_empty() { "##" } else { "## " });
        out.push_str(line);
        out.push('\n');
    }
}

/// What the tables of the keys say of a command in a keymap: a key bound to it (or to `none`,
/// under the command that had the key), and whether the config set that; or that no key is bound
/// to it, by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Said {
    Bound { key: Key, to: String, set: bool },
    NoKey(String),
}

/// A [`Said`], with what `?` says of its command in its keymap.
struct Line {
    says: String,
    said: Said,
}

/// What the tables of the keys say of `mode`, in order: every key that a config can write, under
/// what its command does, in the groups that `?` lists the commands in. A key bound as it is by
/// default is not set. A key that the config binds is, and so is a key that it unbinds, written
/// `none` under the command that had it.
fn lines(mode: Mode, settings: &[&'static Setting], keymaps: &Keymaps, defaults: &Keymaps) -> Vec<Line> {
    let (now, default) = (keymaps.of(mode), defaults.of(mode));
    // `ctrl-c` always quits: no config writes it.
    let writable = |key: &Key| *key != Key::Interrupt;
    let mut lines = Vec::new();
    for (says, commands) in commands::groups(mode, settings, now) {
        for command in commands {
            let before = lines.len();
            for key in now.all(command).into_iter().filter(writable) {
                let said = Said::Bound { key, to: command.name(), set: default.alone(key) != Some(command) };
                lines.push(Line { says: says.clone(), said });
            }
            for key in default.all(command).into_iter().filter(writable) {
                if now.alone(key).is_none() {
                    lines.push(Line { says: says.clone(), said: Said::Bound { key, to: NONE.to_owned(), set: true } });
                }
            }
            if lines.len() == before {
                lines.push(Line { says: says.clone(), said: Said::NoKey(command.name()) });
            }
        }
    }
    lines
}

/// The three tables of the keys, as [`written`] writes them: `[keys]`, then one for each keymap.
///
/// A key that both keymaps bind alike is written once, under `[keys]`: the same key, the same
/// command or `none`, set or not in both. Every other key is under the table of its keymap. So a
/// key is in the file once where one line can say it (`q = "quit"`), and never both under `[keys]`
/// and under a keymap's table.
///
/// One thing keeps a key that both bind alike under the tables of the keymaps: the order of a
/// command's keys. clv reads the keys in the order of the file, and `[keys]` comes first. So of
/// the keys that the config binds to a command, only those that come first in both keymaps, in
/// the same order, go under `[keys]`. Then what is written reads back to the same keymaps.
///
/// The lines of the tables are never commented out: an empty table sets nothing, and a reader
/// who takes the `# ` from one key has bound that key.
fn keys_written(settings: &[&'static Setting], keymaps: &Keymaps, defaults: &Keymaps) -> String {
    let [pages, list] = [Mode::Pages, Mode::List].map(|mode| lines(mode, settings, keymaps, defaults));
    // The keys that the config binds to the command called `name`, in a keymap, in their order.
    let bound_again = |lines: &[Line], name: &str| -> Vec<Key> {
        let key = |line: &Line| match &line.said {
            Said::Bound { key, to, set: true } if to == name => Some(*key),
            _ => None,
        };
        lines.iter().filter_map(key).collect()
    };
    let alike = |said: &Said| match said {
        Said::Bound { key, to, set: true } if to != NONE => {
            let (ours, theirs) = (bound_again(&pages, to), bound_again(&list, to));
            let first = ours.iter().zip(&theirs).take_while(|(ours, theirs)| ours == theirs).count();
            ours.iter().take(first).any(|ours| ours == key)
        }
        said => pages.iter().any(|line| line.said == *said) && list.iter().any(|line| line.said == *said),
    };
    // Under `[keys]`, in the order of a file's pages, each under what `?` says in both keymaps.
    let both = pages.iter().filter(|line| alike(&line.said)).map(|line| {
        let other = list.iter().find(|other| other.said == line.said).map_or(line.says.as_str(), |other| other.says.as_str());
        let says = match other == line.says {
            true => vec![line.says.clone()],
            false => vec![format!("In the pages of a file: {}", line.says), format!("In a list: {other}")],
        };
        (says, &line.said)
    });
    // Under the table of a keymap, what is left, each under what `?` says there.
    fn only<'l>(lines: &'l [Line], alike: &dyn Fn(&Said) -> bool) -> Vec<(Vec<String>, &'l Said)> {
        lines.iter().filter(|line| !alike(&line.said)).map(|line| (vec![line.says.clone()], &line.said)).collect()
    }
    let mut out = table(BOTH_TITLE, KEYS.to_owned(), both.collect());
    for (((name, _), title), lines) in KEYMAPS.iter().zip(KEYMAP_TITLES).zip([&pages, &list]) {
        out.push('\n');
        out.push_str(&table(title, format!("{KEYS}.{name}"), only(lines, &alike)));
    }
    out
}

/// The table called `name` under the banner of its `title`, with `lines` in it, each under its
/// lines of help, said once for the lines that share them.
fn table(title: &str, name: String, lines: Vec<(Vec<String>, &Said)>) -> String {
    let mut out = String::new();
    banner(&mut out, title);
    out.push_str(&format!("[{name}]\n"));
    let mut last: Option<&Vec<String>> = None;
    for (says, said) in &lines {
        if last != Some(says) {
            out.push('\n');
            says.iter().for_each(|says| help(&mut out, says));
            last = Some(says);
        }
        match said {
            Said::Bound { key, to, set } => out.push_str(&format!("{}{} = \"{to}\"\n", if *set { "" } else { "# " }, key_written(&keys::name(*key)))),
            Said::NoKey(command) => help(&mut out, &format!("No key is bound to {command}.")),
        }
    }
    out
}

/// `value` of the option `entry` as a config writes it: a number as an integer, a named value as
/// a string. The number is the one that clv read ([`Entry::read`]), in base ten, never the text as
/// it was typed: `03` and `+3` are both 3 to clv, and TOML takes neither as that integer. A value
/// that the option doesn't take is written as a string, for clv to refuse when it reads it.
pub(super) fn value_written(entry: &Entry, value: &str) -> String {
    if entry.spec.shape == Shape::Names
        && let Ok(names) = crate::args::names(value)
    {
        return format!("[{}]", names.iter().map(|name| quoted(name)).collect::<Vec<_>>().join(", "));
    }
    match entry.read(value) {
        Ok(Arg::Number(number)) => number.to_string(),
        Ok(Arg::Named(named)) => quoted(named),
        _ => quoted(value),
    }
}

/// The name of a key as a config writes it: bare where it is letters, digits, `-` and `_` only,
/// and between quotes otherwise (`"/"`).
fn key_written(name: &str) -> String {
    let bare = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if bare { name.to_owned() } else { quoted(name) }
}

/// `text` as a TOML string, between quotes: `"` and `\` escaped, and a control character written
/// by its number.
fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Where `--generate-config` writes: the file `--config` names, or else the reader's own. Nowhere,
/// with no home to put one in.
pub(super) fn place(which: Which<'_>) -> Option<PathBuf> {
    match which {
        Which::File(path) => Some(PathBuf::from(path)),
        Which::Own | Which::None => own(std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from), std::env::var_os("HOME").map(PathBuf::from)),
    }
}

/// `path` whole, from the directory clv runs in where it is not: what `--generate-config` prints of
/// the file it wrote, so that the reader sees where the file is. The path as it is, where there is
/// no such directory to say.
pub(super) fn whole(path: &Path) -> PathBuf {
    match std::env::current_dir() {
        // Joined part by part, which leaves out a `.` on the way.
        Ok(here) if path.is_relative() => here.join(path).components().collect(),
        _ => path.to_path_buf(),
    }
}

/// Writes `template` to `path`, a config that is not there yet, and makes the directory when there
/// is none: `true`. It never writes over a file: `false` where something is there, a file, a
/// directory or a link, even one that leads nowhere. That is a config to [`merge`].
pub(super) fn generate(path: &Path, template: &str) -> Result<bool, String> {
    use std::io::Write;
    let named = path.display();
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{named}: can't make its directory ({})", e.kind()))?;
    }
    // Made only if nothing is there.
    let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(e) => return Err(format!("{named}: can't write it ({})", e.kind())),
    };
    file.write_all(template.as_bytes()).map_err(|e| format!("{named}: can't write it ({})", e.kind()))?;
    Ok(true)
}

/// The file beside the config at `path` that `--generate-config` writes the config to, brought up
/// to the template ([`merge`]): in the same directory, the config's name with `.new` before its
/// extension (`config.new.toml`, so that an editor still reads it as TOML), or at its end where it
/// has none (`clvrc.new`). The directory is that of `path` as named, so a link's own.
pub(super) fn beside(path: &Path) -> PathBuf {
    let mut name = path.file_stem().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(".new");
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

/// What [`merge`] did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Merged {
    /// The config is the text already: nothing written.
    Same,
    /// The file beside the config ([`beside`]) holds the text already: nothing written.
    There(PathBuf),
    /// The text written to the file beside the config.
    Written(PathBuf),
}

/// Writes `text`, the config at `path` brought up to the template, to the file beside it
/// ([`beside`]), never over the config. `config` is the config as read, for the files that it
/// imports and saves to. Nothing where the config is the text already, or the file beside it is.
/// Refused, with nothing written:
/// - a file beside it with other text, since it can be the reader's merge in progress, and one
///   that clv can't read as a config;
/// - a file beside it that the config imports, which may hold options only, or saves the pager's
///   settings to: a config there would stop the next run, or be written over;
/// - a text larger than [`MAX_SIZE`], which clv would refuse to read.
///
/// The text goes through a file of its own first ([`published`]).
pub(super) fn merge(path: &Path, config: &Config, text: &str) -> Result<Merged, String> {
    let old = load(path, true).map_err(|why| format!("{}: {why}", path.display()))?;
    if old.as_deref() == Some(text) {
        return Ok(Merged::Same);
    }
    let new = beside(path);
    let named = new.display();
    if let Some(merged) = held(&new, text)? {
        return Ok(merged);
    }
    if config.imported.iter().any(|imported| names(&imported.path, &new)) {
        return Err(format!("{named}: {} imports it, and a file that a config imports holds options only: nothing written", path.display()));
    }
    if config.autosave.as_ref().is_some_and(|autosave| names(&autosave.path, &new)) {
        return Err(format!("{named}: {} saves the pager's settings to it: nothing written", path.display()));
    }
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_SIZE {
        let most = MAX_SIZE >> 20;
        return Err(format!("{named}: it would be larger than {most} MiB, the most of a config that {} reads: nothing written", crate::NAME));
    }
    let metadata = std::fs::metadata(path).map_err(|e| format!("{}: can't read it ({})", path.display(), e.kind()))?;
    match published(&new, text, &metadata) {
        Ok(true) => Ok(Merged::Written(new)),
        // Another run linked its file first, since `held`: the same text is as good as written.
        Ok(false) => held(&new, text)?.ok_or_else(|| there(&new)),
        Err(Unpublished::Unwritten(e)) => Err(format!("{named}: can't write it ({})", e.kind())),
        Err(Unpublished::Unlinked(e)) => {
            Err(format!("{named}: can't write it: {} writes it through a hard link, which the file system refused ({})", crate::NAME, e.kind()))
        }
    }
}

/// What is at `new`, the file beside a config, against `text`: nothing (`None`), the text
/// (`Merged::There`), or other text, or a file that clv can't read as a config, refused.
fn held(new: &Path, text: &str) -> Result<Option<Merged>, String> {
    match load(new, false) {
        Ok(Some(held)) if held == text => Ok(Some(Merged::There(new.to_path_buf()))),
        Ok(Some(_)) => Err(there(new)),
        Ok(None) => Ok(None),
        Err(why) => Err(format!("{}: {why}", new.display())),
    }
}

/// The refusal of a file with other text at `new`, the file beside a config.
fn there(new: &Path) -> String {
    format!("{} is there already: move it or remove it, then run {} --generate-config again", new.display(), crate::NAME)
}

/// Whether `path`, a file that a config names, is `new`, which is not there: the same file, or,
/// where `path` is not there either, the same path in any case. A file system that ignores case
/// (APFS, as macOS formats it) opens the two as one file. Where it doesn't, a file that clv
/// refuses to write is another file, which costs nothing.
fn names(path: &Path, new: &Path) -> bool {
    let folded = |path: &Path| located(&target(path).unwrap_or_else(|_| path.to_path_buf())).to_string_lossy().to_lowercase();
    same_file(path, new) || (std::fs::metadata(path).is_err() && folded(path) == folded(new))
}

/// Why [`published`] wrote nothing: the staging file not written, or not linked to the new file's
/// name.
#[derive(Debug)]
enum Unpublished {
    Unwritten(std::io::Error),
    Unlinked(std::io::Error),
}

/// Writes `text` to `new`, a file that is not there, through a file of its own in the same
/// directory ([`staged`]). That file is written whole and synced, then linked to `new`, a link
/// that fails where something is there (`false`), a link that leads nowhere too. So a write cut
/// short, by an error or by a signal (`SIGXFSZ` past `ulimit -f`), leaves nothing at `new`. The
/// staging file is removed, whatever happens. The file gets the config's permissions and group
/// (`config`), as [`given_access`] says.
fn published(new: &Path, text: &str, config: &std::fs::Metadata) -> Result<bool, Unpublished> {
    use std::io::Write as _;
    use std::os::unix::fs::MetadataExt as _;
    let (staging, mut file) = staged(new).map_err(Unpublished::Unwritten)?;
    let written = file.write_all(text.as_bytes()).and_then(|()| given_access(&file, config.mode(), config.gid())).and_then(|()| file.sync_all());
    let linked = written.map_err(Unpublished::Unwritten).and_then(|()| match std::fs::hard_link(&staging, new) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(Unpublished::Unlinked(e)),
    });
    // This call made it, and `new`, once linked, holds the text without it.
    let _ = std::fs::remove_file(&staging);
    linked
}

/// The most names that [`staged`] tries.
const MAX_STAGED: usize = 100;

/// A file beside `new` to write it in first ([`published`]), made with `create_new`, read and
/// write for its owner alone: `.clv-<pid>`. The name is as short whatever the config's, so a config
/// whose name is as long as a file system takes has a staging file too. A run killed while it wrote
/// leaves it, so a later run of the same process id takes the next free count (`.clv-<pid>.1`).
fn staged(new: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    use std::os::unix::fs::OpenOptionsExt as _;
    for count in 0..MAX_STAGED {
        let mut staging = format!(".{}-{}", crate::NAME, std::process::id());
        if count > 0 {
            staging.push_str(&format!(".{count}"));
        }
        let staging = new.with_file_name(staging);
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&staging) {
            Ok(file) => return Ok((staging, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free name for a file to write it in"))
}

/// Gives `file`, the config brought up to the template, the config's permissions (`mode`) with read
/// and write for its owner, and the config's group (`group`). A new file takes the group of its
/// directory on macOS, and of the reader on Linux, and a table's `env` can hold a token. Where clv
/// can't give it the config's group, since the reader is not in that group, the group and others
/// get nothing. The umask plays no part: the file opens to no one that the config doesn't.
fn given_access(file: &std::fs::File, mode: u32, group: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let mode = mode & 0o777 | 0o600;
    let grouped = file.metadata()?.gid() == group || std::os::unix::fs::fchown(file, None, Some(group)).is_ok();
    file.set_permissions(std::fs::Permissions::from_mode(if grouped { mode } else { mode & 0o700 }))
}

/// `path` as one word of a shell's command line, for a command that a message gives the reader to
/// type ([`typed`]), with the reader's home from `HOME`.
pub(super) fn for_a_shell(path: &Path) -> Option<String> {
    typed(path, std::env::var_os("HOME").map(PathBuf::from).as_deref())
}

/// `path` as one word of a shell's command line, built from the path itself and not from how a
/// message shows it. As it is where it is one word, or else in single quotes. A path under `home`
/// starts with `~/`, before the quotes, so the shell reads the home there. A `~` of the path's own
/// is quoted, so it stays a `~`. A relative path that starts with `-` gets `./` before it, so a
/// command does not read it as an option. None for a path that a message can't show as the same
/// bytes: one that is not UTF-8, or that holds a control character, which [`super::printable`]
/// changes.
fn typed(path: &Path, home: Option<&Path>) -> Option<String> {
    let under = home.filter(|home| home.is_absolute() && path.is_absolute()).and_then(|home| path.strip_prefix(home).ok());
    let (before, rest) = match under {
        Some(rest) => ("~/", rest.to_str()?),
        None => {
            let whole = path.to_str()?;
            (if whole.starts_with('-') { "./" } else { "" }, whole)
        }
    };
    if rest.chars().any(char::is_control) {
        return None;
    }
    // No character that a shell reads as more than itself, where the word starts or anywhere.
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:@%+,".contains(c);
    if rest.chars().all(plain) { Some(format!("{before}{rest}")) } else { Some(format!("{before}'{}'", rest.replace('\'', "'\\''"))) }
}

/// `path` as a message names it: with `~` for the reader's home, where it is under it.
pub(super) fn named(path: &Path) -> String {
    shown(path, std::env::var_os("HOME").map(PathBuf::from).as_deref())
}

/// `wrong` in `file`, as the reader is told: `~/.config/clv/config.toml:3: width: expected window
/// or 20–200, got 300`.
fn said(file: &str, wrong: &Wrong) -> String {
    match wrong.line {
        Some(line) => format!("{file}:{line}: {}", wrong.why),
        None => format!("{file}: {}", wrong.why),
    }
}

/// The reader's own config, from what `XDG_CONFIG_HOME` and `HOME` hold: under the first where it
/// is an absolute path, under `.config` in the second otherwise. Nowhere, with neither.
fn own(xdg: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let configs = match xdg.filter(|dir| dir.is_absolute()) {
        Some(dir) => dir,
        None => home.filter(|home| !home.as_os_str().is_empty())?.join(".config"),
    };
    Some(configs.join(crate::NAME).join(FILE))
}

/// `path` as a message names it: with `~` for the reader's home, where it is under it.
fn shown(path: &Path, home: Option<&Path>) -> String {
    match home.filter(|home| home.is_absolute()).and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The text of the config at `path`, or `None` where there is no file and none `must` be there.
/// A file that is not a regular file, one larger than [`MAX_SIZE`], and one that can't be read
/// (or is not UTF-8) are refused, with why.
pub(super) fn load(path: &Path, must: bool) -> Result<Option<String>, String> {
    load_bytes(path, must)?.map(|bytes| String::from_utf8(bytes).map_err(|_| "not UTF-8 text".into())).transpose()
}

/// The bytes of the file at `path`, as [`load`] reads them, before they are taken as text: for the
/// autosave file, whose first line says whether clv wrote it whatever follows.
pub(super) fn load_bytes(path: &Path, must: bool) -> Result<Option<Vec<u8>>, String> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let unread = |e: std::io::Error| format!("can't read it ({})", e.kind());
    // Asked before it is opened: to open a pipe that nothing writes to would wait for ever.
    match std::fs::metadata(path) {
        Ok(metadata) if !metadata.is_file() => return Err("not a regular file".into()),
        Ok(_) => {}
        Err(e) if !must && matches!(e.kind(), NotFound | NotADirectory) => return Ok(None),
        Err(e) if e.kind() == NotFound => return Err("no such file".into()),
        Err(e) => return Err(unread(e)),
    }
    let file = std::fs::File::open(path).map_err(unread)?;
    // And asked again of the file as opened, so what is checked is what is read.
    let metadata = file.metadata().map_err(unread)?;
    if !metadata.is_file() {
        return Err("not a regular file".into());
    }
    let too_large = || format!("larger than {} MiB, the most of a config that {} reads", MAX_SIZE >> 20, crate::NAME);
    if metadata.len() > MAX_SIZE {
        return Err(too_large());
    }
    // The size is checked again as it is read: a file can grow.
    let mut bytes = Vec::new();
    file.take(MAX_SIZE.saturating_add(1)).read_to_end(&mut bytes).map_err(unread)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_SIZE {
        return Err(too_large());
    }
    Ok(Some(bytes))
}

/// The line of `text` that the byte at `offset` is on, from 1.
/// Where the line breaks of a text are, to say the line of a place in it ([`Lines::at`]) in the
/// time of a search: a file of many keys says each key's line without reading the file again from
/// its start for each.
struct Lines(Vec<usize>);

impl Lines {
    fn of(text: &str) -> Self {
        Self(text.bytes().enumerate().filter(|(_, byte)| *byte == b'\n').map(|(at, _)| at).collect())
    }

    /// The line that the byte at `offset` is on, from 1: the breaks before it, and one.
    fn at(&self, offset: usize) -> usize {
        self.0.partition_point(|at| *at < offset).saturating_add(1)
    }
}

/// The option that a config calls `name`: its name in the catalog without the dashes. An unknown
/// name, an option that a config may not set and an option's old name are refused, with why.
fn option<'c>(catalog: &'c Catalog, name: &str) -> Result<&'c Entry, String> {
    if let Some(entry) = catalog.options().find(|entry| entry.spec.key() == name) {
        return match entry.spec.config {
            Settable::Yes => Ok(entry),
            Settable::No(why) => Err(format!("{name}: a config can't set it: {why}")),
        };
    }
    match catalog.options().find(|entry| entry.spec.alias.is_some_and(|alias| alias.trim_start_matches('-') == name)) {
        Some(entry) => Err(format!("{name} is now {new}: write {new}", new = entry.spec.key())),
        None => Err(unknown(name)),
    }
}

/// What a name that is no option's is told.
fn unknown(name: &str) -> String {
    format!("unknown option {name}")
}

/// What `value`, written `written` in the file, gives the option `entry`, and whether it is on: a
/// flag's `None`, on as `true` and off as `false`, or the value as the command line would give it,
/// read by the parser of the command line's, so that the two say the same of a bad one. A flag is
/// a boolean, a number is an integer or a string, and a named value is a string.
fn given(entry: &Entry, value: &DeValue<'_>, written: &str) -> Result<(Option<String>, bool), String> {
    // What a value of the wrong kind is said as: a short one as it is written.
    let got = || match value {
        DeValue::Array(_) => "an array".to_owned(),
        DeValue::Table(_) => "a table".to_owned(),
        _ => written.chars().take(40).collect(),
    };
    if entry.is_flag() {
        return match value {
            DeValue::Boolean(on) => Ok((None, *on)),
            _ => Err(format!("expected true or false, got {}", got())),
        };
    }
    let text = match value {
        // Names as an array of strings, read as the command line gives them: `a,b`.
        DeValue::Array(items) if entry.spec.shape == Shape::Names => {
            let text = |item: &toml::Spanned<DeValue<'_>>| match item.get_ref() {
                DeValue::String(name) if !name.contains(',') => Ok(name.to_string()),
                _ => Err(format!("expected {}, got {}", entry.takes(), got())),
            };
            items.iter().map(text).collect::<Result<Vec<_>, _>>()?.join(",")
        }
        DeValue::String(text) => text.to_string(),
        // In base ten, as the command line gives a number.
        DeValue::Integer(integer) => match i64::from_str_radix(integer.as_str(), integer.radix()) {
            Ok(number) => number.to_string(),
            Err(_) => got(),
        },
        _ => return Err(format!("expected {}, got {}", entry.takes(), got())),
    };
    entry.read(&text)?;
    Ok((Some(text), true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{OptionSpec, Shape};
    use crate::source::tests::cycled;
    use crate::source::{Named, Numbers, Setting};
    use crate::view::commands::Command;

    const fn option(name: &'static str, value: Option<&'static str>, shape: Shape) -> OptionSpec {
        OptionSpec { name, short: None, value, help: "", alias: None, shape, config: Settable::Yes }
    }

    static WIDTH: Setting = Setting {
        named: &[Named { name: "window", says: "" }],
        numbers: Some(Numbers { least: 20, most: 200, step: 4, unit: "" }),
        default: crate::source::Value::Named("window"),
        auto: None,
        keys: crate::source::Keys::Step('[', ']'),
        ..cycled("width", '[', "--width")
    };
    static SETTINGS: [Setting; 2] = [cycled("theme", 'D', "--theme"), WIDTH];

    /// A catalog as a build's: a count with an old name, flags, a page list and a password that a
    /// config may not set, and two settings.
    fn catalog() -> Catalog {
        const COUNT: Shape = Shape::Value { named: &["auto", "width"], numbers: Some(Numbers { least: 1, most: 8, step: 1, unit: "" }) };
        let viewer = [
            OptionSpec { alias: Some("--zoom"), ..option("--per-row", Some("N"), COUNT) },
            option("--recurse", None, Shape::Flag),
            option("--pager", None, Shape::Flag),
            option("--no-pager", None, Shape::Flag),
            OptionSpec { config: Settable::No("it belongs to one run"), ..option("--pages", Some("1,3-5"), Shape::Pages) },
        ];
        let password = OptionSpec { config: Settable::No("a secret"), ..option("--password", Some("PW"), Shape::Text) };
        let mut catalog = Catalog::of(&viewer);
        catalog.declare("documents", &[password], &SETTINGS);
        catalog
    }

    /// What a config sets: each option's name, value and line.
    type Sets = Vec<(&'static str, Option<String>, usize)>;

    /// What `text` sets, as a config.
    fn sets(text: &str) -> Result<Sets, Wrong> {
        Config::parse(text, &catalog()).map(|config| config.options.into_iter().map(|set| (set.name, set.value, set.line)).collect())
    }

    /// The top level of a config sets options by their names without the dashes, in the order of
    /// the file: a number as an integer or a string, a named value as a string, a flag as a boolean.
    #[test]
    fn a_config_sets_options_by_their_names_in_the_order_of_the_file() {
        let text = "# Mine.\nwidth = 72\ntheme = \"dark\"\n\nrecurse = true\nper-row = \"3\"\npager = false\n";
        let value = |text: &str| Some(text.to_owned());
        assert_eq!(
            sets(text),
            Ok(vec![
                ("--width", value("72"), 2),
                ("--theme", value("dark"), 3),
                ("--recurse", None, 5),
                ("--per-row", value("3"), 6),
                ("--pager", None, 7)
            ])
        );
        // A flag is on as `true`, off as `false`; every other option is on.
        let on: Vec<bool> = Config::parse(text, &catalog()).unwrap().options.iter().map(|set| set.on).collect();
        assert_eq!(on, [true, true, true, true, false]);
        assert_eq!(sets(""), Ok(Vec::new()));
        assert_eq!(sets("\n# Only this.\n"), Ok(Vec::new()));
        // An integer in another base, or with its digits apart, is the number it is.
        assert_eq!(sets("width = 0x48"), Ok(vec![("--width", value("72"), 1)]));
        assert_eq!(sets("width = 1_0_0"), Ok(vec![("--width", value("100"), 1)]));
        assert_eq!(sets("width = \"window\"\nper-row = \"width\""), Ok(vec![("--width", value("window"), 1), ("--per-row", value("width"), 2)]));
        // A dotted key or a table of the name is no option.
        assert!(sets("width.most = 3").is_err() && sets("[width]\nmost = 3").is_err());
    }

    /// Whatever is wrong says its line, and what: a value the option doesn't take, as the command
    /// line says it; an unknown name; an option a config may not set; an old name; bad TOML.
    #[test]
    fn what_is_wrong_with_a_config_says_its_line_and_why() {
        for (text, line, why) in [
            ("theme = \"dark\"\n\nwidth = 300\n", Some(3), "width: expected window or 20–200, got 300"),
            ("width = \"300\"", Some(1), "width: expected window or 20–200, got 300"),
            ("width = -4", Some(1), "width: expected window or 20–200, got -4"),
            ("width = 72.5", Some(1), "width: expected window or 20–200, got 72.5"),
            ("width = true", Some(1), "width: expected window or 20–200, got true"),
            ("width = [72]", Some(1), "width: expected window or 20–200, got an array"),
            ("width = { most = 3 }", Some(1), "width: expected window or 20–200, got a table"),
            ("width = 99999999999999999999999", Some(1), "width: expected window or 20–200, got 99999999999999999999999"),
            ("theme = \"sepia\"", Some(1), "theme: expected auto, light or dark, got sepia"),
            ("theme = 3", Some(1), "theme: expected auto, light or dark, got 3"),
            ("per-row = 9", Some(1), "per-row: expected auto, width or 1–8, got 9"),
            ("recurse = \"yes\"", Some(1), "recurse: expected true or false, got \"yes\""),
            ("recurse = 1", Some(1), "recurse: expected true or false, got 1"),
            ("\n\nfrobnicate = 1", Some(3), "unknown option frobnicate"),
            ("--width = 72", None, ""),
            ("\"--width\" = 72", Some(1), "unknown option --width"),
            ("Width = 72", Some(1), "unknown option Width"),
            ("pages = \"1,3\"", Some(1), "pages: a config can't set it: it belongs to one run"),
            ("\npassword = \"x\"", Some(2), "password: a config can't set it: a secret"),
            ("zoom = 2", Some(1), "zoom is now per-row: write per-row"),
            ("width = 72\nwidth = 80", Some(2), ""),
            ("theme = ", Some(1), ""),
            ("theme = \"dark\nwidth = 72", Some(1), ""),
        ] {
            let wrong = sets(text).unwrap_err();
            assert!(line.is_none() || wrong.line == line, "{text:?}: {wrong:?}");
            assert!(why.is_empty() || wrong.why == why, "{text:?}: {wrong:?}");
            assert!(!wrong.why.is_empty(), "{text:?}");
        }
        // A long value of the wrong kind is said in part.
        let long = format!("recurse = {}", "9".repeat(5_000));
        assert!(sets(&long).unwrap_err().why.len() < 100);
        // The reader is told the file, and the line where there is one.
        assert_eq!(said("~/.config/clv/config.toml", &Wrong::at(3, "width: no")), "~/.config/clv/config.toml:3: width: no");
        assert_eq!(said("c.toml", &Wrong { line: None, why: "no".into() }), "c.toml: no");
    }

    /// `[keys]`, `[keys.pages]` and `[keys.list]` bind keys to commands by name, as written: in
    /// the order of the file, whichever table each is in. What is no name of a command is said.
    #[test]
    fn the_tables_of_keys_bind_keys_to_commands_as_written_in_the_order_of_the_file() {
        let text = "width = 72\n[keys.list]\nJ = \"list-tile-down\"\n[keys]\nctrl-d = \"screen-down\"\nx = \"none\"\n\"/\" = \"search\"\n[keys.pages]\nenter = \"next\"\n";
        let config = Config::parse(text, &catalog()).unwrap();
        let bound: Vec<(Option<Mode>, &str, &str, usize)> =
            config.keys.iter().map(|b| (b.mode, b.key.as_str(), b.command.as_str(), b.line)).collect();
        assert_eq!(
            bound,
            [
                (Some(Mode::List), "J", "list-tile-down", 3),
                (None, "ctrl-d", "screen-down", 5),
                (None, "x", "none", 6),
                (None, "/", "search", 7),
                (Some(Mode::Pages), "enter", "next", 9)
            ]
        );
        assert_eq!(config.options.len(), 1, "the options beside them");
        // An inline table is a table too, and two on a line keep their order.
        let config = Config::parse("keys = { b = \"quit\", a = \"none\", list = { z = \"list-open\" } }", &catalog()).unwrap();
        assert_eq!(config.keys.iter().map(|b| (b.key.as_str(), b.mode)).collect::<Vec<_>>(), [("b", None), ("a", None), ("z", Some(Mode::List))]);
        assert_eq!(Config::parse("[keys]\n[keys.pages]\n[keys.list]\n", &catalog()).map(|config| config.keys.len()), Ok(0));
        for (text, line, why) in [
            ("keys = 3", 1, "keys: expected a table of keys"),
            ("keys = \"x\"", 1, "keys: expected a table of keys"),
            ("[keys]\nx = 3", 2, "x: expected the name of a command or \"none\", got 3"),
            ("[keys]\nx = true", 2, "x: expected the name of a command or \"none\", got true"),
            ("[keys]\n\nx = [\"quit\"]", 3, "x: expected the name of a command or \"none\", got an array"),
            ("[keys.other]\nx = \"quit\"", 1, "other: expected the name of a command or \"none\", got a table"),
            ("[keys.pages.more]\nx = \"quit\"", 1, "more: expected the name of a command or \"none\", got a table"),
            ("[keys.list]\nJ = { x = \"quit\" }", 2, "J: expected the name of a command or \"none\", got a table"),
        ] {
            assert_eq!(Config::parse(text, &catalog()).unwrap_err(), Wrong::at(line, why), "{text:?}");
        }
    }

    /// The options that `config` sets, as given.
    fn options(config: &Config) -> Parsed<'_> {
        let mut options = Parsed::default();
        config.options.iter().for_each(|set| options.configure(set.name, set.value.as_deref(), set.on));
        options
    }

    /// The three tables of the keys in `text`, a config as written: `[keys]`, then the two keymaps'.
    fn tables(text: &str) -> [String; 3] {
        let after = |header: &str| text.split_once(&format!("\n{header}\n")).map_or("", |(_, after)| after);
        let until = |text: &str, header: &str| text.split_once(&format!("\n{header}\n")).map_or(text, |(before, _)| before).to_owned();
        [until(after("[keys]"), "[keys.pages]"), until(after("[keys.pages]"), "[keys.list]"), after("[keys.list]").to_owned()]
    }

    /// The keys of each command in each keymap, in their order, and those of them that `?` lists:
    /// what two keymaps must share to be the same to a reader. A file groups its keys by command, so
    /// only the order of the bindings among the commands may differ, which nothing shows.
    fn keys_of(keymaps: &Keymaps, settings: &[&'static Setting]) -> [Vec<(String, Vec<Key>, String)>; 2] {
        [Mode::Pages, Mode::List].map(|mode| {
            let commands = commands::groups(mode, settings, keymaps.of(mode)).into_iter().flat_map(|(_, commands)| commands);
            commands.map(|command| (command.name(), keymaps.of(mode).all(command), keymaps.of(mode).each(&[command]))).collect()
        })
    }

    /// The template sets nothing: every line that sets something is commented out, under its help,
    /// and the lines of the three tables of the keys are as they are. A key that both keymaps bind
    /// alike is written once, under `[keys]`, with what `?` says of it in each; any other key is
    /// under the table of its keymap.
    #[test]
    fn the_template_writes_a_key_that_both_keymaps_bind_alike_once_under_keys() {
        let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
        let template = written(&catalog, &Parsed::default(), &Config::default(), &settings, &Keymaps::new(&settings));
        let headers = ["[keys]", "[keys.pages]", "[keys.list]"];
        let sets_nothing = |line: &str| line.is_empty() || line.starts_with("##") || line.starts_with("# ") || headers.contains(&line);
        assert!(template.lines().all(sets_nothing), "{template}");
        // It starts by saying how to read it: an explanation after `##`, an example after one `#`.
        let top = "## The config of clv. clv reads this file when it starts, and never changes it.\n##\n\
                   ## A line that starts with \"##\" is an explanation.\n\
                   ## A line that starts with one \"#\" is an example: it shows the default.\n\
                   ## To change a setting, remove the \"# \" from its line and edit the value.\n\
                   ## A line that keeps its \"#\" changes nothing.\n\n";
        assert!(template.starts_with(top), "{template}");
        // An explanation's empty line is `##` alone, and no line ends with a space.
        assert!(template.lines().any(|line| line == "##") && !template.lines().any(|line| line.ends_with(' ')), "{template}");
        let intro = "## Each line binds a key to a command: key = \"command\".\n\
                    ## Write \"none\" in place of the command to unbind the key.\n";
        let brackets = "##\n## The three lines in brackets start the tables of the keys. Leave them as they are.\n\
                      ##   [keys]        binds a key in the pages of a file and in a list\n\
                      ##   [keys.pages]  binds a key in the pages of a file only\n\
                      ##   [keys.list]   binds a key in a list only\n##\n\
                      ## A config cannot change two bindings: ctrl-c always quits, and a number\n\
                      ## before enter goes to that page or tile.\n\n";
        assert!(template.contains(intro) && template.contains(brackets), "{template}");
        // Each of its five parts starts with a banner: a rule of 78 `#`, its title, a rule. A rule
        // starts with `##`, so it is an explanation, and stays when the `# ` are taken away.
        let rule = "#".repeat(78);
        for (title, after) in [
            ("Options", "## An option on the command line wins over the same option here.\n\n"),
            ("Keys", "## Each line binds a key to a command: key = \"command\".\n"),
            ("Keys in the pages of a file and in a list", "[keys]\n\n## "),
            ("Keys in the pages of a file only", "[keys.pages]\n\n## "),
            ("Keys in a list only", "[keys.list]\n\n## "),
        ] {
            let banner = format!("\n\n{rule}\n## {title}\n{rule}\n{after}");
            assert_eq!(template.matches(&banner).count(), 1, "{title}\n{template}");
        }
        assert_eq!(template.lines().filter(|line| *line == rule).count(), 10, "{template}");
        assert!(template.starts_with(&format!("{top}{rule}\n## Options\n")), "{template}");
        let uncommented: String = template.lines().map(|line| format!("{}\n", line.strip_prefix("# ").unwrap_or(line))).collect();
        assert_eq!(uncommented.lines().filter(|line| *line == rule).count(), 10, "a rule is no setting's line");
        let once = |line: &str| template.lines().filter(|other| *other == line).count() == 1;
        for line in ["# per-row = \"auto\"", "# recurse = false", "# theme = \"auto\"", "# width = \"window\"", "## Takes window or 20–200."] {
            assert!(once(line), "{line}\n{template}");
        }
        // The three tables, in that order, each once, and never commented out.
        assert!(headers.iter().all(|header| once(header)) && !template.lines().any(|line| line.starts_with("# [")), "{template}");
        // What a config may not set isn't in it.
        assert!(!template.contains("pages =") && !template.contains("password"), "{template}");
        let [both, pages, list] = tables(&template);
        // Alike in both keymaps: once, under `[keys]`, one that `?` doesn't list and a setting's too.
        for line in [
            "# q = \"quit\"",
            "# space = \"screen-down\"",
            "# \"=\" = \"zoom-in\"",
            "# D = \"cycle-theme\"",
            "# \"[\" = \"decrease-width\"",
            "# esc = \"leave\"",
        ] {
            assert!(once(line) && both.lines().any(|other| other == line), "{line}\n{template}");
        }
        // Bound otherwise in the two, or in one alone: under the table of each.
        for (line, other) in [
            ("# j = \"scroll-down\"", "# j = \"list-tile-down\""),
            ("# enter = \"scroll-down\"", "# enter = \"list-open\""),
            ("# \"/\" = \"search\"", "# \"/\" = \"list-filter\""),
            ("# n = \"next\"", "# n = \"screen-down\""),
        ] {
            assert!(once(line) && once(other) && pages.lines().any(|l| l == line) && list.lines().any(|l| l == other), "{line}\n{template}");
        }
        assert!(
            pages.contains("# f = \"follow\"") && list.contains("# h = \"list-tile-left\"") && !both.contains("list-") && !both.contains("search")
        );
        // Under `[keys]`, what `?` says in each keymap, where the two differ.
        assert!(
            both.contains("\n## In the pages of a file: the first or the last page\n## In a list: the first or the last\n# g = \"go-to\"\n"),
            "{both}"
        );
        assert!(both.contains("\n## quit\n# q = \"quit\"\n") && pages.contains("\n## a few rows down or up, or a row of pages\n# j = "), "{both}");
        // No key twice: under `[keys]`, or under the keymaps' tables.
        let keys = |table: &str| {
            table
                .lines()
                .filter(|line| line.starts_with("# "))
                .filter_map(|line| line.split_once(" = "))
                .map(|(key, _)| key.to_owned())
                .collect::<Vec<_>>()
        };
        assert!(keys(&both).iter().all(|key| !keys(&pages).contains(key) && !keys(&list).contains(key)), "{template}");
        assert!(!template.contains("ctrl-c =") && template.contains("ctrl-c always quits"), "{template}");
        assert!(!template.contains("enter = \"go-to\""), "a number and Enter is no config's");
    }

    /// The config in effect is written as a config: the template, with what the options give and
    /// what the keymaps bind in place of the defaults, not commented out. A key that the config
    /// binds or unbinds in both keymaps alike is under `[keys]`, once. Read back, the file gives
    /// the same options and the same keymaps.
    #[test]
    fn the_config_in_effect_is_written_as_a_config_that_reads_back_as_itself() {
        let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
        let defaults = Keymaps::new(&settings);
        let text = "width = 72\ntheme = \"dark\"\nrecurse = true\n[keys]\nx = \"quit\"\nq = \"none\"\nD = \"quit\"\n[keys.list]\nJ = \"list-tile-down\"\n[keys.pages]\nenter = \"next\"\n";
        let config = Config::parse(text, &catalog).unwrap();
        let keymaps = Keymaps::bound(&settings, &config.keys).unwrap();
        let effective = written(&catalog, &options(&config), &config, &settings, &keymaps);
        for line in ["width = 72", "theme = \"dark\"", "recurse = true", "# per-row = \"auto\"", "[keys]", "[keys.pages]", "[keys.list]"] {
            assert_eq!(effective.lines().filter(|other| *other == line).count(), 1, "{line}\n{effective}");
        }
        let [both, pages, list] = tables(&effective);
        // Bound alike in both: under `[keys]`, first under their command, an unbound key under the
        // command that had it, and a command left with no key said.
        assert!(both.contains("\n## quit\nx = \"quit\"\nD = \"quit\"\nq = \"none\"\n"), "{both}");
        assert!(both.contains("## No key is bound to cycle-theme.") && !pages.contains("quit") && !list.contains("quit"), "{effective}");
        // Bound in one keymap: under its table, and gone from under the command that had it there.
        assert!(pages.contains("\nenter = \"next\"\n# n = \"next\"\n") && !pages.contains("enter = \"scroll-down\""), "{pages}");
        assert!(list.contains("\nJ = \"list-tile-down\"\n# down = \"list-tile-down\"\n") && list.contains("# enter = \"list-open\""), "{list}");
        assert!(!pages.contains("J =") && !both.contains("J =") && !both.contains("enter ="), "{effective}");
        // Read back, it is the config it was written from.
        let again = Config::parse(&effective, &catalog).unwrap();
        let said = |config: &Config| config.options.iter().map(|set| (set.name, set.value.clone())).collect::<Vec<_>>();
        assert_eq!(said(&again), [("--recurse", None), ("--theme", Some("dark".into())), ("--width", Some("72".into()))]);
        let read = Keymaps::bound(&settings, &again.keys).unwrap();
        assert_eq!(keys_of(&read, &settings), keys_of(&keymaps, &settings));
        assert_ne!(keys_of(&read, &settings), keys_of(&defaults, &settings));
        assert_eq!(written(&catalog, &options(&again), &again, &settings, &read), effective, "written again, it is the same file");
    }

    /// The tables that a backend reads are written in the config's order, among the template's
    /// examples that the config has no table of, commented out. A table with an example's name, in
    /// any case, takes its place, where the order allows it. Read back, the file is the same.
    #[test]
    fn a_configs_tables_are_written_in_their_order_among_the_examples_that_it_has_none_of() {
        let settings = [&SETTINGS[0], &SETTINGS[1]];
        let keymaps = Keymaps::new(&settings);
        let mut catalog = catalog();
        let item = |key: &str, value: Data| Item { key: key.to_owned(), line: 0, value };
        let example = |run: &str| Data::Table(Table(vec![item("run", Data::Array(vec![Data::Text(run.to_owned())]))]));
        catalog.declare_table("tool", Table(vec![item("Graphviz", example("dot")), item("D2", example("d2")), item("Typst", example("typst"))]));
        let text = "width = 72\n\n[tool.d2]\nrun = [\"mine\"]\n\n[tool.man]\nrun = [\"mandoc\"]\n";
        let config = Config::parse(text, &catalog).unwrap();
        let effective = written(&catalog, &options(&config), &config, &settings, &keymaps);
        // The config's table of an example's name in the example's place, the config's order kept.
        let tables = "\n# [tool.Graphviz]\n# run = [\"dot\"]\n[tool.d2]\nrun = [\"mine\"]\n[tool.man]\nrun = [\"mandoc\"]\n# [tool.Typst]\n# run = [\"typst\"]\n";
        assert!(effective.contains(tables), "{effective}");
        assert!(!effective.contains("[tool.D2]"), "{effective}");
        let again = Config::parse(&effective, &catalog).unwrap();
        assert_eq!(
            again.tables.iter().map(|(name, table)| table_written(name, table, false)).collect::<Vec<_>>(),
            ["[tool.d2]\nrun = [\"mine\"]\n[tool.man]\nrun = [\"mandoc\"]\n"]
        );
        assert_eq!(written(&catalog, &options(&again), &again, &settings, &keymaps), effective, "written again, it is the same file");
        // With no table of the config's, every example; with one of each name, none.
        let none = written(&catalog, &Parsed::default(), &Config::default(), &settings, &keymaps);
        assert!(
            none.contains("\n# [tool.Graphviz]\n# run = [\"dot\"]\n# [tool.D2]\n# run = [\"d2\"]\n# [tool.Typst]\n# run = [\"typst\"]\n"),
            "{none}"
        );
        let all = Config::parse("[tool.GRAPHVIZ]\nrun = [\"a\"]\n[tool.d2]\nrun = [\"b\"]\n[tool.typst]\nrun = [\"c\"]\n", &catalog).unwrap();
        let text = written(&catalog, &options(&all), &all, &settings, &keymaps);
        assert!(!text.contains("# [tool."), "{text}");
        // The template with the `# ` taken from the lines of an example, the one in the middle: the
        // file written, the table in its place.
        let taken = none.replacen("# [tool.D2]\n# run = [\"d2\"]\n", "[tool.D2]\nrun = [\"d2\"]\n", 1);
        assert_ne!(taken, none);
        let config = Config::parse(&taken, &catalog).unwrap();
        assert_eq!(written(&catalog, &options(&config), &config, &settings, &keymaps), taken);
        // In any order, the config's tables are written in theirs, which chooses between two tools
        // that claim a file alike: the first runs. An example comes before the tables after it in
        // the template; one that a table takes the place of is never written.
        let tables = |config: &Config| config.tables.iter().map(|(name, table)| table_written(name, table, false)).collect::<Vec<_>>();
        for (text, examples, commented) in [
            (
                "[tool.man]\nrun = [\"a\"]\n[tool.d2]\nrun = [\"b\"]\n",
                "\n[tool.man]\nrun = [\"a\"]\n# [tool.Graphviz]\n# run = [\"dot\"]\n[tool.d2]\n",
                2,
            ),
            (
                "[tool.typst]\nrun = [\"a\"]\n[tool.mine]\nrun = [\"b\"]\n[tool.graphviz]\nrun = [\"c\"]\n",
                "\n# [tool.D2]\n# run = [\"d2\"]\n[tool.typst]\n",
                1,
            ),
            (
                "[tool.D2]\nrun = [\"a\"]\n[tool.Graphviz]\nrun = [\"b\"]\n[tool.d2]\nrun = [\"c\"]\n",
                "\nrun = [\"c\"]\n# [tool.Typst]\n# run = [\"typst\"]\n",
                1,
            ),
        ] {
            let config = Config::parse(text, &catalog).unwrap();
            let effective = written(&catalog, &options(&config), &config, &settings, &keymaps);
            assert!(effective.contains(examples), "{effective}");
            assert_eq!(effective.matches("# [tool.").count(), commented, "{effective}");
            let again = Config::parse(&effective, &catalog).unwrap();
            assert_eq!(tables(&again), tables(&config), "{effective}");
            assert_eq!(written(&catalog, &options(&again), &again, &settings, &keymaps), effective);
        }
    }

    /// A command's keys keep their order through the file. `[keys]` comes first, so of the keys
    /// that the config binds to a command, only those that come first in both keymaps go there:
    /// one that is behind a key of one keymap alone stays under the two tables.
    #[test]
    fn a_key_goes_under_keys_only_where_that_keeps_the_order_of_its_commands_keys() {
        let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
        // `a` quits in a file's pages and opens a tile in a list; `b` quits in both, after `a`.
        let text = "[keys]\na = \"quit\"\nb = \"quit\"\nz = \"copy\"\n[keys.list]\na = \"list-open\"\n";
        let keymaps = Keymaps::bound(&settings, &Config::parse(text, &catalog).unwrap().keys).unwrap();
        assert_eq!(
            (keymaps.of(Mode::Pages).each(&[Command::Quit]), keymaps.of(Mode::List).each(&[Command::Quit])),
            ("a  b  q  ctrl-c".to_owned(), "b  q  ctrl-c".to_owned())
        );
        let effective = written(&catalog, &Parsed::default(), &Config::default(), &settings, &keymaps);
        let [both, pages, list] = tables(&effective);
        // `b` is behind `a` in a file's pages: under `[keys]` it would come before it.
        let has = |table: &str, line: &str| table.lines().any(|other| other == line);
        assert!(!has(&both, "b = \"quit\"") && !has(&both, "a = \"quit\""), "{both}");
        assert!(pages.contains("\n## quit\na = \"quit\"\nb = \"quit\"\n"), "{pages}");
        assert!(list.contains("\n## quit\nb = \"quit\"\n") && has(&list, "a = \"list-open\""), "{list}");
        // The default's key, which both still have, is under `[keys]`: its place tells no order.
        assert!(both.contains("\n## quit\n# q = \"quit\"\n"), "{both}");
        // A key that comes first in both goes under `[keys]`, before the default's.
        assert!(both.contains("\nz = \"copy\"\n# c = \"copy\"\n") && !has(&pages, "z = \"copy\""), "{both}");
        let read = Keymaps::bound(&settings, &Config::parse(&effective, &catalog).unwrap().keys).unwrap();
        assert_eq!(keys_of(&read, &settings), keys_of(&keymaps, &settings));
    }

    /// A line that is in the wrong part of the file says where it goes: a key bound above the
    /// tables, and an option under a table of keys.
    #[test]
    fn a_line_in_the_wrong_part_of_the_file_says_where_it_goes() {
        let wrong = |text: &str| Config::parse(text, &catalog()).unwrap_err();
        for (text, line, why) in [
            ("x = \"quit\"\n[keys]\n", 1, "unknown option x: x is a key, and a key is bound under [keys]"),
            ("width = 72\nctrl-d = \"screen-down\"\n", 2, "unknown option ctrl-d: ctrl-d is a key, and a key is bound under [keys]"),
            ("\"/\" = \"none\"\n", 1, "unknown option /: / is a key, and a key is bound under [keys]"),
            // No key, or no binding: an unknown option, as before.
            ("frobnicate = \"quit\"\n", 1, "unknown option frobnicate"),
            ("x = 3\n", 1, "unknown option x"),
            ("Enter = \"next\"\n", 1, "unknown option Enter"),
            // An option's line below a table of keys, whatever its value.
            ("[keys]\nwidth = 72\n", 2, "width is an option, not a key: write it above [keys], before the first table"),
            (
                "[keys.list]\nJ = \"list-tile-down\"\n\ntheme = \"dark\"\n",
                4,
                "theme is an option, not a key: write it above [keys], before the first table",
            ),
            ("[keys.pages]\nrecurse = true\n", 2, "recurse is an option, not a key: write it above [keys], before the first table"),
        ] {
            assert_eq!(wrong(text), Wrong::at(line, why), "{text:?}");
        }
        // The tables of the keymaps are tables still, though `pages` is an option's name too; and
        // `pages` bound as a key under `[keys]` is left for the keymaps to refuse, as no key's name.
        assert_eq!(Config::parse("[keys.pages]\nx = \"quit\"\n", &catalog()).map(|config| config.keys.len()), Ok(1));
        assert_eq!(Config::parse("[keys]\npages = \"quit\"\n", &catalog()).map(|config| config.keys[0].key.clone()), Ok("pages".to_owned()));
    }

    /// The path of a file is said whole, from the directory clv runs in where it is not, with no
    /// `.` on the way; a whole path is said as it is.
    #[test]
    fn a_path_is_said_whole_from_the_directory_clv_runs_in() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(whole(Path::new("mine.toml")), here.join("mine.toml"));
        assert_eq!(whole(Path::new("./sub/./mine.toml")), here.join("sub/mine.toml"));
        assert_eq!(whole(Path::new("/x/./mine.toml")), PathBuf::from("/x/./mine.toml"));
        assert!(whole(Path::new("../mine.toml")).is_absolute());
    }

    /// A number is written as clv read it, in base ten, never as it was typed: a leading zero or a
    /// sign would be no TOML integer, or another one. A named value is written between quotes.
    #[test]
    fn a_value_is_written_as_it_was_read_not_as_it_was_typed() {
        let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
        let keymaps = Keymaps::new(&settings);
        for (count, width) in [("3", "72"), ("03", "072"), ("+3", "+72"), ("0003", "00072")] {
            let mut options = Parsed::default();
            options.configure("--per-row", Some(count), true);
            options.configure("--width", Some(width), true);
            options.configure("--theme", Some("dark"), true);
            let text = written(&catalog, &options, &Config::default(), &settings, &keymaps);
            for line in ["per-row = 3", "width = 72", "theme = \"dark\""] {
                assert_eq!(text.lines().filter(|other| *other == line).count(), 1, "{count} {width}: {line}\n{text}");
            }
            let read: Vec<(&str, Option<String>)> =
                Config::parse(&text, &catalog).unwrap().options.into_iter().map(|set| (set.name, set.value)).collect();
            assert_eq!(read, [("--per-row", Some("3".into())), ("--theme", Some("dark".into())), ("--width", Some("72".into()))]);
        }
    }

    /// A key and a value are written so that TOML reads them back: a key bare where it may be, and
    /// what is between quotes escaped.
    #[test]
    fn a_key_and_a_value_are_written_as_toml_reads_them() {
        assert_eq!(["ctrl-d", "J", "5", "alt-_"].map(key_written), ["ctrl-d", "J", "5", "alt-_"]);
        assert_eq!(
            ["/", "\"", "\\", "é", "alt-é", "", "a b"].map(key_written),
            ["\"/\"", "\"\\\"\"", "\"\\\\\"", "\"é\"", "\"alt-é\"", "\"\"", "\"a b\""]
        );
        let catalog = catalog();
        let width = catalog.entry("--width").unwrap();
        let written = ["72", "072", "+72", "window", "", "-4", "300", "a\u{1b}\"b"].map(|value| value_written(width, value));
        assert_eq!(written, ["72", "72", "72", "\"window\"", "\"\"", "\"-4\"", "\"300\"", "\"a\\u001B\\\"b\""]);
        for key in ["/", "\"", "\\", "é", "'", "#", "=", "[", "]", ".", " x"] {
            let text = format!("[keys]\n{} = \"quit\"\n", key_written(key));
            assert_eq!(Config::parse(&text, &catalog).map(|config| config.keys[0].key.clone()), Ok(key.to_owned()), "{text}");
        }
    }

    /// Names are an array in a config, and `a,b` as the command line gives them; written back as an
    /// array. A string reads as the command line's; anything but strings in the array is refused.
    #[test]
    fn names_are_an_array_in_a_config() {
        let mut catalog = catalog();
        let names =
            OptionSpec { name: "--allowed", short: None, value: Some("NAMES"), help: "", alias: None, shape: Shape::Names, config: Settable::Yes };
        catalog.declare("test", &[names], &[]);
        let read = |text: &str| Config::parse(text, &catalog).map(|config| config.options.into_iter().map(|set| set.value).collect::<Vec<_>>());
        assert_eq!(read("allowed = [\"Graphviz\", \"typst\"]\n"), Ok(vec![Some("Graphviz,typst".into())]));
        assert_eq!(read("allowed = \"graphviz,typst\"\n"), Ok(vec![Some("graphviz,typst".into())]));
        assert_eq!(read("allowed = []\n"), Ok(vec![Some(String::new())]));
        assert!(read("allowed = [1]\n").is_err() && read("allowed = [\"a,b\"]\n").is_err() && read("allowed = [\"a b\"]\n").is_err());
        let entry = catalog.entry("--allowed").unwrap();
        assert_eq!(value_written(entry, "Graphviz,typst"), "[\"graphviz\", \"typst\"]");
        assert_eq!(value_written(entry, ""), "[]");
    }

    /// A config is written once, where none is, its directory made; and never over what is there:
    /// a file, a directory, or a link that leads nowhere, each a config to merge.
    #[test]
    fn a_config_is_written_once_and_never_over_what_is_there() {
        let dir = std::env::temp_dir().join(format!("clview-config-generate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("deep/er/config.toml");
        assert_eq!(generate(&path, "# width = 72\n"), Ok(true));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# width = 72\n");
        assert_eq!(generate(&path, "other"), Ok(false));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# width = 72\n", "left as it was");
        assert_eq!(generate(&dir.join("deep"), "x"), Ok(false), "a directory");
        let link = dir.join("link.toml");
        std::os::unix::fs::symlink(dir.join("nowhere"), &link).unwrap();
        assert_eq!(generate(&link, "x"), Ok(false), "a link that leads nowhere");
        assert!(!dir.join("nowhere").exists());
        // Under a file, where a directory is needed: said, and nothing written.
        assert!(generate(&path.join("under/config.toml"), "x").is_err_and(|why| why.contains("can't make its directory")));
        // Where it goes: the file named, or the reader's own.
        assert_eq!(place(Which::File("x/c.toml")), Some(PathBuf::from("x/c.toml")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The file that `--generate-config` writes beside a config is the config's name with `.new`
    /// before its extension, or at its end where it has none, in the config's directory.
    #[test]
    fn the_file_beside_a_config_has_new_before_its_extension() {
        for (config, new) in [
            ("config.toml", "config.new.toml"),
            ("/home/me/.config/clv/config.toml", "/home/me/.config/clv/config.new.toml"),
            ("dotfiles/a.b.toml", "dotfiles/a.b.new.toml"),
            ("clvrc", "clvrc.new"),
            (".clv", ".clv.new"),
        ] {
            assert_eq!(beside(Path::new(config)), PathBuf::from(new), "{config}");
        }
    }

    /// A path in a command that a message gives the reader is one word to a shell, built from the
    /// path: as it is where it is one, else in single quotes, a quote in it closed and opened again.
    /// `~/` before the quotes only for a path under the home, and a `~` of the path's own quoted.
    /// `./` before a relative path that starts with `-`. None where a message can't show the path
    /// as it is. `tests/it/view.rs` runs such a command.
    #[test]
    fn a_path_in_a_command_is_one_word_to_a_shell() {
        use std::os::unix::ffi::OsStrExt as _;
        let home = Some(Path::new("/home/me"));
        for (path, word) in [
            ("/home/me/.config/clv/config.toml", "~/.config/clv/config.toml"),
            ("/etc/clv/a_b-c+d@e%f,g:h.toml", "/etc/clv/a_b-c+d@e%f,g:h.toml"),
            ("/home/me/My Config/it's.toml", "~/'My Config/it'\\''s.toml'"),
            ("/home/meme/clv.toml", "/home/meme/clv.toml"),
            ("/My Config/clv.toml", "'/My Config/clv.toml'"),
            ("-clv.toml", "./-clv.toml"),
            ("-a b.toml", "./'-a b.toml'"),
            ("/home/me/-clv.toml", "~/-clv.toml"),
            ("~/clv.toml", "'~/clv.toml'"),
            ("~me/clv.toml", "'~me/clv.toml'"),
            ("/home/me/~/clv.toml", "~/'~/clv.toml'"),
            ("=clv.toml", "'=clv.toml'"),
            ("$HOME/*.toml", "'$HOME/*.toml'"),
            ("a;b\\c\"d`e`.toml", "'a;b\\c\"d`e`.toml'"),
            ("conﬁg/ñ.toml", "'conﬁg/ñ.toml'"),
        ] {
            assert_eq!(typed(Path::new(path), home).as_deref(), Some(word), "{path}");
        }
        assert_eq!(typed(Path::new("/home/me/clv.toml"), None).as_deref(), Some("/home/me/clv.toml"));
        assert_eq!(typed(Path::new("/home/me/clv.toml"), Some(Path::new("home/me"))).as_deref(), Some("/home/me/clv.toml"));
        for path in ["a\tb.toml", "a\nb.toml", "/home/me/a\u{1b}[31m.toml", "a\u{85}b.toml"] {
            assert_eq!(typed(Path::new(path), home), None, "{path:?}");
        }
        assert_eq!(typed(Path::new(std::ffi::OsStr::from_bytes(b"a\xffb.toml")), home), None);
    }

    /// The config brought up to the template goes through a file of its own beside it, which a run
    /// killed as it wrote leaves: a later run of the same process id takes the next name. Linked to
    /// the new file's name, never over what is there, and no file of its own left after it. The
    /// new file opens to the config's group, or to its owner alone where clv can't give it that
    /// group.
    #[test]
    fn the_new_file_is_staged_never_written_over_and_opens_to_no_one_that_the_config_does_not() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = std::env::temp_dir().join(format!("clview-config-staged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (config, new) = (dir.join("config.toml"), dir.join("config.new.toml"));
        std::fs::write(&config, "per-row = 3\n").unwrap();
        let names = || {
            let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        };
        let left = format!(".clv-{}", std::process::id());
        std::fs::write(dir.join(&left), "per-r").unwrap();
        let (staging, file) = staged(&new).unwrap();
        assert_eq!(staging, dir.join(format!("{left}.1")));
        assert_eq!(file.metadata().unwrap().mode() & 0o077, 0);
        drop(file);
        std::fs::remove_file(&staging).unwrap();
        let metadata = std::fs::metadata(&config).unwrap();
        assert!(published(&new, "per-row = 3\nrecurse = true\n", &metadata).unwrap());
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "per-row = 3\nrecurse = true\n");
        assert_eq!(names(), [left.as_str(), "config.new.toml", "config.toml"]);
        assert!(!published(&new, "zoom = 2\n", &metadata).unwrap(), "something is there");
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "per-row = 3\nrecurse = true\n");
        assert_eq!(names(), [left.as_str(), "config.new.toml", "config.toml"]);
        // The config's permissions, read and write added for the owner, in the config's group.
        let mode = |path: &Path| std::fs::metadata(path).unwrap().mode() & 0o777;
        let file = std::fs::File::options().write(true).open(&new).unwrap();
        let held = file.metadata().unwrap().gid();
        given_access(&file, 0o440, held).unwrap();
        assert_eq!(mode(&new), 0o640);
        // A group that is not the reader's, where the reader is not root: the group and others get
        // nothing, and the group stays the one that the file had.
        let id = |flag: &str| String::from_utf8(std::process::Command::new("id").arg(flag).output().unwrap().stdout).unwrap();
        if id("-u").trim() != "0" {
            let groups: Vec<u32> = id("-G").split_whitespace().map(|group| group.parse().unwrap()).collect();
            let other = (1..).find(|group| !groups.contains(group)).unwrap();
            given_access(&file, 0o644, other).unwrap();
            assert_eq!((mode(&new), std::fs::metadata(&new).unwrap().gid()), (0o600, held));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A config's own lines, which `--generate-config` writes in the template: what the files that
    /// it imports set left out, and the `import` line that it leaves out too, which reading it fills
    /// in with its default. So the line stays commented out in what is written, as the config has
    /// it. An `import` line that the config writes stays, with the options below it.
    #[test]
    fn a_configs_own_lines_leave_out_its_imports_and_the_import_line_that_it_leaves_out() {
        let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
        let keymaps = Keymaps::new(&settings);
        let dir = std::env::temp_dir().join(format!("clview-config-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "theme = \"dark\"\n").unwrap();
        std::fs::write(dir.join(AUTOSAVE_FILE), "width = 80\n").unwrap();
        let read = Config::read_from(&path, &catalog).unwrap();
        assert_eq!(read.import.as_ref().map(|import| import.line), Some(0), "the default, filled in");
        let names = |config: &Config| config.options.iter().map(|set| (set.name, set.from)).collect::<Vec<_>>();
        assert_eq!(names(&read), [("--theme", From::Above), ("--width", From::Imported(0))]);
        let own = read.own();
        assert_eq!((names(&own), &own.import), (vec![("--theme", From::Above)], &None));
        let text = written(&catalog, &options(&own), &own, &settings, &keymaps);
        assert!(text.contains("\n# import = [\"config-autosave.toml\"]\n") && text.contains("\ntheme = \"dark\"\n"), "{text}");
        assert!(!text.contains("width = 80"), "{text}");
        // An `import` line of the config's own, with an option below it.
        std::fs::write(&path, "width = 72\nimport = [\"extra.toml\"]\ntheme = \"dark\"\n").unwrap();
        std::fs::write(dir.join("extra.toml"), "width = 100\n").unwrap();
        let own = Config::read_from(&path, &catalog).unwrap().own();
        assert_eq!(own.import.as_ref().map(|import| (import.paths.clone(), import.line)), Some((vec!["extra.toml".to_owned()], 2)));
        assert_eq!(names(&own), [("--width", From::Above), ("--theme", From::Below)]);
        let text = written(&catalog, &options(&own), &own, &settings, &keymaps);
        let at = |line: &str| text.lines().position(|other| other == line);
        assert!(at("width = 72") < at("import = [\"extra.toml\"]") && at("import = [\"extra.toml\"]") < at("theme = \"dark\""), "{text}");
        assert!(at("width = 72").is_some() && !text.contains("width = 100"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reader's own config is under `XDG_CONFIG_HOME` where that is an absolute path, and under
    /// `.config` in the home otherwise, on macOS too; a message names it from the home.
    #[test]
    fn the_readers_own_config_is_under_xdg_config_home_or_the_homes_config() {
        let path = |text: &str| Some(PathBuf::from(text));
        assert_eq!(own(path("/x/cfg"), path("/home/me")), path("/x/cfg/clv/config.toml"));
        assert_eq!(own(None, path("/home/me")), path("/home/me/.config/clv/config.toml"));
        assert_eq!(own(path("relative/cfg"), path("/home/me")), path("/home/me/.config/clv/config.toml"), "not an absolute path");
        assert_eq!(own(path(""), path("/home/me")), path("/home/me/.config/clv/config.toml"));
        assert_eq!((own(None, None), own(path("cfg"), path(""))), (None, None));
        assert_eq!(shown(Path::new("/home/me/.config/clv/config.toml"), Some(Path::new("/home/me"))), "~/.config/clv/config.toml");
        assert_eq!(shown(Path::new("/x/cfg/clv/config.toml"), Some(Path::new("/home/me"))), "/x/cfg/clv/config.toml");
        assert_eq!(shown(Path::new("c.toml"), None), "c.toml");
        assert_eq!(shown(Path::new("me/c.toml"), Some(Path::new("me"))), "me/c.toml", "a home that is no absolute path is no home");
    }

    /// A file that is not there is no config, unless it was asked for by name. A directory, a file
    /// past the size clv reads and text that is not UTF-8 are refused, with why.
    #[test]
    fn a_config_is_a_regular_file_within_its_size_or_it_is_refused() {
        let dir = std::env::temp_dir().join(format!("clview-config-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            dir.join(name)
        };
        assert_eq!(load(&dir.join("none.toml"), false), Ok(None));
        assert_eq!(load(&dir.join("none.toml"), true), Err("no such file".into()));
        // Under a file, where a directory was meant: no config either.
        let plain = file("plain", b"width = 72\n");
        assert_eq!(load(&plain.join("clv/config.toml"), false), Ok(None));
        assert_eq!(load(&plain, true), Ok(Some("width = 72\n".into())));
        assert_eq!(load(&dir, true), Err("not a regular file".into()));
        assert_eq!(load(&dir, false), Err("not a regular file".into()));
        assert_eq!(load(&file("latin", b"theme = \"\xe9\""), true), Err("not UTF-8 text".into()));
        let most = usize::try_from(MAX_SIZE).unwrap();
        assert!(load(&file("most", &vec![b'\n'; most]), true).is_ok_and(|text| text.is_some_and(|text| text.len() == most)));
        assert_eq!(load(&file("more", &vec![b'\n'; most + 1]), true), Err("larger than 1 MiB, the most of a config that clv reads".into()));
        // A pipe that nothing writes to is refused, not waited for.
        let pipe = dir.join("pipe");
        if std::process::Command::new("mkfifo").arg(&pipe).status().is_ok_and(|status| status.success()) {
            assert_eq!(load(&pipe, true), Err("not a regular file".into()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line's number counts from 1, by the breaks before a place; a place past the end is on the
    /// last line.
    #[test]
    fn a_place_is_on_the_line_its_breaks_say() {
        let text = "a = 1\n\nb = 2\n";
        assert_eq!([0, 5, 6, 7, 12, 13, 99].map(|at| Lines::of(text).at(at)), [1, 1, 2, 3, 3, 4, 4]);
        assert_eq!(Lines::of("").at(0), 1);
    }

    /// A directory of `test`'s own, `files` written in it, each its name and its text.
    fn dir_of(test: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("clview-config-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        dir
    }

    /// The config `config.toml` in `dir`, with what it imports.
    fn read_in(dir: &Path) -> Result<Config, String> {
        Config::read(Which::File(dir.join("config.toml").to_str().unwrap()), &catalog())
    }

    /// `dir`'s file `name` as a message names it.
    fn named(dir: &Path, name: &str) -> String {
        shown(&dir.join(name), std::env::var_os("HOME").map(PathBuf::from).as_deref())
    }

    /// The autosave file is read in time however many lines it has: 1 MiB of short names that this
    /// build does not know, each left out with its line, in well under the time that a scan of the
    /// file from its start for each line took (21 s here, on an M3 Max, for its 139,808 lines).
    #[test]
    fn an_autosave_file_of_many_lines_is_read_in_time() {
        let mut text = String::new();
        let mut n = 0u32;
        while text.len() < (1 << 20) - 16 {
            text.push_str(&format!("{n:x}=1\n"));
            n += 1;
        }
        let start = std::time::Instant::now();
        let (sets, warnings) = leniently(&text, &catalog(), "a.toml");
        let took = start.elapsed();
        assert!(took < std::time::Duration::from_secs(3), "{n} lines took {took:?}");
        // Said in a few lines, not one for each: the first ten, then how many more.
        assert_eq!((sets.len(), warnings.len()), (0, MAX_WARNINGS + 1));
        assert_eq!(warnings[0], "a.toml:1: unknown option 0: left out");
        assert_eq!(warnings[MAX_WARNINGS], format!("a.toml: {} more lines left out", n as usize - MAX_WARNINGS));
        // Imported at 16 places by a long path, it is said once.
        let long = "d".repeat(200);
        let imports = vec![format!("\"{long}/a.toml\""); 16].join(", ");
        let dir = dir_of("import-warnings", &[("config.toml", &format!("import = [{imports}]\nautosave-to = \"{long}/a.toml\"\n"))]);
        std::fs::create_dir_all(dir.join(&long)).unwrap();
        std::fs::write(dir.join(&long).join("a.toml"), &text).unwrap();
        let read = read_in(&dir).unwrap();
        assert_eq!(read.warnings.len(), MAX_WARNINGS + 1);
        assert!(read.warnings.iter().map(String::len).sum::<usize>() < 8 * 1024, "{:?}", read.warnings);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `import` reads its files at its place, in the order of its array: an option of the config
    /// above the line gives way to the same option in a file, one below it wins, and of two files
    /// the later wins. A file that is not there sets nothing. A path is from the config's
    /// directory, or whole.
    #[test]
    fn an_import_is_read_at_its_place_so_an_option_above_gives_way_and_one_below_wins() {
        let whole = dir_of("import-whole", &[("c.toml", "recurse = true\n")]);
        let config =
            format!("width = 72\nimport = [\"a.toml\", \"b.toml\", \"none.toml\", \"{}\"]\ntheme = \"light\"\n", whole.join("c.toml").display());
        let dir = dir_of(
            "import-place",
            &[("config.toml", &config), ("a.toml", "theme = \"dark\"\nwidth = 80\nper-row = 2\n"), ("b.toml", "per-row = 3\n")],
        );
        let read = read_in(&dir).unwrap();
        let from: Vec<(&str, From)> = read.options.iter().map(|set| (set.name, set.from)).collect();
        assert_eq!(
            from,
            [
                ("--width", From::Above),
                ("--theme", From::Imported(0)),
                ("--width", From::Imported(0)),
                ("--per-row", From::Imported(0)),
                ("--per-row", From::Imported(1)),
                ("--recurse", From::Imported(3)),
                ("--theme", From::Below),
            ]
        );
        let options = options(&read);
        let values = ["--width", "--theme", "--per-row"].map(|name| options.value(name));
        assert_eq!((values, options.has("--recurse")), ([Some("80"), Some("light"), Some("3")], true));
        // Each file, there or not, as written, as a message names it, and as opened.
        let imported: Vec<(&str, String)> = read.imported.iter().map(|imported| (imported.written.as_str(), imported.shown.clone())).collect();
        assert_eq!(imported.len(), 4);
        assert_eq!(imported[..3], [("a.toml", named(&dir, "a.toml")), ("b.toml", named(&dir, "b.toml")), ("none.toml", named(&dir, "none.toml"))]);
        assert_eq!(read.imported[3].path, whole.join("c.toml"));
        assert_eq!((read.import.map(|import| import.line), read.name.as_str()), (Some(2), "config.toml"));
        // None imported, or an empty array: the config alone, all of it above.
        let alone = read_in(&dir_of("import-none", &[("config.toml", "import = []\nwidth = 72\n")])).unwrap();
        assert_eq!(alone.options.iter().map(|set| set.from).collect::<Vec<_>>(), [From::Below]);
        let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&whole));
    }

    /// A config that leaves out the two lines saves to `config-autosave.toml` beside it, and reads it
    /// after its last option, so the saved value wins over every option of the config. One that names
    /// another file imports that one. `autosave-to = false` saves nothing and imports nothing; an
    /// `import` line of its own leaves the default file saved to and not read.
    #[test]
    fn a_config_that_leaves_out_the_two_lines_saves_beside_it_and_reads_the_file_last() {
        let dir = dir_of("import-default", &[("config.toml", "width = 72\n"), (AUTOSAVE_FILE, "width = 80\n"), ("x.toml", "width = 90\n")]);
        let read = read_in(&dir).unwrap();
        assert_eq!(
            read.autosave,
            Some(Autosave {
                shown: named(&dir, AUTOSAVE_FILE),
                path: dir.join(AUTOSAVE_FILE),
                imported: Some(0),
                places: vec![0],
                config: dir.join("config.toml")
            })
        );
        assert_eq!(read.import.as_ref().map(|import| import.paths.clone()), Some(vec![AUTOSAVE_FILE.to_owned()]));
        assert_eq!((options(&read).value("--width"), read.autosave_to.clone()), (Some("80"), None), "the saved value wins");
        let other = |config: &str| {
            std::fs::write(dir.join("config.toml"), config).unwrap();
            let read = read_in(&dir).unwrap();
            (options(&read).value("--width").map(str::to_owned), read.autosave.map(|autosave| (autosave.path, autosave.imported)))
        };
        assert_eq!(other("width = 72\nautosave-to = \"x.toml\"\n"), (Some("90".into()), Some((dir.join("x.toml"), Some(0)))));
        assert_eq!(other("width = 72\nautosave-to = false\n"), (Some("72".into()), None));
        assert_eq!(other("import = []\nwidth = 72\n"), (Some("72".into()), Some((dir.join(AUTOSAVE_FILE), None))));
        assert_eq!(other("import = [\"x.toml\"]\n"), (Some("90".into()), Some((dir.join(AUTOSAVE_FILE), None))));
        // The default that is the config itself is refused too, with no line to name.
        let own = dir_of("import-default-own", &[(AUTOSAVE_FILE, "")]);
        let why = Config::read(Which::File(own.join(AUTOSAVE_FILE).to_str().unwrap()), &catalog()).unwrap_err();
        assert_eq!(why, format!("{}: autosave-to: config-autosave.toml is this config: name another file", named(&own, AUTOSAVE_FILE)));
        let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&own));
    }

    /// A link where the autosave file goes that leads to the config, not made yet, is the config:
    /// refused when clv starts. A link that leads to a file not made yet is that file: an import of
    /// it is the autosave file.
    #[test]
    fn a_link_to_the_config_is_the_config_and_an_import_of_a_links_target_is_the_autosave_file() {
        let dir = dir_of("import-link", &[]);
        std::os::unix::fs::symlink("config.toml", dir.join(AUTOSAVE_FILE)).unwrap();
        let why = Config::read_at(&dir.join("config.toml"), false, None, &catalog()).unwrap_err();
        assert_eq!(why, format!("{}: autosave-to: config-autosave.toml is this config: name another file", dir.join("config.toml").display()));
        let other = dir_of("import-link-target", &[("config.toml", "import = [\"real.toml\"]\nautosave-to = \"a.toml\"\n")]);
        std::os::unix::fs::symlink("real.toml", other.join("a.toml")).unwrap();
        let read = read_in(&other).unwrap();
        assert_eq!(read.autosave.map(|autosave| autosave.imported), Some(Some(0)));
        let _ = (std::fs::remove_dir_all(&dir), std::fs::remove_dir_all(&other));
    }

    /// `--print-config` says what the config gives in place of a file imported twice from what is
    /// read elsewhere: not the same file at its other place.
    #[test]
    fn what_the_config_gives_in_place_of_a_file_imported_twice_is_read_elsewhere() {
        let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
        let config = "theme = \"light\"\nimport = [\"x.toml\", \"./x.toml\"]\nautosave-to = false\n";
        let dir = dir_of("import-twice-print", &[("config.toml", config), ("x.toml", "theme = \"dark\"\n")]);
        let read = read_in(&dir).unwrap();
        let options = super::super::configured(Parsed::default(), &read).unwrap();
        let text = written(&catalog, &options, &read, &settings, &Keymaps::new(&settings));
        assert!(text.contains("\ntheme = \"dark\"  # from ./x.toml; config.toml gives \"light\"\n"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The autosave file imported twice: what is read after its last place wins over it, and every
    /// place of it is left out of what the config gives without it. `pager` and `no-pager` both on
    /// in it are no reason to stop: the later is left out, and said.
    #[test]
    fn the_autosave_file_is_left_out_of_the_base_at_every_place_and_never_stops_the_reader() {
        let config = "recurse = false\nimport = [\"a.toml\", \"x.toml\", \"a.toml\"]\nautosave-to = \"a.toml\"\n";
        let dir = dir_of("import-twice", &[("config.toml", config), ("a.toml", "recurse = true\n"), ("x.toml", "recurse = false\n")]);
        let read = read_in(&dir).unwrap();
        assert_eq!(read.autosave.as_ref().map(|autosave| (autosave.imported, autosave.places.clone())), Some((Some(2), vec![0, 2])));
        assert!(options(&read).has("--recurse"), "the last place wins");
        let base = read.without_autosave();
        let from: Vec<From> = base.options.iter().map(|set| set.from).collect();
        assert_eq!(from, [From::Above, From::Imported(1)], "neither place of the autosave file in the base");
        assert!(!read.read_after_autosave(&["--recurse"]), "nothing after its last place");
        let _ = std::fs::remove_dir_all(&dir);
        let (sets, warnings) = leniently("pager = true\nwidth = 72\nno-pager = true\n", &catalog(), "a.toml");
        assert_eq!(sets.iter().map(|set| set.name).collect::<Vec<_>>(), ["--pager", "--width"]);
        assert_eq!(warnings, ["a.toml:3: pager and no-pager are both true: left out"]);
    }

    /// A flag set to `false` turns it off: in an imported file, it turns off a `true` above the
    /// `import` line, and gives way to a `true` below it.
    #[test]
    fn a_flag_set_to_false_in_an_import_turns_off_one_above_and_gives_way_to_one_below() {
        let on = |config: &str| {
            let dir = dir_of("import-flag", &[("config.toml", config), ("off.toml", "recurse = false\n")]);
            let on = options(&read_in(&dir).unwrap()).has("--recurse");
            let _ = std::fs::remove_dir_all(&dir);
            on
        };
        assert!(!on("recurse = true\nimport = [\"off.toml\"]\n"));
        assert!(on("import = [\"off.toml\"]\nrecurse = true\n"));
        assert!(on("recurse = true\n"), "nothing imported");
        assert!(!on("recurse = false\n") && !on("import = [\"off.toml\"]\n"));
    }

    /// What is wrong with an imported file is said with that file and its line. It holds options
    /// only: `import` and any table are refused, whatever is in them. An `import` line that is no
    /// array of strings, or names more than 16 files, is refused in the config.
    #[test]
    fn what_is_wrong_with_an_imported_file_says_that_file_and_its_line() {
        let wrong = |config: &str, imported: &str| {
            let dir = dir_of("import-wrong", &[("config.toml", config), ("x.toml", imported)]);
            let why = read_in(&dir).unwrap_err();
            let _ = std::fs::remove_dir_all(&dir);
            (why, named(&dir, "x.toml"), named(&dir, "config.toml"))
        };
        let import = "import = [\"x.toml\"]\n";
        for (imported, said) in [
            ("theme = \"dark\"\nwidth = 300\n", "2: width: expected window or 20–200, got 300"),
            ("[keys]\nx = \"quit\"\n", "1: keys: an imported file holds options only"),
            ("\nkeys = {}\n", "2: keys: an imported file holds options only"),
            ("import = []\n", "1: import: an imported file holds options only"),
            ("[other]\n", "1: other: an imported file holds options only"),
            ("width = { most = 3 }\n", "1: width: an imported file holds options only"),
            ("frobnicate = 1\n", "1: unknown option frobnicate"),
        ] {
            let (why, file, _) = wrong(import, imported);
            assert_eq!(why, format!("{file}:{said}"), "{imported:?}");
        }
        let (why, file, _) = wrong(import, "theme = ");
        assert!(why.starts_with(&format!("{file}:1: ")), "no TOML: {why}");
        for (config, said) in [
            ("import = \"x.toml\"\n", "1: import: expected an array of paths, each a string"),
            ("width = 72\nimport = [1]\n", "2: import: expected an array of paths, each a string"),
            ("import = [[\"x.toml\"]]\n", "1: import: expected an array of paths, each a string"),
        ] {
            let (why, _, file) = wrong(config, "");
            assert_eq!(why, format!("{file}:{said}"), "{config:?}");
        }
        let many = format!("import = [{}]\n", vec!["\"x.toml\""; 17].join(", "));
        let (why, _, file) = wrong(&many, "");
        assert_eq!(why, format!("{file}:1: import: expected at most 16 paths, got 17"));
        // One that is no regular file is refused as a config is.
        let dir = dir_of("import-dir", &[("config.toml", "import = [\"sub\"]\n")]);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        assert_eq!(read_in(&dir).unwrap_err(), format!("{}: not a regular file", named(&dir, "sub")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `pager` and `no-pager` are one option: of the two, the one read later wins, across files;
    /// one file that sets both to `true` is refused, with that file and its line.
    #[test]
    fn pager_and_no_pager_read_later_wins_across_files_and_one_file_sets_one() {
        let run = |config: &str, imported: &str| {
            let dir = dir_of("import-pager", &[("config.toml", config), ("x.toml", imported)]);
            let read = read_in(&dir).unwrap();
            let paging = super::super::configured(Parsed::default(), &read).map(|options| (options.has("--pager"), options.has("--no-pager")));
            let _ = std::fs::remove_dir_all(&dir);
            (paging, named(&dir, "x.toml"), named(&dir, "config.toml"))
        };
        assert_eq!(run("pager = true\nimport = [\"x.toml\"]\n", "no-pager = true\n").0, Ok((false, true)));
        assert_eq!(run("import = [\"x.toml\"]\npager = true\n", "no-pager = true\n").0, Ok((true, false)));
        assert_eq!(run("no-pager = true\nimport = [\"x.toml\"]\n", "no-pager = false\n").0, Ok((false, false)));
        assert_eq!(run("pager = true\nimport = [\"x.toml\"]\n", "pager = false\nno-pager = false\n").0, Ok((false, false)));
        let (both, file, _) = run("import = [\"x.toml\"]\n", "pager = true\nno-pager = true\n");
        assert_eq!(both, Err(format!("{file}:2: pager and no-pager are both true: set one of them")));
        let (both, _, file) = run("pager = true\nimport = [\"x.toml\"]\nno-pager = true\n", "");
        assert_eq!(both, Err(format!("{file}:3: pager and no-pager are both true: set one of them")));
    }

    /// What clv writes of the config in effect places each value where it was read: what the
    /// command line typed and what the config sets below `import` under the line, the rest above
    /// it; a value from an imported file says so, with what the config gives without it. Read
    /// back, with the same files beside it, it gives the same options.
    #[test]
    fn the_config_in_effect_places_each_value_above_or_below_import_and_reads_back() {
        let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
        let keymaps = Keymaps::new(&settings);
        let config = "theme = \"light\"\nrecurse = true\nimport = [\"x.toml\"]\nwidth = 72\n";
        let dir = dir_of("import-written", &[("config.toml", config), ("x.toml", "theme = \"dark\"\nrecurse = false\nwidth = 80\n")]);
        let read = read_in(&dir).unwrap();
        let typed: Vec<String> = ["--per-row", "2"].map(str::to_owned).to_vec();
        let typed = Parsed::parse(&typed, &catalog).unwrap();
        let in_effect = super::super::configured(typed.clone(), &read).unwrap();
        let text = written(&catalog, &in_effect, &read, &settings, &keymaps);
        let (above, below) = text.split_once("\nimport = [\"x.toml\"]\n").unwrap();
        // Below the line, the options until the banner of the keys.
        let below = below.split(&"#".repeat(RULE)).next().unwrap_or_default();
        assert!(above.contains("\ntheme = \"dark\"  # from x.toml; config.toml gives \"light\"\n"), "{text}");
        assert!(above.contains("\nrecurse = false  # from x.toml; config.toml gives true\n"), "{text}");
        assert!(below.contains("\nper-row = 2\n") && below.contains("\nwidth = 72\n") && !below.contains("theme"), "{text}");
        assert!(!above.contains("per-row = 2") && !above.contains("width = 72"), "{text}");
        // Read back beside the same file, with nothing typed: the same options in effect.
        std::fs::write(dir.join("config.toml"), &text).unwrap();
        let back = read_in(&dir).unwrap();
        let again = super::super::configured(Parsed::default(), &back).unwrap();
        for name in ["--theme", "--width", "--per-row"] {
            assert_eq!(again.value(name), in_effect.value(name), "{name}\n{text}");
        }
        assert_eq!(again.has("--recurse"), in_effect.has("--recurse"));
        // A flag that nothing sets is commented out still; with nothing imported, one group, and the
        // two lines commented out with their defaults, last.
        let none = written(&catalog, &Parsed::default(), &Config::default(), &settings, &keymaps);
        assert!(none.contains("\n# recurse = false\n") && !none.contains("\nimport ="), "{none}");
        let options = none.split("\n####").nth(2).unwrap_or_default();
        assert!(
            options.ends_with("\n# autosave-to = \"config-autosave.toml\"\n\n## The files that clv reads here, as if their lines were written here: the file\n## that clv saves to, by default. An option above this line gives way to them.\n## To keep an option of yours whatever is saved, write it below this line.\n## Takes an array of paths, from the directory of this file.\n# import = [\"config-autosave.toml\"]\n"),
            "{options}"
        );
        assert!(options.contains("\n## autosave-to = false saves nothing.\n"), "{options}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    proptest::proptest! {
        /// Whatever keys a config binds and unbinds, in one keymap and in both, what clv writes of
        /// the keymaps reads back to the same keymaps: the same keys for each command, in the same
        /// order, the same of them listed. No key is written both under `[keys]` and under the
        /// table of a keymap, and written again the file is the same file.
        #[test]
        fn the_keys_written_read_back_to_the_same_keymaps(
            bindings in proptest::collection::vec(
                (
                    proptest::option::of(proptest::bool::ANY),
                    "(a|b|c|x|q|j|J|n|g|/|=|D|\\[|\\]|enter|esc|space|up|ctrl-d|alt-v|backspace)",
                    "(quit|none|none|search|next|go-to|zoom-in|copy|back|leave|list-open|list-tile-down|list-filter|cycle-theme|increase-width|screen-down|rerender)",
                ),
                0..14,
            ),
        ) {
            let (catalog, settings): (Catalog, [&'static Setting; 2]) = (catalog(), [&SETTINGS[0], &SETTINGS[1]]);
            let mode = |list: Option<bool>| list.map(|list| if list { Mode::List } else { Mode::Pages });
            // A key once in each table, as TOML has it: the first of each.
            let mut given: Vec<Binding> = Vec::new();
            for (at, (list, key, command)) in bindings.iter().enumerate() {
                if !given.iter().any(|other| other.mode == mode(*list) && other.key == *key) {
                    given.push(Binding { mode: mode(*list), key: key.clone(), command: command.clone(), line: at, at });
                }
            }
            if let Ok(keymaps) = Keymaps::bound(&settings, &given) {
                let text = written(&catalog, &Parsed::default(), &Config::default(), &settings, &keymaps);
                let config = Config::parse(&text, &catalog);
                proptest::prop_assert!(config.is_ok(), "{:?}\n{}", config, text);
                let read = Keymaps::bound(&settings, &config.map(|config| config.keys).unwrap_or_default());
                proptest::prop_assert!(read.is_ok(), "{:?}\n{}", read, text);
                let read = read.unwrap_or_default();
                proptest::prop_assert_eq!(keys_of(&read, &settings), keys_of(&keymaps, &settings), "{}", text);
                proptest::prop_assert_eq!(&written(&catalog, &Parsed::default(), &Config::default(), &settings, &read), &text);
                let [both, pages, list] = tables(&text);
                let keys = |table: &str| {
                    let bound = table.lines().filter(|line| !line.starts_with("##") && !line.is_empty());
                    bound.filter_map(|line| line.trim_start_matches("# ").split_once(" = ")).map(|(key, _)| key.to_owned()).collect::<Vec<_>>()
                };
                for key in keys(&both) {
                    proptest::prop_assert!(!keys(&pages).contains(&key) && !keys(&list).contains(&key), "{} twice\n{}", key, text);
                }
            }
        }

        /// No text of a config makes clv panic: it sets options, or it says what is wrong. The
        /// text is nearly a config: names of the catalog and others, values of every kind, tables,
        /// any text at all somewhere in it, and all of that cut anywhere.
        #[test]
        fn no_text_of_a_config_panics(
            lines in proptest::collection::vec(
                (
                    "(width|theme|per-row|recurse|pager|pages|password|zoom|import|autosave-to|keys|keys.x|keys.pages.enter|keys.list.\"/\"|keys.ctrl-c|\\[keys\\]|\\[\\[a\\]\\]|[a-z.\"' -]{0,8})",
                    "( = |=| |\\.x = )",
                    "(72|300|-1|0x48|1e9|true|false|\"dark\"|\"auto\"|'window'|\"quit\"|\"none\"|\"list-open\"|\\[1, 2\\]|\\[\"a.toml\"\\]|\\[\\]|\\{ a = 1 \\}|1979-05-27|\"\"\"|[\\PC]{0,6})",
                ),
                0..12,
            ),
            junk in proptest::option::weighted(0.3, "\\PC{0,40}"),
            at in 0usize..13,
            cut in 0usize..400,
        ) {
            let mut lines: Vec<String> = lines.iter().map(|(name, equals, value)| format!("{name}{equals}{value}\n")).collect();
            // Any text at all in a few of them: most of those are no TOML, and say so.
            lines.insert(at.min(lines.len()), junk.unwrap_or_default());
            let text = lines.concat();
            // The keys it binds go on to the keymaps, which refuse them or take them.
            let keys = |text: &str| Config::parse(text, &catalog()).map(|config| super::super::commands::Keymaps::bound(&[], &config.keys));
            let _ = (sets(&text), keys(&text));
            let cut = (0..=cut.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
            let _ = (sets(&text[..cut]), keys(&text[..cut]));
        }
    }
}
