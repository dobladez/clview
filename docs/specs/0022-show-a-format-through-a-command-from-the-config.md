# Spec-0022: Show a format through a command from the config

- **Status:** Done
- **Date:** 2026-12-08
- **Related:** [The config file](../usage.md#the-config-file),
  [Which files it shows](../usage.md#which-files-it-shows) and [Limits](../usage.md#limits) in the
  manual; [Layers](../architecture.md#layers), [Backends](../architecture.md#backends),
  [The config](../architecture.md#the-config-configrs),
  [The autosave file](../architecture.md#the-autosave-file-autosavers) and
  [Opening in another app](../architecture.md#opening-in-another-app-launchrs) in the architecture;
  [ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md) (a list's files
  opened when wanted),
  [ADR-0032](../adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md) (fenced
  blocks), [ADR-0034](../adr/0034-open-a-file-through-the-platforms-opener-by-its-real-path.md) (a
  program in a session of its own),
  [ADR-0039](../adr/0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md) (sure
  claims), [ADR-0043](../adr/0043-a-config-in-toml-flat-keyed-by-the-names-of-the-catalogs.md) (a
  flat config),
  [ADR-0046](../adr/0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md)
  (imports and autosave); [Spec-0009](0009-draw-fenced-blocks-as-pictures.md),
  [Spec-0015](0015-read-options-and-keys-from-a-config-file.md),
  [Spec-0017](0017-save-pager-settings-to-an-autosave-file.md); in the backlog,
  [`[open-with]`](../backlog.md#open-with-a-program-of-the-readers-choosing-for-each-format),
  [An external tool's output that follows the window and the theme](../backlog.md#an-external-tools-output-that-follows-the-window-and-the-theme),
  [Plugins in WebAssembly](../backlog.md#plugins-in-webassembly) and
  [More diagram languages](../backlog.md#more-diagram-languages). It delivers no bullet of README's
  Plans.

## Summary

clv shows only the formats that its backends read. A reader often has a program that turns another
format into one that clv shows: `dot -Tsvg` for Graphviz, `plantuml -tsvg -pipe` for PlantUML,
`typst compile` for Typst, `ddjvu` for DjVu. This spec lets the reader name such a program in the
config, as an **external tool**. A table `[tool.<Name>]` gives the extensions of its files,
optionally the bytes that they start with, and the command. clv runs the command on the file and
shows what it writes, through the backend that opens that output by its first bytes. The
spreadsheet, Org and Mermaid backends already work this way, with PDF, HTML and SVG. So a converted
file gets that backend's pages, search, links and tiles. An external tool can list fence languages
too, so that a ` ```dot ` block in a Markdown document becomes a picture. clv runs the command
without a shell and without a terminal, under a time limit and a cap on its output. It kills the
command and all of its children when the command runs over.

clv ships three external tools, for Graphviz, PlantUML and Typst. Each is active when its program is
on `PATH`, but runs only once the reader approves it: with `A` from the page that the file shows, or
with an option. clv keeps that choice in the autosave file. An external tool that the reader writes
in the config runs without a question.

## Requirements

### An external tool

- **The table.** `[tool.<Name>]` in the config file. `<Name>` is the format's name, as `--help`
  lists it. The keys:
  - `extensions`: required, an array of extensions without the leading dot, matched in any case.
    An extension can have more than one part: `1.gz` matches `ls.1.gz`. A name matches when it
    ends with a dot and then the extension.
  - `starts-with`: optional, an array of strings. When it is given, the file's first bytes must
    start with one of them.
  - `run`: required, a non-empty array: the program, then its arguments. clv never runs a shell.
  - `fences`: optional, an array of fence languages, matched in any case.
  - `time`: optional, the wall-clock seconds that the command may take. The default is 10.

  clv refuses a `[tool]` table in an imported file and in the autosave file, as it refuses every
  table there. An error in a table names the file and the line, as other errors in the config do.
- **The first claim.** clv asks the external tools before the built-in backends, and an external
  tool's claim is sure
  ([ADR-0039](../adr/0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md)). So
  the reader's external tool wins over a built-in backend for the same extension. When two external
  tools claim a file, the one whose extension matches more of the name wins: `1.gz` before `gz`.
  When their extensions are the same length, the first table in the config wins. A preset yields a
  file that another backend is sure of by its name and its bytes: a Word 97-2003 template named
  `.dot` stays Word's. The reader's own table takes every file that it names.
- **Placeholders.** Each can stand anywhere in an argument (`-Dplantuml.include.path={dir}`), and
  `{{` writes a `{`:
  - `{in}`: the file's absolute path.
  - `{dir}`: the directory of `{in}`.
  - `{out}`: a path in a private temporary directory, which clv reads after the command exits.
- **The input.** Without `{in}`, clv writes the file to the command's stdin, and stdin is otherwise
  null. When the file has no path of its own (a pipe, an archive's file, a fenced block) and the
  command takes `{in}`, clv writes the file to a temporary file with the whole extension that matched (`.1.gz`, not `.gz`), and
  deletes it after the command exits. `{dir}` is then that file's private directory.
- **The output.** Without `{out}`, clv reads the command's stdout.
- **How the command runs.**
  - In `{dir}`, with clv's environment.
  - In a session of its own, with no controlling terminal, so that it can't read keys or write to
    the screen through `/dev/tty`.
  - At most four at once, for all the files and blocks together. The others wait.
- **Its limits.** At `time`, clv kills the command's whole process group. clv reads at most
  128 MiB of output, and kills the group past it. clv sets no CPU limit and no heap limit, and the
  manual's Limits says so.
- **A failure.** A non-zero exit, the time limit and the output limit each fail the file. clv says
  why, with the first lines of the command's stderr (at most 1 KiB), made printable. A program that
  isn't found is said by its name.
- **The output shown.** The backend that opens the output by its first bytes shows it, never a
  external tool. When no backend opens it, clv says so and names the external tool.
- **Once for each input.** clv keeps the output of each conversion for the run, by the external tool
  and the input. A relayout, a list's tile wanted again and a document laid out again run no
  command. `r` and auto-reload run the command again.
- **In a list.** An external tool's file is opened when its tile is wanted, as a spreadsheet is
  ([ADR-0019](../adr/0019-a-list-opens-its-files-when-their-tiles-are-wanted.md)).
- **In a document.** A fenced block in one of an external tool's `fences` becomes the picture of its
  output
  ([ADR-0032](../adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)). The
  block stays code when the conversion fails, as a broken Mermaid block does. A picture by path
  (`![](graph.dot)`) is drawn too.
- **Told to the reader.** `--help` reads the config. Its list of formats names the external tools
  and says `(see below)`. Below the list, a table that fits 80 columns has a row for each external
  tool: `Format`, `Program`, `Installed` (found on `PATH`), `Approved` (`yes`, `not yet`, or
  `your config` for a table of the reader's) and `Files` (the extensions, then the fences). Each
  column is as wide as its widest value. `Files` wraps within its column. Every cell is made
  printable. When the config is wrong, `--help` still prints, with a warning that names the file
  and the line. `--print-config` writes the external tools as the config has them.
- **Its words.** The reader sees "external tool" and "approve": `--approve-tools`, the table
  `[tool.<Name>]`, the command `approve-tool`, `not yet approved`, `A approves Graphviz`. The code
  keeps its own names (`convert.rs`, the feature `convert`, `Converter`). Never "external command":
  clv's catalog of commands means what keys are bound to.

### Presets and consent

- **The presets**, each active only when its program is on `PATH`:
  - Graphviz: extensions `dot` and `gv`, fences `dot` and `graphviz`, `dot -Tsvg`, 10 s.
  - PlantUML: extensions `puml`, `plantuml` and `pu`, fences `plantuml` and `puml`,
    `plantuml -tsvg -pipe` with a security profile that keeps `!include` off the network, 30 s.
  - Typst: extension `typ`, no fence, `typst compile` to a PDF with `--root {dir}`, 20 s.
- **Consent.** A preset runs only when the option `approve-tools` names it. The reader sets the
  option in the config, on the command line (`--approve-tools graphviz,typst`), or with `A` in
  the pager. Names match in any case.
- **A preset not yet approved.**
  - A file shows one page that names the program and says that `A` approves it.
  - A list's tile says the same, and `A` on that tile approves it.
  - A fenced block stays code, and the status line says once which key approves its external tool.
  - Through a pipe, clv refuses the file and names the option. A block stays code, and a warning
    names each tool not run and the option that approves it.
- **`A`** (`approve-tool`) adds the external tool to `approve-tools` and opens the file again. The
  autosave file keeps the option, as it keeps a setting
  ([ADR-0046](../adr/0046-the-place-of-import-sets-which-wins-and-clv-never-edits-the-config.md)).
  With `autosave-to = false`, `A` approves the external tool for this run only, and the status line
  says so.
- **The reader's table wins.** A `[tool.<Name>]` table with a preset's name takes the preset's
  place, and runs without consent.
- **The template.** `--generate-config` writes the three presets as tables, commented out, and
  `approve-tools`, so that a reader can copy and change them.

## Out of scope

- **Placeholders for the window and the theme** (`{width}`, `{dark}`). The output stays as the
  program wrote it: an HTML output doesn't reflow to `width`, and an SVG output stays on white when
  `D` turns the paper dark
  ([backlog](../backlog.md#an-external-tools-output-that-follows-the-window-and-the-theme)).
- **More presets.** D2, `mmdc`, LaTeX, LibreOffice and DjVu stay tables that a reader writes. The
  manual's examples are mandoc for man pages and pandoc with `--sandbox`. mandoc takes two tables:

  ```toml
  [tool.man]
  extensions = ["1", "2", "3", "4", "5", "6", "7", "8", "9"]
  starts-with = [".\\\"", "'\\\"", ".TH", ".Dd"]
  run = ["mandoc", "-T", "html"]

  [tool."man (gzip)"]
  extensions = ["1.gz", "2.gz", "3.gz", "4.gz", "5.gz", "6.gz", "7.gz", "8.gz", "9.gz"]
  run = ["mandoc", "-T", "html", "{in}"]
  ```

  The owner measured them on macOS 26 with `/usr/bin/mandoc`:
  - Of 3,000 man pages under `/usr/share/man` and Homebrew's, these four prefixes and `.so` start
    about 98%; `.so` alone starts 240. A page that is only a `.so` link can't be shown either way,
    since mandoc resolves the link against the man tree's root, not the file's directory. So the
    example leaves `.so` out, and such a page goes to the other backends.
  - A gzipped page needs `{in}` with its `.gz` name: mandoc decompresses only by the file's name.
    Piped to stdin, the same page gives 6.7 KB of garbage instead of 42 KB.
  - `starts-with` can't name gzip's first bytes, since a TOML string can't hold the byte 0x8b. So
    the example has two tables.
- **A Typst fence for math** ([backlog](../backlog.md#more-diagram-languages)).
- **Output that only its name tells** (Markdown, plain text). The output must start with bytes that
  a backend knows.
- **Chains.** Nothing in an external tool's output runs an external tool by itself: a block in it
  stays code, and a picture by path in it isn't shown. A file in an archive that an external tool
  writes is a file that the reader opens, as in any archive, so no loop runs by itself.
- **A heap limit or a CPU limit** for the command.
- **An external tool from anywhere but the reader's own config**: an imported file, the autosave
  file, or a file beside the documents.
- **A shell.** A reader who wants one names `sh` in `run`, and passes the path as an argument after
  the script, never in the script's text.
- **A cache kept between runs.**
- **Options from clv's command line passed to an external tool** (a password, a page range).
- **[`[open-with]`](../backlog.md#open-with-a-program-of-the-readers-choosing-for-each-format).**
  It can use the same trampoline later.
- **Plugins that draw pages themselves**, by a protocol or in
  [WebAssembly](../backlog.md#plugins-in-webassembly).

## Approach

**Files:**

- `src/source/convert.rs` (new): the external tools' backend, `Converters`, first in
  `source::BACKENDS`, behind a new cargo feature `convert`, on by default. It holds the external
  tools in a `OnceLock`, set once from the config, and defines the three presets. `opens` matches
  the extensions and `starts-with`. `open` checks consent, runs the command, and hands the output to
  `opener` over the other backends. The cache of output, and the runner, are here too.
- `src/source.rs`: the contract.
  - A backend may declare the name of a config table that it reads (`"convert"`). The viewer
    hands it that table as a neutral `source::Table` (keys, values and lines), never as the `toml`
    crate's types.
  - `Opened::Consent`: a file that a backend opens only once the reader approves it. It carries what
    to say, and the value of the option that approves it.
  - The trampoline's entry point, re-exported for `main.rs`.
- `src/main.rs`: `--run-capped`, dispatched as `--worker` is, and not in `--help`. The trampoline
  calls `setsid` through rustix, then runs the command with std's `CommandExt::exec`, which is safe.
- `src/view/config.rs`: reads the tables that the backends declare, and hands each to its backend.
  It refuses them in an imported file, as it refuses every table there. `--print-config` and
  `--generate-config` write them.
- `src/view/mod.rs`: `print_help` reads the config, and warns rather than fails when it is wrong.
- `src/args.rs`: the option `approve-tools`, with a new `Shape::Names`: `a,b` on the command
  line, an array in the config.
- `src/view/pager.rs` and `src/view/commands.rs`: the page that `Opened::Consent` shows, the tile,
  and the command `approve-tool` on `A`, in both keymaps.
- `src/view/autosave.rs`: keeps `approve-tools`.
- `src/source/picture.rs`: nothing should change, since fences and pictures by path already go
  through `BACKENDS`. The external tools' backend answers `draws_pictures` with true. A test
  confirms it.
- `tests/it/convert.rs` (new, listed in `tests/it/main.rs`); `tests/it/view_pager.rs` for `A`.

**Patterns to follow:**

- Output handed to another backend: `Gridcraft::open` in `src/source/gridcraft.rs` (`Input::held`,
  then `opener` over the other backends).
- Converted once for any number of layouts: `CACHE` in `src/source/mermaid.rs`.
- A child killed and waited for, and the tests that watch it with `ps`: `src/source/worker.rs` and
  its tests with `sleep`, `sh` and `yes`.
- A program in a session of its own, and a program found on `PATH`: `src/view/launch.rs`.
- Fake external tools in the tests: `cat` on a file that holds an SVG, `sleep 100` for the time
  limit, `yes` for the output limit, `sh -c 'sleep 100 & wait'` for the whole group killed,
  `sh -c 'echo bad >&2; exit 3'` for a failure. The real `dot`, `plantuml` and `typst` only in tests
  that skip when the program is missing.

**Decided:**

- The output's backend is found by the output's first bytes. The external tool says nothing of the
  output's format.
- The external tools come first, and their claims are sure.
- A wall-clock limit only. `RLIMIT_CPU` counts every thread, so the JVM and Typst would reach it
  before their time.
- No new dependency. rustix's `process` feature has `setsid` and `kill_process_group`.
- clv starts the trampoline without `process_group(0)`, since `setsid` refuses a group's leader.
  Until the trampoline's `setsid` is done, a kill goes to its process alone.
- Presets ask for consent rather than run by default, since the programs read more than the file:
  PlantUML's `!include`, Typst's files under its root.
- **A new ADR**: external tools run the reader's programs. It says why presets ask for consent, why
  a backend may declare a table of the config (beside ADR-0043's flat keys), why a wall-clock limit
  only, and why not WebAssembly nor a protocol of pages for this need.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **`Opened::Consent` and `source::Table`**: their exact shape is the implementer's, within what
  the Approach says: the viewer names no format and no external tool.
- 🟡 **The presets' flags**: PlantUML's security profile (an environment variable or a `-D` property;
  an external tool may need an `env` key for it), and whether `typst compile` writes a PDF to
  `{out}` without an extension. Check them against the versions that Homebrew installs today, and
  write the versions in the ADR.
- 🟡 **The cache's key**: a file on disk by its path, size and time of change, or every input by a
  hash of its bytes. A fenced block has only its bytes.

## Tasks

One checkbox each: a session's work, and a commit that builds and passes on its own.

- [x] **The capped runner** — `--run-capped` (`setsid`, then `exec`), the command started under the
  time limit, its group killed at the limit and past the output limit, stdin from the input or
  null, stdout or `{out}` read, stderr's first lines kept, the placeholders, at most four at once.
  *Files:* `src/source/convert.rs`, `src/source.rs`, `src/main.rs`. *Verify:*
  `cargo test -j 2 --bin clv convert::`, with fake commands: `sleep` killed at its time and no
  `sleep` left in `ps`, `yes` killed past the output limit, a failure's stderr made printable.
- [x] **External tools from the config** — the table that a backend declares, read and handed on,
  refused in an imported file; the backend first in `BACKENDS`; the output handed to `opener`; the
  cache; a list's files; `r`; `--help` reading the config, `--print-config`. *Files:*
  `src/source/convert.rs`, `src/source.rs`, `src/view/config.rs`, `src/view/mod.rs`, `Cargo.toml`,
  `tests/it/convert.rs`, `tests/it/main.rs`. *Verify:* `cargo test -j 2 --test it convert`: a file
  converted by `cat` and shown as SVG, an external tool that fails said with its stderr, a list of
  three converted once each, a table in an imported file refused with its line.
- [x] **Fences and pictures** — a fenced block in the language `sketch`, and a picture by path
  (`g.sketch`), in Markdown, in a zip and through a pipe, by stdin and by `{in}` with a temporary
  file deleted after; a failed block left as code; a document laid out again with no command run
  (`ps`, or a counter file that the fake external tool appends to). *Files:* `tests/it/convert.rs`,
  `tests/it/view_pager.rs`, maybe `src/source/picture.rs`. *Verify:*
  `cargo test -j 2 --test it convert_fence`.
- [x] **Presets with consent** — the three presets, `approve-tools`, `Opened::Consent`, its page
  and tile, `A`, the autosave file, refusal through a pipe, the template; then the manual (a section
  under Which files it shows, the option, `A`, Limits, `sh` used safely), the architecture
  (Backends, the contract), the ADR, `CONTRIBUTING.md`'s feature count and Tests,
  the changelog, and README's line of formats. *Files:* `src/source/convert.rs`, `src/args.rs`,
  `src/view/pager.rs`, `src/view/commands.rs`, `src/view/autosave.rs`, `src/view/config.rs`,
  `tests/it/view_pager.rs`, `tests/it/view.rs`, docs. *Verify:*
  `cargo test -j 2 --test it approve_tool`, and Manual: in kitty with `dot` installed, open
  a `.dot` file, see the page that names `A`, press `A`, see the graph; quit and open
  it again, see the graph at once.
- [x] **starts-with as a list, extensions with dots** — the owner's amendment: `starts-with` an
  array, an extension of several parts, the longest match winning, `{in}` keeping the extension that
  matched, and the manual's examples mandoc and pandoc `--sandbox`. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, docs. *Verify:*
  `cargo test -j 2 --test it convert_`: `starts-with` as a list, where one prefix matches, and where
  none matches (the file left to the other backends); an external tool's `1.gz` winning over a lone
  `.gz` that the tar backend would open, and over an external tool with `gz`; the temporary file for
  `{in}` keeping `.1.gz`; a `starts-with` given as a string refused, with its file and line. Manual:
  mandoc's two tables on a page of `/usr/share/man/man1` and a gzipped copy.

## Done

- [x] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [x] Tests added, each seen failing without the change: `convert_…`, `convert_fence_…`,
  `approve_tool_…` and `not_installed_…` in `tests/it/convert.rs` and `tests/it/view_pager.rs`,
  and the unit tests of `src/source/convert.rs` and `src/source/convert/card.rs`. Each "Seen
  failing" in [the notes](0022-show-a-format-through-a-command-from-the-config-impl-20261208_1955.md)
  names its tests and what was reverted.
- [x] Manual: in kitty, a Graphviz file, a ` ```dot ` block in Markdown, a Typst document searched
  with `/`, and a PlantUML diagram, each through its preset once approved.
- [x] Manual: an external tool that hangs (`sleep 100`) killed at its time, with no process left in
  `ps`.
- [x] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-08 — Ready (spec-new).
- 2026-12-08 — Implementing ([notes](0022-show-a-format-through-a-command-from-the-config-impl-20261208_1955.md)).
- 2026-12-08 — Amended, with the owner: `starts-with` as a list, extensions with dots, the longest
  match winning, and mandoc as the manual's example.
- 2026-12-08 — Amended, with the owner: "external tool" and "approve" for what the reader sees, and
  `--help`'s table of external tools.
- 2026-12-09 — Amended, with the owner: a supervisor that outlives clv, and a preset that yields a
  file another backend is sure of.
- 2026-12-12 — Done.
