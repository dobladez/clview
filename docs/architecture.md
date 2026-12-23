# How clv works

This page is for working on the code: how a file becomes pages, how pages get to the terminal, what
is kept there, what can go wrong on the way, and why each choice was made. What clv does, as someone
using it sees it, is in [`docs/usage.md`](usage.md). How to build and test it, and the rules its code
keeps, are in [`CONTRIBUTING.md`](../CONTRIBUTING.md). The alternatives rejected, with their
evidence, are in [`docs/adr/`](adr/README.md).

The numbers were measured on the macOS laptop it was developed on (kitty 0.45, tmux 3.5a), by
black-box observation. The same probes, run again against kitty 0.49.2, found the same behaviour:
temporary files read and deleted, directly and through tmux, the same answers, the 320 MiB quota and
the cell size.

## The crate

A file, named on the command line, found in a directory or read from an archive, goes three steps:

1. **A backend opens it.** `source::BACKENDS` lists this build's. The backend whose claim on the
   file is the strongest ([Backends](#backends)) gives a `Source` of pages or, for an archive, a
   `Container` of files.
2. **The viewer asks for pages.** The pager or the printer asks the source for a page at a scale, and
   gets a `Frame` of pixels back. It knows what it shows only through the traits in `src/source.rs`.
3. **The pages reach the terminal**, as PNGs in the stream or raw pixels in a temporary file,
   directly or through tmux, and the pager keeps track of what the terminal still holds; or, without
   the graphics protocol, as [text cells](#text-cells-cellsrs).

### Layers

The code is three layers, and what each may depend on is a rule
([CONTRIBUTING](../CONTRIBUTING.md#rules), "The core never depends on an extension"):

| Layer | Where | What it is |
|---|---|---|
| **Core** | `src/main.rs`, `src/args.rs`, `src/encode.rs`, `src/view/` | The program: the entry point, the options, the pager and the printer, the terminal. It knows no file format |
| **Contract** | `src/source.rs` | How the core sees what it shows: the traits (`Backend`, `Source`, `Render`, `Pool`, `Frame`, `Container`), what passes between them (`Room`, `Bounds`, `Setting`), the generic sources it re-exports (`Directory`, `Joined`, `Later`, `Folder`) and `BACKENDS`, the one list of this build's backends |
| **Extensions** | `src/source/*.rs` | The backends, one each behind a cargo feature ([Backends](#backends)), and the modules that serve them |

- **The core depends on the contract alone.** Nothing in it names a module of `src/source/`:
  whatever the viewer needs of a source, `source.rs` declares or re-exports. The viewer doesn't
  even name `BACKENDS`: `main.rs`, wiring it all up, is the one core file that does, and hands the
  list to `view::run` and `view::print_help`; likewise `WORKERS`, the worker processes a backend
  may run clv again as (`clv --worker <name>`, which `main.rs` hands to `source::serve`). So the
  core builds and its tests run with no backend at all (`cargo clippy --no-default-features`).
- **The core knows no format.** What it says of one, in `--help`, in `?` or on the status line, is
  put together from what the backends declare ([Settings](#settings)): a sentence naming formats
  written in the core, or a setting moved into the contract for a backend to read, is the same
  mistake.
- **The contract names the extensions in two places**, `BACKENDS` and `WORKERS`, each line behind
  its feature, and uses the core only for its options' types (`args`); its tests also check no
  backend claims one of the viewer's keys.
- **An extension depends on the contract, and on the core's utilities**: `args` for its options,
  `encode` for a picture a document holds. Never on `src/view/`. Never on another backend by name:
  the spreadsheet backend prints a PDF and asks `BACKENDS` which backend opens it, through the
  `Backend` trait. A backend's library is named in its file alone (CONTRIBUTING's rule "A backend's
  library is its own"), so swapping a renderer touches one file.

`source::tests::the_viewer_names_no_backend` checks the first rule over every core file, and
the per-backend tests (`tests/it/pdfcraft.rs`, `resvg.rs`, `tar.rs`, `wordcraft.rs`,
`gridcraft.rs`, `deckcraft.rs`) that no file but the backend's names its libraries.

### Files

| Where | What it does |
|---|---|
| `src/main.rs`, `src/args.rs` | The entry point, which hands `source::BACKENDS` to the viewer, and `source::WORKERS` to `source::serve` when clv is run again as a worker; command-line options, the catalog that lists them ([The options catalog](#the-options-catalog-argsrs)), and page lists |
| `src/encode.rs` | Rendered pixels into a PNG, fast or small, with straight alpha. Pure. For the viewer, and for a document to hold a picture |
| `src/view/` | The viewer, below |
| `src/source.rs` | The traits (`Source`, `Render`, `Pool`, `Frame`, `Texts`, `Backend`, `Container`, `Worker`), `BACKENDS` and `WORKERS` |
| `src/source/<backend>.rs` | One backend each ([Backends](#backends)) |
| `src/source/svg/html.rs` | An SVG's HTML labels, laid out, recorded and painted by Blitz for `svg.rs`, in a worker process: the one file that names Blitz, both sides of that worker |
| `src/source/worker.rs` | A worker process of clv's own for any backend (`clv --worker <name>`): frames over its pipes, one request at a time under a deadline, its CPU time and its heap capped by itself (`Worker::takes`, `Worker::heap`), killed past them, or from another thread while its answer is awaited (`Kill`); a payload its own or shared (`Link::request_shared`, a file's bytes written from where the viewer holds them); at most six alive, of every kind ([ADR-0026](adr/0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md), [ADR-0027](adr/0027-a-pdfs-text-read-in-a-worker-process-for-its-heap-cap.md)) |
| `src/source/convert.rs` | The external tools' backend: a format shown through a program of the reader's, named in the config or shipped as a preset; the program run capped through `clv --run-capped`, and its output handed to the other backends ([External tools](#external-tools-convertrs)) |
| `src/source/convert/card.rs` | The notice cards that the external tools show in place of a file, as SVG: a blue-gray band with a sign and a title, over a gray card, a program's name in a monospace font |
| `src/source/threads.rs` | Render threads for a backend with nothing better |
| `src/source/texts.rs` | The queue a backend's `Texts` keeps: a thread that answers what is wanted of its text with the backend's `Answer`, the answers held for the viewer while still listed ([Searching a file's text](#searching-a-files-text-searchrs-pagerrs)) |
| `src/source/picture.rs` | The pictures a document refers to, and the fenced blocks it shows as pictures, drawn by the backends that show them |
| `src/source/dir.rs` | A directory as a `Container`: its files and subdirectories, in name order (`-r` for its subdirectories' files instead) |
| `src/source/joined.rs` | Several sources as one: a list's tiles |
| `src/source/later.rs` | A list's file not opened until its tile is wanted, and the threads that open them |
| `src/source/folder.rs` | A container as a list shows it, to be opened: one page, a folder drawn in code |
| `src/source/head.rs` | What the first bytes of a zip or a compound file say, for the presentation, Word, spreadsheet and epub backends |
| `src/source/markup.rs` | HTML cut into text, start tags with their attributes, and end tags, as the Word backend's importer cuts it: for the passes of clv's own over HTML before it is imported, the Word backend's and the epub's |
| `src/source/zipped.rs` | A zip read through the `zip` crate, within its limits, a panic of the crate's caught: a file whole, to a bound or its first bytes alone, holding no open file while idle. For the zip backend and the epub's |
| `src/source/tree.rs` | The directories an archive's names make, for zip and tar |
| `src/source/slug.rs` | A heading's id as GitHub gives it (`slugged`), for the Word backend's Markdown and the Org backend's headings, so that a link finds either alike |
| `assets/` | The icon `--help` shows: its drawing, and the PNG built into the binary |
| `build.rs` | The version `--help` and `--version` show, as `CLV_VERSION`: `Cargo.toml`'s, and past a release the commit, from `git describe` (`0.3.0+50.g3f677cb`, `.dirty` when tracked files changed). It reruns when a commit, a tag or a staged file changes the answer, and gives the version alone without git or outside clview's checkout |

## The viewer (`src/view/`)

| File | What it does |
|---|---|
| `mod.rs` | Arguments, the checks before drawing, printing pages without the pager (`--no-pager`, a single page), in rows as zoomed, choosing PNG compression and whether to try temporary files |
| `detect.rs` | Whether the terminal speaks the protocol, from the environment and its answer to a query, and the terminal's answers about its cell size and its background. Pure |
| `tty.rs` | `/dev/tty`: size, raw mode, and reads with a timeout through a reader thread (on macOS, `poll(2)` on `/dev/tty` answers `POLLNVAL` at once) |
| `keys.rs` | Bytes from the terminal into keys, and the terminal's answers to graphics commands and about its clipboard. Pure, total over any bytes |
| `fit.rs` | The render scale and the cells a page covers, the zoom, and how many pages share the window. Pure arithmetic |
| `kitty.rs` | The protocol's escape codes, and the Unicode placeholders used inside tmux. Pure |
| `cells.rs` | Rendered pixels into lines of text cells, for a terminal without the protocol ([Text cells](#text-cells-cellsrs)). Pure |
| `tmux.rs` | Asking tmux: its client's terminal, `allow-passthrough`, SSH, who shows the pane, what a pane holds, and the server's options. It knows nothing of images |
| `sweep.rs` | Pages printed inside tmux: recorded in the tmux server, and deleted from the terminal once no pane holds them. The rule is its own, the cells are read through `kitty.rs`, and tmux is asked only through `tmux.rs`: this pane, the panes, what one holds, and the records |
| `config.rs` | The reader's config: which file, read within its size, its TOML turned into options and key bindings by the names of the two catalogs, and every error with its line; and the config written as text, for `--generate-config` and `--print-config` ([The config](#the-config-configrs)) |
| `autosave.rs` | The autosave file: the settings changed in the pager merged into the file as read at quit, and written by a rename ([The autosave file](#the-autosave-file-autosavers)) |
| `commands.rs` | What the pager can do, by name (the catalog), and the keymaps that bind keys to it, for a file's pages and for a list; `?`'s lines and the status line's reminders, read from them ([Commands and keymaps](#commands-and-keymaps-commandsrs-pagerrs)). Pure |
| `pager.rs` | The pager: navigation (`Nav`, no IO), which looks each key up and runs its command, rendering and sending ahead, what is kept in the terminal, redraws |
| `search.rs` | A file's search (`/`): what is typed, the text read so far, folded, the matches in it and the one the reader is on ([Searching a file's text](#searching-a-files-text-searchrs-pagerrs)). No IO of its own |
| `hints.rs` | The labels over a page's links (`f`): their codes, what is typed of one, the wait for the pages' links, where each label goes on screen, and the image of their letters ([Following a file's links](#following-a-files-links-hintsrs-linkrs-pagerrs)). No IO of its own |
| `link.rs` | A link checked before anything is done with it: what a source gives as a page's links, a web address, a path. It opens and launches nothing |
| `files.rs` | Temporary files for a terminal on this machine, on a thread of their own |
| `icon.rs` | The icon beside `--help`'s first lines: whether it can show, where it goes, and its escape codes ([The icon in `--help`](#the-icon-in---help-iconrs)) |
| `path.rs` | The path that `P` copies: a file's or a folder's as the reader named it, from `$PWD` with its links kept, and a file in an archive by the archive's path and its own in it ([Copying to the clipboard](#copying-to-the-clipboard-cliprs)). No IO but `stat` |
| `clip.rs` | Copying a page to the clipboard (`c`), a link's address (`F`) and a file's path (`P`): the clipboard protocol's escape codes and OSC 52's, the scale a page is copied at, and a copy's way from the pool to the terminal's clipboard or the system's, on threads of its own |

The viewer is Unix only (macOS, Linux, FreeBSD): it needs `/dev/tty`. Nothing in it is `unsafe`.

### The options catalog (`args.rs`)

clv lists every option of a build once, in a `Catalog`, as it lists every command
([Commands and keymaps](#commands-and-keymaps-commandsrs-pagerrs)). `view::catalog` makes it: the
viewer's own options (`OPTIONS`), then each backend's own (`Backend::options`) and the option of
each of its settings (`Setting::option`), in the backends' order. The viewer names no backend
for it.

An `Entry` of the catalog is an `OptionSpec` and who declares it (`By`: the viewer, a backend,
or a setting). The `OptionSpec` holds these:

- its name, its short name and its alias
- its help line, and how `--help` writes its value
- the shape of its value (`Shape`): a flag, named values or a number in a range or either
  (`Shape::Value`), a page list, or free text
- whether a config may set it (`Settable`), and why not

A setting's option has the shape `Shape::Setting`: the catalog reads what it takes from the
setting itself (`Entry::named`, `Entry::numbers`: `auto` where the setting goes by the terminal's
background, its named values, its numbers). So a backend declares what a setting takes once.
`Catalog::declare` sets that shape whatever the backend wrote.

One parser reads a value: `Entry::read` gives an `Arg` (a named value, a number, pages or text).
A value that the option does not take gets one form of message, `expected auto, width or 1–8, got
9`, and `view::given` puts the option before it as the reader typed it. `Zoom`, `Protocol`,
`Compression` and where a setting starts (`view::starts`) are all made from an `Arg`.

`Parsed::parse` reads the command line against the catalog, and `--help` is made from it
(`view::usage`): the viewer's entries, then each backend's under what that backend shows.
`source::tests::every_option_says_what_its_value_is` holds every option of the build to a shape
that the catalog can read (`view::wrong_options`).

### The config (`config.rs`)

`view` reads the config after the command line and before any file
([ADR-0043](adr/0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md)). `--help`,
`--version` and `--worker` never get there: `main` handles them first, so a worker process reads
no config.

- **Which file.** `view::which` reads `--config` and `--no-config` (`config::Which`). For the
  reader's own file, `config::own` takes `XDG_CONFIG_HOME` when it holds an absolute path, and
  `.config` in `HOME` otherwise.
- **Reading it.** `config::load` refuses what is not a regular file before it opens it, since
  to open a pipe that nothing writes to would wait for ever. It asks the size of the file it
  opened, and reads at most `MAX_SIZE` (1 MiB) and one byte, because a file can grow. A file that
  is not there is no config, unless `--config` named it.
- **Parsing it.** `Config::parse` reads the text with `toml::de::DeTable`, which gives the place
  of every key and value. A table of `toml` keeps its keys by name, so `parse` sorts them by
  where each is: the options come out in the order of the file. Each `config::Set` says where its
  line is (`config::From`): the config above its `import` line, below it, or an imported file.
- **Imports.** `parse` takes the `import` line out of the top level (`config::imports`: an array of
  at most `MAX_IMPORTS`, 16, strings). `Config::read_imports` joins each path to the directory of the
  config as opened, reads it with `load` and `Config::part` (which refuses `import` and any table in
  an imported file), and splices its `Set`s in at the place of the line. So `Config::options` is in
  the order clv reads them. `Parsed::configure` puts each before those of the config set until then,
  so the one read later wins, and the command line still comes first
  ([ADR-0046](adr/0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md)).
  `Config::wrong_with` names the file of a `Set`. `view::configured` keeps `pager` and `no-pager`
  one option: one file that sets both on is refused, and of the two that end up on, the one read
  later wins. `config::option` finds the entry
  of the catalog whose name without the dashes is the key (`OptionSpec::key`). It refuses an
  unknown name, an option that a config may not set (`Settable::No`, with why), and an old name
  (`zoom`).
- **A value.** `config::given` turns a TOML value into the text that the command line would
  give: a string as it is, an integer in base ten. It then reads that text with `Entry::read`,
  the parser of the command line, so the two give the same message for the same bad value. A
  flag is a boolean: `Set::on` is `false` for `false`, and `Parsed::has` gives the state of the
  first entry for the name, so a flag set to `false` turns it off (`Parsed::stated` says it was
  set at all).
- **Keys.** `config::bindings` reads the tables `[keys]`, `[keys.pages]` and `[keys.list]` into
  `commands::Binding`s: the keymap (`None` for `[keys]`), the key and the command as written,
  and the place. It checks only that each value is a string. `Keymaps::bound` knows the keys and
  the commands ([Commands and keymaps](#commands-and-keymaps-commandsrs-pagerrs)), and its
  refusals come back with their line.
- **A backend's table.** `Catalog::declare_table` lists each table that a backend reads
  (`Backend::table`), with its template. `parse` reads `[<name>.…]` for each into `Config::tables`
  through `config::neutral`, which keeps each value's line and goes at most `MAX_DEPTH`, 8, levels
  down. `Config::part` refuses such a table in an imported file, and the autosave file leaves it out
  with a warning, so an external tool comes from the reader's own config alone. `view::configure`
  hands each table to its backend, and `print_help` does too, warning rather than failing when the
  config is wrong. `print_help` parses the options given after `--help` as a run does, and reads
  the config that `--config` or `--no-config` asks for (`which`).
- **Names.** An option of `Shape::Names` (`approve-tools`) is `a,b` on the command line and an
  array of strings in a config. `given` joins the array with commas, and `args::names` reads
  either: words of letters, digits, `-` and `_`, in lower case, each once. `value_written` writes
  them back as an array.
- **An error** is a `Wrong`: the line and why. `Config::read` puts the file before it, written
  from the reader's home (`~/.config/clv/config.toml:3: …`). The message goes out through
  `printable` like every other, in `view::run`.

**The config as text.** `config::written` makes a config from the two catalogs of the build, for
`--print-config` and for `--generate-config`:

- Each option that a config may set (`Catalog::options`, `Settable::Yes`): its help lines (one
  from each backend that declares the setting), what it takes (`Entry::takes`), and a line
  `name = value`. The value is what the options give, or else the default (`Entry::default`: a
  setting's `auto` or its default, another option's first named value).
- The three tables of the keys, `[keys]`, `[keys.pages]` and `[keys.list]`
  (`config::keys_written`). `config::lines` makes the lines of each keymap: the commands in the
  groups that `?` lists them in (`commands::groups`), each under what its line says, and for
  each command every key bound to it without a number (`Keymap::all`, the keys that `?` doesn't
  list too). `ctrl-c` and the bindings with a number are left out, and two lines of help say so.
- Each table that a backend declares, after the options and before the keys
  (`config::tables_written`, each part through `config::table_written`). The config's tables keep
  their order, since `convert::chosen` runs the first of two tools that claim a file alike. A table
  with the name of an example of the backend's template, in any case, goes in that example's place
  where that order allows it. Each other example goes before the config's tables that come after
  it in the template, commented out (`# [tool.Graphviz]`). No blank line comes between them, so a
  template whose example lost its `# ` is the text that clv writes.

With an `import` line, the options are in two groups (`config::option_written` says which): below
the line what the command line typed (`Parsed::by_config`) and what the config sets below it, above
it the rest, and the line between them. A value from an imported file gets a comment, through
`printable`, with the file as written and the value read before it, or the default.
`view::print_config` puts a width that yields to a typed count back as typed, at its default
(`Parsed::type_in`), where an imported file sets one in numbers. `per-row` and `tile-width` in
one group are printed so that the one that wins in a list is the later.

A line gets `# ` before it unless something set it: an option that is given (`Parsed::stated`), a
key bound otherwise than by default, and a key unbound (written `none` under the command that
had it). An explanation is `## `, or `##` alone for an empty line of one. Each of the five
parts (the options, the keys, and the three tables) starts with a banner (`config::banner`): a
rule of 78 `#`, the part's title, and a rule. A rule starts with `##`, so it is an explanation
by the file's own words, and no setting's line. The three lines that start the tables are never commented out: an empty
table sets nothing, and a reader who takes the `# ` from one key has bound it. With every table
commented out, a key uncommented under one was read as an option of the top level. So with
nothing given and the default keymaps, the file sets nothing: that is the template, and
`view::generate` writes it (`config::generate`, with `create_new`, so never over a file, a
directory or a link) and prints its path whole (`config::whole`). `view` handles
`--generate-config` before it reads the config of the run, and `--print-config` after it, both
before `file_args`, since neither takes a file.

**A config brought up to the template**
([ADR-0054](adr/0054-a-config-brought-up-to-the-template-is-written-beside-it.md)). Where
`config::generate` finds something at the place (`false`), `view::generate` reads it with
`Config::read_from`, which must find a file there, whatever `--no-config` says. It checks it as
`view` and `print_config` check a run's config: `configured`, `configure` with the backends,
`asked`, `given` for each option, and `Keymaps::bound`. `Config::own` keeps the config's own
lines: no `Set` from `From::Imported`, and the `import` line only where the file writes it.
`Config::read_at` fills in the default `import` with line 0, which `config::written` would write
set. `config::written` writes those lines with an empty command line. `config::merge` writes the
text to `config::beside`: the config's directory as named, so a link's, and its name with `.new`
before its extension. It writes nothing where the config, or the file beside it, is the text
already. It refuses:

- a file beside it with other text;
- a file beside it that the config imports or saves to (`Config::imported`, `Config::autosave`,
  compared through `config::names`), since a run would refuse a config there or write over it.
  `config::names` takes a path that is not there as the new file in any case, for APFS;
- a text past `config::MAX_SIZE`, which `config::load` would refuse to read.

`config::published` writes the text to a file of its own first (`config::staged`): beside the new
file, `.clv-<pid>`, a name as short whatever the config's, made with `create_new` at `0o600`. A run
killed as it wrote leaves that file, so a later run of the same process id takes the next count
(`.clv-<pid>.1`). Written and synced, the file gets its access, then a hard link
(`std::fs::hard_link`) gives it the new file's name. The link fails where something is there, a
link that leads nowhere too, and the staging file is removed in every case. So a write cut short,
by an error or by `SIGXFSZ` past `ulimit -f`, leaves no part of the text at the new file's name.
Where the link fails because a file is there, `config::held` reads it again: another run's file
with the same text is `Merged::There`. A link that fails otherwise (`config::Unpublished`) says
that the file system refused a hard link. `config::given_access` gives the file the config's mode,
with `0o600` added, and the config's group through `fchown`. Where the reader is not in that group,
the group and others get nothing: a new file takes its directory's group on macOS. The umask plays
no part.

The message's `diff` command names each path as one word to a shell (`config::for_a_shell`,
through `config::typed`), built from the path, not from how a message shows it. A path under
`HOME` starts with `~/`, and any other `~` is quoted. A path that `printable` would change, with a
control character or bytes that are not UTF-8, gives no command.

### The autosave file (`autosave.rs`)

clv never edits the config: it writes the settings that the reader changed in the pager to the
file that the config's `autosave-to` line names, when the pager quits
([ADR-0046](adr/0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md)).

- **The defaults.** `Config::read` reads a config that is not there as an empty one, with the
  defaults of the two lines (`Which::Own` and `Which::File`; `Which::None` gives none). A config
  without `autosave-to` saves to `config::AUTOSAVE_FILE` beside it (`Config::saved_as`), and one
  without `import` imports that file after its last option. `config::written` writes both lines
  last of the options, commented out with their defaults unless the config sets them, or the
  default imports a file. The tests' shared config home holds `autosave-to = false`
  (`tests/it/bin.rs`'s `shared_config_home`), so that no test saves there for the next.
- **Reading it.** `Config::autosave_at` joins the path to the config's directory, and refuses one
  that is the config itself (`config::same_file`: each path followed through its links first, by
  `config::target`, then the device and the inode where both are there, else the place, its
  directory resolved). So a link that leads to a config not made yet is that config. `Config::read_imports` reads an import that is the same file
  with `config::leniently`, an option at a time: what it can't read goes to `Config::warnings`,
  which `view` says on stderr, and the rest is read; of `pager` and `no-pager` both on, the later.
  It says at most `MAX_WARNINGS` (10) lines one by one, then how many more, and only at the file's
  first place among the imports.
  It marks its last place (`Autosave::imported`), which what is read after it wins over, and every
  place (`Autosave::places`), all left out of the base. `config::Lines` says a key's line by a
  search among the text's line breaks, so a file of many keys costs no rescan of it for each.
- **What the reader set.** `pager.rs`'s `Settings` keeps a `Record`: each setting's value that its
  own command set last (`Settings::asked`, from `Nav::turn`), and of those the values that held. A
  setting that only redraws holds at once. One whose effect is a new layout holds once the
  document on screen is laid out at it (`Settings::laid`, from `Pager::relayout` and as soon as a
  new layout is put on screen, before the next key), and
  `Settings::put_back` takes back what a failed layout did not hold. `Nav::width_gives_way` asks
  the default of each width it sets back (`Settings::asked`), which holds once the count is laid
  out. `Settings::tiles` is the list's zoom that a key set last: set by `Nav::zoom_to` at
  once, a count as the width the last draw's window gives it, and again by `Nav::keep_tiles` as drawn
  (a list made again or gone into takes a count not yet kept with it, `Nav::zoomed_as`),
  and `Settings::auto_turned` says that `R` turned auto-reload. `pager::run` returns them as a
  `pager::Saved`, only when the pager quits as asked: an error returns no record.
- **What it saves.** `view::changes` works out each value's base: the config without the
  autosave file (`Config::without_autosave`) through `view::configured` and `view::asked`, with no
  command line, and `auto` by this run's background (`view::starting`). A value at its base is
  removed (`autosave::Change::Remove`), and any other written as `config::value_written` writes
  it. What something read after the autosave file sets is not saved
  (`Config::read_after_autosave`); for the list's zoom, `per-row` counts too.
- **Writing it.** `autosave::save` reads the file again as bytes (`config::load_bytes`), writes over
  it only when its first line is `autosave::FIRST`, takes one that is no UTF-8 past that line as
  broken (written again from this run's changes alone), and merges (`autosave::merged`, pure): the options in the order of the
  catalog, a line this run leaves alone as it was, the lines whose names this build does not know
  at the end, and no `import`, `autosave-to` or table. A text past `config::MAX_SIZE` is not
  written. A symbolic link is never replaced: `config::target` follows the last part of the path,
  link by link (at most `MAX_LINKS`, 40), to the file it leads to, which is read, checked and
  written; a file that is the config, by a link come since clv started, is not. `autosave::write` writes `.<name>-<pid>-<n>` beside that file with `create_new`, renames
  it over the file, and removes it on a failure only when it made it. With nothing changed, the
  file is not touched.

**A key that both keymaps bind alike is written once, under `[keys]`.** Two lines are alike
when they are the same `Said`: the same key, the same command or `none`, set or not in both. So
`q = "quit"` is in the file once, and `j` is under each keymap's table, with its command there. A
line under `[keys]` has what `?` says of it in each keymap, where the two differ (`In the pages
of a file: …`, `In a list: …`). A key is never both under `[keys]` and under a keymap's table,
since a keymap has one line for a key.

One rule keeps some keys out of `[keys]`: the order of a command's keys. `Keymaps::bound` reads
the keys in the order of the file, and `[keys]` comes first. So of the keys that the config
binds to a command, `keys_written` puts under `[keys]` only those that come first in both
keymaps, in the same order. A key behind one that is bound in one keymap alone stays under the
two tables. `the_keys_written_read_back_to_the_same_keymaps` is the property test: whatever a
config binds and unbinds, in one keymap and in both, the file written reads back to the same
keys for each command, in the same order, and no key is written twice.

A line in the wrong part of the file says where it goes, since TOML puts a line under the last
table above it. `Config::parse` adds to `unknown option x` that `x` is a key, when the name
reads as one (`keys::named`) and its value is a string. `config::bindings` refuses a name of
the options catalog under a table of keys, and says to write it above `[keys]`.

What `--print-config` prints must be a config that clv takes, and that shows a file as the run
that printed it does. Three things keep that so:

- `view::print_config` checks the options before it writes them, through `view::asked`, which a
  run calls too: every value read against the catalog, and `--pager` with `--no-pager`. So the
  two refuse the same things with the same words. It also reads every other option that a config
  may set.
- `config::value_written` writes a number as `Entry::read` read it, in base ten. The text as
  typed can be no TOML integer (`03`), though `u32` parsing takes it.
- `view::widths` says which width wins over a count to a row, and which yields to one. A run
  and `print_config` both go by it. The config's width that yields to a count typed is printed
  as not set (`Parsed::without_config`), as a file shown alone is opened without it.

`source::tests::the_template_uncommented_is_no_config` takes the `# ` from every such line of the
build's template (`view::wrong_template`). clv must take the result, and it must give the options
and the keymaps of no config: the keymaps equal as `Keymaps`, so in the order of their keys and
in which keys `?` lists. The test also counts the keys written against those that a config can
write (`commands::writable`).

`view::configured` then adds what the config sets to the `Parsed` options, after the command
line's (`Parsed::configure`): `Parsed::value` gives the first, so the command line wins, and
`takes_all` stays one check. `--pager` and `--no-pager` are one option there: either on the
command line keeps both of the config's out. `Parsed::by_config` says which options go by the
config.

`view` uses that for a width against a count to a row. Both typed, the width wins, with a
warning. With one typed, the typed one wins, with none. The hard case is a width from the config
against a count typed: the backend reads `--width` from the options when it opens a file, so
`view` opens a file shown alone with the options less the config's width (`Parsed::without_config`,
`Opener::alone`), and starts the setting at its default if that file is a document. A list's
files are opened with all the options, and so is a file with `--pages`, where the count is the
zoom alone.

## Sources (`src/source.rs`)

The pager and the printer never see a PDF. They see a `Source`: how many pages it has, each
page's size in the source's own unit (points, for a PDF), a renderer on this thread for printing,
and a pool of render threads for the pager. A render is asked for as a page and a scale (output
pixels per unit) and comes back as a `Frame`: premultiplied RGBA in the backend's own buffer, so
the pixels reach the terminal without a copy, or the error, and the warnings for the reader.

Each backend brings its own threads, because only it knows how to stop a page. The PDF
backend's pool tells a page that takes too long to stop at its next drawing operator, retries a
page that had only waited behind another page's decode, and bounds the threads it replaces; a
pool in the viewer could only abandon the thread. What the pager relies on is that pool's contract:
`set_queue` replaces the renders wanted, most urgent first; a result is delivered only while its
request is still listed; `try_recv` never blocks. A backend that has no better way, such as
images and drawings, gets plain threads from `source/threads.rs`: a render once begun runs to its
end, and one no longer wanted is dropped when it is done; a render that panics comes back as a
failed page.

A file is opened from an `Input`: its first 1,024 bytes, read to choose a backend, and the rest
still to read. One held in another file (an archive's) is read through what its holder gives: the
whole file, every time it is asked (`Again`); the whole file within a bound, or nothing past it
(`Bounded`); its first bytes alone (`Start`); and what is beside it in the holder (`Near`, with the
file's own path from the holder's top), a path from the top to a held `Input` of its own. The last
three are the holder's to give or not: a reader without them reads the whole file, and finds
nothing beside it
([ADR-0037](adr/0037-what-is-beside-a-held-file-is-read-from-its-holder.md)).

A source may give its text too, for the reader to search: `Source::texts` is `None` by default,
and otherwise a `Texts`, which keeps the pool's contract for another kind of work
([Searching a file's text](#searching-a-files-text-searchrs-pagerrs)). And its links, for the
reader to follow: `Source::links`, `None` by default, otherwise a `Links`, under the same contract
([Following a file's links](#following-a-files-links-hintsrs-linkrs-pagerrs)).

A source may ask the reader to approve something before it shows the file: `Source::consent`, `None`
by default, otherwise a `Consent`. It holds the name to show, the option and the value that keep
the choice, and two closures: `allow`, which approves it in the backend, and `given`, which says
whether it is approved now. `once` says that it approves the file alone: the viewer then keeps
nothing for the autosave file. The viewer names nothing that it approves: the `approve-tool`
command calls `allow`, and puts the option's value in the autosave file unless `once`.
`Source::allowed_since` says whether the reader has approved, since the source was opened, something
that it was opened without. By default, that is its own consent. A document answers for its pictures and
blocks. The pager then opens the file again ([External tools](#external-tools-convertrs)).

A source may name its pages too: `Source::label`, `None` by default, which a presentation's steps
give (`slide 7, step 2 of 3`). The pager asks it of each page once, when it makes a level
(`labels_of`). It keeps each label made printable and cut to 40 characters (`MAX_LABEL`) in
`Nav::labels`, and keeps none when no page has one. `Nav::place` writes the label after the page,
`page 12/40 · slide 7, step 2 of 3`, but not with more than one page on screen. The place is as wide
on every page as on the page with the longest label, so the right side of the status line stays put.

## Backends

A `Backend` opens sources. `source::BACKENDS` lists this build's. Each makes a claim on a file
(`Backend::claim`), going by the file's first 1024 bytes and its name: a `Claim` names the format
that the backend would open the file as, and what the claim rests on, its `Basis`. A file goes to
the backend whose claim is the strongest (`source::opener`,
[ADR-0050](adr/0050-the-strongest-claim-on-a-file-wins-by-what-it-rests-on.md)). The rungs, from
the strongest:

| `Basis` | What the claim rests on |
|---|---|
| `Config` | A table of the reader's config names the format |
| `Content` | Bytes or a structure that only this format has: a signature where the format puts it, what a zip of its kind holds, a root element, a tar header |
| `ContainerAndName` | The signature of a container that many formats share (a zip, a compound file, gzip), and a name of the format |
| `Container` | Such a signature alone: a zip, a compression |
| `Name` | An extension, or a line of the text that names the format (an Emacs mode line), with or without what else the text says: that it is text, a diagram's first word |
| `Mark` | Bytes that other formats' files can hold too: a PDF's header past its first byte, and a picture's signature in letters at the start of a file with no NUL in its first 1024 bytes, which may be text |

`source::claims` gives each claim on a file, and `source::chosen` picks among them. The order of
`BACKENDS` settles only two claims on one rung, where the first asked wins. Of two marks, the
backend whose formats go by the file's name comes first. So a backend claims whatever it would
open and says truly how it knows, and no backend asks another about a file.

`--which` prints the claims ([Which backend shows a file](usage.md#which-backend-shows-a-file)).
`view::say_which` handles it once the config is read and the backends are configured, so that
the external tools' claims are there. `source::which` opens each file as far as its first 1024
bytes and gives its `claims` and the one `chosen`, as a `Which`. Nothing is opened, and no
program runs. Where the backend chosen wraps another file, `Backend::unwrapped` gives that
file's first bytes and the backends that it is opened among, and `which` gives the claims on it
too, one step and no further. Only the tar backend implements it, for a compression: a tar
within goes among the tar backend alone, and any other file among the other backends, as
`Tar::open` picks.

The pager says why a file went to its backend where a claim on the file's extension lost.
`source::why` gives the words, from the claims on an `Input`: the format chosen, what its claim
rests on (`Basis::rests_on`), and the formats of the claims that lost and carry an extension.
It gives none where no such claim lost. `Opener::file` asks it before the `Input` is consumed, and
keeps it in `Pages::why`, or in `Item::Later` for a tile opened later. `Level::new` puts it, after
the file's name, in `Nav::reason`, and starts `Nav::notice` with it, before the offer of a place
of contents. A notice that starts with the reason is a warning (`Nav::warned`): `Nav::painted`
paints that part black on yellow, as the warning that a file changed on disk, and the notice has
the line for `WARNING`, 3 seconds, not `NOTICE`'s 1 second (`Nav::notice_lasts`, `Moment::over`).
A layout keeps the notice and the reason only as `Pager` keeps a notice for any file that is laid
out again.

The spreadsheet, epub, Org and Mermaid backends go through `opener` too, among the other backends,
for the PDF, HTML or SVG that they make. So do the tar backend, for what a file compressed alone
unpacks to, and the external tools' backend, for whatever its program writes. A file's first bytes
are read once and handed on with the rest of the file (`Input`), so a pipe opens as well as a
file. A backend opens a file to pages (`Opened::Pages`) or, for an archive, to the files it holds
(`Opened::Files`, a `Container`).

All are on by default, and asked in this order, which settles only claims on one rung:

| Asked | File | Feature | How it tells its files | Why asked there |
|---|---|---|---|---|
| 1 | `convert.rs` | `convert` | A converter's extensions, in any case, an extension of several parts (`1.gz`) too, and one of its `starts-with` where it has them: from the reader's config, by the config; and the presets, their programs found or not, by the name | First: a fenced block goes to the first backend that lists its language, so a reader's tool for a language draws its blocks; and a preset wins a tie on the name rung, against an Org mode line |
| 2 | `svg.rs` (`svg/html.rs`: its HTML labels, with `svg-html`) | `svg` (`svg-html`) | XML whose root element is `<svg>`, after whatever may come first (a declaration, comments, a doctype), and svgz, gzipped, by what it unpacks to; a file whose first 1024 bytes end before its root element, by its name, and gzipped, by its container and its name | Anywhere: a root element is content, which wins over tar's claim on a compression |
| 3 | `mermaid.rs` | `mermaid`, which brings `svg` | Its name alone: `.mermaid` and text; `.mmd` and text whose first line past a BOM, blank lines, `%%` comments and front matter, within the first 1024 bytes, starts with a kind of diagram merman draws (the first word of each label in `merman::diagram_header_facts()`, in its case, followed by a space, a `-` or the line's end), or is an `%%{init` directive, since MultiMarkdown is `.mmd` too | |
| 4 | `tar.rs` | `tar` | A POSIX or GNU header first (`ustar`, its checksum right), its content; gzip, bzip2 and xz by their signature, a container's: a compressed tar as an archive, anything else as the file it unpacks to | Before the pictures: a tar starts with its first file's name, which may start as a picture's signature does (`P1/`) |
| 5 | `deckcraft.rs` | `slides` | A pptx and its kin, a zip, by a file in `ppt/` among those its first 1024 bytes hold, or by a PowerPoint name, unless the zip's first file is `mimetype` or a file among those its first 1024 bytes hold is in `word/` or `xl/`; a PowerPoint 97-2003 presentation, a compound file, by such a name only; a compound file with a pptx's name, to say that it is protected or not a presentation. The file in `ppt/` is content; the rest is a container and a name | Before the Word backend: a zip that holds both `ppt/` and `word/` is a presentation |
| 6 | `wordcraft.rs` | `word` | An RTF by its first bytes (`{\rtf`); an odt, a zip, by its first file (`mimetype`, saying OpenDocument text); a docx, a zip, by a file in `word/` among those its first 1024 bytes hold, or by a Word name; a Word 97-2003 document, a compound file, by such a name only; HTML by how it starts (a doctype or an `html` element), or by its name and that it is text; Markdown by its name only, and that it is text. What a zip holds is asked before its name, and is content, as an RTF's start and HTML's are; a zip or a compound file with a name is a container and a name | Before Org: see there |
| 7 | `org.rs` | `org`, which brings `word` | Its name, `.org` or `.org_archive` in any case, and text (no NUL, few controls; UTF-16 by its BOM); or text whose first line, or second after a `#!` line, holds an Emacs mode line naming Org (`-*- org -*-`, `mode: org` among its variables), whatever its name | After the documents' backend, which so names its formats before Org's where the viewer names those that have a setting: a `.md` whose first line says Org is Markdown |
| 8 | `gridcraft.rs` | `sheet`, which brings `pdf` | An ods, a zip, by its first file (`mimetype`, saying OpenDocument spreadsheet); an Excel workbook, a zip, by a file in `xl/` among those its first 1024 bytes hold, or by an Excel name; an Excel 97-2003 workbook, a compound file, by such a name only; values separated by commas or tabs by their name only, and text. What a zip holds is asked before its name | |
| 9 | `epub.rs` | `epub`, which brings `word` | A zip whose first file is `mimetype`, stored, saying `application/epub+zip`, whatever its name; a zip named `.epub` whose first file isn't a stored `mimetype`, by its container and its name | |
| 10 | `pdfcraft.rs` | `pdf` | `%PDF-` first, its content; as a mark, `%PDF-` further in its first 1024 bytes, where ISO 32000-2 lets readers allow bytes before the header | Before the pictures: of two marks that the name doesn't settle, the PDF's |
| 11 | `image.rs` | `image` | Their signatures, as the `image` crate tells them: content, but a mark for a signature that starts with a letter, a digit or a sign (`BM`, `P1` to `P7`, `GIF89a`) in a file with no NUL in its first 1024 bytes, since a note may start so; TGA, which has none, by its name | After tar: see there |
| 12 | `zip.rs` | `zip` | Its signature (`PK`), whatever its name, a container's | Anywhere: a zip that a format's backend claims goes there, by what it holds or by its name |

`source/head.rs` reads what a zip's first files say, for the Word, spreadsheet and epub backends.

### What a backend says of itself

Each backend declares its own options (`Backend::options`): the viewer parses the command line
against its own and every backend's, lists them in `--help` under the backends that take some,
and refuses one the chosen backend doesn't take. The backend's `open` gets the parsed command line
and reads its own options from it, so an option that belongs to one kind of file (a PDF's
`--password`) is the backend's, never the viewer's. The viewer opens every file through
`Backend::open_at`, which adds the `Room` the file is shown in ([The room a document is laid out
for](#the-room-a-document-is-laid-out-for)): a default method calling `open`, which only the
documents' backend overrides, for the files that have no page of their own.

A backend may read a table of the config too: `Backend::table` names it (`tool`, for
`[tool.<Name>]`). The viewer reads the table and hands it to `Backend::configure` as a
`source::Table` of `Item`s (a key, its line, its `Data`), never as the `toml` crate's types,
together with the parsed options. `configure` runs once, before any file opens, and its error
comes back with the line. `Backend::template` gives the table that `--generate-config` writes
commented out, `Backend::tabled` a table (`Tabled`) that `--help` lays out last, under a heading
of its own (`laid_out`, which wraps a heading wider than the table), and `Backend::refused` the consents that the backend refused without a page to ask on (a
document's block): the pager asks for them after each draw.

A backend declares its settings the same way (`Backend::settings`), what the reader may change while
its files are shown, and its formats say which of them have each: [Settings](#settings).

A backend whose `open` costs more than a list should spend on a file the reader may never come to says
so, going by the file's name and first bytes (`Backend::deferred`), with what a list needs unopened:
the settings it has. Documents, PDFs, drawings, Mermaid diagrams and spreadsheets defer. Images don't, as
their `open` reads a header, and archives don't, as a tar may turn out not to hold files. A backend that
defers promises pages, never a container
([ADR-0019](adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md)). Such a file is opened
for its tile through `Backend::open_tile`, which calls `open_at` by default. A backend may open only
what the tile's page needs there. The source it gives then says so (`Source::tile`), and the pager
lays it out again, whole, when the reader goes into it. The epub backend does this
([ADR-0041](adr/0041-a-books-tile-is-its-first-page-alone.md)), and so does the PDF backend
([ADR-0042](adr/0042-a-pdfs-tile-is-the-file-itself-measured-by-hayro.md)). The documents' backend
keeps no layout of a file that it opens so
([ADR-0055](adr/0055-a-document-shown-alone-keeps-its-layout-for-its-first-render.md)). A backend
that shows its file as another's passes a tile on as a tile, so that the other backend keeps of
it only what it keeps of a tile: the Org and epub backends through `source::opened_through`, and
the external tools through `convert::Open`.

A backend says what it shows in a word or two (`Backend::shows`: "PDFs", "documents"), which
messages and `--help` give, and which formats (`Backend::formats`): each a `Format`, its name, the
extensions that tell a file of it where its first bytes can't, and its `fences`, the languages a
document's fenced block of it is written in (Mermaid's `mermaid`), which only a backend that says
`draws_pictures` lists, and no two the same (`a_fence_is_listed_once_and_only_by_a_backend_that_draws_pictures`).
`source::fenced` finds the backend that lists a language, as `shown_by` finds the one that opens a
file, so the documents' backend draws a block without naming who draws it
([ADR-0032](adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)). `--help`
lists the formats last, under what their backend shows, a format's fences after its extensions
(`listed`), nothing about formats written in the viewer. A backend takes them from
the tables its `claim` goes by (the image backend's `DECODED`, the extensions a document's or a
workbook's kind is told by, `Codec`'s compressions in tar's), so what `--help` lists and what opens
can't disagree; `the_extensions_a_backend_lists_are_the_names_it_opens_by` (`source.rs`) checks
every backend built. A backend also names the libraries it reads and draws its files through
(`Backend::credits`), which `--help` credits in its row of formats, beside what it shows: the names
are written in the backend's own file, so the viewer still names none.

Nothing in `src/view/` names a backend ([Layers](#layers)): `source::tests::the_viewer_names_no_backend`
checks the files, and `cargo clippy --no-default-features` builds the viewer with no backend at all.

### Settings

What the reader may change while a file is shown (the paper, a document's width) is a backend's to
declare, never the viewer's to know:

- **A backend declares, format by format, the keys and options it supports.** Each setting is a
  `Setting` (`Backend::settings`) with its values, the keys it suggests, its option and two phrases,
  and each `Format` lists the settings its files have (`Format::settings`). The viewer makes each
  setting's commands from its name and binds the keys suggested to them in its keymaps
  ([Commands and keymaps](#commands-and-keymaps-commandsrs-pagerrs)). A setting has the name of
  its option (`theme`, `--theme`), so its commands have that name too: `cycle-theme`.
  `source::tests::the_commands_of_each_setting_have_the_name_of_its_option` checks it.
- **The viewer merges settings by name** (`view::settings`): one value of each for the whole run,
  whichever backend's file is shown, sent with every render (`Request::values`, and dark paper's
  colour in `Request::dark`). A source says which it has (`Source::settings`) and draws by a value
  as it likes, or not at all.
- **Two backends share a setting by declaring the same name.** The documents' backend and
  Mermaid's each declare `theme`, alike but for their option's help: `D` and `--theme` then turn
  Markdown, HTML and a diagram shown by itself together, and neither backend names the other. The
  name is the contract's convention, as a fence's language is.
- **Everything the viewer says of a setting comes from those declarations**: its keys in `?`, its
  option in `--help` under each backend that declares it, and which formats have it, on a key
  pressed on a file that hasn't. The viewer knows no format.
- **Adding a setting to a backend never needs a change to the contract** (`src/source.rs`) or to
  the viewer: not a new one, and not one another backend already has. A plan to move `theme` into
  the contract so that Mermaid's backend could read it was a misreading of this
  ([ADR-0033](adr/0033-backends-share-a-setting-by-declaring-its-name.md)).

In detail: a setting is what the reader may change while
a backend's files are shown, a `Setting` with its named values and what each says, its numbers
(`Numbers`: least, most, step, and the unit a number is said with, `%` or nothing), its default,
where a count of 0 sends it (`zero`: `0]` is `window`, `0+` 100%), `auto` by the terminal's
background, its keys (`Keys::Cycle`, `Keys::Step`, or `Keys::Zoom`, the viewer's own zoom keys, below),
its option, two phrases to be said of formats, what its keys do (`help`: `light on dark, or
dark on light`, said after their names; a phrase writes no key, and names a command between braces
where it means one, `72{increase-width} sets 72`) and what the files that have it do (`does`: `go dark`, said of a
file that doesn't, and of those that do), and its `Effect`: `Redraw`, the
pages drawn again with the value, or `Relayout`, the document laid out again at it
([Relayout](#relayout)). A format lists the settings its files have, by name (`Format::settings`,
through `Format::having`, as it lists its fences), and that is all the viewer knows of which files
have a setting before one is shown: `view::having` gives the names of the formats that list each, in
the backends' order, and the pager says a setting's phrases with the first two of them
(`pager::Settings`): its line in `?`, what its keys do and then the formats (`view::shortly`: `light on
dark, or dark on light (Mermaid, Markdown and others)`), and what its key says on a file without it
(`view::some_do`: `this format doesn't go dark (Mermaid, Markdown and others do)`, Mermaid's backend
coming before the documents', and Org's and the epub's after), short enough for a status line of 80 columns
however many formats come to share the setting.
No backend writes a sentence about formats, and the viewer names none. `source::tests::a_setting_is_listed_by_its_backends_formats_and_alike_in_every_backend`
checks that a format lists only settings its backend declares, that every setting is listed by
one, and that a setting two backends declare is declared alike, their option's help apart, since
`view::settings` takes it from the first; the documents' backend, which decides a document's settings by its kind when it opens
(`settings_of`), holds its formats' lists to that (`a_format_lists_the_settings_its_documents_have`).
The documents' backend declares five, `theme` (`D`, `--theme`, a redraw),
`width` (`[` and `]`, `--width`), `font` (`+` and `-`, `--font`), `margin` (`{` and `}`, `--margin`)
and `fences` (`s`, `--fences`), those four relayouts; Mermaid's declares `theme` too
([How each opens](#how-each-opens-and-what-it-keeps)). Which a file has is its source's
(`Source::settings`; a list's, `Joined`'s, those of any of its files). Where a setting's values sit
for a file depends on the room it is shown in, so the source says (`Source::bounds`, a `Bounds`): where
its named value sits among its numbers (`named_at`: `window`, at the characters a line of the
window's page holds) and the most a number is laid out at there (`most`: the longest line the room
holds). The level asks when it is made and keeps the answer on its `Nav` (`Nav::bounds`), and `turned`
takes it. `view::settings` makes the
build's table, each setting once. The viewer takes a setting's option for any file (`takes_all`),
and so the options of a backend whose `options_apply_to_all` is true: the external tools'
`--approve-tools`, since any document's blocks may need one. The viewer
reads a setting's value against the catalog ([The options catalog](#the-options-catalog-argsrs)),
starts each at what its option says or its default, resolving `auto` by the background (`starting`),
and asks the terminal for its background only when what is shown has a setting with `auto`, is a
list, or is a page in place of a file (`Source::stands_in`), which `A` or `r` replaces with the file. Every request carries the values (`Request::values`, a `Values` of at most `MAX_SETTINGS`, so a
request stays `Copy`) and dark paper's colour (`Request::dark`), and the backend draws by them. The
pager's `Nav` runs a setting's command, which a key the setting suggested is bound to (`Nav::turn`), then
says that what is shown hasn't the setting, and which formats have (`Settings::not_here`), as a message that has the
whole status line (`Nav::notice`, which `Nav::status` writes alone, as much of it as fits): apart from `Nav::message`,
which may come meanwhile from elsewhere and is there when it goes. It goes with the next key (`Nav::key`), or after a
second (`NOTICE`): the pager's loop sees it shown (`Pager::notice_on`), keeps when its moment is over (`Moment`, started
over by any key), wakes then, and redraws. A redraw value changed goes the way `r` goes. A `Cycle` setting's command goes to the next named
value; a `Step` setting's two to the next among the steps down or up (`stepped`): the multiples of the step from
the least up to the most here (the setting's, or the room's where that is under it), and the named
value set among them (`Bounds::named_at`), after the number equal to it (`window` at 94 in a window
of 100 columns: from 92 `]` goes to 94, then to `window`, which says `the most here`; in a window
that holds a book, `window` sits at a page's characters and the steps go on past it to the window's
width), staying at the least or the most and saying so; a number typed before a numbered setting's
key sets it, clamped to its range, used up whatever happens, and 0 to the setting's `zero`
(`turned`). A number past the most here is kept, laid out at the most, and said with what it is laid
out at, `width 120 (window)`, `font 300% (170%)` (`said_in`): `]` from it says so, `[` goes to the last
step under it. A `Keys::Zoom` setting steps the same way, but has no command or key of its own: it is
reached through the viewer's `zoom-in` and `zoom-out`, on `+`/`=` and `-`/`_`. `Nav::run` asks first
(`zoom_setting`) whether this build declares a setting on them
that the document shown has, shown by itself (not a list, not pages picked by `--pages`), and only then
hands them to it; everywhere else they zoom as before, so the viewer's keys still come first but for
these, on such a document. The one setting `?` doesn't list after the viewer's keys: `help_lines` shows
one `+ -` line, the setting's in place of the zoom's where the keys go to it, and the status line's
first reminder says `+ - font` there (`Keymap::reminder`). `a_settings_keys_are_its_own_in_every_backend`
lets `Keys::Zoom` through, which suggests no key ([ADR-0023](adr/0023-the-window-is-the-page-of-markdown-and-html.md)).
The values are shared by every level (`pager::Settings`), and so is the change, so a level left before
the next draw (`D` then Backspace, read together) doesn't keep the parent's pages on the old value. `source::tests::a_settings_keys_are_its_own_in_every_backend`
checks that no setting suggests a key the viewer's keymaps bind by default (`view::wrong_keys`; the
pager's `a_key_does_what_it_is_bound_to_and_nothing_otherwise` checks that a key does nothing but
through its command) and that a key means one setting
([ADR-0021](adr/0021-a-backend-declares-its-settings-and-their-options-hold-for-any-file.md)).

### How each opens, and what it keeps

- **A PDF** renders through pdfcraft, the way its app draws it, a git dependency pinned in
  `Cargo.toml`. Its text, for a search, is read by pdfcraft in a worker process
  ([A PDF's text](#a-pdfs-text-pdfcraftrs)).
- **A PDF's tile** is the file itself (`Pdf::tile`,
  [ADR-0042](adr/0042-a-pdfs-tile-is-the-file-itself-measured-by-hayro.md)). `measured` reads each
  page's size, crop box and turn through hayro-syntax, as pdfcraft's `inspect` does, but without
  the pass of `inspect` over every page's annotations and fields. The tile makes no display copy
  (`display_bytes_for`) and reads no link annotations. Its `Linked` has its pages and no links, so
  a named destination is still found. A file that hayro-syntax can't read opens whole
  (`Pdf::open`), which says why it can't be shown. `Pdf::relayout` of a tile is a job that opens
  it whole.
- **A drawing** renders through resvg
  ([ADR-0002](adr/0002-render-svg-with-resvg.md)), within limits of clv's own on what it costs to
  parse and render, since resvg's are few. It parses once to open and keeps only where its bytes are; its
  renderer or pool parses it again on its first render and keeps the tree for renders at other
  sizes, each of which is estimated before it starts
  ([ADR-0003](adr/0003-bound-what-a-drawing-costs-before-usvg-and-resvg-spend-it.md)). The system's
  fonts are looked for only once a drawing has text (about 15 ms on macOS). Its HTML labels
  (`<foreignObject>`, the `svg-html` feature, `svg/html.rs`) are found by `svg.rs` in one walk
  (`drawn`), placed through the drawing's viewports and written out from the parsed tree inside
  copies of their context (`found_labels`); what follows the child a `<switch>` takes is cut from
  the text before usvg parses it (`without_fallbacks`). The render's parse keeps them (`Labelled`);
  the first render that isn't a list's tile's (`Request::tile`) hands them to a worker process
  (`html::prepare`, through `worker::spawn("svg-html")`: `clv --worker svg-html`, stdin and
  stdout pipes, stderr null, the environment cleared but for what fonts need), which lays them
  out with Blitz in one document a drawing, each label a slot placed by a transform, on a thread
  of 64 MiB, records each label once into an anyrender `Scene`, and keeps the scenes; the viewer
  keeps each label's region. Each render asks the worker for a label's part of the page
  (`Painted::paint`, pixels back, exactly the size asked), that part in the page's estimate, and
  draws every part over resvg's pixels at its opacity once all have come
  ([ADR-0025](adr/0025-draw-an-svgs-html-labels-with-blitz-one-document-a-drawing.md),
  [ADR-0026](adr/0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md)).
  The worker arms `RLIMIT_CPU` before each request (10 s to lay out, 5 s a render) and caps its
  heap at 1 GiB through the `cap` allocator; the viewer waits three times the CPU budget, then
  kills it, and a worker gone (killed, aborted, ended, or answering what wasn't asked) is never
  asked again: the drawing's labels are left out with why, until it is opened again. The
  worker's net provider (`DataOnly`) answers `data:` fonts and pictures only, each sized from its
  header, a WOFF's tables checked against its file; the links it doesn't follow come back, hashed
  with the drawing's own. The worker's system fonts are fontdb's, the ones resvg draws text with:
  `svg.rs` hands it each font file's path (`label_fonts`), fontique maps and registers each
  (`fonts` in `html.rs`), the generic families set as for resvg and each script's fallback
  families from a list (`FALLBACKS`), so Blitz's own font discovery (fontconfig on Linux, which a
  static build can't link) isn't built ([ADR-0026](adr/0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md)'s update). Blitz asks for a URL without saying what for, so the labels' markup
  holds no element that loads a stylesheet or a document (`LOADING`), and a label's `<style>`
  joins the drawing's stylesheets, which Stylo reads and writes out again without `@import`
  (`without_imports`). The labels' nesting is held to 1,024 levels by the writer (`written`),
  since the drawing's scan skips some elements by name. A document's page that is a tile draws
  the pictures it refers to as tiles too (`picture::Promise::draw`), drawn again for a page.
- **A Mermaid diagram** is turned into SVG by merman when it opens, and opened as that SVG by the
  backend that opens it, found the way any file's backend is, not by name, as a spreadsheet's PDF is
  ([ADR-0031](adr/0031-mermaid-diagrams-through-merman-in-a-worker-process.md)). It is read through
  `Input::at_most`, which stops past `MAX_SOURCE` (1 MiB, merman's own limit), so a named pipe is
  never read whole, nor a diagram in a zip or a tar unpacked whole: a file held in another may come
  with a `Bounded` reader beside its `Again`, which the archives give, the file whole within a bound
  or `None` past it, having read no more than a byte past it (zip and tar go by the size in its
  header first, a file compressed alone by its decoder stopped a byte past the bound). It is refused
  if it isn't UTF-8. merman works in a worker process,
  `clv --worker mermaid` (`mermaid::DIAGRAMS`, in `source::WORKERS`): one `DRAW` request a diagram,
  its text shared (`Link::request_shared`), answered `DRAWN` with the SVG (at most `MAX_SVG`, 64 MiB)
  or `REFUSED` with merman's reason (at most 256 bytes, cut at a character). The worker makes
  merman's `Renderer` once, for its first diagram (some 40 ms), with a site config that sets
  `htmlLabels` false, flowcharts' too, and `maxEdges` 500, and lists both among Mermaid's `secure`
  keys, so a diagram's `%%{init}%%` can't change them; within merman's `Constrained` resource
  profile, and an `OperationControl` deadline of 1.5 s. It arms `RLIMIT_CPU` at 2 s a diagram and
  caps its heap at 512 MiB; the viewer waits three times the CPU, 6 s. The worker is the backend's
  (`mermaid::Service`, a static behind a mutex): a diagram takes the lock as its turn, so diagrams
  opened at once (a pool's threads, the openers of a list's tiles) wait; it starts a worker when
  there is none, and a thread of its own (`Service::idle`) kills that worker 2 s after its last
  answer, since `Link` has no timer. A worker that dies (killed past a cap, ended, or answering what
  wasn't asked) fails the diagram it was on, and the next starts another; at three in a row, none
  is started for 60 s, and a diagram wanting one fails. What the worker answered is kept in a cache
  (`mermaid::Cache`), by the diagram's bytes, found by a hash and taken by comparing them: the SVG,
  or merman's refusal or the worker's death, but not a want of a worker (`TooMany`, the pause,
  which may pass). It holds 4,096 diagrams and 64 MiB of them and their SVG, letting go of those
  used longest ago first. So a diagram is turned into SVG once however often it is opened: a list's
  tile (the backend defers, `Backend::deferred`, so a list starts no worker until a tile is wanted),
  then its page, and a document's picture (it `draws_pictures`), sized then drawn, and read again on
  every relayout. The SVG is held
  in an `Input` whose `Again` copies it from the cache's `Arc` for the SVG backend's renders, which
  read it again. Before the default theme's is kept, `on_white` puts a white `<rect>` over its viewBox (its viewport
  without one) as the first child of its `<svg>`, finding that start tag's `>` outside quotes within
  4 KiB and reading only the tag's `viewBox`, since merman's SVG has no background and an SVG is shown
  on the terminal's ([ADR-0031](adr/0031-mermaid-diagrams-through-merman-in-a-worker-process.md)).
- **A document** goes through wordcraft's readers, layout and renderer, not its engine, whose PDF
  export needs patches. It is read and laid out to open, and keeps where its bytes are, its
  pages' sizes and which body paragraphs each page has. A document shown alone
  (`Backend::open_at`) keeps that layout too (`Document::opened`). Its first render, search or
  links take the layout (`Document::laid`), so clv lays the document out once to show it
  ([ADR-0055](adr/0055-a-document-shown-alone-keeps-its-layout-for-its-first-render.md)). A document
  laid out again for other values or another room (`Document::at`) keeps its layout the same way.
  A list's file (`Backend::open_tile`) and a file opened with no room (`Backend::open`) keep no
  layout. Their renderer or pool reads the file and lays it out on its first render, and keeps that
  ([ADR-0005](adr/0005-word-documents-through-wordcrafts-readers-layout-and-renderer.md)). A pool
  and a search share one layout ([A document's text](#a-documents-text-wordcraftrs)).
  HTML comes through wordcraft's importer as a fragment (`html::import_with`), whose text takes the
  document's styles, not as a web page (`import_on`), which sets Times New Roman over them
  ([ADR-0017](adr/0017-htmls-style-rules-apply-as-far-as-wordcraft-reads-them.md)), on a page the
  window's size, since it gives none ([The room a document is laid out for](#the-room-a-document-is-laid-out-for)),
  and Markdown through pulldown-cmark into HTML for it
  ([ADR-0014](adr/0014-markdown-through-pulldown-cmark-into-wordcrafts-html-importer.md)). What they
  cost is bounded before it is spent, by their marks before they are imported and their text before
  they are laid out ([ADR-0012](adr/0012-bound-what-markdown-and-html-cost-by-their-marks-and-text.md)).
  How they look is set after they are imported, by `styled`, in the document's styles where those can
  say it, and on its paragraphs and runs where they can't
  ([ADR-0016](adr/0016-how-markdown-and-html-look.md)). `styled` gives a bulleted list's levels the
  text's face too. The importer gives them Arial, a face of the system's, and the first text in
  such a face costs a search of the system's fonts: 12 ms a document.
  The pictures they refer to are laid out as stand-ins, PNGs saying only the size to show one at, from
  `Source::size`, so neither reading nor laying out reads a picture's pixels. A stand-in is one grey,
  so `stand_in` packs its rows itself (`zeros_packed`), in 2 µs where a compressor took 0.2 ms
  ([ADR-0056](adr/0056-a-pictures-stand-in-is-packed-by-hand.md)). wordcraft's reader holds
  a picture to a 468-point column whatever the page, and to its stand-in's whole pixels, so `fitted`
  gives one the document gives no size to the size it was measured for (`Pictures::shown`), and
  shrinks any other to the column and the page. A page's own are drawn
  when it first renders, by the backend that opens the file among those that say `draws_pictures`, and
  replace their stand-ins in the document's `media`, under a lock that pages rendering share
  ([ADR-0013](adr/0013-a-documents-pictures-are-drawn-by-the-backends.md)).
  Where they are read from is `picture::Where`: the directory of a document on disk, or, for one
  held in another file, that file, through what its `Input` carries of it (`Input::near`, a `Near`
  and the document's own path from the holder's top), which `Stored::Held` keeps, so a relayout
  (`Document::at`) and a list's file opened late (`later::Reopen::Held`) find them too. A picture's
  path is brought to one from the holder's top by `picture::from_the_top`, each `..` resolved and
  one above the top left out, before the holder is asked (`Origin::Near`); the holder gives the
  picture as a held `Input` of its own, opened by the backends that draw pictures as a file on
  disk is ([ADR-0037](adr/0037-what-is-beside-a-held-file-is-read-from-its-holder.md)).
  A fenced block whose language a backend lists (`source::fenced`) is such a picture, promised from
  its text rather than a path (`picture::Origin`): `markdown_as_html` gathers a
  `CodeBlock(Fenced(info))`'s text, asks `Pictures::fenced` to size it, by that backend's `open` of
  the text as a held file (`block.mmd`), never its `opens`, and writes `<img src="KEY">` for it, or
  the code block as before when it can't be sized, `Promised::undrawn` counting those for the first
  page's note. `KEY` is `fenced:`, 64 bits made afresh for each reading (`afresh`, std's
  `RandomState`), and the block's number: `Pictures::measured` gives a key's stand-in to wordcraft's
  importer before it looks for a path, and nothing the document writes in an `<img src>` of its own
  can be one. Every reading opens each block again, so the listing backend keeps what it made of a
  text (Mermaid's cache), as `Format::fences` asks
  ([ADR-0032](adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)).
  HTML's blocks are found by a scanner of clv's own, `blocks_drawn`, over the text before wordcraft
  imports it, since the importer drops the class that says a `<pre>`'s language and can't be given
  a hook at its pin. It cuts the text into pieces as the importer's lexer does (`Piece::at`,
  `start_tag`: the same tags, the same quotes, the same comments), skips what the importer skips
  whole (`SKIPPED`, to `past_end_tag`), reads a `<pre>`'s language from its `lang`, its class, its
  first `<code>`'s class or the `highlight-source-x` of the `<div>` right before it, and its text
  with `pre_text` (tags dropped, `html::unescape` on each run of text), and writes the same
  `<img src="KEY">` in its place when `Pictures::fenced` sizes it. One pass, and one more over the
  text of a `<pre>` that says a drawn language, which stops at the next `<pre>`: within the marks
  `marked_up` has counted before it runs.
  Whether blocks are drawn is the `fences` setting (`FENCES`, `drawn` or `code`, `Keys::Cycle('s')`,
  `--fences`), a relayout setting as `width` is: `At::fences`, which `laid_out` turns into pictures
  that draw no block (`Pictures::blocks_as_code`), so neither Markdown's events nor HTML's scanner
  find a language to draw. A document's text for a search is told apart by how many blocks it shows
  as pictures (`fingerprint_of`, `Promised::fenced`), so a search kept across `s` starts over even
  where the paragraphs' count is the same.
  A block follows its page's paper, and so does a picture by path whose source has a dark form
  (`Source::dark_form`, a Mermaid diagram's), as its source said when it was measured.
  `rendered` hands the paper to `Laid::drawn_pictures`, and a promise that follows its paper
  (`Promise::follows_paper`) is drawn with `Request::on_dark` set and the
  paper's colour in `Request::dark`: the contract's way to tell a backend that a picture is on dark
  paper, which names no setting of the documents'. What a document holds of such a picture is for
  one paper at a time (`Held::for_dark`): a page on the other draws it again, and it takes the
  other's place, as a page's takes a tile's. Since pages render side by side and may want
  different papers or have a picture let go of, a page checks under the document's read lock that
  its pictures are held as it wants them (`Promised::settled`) and draws over if not, at most
  `MAX_DRAWS` times. A picture that can't be drawn for a page's paper shows its stand-in there, never
  the picture drawn for the other paper: `Promised::hold` lets go of one held for the other paper
  (`Held::for_the_other`) when the failure comes, and each time a page on the failed paper finds it
  held again, which `settled` tells and `drawn_pictures` then calls `hold` for with nothing drawn.
  A failure is kept for each paper while the layout lives, as a picture by path's is. A picture drawn for dark paper is never put on white (`thin_and_near_black`
  is for ink made for white paper). Mermaid's side: `open` gives a `Diagram`, the light SVG's
  source with the diagram's text, whose renderer (`OnPaper`) answers a request with `on_dark` from
  the dark SVG, asked of the worker as `DRAW_DARK`, merman's site theme `dark`, with no white
  `<rect>`, and kept by `Cache` under its `Theme`. The dark theme lays some diagrams out larger, so
  `in_the_room_of` renders the dark drawing at the scale that fits the light one's size and
  `placed` puts it in a frame that size: the document, laid out around the light drawing, never
  moves ([ADR-0032](adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)).
  A diagram shown by itself follows its paper through a setting of Mermaid's own, `theme`
  (`mermaid::THEME`), declared under the documents' name, values, key and option, so that the two
  are one setting to the viewer ([Settings](#settings)): `Diagram::settings` says it has it, so the
  terminal is asked its background for a `.mmd`, and `Backend::deferred` says so for a list's tile.
  `for_dark` reads a request: `on_dark` wants the dark drawing with nothing behind it
  (`Behind::Nothing`, a document's picture), a `theme` of `dark` wants it on the request's dark
  colour (`Behind::Paper`), which `placed` paints around it and under it (`over`, the drawing's
  premultiplied pixels over the opaque paper), in the light drawing's room as before, since the
  viewer fits the page by the light drawing's size. A frame of more than 64 million pixels
  (`MAX_FRAME`) is left as drawn, with nothing behind it. In the pager, `Diagram::pool` gives a
  `Papers`: the light SVG's own pool for the light requests, and for the dark ones a `Threads` of
  one thread, started by the first dark request, whose render function opens the dark drawing on
  that thread (merman's worker, up to its 6 s) and keeps it: `set_queue` splits the queue between
  the two and tells each what is wanted of it, the dark one that nothing is when nothing is, and
  `try_recv` takes from either, so `Pool`'s contract holds across both. A dark drawing that fails
  there isn't kept by the pool: the next render asks again, and `Cache` answers where the failure is
  one that would come again
  ([ADR-0033](adr/0033-backends-share-a-setting-by-declaring-its-name.md)).
  Markdown and HTML have the `theme` setting: asked for `dark` in a request's values, they render
  through wordcraft's dark page, on the grey as bright as the request's dark colour, then stretched to
  it (`on_paper`). The viewer holds the value and puts it in each request, so `D` needs only what `r`
  does ([ADR-0015](adr/0015-markdown-and-html-on-dark-paper-the-terminals-own-colour.md)). They have
  the `width` setting too, which is the source's own (`Width`, from `--width` when it opens, `window`
  or a number of characters), and `font`, a percentage (`Document::font`, from `--font`), and are
  laid out for the room they are shown in (`Document::room`): the page the three give (`page_in`,
  below) goes into wordcraft's conversion of the fragment
  (`html::parse_with`, then `model::to_doc_in`), where tables take their widths from it.
  `Source::laid_at` says the width, the font size and the room, exactly as given, and `Source::relayout`
  gives a job that reads the bytes again from where they are kept (`Document::at`) and lays out at
  another width or font size, or for another room, as a new `Paged`
  ([ADR-0022](adr/0022-markdown-and-html-reflow-to-a-width-in-characters-as-a-new-level.md),
  [ADR-0023](adr/0023-the-window-is-the-page-of-markdown-and-html.md)).
- **A book** (epub) is one HTML document, its chapters joined, opened by the backend that opens
  that HTML, found the way any file's backend is, never by name, as a diagram's SVG is
  ([ADR-0038](adr/0038-an-epub-as-one-document-its-package-read-by-rbook-in-a-worker.md)).
  `epub::opened` reads the book's `META-INF/container.xml` (64 KiB at most, for one attribute,
  `package_path`) and the package it names (the OPF, 4 MiB at most) through `zipped.rs`, and has
  rbook read the package in a worker process, `clv --worker epub` (`epub::PACKAGE`, in
  `source::WORKERS`): one `READ` request, the package's path, its bytes and the bytes of the
  book's `META-INF/encryption.xml` (1 MiB at most; none for a book without one), answered `PLAN`
  (`Answer::written`) or `REFUSED` with rbook's reason (256 bytes at most, cut at a character).
  The answer is the spine's items in order, each as the path from the book's top and the media
  type of the file shown for it: itself, or for one that is neither XHTML nor a picture, the first
  of its fallbacks that is, at most eight along (`MAX_FALLBACKS`); the cover picture rbook names
  (`cover_image`); whether the package says `rendition:layout` is `pre-paginated`; and the files
  the book protects, read by a scan of the worker's own (`epub::protected`, with `markup.rs`'s
  lexer, since rbook doesn't read that file): each `EncryptedData`'s `CipherReference`, unless its
  own `EncryptionMethod` is one of the two that obfuscate fonts (`OBFUSCATIONS`). The
  worker gives rbook a zip of its own holding the package alone, under a container that names it,
  with `skip_toc`, so rbook reads no other file, and a table of contents it can't read doesn't
  cost the package. Its caps are 2 s of CPU and 256 MiB of heap (`READ_CPU`, `MAX_HEAP`): a
  package of 599,000 empty elements in 4 MiB takes rbook 566 MiB, and is refused by the cap. One
  worker a request, gone once it has answered, one at a time (`TURN`), so a list of books takes
  one of the six workers' places. A second request, `CONTENTS`, reads the table of contents, for a
  book whose answer names the file that holds one (`Answer::toc`: the manifest's `nav` item, else
  its NCX): the package again, and that file (1 MiB at
  most, `MAX_TOC`), which rbook now reads with it. It is answered `ENTRIES` (`Listed::written`):
  the entries of `toc().contents()`, walked with a stack of the worker's own, since rbook's own
  counts of them recurse, each its depth, its label and where it leads, 4,096 at most; and the
  file the landmarks, or EPUB 2's guide, call `toc`. `epub::contents` checks it (`Listed::read`)
  and keeps the entries in the `Plan` (`Contents::Listed`), or that it couldn't be read
  (`Contents::Unread`): a worker that refuses, dies or answers otherwise costs the Contents page,
  never the book. With them it keeps the chapter the book marks as its own page of contents
  (`Plan::own`): the nav document itself where the spine has it, else that file of the landmarks or
  the guide, where it is a chapter. The answer is checked as any input is (`Plan::read`: 4,096 chapters,
  4 KiB a path, each path brought to one from the book's top or dropped) and kept with the book
  (`Plan`), with where the book's bytes are (`Kept`: the zip's directory, for a file on disk or
  one come through a pipe; how to read it again, for one held in another file). `assembled` writes
  the document: a first 1,024 bytes of clv's own (`start`, a doctype and a comment), so nothing a
  book writes is among the bytes a backend is chosen by, then each chapter in the spine's order,
  what its `<body>` holds, in a `<div>` with `page-break-before: always` and the id `c` and its
  number (a page break on a `<div>` reaches the first paragraph in it, at the Word backend's pin;
  a table is none, so one that is the first thing a chapter shows gets a paragraph of a zero-width
  space before it, `BEFORE_A_TABLE`). A chapter that is a picture is a `<div>` of an `<img>` of it
  (`page_of`), and so is the cover, before the first chapter shown, unless that chapter's body
  refers to the cover's path as written from the book's top. After the last chapter comes the Contents
  page (`contents_page`), so that it moves none of the book's own pages: a `<div id="contents">` of
  a heading, a line saying clv made it, and nested lists, each entry its
  label, escaped, as a link to its place (`place`, as a chapter's own links are written) where it
  leads to a chapter the book shows, no deeper than the entry before it by more than a level. It is
  counted against the book's bounds before the chapters are, so they leave it its room. As it
  writes, `assembled` finds where the book's contents are (`Leads`, in `Left::contents`), which
  `Book::contents` declares by its name in the document (`Leads::place`): the chapter the book
  marks, if it is shown; else the first chapter that looks like a page of contents
  (`Tally::lists_the_book`: among the first eight, `GUESS_AMONG`, one whose links lead to three
  other chapters or more, `GUESS_CHAPTERS`, and most of whose links lead to another chapter); else
  the Contents page; else nowhere. `Written::start_tag` counts each chapter's links in a `Tally`
  as it writes them, keeping no more than the three chapters the guess asks for, and in the first
  eight chapters writes an empty `<a id="contents-in-c2">` before the first link to another chapter
  (`first_link`): the place such a chapter is gone to at, since a book's first chapter may be its
  title page and its contents both. A chapter the book protects
  (`Plan::protects`) is left out and counted, and a book with none shown and some protected is
  refused.
  `Written::body` goes through the chapter with `markup.rs`'s lexer, tag by tag: `<head>`,
  `<title>`, `<style>`, `<script>` and what the importer reads no text of are dropped with what
  they hold, `<link>`, `<meta>` and `<base>` dropped; an `id` gets its chapter's number before it
  (`c3-s1`), since two chapters' ids would meet; a `src` is written as a path from the book's top,
  percent-encoded, since the pictures' reader decodes it; an `<svg>` that holds one `<image>` and
  nothing else (`wrapped_picture`) is written as an `<img>` of it; an element written short that
  isn't one of HTML's void ones gets its end tag (`<div/>` as `<div></div>`), since read as HTML
  it would stay open; an `href` that is a path to a chapter, by the spine's files (`Written::chapters`), is written as
  that chapter's place in the document (`place`: `#c3`, its `<div>`, or `#c3-s1` for its `id="s1"`),
  and a `#name` alone as a place in its own chapter; an `id`, or a link to one, that would pass
  256 bytes (`MAX_NAME`) with its chapter's number is left out, the link marked `NO_SUCH_PLACE`;
  an `href` that is a path to anything else is marked as a file the book holds or one it doesn't
  (`IN_THE_BOOK`, `NOT_IN_THE_BOOK`) and written from the top. An `id`, a `src` and an `href` are
  read as the text they are, their entities undone (`unescaped`: `a&amp;b.png` is the file
  `a&b.png`), and written as text again (`escaped`: `&`, `<` and the quote as entities); any other
  attribute is written as the chapter wrote it. A path that comes to more than 4 KiB from the top
  (`MAX_PATH`) is none of the book's. It counts as it writes, and stops before the chapter that would take the document past
  bounds of its own (`MAX_WRITTEN`, `MAX_MARKS`, `MAX_TEXT`: 48 MiB, 400,000 marks, 6 MiB of
  text), below those the Word backend refuses a file past, so a long book shows its start. The
  text is the chapter's text and its pictures' `alt`, which the importer writes where it has no
  picture, and no other attribute (probed: of some 40 attributes given 8 MiB each, `alt` on an
  `<img>` alone was text of the document). A chapter written again may come to many times
  its size, each short path written from the book's top (20,000 pictures in a directory 4,000
  bytes deep are 280 KiB that come to 80 MB), so `Written::body` is given the bytes the book has
  left and stops at the piece that passes them, and within a tag at the attribute that does
  (`Written::start_tag`), never holding more than that and one path. Reading a chapter takes time
  as its length: an entity's end is looked for in its first 11 bytes (`unescaped`), and a
  drawing's `<title>` or `<desc>` is passed over within 4 KiB (`MAX_LOOK`) when it is looked into
  for the picture it may wrap, a chapter's drawings being looked into for nothing 1 MiB at most
  together (`MAX_LOOKED`), after which the chapter's drawings stay drawings; without those, 1 MiB
  of `&` took 20 s to read, and 80,000 drawings whose `<desc>` ends at the chapter's end 30 s.
  Nor does a reference cost what its chapter's directory is deep: a link that is empty, a place
  alone (`#x`) or a query alone is this chapter's, answered before any path is asked about
  (`Written::linked`), and a path is found from the directory as it is written
  (`from_the_top_within`: the directory's end cut back for each `..` that leads up it, never taken
  apart into its names, and a path past `MAX_PATH` found so by its length, not put together). Taken
  apart for each, 800,000 `href="#x"` in a chapter 2,000 directories deep took 23 s.
  `a_path_from_the_top_is_the_one_found_name_by_name` holds it to the plain way, name by name. The
  document is handed on as a held `Input`: its `Again` assembles it again from the `Plan` kept,
  for the first render of a list's tile and each relayout, asking the worker nothing; its `Near` (`epub::near`)
  reads a picture from the book by its very name in the zip, with its first bytes alone for its
  size, and refuses one the book protects. What the backend gives is wrapped in a `Book`, which hands every `Source` method on, the
  source a relayout's job makes too; puts the chapters left out or protected among the first page's
  warnings, with a table of contents unread or cut, and that a fixed-layout book is laid out
  flowing (`Left::notes`); and answers every link the document reads as one to a file (`in_the_book`: a
  `Target::Other` saying which it is), so the viewer never looks for a file beside the `.epub`.
  The backend declares the Word backend's settings under their names (`theme`, `width`, `font`,
  `margin`, `fences`), so that a list knows a book has them before it is opened
  (`Backend::deferred`) ([Settings](#settings)).
- **A book's tile** is its first page alone (`Backend::open_tile`,
  [ADR-0041](adr/0041-a-books-tile-is-its-first-page-alone.md)). `planned` reads the package, but
  asks no `CONTENTS`. `assembled` writes the cover's page alone, or else the first chapter shown, and
  reads no chapter after that one. It still counts a later chapter that is missing, protected or of
  another kind, since the plan and the zip's directory say so. A chapter that only a read shows
  to be unreadable, too large or past the bounds goes unsaid. The `Book` keeps a `Whole`: where the
  book is, its path, the options it was opened with, and its `Read`. `Book::tile` says so, so the
  pager's relayout always asks for a job on going in, and `Book::relayout` gives one that opens the
  book whole for the window. The reader may have changed the width, the font size or the margin
  since the list opened. So `Whole::at` opens the book with the options that give the values
  wanted then (`source::options_at`): each relayout setting's option, at its value alone. The
  book is laid out once, at those values. Opened with the list's options and then laid out
  again, it kept a layout that the pager never showed
  ([ADR-0055](adr/0055-a-document-shown-alone-keeps-its-layout-for-its-first-render.md)).
- **An Org document** is HTML written by clv, opened by the backend that opens HTML, never named,
  as a book is ([ADR-0040](adr/0040-org-mode-through-orgize-in-a-worker-process.md)).
  `org::opened` reads the file (64 MiB at most, never further: a pipe through `Input::at_most`, kept;
  a file held in another through its holder's `Bounded`, `Input::holder`; one on disk again by its path) and counts its lines and marks (500,000), as
  Markdown's are counted, before anything parses it; then a worker process, `clv --worker org`
  (`org::DOCUMENTS`, in `source::WORKERS`), capped at 2 s of CPU and 512 MiB of heap, one at a
  time and gone once it has answered, is given the text and answers its HTML (`org::html_of`):
  orgize's tree, mended where orgize misreads it (`fixed`: a table after affiliated keywords, a
  link whose path wraps a line, each parsed again by orgize, each with a canary test, in rounds
  until one mends nothing, since what follows a name is parsed again whole; a line's end in a
  path is marked, `WRAPPED`, and read back as one space, `unwrapped`), its places found
  (`places`, none under what is hidden), then written. Each round mends every paragraph it finds
  at once, the tree built again once (`rebuilt`, down only the nodes that hold one), so that
  thousands of links that wrap cost a pass, not a pass each. The TODO keywords it is parsed by are
  those orgize finds among its keywords, parsed once with Org's own to find them. The HTML starts with 1,024 bytes of clv's own, a doctype first,
  so that it is HTML to the backend that opens it and nothing the file writes chooses one. It is
  handed on as a held file, which the documents' backend reads again for each relayout: `CACHE`
  keeps what the worker wrote, 64 files and 64 MiB, by the Org file's bytes, so a relayout starts
  no worker. Its pictures are read through a `Near`: the holder's, for a file in an archive; for a
  file on disk, one that reads any file by its path from the root, the document's own path from
  there, so that `..` reads as `Where::Directory` does. A refusal of the HTML's (past HTML's own
  limits) is said to be the HTML's (`as_html`). What the backend gives is wrapped in `Shown`,
  which hands every `Source` method on, and makes the links its converter marks as not followed
  what they are (`told`).
- **An Org document's places** are resolved by its converter, which sees the whole file: each
  place is one `id` or more (`Places`), the names the file gives itself first (a heading's
  `:CUSTOM_ID:` and `:ID:`, `<<target>>`, `#+NAME:`), then each heading by its title as Org matches
  `[[*Heading]]` (`title_of`) and by GitHub's slug of what it shows (`slug::slugged`, which the
  documents' backend writes Markdown's headings with too), and by `*` and its title, as written and
  as it shows, which only a heading is, where no name has them in any case; a heading left with
  none gets one of its own. Each link is written as an `href` to the place it
  resolves to (`Writer::address`), so the documents' backend's `Linker` follows it as any HTML's:
  `[[*Heading]]`, `[[#custom]]`, `[[id:X]]` and `[[target]]` (a target, then a name, then a
  heading's title) to `#id`; a file, with what follows its `::` as the place in it, to `path#place` (`::*Heading` to
  `path#*Heading`, the heading's own);
  `doi:` to `https://doi.org/`; `http`, `https` and `mailto` as they are. The documents'
  backend's importer drops an `href` with any other scheme (`wordcraft_doc::link::is_safe_href`),
  so such a link (`elisp:`, `shell:`, a file in another user's home) is written to a path of its
  own, `clv-org-not-followed/` and the address, which `Shown` makes the `Target::Web` it is, for
  the viewer to say what it is (`link::web`: `an elisp: link, which isn't followed`), as of any
  document's. Bare and angle links, which orgize doesn't parse, are found in its text
  (`autolink`, a bare one keeping its own balanced parentheses, `url_end`). A relative path whose
  first name holds a colon is written after `./` (`relative`), so that `Linker::leads` reads no
  scheme in it.
- **A spreadsheet** is printed to a PDF when it opens, through gridcraft's engine, and opened as that
  PDF by the backend that opens it, found the way any file's backend is, not by name; what gridcraft
  said on reading the workbook rides with the first page's warnings
  ([ADR-0006](adr/0006-spreadsheets-printed-by-gridcraft-to-a-pdf-the-pdf-backend-shows.md)).
- **A presentation** is read and drawn by deckcraft in a worker process, `clv --worker slides`
  (`deckcraft::SLIDES`, in `source::WORKERS`), and never in the viewer's
  ([ADR-0047](adr/0047-presentations-drawn-by-deckcraft-in-a-worker-process.md)). `Deckcraft::open`
  keeps where the file's bytes are (`Kept`, as an Org document's: its path, a pipe's bytes, or the
  archive's `Again` and `Bounded`), within `MAX_FILE` (512 MiB). A path under `/dev` or `/proc`
  is no file to read again (`Input::is_a_file`), so its bytes are kept as a pipe's. A path read
  again must still be a regular file (`Kept::bytes`): opening a FIFO put in its place would wait
  for a writer, with the service's lock held. `Service::open`
  reads the bytes in the service's turn, so the viewer holds one presentation's at a time, and
  keeps their length and hash. It gives the bytes to the worker (`OPEN_PACKAGE`, `OPEN_BINARY`, or
  `OPEN_WRAPPED` for a compound file named as a pptx), shared with the link's writer thread
  (`Link::request_shared_with`). After the bytes comes the moment the date fields show
  (`MOMENT`, `moment`): the viewer reads the clock once, when the `Deck` is first read
  (`Deck::now`), and sends that moment each time it gives the bytes again. So a slide's pages and
  its text show the same date, whichever worker reads it. The worker sets the request's CPU
  budget as soon as it reads the request's kind. Then it lets go of what it holds, where the kind
  says a presentation comes, before its bytes are read (`Session::coming`). It answers the slides, their
  size in points as `f64`, and deckcraft's warnings on reading them (`OPENED`, `Summary`), and
  holds the presentation. The viewer counts a slide's pixels from that `f64` size, as the worker
  does, and narrows it only for `Source::size`. A page is a `DRAW`: the slide, the scale and the
  step (`AT_REST` for none), answered with its pixels (`DRAWN`), the clicks of its animations as
  the show runs them (`clicks`: the steps of deckcraft-anim's timeline that don't start by
  themselves, none in a show set to run without animation), and its warnings (`slide_warnings`):
  the slide hidden. The viewer words the clicks (`clicked`, in `paged`), as the layout has them. A render that
  panics gives a white image and counts the panic (`deckcraft_render::panics_caught`), so the
  worker reads the count around each render, and answers a failed page for both (`panicked`).
  The warnings of the read come first among page 0's (`Deck::drawn`). One `Service` serves every presentation in turn, behind a lock, as Mermaid's does: one
  worker, started on demand, killed by a timer of its own once idle for 10 s (`IDLE`). The service
  knows the key of the presentation its worker holds (`State::held`), a number each `Deck` gets
  when it is read. A request for another presentation, or to a worker that answers `NOT_HELD`,
  gives it the bytes first, read again from where they are and refused if their hash changed. The
  worker must then say what it said first (`Summary`). `Service::ask` reads each answer within the
  turn (its `take`), before it changes the state: the worker that gives an answer that isn't one
  is let go of, and nothing stays held. Each `Deck` counts the workers lost on it in a row (killed,
  or let go of for such an answer): at three (`MAX_KILLS`), its requests fail at once. A worker
  that can't be started, or that is gone between requests (`Link::gone`), is lost on nothing and
  isn't counted. A worker without an idle timer is let go of at the end of the turn, never within
  it. A worker's caps: 2 GiB of heap, the file included (`MAX_HEAP`), and 5 s of CPU time a
  request (`CPU`), three times that on the clock. Its session catches deckcraft's panics, each its
  request's failure, and goes on. The kinds of request are numbered, and a later kind takes a
  number of its own. The pool is `threads.rs` with one thread, since the worker draws one slide
  at a time. A search asks the same worker for a slide's text and a match's rectangles
  ([A presentation's text](#a-presentations-text-deckcraftrs)).

  **Steps as pages** (`steps-as-pages`, a relayout setting of the pptx group alone). A `Table` says
  which slide and step each page is: `Table::Rest`, a slide a page; or `Table::Steps`, made from
  the clicks of each slide (`Table::stepped`). The worker counts them for `STEPS_OF`, every slide's
  timeline whatever the show is set to (`timeline_clicks`). The `Deck` asks once and keeps the answer
  (`Deck::steps`). A slide of N clicks is N+1 pages, until a slide's clicks don't fit in what is
  left of `MAX_STEP_PAGES` (10,000): from that slide on, each is a page at rest (`Stepped::cut`).
  For a page at step k, the worker plays the main steps before the timeline's (k+1)th step that
  waits for a click, all of them past the last (`played`). It draws each shape in the state the
  timeline gives it (`shape_state`, its own map of deckcraft's editor's, passed as
  `RenderOpts::state`), and keeps the last slide's timeline (`Held::timeline`). `Slides::label`
  names a page by `Table::label`. `Slides::anchor` packs the slide and the step in 16 bits each
  (`u16::MAX` at rest) and how far down the page as an `f32`'s bits, so `Slides::find` lands on the
  same slide: at rest, on its last step. A turn (`Slides::relayout`) keeps the `Deck` in its `Arc`:
  its key, its `Summary`, its `now`, its kills and its steps. It never reads the file itself, and asks
  the worker only for the steps, once: a worker that lost the presentation gets it again through
  `Service::ask`. A list's tile is opened at rest (`Deckcraft::open_tile`, `Source::tile`), and laid out
  at the settings when gone into. Its anchor is its slide's first step, so the presentation gone into
  starts on its first page, as one opened by itself does. A page at a step searches and links what it draws
  ([A presentation's text](#a-presentations-text-deckcraftrs)).

  **Notes beside the slides** (`show-notes`, a relayout setting of both groups, `At::notes`). No call
  of deckcraft's renderer draws a slide's notes, so the worker makes a presentation of them
  (`notes_of`), once, from a copy of the one held: its slides as wide as half a slide and as tall,
  each white, without its master's or its layout's shapes, holding two text boxes: the slide's notes,
  from the column's top, and over them the column's title (`TITLE`, `titled`), 8 points, gray,
  aligned right, on one line, at the top right, on a white fill four fifths opaque, its box as wide
  as its line (`titled_width`, measured once with `deckcraft_text::layout`) and its padding. The
  title is the last text placed, so the overflow check and a search of the notes (`Held::noted`,
  its `Drawn` taken out) leave it out.
  Its colours map the theme's dark text onto its light paper, whatever the master maps. A page is
  then two requests (`noted`): the slide's `DRAW`, and the notes' `NOTES_DRAW`, answered with the
  column's pixels and whether a line of the notes goes past its bottom (`NOTED`). The viewer joins
  the two, row by row, with a gap between them, a 400th of the slide's width (`GAP`), of clear pixels:
  every way a page reaches the terminal keeps its alpha (a PNG is RGBA once a pixel is translucent,
  `f=32` is straight RGBA, tmux passes it on, text cells leave a box that is mostly clear as the
  terminal's colour, and a search's tint leaves a clear pixel alone), so the terminal's own colour
  shows there, as between pages. Notes that fail leave the column white, and the page says why, so
  they cost the column and not the slide. Both sides check the whole page, the slide's width in
  pixels, the gap's and the column's, each as deckcraft rounds it, against `MAX_PIXELS` and
  `MAX_SIDE` before they draw (`page_size`). `Source::size` is the slide's size, wider by the gap
  and the column (`noted_width`). A search reads two chunks a page, the slide's text then its notes'
  (`NOTES_TEXT`), and a match in the notes is moved right by the slide's width and the gap
  (`NOTES_RECTS`, `Deck::notes_rects`). The notes have no links. Notes that failed
  to draw are kept by the `Deck` (`Deck::unnoted`) until they draw, and a search of their page says
  they weren't read. A known limit: a search reads ahead of the drawing, so notes searched before
  their drawing fails, or marked unread and drawn later at another scale, can disagree with the
  page; only notes whose text lays out but whose drawing runs out of room do. The notes' text box is
  anchored at its top, upright, straight and wrapped, its insets no less than nothing, whatever the
  notes say, so notes taller than the column are cut at its bottom and said.
- **An image** opens by its header alone and decodes on its renderer's or pool's first render (on a
  render thread, so the keys work while a large photo decodes), which keeps the pixels for its
  renders at other sizes and lets them go with it; a picture on disk is read again to decode, one
  from a pipe kept as it came, one in an archive read from it again. A picture held in another file
  is measured from its first 64 KiB (`MAX_HEADER`), where the holder gives a file's first bytes alone
  (`Input::start`, a `Start`): `image::First` reads them as the file would be read up to where they
  end, and notes a read or a seek past them, or from the file's end, on which the header is read from
  the whole file instead, so nothing is made of a file as if it ended there
  ([ADR-0037](adr/0037-what-is-beside-a-held-file-is-read-from-its-holder.md)).
- **A zip** has its central directory parsed once, and a file read from it on demand: the first
  bytes, for `Input`, and the whole file through the `Input`'s `Again`, on a render thread, or as much
  of it as a bound allows through its `Bounded` (`Archive::within`), or its first bytes alone
  through its `Start` (`Archive::first`). It holds
  no open file while idle, so a directory of archives doesn't run out of file descriptors. A file
  opened from it carries what is beside it (`Input::held_near`): its own path from the archive's
  top, and a `Near` (`Archive::near`) that finds a path from the top through the archive's `Tree`,
  so only under a name the archive lists (never a hidden one, nor through a `..`, which is only a
  name there), as a held file of its own.
- **A tar** is listed through `Container::ready`: a compressed one is read through once, on a thread
  of its own, into a temporary file removed as soon as it is made
  ([ADR-0004](adr/0004-read-a-compressed-tar-through-once-into-a-file-nothing-names.md)). A file in
  it read to a bound (`Bounded`) isn't read at all when its header says it is larger, and its first
  bytes alone (`Start`, `Shared::first`) are read as the whole file is, and no further. A file
  opened from it carries what is beside it, as a zip's does (`tar::near`). A file
  compressed alone is opened as what it unpacks to, with nothing beside it; read to a bound, its
  decoder stops a byte past it (`unpack_within`).

### External tools (`convert.rs`)

The external tools' backend shows a format through a program of the reader's
([ADR-0049](adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md)). It reads
`[tool.<Name>]` in `configure` (`read`, `converter`) into `Converter`s, at most `MAX_CONVERTERS`,
64, and adds each preset (`presets`) whose name no table of the reader's has, in any case, its
program found or not. `converted` asks whether the program is there as each file opens
(`Converter::installed`, through `found`, from the file's directory), so that a program installed
meanwhile is found. Where it isn't, `missing` shows the card of `Converter::uninstalled`, which
asks for nothing; a block or a picture (`Open::Whole`) records the converter's id in `MISSING`, and
`Backend::not_run` gives `Graphviz not run: "dot" is not installed`, which the pager says once
(`Pager::refused_on`) and `view` warns of after the pages. They are kept in `CONVERTERS`, a `OnceLock`, set once.
`Converter::converts` gives the extension by which an external tool takes a file: the longest of its
own that the name ends with, after a dot and at least a character, if the file starts with one of
its `starts-with`. `chosen` picks, of all, the one whose extension is longest, the first of those
that match as much, so `1.gz` wins over `gz` whichever table is first. Where that first one is a
preset and other presets match as much, `chosen` takes the readiest (`readiest`, by
`Converter::ready`): one whose program is there and allowed, else one whose program is there,
else one that is allowed, else the first. Weavon's presets come before pandoc's in `presets`, so
Weavon wins where the two are as ready
([ADR-0051](adr/0051-of-two-presets-for-a-file-the-readiest-runs.md)). `chosen` looks for a
program on disk only then. `presets_written` has one table for each name, which is what the
template writes, and `read_by` makes the tables of one program for the eight formats of `READ`.
The one chosen makes the
backend's claim (`Converters::claim`): a reader's table by the config, which nothing outranks, and
a preset by the name, so a Word 97-2003 template named `.dot`, a compound file, is Word's. A format's `names`, which
the desktop goes by ([`named_as`](#opening-in-another-app-launchrs)), keep the last part of each
extension alone. Extensions and fences are ASCII alone, since every backend matches names in ASCII's
case. A command is a list of arguments, each cut into `Piece`s at its placeholders (`pieces`), and
`filled` puts the paths in. `command` and `environment` refuse `Piece::Stem` (`stemless`): a name
that starts with `-` would be an option. `output` keeps a table's `output` as written and in pieces,
checked to name one file in `{outdir}`, the directory `out` of the `Private` directory: `{out}` or
`{outdir}/` first, then text without a `/` and `{stem}` alone. `ran` fills it, and refuses a name that `{stem}` made `.` or `..` (`stem`,
`Path::file_stem`).

- **The run.** `run` takes a slot first (`SLOTS`: at most `MAX_RUNNING`, 4, at once, the others
  waiting on a `Condvar`). `resolved` finds the program's file, in `{dir}` only where `run` gives a
  path with a `/`, otherwise on `PATH` (`on_path`), and `started` runs `clv --run-capped <dir>
  <stdin> <file> <args>`, the supervisor. Run by name, the program would be looked for again from
  `{dir}` too, where `PATH` has `.`. The supervisor (`run_capped`, from `main` through
  `source::run_capped`) calls rustix's `setsid` and sets `RLIMIT_FSIZE` to `MAX_OUTPUT` and a byte
  (`capped_files`). Then it starts the program with `process_group(0)`, its stdin the file
  `<stdin>` or `/dev/null`. It opens `<stdin>` once it watches its lifeline, with `O_NOFOLLOW` and
  `O_NONBLOCK`, and only if `fstat` says it is a regular file (`regular`): a FIFO put in its place
  would make the open wait. So the program has a process group of its own, in a session with no
  controlling terminal. `pre_exec` would need `unsafe`, which the crate forbids.
- **The lifeline.** The supervisor's stdin is a pipe from `std::io::pipe` (`Lifeline`), whose one
  writer clv keeps in `ACTIVE`, close-on-exec. The program never gets it: its stdin is its own,
  and every other descriptor is close-on-exec. A thread of the supervisor reads the pipe to its
  end (`Lifeline::watch`), which comes when clv closes it or ends, however it ended. Then the
  supervisor kills the program's group, reaps the program, and removes `<dir>`, clv's `Private`
  directory for it. When the program ends first, the supervisor waits for it with `waitid` and
  `NOWAIT`, kills its group before the reap, so that no other process can take its id, and exits
  as the program did (`exit_as`): with its code, or by its signal, raised on itself. A signal that
  Rust's runtime handles, as `SIGPIPE`, gives 128 and the signal. Before it exits, while the
  lifeline is open, it starts a cleaner, `clv --run-capped <dir>` (`cleaned`), which gets the
  lifeline alone, waits for its end, and removes `<dir>`. clv still reads `{out}` there: when the
  command is reaped, `Group::reap` moves its lifeline's writer to its `Private` directory's entry
  in `ACTIVE`, and the writer closes once that directory is removed. So clv killed between the
  command's end and its `Private`'s drop leaves nothing. Only std's pipe on macOS sets
  close-on-exec after it makes the pipe: a command started on another thread in that moment could
  hold the writer too.
- **Its limits.** `waited` reads stdout on a thread (`read_stdout`, at most `MAX_OUTPUT`, 128 MiB,
  and one byte more to tell), stderr on another (`read_stderr`, the first `MAX_STDERR`, 1 KiB,
  kept and the rest read), and waits for the exit until the external tool's `time`. At the time, or
  past the output, it stops the command (`Group::kill`): it closes the lifeline, and waits `GRACE`,
  1 s, for the supervisor to end. Past that, it kills the supervisor (`kill`), its process by its
  id first, then its group: before its `setsid`, it leads no group. Then `waited` reaps the child.
  When the supervisor exits, `Group::ended` sees it through `waitid` with `NOWAIT`, and `waited`
  closes its lifeline before the reap. The supervisor has killed the program's group by then, so a
  process the command left in the background ends with it. In the unit tests, `started` runs the
  program with no supervisor (`SUPERVISED` is false), and clv kills its group. `read_out` opens `{out}`,
  or the file that `output` names (`Job::out`, an `Out` with the name that messages give it), with
  `O_NOFOLLOW` and `O_NONBLOCK`, and reads it only if it is a regular file.
  `first_lines` makes stderr printable for the message. There is no CPU or heap limit:
  `RLIMIT_CPU` counts every thread, and a JVM would reach it before its time.
- **The input.** `made` reads what to convert: the file's own path where it has one
  (`Of::Disk`, with its `Stamp`), otherwise its bytes, at most `MAX_INPUT`, 128 MiB (`Of::Bytes`).
  Where it has no path, `ran` writes the bytes to a file named `in.` and the extension that
  matched (`in.1.gz`, for a program that goes by it) in the directory `in` of the `Private`
  directory, removed once the command exits. `{outdir}` is the directory `out` beside it, which
  holds `{out}` (`out/out`). `output` names a file in `out` alone, so a command that writes nothing
  never has its input read as its output, and every name in `out` is free, `in` too. Without `{in}`, the supervisor opens the file for the program's stdin (`Feed`).
- **The cache.** `CACHE` keeps each output, or its failure, by the external tool and the input
  (`Key`: the external tool's place, the extension that matched, and the path and its `Stamp`, or
  the bytes' hash and the bytes), at most `MAX_CACHED`, 1,024, and `MAX_CACHED_BYTES`, 256 MiB, the
  oldest let go of first. A conversion under way is listed in `running`: another thread that wants
  it waits for it, and `made` takes it off as it keeps the output, under the same lock, so a thread
  woken from the wait finds it kept. Then it disarms its `Running` guard, whose drop only wakes the
  waiters: taking the key off again could take off the mark of another thread's run, begun since.
  Armed, where `make` panicked, the drop takes the key off. A relayout and a tile wanted again find
  the output here; `r` and auto-reload give a new `Stamp` once the file changed.
- **The output.** `shown` hands it on with `Input::held` to `opener` over the other backends, as the
  spreadsheet backend hands its PDF on, so an external tool's output never goes to an external tool.
  It is named `<path> (converted)`, which ends in no extension, so no backend takes it by the
  input's name. Under the name `table.csv`, the spreadsheet backend took a `.csv` external tool's
  HTML, and handed its PDF on under that name to the external tool, again and again until the stack
  ran out. `converted` asks `Input::beside` what is beside the tool's input, before `made` consumes
  it, and `shown` hands that on with `Input::held_near`: the holder's `Near` for a file in an
  archive, and for a file on disk a `Near` that opens any path from the file system's root, with
  the input's own path. So a document among the output reads its pictures by path from beside the
  input, as the Org backend's HTML does, which asks the same function. An input from a pipe has
  none. The input is marked `Input::made_by_a_program`, and the Org and epub backends mark the
  HTML they make from it the same. The Word backend keeps the mark in its `At`, and its `Pictures`
  (`running_no_program`) leave out every backend whose `runs_programs` is true, for its blocks and
  for its pictures by path (`Origin::Path` and `Origin::Near` carry `programs`), whatever reads
  them: a directory, or the book that holds the document. Without that, a document whose block was
  in its external tool's own language converted it until the stack ran out. The tar backend keeps
  the mark on a file compressed alone that it unpacks (`alone`): a gzip of HTML that a tool wrote
  ran its own blocks through the tool until the stack ran out. An archive's files are another
  matter: the reader opens them.
- **A fenced block.** `picture.rs` opens a block under a name of its format (`block.dot`), and
  gives it the block's language (`Input::fenced_in`). `converted` then takes the first external tool
  whose `fences` list it, as `source::fenced` chose its backend, not the external tool of the name.
- **When clv exits.** `ACTIVE` lists the groups of the commands not yet reaped, and the
  `Private` directories not yet removed. `Group::spawned` starts a command, and `Private::new`
  makes a directory, under its lock, and lists it before the lock goes, so that clv can't exit
  between the two. `view::run` calls each backend's `Backend::stop` once the viewer is done, and
  `stop_all` closes every lifeline, waits up to `GRACE` for the supervisors, kills those still
  there, removes the directories and sets `stopped`. From then on, a command or a directory is
  refused. A group leaves the list under its lock before it is reaped (`Group::reap`), and
  `stop_all` holds the lock throughout, so it never signals an id that another process took. When
  clv ends without `stop_all`, killed or by a signal, each lifeline ends all the same, and each
  supervisor kills its program's group and removes its directory.
- **Consent.** A preset runs only once its key is in `ALLOWED`, which `configure` fills from
  `--approve-tools` and `Consent::allow` adds to. `Converter::key` is the preset's own name in
  lowercase (`graphviz`). Where presets run one program, `presets` gives them the program's name
  as their key: the eight pandoc presets share `pandoc`, and one approval allows them all, as
  Weavon's eight share `weavon`. A preset whose format's name another preset has too gets its
  program's name as well: Tectonic's LaTeX preset is `tectonic`, since `latex` would name one of
  three. `presets` makes Tectonic's table (`tectonic`), as it makes Weavon's, and puts it before
  them: the template writes one `[tool.LaTeX]`, pandoc's.
  `Converter::id` stays a converter's own: its name with its program, since Weavon's preset and
  pandoc's share a format's name. `REFUSED` and `MISSING` hold ids, so a warning
  names the format that did not run, and `Backend::refused` gives one consent for each key.
  Until a preset is allowed, `asked` gives a file or a tile
  a card in its place (`carded`), from what `Converter::unapproved` says (a `Notice`).
  `convert/card.rs` draws it as SVG: `card::page` for a file, a blue-gray band with a sign (a blue
  circle with a white `!`, drawn as shapes) and a bold title over a gray card of wrapped
  paragraphs, and `card::tile` for a tile, the band alone, its title larger. The text is runs of
  words and code (`card::Run`): code is a `tspan` of a monospace font, and `wrapped` measures each
  character at its font's width, 0.5 of its size for words and 0.6 for code. A program's name is
  in straight double quotes (`Converter::quoted`), on the card and in the one-line messages.
  `Consent::subject` holds it for the pager: `Nav::allows` says `Press "A" to allow clv to use
  "dot"` with the bound key when a level of a page that asks is made, and `say_refused` says
  `Graphviz not run: press "A" to allow "dot"`. `opener` opens the SVG as `<path> (card)`, and `Carded` wraps that
  source with its `consent` and its one line (`Source::stands_in`). A tile's `Carded` keeps the
  page's `Card` too: it says `Source::tile`, so the file gone into is laid out again, and its
  `relayout` opens the card's page for the room. Such a file opens the pager
  even with one page, unless `--no-pager` or a stdout that isn't a terminal forbids it
  (`Paging::pages`). Without the pager, `view` refuses a file whose source stands in for it with
  that line. `r` on such a page opens the file
  again, changed on disk or not, and a file held in another from its holder (`Pager::reopen`). The card says `A`, the default key: the backend can't see the
  keymap. A picture or a block (`Open::Whole`) can't show a
  page, so `asked` records the converter's id in `REFUSED` and fails it, and `Backend::refused` gives the
  consent to the pager, which says its key once (`Pager::refused_on`, `say_refused`) and keeps it
  with the words it said (`Pager::prompt`). Without the pager, `view` warns once for each consent
  that `Opener::refused` gives, after the pages, and names its option. `Nav::painted` records the message that it draws
  (`Nav::drawn`), with what the line showed of it (`Said`, from `shown_of`, as `cut` cuts it), and
  a key takes that record into `Nav::was`. `approve-tool` (`Pager::allow`)
  approves the consent of the page or the tile, or else the one in `prompt`, only where `was` holds
  its words, and the line showed the consent's name in them: drawn, and no key since. Two `A`s in
  one read find none drawn, and a pane too narrow for the name approves nothing. Otherwise it says the
  first one not yet approved, for the next `A`. The words name the external tool first
  (`Graphviz not run: A approves it`), so a status line cut at 80 columns keeps the name. It calls
  the consent's `allow`, keeps the value for the autosave file
  (`Settings::allowed`), and counts one more approval (`Settings::approvals`). Through a pipe,
  `view` refuses a source that has a consent, and names the option.
- **What an approval makes again.** `A` opens nothing itself. On every pass of the pager's loop,
  `Pager::allowed_on` compares the count of approvals with the count that the level on screen was
  made with (`Level::as_of`). Where they differ, it asks `Source::allowed_since`, and opens again
  what was opened without the tool. So the way back to a page doesn't matter: `Backspace`, a link
  or a file opened again. The check waits for what is under way (a reload, a layout, a list being
  read, a file waited for), since that may have read the old answer. A job takes the count when it
  starts, and gives it to the level only when it ends. So the check runs again for a job that was
  dropped, and never runs twice for one that ended, even in an error.
  - A file opens again (`Pager::reopen`) by its path, or for a file held in another, by the
    consent's `again` (`reopener`, which reads it again from its holder through `Reopen`, as a list's
    tile is), or by the list's tile it was opened from (`Level::later`, `Later::again`), for a
    document whose block was refused.
  - A list is made again (`Pager::relist_allowed`). It keeps its tiles, except those that asked,
    those opened without the tool, and those that are opening now (`Later::opening`): these open
    anew. The same pass reads the new list on (`Pager::read_on`), before it draws, so that a list
    quickly made shows at once. `L` and `H` pass over the list, which isn't made again then, and its item still holds
    the page that asked. So `Opener::again` gives them the item anew (`Later::anew`).
  - A document knows what its pictures were refused for. `Pictures` opens each one with a list
    (`Input::refusing_into`), and `asked` adds the consent to it (`Input::refuse`). The document keeps the list
    from its last layout, and the Org and epub backends ask the document that they wrap.
  - The conversion comes from the converters' cache.
- **A tool that fails once it is approved.** The file can't take the card's place, and the card has
  nothing left to ask. `Source::unopened` gives the page to show then, from the reason: a `Carded`
  gives a card that says it (`Card::failed`), unless its consent isn't given yet. `reload_by` calls
  it where the job fails. The converters' cache forgets its failures then (`Cache::forget_failures`),
  so that `r` runs the tool again.
- **A preset with a warning** (`Converter::warning`, from `WARNINGS` by program: LilyPond's and
  Tectonic's)
  is approved for one file at a time
  ([ADR-0058](adr/0058-a-preset-that-a-file-can-turn-against-the-reader-is-approved-a-file-at-a-time.md)).
  `converted` asks the input for its place (`Input::place`: its real path, or its path in its
  holder; none for a pipe or a fenced block) before it gives the input away. `Converter::allowed`,
  `ready` and `chosen` take the place, and `consent` gives a `Consent` whose `allow` adds the key
  and the place to `ALLOWED_HERE`, with `once` set. The pager allows such a consent only where its
  card is on screen: never on a tile, and only on a level that the last draw placed whole, none
  of its pages failed (`Pager::seen`, from `seen`). The pages of a tile gone into, which a file's
  level shows until its `relayout` gives the card (`Source::tile`), never count. `L` and `A` in one
  read find the next file unseen. `on_disk_now` gives the path a file was opened by
  (`OnDisk::opened`), so `r` and `A` open a link named `.ly` by that name, and its preset again. A
  link given a new target is a new file: `Input::place` gives its real path, which asks again. `unapproved` says the warning; without a place,
  its card asks for nothing (`asked` gives no consent) and names the option. A picture of such a
  preset goes to `WARNED`, never to `REFUSED`: `not_run` says the option once, and `A` has nothing
  to approve.
- **What it says.** `tabled` gives `--help`'s table (`Tabled`): a row for each external tool, then
  for each preset whose program isn't found. A row holds the format, the program, whether the
  program is found, whether it is approved (`your config` for a table of the reader's), and the
  extensions then the fences. The viewer lays it out (`view::laid_out`).
  `presets_written` is the presets as tables, for `template` and for `presets` alike, so the
  template and what runs can't disagree.

### The room a document is laid out for

Markdown and HTML have no page of their own, so the window is their page
([ADR-0023](adr/0023-the-window-is-the-page-of-markdown-and-html.md)). What the backend knows of the
window is a `Room` (`source.rs`), all of it the viewer's to say: the pages area's columns and rows (the
window less the status line's row), a cell's width and height in pixels as `f32`, exactly the cell the
grid is fitted with (`Output::fitting` included: for text cells a sampling cell, 1.25 × 2 for a 10 × 16
terminal cell, which rounding would reshape), the cells between two pages side by side (`fit::GAP`),
and `per_row`, the pages to a row the reader asked for, as the grid draws them (`None` at `auto`).
It isn't `fit::Area`: the contract takes nothing from the core. Rooms are compared only through
`Room::same`: the same columns, rows, gap and `per_row`, and a cell within 2% of the other's each way, so a window
dragged a few pixels, which changes a cell's size by a fraction, lays nothing out again, and a font
change in the terminal, which changes it by more and the columns with it, does.

- **Where a room comes from.** One function, `view::area`, makes the cells pages go into from a
  window's size, the cell tmux or the terminal reported where the tty reports no pixels, and the
  output, and `view::room` turns that into a `Room`: the pager's `draw` lays its grid out in the one,
  `print_pages` prints in it, and a document is laid out for the other, so that what is laid out and
  what is shown agree. Files open where they did before, before the terminal is asked anything and
  before raw mode, so Ctrl-C stops a long layout and leaves the terminal as it was
  (`first_rooms`): a file alone is laid out for the window the tty says without a question, its cell
  from the pixels it reports, or tmux's client's cell inside tmux, or `fit::FALLBACK_CELL`, with the
  output guessed from the protocol asked for (text cells by name sample; inside tmux the placeholders
  bound the columns). A list's documents are laid out for `PREVIEW`, 60 × 40 cells at the cell the
  run started with, a portrait page, as tiles are square; they keep it, as previews, and `Later`'s
  `Slot` opens with it. Printing with no terminal lays out for the preview's room too. The `Opener`
  carries both rooms, and `Backend::open_at` takes the one that fits (`Opener::file`).
- **The count to a row** ([ADR-0024](adr/0024-pages-to-a-row-of-markdown-and-html-are-columns-and-the-last-key-wins.md)).
  `first_rooms` gives a file alone `--per-row`'s count (`view::columns`: one for `width`), clamped to
  `fit::max_per_row` of the room, unless `--pages` picks the pages or a `--width` of a number disagrees,
  which wins with a warning once the file is known to reflow; a list's preview room has none. The
  pager keeps its `room` at `auto` and adds the reader's count where it lays out and asks bounds
  (`Pager::room_for`, from `Nav::columns_in`: the count asked, on a document that `Nav::reflows`: one
  with a relayout setting whose layout says a room, `Source::laid_at`, so not a presentation, which
  its steps lay out again the same in any room and the pager zooms as any page; as
  far as that room takes it, `fit::max_per_row` of its columns), so a count is laid out for at once,
  while `Hold` still waits for a change of size: a window that changes how many to a row it takes
  changes the count laid out in only with the room, once it has held, and in the new room. A level
  starts at its zoom's count (`Nav::new`), so a relayout's level is bounded in it before its first draw. A count resets the
  settings that say how wide a page is (`Setting::sets_width`, the documents' `width`) to their
  default (`Nav::width_gives_way`); a key of one sets the count back to `auto` and returns
  `Step::Again`, which the pager presses again after `refresh_bounds`, so it steps from the bounds at
  `auto`. A layout that fails puts the count back to its `laid_at` room's with the values
  (`Pager::put_back`), and the failed pair, its room's count included, is refused as any is.
- **The page** (`wordcraft.rs`'s `page_in`), in points such that a character of the code face
  (`CODE_WIDTH`, `CODE_SIZE` × `CODE_ADVANCE` = 5.64 pt) is `font`/100 of a cell of the room when the
  page is shown as tall as it: a cell of the room is 5.64 × 100/`font` pt wide and that × the cell's
  shape tall (`cell_points`, the shape taken within reason, since a room is input), so at 200% the page
  is half as large in points and its text twice as large on screen. The page is always as tall as the
  room; at `window` as wide as it, or half of it less the gap where each half holds `BOOK_LEAST` (60)
  characters of text between its margins, as an open book, or with a count its share of the room's
  columns less the gaps (`page_cols`, checked, a cell at least), the book rule off (`window_cols`); at a
  number, the characters between the margins, the page growing by them, never wider than the room's
  share. The side margins are the `margin` setting's (`MARGIN`, 0 to 20, `MARGIN_DEFAULT` 3), in
  characters of the code face, so `margin` × `CODE_WIDTH` points at any font size (`side`); above and
  below, `TOP_MARGIN` (1) row at the text's size whatever the font size (`top_margin`). The bounds are
  worked out in order, each from the values as asked
  ([ADR-0024](adr/0024-pages-to-a-row-of-markdown-and-html-are-columns-and-the-last-key-wins.md)): the
  page's cells; `font`'s most, the largest of its steps at which that page holds `LEAST_COLUMNS` ×
  `LEAST_LINES` (20 × 10) of text within margins of a column, whatever the margin asked (`fits`,
  `font_most`), the least where none does; `margin`'s most, the largest at which a line holds 20
  characters at the font laid out at (`margin_most`), so the margin yields to the font. A value past
  its most is laid out at it, the value kept, and the status line says so even for a default
  (`pager::laid_at`: `font 100% (80%)` in a narrow column); where even no margin leaves 20 characters,
  the margin is `min(asked, 1)` and the page grows past the room (and is shown smaller). Sides are
  capped at `MAX_PAGE` (14,400 pt).
  `Source::bounds` answers each of them: for `width`, `named_at` the columns of the `window` page's text
  (`columns_of`) and `most` those of a page as wide as the room's share; for `font` and `margin`, `most`
  as above (a column, for a margin where none holds 20 characters).
- **Shown at its size.** `Source::largest_scale` is a default method answering `None`; the documents'
  backend answers, for Markdown and HTML, with the scale at which a page is as tall as its room
  (`rows × cell_h / page_h`). `fit::layout` takes it in `Size::largest` as it takes the 1.0 a natural
  page is held to: at `Fit::Page`, never past it, alone or beside another; at `Fit::Width` and at N to
  a row the page is any page. So a page is never shown larger than its font size, but may be shown
  smaller: two to a row at 80% of their size alone (`TWO_UP_SHARE`) still happens for a width between
  about half and five eighths of the window, a known limitation the ADR records. A document's pages
  aren't natural, so text cells oversample them as a PDF's (`Output::rendering`). `Joined` and `Later`
  pass the scale through for a list's tiles.

## Lists and levels

Several files, or a container's files and the containers in it, are a list: each an `Item`
(`mod.rs`), a file's pages or a container. A `source::Container` lists what it holds and opens
each file as an `Input`, which goes to the backend that opens it, as a file named on the
command line does; the viewer knows a container only through the trait. A directory is one
(`source::Directory`, in `source/dir.rs`: in name order, subdirectories' files instead with
`-r`).

The list's tiles are one source, `source::Joined`: one page from each item, a file's first, or a
folder (`source::Folder`, drawn in code, with the badge its container gives it: `Container::badge`,
a zipper and a plate saying its kind for an archive, the letters drawn as strokes since nothing
here has a font, none for a directory) for a container, each part with a name for its
errors. The pager shows one level at a time (`pager.rs`'s `Level`): a list, or a file's pages opened
from it, each with its own source and pool; going back drops the level and its images in the
terminal (those on screen once the list is placed over them), and the list's are still there.

`next-file` and `previous-file` (`L`, `H`) go through those levels too: no new kind of level is
made. `Pager::enter` gives a file opened from a list the tile it came from (`Nav::in_list`), and
`Pager::replace_with` hands it on through a relayout or `r`. A file that a link led to has none,
since its parent is a file. `Pager::go_to_file_from` walks the parent list's `Nav::pages` from its
`at`, with `get()`, past an `Item::Container`, and past an `Item::Later` whose `Later::outcome` is
an error (`Skipped`). It takes each item after `Opener::again`, as `Pager::open` does. A file that
is open goes in at once (`Pager::go_into_file`): `Pager::back`, the tile chosen in the list
(`Nav::select`), then a new level, with no draw between. A file still opening is waited for (a
`ToFile`), polled each `POLL` by `Pager::file_on` over the file on screen. The run loop takes only
`quit`, `back` and `leave` meanwhile, as it does while a folder is read. The list's `Nav::at`
changes only when a file goes in, so a wait stopped leaves the list as it was.

A level left never blanks the screen. `Pager::let_go` deletes at once only the left level's pages
that are not placed. It keeps those on screen in `Pager::sent` and `Pager::placed`, and notes the
level in `Pager::left`. `draw` places nothing until the next level's screen is ready, because
`placed` isn't empty. The draw that places it then deletes the left level's pages
(`Pager::drop_left`), in the same synchronized output. So after `L`, the file left stays until the
next file's first screen is ready. The same holds for Esc, a relayout and `r`. The pages kept
count against the budget, and `make_room` may evict them meanwhile. A late answer that one of them
is missing asks for nothing again (`Pager::missing`), and `Pager::receive` takes no render for a
level gone, since its requests were dropped with it.

The keys that turn pages go on into the next file at a file's end (`--at-file-end`,
[ADR-0048](adr/0048-page-keys-go-on-into-the-next-file-past-a-stop.md)). `Nav` decides where the
end is, and `Pager` decides whether to leave, since `Nav` has no clock:

- `Nav::leaves` gives `Step::Past` for `screen-down`, `next` and `next-page` on the last screen of
  pages, and for `screen-up`, `previous` and `previous-page` on the first. For the two that scroll,
  nothing must be left to scroll: `scroll >= max_scroll`, since `Nav::back` sets `scroll` to
  `u16::MAX` until a draw takes it back. Only in a file from a list (`Nav::in_list`), with no
  search kept, and without `Settings::stay_at_end`.
- `draw` notes the screen it placed with every page ready (`Pager::whole`): the level, `Nav::first`
  and `Nav::scroll`. `Pager::past` acts only where those are the level and the place now, and where
  `Pager::laid_for_window` says that no relayout is under way or wanted (`relayout::wanted`, unless
  `Relayout::refused`), neither for the window's room nor for a room that changed and waits to
  hold (`Hold::pending`). `Pager::ready` alone isn't enough: it is the last draw's, of any level.
  The run loop clears `Pager::whole` after each key but one past the end: a key such as `+` changes
  the screen before the next draw, and a key read with it must not leave from the old screen. So
  does a page that the terminal says is missing (`Pager::missing`), which the next draw sends again.
- `at_end` decides: at once from a file on one screen (`Nav::one_screen`), and otherwise a stop
  first (`Pager::stop`, said on the status line), then on from the stop only when the key is
  `paused`. That is `PAUSE`, 400 ms, since the last key (`Pager::last_key`). The run loop notes the
  time of each key, but not of `Key::Missing`, `Key::Clipboard` or `Key::Copied`. Any other key ends
  the stop.
- `Pager::peek_file` names the file that the key leads to. It passes the same files as
  `Pager::go_to_file_from`: folders, and files known not to open, unless they changed on disk since
  (`Opener::changed`, a `stat`, which `Opener::again` asks first). It looks with `Later::peek`, which
  opens nothing, where `Later::outcome` would start the file opening: a file not yet opened is one to
  go to. With none, it says `last file` or
  `first file`, and the files passed over, and goes into nothing.
- Back into the previous file, `Pager::go_into_file` puts it at its last screen, scrolled to the
  bottom, and sets `Nav::from_end`. `Pager::replace_with` keeps that through the first relayout,
  rather than anchor on the end of the list's layout. `Nav::run` clears it for any key but one
  past the end, which doesn't move the reader.

A container is listed when it is gone into, by the `Opener` `mod.rs` hands the pager, without
stopping the pager: first `Container::ready`, for a container that has to read itself before it
lists (a compressed tar, read through on a thread of its own), then its files opened a few at a time
(`Opening`), in the order the container says is quickest (`Listing::quickest`: a tar's, as its files
come in it), the status line saying how far each has got, and Esc stopping it. Stopping, or leaving
the level, tells the container (`Container::release`), which lets go of what it read its files with.
Given on the command line, a container is listed the same way before anything shows, the progress
on stderr.

A part's renderer or pool is made when one of its pages is first wanted. Printing keeps only the last
part's renderer, as pages print in order. The pager's pool hands each request to its part's pool, and
only for the most urgent parts, as many at once as the pool has threads, so a screen of 48 tiles from
48 files renders two files at a time, not 48 at once. It keeps the pools of the four parts wanted
most recently, then lets them go, and an image's decoded pixels with them. So a source must hold
little while idle: an image holds its header, not its pixels.

`/` filters a list (`pager.rs`'s `Filter`): the tiles `Nav` moves among become those whose names
(`Item::name`, in lower case) hold what is typed, in their order, so only they are on screen,
rendered and sent ahead, and the parts of the others are let go of as an off-screen tile's are.
The tiles keep the size the whole list gives them, so the matches are placements of what is in
the terminal ([ADR-0010](adr/0010-a-filtered-list-keeps-the-whole-lists-tile-size.md)).
A list shows once all its files are found, whether or not they are opened yet, so no tile arrives
under a filter later. For the filter, `keys.rs` decodes UTF-8: a character past ASCII is one key, one cut between reads waits
for the rest as an escape sequence does, and bytes that aren't UTF-8, or a control character,
are dropped.

### Relayout

A relayout setting ([`Effect::Relayout`](#backends)) applies only to a document on screen: a level
that shows one file's pages, opened alone or gone into from a list. Its keys don't set the shared
`changed` flag, which is for redraw settings and deletes every page sent; in a list they change nothing
and say to open a document, and with `--pages` (`Pages::picked`) that pages are picked as laid out.
Instead, on each pass of its loop, after the keys and after a file gone into shows, the pager compares
what the level's source is laid out at and for (`Source::laid_at`: the values and the room) with the
values wanted and the room it shows in (`Pager::room`), for the relayout settings the source has
(`relayout::wanted`: the values, and the room through `Room::same`), and when either differs asks the
source for a job (`Source::relayout`, a `Job`: a `Send` closure owning the bytes the source keeps, the
values and the room, which gives a new source laid out at them). So `]` then Backspace, read together,
reflows nothing in the list, and the next document gone into is laid out at the new value, and for the
pager's room rather than the preview's it was opened for, as it shows. A source opened for its tile
alone (`Source::tile`) is asked for a job whatever it is laid out at, even in a window that is the
preview's room, and one with no relayout setting (a PDF) too. Its new layout is the file opened, so
`Pager::replace` keeps the keys' reminder as the tile left it, and what the new level says on opening
(`Contents: T`) unless a key had the status line say something else. Labels that `f` asked for
meanwhile wait for the file opened whole (`Pager::links_on`), and `replace` asks it for the same
pages' links (`Pager::hints_on`). The status line says `opening…` meanwhile. A layout is asked for, and its result taken in, by its values and its room together.

The pager's room follows the window (`Pager::watch_room`, each pass of the loop): the room the window's
pages area makes now, from the same `area` the draw lays its grid out in (so its columns and rows, or
its cell where the tty reports pixels; a cell asked or told once holds for the run), becomes the room a
document is laid out for once it has differed from that and held still for `relayout::HOLD` (500 ms),
which `relayout::Hold` keeps, with no IO: a window still being dragged starts the wait again, one
dragged back to the document's room ends it, and the loop wakes when the hold is due (`Hold::due`).
Until then the old pages are fitted to the new window as any page is. So a terminal that reports no
pixels, whose first layout took the cell assumed, is laid out once more as the pager starts, where the
cell it answers makes another room. The status line says what is being laid out that isn't the default
(`width 72…`; `relayout::describe` drops the defaults), or `laying out…` when nothing is (`LAYING_OUT`,
a change of size at the defaults).

The job runs on `Openers`' threads (`Openers::run`, first in their queue, since the reader is waiting
on it), a panic in it costing the relayout alone, and the pager polls its `Handle` on each pass
(`Pager::relayout`; `Handle::try_take` never blocks), waking every `POLL` while one runs, so the new
pages show without a key and the keys work meanwhile. `view/relayout.rs` keeps the bookkeeping, with no
IO: which values and room want a layout (`relayout::wanted`, the relayout settings' alone, so a redraw
setting's change tells no two apart), the values and the room the job under way is for (`Relayout`),
and whether its result, when it ends, is for the values and the room wanted now (`Ended::Taken`) or
stale, dropped whether it succeeded or failed. At most one job is under way: a change meanwhile waits in the shared values and starts when it
ends, and the status line says the value wanted with `…` after it (`Nav::relaying`) until then. Leaving
the level (`enter`, `back`) forgets the job, which runs to its end for nobody. A new source makes a new
`Level` in place of the one on screen (`Pager::replace`): a new id and pool, the same zoom, `nested`
and help screen, its parents untouched. It opens where the reader was: the old source says which
paragraph is at the top of the screen (`Source::anchor`, from the first page on screen as the reader
has it now, a jump read in the same pass counted, and how far down it is scrolled, as a share of the
rows the last draw gave that page, `place`; an `Anchor` the viewer only hands back), the new says
where that paragraph starts in its layout (`Source::find`: the page, and how far down), and the level
goes to that page, scrolled there once the draw knows the page's rows (`Nav::scroll_to`), which only a
page as wide as the window has to scroll; a source that doesn't say leaves the reader's page, or the
last if there are fewer. The documents' backend keeps each page's body paragraphs for it, by their
order in the document, with their top and height on the page (`paragraphs_of`, from the layout's
`Placed::Lines`), for Markdown and HTML alone; a paragraph split across pages is found on the one it
starts on, and below a page's last paragraph the anchor is that one. A paragraph's number depends
on how the fenced blocks before it are shown, one paragraph as a picture and a paragraph a line as
code, so the anchor is its number with each block counted as one, and which of a block's paragraphs
it is (`Blocks::place`, `Blocks::index`): the same place whether `s` has the blocks drawn or as
code. The blocks are found in the document as it was read (`blocks_of`): a paragraph holding a
block's picture, and for a block shown as code the paragraphs from the first to the last that hold
its mark, an invisible `<a id>` named with what is afresh for the reading as a block's key is
(`Pictures::coded`), which wordcraft's importer keeps as a bookmark and lays out as nothing. A
block shown as code is written by clv from its text (`code_lines`, in Markdown's `code_block` and
in the `<pre>` HTML's scanner leaves): its lines from the first with anything on it to the last,
each ended by a line feed, escaped, the mark at the start of the first and of the last. So the
count never depends on how the importer splits what a document wrote, entities and carriage
returns among it, only on those two lines each being a paragraph
(`a_block_shown_as_code_is_known_whole_however_its_lines_end`). The old level
goes as one gone back from does (`Pager::let_go`, which `back` shares): a copy still rendering on its
pool stops and says so (`clip::Copier::left`), its pages sent are deleted by its id once the new
level's are placed, its renders wanted dropped. A failure keeps the old level, says why through `printable`, once, puts the shared value
back to the document's `laid_at` (`Pager::put_back`), so the next step starts from what is on screen,
and remembers the pair that failed (`Relayout::fail`): it isn't asked for again (`Relayout::refused`)
until the values or the room change, or `r` (`Relayout::retry`), and leaving the level forgets it, so a
room a document can't be laid out for doesn't start a job on every pass.
The status line's right side shows the value the document is laid out at when it isn't the default
(`Nav::laid`, from `laid_at` when the level is made), padded to the widest it is said, dropped first
in a narrow window
([ADR-0022](adr/0022-markdown-and-html-reflow-to-a-width-in-characters-as-a-new-level.md)).

### Files and lists changed on disk

A file of its own on disk keeps a `Stamp` (`source.rs`) in its `OnDisk` (`mod.rs`): its modification
time and its size. `Opener::file` takes the stamp before the backend reads the bytes. So a write
during the read makes the stamp older than the bytes, and the pager warns about a file that is
already current, never the other way. clv polls with `stat`, and doesn't use the OS's file notices
([ADR-0044](adr/0044-files-and-lists-on-disk-polled-with-stat.md)).

A list's directories come through the contract, with their stamps: `Listing::directories` holds the
real path of each directory that a listing read. `Directory::list` (`dir.rs`) stamps each one before
it reads it, for the same reason. Without `-r`, that is the directory alone; with `-r`, each
subdirectory read too. An archive's listing gives none. `Found::watch` keeps the first `MAX_WATCHED`
(1,024) for the whole list, and says once when a listing read more. `Shown::directories` takes them to
the list's `Level::directories`.

Each pass of the loop, `Pager::watch_disk` looks at the level on screen, at most every `DISK_EVERY`
(1 s). In a file's pages, `Pager::on_disk_now` resolves the path that the file was opened by
again, and stats the file that it leads to (`OnDisk::now`, `standing`). A link given a new target
leads to another file than `OnDisk::path`, and that is `Changed`. In a list,
`Pager::list_on_disk_now` stats its directories, and the files of the tiles on screen
(`Nav::on_screen`) the same way, never every file of the list. A changed one makes the list `Changed`; else a gone one makes it `Gone`. The result goes
in `Nav::disk`: `Same`, `Changed` or `Gone`. A pipe and an archive's file have no stamp, and an
archive's list has no directories, so they stay `Same`. `Nav::painted` writes the status line with the
warning (`Nav::warnings`, the longest that fits) in black on yellow (`ESC[0;1;30;43m`), and the rest
in reverse video. `Nav::status` is the same line without the colors, for the tests.

`r` (`Command::Rerender`) gives `Step::Reload`. `Pager::reload` stats the file again, so a write
that the last look missed counts. For a changed file, it runs `Opener::reload` on `Openers`: a job
that chooses the backend again from the file's first bytes and opens the file alone, for the room
on screen. A panic in the backend costs only the job. Before the job reads the file's bytes, it
puts where it found the file in `Placed` (`OnDisk::of`, as `Opener::file` does for a file first opened). `Pager::reload_on`
polls the job each pass. The new source goes through `Pager::replace_with`, the same path as a
relayout, with the job's `OnDisk` in place of the old one: the real path, the stamp and `named`
together, so a link given a new target is watched, and opened with `o`, as its new file. The pages
that `--pages` picked that the new file still has stay picked. When the new source has
other values than the ones wanted, the next pass lays it out again. A failure keeps the old level and
says why. A relayout that replaces the level meanwhile passes the job on to the new level. Leaving
the level drops the job.

In a list, `r` makes the list again from its recipe (`Recipe`, in `mod.rs`): the paths given on
the command line and `-r` (`Recipe::Given`), or the container gone into or reached by a link
(`Recipe::Container`). A level keeps its recipe (`Level::recipe`). `Pager::relist_from_disk` stats
the list again, and for a changed one starts `Opener::make` through `Reading`, the path a container
gone into takes, with `Reading::relist` naming the level. `Opener::make_on` goes through the paths
given a step at a time (`Opener::piece`, which `Opener::open` uses too), waits for a container that
reads itself, and opens a container's files with `Opener::begin` and `Opener::step`. The old list's
items go in as `Old`, by the real paths of their files and the paths they were opened by
(`OnDisk::opened`, as given or as the container listed them): two paths to one file (`notes.md`
and `notes.org`, or `one/notes.md` and `two/notes.md`) are two items, which their backends read
differently, by name or by what is beside each path. `Opener::step` asks the container where an
entry is on disk (`Container::file_on_disk`, a directory's path joined to the name; none for an
archive) and stats it before it opens it. An item whose path and stamp are the same is kept, its
source or its `Later` with it (`Slot::Kept`). A path given that can't be opened now keeps its old
item, found by the real path it led to before (`GivenPath::real`). A path given that can be read
only once (`read_once`: a pipe, a device, `/dev/stdin`) keeps in the recipe what it added to the
list, whatever it opened as: a file, a folder, or an archive's files (`GivenPath::once`). The path
isn't read again.

`Pager::relist` builds the new level in place of the old one, as `Pager::replace_with` does for a
file. `retiled` maps each old tile to its new tile once: by the real path of its file and the path it
was opened by, where it has them, and its name, the second of two tiles alike in all to the second. That map keeps the tile chosen, the filter
(`Filter::given`, `last` and `chosen_before`) and the tiles that `--pages` picked. A result for a
level no longer on screen is dropped. An empty result keeps the old level and says so. A path given
that couldn't be opened again keeps its old item, and its reason goes in `Found::unreopened`: the
list shows, but has not reloaded, and says why.
The relist runs behind the list, since auto-reload starts it with no key. So the keys go to the old
list meanwhile, and only a container gone into (`Reading::relist` empty), `Pager::going_into` and
`Pager::to_file` take them. `Pager::read_on` gives `Opener::make_on` 100 ms (`PROGRESS_EVERY`) at
first, and then `POLL` on each pass, so that the keys are read between two steps. One step can take
longer: a container lists its files in one call (`Container::list`). A list made while the reader is
`Pager::occupied` (`?`, the links' labels, a number, a search or a filter being typed), or while a
tile renders for a copy, stays in `Pager::reading` until they are done (`Reading::held`), since
`Pager::relist` makes a new `Nav`. The new `Nav` starts the screen at the same tile (`Nav::top`), and
keeps what a key said meanwhile. Esc stops the relist (`Pager::stop_reading`), unless the reader is
occupied. The level then keeps the count of approvals that the relist began with, so an approval
given meanwhile still opens its tiles. `Pager::open` and `Pager::back` let go of it
(`Pager::drop_relist`): the list is as it was, so the next look at the disk sees the change again.
What the relists leave out goes in `Pager::later`, each reason once (`Pager::say_later`).

A file that did not open keeps its error in its `Later`. The cause may pass with nothing changed on
disk: a worker that couldn't start, or the pause after three workers killed. The pager can't tell
those errors from the others, so `r` and Enter try every kind again. `Pager::retry` puts the files that
failed back as not opened, in place (`Later::retry`): all of them for `r`, or the one gone into. The
list keeps its place. With Enter, the other tiles keep their images too; `r` renders every tile again. `Later::retry` first tells the backend
(`Backend::forget_failures`), since the converters keep what a tool failed on. Auto-reload never
retries: a tool that fails may write beside its file each time, and auto-reload would run it again for
that change. `L`, `H` and the page keys still pass over such a file: they would open each one again on
the way.

`Pager::open` asks
`Opener::again` for a tile whose file changed since it was opened, or asked for what is allowed
now, and goes into the file opened again.

Auto-reload (`--auto-reload`, `Command::ToggleAutoReload` on `R`) is `Settings::auto_reload`, which
every level shares; `Pager::toggle_auto_reload` turns it. While it is on, `Pager::watch_disk` says
nothing of a change (`Pager::said`). It holds the change in `Pager::settle` instead: the stamps of
what is on screen (`Pager::stamps_now`), and a time `SETTLE` (500 ms) later. `Pager::settle_on`
stats them again at that time. When they moved, or the reader is busy (`Pager::busy`: `?`, the
links' labels, a number, a search or a filter being typed, or a file or a list being opened), the
wait starts over. When they held still, it calls `Pager::reload`, as `r` does. The run loop wakes at
the time. A relist that Esc stops counts as a reload that failed. For one that `r` began, `auto_failed`
keeps what had changed by the Esc. `Pager::auto_reloaded` ends it: `reloaded` as the level's message, which
`Pager::reloaded_on` takes back after `RELOADED_FOR` (1.5 s). A reload that failed, a list left
empty, or a list with a path given that couldn't be opened again keeps in `Pager::auto_failed` what
had changed when the reload started, by path, with its stamp (`Pager::auto_tried`, from
`Pager::changes` over every tile): a change made while it ran was never tried. Auto-reload leaves a change
alone while every change on screen is one of those (`Pager::failed_before`), and the warning shows.
`Nav::status_warned` puts `auto` on the right side, in the longest variant only, so it goes first.

Some backends read their file again for a relayout (Markdown and HTML), and some lay out the bytes
they kept (a PDF's tile). So the stamp can't follow a relayout. Instead, `Pager::relayout` calls
`Pager::reload` for a changed file before it starts a layout, and waits for the reload. The layout
then starts from the new source. The reload opens the file at the command line's values, so the
layout is still wanted after it. A file that a program is writing has changed again by then. So
`Relayout::has_reread` allows one reload for each pair of values and room wanted, and
`Pager::replace_with` keeps that (`Relayout::replaced`, not `forget`). After a reload fails, `Pager::unreloaded` keeps the file's stamp.
A relayout doesn't reload that file again until the stamp changes, but `r` still reloads it.

### Files opened when their tiles are wanted

The files "opened" above are only read as far as their first bytes for a backend that says `Backend::deferred`: the file, among
others or in a container, becomes an `Item::Later`, closed, with `source::Later` as its part
([ADR-0019](adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md)). `Input::later` says how to
come back to it, by its path or its `Again`; a pipe can't be come back to, nor anything named in `/dev`
(redirected, `/dev/stdin` is a regular file, but on macOS opening it again goes on from where it was
read to), so those open as they are reached, for their tile all the same (`Backend::open_tile`). A
file named alone never defers, as it is shown at once. So what the list knows from the start is its
tiles' number and names, each file's backend (for `takes_all`), and the settings each has.

`Later` reports one page, as a tile. It opens on `source::Openers`, four threads for the whole run,
each with a stack of 8 MiB, what the main thread has had to open files with, through
`Backend::open_tile` for the preview's room ([The room a document is laid out for](#the-room-a-document-is-laid-out-for)). A `Later`'s pool asks for it
when given requests, and forgets it when given none or dropped, if no thread has begun it; one begun
goes on, and what it opened to is kept for when the reader comes back. The pool for the opened source
is made once it is known. So what renders stays what `Joined` already bounds: `Pools` gives requests
only to the most urgent parts, which limits how many open too.

Until it is open `Later::size` is a stand-in, US Letter, and the pager's layouts come from `source.size`,
so the first request made for a tile is at a scale from nothing:

1. The pager's `draw` lays out the tile and requests it, which only starts the file opening.
2. On finishing, the pool answers each request it holds with `Frame::asked_again`, no page and no error,
   and `Pager::receive` drops those `Wanted`s and asks for a draw. That is a redraw whether the tile
   is on screen or not, since it has to be asked for again either way.
3. `draw` lays the tile out again. `Later::size` and `Later::natural` only look: the result moves from
   the thread to `Later` when the pool answers in `try_recv`, or on `Later::outcome`, neither of them
   during a layout. So no thread finishing can change a size between `draw` reading it and listing what
   it worked out from it, and whatever is listed before the size is known is answered as above. A
   `Wanted` kept from before (one `Pools` hadn't
   passed on) has its layout compared each `draw`, and if that has changed it goes under a new tag.
4. The pool passes the new request to the opened source's pool. A file that failed answers it with
   `Frame::failed`, as a render does, so a failed tile takes the path any failed page takes: `fail`,
   the note when its tile is chosen, and a `!` before its label in `place`.

Printing can wait, so `print_pages` calls `Source::settle` before its layout, which opens the file on
the spot, and a `Later`'s renderer is the opened source's. The pager never calls it. Going into a tile
(`Pager::go_on_into`) and copying one (`Pager::copy`) ask `Later::outcome`, which also moves the file to
the front of the queue. Going in, that is asked again each `POLL`, keys meaning what they do while a
container is read; copying says it is still opening, and copies once it is, after a `draw`, so that what
is listed is from the true size.

## Commands and keymaps (`commands.rs`, `pager.rs`)

What the pager can do is apart from the keys that do it, as in Emacs
([ADR-0036](adr/0036-keys-are-bound-to-named-commands.md)). `commands.rs` holds both halves:

- **The catalog.** A `Command` is one thing the reader can ask for, known by its name
  (`Command::name`, kebab-case): the viewer's own (`VIEWER`: `screen-down`, `list-tile-left`, `go-to`,
  `contents`, `back`, `quit`…) and, for each setting a build declares, one or two built from the setting's name,
  `Command::Setting(&Setting, Turn)`: `cycle-theme` for a `Keys::Cycle`, `decrease-width` and
  `increase-width` for a `Keys::Step`. The viewer names none of a backend's commands. The names
  keep to four rules, since a config binds keys to them. A command that steps an option is
  `increase-` or `decrease-` and the name of the option, and one that goes to the next named value
  is `cycle-` and that name (`increase-per-row`, `cycle-fences`). A command that turns a flag of the
  viewer's on and off is `toggle-` and the name of the flag's option (`toggle-auto-reload`). A
  command for the list alone is `list-` and what it does (`list-open`, `list-filter`). No name has
  the prefix of a format or a
  backend, because a name that two backends declare is one setting. A setting on the zoom keys
  (`Keys::Zoom`) has none of its own: `zoom-in` and `zoom-out` hand over to it where it applies
  (`Nav::zoom_setting`, [Settings](#settings)). Each command says what it makes of the number typed
  before it (`Command::count`: `Taken`, `Dropped`, or `Left`), where
  it means something (`Command::applies`: a file's pages, a list, or both, a `Mode`), and has its line
  in `?` (`Line`, in `PAGE_LINES`, `LIST_LINES`, `BACK_LINES`, `QUIT_LINES`), which two commands that
  go together share, as down and up do. `Nav::run` drops the number once any command has run, used
  or not, so it never waits for a key further on; only `Step::Again` keeps it, for the run again.
- **The keymaps.** A `Keymap` binds keys to commands, one for a file's pages and one for a list
  (`Keymaps`), built once a run, before any file opens: the viewer's
  defaults first (`PAGES`, `LIST`), then the keys each setting suggests (`Setting::keys`), in both
  keymaps, since a setting holds for a list's tiles as for a file's pages. A key goes to one command:
  a suggestion that is already bound in either keymap, a digit among them, is left out, and so is a
  second setting's on the same key. `Keymaps::build` says what it left out, and
  `source::tests::a_settings_keys_are_its_own_in_every_backend` holds the build's settings to none
  (through `view::wrong_keys`), as `the_default_keymaps_bind_each_key_once_and_every_command_where_it_applies`
  holds the defaults. A key may be bound only with a number typed before it (`counted`): Enter is
  `scroll-down` in a file's pages and `list-open` in a list, and `go-to` in both after a number (`12⏎`).
  A key may also be bound and not listed (`also`): `=` and `_`, which are `+` and `-` with Shift or
  without. The defaults are `less`'s and `vi`'s keys with some of Emacs's beside them (`ctrl-n`,
  `ctrl-p`, `ctrl-f`, `ctrl-b`, `ctrl-v`, `alt-v`), and `back` is Backspace alone: `u` is a screen
  up, as `d` is a screen down, and a setting's key is never one of them, so the theme's is `D`
  ([ADR-0036](adr/0036-keys-are-bound-to-named-commands.md)).

**A config's keys** go on top of those (`Keymaps::bound`, which `view` calls before any file
opens, so a wrong binding stops clv before it shows anything). `keys::named` reads each key, and
`commands::named` finds each command among the viewer's and the settings'. Then, for each
keymap, in the order of the file:

- A binding from `[keys]` holds where its command applies (`Command::applies`). A binding from
  the table of a keymap wins over it there.
- A binding that is the same as the default is skipped, so the key keeps its place, and `=` and
  `_` stay unlisted.
- Any other binding takes out what the key was bound to without a number, a setting's
  suggestion too, and puts the key before every default. So the key is the first of its command
  for `Keymap::keys`, which `?`, the reminders and `Keymap::fill` all read.
- `none` only takes the binding out.

A binding with a number (`counted`) is never touched, so `12` and Enter still go to page 12.
`bound` refuses a digit and `ctrl-c` (`Key::Interrupt`), a command that does not exist, and a
command that does not apply in the keymap of its table. The pager gets the keymaps from `view`
(`pager::run`, `Settings::with`). `whatever_a_config_binds_the_keymaps_hold` is the property
test: a key is bound once in a keymap, `ctrl-c` quits, and a number and Enter go to the page.

`Nav::key` takes what is typed outside the keymaps first: any key while `?` shows, the links' labels,
the text of a filter or a search being typed, and the number typed before a key, which is its digits
and, while there is one, Esc (which drops it) and Backspace (its last digit). Any other key is looked
up in the keymap of where the reader is (`Nav::command`, with whether a number is typed) and its
command run (`Nav::run`, one exhaustive `match` on `Command`); a key bound to nothing does nothing,
an unbound Ctrl or Alt key among them. While a filter is typed, a key that types nothing still runs
what it is bound to if that moves among the tiles or renders them again. While a container gone into
is still being read, the run loop looks the key up the same way and takes only `quit`, and `back` and
`leave`, which stop the reading. A command that asks to be run again once the bounds are asked again
(`Step::Again`, a width set on a document in columns) is run by itself, no key pressed twice.

Nothing else writes a key, and a key has one spelling. `keys::name` writes it, in lower case
(`ctrl-v`, `alt-v`, `enter`, `esc`, `pagedown`, a character as itself), and `keys::named` reads
it back, so the two cannot differ. `named` refuses a name that a terminal sends as another key,
and says which to write: `ctrl-D` is `ctrl-d`, `ctrl-m` and `ctrl-j` are `enter`, `ctrl-h` is
`backspace`. It refuses `tab` and `ctrl-i` too, because clv reads no Tab, and Alt with `[`, `O`,
`\`, `_` or `]`, which the decoder never reads as a key. The property test
`the_name_of_every_key_reads_back_as_that_key` holds the two together over every key that the
decoder gives. `?` writes a key through `commands::long`: `keys::name`, but for the four arrows,
which it draws.

`?` lists each `Line`'s commands with the keys bound to them here
(`Keymap::shown`: `each` key, or two commands' keys `beside` each other, `j k  ↓ ↑  enter`, a
number before the first key of one that takes it, `3.`, and the keys bound with a number, `12
enter`), and leaves out a line whose commands have no key. The keys are a column of their own, as
wide as the longest of 17 characters or fewer (`KEYS_COLUMN`, `keys_listed`): a command with more
keys than that, as a screen down has, has what it does further right on its own line, so that one
long list of keys doesn't take 14 columns from every line's text. What a line says goes on over
as many rows as it takes, under that column (`wrap`), where the window has the rows for all of
them; where it hasn't, each line is one row, cut in its middle (`cut`), so that every key is still
listed. Each line comes with whether its keys do nothing on what is shown (`Nav::help_rows`), which
the viewer tells from what the source says of itself, never from a format: a setting the source
hasn't, or one a document is laid out again for in a list or among pages picked (`Nav::idle`, which
`Nav::turn` goes by too), `contents` where no place is declared, and `next-file` in a file that no
list opened. `allow-converter`'s line (`ALLOW_LINE`) is left out unless something asks
(`Nav::asks`: the source's consent, a tile's, or a block refused) (`FILES_LINE`, among `BACK_LINES`). A list gone into shows `BACK_LINES` too, but no key
binds `next-file` there, so its line is left out. Those rows are written faint
(`FAINT`, SGR 2 and 22 around the row): the terminal makes faint of its own colours, so nothing
is chosen for a light background or a dark one, and the keys are text in every output, text cells
and a pane of tmux too. What a line says names keys through the
keymap too: `{decrease-per-row}` in its text is the first key bound to the command so named
(`Keymap::fill`), and so is the `/` in `no search: / starts one`. The status line's first reminder
is put together from `Hint`s, the first keys of a few commands and a word (`Keymap::reminder`,
`PAGE_HINTS`, `OPENED_HINTS`, `LISTED_HINTS` for a file opened from a list, `LIST_HINTS`, shorter
and shorter for a narrow window), and the keys a
number typed goes to (`Nav::takes_a_number`) are read the same way. A setting's own phrase names
its keys the same way: its backend writes `72{increase-width} sets 72` (`Setting::help`), and
`Settings::help` fills it through the keymap.

## Getting pages to the terminal

A rendered page is premultiplied RGBA. The protocol offers three ways to send it:

| Way | Escape code | Used |
|---|---|---|
| PNG in the stream | `a=t,f=100,t=d`: base64 in 4096-byte chunks | Over SSH, when printing, and until the terminal takes a temporary file |
| Raw pixels in a temporary file | `a=t,f=32,t=t`: only the file's path, base64 | The pager, on a terminal on this machine that takes files |
| Shared memory | `t=s` | Never: it needs `mmap`, and the crate forbids `unsafe` |

Temporary files are much faster for the terminal. kitty takes a full-window page in about 10 ms
from a file, against 52 ms as a PNG in the stream (64–66 ms through tmux). Nine pages sent back to
back through tmux took 495 ms as PNGs and 55–90 ms as files. A PNG also has to be made first: on
the same laptop, 35 ms for a text page and 110 ms for a full-screen page of pictures at the
smaller compression. Without that, everything `clv` does between a key and the escape codes
takes under a millisecond; the render takes about 50 ms for a text page.

`--compression auto` (the default) picks the way (`Compression::choose` in `mod.rs`):

| Where the terminal is | PNG effort | Temporary files |
|---|---|---|
| This machine | fast (about twice the bytes for a text page and a third more for pictures, much less time) | tried by the pager |
| Over SSH (`SSH_CONNECTION`, `SSH_CLIENT`, `SSH_TTY`; inside tmux, `tmux show-environment SSH_CONNECTION`, which tmux updates at each attach) | small | never |

`--compression fast` or `small` sends PNGs, without trying files.

## Temporary files (`files.rs`)

- **The probe.** At the start, the pager sends a one-pixel image through a file. A terminal on
  this machine reads it and deletes it, as the protocol has it delete temporary files once read.
  Until it does, pages go as PNGs, and for good if it hasn't within 2 s.
- **Where.** `TMPDIR`, else `/dev/shm`, else `/tmp`, and in it a directory of the user's own,
  `tty-graphics-protocol-clv-<uid>`. The terminal deletes only files with
  `tty-graphics-protocol` in their path. The directory must be the user's, mode 0700 and not a
  symlink. The directory around it must be the user's or root's, and sticky if others can write
  to it, so no one else can move it away. Otherwise there are no files.
- **Each file** is `<pid>-<n>`, created new with mode 0600 (never an existing file, nor through a
  symlink), and written as straight RGBA in 256 KiB chunks.
- **A file the terminal leaves** is removed after 5 s, and pages go as PNGs from then on: the
  terminal doesn't take files after all, or the escape code never reached it. At most 8 files wait
  at once; pages go as PNGs until the terminal catches up.
- **Cleaning up.** The pager removes its files when it ends. A killed pager leaves them, and a
  later run removes them: files named `<pid>-<n>`, older than 60 s, whose process is gone
  (`kill(pid, 0)` says `ESRCH`), looking through at most 10,000 entries. Only the private
  directory is ever listed, never `TMPDIR` itself: on one macOS account that held 326,191 entries
  and took 26 s to list cold, with the pager on a black screen meanwhile.
- **A thread of their own** (`Files`). Every file operation runs on it, and the pager waits at
  most 1 s for an answer. After one that doesn't come (a hung network mount), files are over for
  the run: pages go as PNGs, and the pages whose files the terminal hadn't taken yet are sent
  again. The keys keep working throughout. At the end, once the terminal is put back, the pager
  waits up to 1 s more for the thread to remove its files, stalled or not: a loaded machine
  makes a thread slow far more often than a mount hangs it.

## The size of a cell

Pages are rendered for the pixels they cover, so `clv` needs the cell size in pixels. The tty
gives it with the window's size (`TIOCGWINSZ`), and SSH carries it. `docker exec` and
`kubectl exec` carry only rows and columns, so the pixels read 0. Taking 10 × 20 px cells then
rendered a page for a kitty with 18 × 46 px cells at under half its resolution, upscaled, and
22% too narrow. So, with no pixels, `clv` asks the terminal once at the start (`ask_cell` in
`mod.rs`): `ESC [ 16 t`, which xterm's control sequences define, and kitty answers with
`ESC [ 6 ; <height> ; <width> t` in about 3 ms. The query is followed by the device attributes
query, which every terminal answers, so one that doesn't know the first ends the wait at once;
then the 10 × 20 assumed stands. An answer arriving late reaches the pager as an unknown CSI
sequence, which is no key, even cut in two (see the terminal's answers below). Inside tmux,
`#{client_cell_width}` and `#{client_cell_height}` give the cell instead. The answer isn't asked
again, so changing the font size in a session that reports no pixels shows only on the next
start. The room a document is laid out for as it opens, before the question, takes the cell
assumed where the tty reports no pixels, and the pager lays it out once more for the cell answered,
through a change of size ([Relayout](#relayout)).

## Directly, or inside tmux

Directly, the pager transmits each page as an image of its own and shows it with a placement
(`a=p`), the cursor left where it is (`C=1`). Each place on screen has a placement id (`p=1` for
the first, `p=2` for the next and so on, row by row), so a page given twice shows twice. A page that
leaves the screen loses its placement (`a=d,d=i`) but keeps its data, so showing it again is only
a placement.

Inside tmux, tmux keeps its own copy of the screen and knows nothing of images:

- **Passthrough.** Every escape code goes inside `ESC P tmux; … ESC \`, with each ESC doubled.
  tmux passes it on only when the pane's `allow-passthrough` is `on` or `all`. `clv` only asks
  (`show-options -Ap`): the option lets any program in the pane write to the terminal past tmux,
  so it is the user's. When it is off, `clv` stops with the command that turns it on, naming the
  pane: run from the shell without `-t`, tmux sets it on the session's active pane, which may be
  another. Output to a file only gets a warning, since it may be shown where it is on.
- **Unicode placeholders.** A page is a virtual placement (`U=1`) plus rows of U+10EEEE cells that
  tmux stores as text, so pages scroll with the pane and survive window switches. The image id is
  in the cells' foreground colour: 24-bit when tmux reports `RGB` for the terminal, the 256-colour
  palette otherwise, with the id's high byte in a third diacritic. Only the first cell of each row
  carries the row and column diacritics, as the protocol allows; full marks made a screenful big
  enough for tmux to throw output away. Placeholders number at most 297 rows and columns, so
  pages inside tmux are never bigger.
- **The terminal.** `TERM` names tmux, so `clv` asks tmux for its client's terminal
  (`#{client_termname}`) and cell size (`#{client_cell_width}`, `#{client_cell_height}`).
- **Redraws write what changed, over what was there.** Placeholder cells are text, so `place`
  builds their rows in `text_rows` and writes only those that differ from `Pager::on_glass`, as
  [text cells](#text-cells-cellsrs) are. A row is written over, not erased first: `over` erases
  only the cells between what is written on it (ECH), and the row past the last of them is erased
  (EL), so a page in the cells of the page before replaces it without a cell going blank. tmux
  paints the terminal from its own copy of the screen, between the reads of a long draw: the
  screen erased first and filled after showed there as a blank between two pages
  (`view_tmux::inside_tmux_a_page_turn_writes_over_the_page_before`).

## Text cells (`cells.rs`)

`Output::Text` is the third way a page reaches the screen, beside `Direct` and `Tmux`: `--protocol
blocks` or `ascii` ask for it, and `--protocol auto` falls back to blocks when `check_terminal` or
`tmux_terminal` find the terminal doesn't speak the protocol
([ADR-0011](adr/0011-text-cells-where-the-terminal-has-no-graphics-protocol.md)). Nothing goes out
but SGR colours and characters `cells.rs` writes, so nothing a document shapes reaches the terminal.

- **What a render is asked for.** `Output::fitting` gives `fit.rs` a cell of the terminal's cell's
  shape (clamped to between 1:1 and 1:4) with one pixel for each sample (`cells::sampling_cell`):
  1 × 2 for a 10 × 20 cell. So the arithmetic in `fit.rs` holds as it is, a tile is still square, and
  a picture whose natural size fits gets a column for each pixel across. A page with no natural size
  then renders four times over in each direction (`cells::OVERSAMPLE`, `Output::rendering`), within
  `MAX_PIXELS` and `MAX_AREA`, since a backend's picture is point-sampled at so small a scale.
- **From pixels to cells** (`cells::lines`). Each sample is the box of pixels it covers, averaged,
  which is any frame into any cells. A box under half opaque is no colour, as the terminal's
  background is unknown. A half-block cell writes `▀` for its two colours, a space when they are the
  same, and `▄` when only its bottom has one. A cell of ink picks a character by coverage: over a
  dark background, its brightest channel, in the colour at that brightness; over a light one, one
  less its darkest channel, in what is left of the colour. Mixed by how much of the cell the
  character covers, each comes back to about the colour it started from. Colours are written only
  when they change, and every line ends with them put back.
- **The background** matters only to ink: `ascii`, and `blocks` without colours (`Style::inks`).
  `ask_light` sends OSC 11 from xterm's control sequences, followed by the device attributes query
  as the cell size's question is, and goes by its answer's luminance. Half-blocks colour the whole
  cell, so they ask nothing.
- **Printing** (`print_row`) writes a line of text for each row of cells, as tmux's placeholder rows
  are written (`lines_of_cells`).
- **The pager.** `Sent` keeps a page's text (`Sent::text`) rather than an id the terminal knows, and
  `make_room` counts its bytes. `place` writes it where it would place an image, and `scroll` is a
  row into it. Nothing is kept in the terminal, so temporary files, `tmux::Watch`, `sweep.rs` and
  passthrough don't come into it: `Output::wrap` is `Wrap::None` even inside tmux, for the clipboard's
  question too, as the pane may not pass it.
- **Redraws write what changed.** A key usually changes little, and a full window of colours is
  hundreds of kilobytes. `place` builds each row in `text_rows`, and writes only those that differ
  from `Pager::on_glass`, which is cleared whenever something else may have written to them (the
  keys' help, `r`, a new window size). A row is erased in the same breath as it is written, not all
  rows first: synchronized output hides that where a terminal has it, and elsewhere a terminal that
  paints midway shows the screen tearing rather than going blank.
- **Limits.** `cells::MAX_CELLS` (4 million) bounds a page's text; a cell takes 39 bytes at most.

## The icon in `--help` (`icon.rs`)

The help has to work in any terminal and through any pipe, and the icon is a decoration, so it may
cost the help nothing:

- **Nothing is asked of the terminal.** Stdout must be a terminal, and `detect::env_says_kitty`
  must say so from the environment; inside tmux, `#{client_termname}` and `allow-passthrough` say.
  The query pages get would mean waiting up to `QUERY_TIMEOUT` on a terminal that never answers,
  and showing the query on one that prints what it doesn't know, for every `--help` there. So
  WezTerm, known only by its answer, gets no icon.
- **The lines go first.** They are written, so any scrolling is done; the cursor goes back up, the
  icon is drawn, and the cursor comes back for the rest. Directly it is shown with `C=1`; inside
  tmux it is a virtual placement and placeholder cells, written over the blanks to the right of the
  lines, which tmux keeps along with them.
- **Its size.** Its right edge is at `HELP_WIDTH`, where the text ends, or at the window's edge. It
  covers 5 rows, the help's lines down to its usage, or 4 or 3 when that doesn't leave 2 columns
  free beside the longest of them; below that, none. The PNG is square and the columns are rounded
  from the cell's shape, so it is at most half a column off square, at the terminal's stretching.
- **One image inside tmux.** `sweep.rs` deletes what it recorded once no pane holds it, but that
  reads every recorded pane, too much for `--help`. The icon has a fixed id instead (`ID_INDEX`):
  sending it again replaces it, so the terminal keeps one, recorded nowhere. Outside tmux it has no
  id, as a printed page has none, and goes when its lines do.

## Zoom and the grid (`fit.rs`, `pager.rs`)

The zoom (`fit::Zoom`) is a number of pages to a row, or the width. At N to a row, the page at
the start of the reader's row is fitted into the window's width shared N ways, gaps of 2 columns
between, and the cells it covers are the place every page on screen is fitted into, centred. As
many rows of those places as fit go one under another, a row between them. So pages never shrink
to make room for a row, and in a document of one page size every page renders at one scale, which
keeps what was sent usable as the reader moves on a row at a time. The same page in a place of
another size is another render (`View` has the place's size).

`Zoom::Auto` is two to a row when there are two pages and `fit::two_up_fits` says each keeps 80%
of its size alone, otherwise one, decided at every draw until a key zooms. `--per-row` sets it
(`--zoom`, its old name, through `OptionSpec::alias`, which `Parsed` records to warn of), and the
pager's `-` and `+`, and `,` and `.` (`Nav::per_row_key`, which takes a count), step it from what the
last draw showed. Zooming out stops at
`MAX_PER_ROW` (8), or before a page would be under `MIN_PAGE_COLS` (8) columns, however few pages
there are: N to a row is a size, so one page at four to a row is a quarter of the width, and a row
with fewer pages than that, when it is the only row, is centred. A screen holds at most
`MAX_ON_SCREEN` (48) pages, which bounds the rows of a strip of short pages.

A page whose size is natural (`Source::natural`: an image's, in pixels) is fitted at a scale of 1
at most, so a small picture keeps its size; `Fit::Width` still enlarges it. Its place in the row
is computed without that bound, since the place is shared by the pages after it. A page laid out
for a room (`Source::largest_scale`, a Markdown or HTML page) is fitted at the scale that makes it
as tall as that room at most, the same way ([The room a document is laid out
for](#the-room-a-document-is-laid-out-for)).

A screen starts at a multiple of the pages to a row (so two to a row pair pages the way a book's
spreads do), or higher up near the end, so the last row stays at the bottom. Either way the
reader's page, which is where zooming and typed pages anchor, is on screen; a property test
checks it over any keys and draws.

A list's tiles (`fit::tiles`) take a zoom of their own as well: `Zoom::Tiles(w)`, from
`--tile-width`, is as many tiles to a row as fit at `w` columns or more (`fit::tiles_per_row`: the
most `n`, up to `max_per_row`, with `per_row_cols(cols, n) >= w`), worked out again at every draw.
`view` works out two zooms, a file's from `--per-row` and a list's from `--per-row` and
`--tile-width` (`tiles_given`), and hands the top level the one it needs. In a list, a zoom key sets a
count (`Zoom::PerRow`) and marks it (`Nav::retile`); the next draw keeps the width it drew
(`Nav::keep_tiles`, `Zoom::tiles`, 8 columns at the least), so a resize keeps the size. A test checks
that the width kept gives back the count, for every window
([ADR-0045](adr/0045-a-lists-tiles-as-a-width-and-the-count-from-it.md)).

Printing (`print_pages`) uses the same `fit::grid`: the pages to a row come from the first page
(so `auto` decides once and every row has as many), and each row is fitted as the pager fits the
reader's row. A page alone in its row is shown with `a=T`, which moves the cursor like text, so a
page taller than the window (at the width) scrolls by. Pages side by side go into a band: as many
newlines as the row is tall, scrolling the screen if need be, then the cursor back up to the
band's top, and each page shown at its column with the cursor left where it is (`C=1`). The band
is never taller than the window, so going back up always reaches it. Inside tmux, each line of a
row is the pages' placeholder cells side by side.

## What is kept in the terminal (`pager.rs`)

The pager works ahead. Two render threads render the pages on screen first, then the next two
screens and the one before. Each page is sent as soon as it is ready, so turning to it is only a
placement. The pages on screen stay up until the next ones are ready, so the screen never goes
blank in between.

The terminal keeps at most 12 pages, and 256 MiB of pixels (`MAX_SENT`, `BUDGET`). When a screen
shows more than 3 pages, the count goes up to the screen and the screens worked on around it:
with 12, the pages of the screens ahead pushed each other out as they arrived, and turning to
them rendered them again. Rendering ahead stops at the first page that wouldn't fit, and the
least recently shown pages not on screen are deleted (`a=d,d=I`) to make room. A page sent again
with another tint, a search's matches, takes the place of the one before it, which is deleted once
the new one is placed ([Searching a file's text](#searching-a-files-text-searchrs-pagerrs)). The byte budget matters. kitty keeps 320 MiB of images per
screen (the protocol's example quota), and past it, it deletes nearly every image without a
placement at once, not just the oldest. The budget leaves 64 MiB of that, a page of the largest
size, for what the pager doesn't count: inside tmux, other panes' images are on the same screen
([ADR-0029](adr/0029-the-pager-keeps-256-mib-of-pages-in-the-terminal.md) has the quota measured
to the image, and why 256). Measured in a hidden kitty with raw images:

| Images sent | What kitty kept |
|---|---|
| 13 × 24.6 MB (319 MB) | all 13 |
| 14 × 24.6 MB (344 MB) | 1 (3 when two had placements: those survive) |
| 30 × 12.1 MB (364 MB) | 3 |

At 12 pages and no byte budget, fit-width pages on a 5K window (about 64 MB each) went past the
quota: kitty dropped 8 of the 12 pages the pager kept, and turning back showed them black.

When kitty drops a page anyway (another program's images, a terminal with a smaller quota),
placements tell. They ask for errors (`q=1`; every other code says `q=2`, no answers), and kitty
answers a placement of an image it doesn't have with `ESC _ G i=<id>,p=<p>;ENOENT:… ESC \`.
`keys.rs` turns that into `Key::Missing`, and the pager forgets the page, renders and sends it
again, and halves its budget, at most 8 times (`MAX_RESENDS`; `r` still sends everything again).
kitty takes a temporary file before it reads the next escape code, so a placement right after
one never gets this answer by mistake.

What the pager deletes, kitty frees, and so are pictures printed at the cursor, PNG or raw, once
they leave the scrollback. Inside tmux, a printed page has to outlive `clv`, its placeholder
cells being tmux's text, and nothing tells kitty when tmux lets go of them, so kitty keeps it
until its quota pushes it out: about 400 MB of GPU memory a window, through `clear-history` and
the tmux server's exit alike. `sweep.rs` deletes them instead: each page printed inside tmux is
recorded in the server's `@clv-printed` option (`%pane:id`, the newest 2048), and every run
inside tmux, before it draws, reads each recorded pane (`capture-pane -e` of its history and
screen, and with `-a` the screen saved behind a full-screen program) and deletes the images
whose cells are gone, or whose pane is. A pane it can't read, or one holding more than 32 MiB,
keeps its records. The deletes go through the running pane, to the terminals showing it then.
[ADR-0001](adr/0001-delete-pages-printed-inside-tmux-once-no-pane-holds-them.md) has
the measurements and the alternatives.

The clipboard's answers are read the same way: whether the terminal speaks its protocol (a CSI
sequence), and how a write went (an OSC sequence, `ESC ] 5522 ; … ESC \`, or ended by BEL), for
the copy under way ([Copying to the clipboard](#copying-to-the-clipboard-cliprs)). Any other
answer is dropped, OSC ones included. An answer must never be read as keys: its `ESC` would be the Esc
key, which quits, and its letters keys. One cut off between reads waits for the rest, up to 512
bytes and 1 s, and is dropped whole if the rest doesn't come. So does any escape sequence cut off
past its `ESC`, a late cell size or a key over SSH alike. A rest that comes later than that is
read as keys: no wait could tell it from typing, and terminals send each reply in one write. Only
an `ESC` alone, with nothing after it for 50 ms, is the Esc key. An `ESC` and a printable character
read together, or within those 50 ms, are `Key::Alt` and that character, as a terminal that sends
Alt or Option as `ESC` writes them: never Esc and then the key. But for `[` and `O`, which start a
sequence, and `_` and `]`, which start an answer: alone they wait for its rest as one cut off does,
and are dropped after that second, so `Alt-]` and `Alt-_` do nothing; with another key right after
them that makes them no answer, they are Esc, that character and the key, as before. A byte
from 1 to 26 is `Key::Ctrl` and its letter, apart from the ones that are Enter, Backspace, Tab and
Ctrl-C. At the end, the pager waits up to 100 ms after its last placements,
so no late answer lands on the shell's command line.

## What tmux loses, and how the pager notices

tmux delivers what goes through passthrough once, to the terminals showing the pane at that
moment, and never again: it redraws its own text, not images. The pager asks tmux about the pane
150 ms after it writes, and every second anyway, in one command:

```sh
tmux display-message -p -t "$TMUX_PANE" '#{window_id}|#{window_zoomed_flag}|#{pane_active}' \; \
     list-clients -F '#{client_name}|#{client_pid}|#{client_discarded}|#{window_id}'
```

`tmux::Watch` keeps, for every client seen showing the pane, how many images had been sent when it
last did. The pager acts on what changed:

| What tmux says | What happened | What the pager does |
|---|---|---|
| No client shows the pane (another window, or zoomed on another pane) | With `allow-passthrough on`, tmux throws passthrough away | Sends nothing until the pane shows; removes waiting files without giving files up |
| A client shows it again after images went out without it | It missed them | Sends everything again |
| A client it hasn't seen (new, or attached again: the terminal clears the alternate screen's images when tmux returns to it) | It has none of the images | Sends everything again |
| More than one client shows it | Each gets every escape code, and the first to read a file deletes it | No more files; pages go as PNGs |
| A client's `#{client_discarded}` rose | tmux threw output away because the terminal fell behind | Sends everything again, at most 8 times |

A client is its `client_name` and `client_pid`, so attaching again from the same tty is a new
client. Temporary files start only inside a tmux that reports exactly one client showing the
pane.

## Copying to the clipboard (`clip.rs`)

`c` copies the page the reader is on (`Nav::at`), or the tile chosen, as a picture. Where it goes
is [ADR-0009](adr/0009-copy-a-page-through-the-terminals-clipboard-protocol-else-the-systems.md):
the terminal's own clipboard through kitty's clipboard protocol (OSC 5522) when the terminal
speaks it, otherwise the system's (arboard) when the terminal is on this machine, otherwise none.
The first `c` asks with DECRQM for mode 5522 (wrapped for tmux); an answer of 0 or 4, or none in
a second, is no. The pager never waits for any of it:

- **The render.** A copy is a `Request` of its own (its own tag) on the level's pool, at the
  page's own pixels for a picture and twice its unit otherwise, within `MAX_PIXELS` and
  `MAX_AREA`. It goes first in every `set_queue` while it is wanted, as the pool's contract asks,
  and its result is taken out of `try_recv` before the pages'. Leaving the level while it renders
  stops it, and says so.
- **The PNG** is made on a thread of its own (the pager's PNG effort: fast on this machine, small
  over SSH); a PNG over 64 MiB, what the protocol has every terminal take, isn't sent.
- **The write**: a packet to start, a packet for each 4096 bytes of the PNG (the protocol's most,
  before base64), a packet to end, each its own escape code and, inside tmux, its own passthrough
  sequence. They go 128 KiB a round of the pager's loop, which reads keys between rounds without
  waiting, and stops while tmux hides the pane. The write carries an id (`clv-<n>`) that the
  terminal echoes: its `status=DONE` says "copied", an error says why not, and an answer to an
  older write or to someone else's is dropped. Without an answer for five seconds (inside tmux,
  the answer goes to the pane tmux shows), the status line says so; a late one is still said.
  When tmux reports output thrown away during a write, the copy is said to be lost.
- **The system's clipboard** has a thread of its own for the pager's run, which opens it on the
  first copy and keeps it: on X11, a picture is on the clipboard only while the program that put
  it there is there to hand it over. At the end, once the terminal is put back, the pager waits up
  to half a second for the thread to let it go.

- **Text** (`Copier::start_text`, a link's address or a file's path, at most 4 KiB) goes the same way, as
  `text/plain` (`Write::text`), with no render and no PNG. Where the terminal doesn't speak the
  protocol, it goes to the system's clipboard on this machine, which answers; and over SSH, or
  where that fails, through OSC 52 (`osc52`: `OSC 52 ; c ; base64 ST`, in tmux's passthrough like
  the rest), which nothing answers, so the status line says it was sent and no more.
- **A file's path** (`Pager::copy_path`) starts as the path that the file was opened by
  (`path::opened_by`): `OnDisk::opened`, or for a file with no file of its own, `Elsewhere::opened`.
  `OnDisk::of` keeps that path with why there is no file, since an archive's file has its path only
  in its `Input`. A tile's folder gives `Container::path`. `path::copied` makes the path absolute
  from `$PWD` where `$PWD` is the working directory, as `pwd` does, since `std::env::current_dir`
  follows every link. It keeps each link, and takes out a `..` only where the path then leads to the
  same file ([ADR-0059](adr/0059-a-path-is-copied-as-the-reader-named-it.md)). Where the path isn't
  on disk, the nearest of its parents that is there is the archive, if that parent is a regular
  file: `photos.zip:/2024/beach.jpg`. `source::real` refuses a path under `/dev` or `/proc`, so a
  tar read through `/dev/stdin` gives no path. Nothing that `printable` would change is copied.
- **The key that copies it again** (`Copying::again`, a `Command`) is the one the status line names
  when tmux drops part of a copy (`Copier::lost`), from the keymap on screen.

Quitting while an answer is due (the question, or a write's end) waits up to a second for it, so
it doesn't land on the shell's command line.

## Opening in another app (`launch.rs`)

`o` hands the file whose pages are shown to the platform's opener
([ADR-0034](adr/0034-open-a-file-through-the-platforms-opener-by-its-real-path.md)). The viewer
names no format for it, nor any backend:

- **Where the file is.** `Opener::file` asks `Input::on_disk` before the input is consumed: the
  real path (`source::real`, `std::fs::canonicalize`) of a regular file of its own (`Rest::File`),
  or why there is none (held in an archive, a pipe or a device, given or resolved under `/dev` or
  `/proc`). With it, `source::named_as` says whether that path's extension is one of the
  `Format::names` of the backend that opened it, in any case, or why not in the backend's words
  (`Backend::shows`). Both are kept as the `OnDisk` of `Pages` and `Item::Later`, and `Level::on_disk`
  carries them through a tile gone into (`GoingInto`) and a document laid out again
  (`Pager::replace`), each of which makes its `Pages` anew. `Format::names` is a format's
  `extensions` unless it says others (`Format::named_by`): a PDF, known by how it starts, has
  `pdf`; a file compressed alone, `gz`, `bz2` and `xz`. In a list, a tile's folder is
  `Container::on_disk`: a directory's real path (`dir.rs`), and for an archive or a folder in one,
  by default, why it has none.
- **The launchers.** `launch::LAUNCHERS` lists them as `source::BACKENDS` lists backends, the first
  that applies used: `Open` (macOS's `open`, `-R` for a folder) and `XdgOpen` (Linux and the BSDs
  with `DISPLAY` or `WAYLAND_DISPLAY`, always through `setsid`: without it on `PATH` its command is
  refused, since an app for the terminal could write to `clv`'s through `/dev/tty`). Each decides from a
  `Here` it is given (the OS, the desktop session, `PATH`), finds its program on `PATH` itself, in
  absolute directories, builds its `Command` with the path as one argument, and puts its exit
  status in words. Every launcher is built on every platform, so each is tested anywhere.
- **The launches** (`launch::Launches`, the pager's like its `Copier`): refused when the terminal
  isn't `local`, or with 4 under way. The opener's stdin, stdout and stderr are null; `open` gets a
  process group of its own (`process_group(0)`), while `setsid` is left out of one, since as a
  group's leader it forks and its exit status is lost. A thread,
  started before the opener so that one is always there to wait for it, waits for it as long as it
  runs. The pager polls `Launches::on` each time round its loop (every 50 ms while one is waited
  for): `opened`, the launcher's words for its failure, or after 5 s (`SAID_WAIT`) that it was
  handed over; after that, only a failure is said.
- **A web address** (`Launches::start_address`) is launched as a file is, its text the opener's
  one argument in place of a path: the viewer has checked it starts with `http`, `https` or
  `mailto`, so it is never taken for an option. Where nothing may be launched it gives back why
  (`Refused`), for the pager to copy the address instead.

## Searching a file's text (`search.rs`, `pager.rs`)

`/` in a file's pages searches its text
([Spec-0006](specs/0006-search-a-pdfs-text.md)). The work is split along the layers: a backend
gives its text and says where a part of it is on its pages, and the viewer folds case, matches,
counts and moves, the same for every backend with text.

**The contract.** `Source::texts` gives a `Texts`, asked for when a search starts and dropped when
it ends, which ends its work without waiting for it. The text comes in chunks, in the document's
order, each whatever the backend's text comes in, and a match never runs from one onto the next.
`chunks_on(page)` says which chunks have text on a page, first to last: a PDF's page is its own
chunk, and two pages share a chunk that runs from one onto the other (a paragraph across a page
break), so a page is searched whole whatever its text comes in. The work keeps `Pool`'s contract:
`set_queue` replaces what is wanted, the most urgent first, each a `Want`: a chunk's text
(`Want::Text`), or where the characters `from..to` of a chunk are on the pages (`Want::Rects`);
`try_recv` never blocks and gives a `Got`: the text, or the rectangles, one for each line, each
with its page, in the page's unit from its top left, as `Source::size` measures it; or why not, in
words for the reader. A chunk's text is the text as it should be searched: what a line's end, a
hyphen there or a ligature becomes is the backend's to decide.

**What the viewer keeps** (`Search`). Each chunk's text is folded once (`Folded`): a character at
a time to lower case (a final sigma to a sigma, so that folding a letter at a time loses nothing a
whole word's lower case had), each run of whitespace made one space. With it, a map from the folded
text back to the original's characters, one entry (a byte of the folded text, a character of the
original) wherever the two stop running one for one, so that a page of ordinary prose has one entry:
the source is asked for rectangles by the original's characters. At most 1 MiB a chunk
(`MAX_CHUNK`), 64 MiB in all, maps included (`MAX_TEXT`: what each holds, shrunk to what it came
to, so a megabyte of whitespace costs the one space it folds to), and 100,000 chunks (`MAX_CHUNKS`); past
them the chunk, or the rest, is left unread, and the status line says so: of a text in more
chunks, the first 100,000 are read as any are, and the pages past them counted as unread. With
`--pages`, only the chunks of the pages given are read.

**Matching** is `str::match_indices` on the folded text with the query folded the same way: left
to right, never overlapping, about a millisecond a megabyte. No key waits on it: a key, and each
pass of the pager's loop after it (`Nav::search_on`, every `POLL` while `Search::busy`), folds at
most 4 MiB of new text and matches at most 4 MiB (`SLICE`), and the status line's count ends in `…`
until both are done. A query the last one starts (a character typed) can only match in the chunks
the last one matched in, so only those are matched again; anything else matches every chunk again.
At most 10,000 matches are kept (`MAX_MATCHES`), the first in the document's order however the
chunks arrive, and counted as `10000+`; past that, a longer query matches every chunk again, since
the chunks whose matches weren't kept are no longer known.

**Where the reader is.** The match the reader is on is a chunk and a place in it, never a number
among the matches, so text read later leaves it theirs and only its number changes. `Enter` goes to
the first match at or after the top of the screen, round to the first of all;
with none known yet, the view goes the same way once one is, by what is known then, once. `n` and `N` (or `p`, the same step back) go from the match the reader
is on while it is on screen, and otherwise from the top of the screen. The screen's top is the
first chunk on its first page; the matches of a chunk that page shares with the page before are
before the top when their rectangles are all on that page, so that `Enter` on the second page of
a paragraph across the break goes to a match in its tail, and the step waits for those rectangles
as below. On a page taller than the window (`Screen::visible`, the part
of it the pager shows, from `Nav::part_shown`), the top of that part: a match is on screen there
when some of it is in that part, and before the screen's top when it ends above it
(`Search::on_screen`, `Search::above`), by the match's rectangles. A place not known yet is never
taken for on screen, nor for above it: a step from the top of the screen (`Search::land`: `Enter`'s,
which never knows, no rectangle being asked for while the query is typed; `n`, `N` or `p` with the
reader's match off screen) that can't tell yet where that top falls among the page's matches waits
(`Search::deferred`), and goes when it can, by the part of the page that was shown when the key was
pressed. Until then no match is gone to, so the view is scrolled once. What it waits for is asked
for in order, 256 matches at a time past those known to end above (`MAX_PROBED`), apart from what
is tinted, so the choice is the same however many matches the page has. A key meanwhile drops it,
unless it is a step the same way, which goes on with it. A match a key
has just gone to is where the next key goes on from, on screen yet or not (`Search::going`, which
`Search::heard` hands to the next key as `stepping`): keys read together, or faster than the
match's place is known, follow one another as keys read apart do. The view
goes to the page of the match's first rectangle, if known, and otherwise to the page its chunk
starts on; the match's rectangles are asked for then, and when
they arrive (`Polled::go`), a page that scrolls is scrolled so that the match is a third of the way
down the screen, unless it was wholly on screen already or a key was pressed since.

**What is asked of the source** (`Search::queue`): where the matches on the screen's pages and
the pages rendered around them are,
the reader's first, at most 256 of them (`MAX_PLACED`), and those a step is waiting for, and none
while the query is typed; then the chunks still
unread, outward from the one the top of the screen starts with. The queue is set again only when
that changes (the reader moved, the matches or the one the reader is on changed), not as chunks
arrive: a `Texts` gives a thing once while it stays listed. What changed is told by the ranges
asked for (`Queued`), not by the matches they are of: another query's match may start where the
last one's did, and its range is another. For the same reason the rectangles given for a range
are kept for as long as the range is asked for, whatever became of the match that asked: when the
matches change, the ranges wanted are made again from them, and one asked for before keeps what
came for it (a query taken back and typed again asks for the same ranges, which the source won't
give twice).

A match is judged by all its rectangles against the part of the screen's top page shown
(`Placed::shares`, each rectangle's top and bottom as shares of its page's height): before the top
of the screen when every one is on an earlier page or ends above that part (`Placed::before`), on
screen when one is on a page shown and, on the top page, within that part (`Placed::shown`). So a
match that runs from the bottom of one page onto the top of the next, scrolled past, is neither.

**A document laid out again** (`Pager::replace`) keeps its search: the level is replaced whole,
and the search is taken from the old one (`Nav::take_search`, with whether the reader's match is on
screen) and handed the new source's `Texts` (`Search::relaid`). While the new text comes in as many
chunks, and the source says it was read from the same (`Texts::fingerprint`: a Word or Markdown
document's is a hash of the bytes read to open it or lay it out again, `fingerprint_of`; a PDF's is `None`,
never laid out again), it is taken for the same text: the chunks read, the matches and the one the
reader is on are kept, every rectangle is dropped and asked for again of the new layout, and the
old `Texts` goes with what was still asked of it; the view goes back to the reader's match once its
place is known if it was on screen, and a step that was waiting to know where the top of a tall
page fell (`Search::deferred`) is taken again from the top of the screen in the new layout
(`Search::relanding`). Otherwise (the file changed on disk, in as many paragraphs or not) the
search starts over, the query and whether it is typed kept, and an `Enter` that was waiting goes
once a match is found.

**What a source gives is checked** (`Search::read`, `Search::place`): a chunk one still wanted,
its text within `MAX_CHUNK`; a rectangle on a page of the document, finite, clipped to the page,
at most 64 for a match. What fails costs that chunk or that rectangle.

**The tint.** The matches on a page are tinted into its pixels
([ADR-0028](adr/0028-matches-tinted-into-the-pages-pixels.md)). `Search::retint` makes each
page's `Tint` for the pages on screen and those rendered around them (`Screen::near`): the
rectangles of its matches, the reader's marked, with a key that is a hash of them. It makes one
only once every rectangle asked for the page's chunks has come; until then `Search::tint` gives
the last one and says it isn't settled, and none while the query is typed. In the pager, a page
in the terminal carries the key it was sent with (`Sent::tint`, 0 for none), and `Pager::draw`
takes a page as there only with the key of now, or with any while the tint isn't settled;
otherwise it asks the pool for the page again, like one never sent. A render under way for the
page carries on, and its frame takes the tint the search gives the page when it arrives, not the
one of the draw that asked for it: a key read in the same pass may have moved the reader's match
since. If the terminal already holds the page with that tint, the frame isn't sent. `Pager::receive`
copies the frame's pixels, tints them (`search::tint`: each pixel under a mark once, between a
colour multiplied in and one screened on, by its luma), and only then encodes them, writes them
to a temporary file or makes text cells of them. The page as it was sent before stays in the
terminal, and on screen, until `Pager::place` has placed the one with the tint of now (`shown`;
until that one has come, the last sent), and is deleted then (`outdated`). Only a copy placed on
screen is kept that way: one nobody sees (off screen, or with the keys up in the pages' place, or
while the screen before stays up) is deleted as its replacement is sent (`unseen`). The two copies
of a page on screen count against `BUDGET` for as long as both are held, with every other page on
screen, since nothing makes room among those: `Pager::draw` asks for a page again beside its old
copy only if it fits beside all the screen holds (`replacing`, `Replace::Beside`). One that
doesn't waits (`Replace::Wait`) while what is on its way out would leave the room: the old copy of
a page asked for again before it in this draw, or of one whose new copy is here and not yet
placed. Nothing is asked for it meanwhile, the other pages go on, and the pager draws again when
a placement takes an old copy away. Where nothing on its way out leaves the room, the page's
copies are deleted first (`Replace::Instead`, `superseded`) and it is asked for as a page never
sent: its place is empty until it arrives, rather than showing matches that are no longer the
search's ([ADR-0028](adr/0028-matches-tinted-into-the-pages-pixels.md)). So a page never waits
for room nothing will make. Four pages of 56 MiB side by side leave no room for a fifth image
under 256 MiB: each goes first. A page that left the screen in this draw is never deleted this
way; it is looked at again when it is shown.
So what the terminal holds stays within `MAX_SENT` and `BUDGET`, and a resend for a tint never
counts among `MAX_RESENDS`. A copy (`c`) is a render of its own, taken out of `receive` before
the tint. The pager's loop polls every `POLL` while the source owes a match's rectangles
(`Search::expecting`), so a tint follows its key by a render, not by the loop's idle tick.

**A chunk a source can't give** comes as its reason, in words for the reader (`Got::Text`'s
`Err`): the chunk is left unread, the status line says so from then on, in pages whatever the chunks
(`· page 40 unread`, or `· read 120 of 500 pages` once more than one is): a page is read once
every chunk on it is, and unread if one of them is (`search::Page`), and the reason is its message once, with the
search while it is typed. There is no other channel: a source that reads nothing more (its file
too large, its reading given up) answers each chunk asked with why.

### A PDF's text (`pdfcraft.rs`)

**The queue** (`source/texts.rs`) is the backends' own, as `threads.rs` is their render threads':
a backend's `Texts` hands `set_queue` and `try_recv` to a `texts::Queue`, whose thread takes the
most urgent thing wanted and not yet given and has the backend's `texts::Answer` answer it. The
answers wait under the lock the queue is replaced under (`State::answers`), so one whose request
is no longer listed is dropped with it, waiting or still being read, and never comes out of
`try_recv`; and the thread reads nothing more while 4 MiB of them wait (`MAX_WAITING`), so a
viewer busy writing to a slow terminal holds that and the one being read, not the whole document.
Nothing under that lock goes through a list: what is listed and what was given are sets, and the
next request to read is looked for from where the queue was last given up to (`State::from`), so
a document of tens of thousands of chunks costs the viewer's `try_recv` and `set_queue` no more
than a short one (60,000 empty pages asked, given and taken in 32 ms; with lists, 284 of them in
20 s). Dropping the queue stops its thread and does what the reader last set to be done when the
search ends (`Ending::on_end`), outside the lock and without waiting for the thread.

`Pdf::texts` gives a `PagesText`: a chunk a page, on a `Queue` whose `Answer` (`Reader`) asks a
worker process for each thing; nothing in the viewer's process reads a page's text
([ADR-0027](adr/0027-a-pdfs-text-read-in-a-worker-process-for-its-heap-cap.md)). A spreadsheet's
pages are a PDF's, so `gridcraft.rs`'s `Noted`, which wraps them to carry what gridcraft said,
hands `texts` on to them, by the contract.

**The worker** is `clv --worker pdf-text` (`pdfcraft::TEXT`, in `source::WORKERS`), started by the
first thing asked. It is given the password (`PASSWORD`), then the PDF's bytes (`OPEN`), the copy
the viewer shows, shared with the link's writer thread and written from where they are; it keeps
the document parsed (`PageRenderer`). `READ` answers a page's text as it is searched
(`searched`): the glyphs' text in pdfcraft's reading order, a space where `space_before` says and
between one line and the next (`line_of`), with the character each glyph starts at kept beside
the page's glyphs. `PLACE` answers the rectangles of a range of those characters: the glyphs the
range is in, by a binary search of where they start, their boxes merged along each line
(`PageText::line_rects`), in points from the page's top left. The last page read is kept for the
ranges asked of it next, and read again if another page was read since.

**The caps** are the worker's own (ADR-0027 has the measurements): 5 s of CPU a request
(`OPEN_CPU`, `PAGE_CPU`, three times that on the viewer's clock), a heap of 768 MiB (`MAX_HEAP`:
`MAX_PDF`, 512 MiB, and 256 MiB to work in), 1 MiB of text a page (`MAX_PAGE_TEXT`) and 64
rectangles a range. A worker gone on a page (killed past a cap, or answering what wasn't asked)
costs that page, whose text is answered as unread with why, and the next request starts another,
given the PDF again. Past three gone (`MAX_KILLS`), or 120 s of requests for text (`DOCUMENT`),
every chunk asked is answered as unread at once; rectangles are still answered after the 120 s
by the worker then alive, never after the kills. A PDF over `MAX_PDF`, one pdfcraft can't parse,
or no room for a worker (six alive) leaves all of it unread the same way.

**Ending a search** drops the `PagesText`, and with it its queue, which kills the worker through
the `Kill` the reader set as the search's end once the worker was greeted (`Ending::on_end`), so a
request waiting on the worker ends at once and the pager's thread waits on neither. A worker
being started at that moment is let go of when the reader finds the search ended.

### A document's text (`wordcraft.rs`)

`Paged::texts` gives a `Paragraphs`: a body paragraph a chunk, in `para_paths(StoryRef::Body)`'s
order, tables' cells walked; a page's chunks (`Document::on`) are its body paragraphs, first to
last, as the layout made at open places them (`Placed::Lines`), kept for every kind, so a paragraph
across a page break is on both. A table row over several pages has its cells' paragraphs side by
side on each page and one after another in the text, so a page's range runs from the least
paragraph on it or any page after to the most on it or any page before (`ranges_of`): never
starting or ending before an earlier page's, and taking in the row's paragraphs on its neighbours.
A match's rectangles say which page it is on, for its tint and where the view goes; with
`--pages`, a match in such a row's part on a page not given is still counted (usage says so). Its `texts::Answer` (`wordcraft::Reader`) reads from the layout the
pool renders with: `Document::shared` hands the pool and the search one `Cache` while either holds
it, through a `Weak`, so a search after the first render costs no second layout (some 200 MB for
500 pages), a `/` before it takes the layout the document opened with, or lays the document out, for the pool, and a fresh pool (`Pager::enter`)
still lets go of what the old one held once no search holds it either. A list's tile renders
through its own (`renderer()`) and never searches. No worker process: what a document costs to lay
out is bounded before it is ([ADR-0012](adr/0012-bound-what-markdown-and-html-cost-by-their-marks-and-text.md)),
and a paragraph's text and selection cost little beside that
([ADR-0030](adr/0030-a-documents-text-read-from-the-pools-layout-on-a-thread.md)).

A chunk's text is the paragraph's `text` read piece by piece (`pieces`): an inline object (`OBJ`)
as its `plain_text()`, but a field as the page shows it, asked in the order wordcraft's layout asks
(`object_text`): its code in braces if it is shown as code, a legacy drop-down's entry, then
`fields::field_text_on`. One the page doesn't show as text (a legacy check box, an `EQ \o`
overstrike) or that the layout computes (from where it lands, `PAGE`, `NUMPAGES`, `SECTION`; or
from what it was given, when it saved nothing) is left out as U+FFFC (`LEFT_OUT`), mapped to the
field's bytes as any object, so the search never finds text the page doesn't show, nor a match
across the field; a soft hyphen as nothing and a non-breaking one as
`-`, so a word reads as typed; a column break as a space. A paragraph past 1 MiB of it
(`MAX_PARAGRAPH`) is answered as unread, with its first page. A range's rectangles are wordcraft's
selection of it (`DocLayout::selection_rects`): the range's characters mapped back to bytes of the
paragraph's `text` (`bytes_of`, the whole object for a character of its text), the selection a
rectangle a line, or a visual piece of a bidirectional one, on each page it runs over, the hyphen
drawn at a line's end inside the first, at most 64 (`MAX_LINES`). Its `page_hint` matters only for
headers, footers and notes: a body paragraph's pieces come from the layout's index of every page.

### A presentation's text (`deckcraft.rs`)

`Slides::texts` gives a `SlidesText`: a chunk a slide, on a `Queue` whose `Answer` (`Reader`) asks
the presentations' `Service` for each thing, so the search takes turns with the slides' renders
for the one worker ([ADR-0047](adr/0047-presentations-drawn-by-deckcraft-in-a-worker-process.md)).
A slide's text is a `TEXT`: the worker places the slide (`deckcraft_render::place_slide_with`, with
the date its pages are drawn with) and answers what the slide shows of its paragraphs, each
`PlacedText`'s in the order they were placed (`TEXT_READ`, `text_of`). The worker takes each
line of a paragraph as deckcraft laid it out (`LineInfo`), and maps the bounds of its characters
onto the slide by the `PlacedText`'s transform (`mapped`). `mapped` cuts the quadrilateral that
the transform makes of a line to the slide's edges (`clipped`, Sutherland and Hodgman's cut), and
takes the bounds of what is left. So a turned line past a corner of the slide is off it, though
its own bounds meet the slide. A line that meets the slide is read whole, and a line wholly off
it is left out, since no page shows it. The lines on the slide, one
after another, make a piece of the paragraph, a line of the slide's text each (`Line`). A
paragraph's characters are counted as deckcraft counts them, a line break within it one. The
worker keeps the slide it placed last, with where each piece starts in its paragraph and in the
text (`Held::placed`), since a search asks for a slide's text and then for its matches. A range's
rectangles are a `RECTS`: for each piece that it runs over, the spans of its characters on each
line of the piece (`LineInfo::spans`, `boxes`). `lines_of` finds a paragraph's lines through
`TextLayout::para_lines`, and the first that a range reaches by a binary search, so a range costs
the lines it runs over. The box that deckcraft's `selection_rects` adds for a selection across a
paragraph's end is never made. Each rectangle is mapped onto the slide, its bounds taken square
to the slide and cut to it, at most 64 (`MAX_RECTS`, `rects_of`). Text that a WordArt warp bends
is the exception (`bent`). deckcraft maps its glyphs through the warp in its renderer alone, from
their outlines, so no line's spans say where its characters are drawn. The worker asks
`deckcraft_render::text_warp` whether the renderer bends a text, through a shape that has the
text's own body properties: a warp that a placeholder inherits isn't seen. For such a text, a
match and a link are one box, the text's box grown on each side by its tallest line, which held
every letter of seven presets in the tests. The text is on the slide or off it whole, as that box
is. A slide's text past 1 MiB
(`MAX_SLIDE_TEXT`) is refused. A worker
killed on a slide's text costs that chunk, said in the words of `said`'s `For::Read`, and counts
against the presentation as a render's does. The worker places 810 KB of text in mixed scripts in
11 s, from a file of 26 KB that it reads in 3 ms, so the CPU cap is what bounds a slide's text.

With steps as pages, a chunk is a page, and `TEXT`, `RECTS` and `LINKS` take the page's step
(`AT_REST` for none). The slide is placed once, and `Laid` keeps it at the step asked last. A
`PlacedText` names no shape, so the worker pairs each with its shape by a walk of its own
(`walked`): `place_slide_with`'s order and conditions, the master's shapes but placeholders, then
the layout's, then the slide's, depth first, no hidden shape, none past 32 groups deep, a table's
cells with text one each, no text of a chart or of ink, and no empty text. `paired` checks the walk
against the placement: as many texts, and each with as many paragraphs. When they don't agree, the
slide's pages at a step answer no text and no links, and say why. The page at rest is as before.
At a step (`at_step`), the master's and the layout's texts and actions are as placed: the renderer
draws them without states (`backdrop`), since their ids may be the slide's shapes'. A slide's text
is drawn only where its shape and every group above it are visible and not fully transparent, as
the renderer's `shape_at` asks each. Its paragraphs that a build hasn't shown are left out, and the
rest moved by their own offset in the text's space, a WordArt box too. Its shape's state moves it as
the renderer moves a shape: the offset in the parent's space, the scale and the turn around the
shape's centre (`moved`, from the shape's place in its parent, `Owner`). A group's state moves
nothing in it, as at the pin. A text box in a group that the step scales is laid out again at its
size on the slide, its type in points, as the renderer sets it (`relaid`: `text_space` and
`text_transform` written as coefficients, deckcraft's `shape_geometry` and `deckcraft_text::layout`
over the placed body, whose fields already hold what they show); a table's cell is left as placed.
A known limit: such a text with a PowerPoint 3-D rotation (`camera_turn`) is laid out again without
that turn, so its lines may break otherwise than drawn.
`paired` checks the count of shapes' actions too, and pairs them with their shapes in their order,
not by id; at a step an action is its shape's own box as the step places it (`Acted`). Each `Drawn`
holds the moved transform, and the lines laid out again if any, so `text_of`, `boxes` and
`links_of` read, tint and link what the page draws.
`the_texts_of_a_slide_are_paired_with_their_shapes` checks the walk at the pin.

## Following a file's links (`hints.rs`, `link.rs`, `pager.rs`)

`f` in a file's pages labels the links on screen, and a label typed follows its link
([Spec-0011](specs/0011-follow-a-documents-links.md)). As with a search, the work is split along
the layers: a backend says where each page's links are and where they lead, and the viewer
labels them, checks where they lead and goes there, the same for every backend with links.

**The contract.** `Source::links` gives a `Links`, asked for the first time the reader presses `f`
in a file and kept with its level (`Level::links`); dropped, its work ends without being waited
for. It keeps `Pool`'s contract: `set_queue` replaces what is wanted, each an `Ask`: a page's
links (`Ask::Page`), or where the place a name names is (`Ask::Name`, a link's `#fragment` once the
file it names is open); `try_recv` never blocks and gives a `Told`. A page's links come as `Link`s,
at most 1,024 (`MAX_LINKS`), with how many more the page has (`more`): each its page, its
rectangles in the page's unit from its top left (one a line, at most 64, `MAX_LINK_RECTS`), its
address as the document writes it, for the reader to copy, and a `Target`: a place in the document
(`Place`, a page and how far down it), another file (`File`, its path as written, with a fragment
or a page), a web address (`Web`), or anything else (`Other`), never followed, which carries what
the reader is told of it, whole, in the backend's words. A backend says what the document says:
nothing is resolved against the file system, checked or opened there.

**The queue** is the one a backend's `Texts` keeps (`source/texts.rs`), generic over what it gives
(`Queue<G: Reply>`): a `Reply` says what it answers (`asked`) and what it weighs while it waits
(`weight`), and the answers waiting are held to 4 MiB (`MAX_WAITING`) whatever they are. A
backend lends it a closure (`Queue::serve`).

**What a source gives is checked** (`link::checked`) as it is taken: a page's links past 1,024
are left out and counted; a link on another page, or with no rectangle left once each is clipped
to its page (one that isn't finite, is empty or lies outside is dropped), is left out; a place on
a page the document hasn't, and a path, an address or a name past its limit (4 KiB, `MAX_ADDRESS`;
256 bytes, `MAX_NAME`), becomes an `Other` that says so.

**The labels** (`Hints`, in `Nav`, with no IO). `f` gives `Step::Hints`, and the pager asks the
source for the links of the pages on screen (`Pager::start_hints`), then takes what comes on each
pass (`Pager::links_on`), the loop waking every 10 ms meanwhile. Once every page has answered or
failed, and the pages are on screen, or 2 s have passed (`hints::WAIT`), the labels are made, once
(`Hints::settle`): for each link, the first of its rectangles, down then across, at least partly
in the part of its page on screen, clipped to that part, gives where the label goes (`spot`), a
cell and an offset into it in pixels; they are ordered by the page's place on screen, then by
that place on the page, in the page's unit, and the first 1,000 (`MAX_LABELS`) get the codes
(`codes`: counting through `sadfjklewcmpgh`, as many letters as it takes). Where the pages are on
screen is what `Pager::place` last placed (`Pager::spots`: the page, its cells, how many of its rows
are scrolled off), so a label is where its link is drawn. While `Nav::hints` is set it takes every
key (`Nav::hints_key`): a label's next letter narrows them, one left is `Step::Follow`, and
anything else drops them.

**Drawing them** (`Pager::draw_labels`, in every draw). Directly, one image holds the letters
(`hints::Sheet`): each in a box of its own, drawn from a bitmap font of five pixels by seven
(`GLYPHS`), each pixel enlarged by the whole number that fits the letter, with half a pixel of it
above and below, in the cell's height, once in the labels' ink and under it once paler, for a
letter typed. The box pads the letter: one of its pixels and a pixel more above and below (so the
box is a cell high, or up to a quarter more), half of one at each side; and a last box has no
letter, a strip of which, one of the letter's pixels wide, pads each end of a label
(`Sheet::end`). In a cell 20 pixels high, a letter of 10 by 14 in a box of 12 by 20. The image is
sent as a PNG the first time, made room for as a page is (`make_room`), and a label is placements
of parts of it (`kitty::place_part`: `a=p,q=1,C=1,z=1,i=…,p=…,x=…,y=…,w=…,h=…,X=…,Y=…`): a strip,
each letter's box, a strip, side by side from the link's own corner, at their own size, over the
pages (`z=1`), within the pages' rows. When what is typed changes, every placement goes
(`kitty::hide_all`, `a=d,d=i`) and those that still match are placed again. The labels are kept
with the level and the screen they were made for (`Labels`): on any other screen (a resize, a
relayout, the keys in place of the pages) they go, the image deleted, as when the reader drops
them or chooses one. A placement of an image the terminal dropped is answered
(`Key::Missing`): the image is sent again under another id
([ADR-0035](adr/0035-link-labels-as-placements-of-one-image-of-letters.md)). While a page on
screen is still to come (sent again after tmux lost it, or for a terminal that attached), where the
pages are isn't known, and the labels stay for when it is (`Pager::labels_fit`).

Inside tmux and in text cells there are no placements at pixels, and the labels are characters
(`Pager::place`, with the rows it writes). `Hints::runs` gives the cells the labels cover, row by
row: each label from its link's cell on, moved left where it would pass its page's last cell, two
side by side one run, and of two over the same cell the later one's letter. Each run is written at
the end of its row's line: the cursor to its first cell, then `cells::label`, capitals dark on
yellow in the colours the terminal has (24-bit, xterm's 256, or reverse video with none), a letter
typed paler. Since a row's line is what `on_glass` compares, a row is written again when its labels
change, and again as it was once they go, and no other row is. Inside tmux a row of a page is
placeholder cells of which only the first names its row and column
([Directly, or inside tmux](#directly-or-inside-tmux)), each of the others taking them from the
cell to its left: a letter written over one would leave the cell after it with nothing to take, so
that cell is written again after the label, naming its row and column outright
(`kitty::placeholder_at`), and the bare cells after it follow from it. tmux keeps the letters in its
grid as it keeps the placeholders, so a terminal that attaches later is drawn both.

**Following.** A `Place` is gone to (`Pager::go_to_place`): the page where it is first among those
paged through, or said not to be among them (`--pages`); `Nav::jump` keeps where the reader was
(a `Jump`: the level, the page and how far down it, and the paragraph at the top of the screen, as
`Source::anchor` gives it), goes to the page, and asks for the place a third of the way down the
screen once the page's rows are known (`Nav::land`). `back` (Backspace), after a kept search,
gives `Step::Return` while `Nav::jumps` holds any, at most 100 (`MAX_JUMPS`): the last is gone back
to and scrolled to as it was (`Pager::jump_back`), by its page while the level is the one it was
made in, since an anchor is found where its paragraph starts and a paragraph may run over several
pages. A document laid out again hands its jumps to the new level (`Pager::replace`), as it does
its search, and there a jump is found by its anchor (`Source::find`), which any layout of the
document knows.

A `File` is checked in the core (`link::local`): its path joined to the directory of the
document's own real path (`Level::on_disk`, so a document with none follows no such link), made
real through `source::real`, which refuses what is given or resolves under `/dev` or `/proc`, and
taken only if `metadata` says a regular file or a directory. `Opener::link` opens it as a list's
tile is opened: a directory as a `Directory` to list, a file with the backend that opens it,
deferred to the openers' threads where its backend defers (`Item::Later`). The pager then goes
into it as `Pager::open` goes into a tile (`Pager::follow_file`), with where the link leads kept
meanwhile (`Pager::arriving`): once the level shows (`Pager::arrive`), a page is gone to at once,
and a `#fragment` is asked of the new file's links (`Ask::Name`, `Level::seeking`) and gone to
when they answer (`Pager::seek_on`); a key meanwhile stops the wait. A document opened this way is
laid out for a list's preview and then again for the window, so the wait is handed to the new
level and asked of its layout (`Pager::replace`). Each such level is one deeper (`Level::depth`,
which a relayout keeps), 16 at the most (`MAX_DEPTH`).

**A source's contents.** A source may say where its contents are listed (`Source::contents`, none
by default): a `Landmark`, what the place is called for the reader (`called`: `Contents`) and its
name, as a link's `#name` names a place, so one only of a source with links. The viewer knows no
more of it, and no format: `Level::new` keeps it with the file's `Nav` (`Nav::contents`; none in a
list, nor one whose name is empty or past `MAX_NAME`), and the `contents` command, `T` by default,
gives `Step::Contents` where there is one, and says there are none where there isn't
(`NO_CONTENTS`). `Pager::go_to_contents` asks the file's links where the name is, as a link's
fragment is asked (`Ask::Name`, `Level::seeking`), with where the reader is (`Pager::here`) kept
meanwhile (`Level::leaving`); `Pager::seek_on` then goes there as a link followed does
(`Nav::jump`), so `back` comes back. Its line in `?` (`commands::CONTENTS_LINE`) is faint without
a place (`Nav::help_rows`), and when a file with one opens the status line says what the
source calls the place and the key bound to the command (`Nav::offer`: `Contents: T`), as a
message that has the whole line for a second (`Nav::notice`, [Settings](#settings)), which a
layout again doesn't say again (`Pager::replace` keeps the notice of the level it replaces).

A `Web` is checked too (`link::web`): at most 4 KiB; no character that `hidden` names (a control
character, any whitespace, a bidirectional mark, a soft hyphen, a zero-width or filler character,
a variation selector, a tag); a scheme of `http` or `https` followed by `//` and a host's first
character (a letter or a digit of any script, a `%`, or an IPv6 address's `[`), or `mailto` with no parameter named `attach…` or `insert…` among what follows its first
`?`, apart at `&`, `;` and `?`, looked for as written and after each of up to 8 percent-decodings
(`LAYERS`), one still encoded past them refused. Then `Launches::start_address` runs the same
opener `o` runs, the address its one argument
([Opening in another app](#opening-in-another-app-launchrs)); where it refuses (the terminal isn't
local, no launcher applies, its program isn't found), the address is copied instead.

`F` copies the chosen link's `address` (`Pager::copy_address`, `Copier::start_text`): a link with
none says where it goes, an `Other` what it is
([Copying to the clipboard](#copying-to-the-clipboard-cliprs)).

### A PDF's links (`pdfcraft.rs`)

`Pdf` keeps the links and the pages (`Linked`) of the `inspect` that opening it already runs:
pdfcraft's link annotations, sorted by page, and each page's `PageInfo`. A link's rectangles are
the boxes of its quadrilaterals, or else of its `/Rect`, taken through `PageInfo::user_to_view` to
the page as shown (cropped, turned, in its `/UserUnit`). A destination in the document becomes a
`Place` through the page it names (`down`): `/XYZ` and `/FitH` by their `top` through
`PageInfo::dest_fraction`, so that on a page turned a quarter `/XYZ` goes by its `left`; `/FitR` by
the top of its rectangle as shown; the rest at the page's top. A URI is a `Web`, as written; a
remote go-to is a `File`, with its named destination or its page, once
`pdfcraft_engine::links::resolve_remote_document_path` (which does no I/O) says its file
specification is a local path; a script, a launch, a change of layers and any other action are
`Other`s. The queue's thread answers a page from what is kept, and a name
(`pdfcraft_render::named_destination`) by reading the file again, which is why the links have a
thread.

### A document's links (`wordcraft.rs`)

A document's links are read from the layout the pool renders with and a search reads
(`Document::shared`), on a queue's thread (`Linker`): no second layout. A page's are those of the
body paragraphs on it (`Document::on`, as a search's chunks), tables' cells included: each
paragraph is cut into the runs that carry a link (`Paragraph::run_ranges`, `CharProps::link`),
runs side by side with the same address one link, and its cross-reference fields that are links
(`spans`). A field is one when its instruction is `REF` or `PAGEREF` with `\h` (`field_link`, a
parser of the backend's own, the instruction held to 1,024 bytes: wordcraft's readings of it are
its app's and its layout's, neither public), unless a run's link is over it already, as a table
of contents' entry has it. A link's rectangles are wordcraft's selection of its bytes on that page
(`DocLayout::selection_rects`), a line each, at most 64.

Where an address leads (`Linker::leads`): `#name` to a `Place`, the bookmark of that name
(`Document::bookmarks`, read once) where the layout puts it (`DocLayout::caret`: its page, and the
top of its line), or an `Other` saying the document has none; what starts with a scheme to a
`Web`, as written; anything else to a `File`, its path and the name after `#` percent-decoded, as
a URL's are, since what reads Markdown writes them so. A name is looked for among the names the
document gives itself, exactly, then in any case, then among Markdown's heading slugs the same
way, as written and then percent-decoded (`Linker::place`); `Ask::Name` is answered the same.

wordcraft's HTML importer makes a bookmark of an `<a>`'s `id` or `name`, and of nothing else, so
the places HTML and Markdown have are written as such anchors before it reads them.
`ids_as_anchors`, a pass over the HTML as the fenced blocks' scanner is (`blocks_drawn`, the same
`Piece`s), writes an `<a id="…"></a>` for every other element with an `id`, before the next text or
picture after its tag (a picture's own before the picture itself): there it joins the paragraph
the element starts, where right after the tag it would make an empty paragraph of its own between
two blocks. `markdown_as_html` holds a heading's events until its end, and writes an anchor at its
start named by the id GitHub gives its text (`slug::slugged`, which the Org backend's headings are
named by too; a line's end within the heading is a
space; what stays is letters and numbers, by the standard library's tests, combining marks, by a
table of Unicode 15.0's `Mn`, `Mc` and `Me` ranges, `MARKS`, since the library has no test for
them, connector punctuation and hyphens), with a private-use character before it (`SLUG`), which keeps a heading's place apart
from the ids a document writes itself, looked for first.

A spreadsheet's `Noted` hands `links` on to the PDF it prints to, as it does `texts`. An Org
document's places are resolved before the documents' backend sees its HTML ([How each opens](#how-each-opens-and-what-it-keeps)):
its `Shown` only makes a link marked as not followed say what it is.

### A presentation's links (`deckcraft.rs`)

`Slides::links` gives a `SlidesLinks`, a queue whose thread asks the presentations' `Service` for a
slide's links (`Deck::links`), as a search asks for a slide's text. The worker answers a `LINKS`
from the slide placed last, or placed now (`Held::placed`), so a search and the links share one
placement. A hyperlink on text is found in the text that the slide shows (`PlacedText::body`):
`linked` walks a paragraph's runs, and runs side by side under equal `Hyperlink`s are one link.
A character under no link between two runs makes them two links. A link's rectangles are the
spans of its characters on each line of its paragraph (`boxes`), as a search's are, so a word that
wraps where it has no break has one on each line. `links_of` doesn't use the boxes that
`place_slide_with` gives for a linked run. deckcraft finds a run's line by the run's first
character, with the line's end counted in, so a run that goes on past a line's last character got
a box of no width. A shape that a click acts on has the box `place_slide_with` gives it, in the
slide's points. `on_slide` cuts each rectangle to the slide, and drops one off it or with a side
that isn't a number. It checks the sides before the cut, since `f64::max` makes a number of a NaN.
`links_of` keeps the contract's limits, the text's links first and then the shapes'. Where a
link leads is decided in the worker (`leads`), since only it holds the slides' ids: a slide, or
the next, the previous, the first and the last, to a `Place` at its top. A URL is a `Web` where it
starts with a scheme, and else a `File`, its path and its name percent-decoded (`addressed`). The
show's own actions, a program and media are an `Other`, in the words the reader sees. With steps
as pages, a page's links are those drawn at its step, and a link to a slide leads to its first page
(`page_links`, `Table::find`). The answer
(`LINKED`, `put_links`) is read back by `Cursor::link`, which refuses a link with no rectangle, a
rectangle that isn't a number, or a string past the contract's limits. `Ask::Name` is answered
with no place, since deckcraft names no place within a slide.

## The terminal's state

The pager runs on the alternate screen, in raw mode, with the cursor hidden and line wrap off.
`Screen` restores all of it when it drops, on return, on an error through `?`, and while a panic
unwinds; nothing else is printed to stderr meanwhile (`QUIET`). The images are deleted before
that, and the temporary files removed after it, so a slow filesystem can't hold the terminal
in raw mode. File names, error messages and warnings are written with their control characters
replaced (`printable`), so a document can't send escape sequences through them.

When it will page, `clv` takes raw mode before it asks the terminal anything (whether it speaks
the protocol, its cell size), and keeps it until the pager ends, never back in canonical mode
between the two. On FreeBSD a read begun in canonical mode stays a line read after raw mode
returns: had the reader thread begun its next read in such a gap, no key would reach the pager
until Enter. Found by CI on FreeBSD, where two pager tests hung after `q`; the race shows there
only.

## What sixel would take

Sixel isn't supported yet, and is a possible later addition. It is DEC's older image format, the
one Windows Terminal speaks (as do xterm, foot, WezTerm and others), so it is the way to bring
`clv` to Windows and to more terminals. It would be a second output beside `kitty.rs` more than a
change to it: sixel keeps no images in the terminal by id, and has no temporary files and no
Unicode placeholders, so every page turn sends the page's pixels again, and pictures go through a
palette (commonly 256 colours). [Text cells](#text-cells-cellsrs) are the same shape in the pager: a
page kept here and written whenever it goes on screen. On Windows, `tty.rs` would also need the console's own API for raw
mode and the window size, through a crate, since the crate forbids `unsafe`.
