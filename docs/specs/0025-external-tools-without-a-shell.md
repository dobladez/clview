# Spec-0025: Name an external tool's output, so LilyPond and LaTeX to PDF run without a shell

- **Status:** Draft
- **Date:** 2026-12-18
- **Related:** [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md), which made
  external tools; [Spec-0024](0024-ship-more-external-tools-pandoc-and-d2.md), which found the need
  and wrote the manual's LilyPond and LaTeX to PDF tables
  ([its notes](0024-ship-more-external-tools-pandoc-and-d2-impl-20261210_1819.md#task-4-the-examples));
  [ADR-0049](../adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md) (presets ask
  first); [ADR-0051](../adr/0051-of-two-presets-for-a-file-the-readiest-runs.md) (the readiest of
  two presets runs); [External tools](../usage.md#external-tools); the backlog's
  [External tools without a shell](../backlog.md#external-tools-without-a-shell). It delivers
  README's Plans bullet "External tools without a shell: LilyPond and LaTeX to PDF as presets",
  whole or in part, by the answer to its 🔴 question.

## Summary

An external tool's command writes its output to stdout, or to `{out}`, a path that clv gives it.
LilyPond and Tectonic name their PDF themselves, so the manual's tables run `sh`, and `--help` and
the messages name `sh`. This spec adds `output` to a tool's table: the file that clv reads after
the command exits. Two placeholders serve it: `{outdir}`, clv's private directory, and `{stem}`,
the input's name without its extension. With them, a table runs `lilypond` or `tectonic` itself.
A score can run any code and a LaTeX document can write any file, so the owner decides whether
both become presets, as README's Plans say.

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

### LilyPond and LaTeX to PDF

These hold whether the presets ship or the manual's tables stay (the 🔴 question):

- LilyPond, for `.ly` files, runs `lilypond --pdf -dno-point-and-click -o {out} {in}`, with
  `output = "{out}.pdf"`, and may take 120 s.
- LaTeX to PDF, for `.tex` and `.latex` files, runs `tectonic --untrusted -o {outdir} {in}`, with
  `output = "{outdir}/{stem}.pdf"`, and may take 120 s.
- Neither has fences.
- `-dno-point-and-click` leaves out the link that LilyPond puts on each note by default. The link
  leads to the note's place in the score's text (`textedit:`). `f` would label each note, and clv
  follows no such link (Evidence).
- `--help`, the "not installed" card and the messages name `lilypond` or `tectonic`, never `sh`.
- The manual says what each program can do to the reader's files (Evidence):
  - a score can run any program and write any file, through LilyPond's Scheme;
  - a LaTeX document can write any file that the reader can write, by its absolute path, and read
    any file;
  - Tectonic's `--untrusted` doesn't stop it. Open only the documents that you trust.
  - An approval or a table holds for each later file of its format: a list's tiles, a document's
    pictures and an archive's files too.
- The manual says what each leaves out. clv shows a score's first book: LilyPond writes the others
  as `{out}-1.pdf` and on. Measure a score that names its own output (`\bookOutputName`), and say
  what clv does with it.
- Tectonic downloads the files that a document needs into its own cache, from its bundle's address.
  A document can't name another address for it (Evidence). The manual says that a first run needs
  the network.

### If the presets ship

- clv ships a preset named `LilyPond`, after Typst's, and a third preset named `LaTeX`, before
  Weavon's and pandoc's.
- `lilypond` approves LilyPond's preset: its format's name in lowercase. `tectonic` approves the
  LaTeX to PDF preset.
- A preset gets its program's name as its approval in a second case: where another preset has its
  format's name too. No other preset's approval changes, and `--approve-tools latex` still approves
  nothing (ADR-0049).
- ADR-0051's rule chooses among the three LaTeX presets: installed and approved, else installed,
  else approved, else the first. So:
  - with `tectonic` installed and approved, a `.tex` file shows as Tectonic's PDF;
  - with `pandoc` approved and `tectonic` not, it shows as pandoc's HTML, as now, and no card asks
    for `tectonic`;
  - with both installed and neither approved, the card asks for `tectonic`.
- The manual tells a reader who approved `pandoc` to add `tectonic` to `approve-tools` for the PDF.
- A table of the reader's named `LaTeX` or `LilyPond`, in any case, takes the place of the presets
  of that name. So the manual's former `sh` table, copied into a config, still wins. The manual
  says so.
- The config template writes LilyPond's table, and pandoc's `LaTeX` table as now: a config can't
  have two tables of one name.
- Each preset claims its files by their names, and runs only once approved, as the other presets do.
  It shows a file from a pipe, in an archive and in a list.

### If the tables stay

- clv ships no preset for these programs. The manual's two tables run `lilypond` and `tectonic`
  through `output`, without `sh`.
- The backlog says why they are not presets.

### The docs

- The manual's [External tools](../usage.md#external-tools) puts `output`, `{outdir}` and `{stem}`
  in its keys' table and its list of placeholders. Its paragraph on a shell stays, for a true
  pipeline. The `sh` of its example tables goes, with the lines about it.
- With the presets: the manual's table of presets, and each line that counts two LaTeX presets or
  two programs for a format (the readiest rule, the name that approves a tool, the template,
  `--help`). README's line on external tools names the two.
- The backlog's entry keeps `needs` alone, under its heading as it is: this spec links the heading.
  README's Plans bullet comes out.
- An ADR records `output`. With the presets, ADR-0049 gets a dated addition for the approval of a
  shared name. ADR-0051 gets one for a third program, which its "Revisit when" names, and for its
  line that a reader is told to install `weavon`.

## Out of scope

- **`needs`**, the backlog's second key, which names the programs that a command runs through `sh`.
  It delivers none of the Plans bullet, since with `output` neither table runs `sh`. For a reader's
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

## Approach

**Files:**

- `src/source/convert.rs`:
  - `Piece`, `pieces`, `Places` and `filled`: the two placeholders. The message of `pieces` names
    them.
  - `KEYS`, `converter()` and `Converter`: the key `output`, its checks, and what it keeps.
  - `ran()` fills `output` and gives the path to `Job::out`. `waited` polls the size of that file.
    `read_out` reads it, and its messages name `output` as the table writes it.
  - With the presets: `presets_written()` writes LilyPond's table before
    `read_by(&["pandoc"])`, so that `presets()` still splices Weavon's at `len - READ.len()`.
    `presets()` makes Tectonic's table, as it makes Weavon's, and puts it before them. It also
    gives the approval by program for a shared name.
- `tests/it/convert.rs`: a reader's table with `output` (`convert_output_…`), `--print-config`,
  and with the presets, `--help`, the template and the presets through a pipe.
- `tests/it/view_pager.rs`: with the presets, a fake `lilypond` and a fake `tectonic`, each in a
  directory of its own, as `fake_weavon` is. In `fake_dot`'s directory, a fake `tectonic` would
  turn the card of the pandoc tests' `.tex` files into a card for `tectonic`.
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

**Decided:**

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
- **With the presets:**
  - Tectonic's before Weavon's and pandoc's: TeX's own PDF is the document as its author set it,
    and a reader installs Tectonic for that. A reader who wants HTML approves pandoc or Weavon
    alone, and an approved program wins over one that is only installed.
  - `tectonic` approves it. As `latex`, the card would say `approve-tools = ["latex"]` for one
    program of three, and ADR-0049 says that `latex` approves nothing.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🔴 **Presets for two programs that a document can turn against the reader?** A score can run any
  program through LilyPond's Scheme. A LaTeX document can make Tectonic write any file that the
  reader can write, with `--untrusted` (Evidence). No option of either stops it. A preset's approval
  is one `A`, which the autosave file keeps. It holds for each later file of the format: a list's
  tiles, a document's pictures, an archive's files. The program of each preset that clv ships now
  reads files at most: none writes a file or runs a program. The choices:
  1. **(Recommended) No presets.** `output` ships, and the manual's two tables run the programs
     through it, with the warnings above. A reader who writes a table chooses the program, as
     ADR-0049 has it. Tasks 2 and 3 become one task, the manual's tables, tried with the real
     programs. The Plans bullet comes out, and the backlog keeps the presets with this reason.
  2. **The presets, as README's Plans have them.** The card asks as for every preset, and the
     manual warns.
  3. **The presets, and a sentence on their cards** that says what a document can do through the
     program. Spec-0024 left such a sentence out, for another purpose.

  With choice 2 or 3, one more: may Tectonic's preset reach the network? Without `--only-cached`,
  Tectonic fetches the files that a document needs, from its own bundle's address. With it, a
  document whose files are not in the cache fails, and the reader runs `tectonic` once by hand.
  D2's preset stays off the network (ADR-0049). Recommended: without `--only-cached`, as the
  manual's table runs it now. A document names no address (Evidence).
- 🟡 **Tectonic's first run under clv.** Spec-0024's checks in kitty saw a first run with an empty
  cache pass the table's 120 s, while `tectonic` by hand took 9 s. Spec-0024 found no cause. clv
  keeps a failure until the file changes, so `r` gives the same failure, and the reader opens the
  file again in a new run. Try it with `TECTONIC_CACHE_DIR` set to an empty directory, which needs
  the network. Find why if it recurs, before the presets put Tectonic first.

## Tasks

The Tasks are for choice 2 or 3. With choice 1, tasks 2 and 3 become one task: the manual's two
tables through `output`, each tried with its program, and the backlog and the Plans.

- [ ] **`output`, `{outdir}` and `{stem}`** — the key and the placeholders, read and checked in the
  config; the run reads `output` as it reads `{out}`; the manual's keys and placeholders,
  `docs/architecture.md`, `CHANGELOG.md`, and an ADR. Unit tests:
  `a_placeholder_stands_anywhere_in_an_argument_and_two_braces_are_one` takes the new
  placeholders; a new test of `{stem}`;
  `a_converters_table_is_read_and_its_mistakes_said_with_their_lines` takes the mistakes of
  `output`, and `KEYS` in its message; `out_is_read_only_as_a_regular_file` takes `output`.
  `convert_print_config_writes_the_converters` takes `output`: `table_written` writes any key, so
  only its test changes. *Files:* `src/source/convert.rs`, `tests/it/convert.rs`,
  `docs/usage.md`, `docs/architecture.md`, `CHANGELOG.md`, `docs/adr/`. *Verify:*
  `cargo test -j 2 --bin clv convert`, `cargo test -j 2 --test it convert_output`,
  `cargo test -j 2 --test it convert_print_config`.
- [ ] **The LilyPond preset** — the preset, its approval, its fake and its tests; `--help` and the
  template; the manual, its example table out; README's line. The tests that change:
  `the_presets_read_and_a_commands_env_is_its_own`,
  `approve_tool_help_and_the_template_say_the_presets` and
  `convert_help_tables_the_external_tools_in_80_columns`. *Files:* `src/source/convert.rs`,
  `tests/it/convert.rs`, `tests/it/view_pager.rs`, `docs/usage.md`, `CHANGELOG.md`, `README.md`.
  *Verify:* `cargo test -j 2 --test it approve_tool`, `cargo test -j 2 --test it convert_help`,
  `cargo test -j 2 --bin clv convert`, and Homebrew's `lilypond` through `clv --protocol kitty` on
  a score of several pages, a score of two books, and a `.ly` in a zip.
- [ ] **The LaTeX to PDF preset** — the preset, first of the three LaTeX presets; the approval by
  program for a shared name; its fake and its tests; the manual, its example table out; ADR-0049
  and ADR-0051; README's line and Plans, and the backlog. The tests that change: those of task 2,
  and `the_presets_of_one_program_are_allowed_by_its_name`. A new test checks the three presets'
  order and readiness, as the Weavon test does for two. *Files:* `src/source/convert.rs`,
  `tests/it/convert.rs`, `tests/it/view_pager.rs`, `docs/usage.md`, `docs/architecture.md`,
  `docs/adr/`, `CHANGELOG.md`, `README.md`, `docs/backlog.md`. *Verify:* the commands of task 2,
  and Homebrew's `tectonic` through `clv --protocol kitty` on `sample2e.tex`, a `.tex` in a zip, a
  link to a `.tex`, and a `.tex` that `\input`s a file beside it.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Manual: in kitty, with Homebrew's LilyPond and a fresh `XDG_CONFIG_HOME`, open a `.ly` of
  several pages. The card says `"lilypond" is not approved yet`, and `A` shows the pages. `f` says
  `no links on screen`. With choice 1, the manual's table shows the pages at once.
- [ ] Manual: in kitty, with `tectonic` and `pandoc` on `PATH` and neither approved, open a `.tex`.
  The card asks for `tectonic`, and `A` shows TeX's PDF. With `approve-tools = ["pandoc"]` alone,
  the HTML shows without a card. With choice 1, the manual's table shows TeX's PDF at once.
- [ ] Manual: with `lilypond` off `PATH`, `clv --help` names `lilypond` in its row, and a `.ly`
  shows the card `"lilypond" is not installed`.
- [ ] Manual: with `TECTONIC_CACHE_DIR` set to an empty directory, and the network, `sample2e.tex`
  shows within 120 s. Else the cause is known, and the manual says what to do.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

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
