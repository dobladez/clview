# Spec-0024: Ship more external tools: pandoc and D2

- **Status:** Draft
- **Date:** 2026-12-09
- **Related:** [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md), which made
  external tools and the Graphviz, PlantUML and Typst presets;
  [ADR-0049](../adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md) (presets run
  only once approved); [Spec-0023](0023-choose-a-files-backend-by-what-its-claim-rests-on.md), which
  changes how a preset's claim is ranked; [External tools](../usage.md#external-tools); the
  backlog's [More diagram languages](../backlog.md#more-diagram-languages) and
  [More documents](../backlog.md#more-documents). It delivers none of README's Plans.

## Summary

Spec 0022 ships three presets: Graphviz, PlantUML and Typst. Each one runs only after the reader
approves it, and only where its program is installed. This spec adds two more presets. The first is
pandoc, for the document formats that clv doesn't show by itself. The second is D2, for its
diagrams and its fenced blocks. Weavon, a pandoc in Rust, can install a `pandoc` command that
takes pandoc's arguments, so the pandoc preset serves both. LilyPond and LaTeX don't fit a preset
yet, so the manual gets an example table for each instead.

## Requirements

### pandoc

- A preset named `Pandoc`, with the program `pandoc`, that shows the formats that pandoc reads and
  clv doesn't. The candidates are:
  - reStructuredText (`.rst`);
  - LaTeX (`.tex`, `.latex`);
  - Textile (`.textile`);
  - MediaWiki (`.mediawiki`, `.wiki`);
  - RTF (`.rtf`);
  - Jupyter notebooks (`.ipynb`);
  - DocBook (`.dbk`);
  - OPML (`.opml`);
  - AsciiDoc (`.adoc`, `.asciidoc`), if the pandoc version reads it (see the open questions).
- It never takes a format that another backend shows: Markdown, Org, Word, epub and HTML stay
  with their backends.
- It runs `pandoc --sandbox --standalone --to html {in}`. pandoc picks the input format by the
  extension. `--sandbox` keeps pandoc from reading any file but its input, or the network.
- The HTML goes to the backend that shows HTML, as any external tool's output does.
- `weavon`'s `pandoc` command works with the same preset. The manual says so.

### D2

- A preset named `D2`, with the program `d2`, for `.d2` files and ` ```d2 ` fenced blocks. It
  writes SVG, which the SVG backend draws.
- D2 can fetch icons over the network. The preset keeps it offline if `d2` has a way to do that
  (see the open questions).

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
- It is in `--help`'s table of external tools, and in `--generate-config`'s template.
- It has samples in `clview-samples/tools/`, and entries in `samples.toml`.

## Out of scope

- **Search in a drawing's text.** clv doesn't search an SVG's text, so Graphviz, PlantUML and D2
  drawings have no text to search, while a Typst PDF has. Reading an SVG's `<text>` for a search
  is a feature of the SVG backend, and a spec of its own.
- **A preset for each pandoc format, each with its own name.** One `Pandoc` preset is enough
  unless the reader needs to approve formats one by one.
- **Chains**, such as pandoc's LaTeX through Typst. Spec 0022 forbids a tool's output going to
  another tool.

## Approach

**Files:**

- `src/source/convert.rs`: `presets()` and `presets_written()`, beside Graphviz, PlantUML and
  Typst.
- `tests/it/convert.rs` and `tests/it/view_pager.rs`: fake `pandoc` and `d2` scripts, as the tests
  of spec 0022 fake `dot`.
- `docs/usage.md`'s External tools section, the CHANGELOG, and ADR-0049 if the reasons for a
  preset change.

**Patterns to follow:**

- The Graphviz preset and its tests: a preset whose program is missing, one not approved, one
  approved, and a fenced block.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🔴 **pandoc's pictures.** With `--sandbox`, pandoc reads no file but its input, so its HTML refers
  to pictures by path. Check that the HTML backend draws them from beside the file, as it does for
  Markdown. `--embed-resources` would need pandoc to read them, which the sandbox forbids.
- 🔴 **D2's command line.** Check that `d2` writes SVG to stdout (`d2 {in} -`) or to `{out}`, and
  whether it can be kept from fetching icons (for example by `--bundle` or an environment
  variable). If it can't be kept offline, the manual must say so.
- 🟡 **pandoc's math.** A LaTeX or reStructuredText formula comes out as MathML or as text. Check
  what the HTML backend draws of each, and pick `--mathml` or the default.
- 🟡 **AsciiDoc.** Check which pandoc version reads AsciiDoc. If it is too new, leave it out, or
  give `asciidoctor` its own example.
- 🟡 **mandoc as a preset.** It is on macOS by default. A preset with `starts-with` for `.TH` and
  `.Dd` would claim a man page by content and name. Decide after spec 0023's ladder.
- 🟡 **Weavon's coverage.** List the formats of the pandoc preset that weavon's `pandoc` doesn't read
  yet, so the manual can say so.

## Tasks

- [ ] **The pandoc preset** — the preset, its tests, samples, and the manual. *Files:*
  `src/source/convert.rs`, `tests/it/convert.rs`, `docs/usage.md`. *Verify:*
  `cargo test -j 2 --test it convert`.
- [ ] **The D2 preset** — the preset, its fence, its tests, samples, and the manual. *Files:* the
  same. *Verify:* the same, and `Manual: in kitty, a .d2 file and a d2 block in Markdown`.
- [ ] **The examples** — LilyPond and LaTeX tables in the manual, tried on this Mac. *Files:*
  `docs/usage.md`. *Verify:* `cargo test -j 2 --test docs`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Manual: in kitty, a `.rst`, a `.tex` and an `.ipynb` through pandoc (and through weavon's
  `pandoc`); a `.d2` file and a ` ```d2 ` block; each one asks for approval first.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-09 — Draft (from the lead's brainstorm with the owner, for review).
