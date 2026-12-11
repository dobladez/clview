# Spec-0024: Ship more external tools: pandoc, Weavon and D2

- **Status:** Done
- **Date:** 2026-12-09
- **Related:** [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md), which made
  external tools and the Graphviz, PlantUML and Typst presets;
  [ADR-0049](../adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md) (presets run
  only once approved);
  [ADR-0051](../adr/0051-of-two-presets-for-a-file-the-readiest-runs.md) (which of two presets
  runs); [Spec-0023](0023-choose-a-files-backend-by-what-its-claim-rests-on.md), which
  ranks a preset's claim at the name rung; [External tools](../usage.md#external-tools) and
  [Documents](../usage.md#documents); the backlog's
  [More diagram languages](../backlog.md#more-diagram-languages),
  [More documents](../backlog.md#more-documents) and
  [The fonts a drawing embeds](../backlog.md#the-fonts-a-drawing-embeds). It delivers none of
  README's Plans: those two bullets are for formats that clv draws by itself.

## Summary

Spec 0022 ships three presets: Graphviz, PlantUML and Typst. Each one runs only after the reader
approves it, and only where its program is installed. This spec adds a preset for D2, and eight
presets that run pandoc, one for each document format that pandoc reads and clv doesn't. The
reader approves pandoc once for all eight. Weavon, a pandoc written in Rust, gets a preset for
each of the same formats, before pandoc's. One change to documents comes with them, because a
pandoc document is poor without it: a document that an external tool writes draws its pictures
from beside the tool's input. A notebook's plots arrive in `data:` URLs, which a document draws
already. LilyPond and LaTeX to PDF don't fit a preset yet, so the manual gets an example table for
each instead.

## Requirements

### Pictures in a document that an external tool writes

- A document that an external tool writes draws its pictures by path from beside the tool's
  input. For a file on disk, that is the file's directory. For a file in an archive, that is the
  archive, and a path never leads above the archive's top. An input from a pipe has nothing beside
  it, so its pictures by path are not drawn.
- The rules for a path are those of a Markdown document's pictures
  ([Documents](../usage.md#documents)): a relative path only, and clv fetches nothing.
- No program runs for such a picture. A picture that only an external tool could draw
  (`<img src="graph.dot">`) is not shown, and a fenced block stays code, as Spec 0022 has them.
- This holds for every external tool, a table of the reader's too.
- The output is still opened by its first bytes, under a name that no backend goes by.

### pandoc

- Eight presets run the program `pandoc`. Each is named by its format:

  | Name | Extensions | `--from` |
  |---|---|---|
  | reStructuredText | `rst` | `rst` |
  | LaTeX | `tex`, `latex` | `latex` |
  | Textile | `textile` | `textile` |
  | MediaWiki | `mediawiki`, `wiki` | `mediawiki` |
  | Jupyter | `ipynb` | `ipynb` |
  | DocBook | `dbk` | `docbook` |
  | OPML | `opml` | `opml` |
  | AsciiDoc | `adoc`, `asciidoc` | `asciidoc` |

- Each runs `pandoc --sandbox --standalone --from <format> --to html {in}`. `--sandbox` keeps
  pandoc from reading any file but its input, or the network. The Jupyter preset adds
  `--embed-resources`, which writes a notebook's plots as `data:` pictures. A document draws
  such a picture already, if it is a PNG, JPEG, GIF, WebP or BMP
  ([Documents](../usage.md#documents)). The manual says that a plot in another format, such as
  SVG, is not shown.
- Each names its format with `--from`, because pandoc reads a file whose extension it doesn't know
  as Markdown: `.mediawiki` and `.dbk` are two (see Evidence).
- **One approval.** The reader approves pandoc once, and all eight presets may run:
  `approve-tools = ["pandoc"]`, `--approve-tools pandoc`, or `A` on any of their cards. The card
  names the file's format and the program: `This is a reStructuredText file. clv can show it by
  running the "pandoc" command`. Graphviz, PlantUML and Typst keep the names that they are approved
  by.
- A table of the reader's with a preset's name (`[tool.LaTeX]`) takes that preset's place alone.
- No preset takes a format that another backend shows: Markdown, Org, Word, RTF, epub and HTML
  stay with their backends.
- The HTML goes to the backend that shows HTML, as any external tool's output does. pandoc's own
  stylesheet and its MathML stay as pandoc writes them: clv draws both (see Evidence).
- The manual says what the presets leave out:
  - A reStructuredText or LaTeX file's included files are left out (`.. include::`, `\input`).
  - An AsciiDoc file with an `include::` fails, with pandoc's message.
  - A pandoc too old to read AsciiDoc fails those files, with pandoc's message.
  - To read included files, the reader writes a table without `--sandbox`.

### Weavon

The owner asked for these on 2026-12-10, while the spec was `Implementing`. A reader may have
pandoc and Weavon both, and should not have to install Weavon as `pandoc`, which hides the real
one.

- Each of the eight formats has a second preset, of the same name, that runs
  `weavon --compat=pandoc`, then pandoc's arguments. Weavon's presets come before pandoc's.
- The eight Weavon presets are approved together, as `weavon`.
- Where two presets match a file as much, clv takes the first whose program is installed and
  approved. Else it takes the first whose program is installed, else the first that the reader
  approved, else the first. So with both programs installed and approved, Weavon shows the file.
- A table of the reader's with a format's name takes the place of both presets of that name.
- The config template writes pandoc's table alone for each format: a config can't have two
  tables of one name.
- `--help`'s table has a row for each preset, and lists each format once.
- A real `weavon` reads a sample of each format with the preset's command, as pandoc did for its
  presets. A format that it can't read loses its Weavon preset, and the manual says so.

### D2

- A preset named `D2`, with the program `d2`, for `.d2` files and ` ```d2 ` fenced blocks. It
  runs `d2 --bundle=false --target= {in} -`, which writes SVG to stdout. The SVG backend draws it.
- `--bundle=false` keeps d2 from the network: d2 fetches no icon, and leaves its address in the
  SVG, which clv doesn't fetch either. An icon at a web address is not shown.
- d2 still reads local files: an icon by any path, and the files that a diagram imports. The
  card that asks for approval says that the program is external, as for the other presets. The
  manual says that d2 reads these files, and names `--allow-local-files=false` for a table that
  reads nothing but the diagram.
- `--target=` draws the root board of a diagram that has several boards (layers, scenarios,
  steps). Without it, d2 refuses to write such a diagram to stdout.
- The manual says the known differences:
  - A drawing's text is in a font of the system, not in the fonts that d2 embeds. A label in a
    box reads well. The words of a Markdown label run into each other
    ([backlog](../backlog.md#the-fonts-a-drawing-embeds)).
  - A fenced block, and a diagram from a pipe or in an archive, has no files beside it: an import
    or an icon by a relative path fails it.

### Examples in the manual, not presets

- **LilyPond** (`.ly`): `lilypond --pdf` writes a score of any length as one PDF, under a name
  that it chooses. The manual gives a table that moves that PDF to `{out}`, as an example. With
  `--svg` or `--png`, `lilypond` writes one file for each page, which an external tool can't
  take.
- **LaTeX to PDF** (through `tectonic` or `latexmk`): it is slow, and the install is large. The
  manual gives a table as an example. The LaTeX preset already shows `.tex` as HTML.
- **mandoc** stays an example, as spec 0022 left it (see the open questions).
- The reStructuredText table leaves the manual's examples, since it is a preset now.

### Each preset

- It runs only after the reader approves it (`A`, `--approve-tools`, `approve-tools`), as the
  other presets do.
- A missing program gets the "not installed" notice card.
- It is in `--help`'s table of external tools, and in `--generate-config`'s template.
- It has samples in the samples' repository (`clview-samples`, beside this one), and entries in
  `samples.toml`. D2's samples go in `tools/d2/`, beside those of Graphviz, PlantUML and Typst.
  pandoc's samples are in `pandoc/` already, a folder for each format: they get their entries.
  Each entry approves its tool in `args`. A render shows the tool's page only on a machine that
  has the program.

## Out of scope

- **Search in a drawing's text.** clv doesn't search an SVG's text, so Graphviz, PlantUML and D2
  drawings have no text to search, while a Typst PDF has. Reading an SVG's `<text>` for a search
  is a feature of the SVG backend, and a spec of its own.
- **The fonts that a drawing embeds.** The SVG backend would read them for D2's text. That is a
  feature of the SVG backend, in the
  [backlog](../backlog.md#the-fonts-a-drawing-embeds).
- **An approval for each pandoc format.** The reader approves the program, once.
- **A preset's hint.** Another version of this spec gave a preset a sentence that names the
  other program, on the "not installed" card and under `--help`'s table. The owner asked for the
  Weavon preset and its order, and not for the hint.
- **Chains**, such as pandoc's LaTeX through Typst. Spec 0022 forbids a tool's output going to
  another tool.
- **A drawing's pictures by path.** A drawing that an external tool writes still reads nothing
  but itself.
- **An output that follows the window and the theme**
  ([backlog](../backlog.md#an-external-tools-output-that-follows-the-window-and-the-theme)). A
  D2 drawing stays on white.

## Approach

**Files:**

- `src/source/convert.rs`: `presets_written()` and `presets()`, beside Graphviz, PlantUML and
  Typst. `Converter::key` is the name a preset is approved by: it becomes the program's for the
  pandoc presets. `shown()` opens the output with `Input::held`, which has nothing beside it: it
  hands on what is beside the input. `a_file()` and `unapproved()` write the card.
- `src/source.rs`: `Input`'s `beside` and `near()`, which say what a held file has beside it.
- `src/source/picture.rs`: `Where` and `Origin` say where a picture is read from.
  `src/source/wordcraft.rs`'s `beside()` gives `Where::Nowhere` for a held file with nothing
  beside it.
- `tests/it/convert.rs` and `tests/it/view_pager.rs`: fake `pandoc` and `d2` scripts, as the tests
  of spec 0022 fake `dot` (`fake_dot`). The unit test of the presets' list in `convert.rs`.
- `docs/usage.md`'s External tools and Documents sections, `CHANGELOG.md`,
  `docs/architecture.md`, and ADR-0049.

**Patterns to follow:**

- The Graphviz preset and its tests: a preset whose program is missing, one not approved, one
  approved, and a fenced block.
- A Markdown document's pictures in an archive (`tests/it/zip.rs`), for pictures beside a tool's
  input.

**Decided:**

- A `.rtf` preset would never run. Under Spec-0022's rule, a preset yields an RTF file to Word,
  which is sure of it by its first bytes. Under Spec-0023's ranking, Word's claim by content wins
  over a preset's claim by name.
- The task for pictures starts from `main` as it is: it touches no claim. The presets' tasks
  touch what Spec-0023 changes (`Converter::converts`, `tests/it/convert.rs`). Merge `main` into
  the branch once it has Spec-0023.
- A preset for each format, not one `Pandoc` preset. A preset's name is its format's name on the
  card and in `--help`, and one command can't give `--from` for each extension.
- The approval of the pandoc presets is the program's name. The other presets keep theirs, so an
  autosave file that approves `graphviz` still does. Record the choice in ADR-0049, or in an ADR
  of its own.
- D2 reads local files and stays off the network (the owner, 2026-12-10). The strict form,
  `--allow-local-files=false`, fails every diagram that has an import or a local icon.
- No task draws `data:` pictures: a document draws them already (see Evidence). The review said
  that it didn't, from a unit test of `picture.rs` that is about paths, and the owner added a task
  for them on that word. The task came out when the manual and a real notebook showed otherwise.
- pandoc's defaults stay: its stylesheet, its MathML and its highlighted code. clv draws them as
  well with the flags that turn them off as without (see Evidence).

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **AsciiDoc's first version.** pandoc 3.14 reads AsciiDoc. Find the first version that does,
  so the manual can say it. If Homebrew's pandoc is older, give `asciidoctor` an example table.
- 🟡 **d2 and a public address.** `--bundle=false` made no request to a listener on this machine.
  It was not tried against a public address.
- 🟡 **mandoc as a preset.** It is on macOS by default. A preset with `starts-with` for `.TH` and
  `.Dd` would claim a man page by its name, narrowed by its first bytes. Decide once Spec-0023 is
  `Done`.

## Tasks

- [x] **Pictures beside a tool's input** — a document that an external tool writes draws its
  pictures by path from beside the input: on disk, in an archive, never from a pipe, and never
  through a program. *Files:* `src/source/convert.rs`, `src/source.rs`, `tests/it/convert.rs`,
  `docs/usage.md`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --test it convert`.
- [ ] **The D2 preset** — the preset, its fence, its tests, samples, and the manual with its known
  differences. *Files:* `src/source/convert.rs`, `tests/it/convert.rs`,
  `tests/it/view_pager.rs`, `docs/usage.md`, `CHANGELOG.md`. *Verify:*
  `cargo test -j 2 --test it convert`, and `Manual: in kitty, with d2 installed, open a .d2 file
  and a Markdown file with a d2 block: each asks for approval, and A shows the diagram`.
- [x] **The pandoc presets** — the eight presets, the approval that they share, the card that
  names the format, their tests, samples, the manual and the ADR. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, `tests/it/view_pager.rs`, `docs/usage.md`,
  `docs/adr/`, `CHANGELOG.md`. *Verify:* `cargo test -j 2 --test it convert`, and
  `cargo test -j 2 --test it approve_tool`.
- [x] **The Weavon presets and the rule between two presets** — a Weavon preset for each of the
  eight formats, before pandoc's; the readiest of two presets shows a file; their tests with a
  fake `weavon`, the manual and ADR-0051; each command tried with a real `weavon`. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, `tests/it/view_pager.rs`, `docs/usage.md`,
  `docs/architecture.md`, `docs/adr/`, `CHANGELOG.md`. *Verify:*
  `cargo test -j 2 --test it approve_tool`, and a real `weavon` over the samples in the samples'
  `pandoc/` folder.
- [ ] **The examples** — LilyPond and LaTeX to PDF tables in the manual, each tried with its
  program installed. *Files:* `docs/usage.md`. *Verify:* `cargo test -j 2 --test docs`, and
  `Manual: in kitty, a .ly of several pages through the LilyPond table, and a .tex through the
  LaTeX to PDF table`.

## Done

- [x] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
  On the machine it was implemented on, `fmt` and clippy pass, and 4 tests fail with and without
  the change (the notes name them). `main`'s CI fails one of them too, at `5e8613a`. On macOS
  (arm64), after the rebase onto `284cfab`, `fmt`, clippy and every test pass, those 4 included.
- [x] Tests added, each seen failing without the change: name them.
  `the_presets_of_one_program_are_allowed_by_its_name` and
  `the_readiest_of_two_presets_is_the_first_of_those_as_ready` (`src/source/convert.rs`);
  `convert_a_document_a_tool_wrote_draws_the_pictures_beside_its_input`,
  `convert_a_document_a_tool_wrote_from_a_pipe_draws_no_picture_and_in_a_zip_the_zips`,
  `convert_fence_a_d2_block_is_drawn_once_d2_is_approved`,
  `approve_tool_a_d2_file_is_refused_then_drawn_by_the_presets_command`,
  `approve_tool_pandoc_once_shows_each_of_its_formats_by_its_own_command`,
  `approve_tool_a_pandoc_file_as_a_picture_is_said_once`,
  `approve_tool_a_table_takes_one_pandoc_presets_place_and_the_rest_still_ask` and
  `approve_tool_weavon_comes_before_pandoc_and_the_readiest_of_the_two_shows_a_file`
  (`tests/it/convert.rs`); `approve_tool_a_d2_file_asks_and_a_shows_its_diagram`,
  `approve_tool_a_on_one_pandoc_format_approves_pandoc_for_all`,
  `approve_tool_a_with_weavon_and_pandoc_installed_approves_weavon` and
  `approve_tool_a_on_a_dark_terminal_shows_the_document_on_dark_paper` (`tests/it/view_pager.rs`).
  The notes say what was reverted for each.
- [x] Manual: in kitty, a `.rst` with a picture beside it, a `.tex` and an `.ipynb` with a plot
  through pandoc: the first asks for approval, `A` shows it with its picture, and the others then
  show without a question, the notebook with its plot.
- [x] Manual: in kitty, a `.d2` file and a ` ```d2 ` block: each asks for approval first.
- [x] Manual: in kitty, with `weavon` and `pandoc` both installed, a `.rst` asks for `weavon`,
  and `A` shows it through Weavon. With `approve-tools = ["pandoc"]` alone, pandoc shows it.
- [x] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).
  `CHANGELOG.md`, `docs/usage.md`, `docs/architecture.md`, ADR-0049's addition and ADR-0051. It
  delivers none of README's Plans.

## Evidence

Measured on 2026-12-10, on Linux (x86_64), with pandoc 3.14 and d2 v0.11.0 from their release
archives, and clv built from `d1b882b`. `P` stands for
`pandoc --sandbox --standalone --to html`.

**pandoc**

- **Extensions.** `P x.mediawiki` and `P x.dbk` warned `Could not deduce format from file
  extension`, read the file as Markdown, and exited 0. `.rst`, `.tex`, `.latex`, `.textile`,
  `.wiki`, `.opml`, `.adoc`, `.asciidoc` and `.ipynb` were deduced.
- **Pictures.** `P --from rst a.rst` wrote `<img src="pic.png">` and `<img src="sub/fig.png">`.
  clv drew both from the HTML file on disk. Through a `[tool.reStructuredText]` table, clv drew
  neither, and showed their `alt` text.
- **A notebook's plot.** `P --from ipynb` wrote `<img src="f40493e0….png">`, a file that exists
  nowhere. With `--embed-resources` it wrote `<img src="data:image/png;base64,…">`, and left a
  picture by path as it was, with a warning. clv drew the 14 plots of the samples'
  `pdsh-simple-line-plots.ipynb` from that HTML.
- **The samples.** The presets' command, run over the 24 files of their formats in the samples'
  `pandoc/` folder, wrote 21 of them. `docbook/bochs-development.dbk` failed on an entity of its
  DTD (exit 44). Two AsciiDoc files failed on an `include::` (exit 99): one names Antora's
  resource ids, and `git/git-commit.adoc` includes files beside it, which `--sandbox` refuses.
- **Math.** pandoc's default wrote MathML. clv drew a fraction, an integral and a sum, on light
  and dark paper. `--math-method=mathjax` showed TeX's source.
- **The stylesheet.** With pandoc's default stylesheet and with `-M document-css=false`, clv drew
  the same page but for a centered title, on light and dark paper.
- **Code.** A `.. code:: mermaid` block was drawn as a diagram, with pandoc's highlighting and
  with `--syntax-highlighting=none`. clv showed no colors in a Python block either way.
- **Includes.** Under `--sandbox`, `.. include:: other.rst` and `\input{part}` were left out with
  a warning, and pandoc exited 0. An AsciiDoc `include::other.rst[]` failed the file: exit 99,
  `File 'other.rst' not found in resource path`.
- **Time.** 0.13 s for a file of 20 lines.
- **The network** (2026-12-11). A `.rst` named a picture at `http://127.0.0.1:18475/pic.gif`,
  where a listener logged its requests, and the command added `--embed-resources`. With
  `--sandbox`, pandoc made no request, and warned `Could not fetch resource`. Without it, pandoc
  made one, and embedded the picture.

**Weavon**

Measured on 2026-12-11, with the release's `weavon-v0.3.0-x86_64-unknown-linux-gnu`
(`weavon 0.3.0 (compatible with Pandoc 3.14)`), and clv built from `d87d8b6`.

- **The samples.** The Weavon presets' command, over the same 24 files, wrote HTML to stdout for
  20, in 0.04 s to 0.1 s each. It failed the three that pandoc fails, with the same messages and
  exit statuses. It also failed `latex/lshort-math.tex`, which pandoc reads: exit 64, `unexpected
  end of input, expecting \end{listing}`. So it reads each of the eight formats.
- **Includes.** Under `--sandbox`, `.. include::` and `\input{part}` were left out with a warning,
  exit 0. An AsciiDoc `include::` failed the file, exit 99, as pandoc's does. Without
  `--sandbox`, each was read.
- **The network.** With the same listener, Weavon made no request, with `--sandbox` or without.
  Without it, Weavon warned that `network access is not available`.
- **A notebook's plots.** `--embed-resources` wrote the 14 plots of
  `pdsh-simple-line-plots.ipynb` as `data:image/png` pictures.
- **Math and the stylesheet.** For `causation-learning-theory.tex`, Weavon wrote MathML (618
  `<math>` elements, pandoc 638) and pandoc's stylesheet.
- **Through clv.** With `weavon` alone on `PATH` and approved, clv showed the 20 files' first
  pages, their plots and math drawn. With both programs on `PATH` and approved,
  `lshort-math.tex` failed with Weavon's message. With `pandoc` alone approved, pandoc showed
  it. With neither approved, clv asked for `weavon`.

**LilyPond and Tectonic**

Measured on 2026-12-11, with LilyPond 2.24.4 (`lilypond-2.24.4-linux-x86_64.tar.gz`) and
Tectonic 0.15.0 (its `x86_64-unknown-linux-musl` build), from their release archives, and clv
built from `d87d8b6`. The tables are the manual's, copied from `docs/usage.md`.

- **LilyPond's names.** `lilypond -o out/x` wrote `out/x.pdf`, and `-o out/x.pdf` wrote
  `out/x.pdf.pdf`. `-o -` wrote a file named `-.pdf`, and nothing to stdout. So the table moves
  `$2.pdf` to `{out}` with `sh`.
- **Pages.** A score of 240 bars, with `--pdf`, was one PDF of 3 pages, and clv showed the 3.
  With `--svg`, the same score was `x-1.svg`, `x-2.svg` and `x-3.svg`.
- **Safe mode.** `lilypond -dhelp` says that `safe` "has been removed; using this option results
  in an error".
- **Tectonic's names.** `tectonic -o <dir> <file>` wrote `<dir>/<stem>.pdf`, and refused a
  directory that doesn't exist. From stdin (`-`), it names its output `texput`. So the table moves
  the one PDF in `{out}`'s directory to `{out}`.
- **Tectonic's first run** downloaded 43 MB into `$XDG_CACHE_HOME/Tectonic`, and took 15 s for
  `small2e.tex`. After it, a file took 1.1 s to 2.3 s, and `sample2e.tex` downloaded 20 more files
  on its first run.
- **Through clv.** A one-page score, the score of 3 pages, `small2e.tex`, `sample2e.tex` (3 pages)
  and a `.tex` with a `\input` and a PNG beside it each showed, in 1.2 s to 3.6 s. The PNG and the
  included text were on the page. A score and a `.tex` in a zip showed too. No file was left
  beside an input. With `lilypond` not on `PATH`, clv said `sh failed (exit status 127): sh: 1:
  lilypond: not found`. `--help` names `sh` as both tables' program.

**D2**

- **Output.** `d2 a.d2 -` wrote 12,422 bytes of SVG to stdout in 20 ms, and exited 0, with
  warnings on stderr. A syntax error exited 1 with the line and the reason.
- **The network.** A diagram named an icon at `http://127.0.0.1:18473/pic.png`, where a listener
  logged its requests. By default d2 refused the private address and exited 1. With
  `--allow-private-network` it made one request and embedded the picture. With `--bundle=false`
  added, it made none, left the address in the SVG, and exited 0.
- **Local files.** `icon: ./pic.png` was embedded as a `data:` picture, with `--bundle=false`
  too, and clv drew it. `icon: /etc/hostname` was read and refused as no image. `...@imp`
  imported `imp.d2`. With `--allow-local-files=false`, the icon and the import each failed the
  diagram, exit 1. A relative icon that is missing failed it too.
- **Several boards.** A diagram with a layer and a scenario failed: `multiboard output cannot be
  written to stdout`. `--target=` drew its root board. For a diagram with one board, `--target=`
  changed nothing.
- **Text.** The SVG has three `@font-face` rules with `data:font/woff2` fonts, and no
  `<foreignObject>`. clv drew its text in a serif font. Labels in boxes, a table and the edges'
  labels read well. A Markdown label read `Somebold text and alink`.

## Changelog

- 2026-12-09 — Draft (from the lead's brainstorm with the owner, for review).
- 2026-12-10 — Ready: both blocking questions answered by running pandoc and d2 (Evidence). One
  `Pandoc` preset became a preset for each format with one approval, so "a preset for each pandoc
  format" left Out of scope. RTF dropped: Word shows it. Two tasks added, for pictures beside a
  tool's input and `data:` pictures. D2 takes `--bundle=false --target=`. Weavon went from a
  requirement to a question to keep in mind. The questions on pandoc's math and on
  `document-css` are answered: its defaults stay (spec-update).
- 2026-12-10 — Implementing ([notes](0024-ship-more-external-tools-pandoc-and-d2-impl-20261210_1819.md)).
- 2026-12-10 — The samples go where the samples' repository has them, `tools/` and `pandoc/`,
  not in a folder for each format at its top: the owner pushed them after the review.
- 2026-12-10 — The task for `data:` pictures came out, with its requirement, its open question
  and its Done item: a document draws them already. The review was wrong to say otherwise.
- 2026-12-10 — Found while implementing, and kept in the
  [notes](0024-ship-more-external-tools-pandoc-and-d2-impl-20261210_1819.md): d2 writes a diagram
  of several boards to stdout without `--target=` when the diagram is animated, so "d2 refuses"
  holds for a plain diagram alone. The pandoc presets take 30 s, since pandoc took 8 s for a
  sample. `A` on a pandoc format's card says `pandoc approved`. The presets were built before
  `main` had Spec-0023. The examples' task waits: its programs are not on the machine.
- 2026-12-10 — Rebased onto `main`, which has Spec-0023: a preset now claims a file by its name.
  `main` held another `Ready` version of this spec (`2ebe916`), with one `Pandoc` preset, a
  Weavon preset, a rule between two presets and a preset's hint. This version took its place.
  The owner has still to say whether those three come back.
- 2026-12-10 — The owner's answer: pandoc keeps the commands that were tried, D2 keeps local
  files, and Weavon gets presets of its own, before pandoc's. A requirement and a task for them,
  with the rule between two presets
  ([ADR-0051](../adr/0051-of-two-presets-for-a-file-the-readiest-runs.md)). The hint stays out.
  The title names Weavon again.
- 2026-12-11 — The real Weavon 0.3.0 read each of the eight formats with the presets' command
  (Evidence), so each keeps its preset. It fails one LaTeX sample that pandoc reads, which the
  manual now says. pandoc's `--sandbox` kept it off the network: that open question is answered.
- 2026-12-11 — `lilypond --pdf` writes a score of any length as one PDF, so the manual's LilyPond
  table is for any score, not for a one-page score alone (the owner). Task 4's Verify says so.
- 2026-12-11 — The checks in kitty passed, and a bug that they found is fixed: on a dark
  terminal, the document that `A` showed was on light paper
  ([notes](0024-ship-more-external-tools-pandoc-and-d2-impl-20261210_1819.md#the-checks-in-kitty)).
  Rebased onto `main` at `284cfab`, which has Spec-0023 Done.
- 2026-12-11 — Done.
