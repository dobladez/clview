# Working on clview

How to build, test and release clview, and the rules its code keeps. How it works is in
[`docs/architecture.md`](docs/architecture.md), and why some choices were made in
[`docs/adr/`](docs/adr/README.md). A change larger than a commit starts as a spec in
[`docs/specs/`](docs/specs/README.md), written and implemented through the `spec-*` skills.

## Building

```sh
cargo install --path .      # installs `clv`
```

It takes Rust 1.95 or later, the `rust-version`. All thirteen features are on by default;
`cargo build --no-default-features --features image` builds the viewer with images alone, and
`--no-default-features` alone without any backend.
[Backends](docs/architecture.md#backends) lists the features.

## Pinned dependencies

The PDF backend's pdfcraft is not on crates.io, so it comes from git, pinned to one commit of its
`main` in [`Cargo.toml`](Cargo.toml). To move the pin, change every `rev` there together, the
`[patch.crates-io]` ones included (they are pdfcraft's patched hayro, lopdf and vello). Change the
`=` version of `hayro-syntax` with them, to the version that pdfcraft's patch gives, since the backend
names that crate too. Then run the tests: `tests/it/pdfcraft_pin.rs` fails if a crate pdfcraft patches would be built from crates.io
instead. Only the backend (`src/source/pdfcraft.rs`) and its tests name pdfcraft, so another PDF
renderer would replace that file and the dependencies, and nothing else. The caps of the worker
that reads a PDF's text for a search rest on what pdfcraft's text costs at the pin
([ADR-0027](docs/adr/0027-a-pdfs-text-read-in-a-worker-process-for-its-heap-cap.md)): measure it
again with `docs/adr/0027-measure/`, its `rev`s moved with these.

The Word backend's wordcraft comes from git the same way, every `rev` of its crates at one commit;
it needs no patches, since clv builds its readers, layout and renderer but not its engine, whose
PDF export does. No crate wordcraft patches may be built for wordcraft, since its patches don't
reach us: `tests/it/wordcraft.rs` fails if the crates disagree, or if such a crate comes to be
built for it. Another backend's library may bring one for itself: deckcraft brings `emath`,
`ecolor` and `epaint_default_fonts`, which wordcraft and gridcraft patch too. Only
`src/source/wordcraft.rs` and its tests name wordcraft. It stays at `bbe3547` for now: past that, hyphenation
takes a checkout at build time ([ADR-0018](docs/adr/0018-wordcraft-stays-before-its-proofing-needs-a-checkout-to-build.md)), and those tests fail without it.

The spreadsheet backend's gridcraft likewise, from `tests/it/gridcraft.rs` and
`src/source/gridcraft.rs`; it reaches the PDF backend only by asking which backend opens the PDF
it prints, never by name.

The presentation backend's deckcraft comes from git the same way, every `rev` of its crates at one
commit. deckcraft brings craft-libs from git, at the one commit that deckcraft names. clv builds
deckcraft's readers, renderer and count of animations, but not its app, nor its PDF export, which
need its patches. Of the crates deckcraft patches to its fork of egui, clv builds three from
crates.io at 0.37.0: `epaint_default_fonts`, `emath` and `ecolor`. Their sources are the fork's, but
for the fonts crate's code for wasm
([ADR-0047](docs/adr/0047-presentations-drawn-by-deckcraft-in-a-worker-process.md)).
`tests/it/deckcraft.rs` fails if a deckcraft crate is at another commit, if craft-libs comes from
more than one, or if any other crate that deckcraft patches comes to be built. craft-libs asks for
ICU `~2.3`, so `Cargo.lock` holds `icu_locale_core` 2.3.0 and `icu_provider` 2.3.1, not 2.4.0:
move them back once craft-libs moves past `~2.3`. Only `src/source/deckcraft.rs` and its tests name
deckcraft. The caps of the worker it runs in rest on what the costliest presentations cost at the
pin: when it moves, measure them again with `docs/adr/0047-measure/` (`measure read` over real
presentations, and `measure gen` for the hostile ones the ADR lists). Then run
`tests/it/deckcraft.rs`, whose hostile presentations must still pass a cap.

The Mermaid backend's merman comes from crates.io, pinned to one version (`=`) in `Cargo.toml`,
without its default features: not ELK's layout (EPL-2.0), nor what reads the system's fonts or
the clock. Only `src/source/mermaid.rs` and `tests/it/mermaid.rs` name it, and it reaches the SVG
backend only by asking which backend opens the SVG it draws, never by name. The caps of the worker
it runs in rest on what its costliest diagrams cost at the pin
([ADR-0031](docs/adr/0031-mermaid-diagrams-through-merman-in-a-worker-process.md)): when it moves,
measure them again with `docs/adr/0031-measure/` (`gen within`, `gen worst`, through `clv --worker
mermaid`), and run `tests/it/mermaid.rs`, whose costliest diagrams must still be drawn under them.

The epub backend's rbook comes from crates.io too, pinned to one version (`=`) in `Cargo.toml`,
without its default features: not its writer, nor `threadsafe`, since the worker reads on one
thread. Only `src/source/epub.rs` and `tests/it/epub.rs` name it, and it reaches the Word backend
only by asking which backend opens the HTML it assembles, never by name. It asks for the zip crate
at 9.5.1 or later, which the zip and spreadsheet backends read with too. The caps of the worker it
runs in rest on what the costliest packages cost at the pin
([ADR-0038](docs/adr/0038-an-epub-as-one-document-its-package-read-by-rbook-in-a-worker.md)): when
it moves, measure them again with `docs/adr/0038-measure/` (`measure gen metas 599000`, then
`measure read`; `measure gen nav 20000`, then `measure read --toc`), and run `tests/it/epub.rs`, whose hostile packages must still cost the book alone.
The worker never asks rbook what kind of file a manifest's item is, which panics on a media type
with a character past ASCII at the pin: check that still holds if the worker comes to ask.

The Org backend's orgize comes from crates.io, pinned to one version (`=`) in `Cargo.toml`. Only
`src/source/org.rs` and `tests/it/org.rs` name it, and it reaches the Word backend only by asking
which backend opens the HTML it writes, never by name. The caps of the worker it runs in rest on
what it costs at the pin ([ADR-0040](docs/adr/0040-org-mode-through-orgize-in-a-worker-process.md)):
when it moves, measure it again with `docs/adr/0040-measure/` (`measure count` and `measure
compare` against `reference.el`'s counts over the corpus, `measure cut`, `hostile.sh orgize`), and
run `tests/it/org.rs`, whose hostile files must still cost the document alone. Two of its mistakes
are worked around in `org.rs` (`fixed`, `mended`), each by orgize parsing the text again, and each
has a canary, a unit test in `org.rs` that asserts the mistake is still there and fails, saying what
to remove, once orgize stops making it:

- `orgize_still_reads_a_table_after_keywords_as_a_paragraph`: a table after affiliated keywords
  (`#+NAME:`, `#+CAPTION:`) read as a paragraph. When it fails, take `named` out, with its call in
  `mended` (the keywords and what follows them parsed again), and the canary.
- `orgize_still_reads_no_link_whose_path_wraps`: a bracket link whose path goes on past a line's
  end, not read as a link (upstream's unmerged
  [PoiScript/orgize#94](https://github.com/PoiScript/orgize/pull/94)). It checks a link after
  affiliated keywords too. When it fails, take the rest of `mended`, `links_joined` and the
  `WRAPPED` mark `unwrapped` reads out, with the canary.

`a_table_after_keywords_and_a_link_that_wraps_are_read_as_org_has_them` stays, the behaviour's
own test, whichever does the work.

**Moving Blitz** (the SVG backend's HTML labels, `src/source/svg/html.rs`): every `=` pin in
`Cargo.toml` moves together (`blitz-dom`, `blitz-html`, `blitz-paint`, `blitz-traits`, `anyrender`,
`anyrender_vello_cpu`, `stylo`, `parley`; `wuff` and `kurbo` as they need). Then:

1. Read the canaries, tests that assert a Blitz bug clv works around is still there, and fail with
   what to remove when it isn't: `blitz_still_drops_inline_content_in_a_table` in `html.rs` (its
   fixture `tests/data/blitz-table.html`; the workaround `anonymous_cells`; upstream, Blitz's issue
   #1430, fixed for text and inline alike by PR #783's anonymous table boxes and by PR #1370's
   table layout, measured on their branches on 2026-11-10, while #781 alone leaves the text out).
   The three tests beside it (`cells_and_the_content_between_them_share_a_row`,
   `wrapping_leaves_the_tables_rules_as_they_matched`, `anonymous_cells_cost_their_elements`) go
   with the workaround; so does usage's known difference on `clv-row` and `clv-cell`. The
   workaround leans on `set_style_property`, `set_incremental_layout` and on Stylo visiting an
   unstyled element whose ancestors are marked dirty: check them if it moves. When the workaround
   comes out, close [dobladez/clview#1](https://github.com/dobladez/clview/issues/1), which tracks it.
   The hang test
   `past_its_cpu_time_or_its_heap_the_labels_worker_is_killed_and_they_are_left_out` in
   `tests/it/resvg.rs` leans on blitz-paint's `text-decoration-inset` loop and its dotted border
   paths: if it fails, the caps still hold, and the fixtures need another hostile drawing.
2. Measure the worker's caps again: `docs/adr/0025-measure/`'s drawings through the release binary
   as [ADR-0026](docs/adr/0026-an-svgs-html-labels-in-a-worker-process-capped-on-cpu-time-and-heap.md)'s
   Evidence says, and its `fonts()` against the system's fonts (the same families as before).
3. Check usage's known differences for the labels against real drawings: the tldraw, draw.io 21
   and Mermaid files the spike's `NOTES.md` names (`spike/blitz-foreignobject` branch), or the
   synthetic stand-ins in `tests/it/resvg.rs`, in kitty, zoomed, against Chrome.
4. `tests/it/resvg.rs`'s `nothing_but_svg_html_names_blitz` says which crates may be named where.

## Rules

- **Never panic.** Every file, every byte the terminal sends back and every argument is untrusted
  input. In non-test code: no `unwrap`/`expect`/`panic!`/`unreachable!`/`todo!` unless provably
  infallible with a comment saying why; `get()` rather than indexing with input-derived positions,
  and string slicing only at char boundaries; checked or saturating arithmetic on input-derived
  numbers; allocations sized by input are capped. `unsafe_code = "forbid"`.
- **Nothing raw reaches the terminal.** File names, messages and anything a document can shape go
  through `printable` first.
- **The core never depends on an extension.** The code is three layers
  ([Layers](docs/architecture.md#layers)): the core (`main.rs`, `args.rs`, `encode.rs`, `src/view/`),
  the contract (`src/source.rs`) and the extensions (`src/source/`: the backends, and the modules
  that serve them). The core names nothing under `src/source/`; what the viewer needs of a source,
  `source.rs` declares or re-exports, and `main.rs` alone names `source::BACKENDS`, to hand the list
  to the viewer. An extension may use the core the other way (`args`, `encode`), never `src/view/`,
  and never another backend by name. `source::tests::the_viewer_names_no_backend` checks the core's
  files, and CI's nightly run builds the core with no backend at all (`cargo clippy --no-default-features`).
  The viewer knows no format either: what it says of one (which formats a key applies to, what an
  option does) is put together from what the backends declare, never written in the core, and a
  backend that wants a setting another has declares it under the same name rather than moving it
  into the contract ([Settings](docs/architecture.md#settings),
  [ADR-0033](docs/adr/0033-backends-share-a-setting-by-declaring-its-name.md)).
- **A backend's library is its own.** pdfcraft is named in code only in `src/source/pdfcraft.rs`,
  its tests (`tests/it/pdfcraft*.rs`), `Cargo.toml` and the line listing it in `source::BACKENDS`,
  and so is the hayro-syntax of pdfcraft's that the backend measures a tile's pages with;
  swapping the PDF renderer must touch nothing else in the code, and in the docs only what credits
  or describes it. `tests/it/pdfcraft.rs` checks the code. Likewise resvg and what it renders with
  (usvg, tiny-skia, roxmltree, fontdb): only in `src/source/svg.rs`, `tests/it/resvg.rs` (which
  checks it) and `Cargo.toml`; bzip2 and lzma-rust2 only in `src/source/tar.rs`, `tests/it/tar.rs`
  (which checks it) and `Cargo.toml` (flate2 there and in the SVG backend, for svgz); wordcraft and
  pulldown-cmark only in `src/source/wordcraft.rs`, `tests/it/wordcraft.rs` (which checks it) and
  `Cargo.toml`; gridcraft only in `src/source/gridcraft.rs`, `tests/it/gridcraft.rs` (which checks
  it) and `Cargo.toml`; Blitz and what it paints an SVG's HTML labels with (blitz, anyrender,
  kurbo, stylo, parley, taffy, wuff) only in `src/source/svg/html.rs`, `tests/it/resvg.rs` (which
  checks it) and `Cargo.toml`; merman only in `src/source/mermaid.rs`, `tests/it/mermaid.rs` (which checks it)
  and `Cargo.toml`; rbook only in `src/source/epub.rs`, `tests/it/epub.rs` (which checks it) and
  `Cargo.toml`; orgize only in `src/source/org.rs`, `tests/it/org.rs` (which checks it) and
  `Cargo.toml`; deckcraft (and its craft-libs) only in `src/source/deckcraft.rs`,
  `tests/it/deckcraft.rs` (which checks it) and `Cargo.toml`; the allocator that caps a worker process's heap (cap) only in
  `src/source/worker.rs`, `tests/it/view.rs` (which checks it) and `Cargo.toml`.
- **A backend brings its own render threads**, honouring `Pool`'s contract: `set_queue` replaces the
  work wanted, a result arrives only while its request is listed, `try_recv` never blocks. A backend
  with nothing better (images, drawings) lends its render function to `source/threads.rs`.
- **Prove a test fails before the fix** by actually reverting the fix.
- **Rust only.**
- **Record decisions in an ADR** (`docs/adr/`, its README says when and how): a choice between
  real alternatives that a later reader would otherwise undo or redo, above all one resting on a
  measurement or an observed terminal behaviour, or a fix measured and rejected. Write it in the
  commit that makes the choice, with the versions, setup and commands that get the evidence
  again, and link it from the doc that describes the behaviour.
- **Clean room.** Behaviour comes from specifications (the kitty graphics protocol, the tmux
  manual) and black-box observation of terminals and of other programs' output. Never read the
  source of another terminal-graphics program or PDF viewer (kitty, tdf, timg, chafa, viu, MuPDF
  and so on): most are GPL or AGPL, and this code is MIT or Apache-2.0.

## Where a fact goes

Each fact has one home, and the other docs link to it. When a change needs documenting:

| Doc | Reader | What goes there |
|---|---|---|
| `README.md` | Someone deciding to try it | What clv is, how to install it, what it shows and through what, plans, a line each. Never the only home of a behaviour |
| `docs/backlog.md` | Someone choosing what to build next | The details behind the Plans, and ideas not yet planned. Never promised, never the home of a behaviour |
| `CHANGELOG.md` | Someone deciding to update | A line under `## Unreleased`, in the commit that makes the change, for anything a user would notice. What changed, never how it works now: that is the manual's |
| `docs/usage.md` | Someone using it | Anything a user would notice changing: options, keys, what each format shows, what terminals need, limits |
| `docs/architecture.md` | Someone working on the code | Anything naming a function, an escape code or a thread, and the numbers a design rests on |
| `docs/adr/` | Someone about to undo a choice | Why this way and not another: the alternatives rejected, and the evidence |
| `docs/specs/` | Someone about to build a change | What one change set out to do and how, before its code: a record of that moment, frozen once `Done`. Never the only home of a behaviour |
| This file | Someone working on the code | How to build, test and release, and the rules |

## Writing

Write the docs in clear technical English. Follow the core rules of ASD-STE100 (Simplified
Technical English), but not its strict dictionary:

- Write one idea in each sentence. Use 20 words or fewer in an instruction, and 25 words or fewer
  in a description.
- Keep each paragraph to one topic, and to six sentences or fewer.
- Use the active voice, and say what does the action: "clv shows the page", not "the page is
  shown".
- Use the simple tenses: present, past and future.
- Write an instruction as a command: "Run the tests", not "The tests should be run".
- Do not leave out words to make a sentence shorter. Keep "the", "a" and "that".
- Do not use an `-ing` word as a noun: "when clv reads the file", not "on reading the file".
- Use one word for one thing, and use the same word each time.
- Use a list for steps, and for three or more items of the same kind.
- Put in backticks the names that a reader types or sees: keys, options, files, functions.
- Use American spelling, as STE does: "color", not "colour".

These rules apply to new text and to text that you change. Older text gets the rules when you
edit it for another reason.

## Quality gates

Before every commit, under a `timeout`:

```sh
cargo fmt --check
cargo clippy --all-targets -j 2 -- -D warnings
cargo test -j 2
```

That is the build clv ships, every feature on, and the only one tested before a commit: other
feature sets, each backend alone among them, aren't built locally, even after touching `cfg`
attributes. The PDF backend is a large build: keep `-j 2` unless the machine is free.

The tests write their files under the system's temporary directory: a few hundred MiB in a full
run. Where that directory is in memory or has a quota (a tmpfs `/tmp`), give the tests a
directory on disk:

```sh
mkdir -p target/test-tmp
TMPDIR=$PWD/target/test-tmp cargo test -j 2
```

CI (`.github/workflows/ci.yml`) runs on Linux
and macOS, with Rust 1.95.0, the `rust-version`. Every push tests the binary shipped, all features:
`fmt`, clippy and every test. Nightly, if `main` moved since the last nightly run, it builds and
tests the viewer without backends (which keeps the core free of the extensions,
[Layers](docs/architecture.md#layers)), and `pdf,svg`; `gh workflow run CI` runs both at once, worth
it after a change to `cfg` attributes. Each backend alone is tested nowhere.

The job of a push keeps the dependencies that it built in a GitHub cache, one for each system.
At the end of the job, `.github/prune-target.sh` leaves in `target` what the builds of the run used
([ADR-0052](docs/adr/0052-ci-keeps-its-dependencies-in-a-cache-of-its-own.md)). After a change of
a dependency, a run builds that crate and the crates that depend on it. A run with no such change
builds clv alone. When a run builds more, read the line that the script printed in the run before.
CI runs the tests on one thread for each core of the runner: with more, a test of a worker's caps
fails ([ADR-0053](docs/adr/0053-ci-runs-the-tests-on-a-thread-a-core.md)).

Every push and every night, moved or not, CI checks `Cargo.lock` against the RustSec advisory
database: `cargo deny check advisories` ([`deny.toml`](deny.toml); `cargo install --locked
cargo-deny` to run it here). A vulnerable or unsound crate fails it, and an unmaintained one only
if clv names it itself. An advisory that can't reach clv goes in `deny.toml`'s `ignore`, saying
why, and comes out when the crate moves past it; for a crate a backend's library brings, that
move is the library's, at its next pin. GitHub's Dependabot alerts and security updates are on
too, but see only crates.io: not pdfcraft, wordcraft, gridcraft or what they bring from git.
CodeQL's default setup scans the Rust and the workflows.

## Tests

- **Unit tests** in each module, among them property tests for the key decoder (answers cut
  anywhere among keys are never keys) and the names of keys (the name of every key reads back as
  that key), the catalog of commands and the keymaps (each key bound once,
  every command where it applies, `?` and the reminders read from them; a config's keys on top of
  them, whatever it binds), the options catalog and its one parser of values, the fit and the grid, that the reader's page stays on
  screen, a search's matches and rectangles (within their text, within their page), and the
  claims on a file (`source.rs`: each rung over those below it, with fake backends, and this
  build's backends on files that sit between two of them). The
  pager's search is tested on a fake text (`search::tests::Fake`), which gives what it is asked
  when the test lets it.
- **`tests/it/`** is one test binary, its modules sharing the fixtures. Its tests show PDFs, so it
  needs the `pdf` feature. The generic tests write their PDFs by hand (`tests/it/fixtures.rs`), so
  any PDF backend reads them.
- **No test reads your own config.** Every test that runs `clv` runs it through
  `tests/it/bin.rs`: `clv()`, or `script()` for a pseudo-terminal and the tmux servers. They set
  `XDG_CONFIG_HOME` to a directory of the tests' own, whose config holds `autosave-to = false`
  alone, and `tests/docs.rs` sets the same. Without that, a `per-row = 3` of your own fails the
  tests, and a setting that one test saves reaches the next. A test of the config sets the variable
  again, to a directory that `config_home()` makes. Name the binary (`CARGO_BIN_EXE_clv`) nowhere
  else.
- **A shell writes the programs that a test runs.** Write a fake `dot` or `lilypond` with
  `program()` in `tests/it/bin.rs`, never with `std::fs::write`. The tests run on threads. A
  process that another test starts holds, for a moment, each file that the test binary has open.
  Linux refuses to run a program that a process holds open to write ("Text file busy"). The shell
  writes the program under another name and renames it, so a test can write a program again while
  another test runs it.
- **`tests/it/view.rs`**: printing, through a pipe with `--protocol kitty`, and text cells, which a
  pipe takes as they are. A list's files opened as they are reached, too: at their true size, and a
  broken one costing only its tile. The config (`config_…`): an option that it sets, the command
  line that wins, `--config` and `--no-config`, `pager` with `no-pager`, and a config that is
  wrong, named with its file and its line. A width against a count to a row, with one or both
  from the config, is `config_width_…` in `tests/it/wordcraft.rs`, which has the documents.
  `--generate-config` (`generate_config_…`): the template written once, its path printed, never
  written over, and the same as `--no-config --print-config`. Over a config, its settings in the
  template beside it, read back the same; nothing written over the template, an external tool's
  example uncommented too; a file beside it of the reader's refused; what a run refuses refused; a
  file that the config imports or saves to, in any case, and a config past 1 MiB, refused; a write
  cut short by `ulimit -f` leaving nothing; runs at once that all end with the file; a link, the
  config's permissions and group, and a name as long as a file system takes; a `diff` that a
  shell runs, and none for a path that a message can't show as it is.
  `--print-config`
  (`print_config_…`): what the file and the command line set, printed as a config that reads
  back the same. `--which` (`which_…`): each claim on a file and the one chosen, one step
  through a compression, a directory, a file that no backend claims, a name made printable, a
  file that can't be read, and a tool of the config that it doesn't run. What a
  config's text gives is unit-tested in `src/view/config.rs`, with a property test that no text
  of a config panics.
- **`tests/it/view_pager.rs`**: the pager on a pseudo-terminal from script(1), keys in through its
  stdin. It plays a terminal that takes temporary files (it reads each file named, checks its
  size, deletes it) or one that doesn't, and sends kitty's answers, its clipboard's too. It plays one
  without the protocol as well, for text cells. A list's file opened on demand is sent at its true size,
  and one that turns out broken keeps its tile. The keys bound by default that came last: `d`, `u`
  and Emacs's among a file's pages and a list's tiles, `Alt-V` written as an ESC and `v`, an Alt key
  bound to nothing, and `u` leaving neither a file nor a list. A config's keys (`config_keys_…`): a key
  bound again that does its command and is first in `?` and in the reminder, a number and `enter`
  with `enter` bound again, `ctrl-c` with every other way out unbound, and a setting's phrase
  with its key bound again; what can't be bound is refused through a pipe, in `tests/it/view.rs`.
  `--help`'s icon is tested here too, since it depends
  on stdout being a terminal. `P` (`copy_path_…`): a file's path from `$PWD` through a link to a
  folder, a link to a file as the link, `..` gone; a list's file, archive and folder; an archive's
  folder and file, by the archive's path, and the file opened from there; and none through a pipe
  or `/dev/stdin`, a tar's file too. What it copies is unit-tested in `src/view/path.rs`. Why a file went to its backend (`claimed_…`): said once when the file
  opens, black on yellow and for longer than another notice, where its name says another format, by its path in a zip too, and not said again for a
  layout; nothing more for a file that one backend claims, or that goes where its name says. What
  it says is unit-tested in `src/source.rs`. A PDF's search too: its text read in a worker seen with `ps`, gone
  with the search, the file and the pager, and a page past the worker's heap or its CPU time, written by the test,
  costing the search that page; and its tint, read back from the PNGs sent: on the matches and
  nowhere else, the page before deleted once the new one is placed, gone with `Esc`, absent from
  a copy, and in text cells' colours. Files and lists changed on disk: the warning for a file, a
  directory, a subdirectory with `-r` and a tile's file; `r` reloading a file, and making a list
  again with its tile, its filter and a file named on the command line kept, and an emptied list
  kept; a tile gone into opened again; a file that did not open opened again by `r` and by Enter, with
  nothing changed on disk, a tile's tool that failed run again too, but not by auto-reload; a list that
  stays where it was on screen then, and when it is made again; an approval given while a list is
  made again, kept when Esc stops that; a screen of files that don't open drawn, then left alone; a file left out
  said once at the end, however often the list was made again; a layout asked for while the file is
  still written, and a number typed kept when a layout lands; a link given a new target, a file's and a tile's, reloaded
  as its new file, watched and opened with `o` as that file; `R` and `--auto-reload` (a config's too), reloading once the
  writes pause, waiting while a search is typed, and not trying a failed reload again until the file
  changes. `L` and `H` in a file opened from a list (`next_file_…`): past a folder, among a
  filter's matches, past files that did not open and waiting for one that is opening, the ends
  said, `?` at 80 columns with their line, faint in a file that a link led to, and the file left
  on screen until the next file's first screen is placed. The file's place in its list
  (`file_place_…`), kept through `r`. The keys that turn pages going on into the next file
  (`at_file_end_…`): from a picture at once, from a PDF past the stop and a pause, a held key
  staying, `last file`, `b` into the previous file at its end, a Markdown document at the end of its
  layout for the window, `+` and Space in one write staying in the file, a file mended on disk
  stopped for and gone into, a document on one screen not left while a resize waits for its
  layout, and `--at-file-end stay`. Where a file's end is, the stop and the pause,
  with the time passed in, are unit-tested in `src/view/pager.rs`.
- **`tests/it/view_tmux.rs`**: the pager in a private tmux server (`tmux -L`, killed at the end), its
  clients on script(1) pseudo-terminals. It covers flips, a hidden pane, a second client, a page
  tinted for a search reaching a client that attaches later, and
  pages printed from a shell, deleted once no pane holds them, `--help`'s icon, on a client whose
  terminfo entry says it is kitty, and text cells in a pane. The tests run tmux with
  `bin::tmux_path()` as `PATH`: the system's directories, and a directory that holds a link to
  tmux alone where tmux is installed elsewhere, so the `clv` in a pane finds tmux and none of your
  other programs. A test fails where your `PATH` has a tmux that the servers of the tests don't find.
- **`tests/it/pdfcraft.rs`** and **`tests/it/pdfcraft_pin.rs`**: the PDF backend's own (passwords,
  XFA forms, its warnings, its pinned dependency), and that nothing else names its library. What
  its text's worker answers (a page's text as searched, a range's rectangles) is unit-tested in
  `src/source/pdfcraft.rs`, the worker's code run on a thread.
- **`tests/it/resvg.rs`**: the SVG backend through the viewer: what it draws, the limits a drawing is
  held to, its HTML labels and the worker process they are drawn in (killed past its CPU time or
  its heap, with the drawings that reach each), and that nothing else names its libraries or
  Blitz's. The worker's own tests, with `sleep`, `sh` and `yes` as workers, are unit tests in
  `src/source/worker.rs`; the pager's, that a list's tiles start none, in `tests/it/view_pager.rs`.
- **`tests/it/wordcraft.rs`** and **`tests/it/gridcraft.rs`**: documents and workbooks as pages, a
  protected one opened with its password, a workbook searched through its PDF, their pins, and that
  nothing else names their libraries. A document searched in the pager, on a pseudo-terminal: a
  word hyphenated at a line's end, a table's cell, a field's result, a paragraph across a page
  break, one too long to search, and the tint on dark paper. What a document's text answers, and
  that the pool and a search lay it out once, is unit-tested in `src/source/wordcraft.rs`; so is
  the scanner of HTML's fenced blocks (`the_scanner_…`): which `<pre>` says a language and how,
  a block's text, what is left alone, and a property test that it never panics wherever HTML is cut;
  and the reader's place kept when blocks turn to code and back, with a test backend that draws a
  block (`picture::AMONG`), and a block shown as code read back through wordcraft's
  importer, known whole however its lines end.
- **`tests/it/mermaid.rs`**: Mermaid diagrams through the viewer: which `.mmd` files it opens and
  which it leaves to MultiMarkdown, what merman draws of one, its limits and messages, the costliest
  diagrams merman accepts drawn under the worker's caps, a list's diagrams opened as their tiles are
  wanted, a Markdown document's ` ```mermaid ` blocks drawn (through a pipe and in an archive too,
  a broken one as its code, a key the document writes itself no picture, and the 1,025th left as
  code), HTML's `<pre>` blocks the same, through `/dev/stdin` and in an epub's chapter, a block on
  dark paper in the dark theme within its light drawing's room while a picture by path stays on
  white, a diagram shown by itself and a list's diagrams following `--theme` (the dark theme on the
  paper's colour, within the light drawing's room), and that nothing else names merman; in `tests/it/view_pager.rs`, that a list's diagram
  starts the worker only once its tile is wanted, and a document's diagram, by path or in a block,
  is turned into SVG once however it is laid out, watched with `ps`; `s`, a document's blocks
  as code and drawn again, in a list, on a PDF, and under a search kept; and `D`, a block drawn
  again for each paper, the diagram laid out once a theme; a diagram shown by itself on a dark terminal's own colour,
  `D` turning it, in a list beside a PDF too, and `D` on a PDF naming the formats that go dark; in `tests/it/wordcraft.rs`, a diagram as a document's
  picture. The
  worker's service (one worker in turn, gone once idle, paused after kills, with fake workers that
  die), the cache of what it answered, each theme's apart, and a diagram drawn for dark paper (its
  theme, its size beside the light one's, the frame it is fitted into, the paper it is put on shown by
  itself, and the pool that sends its dark renders to a thread of its own) are unit-tested in
  `src/source/mermaid.rs`.
- **`tests/it/zip.rs`** and **`tests/it/tar.rs`**: archives through the viewer, as lists and as
  folders to go into; for tar, read on a thread of its own, a file compressed alone, and that nothing
  else names its decompressors. A tar that couldn't be read, read again when gone into again. A zip's
  list not looked at on disk, and Esc stopping a list made
  again while a tar given reads itself, for good with auto-reload on; the keys for the reader
  meanwhile, a filter among them, the list made again waiting until it is typed, and what a key said
  kept once the list shows. A Markdown document in a zip and in a tar drawing the pictures
  beside it, by `..` too, never from above the archive's top or from disk, in its list's tile and
  opened from the list, still after a relayout; and a picture measured from its first bytes, its
  rest failing the zip's checksum. What a held file's first bytes and neighbours are is unit-tested
  in `src/source/zip.rs` and `src/source/tar.rs`, a held document's pictures in
  `src/source/picture.rs`, and a held picture measured in every format in `src/source/image.rs`.
- **`tests/it/epub.rs`**: books through the viewer, written by the tests: chapters in order, a page
  each, with their pictures; which zips are books (one that says so under any name, a `.epub`
  whose `mimetype` is compressed or missing); through a pipe and in an archive; a book that can't
  be read refused and not shown as a zip; hostile packages (a chain of `refines` 4 MiB long, 599,000
  empty elements that take the worker past its heap) costing the book and never the viewer; a
  chapter missing left out and said; a width and dark paper; the cover as the first page and as
  the tile in a list, not twice where a chapter wraps it in a drawing; two chapters of five
  protected left out and said, a book all protected refused, a fixed-layout one said; the
  Contents page last, where the spine holds the nav document too, an NCX nested
  100,000 deep leaving the book whole and saying so; a book with 9 MiB of `alt` text cut at that
  chapter, not refused; a picture whose path is written with an entity; and that nothing else
  names rbook.
  In `tests/it/view_pager.rs` (`epub_…`): a word of the third chapter found from the first, the
  worker gone once the book shows and none started by a relayout (`ps`); a link to a file
  said, with files where a path beside the `.epub` would lead never opened; links from a page
  of contents followed to their chapters, Backspace back, `F` copying a place's name; `T` from a
  page in the middle to the Contents page at the book's end, its entries followed the same and
  Backspace back twice, to the book's own page of contents where its package marks one or its
  links show one, `Contents: T` said when a book opens and not when it is laid out again, and
  never for a PDF, where `T` says there are none (`t_is_offered_…`); and `?` at 80 columns, no
  line cut, a setting's line ending with two formats, the keys that do nothing on a PDF faint, in
  kitty and as text cells, and on a Markdown document `T` alone (`the_keys_at_80_…`). What the worker
  answers of a package (EPUB 2 and 3, hrefs with `..` and `%20`), a worker that dies or answers
  too much, chapters assembled and cut at their bounds, both kinds of cover, a fallback chain and
  its loop, an `<svg>` that wraps a picture, elements written short, what `encryption.xml` says is
  protected, links between chapters as places and an id too long to be one, a table of contents
  read from a nav and from an NCX, kept within its limits, its page last with its room kept, the
  chapter a book marks as its own page of contents, where `T` leads (marked, guessed by a
  chapter's links, or the page made here), a chapter of 100,000 links costing the guess no more
  than a few, a chapter that stops being written where it passes the book's room, and a tag within it,
  entities and drawings made to be read as the square of their length read in time (timed, 3 s
  for what took 20 and 30), references that cost nothing for their chapter's depth (timed too) and
  a path from the top held to the one found name by name (a property test), a drawing looked into only so far for the picture it wraps, a picture's
  `alt` counted as text, paths and ids read with their entities undone and written with them
  again, and a table of contents unread without costing the book (fake workers that die on
  it), and property tests that no chapter and no answer panics, are unit-tested in `src/source/epub.rs`, the worker's code run on a thread. The
  lexer's attributes are in `src/source/markup.rs`.
- **`tests/it/org.rs`**: Org documents through the viewer, written by the tests: which files are
  Org, by name in any case and by an Emacs mode line whatever the name (a `.txt`, none, a `.md`,
  UTF-16), through a pipe too, and through `/dev/stdin` redirected from a file; a TODO keyword in colour, done and not, and a picture drawn from
  beside the file, `..` included; in a list, a zip and a tar, its picture read from the archive;
  dark paper and a width; a `#+begin_src mermaid` block drawn, and as code with `--fences code`;
  the documents' limits before it is parsed and HTML's after, said; hostile files (special blocks
  nested 10,000 deep, footnotes 90,000 deep) costing the document and never the viewer; `--help`;
  and that nothing else names orgize. With `f`, on a pseudo-terminal (`links_…`): to a heading by
  its title, a custom id, an `id:`, a target before a heading of its name, a footnote's note, a
  heading whose title wraps a line in the link; to another Org file's heading from Org and from
  Markdown, Backspace back; and an `elisp:` link and an `id:` not in the file saying so. In
  `tests/it/view_pager.rs`, `/` on an Org file searching what it shows and not what it hides,
  and `s` its source block as code. What the converter writes (every element Org has, what it
  hides, places and every link form, the two workarounds and their canaries, a depth past which
  it writes text), the worker's failures said, its cache, and a property test that no Org text
  panics it, are unit-tested in `src/source/org.rs`, the worker's code run on a thread.

- **`tests/it/deckcraft.rs`**: presentations through the viewer, written by the tests with
  deckcraft's own exporter: a page for each slide at its size, its text drawn; which files are
  presentations (every name of the pptx group with its own content type, in upper case, a pptx
  named `.docx`, a Word document, an epub and an OpenDocument presentation named `.pptx`, a
  pptx whose first part is a stored PDF; `tests/data/old-talk.pps` under each 97-2003 name, and not
  through a pipe); a compound file named `.pptx`, protected or not; one that deckcraft refuses or
  that has no slides, by itself and as a list's tile; a list of them; through a pipe, in a zip and
  a tar, as text cells, through `/dev/stdin` redirected from a file; an empty zip named `.pptx`; a
  file past 512 MiB; a hidden slide and the clicks of a slide's
  animations said on its page, none in a show without animation, and what deckcraft says on
  reading said with the first page; `/` on a presentation, on a pseudo-terminal, its matches in
  text that wraps, that turns, in a group and in a table each tinted where it is; `f` on a slide, on a
  pseudo-terminal, a hyperlink that wraps one label, to a slide, the next (a hidden one), the last
  and a file beside it, Backspace back, and one past the first, the end of the show and a custom
  show said; a presentation past the
  worker's heap; on a pseudo-terminal, one worker for a presentation, gone once idle, and one
  for a list's (`ps`); the pin, and that nothing else names deckcraft. The worker's service (a
  worker that holds nothing, a file changed on disk or turned into a FIFO, three killed in a row,
  a worker that can't be started or is gone between requests, answers that aren't one, no idle
  timer, a file's bytes read in the service's turn, a slide that takes the worker past its CPU
  time failing alone, and one whose text does costing the search that slide, with fake workers that
  die), the real worker's session on a thread, date fields showing the moment a presentation was first read when it is
  read again, a slide's size in pixels, counted as the worker counts them, a presentation let go
  of before the next one's bytes are read, a render that panicked told from a white slide, a
  slide's text and a match's rectangles as the worker answers them, text off the slide left out
  and each word read on it, a turned line past a corner of the slide off it, text that a warp
  bends found where it is drawn (its letters drawn, under seven warps), a slide's links (a hyperlink on a word that wraps, a rectangle a line,
  two alike with text between them two, a shape's action, each cut to the slide, a shape past any
  size none, the contract's limits) and where each action leads, a side that isn't a number, what
  the viewer checks of them, and answers cut anywhere are unit-tested in
  `src/source/deckcraft.rs`.

- **`tests/it/convert.rs`**: converters through the viewer, with fake commands (`cat` on a
  drawing, `sh` that fails, a script that asks `ps` and `/dev/tty`): a file shown as what its
  command writes, a converter of the config winning over a backend, a failure said with its
  stderr, the command without a terminal, a list's files converted once each, a table in an
  imported file refused with its line, `--help` and `--print-config` with the converters (of two
  that claim a file alike, the first still the first in what it writes), and output never opened
  by the input's name. A ` ```sketch ` block and a picture by path drawn,
  through a pipe and in a zip, and a block that fails left as code (`convert_fence_…`). A preset,
  with a fake `dot` on `PATH`, refused through a pipe until `--allow-converters` names it, and in
  `--help` and the template (`allow_converter_…`). A preset's claim by its name
  (`approve_tool_a_preset_…`): a compound file named `.dot` left to Word, and a Typst file that
  starts as a bitmap does taken. In `tests/it/view_pager.rs`, `r` running a
  command again once its file changed, a document laid out again running none, and `A`: from a
  page that asks, kept in the autosave file or for the run alone, on a tile, on a block that
  stayed code, and before `L` and `H` go to the next file and back. What `A` makes again elsewhere:
  the block of a page gone back to from a link, with the redraw begun or not, a block while its
  file is reloaded, the tiles of a list gone back to at once, and the blocks of a list's other
  documents; and the card of a tool that fails, tried again with `r`. The tests run `clv` with `PATH` set to `/bin:/usr/bin` (`bin::SYSTEM_PATH`), so a
  Graphviz of yours changes nothing. The runner (a placeholder, stdin and `{out}`, `sleep` killed
  at its time with its group and none left in `ps`, `yes` past its output, a failure's stderr
  made printable, four at once), the table's mistakes with their lines, the cache (once, never
  twice at once), the presets and a command's `env` are unit-tested in `src/source/convert.rs`.

- **`tests/docs.rs`**: that every relative link in the docs leads to a file, and its anchor to a
  heading, that the changelog has this version, and that the specs' Index says what their headers
  say (through `examples/spec_list.rs`, which it builds as a module). A binary of its own, so it runs without backends too.

The terminal tests skip with a warning where tmux or script(1) can't run, so CI machines without
them pass.

Test pictures are made by the tests, or kept in `tests/data/`, synthetic, with how each was made in
its README.

## Looking at it

Output is images in a terminal, so look at the result in kitty, Ghostty or WezTerm. Without a
terminal, `--protocol kitty` writes the escape codes to stdout (the integration tests read them
back), `--protocol ascii` writes text you can read as it is, and `script(1)` gives a test a
pseudo-terminal (`tests/it/view_pager.rs`).

To try a real kitty without touching your own, run `kitty --start-as=hidden --config NONE` with
`TMUX` and `TMUX_PANE` unset (an inherited `TMUX` makes `clv` think it is inside your tmux: it
asks your tmux server about your pane, and wraps its escape codes for a tmux that isn't there),
and use a private `tmux -L <name>` server for tmux. A hidden kitty answers as a visible one does,
but doesn't free images the same way: there, cleared PNGs stayed while raw pixels went, which a
visible window doesn't do. Measure memory in a visible window.

## Releases

Bump `version` in `Cargo.toml`, turn `CHANGELOG.md`'s `## Unreleased` into `## <version> (<date>)`
under a new empty `## Unreleased`, commit, tag `v<version>` (annotated: `git tag -a`) and push the
tag: `.github/workflows/release.yml` builds `clv` for macOS and Linux (musl) and publishes the
archives as a GitHub release, that section its notes. It refuses a tag that disagrees with `Cargo.toml`, or a
binary whose `--version` names a commit after that version ([`build.rs`](build.rs) says how), and
`tests/docs.rs` fails on a version the changelog has nothing for. Run by hand, it only builds.

Once the release is published, its `homebrew` job writes the formula (`.github/homebrew-formula.sh`)
from the release's checksums and puts it in the tap, [dobladez/homebrew-tap](https://github.com/dobladez/homebrew-tap),
as `Formula/clv.rb` ([ADR-0020](docs/adr/0020-new-versions-through-a-homebrew-tap-not-a-check-inside-clv.md)).
It writes with the `HOMEBREW_TAP_TOKEN` secret: a fine-grained token whose only repository is the
tap, with Contents read and write. When the token has expired, or is missing, the job fails and the
release stands: make a new token, `gh secret set HOMEBREW_TAP_TOKEN`, and `gh run rerun <run> --failed`.

The `release` skill (`.agents/skills/release/`, `/release`) walks an agent through it all, from a
green `main` to the `clv` Homebrew installs, and what to do when a step fails after the tag.
