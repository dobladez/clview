# Spec-0025: Name an external tool's output, and ship LilyPond and LaTeX to PDF as presets

- **Status:** Implementing
- **Date:** 2026-12-18
- **Related:** [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md), which made
  external tools; [Spec-0024](0024-ship-more-external-tools-pandoc-and-d2.md), which found the need
  and wrote the manual's LilyPond and LaTeX to PDF tables
  ([its notes](0024-ship-more-external-tools-pandoc-and-d2-impl-20261210_1819.md#task-4-the-examples));
  [Spec-0018](0018-bring-a-config-up-to-the-template.md), which writes the presets' tables as
  examples beside a config's own;
  [ADR-0049](../adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md) (presets ask
  first); [ADR-0051](../adr/0051-of-two-presets-for-a-file-the-readiest-runs.md) (the readiest of
  two presets runs); [External tools](../usage.md#external-tools); the backlog's
  [External tools without a shell](../backlog.md#external-tools-without-a-shell). It delivers
  README's Plans bullet "External tools without a shell: LilyPond and LaTeX to PDF as presets".

## Summary

An external tool's command writes its output to stdout, or to `{out}`, a path that clv gives it.
LilyPond and Tectonic name their PDF themselves, so the manual's tables run `sh`, and `--help` and
the messages name `sh`. This spec adds `output` to a tool's table: the file that clv reads after
the command exits. Two placeholders serve it: `{outdir}`, clv's private directory, and `{stem}`,
the input's name without its extension. With them, clv ships LilyPond and LaTeX to PDF as presets.
A document can turn either program against the reader, so their cards warn, and `A` approves one
file at a time.

## Requirements

### `output`, `{outdir}` and `{stem}`

- A tool's table takes a key `output`, a string. It names the file that clv reads after the command
  exits with success.
- `{outdir}` is clv's private directory for the command, the directory that `{out}` is in. It
  stands wherever `{in}`, `{dir}` and `{out}` stand: in `run`, in `env` and in `output`.
- `{stem}` is the name of `{in}`'s file without its last extension, as LilyPond and Tectonic name
  their files: `score` for `score.ly`, `a.b` for `a.b.tex`, `notes` for `notes`. A name with a
  leading dot and no other dot is its own stem.
- `{stem}` stands in `output` alone. A file's name can start with `-`, and `run` would give it to
  the program as an option.
- `{in}` is the file's real path, as now. So the stem of a link `score.ly` to `take-3.txt` is
  `take-3`. A file from a pipe, in an archive or in a fenced block is written as `in.` and the
  extension that matched. Its stem is `in`, or `in.1` for `in.1.gz`.
- `output` starts with `{out}`, or with `{outdir}/`. Text and `{stem}` follow, without a `/`. So it
  names one file in the directory that clv made: `{out}.pdf`, `{outdir}/{stem}.pdf`.
- clv refuses a table, with the key's line and the reason, where `output`:
  - is no string, is longer than 4,096 bytes, or holds a NUL;
  - starts otherwise, has a `/` after its start, or names `{in}`, `{dir}`, or a second `{out}` or
    `{outdir}`;
  - has nothing, `.` or `..` after `{outdir}/`;
  - is there, and neither `run` nor `env` names `{out}` or `{outdir}`, so that the command can't
    know where to write.
- Once filled, the name that `output` gives is not `.` or `..`. Otherwise the file fails, and the
  message says that `output` names no file. Only `{stem}` can give such a name, for a file named
  `...` or `..x`.
- With `output`, the command's stdout goes nowhere, as with `{out}`. clv reads the file as it reads
  `{out}`:
  - only a regular file, opened without a link at its end, and never waited on: a FIFO or a device
    fails the file;
  - at most 128 MiB: past that, clv stops the command.
- These checks keep clv from a FIFO, a device or a huge file. The command runs as the reader, and
  can copy to `output` any file that the reader can read.
- When the command exits with success and leaves no file there, the file fails. The message names
  `output` as the table writes it (`it wrote nothing to {out}.pdf`), as it names `{out}` now.
- Without `output`, nothing changes: clv reads `{out}` where the command names it, else stdout.
- Today clv refuses a config that names `{outdir}` or `{stem}`: a `{` that starts no placeholder.
  So no config that reads now says something else.
- `--print-config` writes `output` as the table has it, and the config that it writes reads back.

### The two presets

- **LilyPond**, for `.ly` files, after Typst's preset. It runs `lilypond --pdf -dno-point-and-click
  -o {out} {in}`, with `output = "{out}.pdf"`, and may take 120 s. `lilypond` approves it: its
  format's name in lowercase.
- **LaTeX to PDF**, a third preset named `LaTeX`, for `.tex` and `.latex` files, before Weavon's
  and pandoc's. It runs `tectonic --untrusted -o {outdir} {in}`, with
  `output = "{outdir}/{stem}.pdf"`, and may take 120 s. `tectonic` approves it.
- Neither has fences.
- `-dno-point-and-click` leaves out the link that LilyPond puts on each note by default. The link
  leads to the note's place in the score's text (`textedit:`). `f` would label each note, and clv
  follows no such link (Evidence).
- A preset gets its program's name as its approval in a second case: where another preset has its
  format's name too. No other preset's approval changes, and `--approve-tools latex` still approves
  nothing (ADR-0049).
- ADR-0051's rule chooses among the three LaTeX presets: installed and approved, else installed,
  else approved, else the first. So:
  - with `tectonic` installed and approved, a `.tex` file shows as Tectonic's PDF;
  - with `pandoc` approved and `tectonic` not, it shows as pandoc's HTML, as now, and no card asks
    for `tectonic`;
  - with both installed and neither approved, the card asks for `tectonic`.
- Tectonic may reach the network. It downloads the files that a document needs into its own cache,
  from its bundle's address. A document can't name another address for it (Evidence).
- Each preset claims its files by their names, whether its program is installed or not. It shows a
  file from a pipe, in an archive and in a list, as the other presets do.
- `--help`, the cards and the messages name `lilypond` or `tectonic`, never `sh`.
- A table of the reader's named `LaTeX` or `LilyPond`, in any case, takes the place of the presets
  of that name. So the manual's former `sh` tables, copied into a config, still win.
- The config template writes LilyPond's table as an example, and pandoc's `LaTeX` table as now: a
  config can't have two tables of one name. Spec-0018 writes these examples beside a config's own
  tables.

### A warning, and an approval of one file

Both programs do what a document tells them (Evidence). A score can run any program through
LilyPond's Scheme. A LaTeX document can make Tectonic write any file that the reader can write, with
`--untrusted` too. So these two presets warn, and ask for each file:

- A preset may carry a warning, a sentence of its own. LilyPond's and Tectonic's do. No other
  preset does, and nothing changes for them.
- The card of a preset with a warning says, after the line on what the file is:
  - LilyPond: `A LilyPond file can make "lilypond" run any program. Approve it only for a file that
    you trust.`
  - Tectonic: `A LaTeX file can make "tectonic" write over any file that you can write. Approve it
    only for a file that you trust.`
- Its card then says `Press "A" to allow clv to use the "lilypond" command for this file alone.`
  Its last line says `To allow it for every LilyPond file, set approve-tools = ["lilypond"] in your
  config.`, in place of the line on what clv remembers.
- `A` on such a card approves the program for that file alone, for this run. clv keeps nothing for
  the autosave file. The status line says `LilyPond approved for this file`.
- The file is the one that clv opens again after `A`: a file on disk by its real path, and a file in
  an archive by the path that clv names it by.
- What each kind of file does:
  - A list's tile asks on its own. `A` on a tile shows that file, and the other tiles keep their
    cards.
  - A file in an archive is read again from the archive after `A`, as now.
  - `r` and auto-reload open the same file, so they ask nothing, though the file changed.
  - `L` and `H` go to another file, which asks.
  - A file from a pipe, or from `/dev/stdin`, can't be opened again. Its card asks for nothing. It
    says the warning, and `To run it, give --approve-tools lilypond.`
  - A document's picture of such a format (`![](score.ly)`) never runs through `A`. It stays out.
    The status line says once `LilyPond not run: give --approve-tools lilypond, or set
    approve-tools in the config`, and so does a printed page's warning.
  - The next run asks again.
- `approve-tools = ["lilypond"]` in the config, or `--approve-tools lilypond`, approves the program
  for every file, as for any preset. The reader writes the program's name to do it.
- Without the pager, the one-line refusal says the warning, and names `--approve-tools`.
- ADR-0051's rule counts a program approved for the file at hand as approved.

### The docs

- The manual's [External tools](../usage.md#external-tools) puts `output`, `{outdir}` and `{stem}`
  in its keys' table and its list of placeholders. Its paragraph on a shell stays, for a true
  pipeline.
- The manual's table of presets takes the two presets. Each line that counts two LaTeX presets or
  two programs for a format changes: the readiest rule, the name that approves a tool, the
  template, `--help`.
- The manual says, for each preset, what a document can do through it, what it reads, and what the
  approval of one file is. It says what each leaves out:
  - clv shows a score's first book: LilyPond writes the others as `{out}-1.pdf` and on;
  - a score that names its own output (`\bookOutputName`): measure it, and say what clv does.
- The manual says that a first Tectonic run needs the network. It tells a reader who approved
  `pandoc` to add `tectonic` to `approve-tools` for the PDF. It says that a former `sh` table of
  the reader's still wins.
- The manual's two example tables that run `sh` come out, with the lines about them.
- README's line on external tools names the two. Its Plans bullet comes out.
- The backlog's entry keeps `needs` alone, under its heading as it is: this spec links the heading.
- ADR-0049 gets a dated addition for `output`, and one for the approval of a shared name. ADR-0051
  gets one for a third program, which its "Revisit when" names, and for its line that a reader is
  told to install `weavon`. ADR-0058 records the warning and the approval of one file.

## Out of scope

- **`needs`**, the backlog's second key, which names the programs that a command runs through `sh`.
  It delivers none of the Plans bullet, since with `output` neither preset runs `sh`. For a reader's
  own `sh` table, the shell's message already names a missing program (`lilypond: not found`). clv
  can't run those programs by the path that it found, as it runs `run`'s: the shell looks for them
  again. It would add a key, a check before each run, a card that names another program than
  `run`'s, and a change to `--help`'s `Installed` column. That is more work than it is worth now.
  It stays in the backlog.
- **More than one output file**: LilyPond's other books, and its `--svg` or `--png` pages, a file
  for each page.
- **An output outside clv's private directory**, or in a directory under it. Both programs write
  where they are told.
- **A ` ```lilypond ` fence.** LilyPond's PDF is a whole page, with the snippet at its top. A block
  needs LilyPond's options that crop a page, which no one tried.
- **latexmk, or another TeX than Tectonic.** No other TeX is on this machine.
- **A sandbox for a tool's command** (Landlock on Linux, Seatbelt on macOS). It could hold LilyPond
  and Tectonic to their files. It needs a design of its own, and maybe a dependency.
- **A choice of scope on the card**, such as "this file" or "every file". clv has one key to
  approve, and the config already says "every file".
- **The approval of one file for the other presets.** Their programs read files at most.

## Approach

**Files:**

- `src/source/convert.rs`:
  - `Piece`, `pieces`, `Places` and `filled`: the two placeholders. The message of `pieces` names
    them.
  - `KEYS`, `converter()` and `Converter`: the key `output`, its checks, and what it keeps.
  - `ran()` fills `output` and gives the path to `Job::out`. `waited` polls the size of that file.
    `read_out` reads it, and its messages name `output` as the table writes it.
  - `presets_written()` writes LilyPond's table before `read_by(&["pandoc"])`, so that `presets()`
    still splices Weavon's at `len - READ.len()`. `presets()` makes Tectonic's table, as it makes
    Weavon's, and puts it before them. It also gives the approval by program for a shared name.
  - `Converter` keeps the preset's warning, which `presets()` gives by program. `allowed`, `ready`
    and `consent` take the file's place: the program's approval, or the place's own, kept beside
    `ALLOWED`. `unapproved` and its line say the warning, and a card without a place asks for
    nothing. `refused` leaves such a preset out, and `not_run` says it, as for a missing program.
  - `chosen` asks `ready` with the file's place in `converted`, where the input is known. In
    `claim`, the three LaTeX presets make the same claim, so the place doesn't matter there.
- `src/source.rs`: `Input` says its place: its real path on disk, or its path in the file that holds
  it, and none for a pipe. `Consent` says that it is for its file alone, so that the viewer keeps
  nothing of it. Neither names a format.
- `src/view/pager.rs`: `allow` keeps nothing for the autosave file from such a consent, and says
  `approved for this file`. `asked_again` already opens again only the tiles whose consent is now
  given.
- `tests/it/convert.rs`: a reader's table with `output` (`convert_output_…`), and the presets
  through a pipe, `--help` and the template.
- `tests/it/view_pager.rs`: a fake `lilypond` and a fake `tectonic`, each in a directory of its
  own, as `fake_weavon` is. In `fake_dot`'s directory, a fake `tectonic` would turn the card of the
  pandoc tests' `.tex` files into a card for `tectonic`. The tests of `A` on these presets' cards.
- `docs/usage.md`, `docs/architecture.md`, `CHANGELOG.md`, `README.md`, `docs/backlog.md`,
  `docs/adr/`.

**Patterns to follow:**

- `{out}` and `read_out`: `output` is read by the same function.
- The D2 preset and its tests (`approve_tool_a_d2_file_is_refused_then_drawn_by_the_presets_command`,
  `fake_d2_script`): a fake that fails on any command but the preset's. So a test that sees the
  drawing also checks the command.
- Weavon's presets and their tests (`fake_weavon`,
  `approve_tool_weavon_comes_before_pandoc_and_the_readiest_of_the_two_shows_a_file`), for a third
  LaTeX preset.
- The pager's tests of `A` (`approve_tool_on_a_tile_shows_each_tile_that_asked`,
  `approve_tool_without_an_autosave_file_holds_for_the_run`), for the approval of one file.

**Decided:**

- **The owner's answer** (2026-12-19): the presets ship, with a warning on their cards.
- **`output`, not a wrapper script.** The backlog weighed both. A wrapper needs an install of its
  own beside clv, and `--help` and the card would name the wrapper.
- **One name in clv's private directory, and no `openat`.** The command could put a link in place
  of the directory. It could as well copy any file of the reader's to `output`. So clv guards how it
  reads, as for `{out}`: a regular file, never waited on, at most 128 MiB.
- **`{stem}` drops the last extension**, as LilyPond and Tectonic name their files (Evidence). The
  extension that matched would not do: clv gives the real path, whose name may not have it.
- **An `output` that names the file written for `{in}`** reads that file back. No backend shows
  LilyPond's or TeX's text, so clv says that the output is no format it shows. No rule is needed.
- **`time = 120` for both**, as the manual's tables have it: a long score takes LilyPond time, and
  Tectonic downloads files on a first run.
- **Tectonic's preset before Weavon's and pandoc's.** TeX's own PDF is the document as its author
  set it, and a reader installs Tectonic for that. A reader who wants HTML approves pandoc or
  Weavon alone, and an approved program wins over one that is only installed.
- **`tectonic` approves it.** As `latex`, the card would say `approve-tools = ["latex"]` for one
  program of three, and ADR-0049 says that `latex` approves nothing.
- **Tectonic on the network**, as the manual's table runs it now (the lead's decision, 2026-12-19,
  which the owner can still change). It fetches only from its own bundle's address, by the names
  of TeX's files: a document names no address. With `--only-cached`, a document whose files are not
  in the cache fails, and the reader runs `tectonic` once by hand.
- **`A` approves one file, for the run, and saves nothing**, for a preset with a warning. The owner
  asked whether such formats should be approved once, for one document. The approval of one file
  is the smallest scope that keeps one `A` from running other files. The other scopes:
  - **This run only, for every file.** `A` on one tile would show every tile that asked, and run
    each of them: the case that harms.
  - **One file, kept in the autosave file.** A list of paths, kept for ever, for files that can
    change.
  - **A choice on the card.** It needs a second key or a question, which clv has none of. The
    config already says "every file".
- **A document's picture of such a format runs only with `approve-tools`.** A picture can't show a
  card, and `A` on the status line would approve a file that the reader never saw.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **Tectonic's first run under clv.** Spec-0024's checks in kitty saw a first run with an empty
  cache pass the table's 120 s, while `tectonic` by hand took 9 s. Spec-0024 found no cause. clv
  keeps a failure until the file changes, so `r` gives the same failure, and the reader opens the
  file again in a new run. Try it with `TECTONIC_CACHE_DIR` set to an empty directory, which needs
  the network. Find why if it recurs. On 2026-12-19, a first run took 106 s through clv and 106.6 s
  by hand, with 255 downloads: the network sets the time, not clv.
- 🟡 **Spec-0018 is on its branch, not yet in `main`.** It changes `config::written` and
  `convert_print_config_writes_the_converters`. This spec's `--print-config` test is a test of its
  own, so that a rebase onto Spec-0018 touches less.

## Tasks

- [x] **`output`, `{outdir}` and `{stem}`** — the key and the placeholders, read and checked in the
  config; the run reads `output` as it reads `{out}`; `--print-config`; the manual's keys and
  placeholders, `docs/architecture.md`, `CHANGELOG.md`, and ADR-0049's addition for `output`. Unit
  tests: `a_placeholder_stands_anywhere_in_an_argument_and_two_braces_are_one` takes the new
  placeholders; a new test of `{stem}`;
  `a_converters_table_is_read_and_its_mistakes_said_with_their_lines` takes the mistakes of
  `output`, and `KEYS` in its message; `out_is_read_only_as_a_regular_file` takes `output`. Tests
  of `tests/it/convert.rs`: `convert_output_…`, with `--print-config` among them. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, `docs/usage.md`, `docs/architecture.md`,
  `CHANGELOG.md`, `docs/adr/`. *Verify:* `cargo test -j 2 --bin clv convert`,
  `cargo test -j 2 --test it convert_output`.
- [x] **The LilyPond preset, its warning and the approval of one file** — the preset, its approval
  and its fake; a preset's warning on its card and in its line; `A` for one file, kept nowhere;
  a picture and a pipe; `Consent`'s field and the pager's `allow`; `--help` and the template; the
  manual, its LilyPond example out; README's line; ADR-0058. The tests that change:
  `the_presets_read_and_a_commands_env_is_its_own`,
  `approve_tool_help_and_the_template_say_the_presets` and
  `convert_help_tables_the_external_tools_in_80_columns`. New tests: a unit test of the approval of
  one file; a `.ly` through a pipe, refused with the warning, then shown with
  `--approve-tools lilypond` (`approve_tool_…`); and in the pager, `A` on a `.ly`'s card, on one
  tile of two, with no autosave file written, a second run that asks again, and a `.ly` picture in
  a Markdown document. *Files:* `src/source/convert.rs`, `src/source.rs`, `src/view/pager.rs`,
  `tests/it/convert.rs`, `tests/it/view_pager.rs`, `docs/usage.md`, `docs/architecture.md`,
  `docs/adr/`, `CHANGELOG.md`, `README.md`. *Verify:* `cargo test -j 2 --test it approve_tool`,
  `cargo test -j 2 --test it convert_help`, `cargo test -j 2 --bin clv convert`, and Homebrew's
  `lilypond` through `clv --protocol kitty` on a score of several pages, a score of two books, and
  a `.ly` in a zip.
- [x] **The LaTeX to PDF preset** — the preset, first of the three LaTeX presets, with its warning;
  the approval by program for a shared name; its fake and its tests; the manual, its LaTeX example
  out; ADR-0049's and ADR-0051's additions; README's Plans, and the backlog. The tests that change:
  those of task 2, and `the_presets_of_one_program_are_allowed_by_its_name`. New tests: the three
  presets' order and readiness with fake programs, as the Weavon test does for two, and `A` on a
  `.tex`'s card. *Files:* `src/source/convert.rs`, `tests/it/convert.rs`,
  `tests/it/view_pager.rs`, `docs/usage.md`, `docs/architecture.md`, `docs/adr/`, `CHANGELOG.md`,
  `README.md`, `docs/backlog.md`. *Verify:* the commands of task 2, and Homebrew's `tectonic`
  through `clv --protocol kitty` on `sample2e.tex`, a `.tex` in a zip, a link to a `.tex`, and a
  `.tex` that `\input`s a file beside it.

## Done

- [x] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [x] Tests added, each seen failing without the change: name them. The implementation notes name
  each, with the revert that failed it.
- [ ] Manual: in kitty, with Homebrew's LilyPond and a fresh `XDG_CONFIG_HOME`, open a directory of
  two scores. Each tile asks. Go into one: the card warns, and `A` shows its pages and says
  `LilyPond approved for this file`. `f` says `no links on screen`. Back in the list, the other
  tile still asks. The autosave file names no `lilypond`.
- [ ] Manual: in kitty, with `tectonic` and `pandoc` on `PATH` and neither approved, open a `.tex`.
  The card warns and asks for `tectonic`, and `A` shows TeX's PDF. With
  `approve-tools = ["pandoc"]` alone, the HTML shows without a card.
- [ ] Manual: with `lilypond` off `PATH`, `clv --help` names `lilypond` in its row, and a `.ly`
  shows the card `"lilypond" is not installed`.
- [x] Manual: with `TECTONIC_CACHE_DIR` set to an empty directory, and the network, `sample2e.tex`
  shows within 120 s. Else the cause is known, and the manual says what to do. A document of 5
  pages stood in for `sample2e.tex`: 106 s through clv, 106.6 s by hand (the notes).
- [x] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Evidence

Measured on 2026-12-18, on macOS (arm64), with Homebrew's LilyPond 2.26.0 and Tectonic 0.17.0, in
a directory of the session's own. The `.tex` files were copies of the samples' `small2e.tex`.

- **LilyPond's names.** `lilypond --pdf -o <dir>/out a.b.ly` wrote `out.pdf`, and `out.midi` for a
  score with a `\midi` block. Without `-o`, it wrote `a.b.pdf` beside the score. A score with two
  `\book` blocks gave `out.pdf` and `out-1.pdf`. It wrote nothing beside the score.
- **LilyPond's links.** The PDF of a score of four notes held four `textedit:` links, counted in
  its streams once inflated. With `-dno-point-and-click`, it held none.
- **LilyPond runs a score's code.** `lilypond -dhelp` says of `safe`: "Safe mode has been removed;
  using this option results in an error." A score with `#(system "echo ran > <file>")` and
  `#(with-output-to-file …)` wrote both files, and LilyPond exited with 0.
- **Tectonic's names.** `tectonic --untrusted -o <dir> <file>` wrote `a.b.pdf` for `a.b.tex`,
  `x.pdf` for `x.latex`, `noext.pdf` for `noext`, and `link.pdf` for a link `link.tex`. So it drops
  the last extension of the name that it gets.
- **Tectonic writes and reads any file.** With `--untrusted`, `\immediate\openout` to an absolute
  path outside `-o`'s directory wrote that file, and a relative name wrote into `-o`'s directory.
  `\input` of an absolute path was read, with the warning `accessing absolute path`. On a failure,
  Tectonic wrote nothing to `-o`'s directory. `tectonic -Zhelp` lists no option that limits where a
  document writes.
- **Tectonic and the network.** Under `sandbox-exec` with every network access denied, it wrote
  `small2e.pdf` from its cache in 0.2 s. A document with `\input{http://127.0.0.1:18555/x.tex}`
  failed on a file not found, and a listener at that address got no request. These runs added one
  font, `lmroman10-bold.otf`, to Tectonic's cache, from its bundle's address.
- `tectonic --help` lists `-C, --only-cached`, "Use only resource files cached locally". Its binary
  names `TECTONIC_CACHE_DIR`.

## Changelog

- 2026-12-18 — Draft (spec-new-auto, for review).
- 2026-12-18 — Tightened, and still Draft: one 🔴 for the owner (spec-update). A review found that
  a document can make Tectonic write any file, so whether the presets ship is the owner's
  question; the network question joined it. `{stem}` stands in `output` alone. The fakes get
  directories of their own, and the tests that change are named. LilyPond and Tectonic are tasks
  of their own. The fix for a slow first run said `r`, which gives the kept failure: the reader
  opens the file again.
- 2026-12-19 — Ready (spec-update). The owner chose the presets, with a warning on their cards, and
  asked whether such a format should be approved once, for one document. The answer is a new
  requirement: `A` approves one file, for the run, and saves nothing. The lead took Tectonic on the
  network. The tasks without presets came out. The approval of one file joined the LilyPond task,
  and ADR-0058 records it.
- 2026-12-19 — Implementing ([notes](0025-external-tools-without-a-shell-impl-20261219_2111.md)).
