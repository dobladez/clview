# Spec-0024: Ship more external tools: pandoc, Weavon and D2

- **Status:** Ready
- **Date:** 2026-12-09
- **Related:** [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md), which made
  external tools and the Graphviz, PlantUML and Typst presets;
  [ADR-0049](../adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md) (presets run
  only once approved); [ADR-0037](../adr/0037-what-is-beside-a-held-file-is-read-from-its-holder.md)
  (what is beside a held file is read from its holder);
  [Spec-0023](0023-choose-a-files-backend-by-what-its-claim-rests-on.md), which changes how a
  preset's claim is ranked; [External tools](../usage.md#external-tools); the backlog's
  [More diagram languages](../backlog.md#more-diagram-languages) and
  [More documents](../backlog.md#more-documents). It delivers none of README's Plans.

## Summary

Spec 0022 ships three presets: Graphviz, PlantUML and Typst. Each one runs only after the reader
approves it, and only where its program is installed. This spec adds three more presets. pandoc and
Weavon, a pandoc in Rust, show the document formats that clv doesn't show by itself. D2 shows its
diagrams and its fenced blocks. Weavon gets a preset of its own, so a reader can keep pandoc's own
`pandoc` command and still use Weavon. When two presets claim a file, clv takes the one that is
installed and approved. A preset can also carry a hint, which the "not installed" card and `--help`
show: pandoc's says that Weavon shows the same files. A tool's HTML now gets the pictures beside
its file, as an Org document's does. LilyPond and LaTeX don't fit a preset yet, so the manual gets
an example table for each instead.

## Requirements

### A tool's output finds the pictures beside its file

- clv gives the output of an external tool what is beside the tool's input: the input's directory
  on disk, or the archive that holds it. This is what clv gives an Org document's HTML
  (`org.rs`'s `on_disk`). So an `<img src="fig.png">` in pandoc's HTML is drawn from beside the
  `.rst` file.
- The output stays marked as made by a program. So a picture or a block that needs an external tool
  is still not drawn in it, as the manual says now.
- This holds for every external tool, the reader's own tables too.

### pandoc

- A preset named `Pandoc`, with the program `pandoc`, that shows the formats that pandoc reads and
  clv doesn't:
  - reStructuredText (`.rst`);
  - LaTeX (`.tex`, `.latex`);
  - Textile (`.textile`);
  - MediaWiki (`.mediawiki`, `.wiki`);
  - Jupyter notebooks (`.ipynb`);
  - DocBook (`.dbk`);
  - OPML (`.opml`);
  - AsciiDoc (`.adoc`, `.asciidoc`), only if pandoc's current release reads it (see the open
    questions).
- RTF isn't among them: the Word backend shows RTF.
- It never takes a format that another backend shows: Markdown, Org, RTF, Word, epub, HTML and
  Typst stay where they are.
- It runs `pandoc --sandbox --standalone --to html {in}`, with a time of 20 s. pandoc picks the
  input format by the extension. `--sandbox` keeps pandoc from reading any file but its input, or
  the network.
- pandoc reads a file whose extension it doesn't know as Markdown, and says nothing. So the preset
  lists an extension only if a real pandoc reads a sample of it as its format, not as Markdown.
- The HTML goes to the backend that shows HTML, as any external tool's output does.
- pandoc writes math in its default way, as text. `--mathml` is not used.

### Weavon

- A preset named `Weavon`, with the program `weavon`, after `Pandoc` in the list of presets.
- It runs `weavon --compat=pandoc --sandbox --standalone --to html {in}`, with a time of 20 s.
  `--compat=pandoc` makes Weavon take pandoc's arguments, as it does when it runs as `pandoc`.
- It lists the extensions of the Pandoc preset that a real `weavon` reads, each checked on a sample
  as for pandoc. The manual lists the extensions it leaves out.
- `weavon setup --as-pandoc` links a `pandoc` command to Weavon. Then the Pandoc preset runs Weavon,
  and that works too. The manual says so.

### When two presets claim a file

- Two presets can match a file as well as each other: Pandoc and Weavon both match `.rst`. Of
  those, clv takes the first whose program is installed and that the reader approved. If none is
  both, clv takes the first whose program is installed. If none is installed, clv takes the first.
- So with both installed, `--approve-tools weavon` alone makes Weavon show the files, and approving
  both makes Pandoc show them.
- A reader's own table matches as it does now: one that matches as much as a preset wins over it.
- A fenced block goes to the first tool whose `fences` name its language, as now. Neither Pandoc
  nor Weavon has fences.

### A preset's hint

- A preset can carry a hint: one sentence that helps the reader get its program. A config never
  sets a hint.
- The "not installed" card shows the hint as a paragraph, before "Install it, then press "r"".
- `--help` shows each preset's hint under the external tools table, after the preset's name:
  `Pandoc: Weavon, a pandoc in Rust, shows these files too (its preset is Weavon).`
- `Tabled` (`src/source.rs`) gets a list of notes, which the viewer writes after the rows. Each note
  goes through `printable`, and the viewer wraps it within the table's width. The viewer knows no
  format: it writes what the backend gives.
- The Pandoc preset's hint names Weavon. The Weavon preset's hint names pandoc. The wording follows
  `CONTRIBUTING.md`'s "Writing" rules.

### D2

- A preset named `D2`, with the program `d2`, for `.d2` files and ` ```d2 ` fenced blocks. It
  writes SVG, which the SVG backend draws.
- It runs `d2 --bundle=false --allow-local-files=false --stdout-format svg {in} -`, with a time of
  20 s:
  - `-` as the output makes `d2` write to stdout, in the format of `--stdout-format`.
  - `--bundle=false` keeps `d2` from fetching remote pictures to put them in the SVG. A remote icon
    stays a link in the SVG, and the SVG backend doesn't fetch it, so the icon is blank.
  - `--allow-local-files=false` keeps a diagram from reading imports and local pictures. `d2`'s
    manual says to turn it off for untrusted diagrams.
- The manual says that remote icons and imports don't show, and gives a table of the reader's own
  that allows them, as it does for PlantUML's `!include`.

### Examples in the manual, not presets

- **LilyPond** (`.ly`): `lilypond` writes one file for each page, with names that it chooses.
  An external tool takes one output, so the manual gives a table for a one-page score, as an
  example.
- **LaTeX to PDF** (through `tectonic` or `latexmk`): it is slow, and the install is large. The
  manual gives a table as an example. The pandoc preset already shows `.tex` as HTML.
- **mandoc** stays an example, as spec 0022 left it (see the open questions).

### Each preset

- It runs only after the reader approves it (`A`, `--approve-tools`, `approve-tools`), as the
  other presets do.
- A missing program gets the "not installed" notice card.
- It is in `--help`'s table of external tools, and in `--generate-config`'s template. The template
  shows no hint: its comments are checked line by line (`src/view/mod.rs`).
- It has samples in `clview-samples/tools/`, and entries in `samples.toml`.

## Out of scope

- **Search in a drawing's text.** clv doesn't search an SVG's text, so Graphviz, PlantUML and D2
  drawings have no text to search, while a Typst PDF has. Reading an SVG's `<text>` for a search
  is a feature of the SVG backend, and a spec of its own.
- **A preset for each pandoc format, each with its own name.** One `Pandoc` preset is enough
  unless the reader needs to approve formats one by one.
- **Chains**, such as pandoc's LaTeX through Typst. Spec 0022 forbids a tool's output going to
  another tool.
- **A hint in a reader's own table**, and a hint for Graphviz, PlantUML or Typst. Only Pandoc and
  Weavon get one now.
- **Weavon's native mode.** The preset uses `--compat=pandoc`, so it gets pandoc's arguments and
  output. Weavon's own options are for a table of the reader's own.

## Approach

**Files:**

- `src/source/convert.rs`: `presets()` and `presets_written()`, beside Graphviz, PlantUML and
  Typst; `shown()`, which hands the output to its backend; `converted()` and `chosen()`, which
  pick the tool; `uninstalled()`, the card; `tabled()`, the `--help` table.
- `src/source/org.rs`: `opened()` and `on_disk()` show how to give an output what is beside its
  input.
- `src/source.rs`: `Tabled`, which gets its notes.
- `src/view/mod.rs`: `laid_out()`, which writes `Tabled`, and the template's check.
- `tests/it/convert.rs` and `tests/it/view_pager.rs`: fake `pandoc`, `weavon` and `d2` scripts, as
  the tests of spec 0022 fake `dot`.
- `docs/usage.md`'s External tools section, `docs/architecture.md` if it names `Tabled`'s fields,
  the CHANGELOG, and an ADR for the rule between two presets.

**Patterns to follow:**

- The Graphviz preset and its tests: a preset whose program is missing, one not approved, one
  approved, and a fenced block.
- The PlantUML preset's `env` and its paragraph in the manual: a preset kept from reading files,
  and the table that allows them.
- A Markdown document's pictures in a zip (`tests/it/zip.rs`), for a tool's output in an archive.

**Decided:**

- A tool's output gets what is beside its input, as Org's HTML does
  ([ADR-0037](../adr/0037-what-is-beside-a-held-file-is-read-from-its-holder.md)). No `--embed-resources`
  for pandoc: it would need pandoc to read the pictures, which `--sandbox` forbids.
- Weavon is a preset of its own, not only a hint. A reader can keep pandoc's own `pandoc`, and run
  Weavon too, without `--as-pandoc`'s link.
- Between two presets that claim a file, an installed and approved one wins, then an installed one,
  then the first. Record it in a new ADR, with the alternatives: the first preset always (Weavon
  would never run), and the order of the config's `approve-tools` (it is a set, not an order).
- D2 runs offline as far as its flags allow, and reads no local file, as PlantUML's preset does.
- The hint is on the card and in `--help`, never in the template.
- The times: 20 s for Pandoc, Weavon and D2.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **After Spec-0022.** Spec-0022 is still `Implementing`, with its manual checks open. Start
  this spec once it is `Done`.
- 🟡 **Spec-0023's ladder.** If Spec-0023 lands first, each preset may be a claim of its own on the
  ladder. Then the rule between two presets must still hold: check `--which` on an `.rst` with both
  installed.
- 🟡 **AsciiDoc.** Keep `.adoc` and `.asciidoc` only if `pandoc --list-input-formats` lists
  `asciidoc` in pandoc's current release. Else leave them out, and give `asciidoctor` an example
  table in the manual.
- 🟡 **The flags, on the real programs.** `d2`'s `--allow-local-files` and `--stdout-format` come
  from its current manual. Weavon's `--compat=pandoc` comes from its README. Check each on the
  version that Homebrew installs, and say the versions in the ADR.
- 🟡 **Weavon's coverage.** Its README says that it reads 56 formats, and doesn't list them. The
  Weavon task lists those of the Pandoc preset that it doesn't read.
- 🟡 **mandoc as a preset.** It is on macOS by default. A preset with `starts-with` for `.TH` and
  `.Dd` would claim a man page by content and name. Decide after spec 0023's ladder.

## Tasks

- [ ] **Pictures beside a tool's output** — `shown()` gives the output what is beside its input, on
  disk or in an archive; the manual's paragraph on pictures in a tool's output. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, `docs/usage.md`. *Verify:*
  `cargo test -j 2 --test it convert`, with a table whose `sh` writes HTML with an `<img>` beside
  the file, and in a zip.
- [ ] **The Pandoc preset and its hint** — the preset, each extension checked against a real pandoc
  on a sample; `Tabled`'s notes and the card's hint paragraph; its tests, samples, and the manual.
  *Files:* `src/source/convert.rs`, `src/source.rs`, `src/view/mod.rs`, `tests/it/convert.rs`,
  `docs/usage.md`. *Verify:* `cargo test -j 2 --test it convert`, and `clv --help` at 80 columns
  shows the note under the table.
- [ ] **The Weavon preset and the rule between two presets** — the preset, its extensions checked
  against a real `weavon`; an installed and approved preset winning; the ADR. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, `docs/usage.md`, `docs/adr/`. *Verify:*
  `cargo test -j 2 --test it convert`, with fake `pandoc` and `weavon`: each missing, each approved
  alone, and both.
- [ ] **The D2 preset and the examples** — the preset, its fence, its tests, samples, and the
  manual; LilyPond and LaTeX tables in the manual, tried on this Mac. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, `docs/usage.md`. *Verify:*
  `cargo test -j 2 --test it convert`, `cargo test -j 2 --test docs`, and
  `Manual: in kitty, a .d2 file and a d2 block in Markdown`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Manual: in kitty, a `.rst` with a picture beside it, a `.tex` and an `.ipynb` through pandoc,
  and through Weavon with only `weavon` approved; a `.d2` file and a ` ```d2 ` block; each one asks
  for approval first.
- [ ] Manual: with `pandoc` off `PATH`, a `.rst`'s card shows the hint that names Weavon.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-09 — Draft (from the lead's brainstorm with the owner, for review).
- 2026-12-10 — Ready: pictures beside a tool's output and D2's flags decided; RTF dropped; a Weavon
  preset, the rule between two presets and a preset's hint added (spec-update).
