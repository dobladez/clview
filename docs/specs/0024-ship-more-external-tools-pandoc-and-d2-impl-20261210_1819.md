# Spec-0024: implementation notes (2026-12-10)

Notes made while implementing [Spec-0024](0024-ship-more-external-tools-pandoc-and-d2.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## Where it is built

- The branch `spec-0024` is in a worktree of its own, `../clview-spec-0024`, made from `main` at
  `d1b882b`. The owner asked for it: another session implements Spec-0023 in the main checkout at
  the same time.
- `main` does not have Spec-0023 yet. The task for pictures doesn't touch a claim, so it
  starts here. The spec's Approach says to merge `main` once it has Spec-0023. The presets'
  tasks did not wait for that: on 2026-12-10 the branch `spec-0023` held its inventory alone,
  and no code. So the presets were built on the rule of Spec-0022, where a preset gave way to a
  backend that knew the file by its first bytes. Spec-0023 reached `main` later that day, and the
  branch was rebased onto it ([The rebase onto `main`](#the-rebase-onto-main)).
- The spec's review (`spec-update`) ran in this session, just before. It wrote the Tasks and Done
  items, with the owner's answers, so step 3 of the recipe wrote none.
- The programs are not installed on this machine (Linux). pandoc 3.14 and d2 v0.11.0 ran from
  their release archives, unpacked in a temporary directory. The tests fake both programs, as the
  tests of Spec-0022 fake `dot`.

## The review's mistake about `data:` pictures

- The review told the owner that a document refuses a picture in a `data:` URL. It read that from
  `picture.rs`'s `a_url_or_an_absolute_path_is_not_read`, which is about paths: `local()` gives
  no path for a `data:` URL, and wordcraft's importer reads the URL itself. Nobody ran it.
- The owner added a task for `data:` pictures on that word. While this task's docs were written,
  the manual's Documents section said that such a picture is drawn (PNG, JPEG, GIF, WebP, BMP).
  The 14 plots of the samples' `pandoc/ipynb/pdsh-simple-line-plots.ipynb` then showed in clv,
  from pandoc's HTML with `--embed-resources`.
- The task came out of the spec, with its requirement, its open question and its Done item. The
  Jupyter preset keeps `--embed-resources`.

## The samples

- The owner pushed the samples' repository during this session. It has `tools/` (Graphviz,
  PlantUML, Typst, man, Markdown with blocks) and `pandoc/` (17 formats), so the spec's line that
  asked for a folder for each format at the top was wrong, and changed.
- The presets' command, run over the 24 files of the eight formats in `pandoc/`, wrote 21. The
  spec's Evidence lists the three that failed, and why.
- `pandoc/README.md` speaks of a `pandoc` backend on a `spike/weavon` branch, which read these
  files through weavon as a library. That branch was not read here.

## Task 1: pictures beside a tool's input

- `Input::beside` is new in `src/source.rs`: what is beside a file, in its holder or on disk. It
  is the Org backend's `on_disk` moved there, with the `near()` that came before it. `org.rs` now
  asks it, and lost its own copy: that file is not in the task's *Files:*, and two copies of the
  function would have drifted.
- `converted` asks it before `made` consumes the input, and `shown` hands it on with
  `held_near`. The output keeps its name, `<path> (converted)`, so no backend goes by the input's
  name. What is beside it is the input's, with the input's own path from the top.
- `docs/architecture.md` is not in *Files:* either. It names `shown` and
  `Input::made_by_a_program`, so it says this too.
- The CHANGELOG has no line of its own: external tools are new in this release, so their bullet
  under Added says it.
- **The tests, each seen failing.** With `shown` handing nothing on (`held_near` not called),
  `convert_a_document_a_tool_wrote_draws_the_pictures_beside_its_input` fails on the picture
  beside the input, and `convert_a_document_a_tool_wrote_from_a_pipe_draws_no_picture_and_in_a_zip_the_zips`
  fails on the zip's picture. The pipe's half of the second test passes either way: it guards
  against a fix that would read a pipe's directory. With the output not marked as made by a
  program (`made_by_a_program(false)`), the first test fails on the picture that only a tool
  could draw, as three tests of Spec-0022 do.
- **A mistake in the test, found by running it.** The picture that "only a tool could draw" was
  first an SVG named `.sketch`. The SVG backend opens that by its first bytes, without a tool,
  so the test failed with the fix in place. The file now starts with a line that the tool takes
  off (`sketched`).

## The builds

- The machine has two cores, and another session builds on it at the same time. The owner asked
  for the quickest builds. clv's own crate is built with `opt-level = 0` and no debug info,
  through `cargo --config <file>` with a `[profile.dev]` of the session's own: no tracked file
  changed. The dependencies keep the manifest's `opt-level = 2`, because `Cargo.toml` says that
  rendering a page unoptimized times the tests out.
- So the gates ran on that build, not on the manifest's dev profile (`opt-level = 1`, line
  tables). The tests' results don't depend on clv's own optimization. A panic's backtrace has no
  lines.

## Task 2: the D2 preset

- The preset is after PlantUML in `presets_written()`, so that `--help` lists the diagram tools
  together. The unit test of the presets' list checks D2's command with its placeholders filled.
- The fake `d2` of the tests (`fake_d2_script` in `tests/it/view_pager.rs`) fails on any command
  but the preset's, and on a file not named `.d2`. So a test that shows a red drawing also checks
  the command, and that a block's text reaches `d2` in a file named `in.d2`.
- **The tests, each seen failing.** Without the preset in `presets_written()`, these fail:
  `approve_tool_a_d2_file_is_refused_then_drawn_by_the_presets_command`,
  `convert_fence_a_d2_block_is_drawn_once_d2_is_approved`,
  `approve_tool_help_and_the_template_say_the_presets`,
  `convert_help_tables_the_external_tools_in_80_columns`, the pager's
  `approve_tool_a_d2_file_asks_and_a_shows_its_diagram`, and the unit test
  `the_presets_read_and_a_commands_env_is_its_own`.
- **The task's box stays open.** Its tests pass. Its *Verify* also asks for a look in kitty with
  d2 installed, and this machine has no kitty. The built clv did show each sample through the
  preset and the real d2 v0.11.0, printed with `--protocol kitty` and read back as PNG files.
- **Discovery: `--target=` and an animated diagram.** The spec says that d2 refuses to write a
  diagram of several boards to stdout without `--target=`. That holds for a plain diagram (exit
  status 1, `multiboard output cannot be written to stdout`). A diagram that sets
  `animate-interval` is written as one animated SVG of all its boards (`layer-zoom.d2`: 21,962
  bytes, against 8,000 bytes for the root board with `--target=`). The preset's command is right
  for both. The manual says both cases.
- The samples are in `clview-samples`: seven diagrams in `tools/d2/`, and
  `tools/markdown/d2-tour-connections.md` with four ` ```d2 ` blocks. Each was shown by clv 0.7.0
  (`main`'s release build) through a `[tool.D2]` table with the preset's command and the real
  d2 v0.11.0. The changes in that repository are not committed: the repository is the owner's.
- The dark theme draws the same picture as the light one (`cmp` on the two PNG files of
  `composite-primary-keys.d2`), so the manual says that the drawing stays on white.

## Task 3: the pandoc presets

- **The shared approval is a rule, not a list.** `presets()` gives the program's name as the
  approval to every preset whose program another preset runs too. No code names pandoc for it.
  ADR-0049 has the choice and what was rejected, as a dated addition, not an ADR of its own:
  Spec-0023's branch holds an ADR-0050 that `main` doesn't have yet, and a second one here would
  take the same number.
- **Two names for a preset.** `Converter::key` is the name that approves it (`pandoc`).
  `Converter::id` is its own name (`latex`). `REFUSED` and `MISSING` hold ids. With the key
  there, one refused pandoc format would list all eight in `Backend::refused` and
  `Backend::not_run`.
- **What the pager says.** `Consent::name` is the program for a shared approval, so `A` on a
  reStructuredText card says `pandoc approved`. It said `reStructuredText approved` otherwise,
  and a LaTeX file then shown without a question would surprise the reader.
- **`--approve-tools latex` approves nothing.** The spec puts an approval for each format out of
  scope. ADR-0049 says it under Consequences.
- **30 s.** The spec gives no time. On this machine, with two busy cores, pandoc 3.14 took up to
  8.1 s for a sample (`latex/xelatex-guide-book.tex`, and about 7.5 s for each `.rst`). The
  default of 10 s is too near that.
- **The fake `pandoc`** (`FAKE_PANDOC` in `tests/it/view_pager.rs`) takes a preset's command alone,
  and wants `--embed-resources` for `ipynb` and for no other format. It writes HTML with a
  picture named after the format (`rst.svg`). So a test that sees the picture checks three
  things: the command, the format that the preset named for that extension, and that clv drew a
  picture from beside the tool's input (task 1).
- **The samples.** `clview-samples/samples.toml` has 24 entries for `pandoc/`, without a license:
  that folder's README gives none, and none is invented here. `pandoc/README.md` says what the
  presets' command did with each. Not committed there.
- **The tests, each seen failing.** With each pandoc preset approved by its own name (the rule
  in `presets()` off), these fail: `approve_tool_pandoc_once_shows_each_of_its_formats_by_its_own_command`,
  `approve_tool_a_pandoc_file_as_a_picture_is_said_once`,
  `approve_tool_help_and_the_template_say_the_presets`, the pager's
  `approve_tool_a_on_one_pandoc_format_approves_pandoc_for_all`, and the unit test
  `the_presets_of_one_program_are_allowed_by_its_name`. With `REFUSED` and `MISSING` kept by the
  approval's name, and a consent for each refused preset, `approve_tool_a_pandoc_file_as_a_picture_is_said_once`
  fails. With the notebook's preset without `--embed-resources` and LaTeX's with `--from rst`, the
  first, the third and the fourth of the list fail.
  `approve_tool_a_table_takes_one_pandoc_presets_place_and_the_rest_still_ask` passes under each
  of these. Without the eight presets it fails, as every test of the list does, with
  `convert_help_tables_the_external_tools_in_80_columns`.
- **A wider table in `--help`.** `reStructuredText` is 16 characters, the widest format's name.
  The table narrows its widest column to keep room for the last one, so a program's name of more
  than 14 characters is now cut in `--help` (`…such-converter`). One test named such a program
  and changed its name. `pandoc`, `plantuml` and `/bin/cat` are not cut.
- **The real programs.** The built clv showed the first two pages of the 21 samples that pandoc
  writes, with pandoc 3.14, through `--protocol kitty`. The three others fail with pandoc's
  message, as the manual says: `pandoc failed (exit status 99): File '…' not found in resource
  path`. Under load, a `.rst` sample took 10.5 s from start to pages, and the Chinese book 13.5 s.
- **A test that failed once.** `convert_run_capped_names_a_program_it_cant_run_printable`, which
  this spec does not touch, failed once in a run under load, and passed three times after.
- **The manual's example.** The `[tool.reStructuredText]` table left the examples. A
  `[tool.LaTeX]` table without `--sandbox` is the manual's example of a table that takes one
  preset's place.

## The rebase onto `main`

- On 2026-12-10 the owner asked for a rebase onto `main`, which by then had Spec-0023
  (`5e8613a`). The six commits moved. The code conflicted in two lists of imports alone
  (`convert.rs`, `org.rs`). The backlog, the Index and one row of the manual conflicted too, and
  each kept both sides' words.
- **The presets needed no change.** Spec-0023 took the old rule out of `Converter::converts`
  and gave `Converters` a claim: a preset claims by its name (`Basis::Name`), and a table of the
  reader's claims by the config. The new presets list extensions, so they claim as Graphviz does.
- **Another `Ready` version of this spec was on `main`** (`2ebe916`, written on 2026-12-10 in
  another session, and not on this machine when the review here began). It had one `Pandoc`
  preset without `--from`, a Weavon preset, a rule between two presets that claim one file, a
  preset's hint on the "not installed" card and in `--help`, and D2 without local files. The
  review here started from the Draft, and its version took that one's place in the rebase. The
  owner knows of both, and had not said by then whether the Weavon preset, the rule and the hint
  come back.
- **The builds, again.** At `opt-level = 0`, clv's own code fails tests that have nothing to do
  with this spec: `svg`'s `nesting_too_deep_is_refused_before_parsing` overflows its thread's
  stack, and 17 integration tests pass their waits or their workers' CPU time. So the tests ran
  at the manifest's `opt-level = 1`, without debug info, and clippy alone on the unoptimized
  profile.
- **`/tmp`.** A full run of `tests/it/` filled the 2 GB quota of `/tmp` on this machine, as
  Spec-0023's notes say. The runs after that set `TMPDIR` to a directory under `target/`.
- **Tests that fail here without this spec.** Spec-0023's notes list them, each seen failing on
  `main`'s code on this machine: the unit test
  `links_of_a_word_document_are_its_hyperlinks_and_cross_references` (the machine's fonts), and
  the workers' caps in `deckcraft::past_the_workers_heap_or_its_cpu_time_a_presentation_or_a_slide_fails`,
  `deckcraft::a_slide_past_the_workers_caps_costs_the_search_that_slide` and
  `mermaid::the_costliest_diagrams_merman_accepts_are_drawn_under_the_caps`.
- **A test that fails now and then.** `convert_run_capped_names_a_program_it_cant_run_printable`
  (Spec-0022's) failed 1 time in 60 here, run alone: `clv --run-capped` ended with a failure and
  an empty stderr. The cause was not looked for. The backlog has it.

## The Weavon presets and the rule between two presets

- **The owner's word.** On 2026-12-10, told of the other `Ready` version, the owner chose: the
  pandoc commands that were tried stay, D2 keeps local files, and Weavon gets presets of its own,
  first in the order. The reason given: a reader may have both programs, and should not have to
  install Weavon as `pandoc`.
- **Order alone was not enough.** With Weavon's presets first and no other rule, a reader who
  has pandoc alone would get a card for `weavon` on each file. So `chosen` takes the readiest of
  the presets that match as much (ADR-0051). The owner said "ordering wins", which holds where
  the two are as ready.
- **Installed counts more than approved.** With Weavon alone installed and pandoc alone
  approved, Weavon asks. The other order would say that pandoc is not installed, to a reader who
  has a program that shows the file.
- **Of two missing programs, the approved one says so.** The first version of the rule had three
  cases, and a reader who approved pandoc and had neither program was told about `weavon`. An
  existing test caught it (`approve_tool_a_pandoc_file_as_a_picture_is_said_once`). The rule got
  its third case.
- **Two presets of one name.** Weavon's preset for LaTeX is named `LaTeX`, as pandoc's is. So a
  card names the format, `--help` has two rows, and a table `[tool.LaTeX]` of the reader's
  replaces both. `Converter::id` took the program in, since `REFUSED` and `MISSING` tell
  converters apart by it. `Converters::formats` gives such a format twice, and `--help` lists a
  name once all the same: an edit that gave it once changed nothing that a test saw, and came out.
- **The template has pandoc's tables alone.** The first try wrote both tables for each format.
  `the_template_uncommented_is_no_config` failed with `duplicate key`: the template must read as
  a config. `presets_written` kept one table for each name, and `presets` puts Weavon's tables
  before pandoc's (`read_by`).
- **No lookup for a file with one preset.** `chosen` looks for programs on disk only where two
  presets match as much, so a list of Graphviz files costs what it did.
- **The fake `weavon`** (`FAKE_WEAVON` in `tests/it/view_pager.rs`) takes the preset's command
  alone, and names a picture that the fake `pandoc` never names. A test tells which program ran
  by the picture's color.
- **The tests, each seen failing.** Each change below was made alone, and the tests named failed:
  - `readiest` giving the first always: the unit test
    `the_readiest_of_two_presets_is_the_first_of_those_as_ready`,
    `approve_tool_weavon_comes_before_pandoc_and_the_readiest_of_the_two_shows_a_file`, and four
    tests of the pandoc presets, which then ask for a `weavon` that the fake directory lacks.
  - Weavon's presets after pandoc's: that test, the pager's
    `approve_tool_a_with_weavon_and_pandoc_installed_approves_weavon`, both `--help` tests and the
    unit test of the presets' list.
  - "Approved" counting more than "installed" in `Converter::ready`: that test alone, where
    Weavon alone is installed and pandoc alone is approved.
  - No Weavon preset: those two tests, both `--help` tests and both unit tests of the presets.
  - `Converter::id` without the program: `approve_tool_a_pandoc_file_as_a_picture_is_said_once`,
    and the unit test `the_presets_of_one_program_are_allowed_by_its_name`.
  - Weavon's command without `--compat=pandoc`: the two Weavon tests, whose fake refuses it, and
    the unit test of the presets' list.
- **The real pandoc and d2, again.** After the rebase and with the Weavon presets in, the built
  clv showed the samples as before, with pandoc 3.14 and d2 v0.11.0 on `PATH` and no `weavon`:
  pandoc's presets ran. `clv --which` said of an `.rst`, an `.ipynb`, a `.dbk`, an `.opml` and a
  `.d2` file that its preset claims it by the name, and no other backend claims it.
- **Not tried with the real program.** Weavon's command comes from its README (v0.3.0,
  2026-12-07). The task's box stays open until a real `weavon` reads a sample of each format.

## Weavon on the real program

- **A new session, 2026-12-11.** A handoff from the session before led here. The owner approved
  the download of Weavon v0.3.0 from its GitHub releases. The archive
  `weavon-v0.3.0-x86_64-unknown-linux-gnu.tar.gz` matched the release's `SHA256SUMS.txt`, and was
  unpacked in `target/spec-0024-tools/weavon-0.3.0/`. The release also has `weavon-c-…` archives,
  eight times the size; they were not tried.
- **Each format reads.** The presets' command wrote HTML to stdout for 20 of the 24 samples, and
  pandoc for 21. The spec's Evidence has each result. No preset came out, so the code did not
  change, and the manual says that Weavon 0.3.0 reads each of the eight formats.
- **One file that Weavon fails.** `latex/lshort-math.tex` fails in Weavon with a parse error, and
  pandoc reads it. With both programs installed and approved, the file fails, by the rule of
  ADR-0051. The manual now says so, and says to write a table that runs `pandoc`. The spec asks
  to take out a format's preset only where Weavon can't read the format, and it reads seven of
  this format's eight samples. The other choice, LaTeX's preset out for one file, was not taken.
- **The network.** This build of Weavon has no network access, with `--sandbox` or without. The
  same check answered the spec's question on pandoc and the network: with `--sandbox`, pandoc made
  no request. The manual's words for the presets now name the network.
- **Through clv.** The `clv` built from `d87d8b6` (the tip's code: only these notes changed after
  it) showed the samples with the real `weavon` (`scripts/real-weavon.sh` in
  `target/spec-0024-keep/`). A rule of ADR-0051 showed with the real programs: with both
  installed, `lshort-math.tex` failed through Weavon where both were approved, and pandoc showed
  it where pandoc alone was approved.
- **The gates for this commit.** It changes the docs alone. `cargo fmt --check`, clippy and
  `cargo test --test docs` ran on it. The full run of the tests was on the tip's code, which this
  commit does not change; it runs again before the next commit.
- The task's box is ticked: its tests and its real-program check pass. The Done item for Weavon
  and pandoc in kitty is still the owner's to confirm.

## Task 4: the examples

- **The programs.** The session before downloaded LilyPond 2.24.4 and Tectonic 0.15.0, and the
  harness refused to unpack and run them without the owner's word. On 2026-12-11 the owner gave
  it. The Tectonic archive's size matched the release's musl build. GitHub gives no digest for
  that release's assets, so no checksum was compared. Tectonic's cache went to
  `target/spec-0024-tools/tectonic-cache/` through `XDG_CACHE_HOME`, not to the owner's home or
  to `/tmp`, which is in memory here.
- **LilyPond: any score, not one page.** The spec said that `lilypond` writes one file for each
  page. That holds for `--svg` and `--png`. With `--pdf`, a score of 3 pages was one PDF. Asked,
  the owner chose the PDF table, for a score of any length. The spec's requirement and Task 4's
  Verify say so now, with a line in its Changelog.
- **Both tables need `sh`.** Neither program can write to a name that clv gives: `lilypond -o`
  adds `.pdf`, and `tectonic -o` takes a directory and names the PDF after the input. So each
  table runs `sh`, as the manual's paragraph on a shell shows. `--help` then names `sh` as the
  program, and a missing `lilypond` fails with the shell's message rather than the "not installed"
  card. The manual says both.
- **`[tool.LaTeX]`, not `[tool."LaTeX to PDF"]`.** A table with a preset's name takes that
  preset's place, so the reader sees one LaTeX row in `--help`, and `.latex` goes to the same
  table. The spec calls it "the LaTeX to PDF table", and the manual's heading keeps that name.
- **No latexmk.** The spec names `tectonic` or `latexmk`. No TeX Live is on this machine, so the
  manual gives Tectonic's table alone. A latexmk table would be untried.
- **What the manual says, each tried.** No LilyPond safe mode (`lilypond -dhelp`). `--untrusted`
  is quoted from `tectonic --help`. Tectonic reads an `\input` and a picture from beside the file
  (a page with both, through clv). Its first run needs the network (43 MB, 15 s).
- **The manual's own block was run.** The script copied the TOML block out of `docs/usage.md`
  into a config of its own, and clv showed seven files through it: two scores, three `.tex`
  files, and one of each in a zip.
- **No CHANGELOG line.** The examples change nothing that clv does.
- **A discovery, planned.** The `sh` in both tables went to the backlog as "External tools without
  a shell", with a line in README's Plans: the owner plans it for after this spec. The entry
  weighs a table key `output`, a key `needs`, and the owner's idea of a wrapper script.
- **The gates, 2026-12-11.** `fmt` and clippy pass. Unit tests: 810 pass, and
  `links_of_a_word_document_are_its_hyperlinks_and_cross_references` fails. `tests/docs.rs`: 13
  pass. `tests/it/`: 494 pass, and both deckcraft caps tests and the Mermaid caps test fail. Each
  failure is one that fails here on `main`'s code ([The rebase onto `main`](#the-rebase-onto-main)).
  `wordcraft::a_paragraph_over_a_mebibyte_is_left_unread_and_the_rest_searched` passed this time.
- **The box stays open.** `cargo test --test docs` passes. The Verify's look in kitty is the
  owner's to confirm: this machine has no kitty. The PNG files that clv printed with
  `--protocol kitty` were read back and looked at here.

## The checks in kitty

- **A new session, 2026-12-11, on macOS (arm64).** kitty 0.51.1 from Homebrew, in a window of its
  own (`--config NONE`, remote control on a socket), with keys sent by `kitty @ send-text` and the
  window captured by `screencapture -l`. pandoc 3.14, d2 v0.11.0, LilyPond 2.26.0 and Tectonic
  0.17.0 came from Homebrew. Weavon was the release's `weavon-v0.3.0-aarch64-apple-darwin`, which
  matched `SHA256SUMS.txt`, in a directory off `PATH`. The samples were at `48a3c05`. Each check
  started with a fresh `XDG_CONFIG_HOME`.
- **pandoc.** A `.rst` with `map.png` beside it showed the card `"pandoc" is not approved yet`.
  `A` said `pandoc approved` and showed the page with the map. Then `sample2e.tex` showed at once,
  and `pdsh-simple-line-plots.ipynb` showed at once with its plots.
- **D2.** `order-fulfillment.d2` showed the card for `"d2"`, and `A` showed the diagram. In
  `d2-tour-connections.md`, the blocks showed as code, and the status line said `D2 not run: press
  "A" to allow "d2"`. `A` drew them.
- **Weavon and pandoc.** With both on `PATH`, `sphinx-rest-basics.rst` showed the card for
  `"weavon"`, and `A` showed the page and said `weavon approved`. With `approve-tools =
  ["pandoc"]` alone, the page showed through pandoc without a card. With both approved,
  `lshort-math.tex` failed with `weavon failed (exit status 64)`. With pandoc alone, it showed.
- **LilyPond and LaTeX to PDF.** The manual's TOML block, copied into a config, showed the long
  score as 3 pages titled "A long scale", and `sample2e.tex` as TeX's own PDF of 3 pages.
- **Tectonic's first run passed the table's `time`.** With an empty Tectonic cache, clv stopped
  `sh` after 120 s. `tectonic` run once by hand finished the downloads in 9 s, and clv then showed
  the PDF. The manual now says what to do when this happens.
- **A bug, fixed: the page after `A` was on light paper.** On a dark terminal, the document that
  `A` showed was on white paper. The same file opened again was on the terminal's color. clv asks
  the terminal for its background only when what it shows first has a setting that goes by it.
  The card has none, so the theme started light. The fix asks too when the first page stands in
  for a file (`Source::stands_in`). `approve_tool_a_on_a_dark_terminal_shows_the_document_on_dark_paper`
  (`tests/it/view_pager.rs`) failed without the fix: the corner was `[255, 255, 255]`. In kitty,
  the page after `A` was then dark. No CHANGELOG line: no release showed a document after a card.
- **The last two Tasks, ticked on 2026-12-13.** The Verify of the D2 preset and of the examples
  asks for a look in kitty. The owner did both on macOS (arm64), with a release build of `d69e3a1`
  and a fresh `XDG_CONFIG_HOME` for each. `order-fulfillment.d2` and the blocks of
  `d2-tour-connections.md` each asked, and `A` showed the diagrams. The manual's two tables showed
  a score of several pages and `sample2e.tex`.
