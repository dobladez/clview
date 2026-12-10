# Spec-0023: Choose a file's backend by what its claim rests on, and say why

- **Status:** Ready
- **Date:** 2026-12-09
- **Related:** [ADR-0039](../adr/0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md)
  (a sure claim wins over a loose one, which this replaces);
  [ADR-0049](../adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md) and
  [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md), whose rule that a
  preset yields to a backend sure of the file this removes;
  [Backends](../architecture.md#backends) and [External tools](../usage.md#external-tools). It
  delivers none of README's Plans.

## Summary

clv gives a file to a backend in two steps. First it takes the first backend in `source::BACKENDS`
that is sure of the file. If none is sure, it takes one that finds a loose mark
([ADR-0039](../adr/0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md)).
Spec 0022 added a special case on top: a preset external tool yields to any backend that is sure
of the file, and a reader's own tool never yields. That case lets a Word 97-2003 template named
`.dot` go to Word, and a text `.dot` go to Graphviz. The rule works, but it is hidden: the reader
can't see it, and the order of `BACKENDS` still settles every other tie. This spec makes each
claim say what it rests on, picks the strongest, and lets the reader see why a file went where it
went.

## Requirements

### A claim says what it rests on

- Each backend's claim on a file says its basis. From the strongest to the weakest:
  1. **Config**: a reader's own `[tool.<Name>]` table. The reader wrote it, so it wins over what
     clv sees in the bytes. A reader who wants it narrower gives it `starts-with`.
  2. **Format content**: bytes that only this format has, at a fixed place or in a structure.
     Examples are `%PDF-` at byte 0, a zip with `ppt/` or `word/` in it, a PNG's signature, `{\rtf`,
     an `<svg>` root, and the first line of a Mermaid diagram.
  3. **Container and name**: a signature that many formats share, and a name that says which.
     Examples are an OLE compound file named `.dot` or `.xls`, and a zip named `.docx` or `.epub`.
  4. **Name**: an extension, with "the file is text" where the backend asks for it. Examples are a
     preset's `.dot` or `.typ`, `.md`, `.csv`, and `.tga`, which has no signature.
  5. **Container alone**: a signature that many formats share, and nothing else. Examples are `PK`
     for the zip backend, and gzip, bzip2 or xz for the tar backend.
  6. **Mark**: bytes that other formats can hold too, such as a PDF header past byte 0.
- The strongest claim wins. Among claims of format content, one whose name agrees wins over one
  whose name doesn't. Then the order of `source::BACKENDS` settles what is left.
- A file that names its own format in its text, as an Emacs mode line (`-*- org -*-`) does, claims
  at the name level, not as format content. So a `.md` file with an Org mode line stays Markdown:
  both claims are names, and the order gives it to the documents' backend, as the owner chose on
  2026-11-18 (`tests/it/org.rs`).
- A preset external tool is an ordinary backend that claims by name, or by format content where it
  has `starts-with`. The rule "a preset yields to a backend sure of the file" goes away, because
  the ladder gives the same result.

### The reader sees why

- `clv --which FILE…` prints, for each file, every backend that claims it, with the basis of each
  claim, and marks the one chosen. It opens nothing and runs no external tool. For example:

  ```
  template.dot
    Word 97-2003   container and name (OLE compound file, .dot)   chosen
    Graphviz       name (.dot)
  ```

- In the pager, when more than one backend claims a file, the status line says once, when the
  file opens, which backend won and why. An example is
  `Word 97-2003, by its container and name, over Graphviz`. When only one backend claims the
  file, the pager says nothing more than today.
- A file in an archive is said by its path in the archive, as clv's other messages say it.
- Everything that `--which` and the status line print goes through `printable`.

### Nothing else changes

- Every file in `tests/` and in the samples (`clview-samples`, `samples.toml`) goes to the same
  backend as before, unless the ADR lists why not. The inventory below expects none to change.

## Out of scope

- **A per-run override (`--as NAME`) and a config section that maps extensions to backends.**
  Both are option 4 of the brainstorm. They can come later as the escape hatch, ranked as config.
- **Fenced blocks.** A block goes to the first backend that lists its language
  ([ADR-0032](../adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)). The
  same ladder could rank two backends that list one language, but this spec leaves blocks as they
  are.
- **Weights or priority numbers.** ADR-0039 rejected them: a number means nothing without the
  others beside it. Pairwise "X overrides Y" rules are rejected too: a backend would name another,
  against [CONTRIBUTING's rule](../../CONTRIBUTING.md#rules).
- **New presets** (pandoc, D2). Those are [Spec-0024](0024-ship-more-external-tools-pandoc-and-d2.md).

## Approach

**Files:**

- `src/source.rs`: `Backend::opens` and `Backend::opens_loosely` become one method that returns a
  claim with its basis and a short reason, or none. `source::opener` ranks the claims. Its callers
  stay as they are: `src/source.rs`, `convert.rs`, `epub.rs`, `gridcraft.rs`, `later.rs`,
  `mermaid.rs`, `org.rs`, `pdfcraft.rs`, `tar.rs`, `zip.rs` and `src/view/mod.rs`.
- `src/source/*.rs`: each backend's claim says its basis, branch by branch (the inventory below).
- `src/source/convert.rs`: `Converter::converts` loses the `yields` rule.
- `src/view/mod.rs` and `src/args.rs`: the `--which` option. The core prints what the contract
  gives, and names no backend.
- `src/view/pager.rs`: the status line's reason, for a file that more than one backend claims.
- `docs/adr/`: a new ADR that supersedes ADR-0039, with the inventory as its evidence.

**The inventory**, made on 2026-12-10 at `d1b882b`, in the order `source::BACKENDS` asks them
(`src/source.rs:73`):

| Backend | What it checks | Basis |
|---|---|---|
| External tools | extensions, and `starts-with` (`convert.rs`, `opens`) | a reader's own table: config. A preset: name, or format content with `starts-with` |
| SVG | an `<svg>` root, gzipped too; the name where the root isn't seen, or in UTF-16 (`svg.rs`, `is_svg`) | format content; name |
| Mermaid | `.mermaid` and text; `.mmd` and a diagram's first line (`mermaid.rs`, `opens`) | name; format content |
| tar | the gzip, bzip2 or xz signature; a `ustar` header (`tar.rs`, `opens`) | container alone; format content |
| Presentations | a zip with `ppt/`; a zip or OLE file named `.pptx`, `.ppt` or `.pps` (`deckcraft.rs`, `Kind::of`) | format content; container and name |
| Documents | `{\rtf`, a zip with `word/` or an ODT mimetype, the start of HTML; a zip named `.docx` or `.odt`, an OLE file named `.doc` or `.dot`; text named `.md` or `.html` (`wordcraft.rs`, `Kind::of`) | format content; container and name; name |
| Org | text named `.org`; an Emacs mode line (`org.rs`, `opens`) | name; name (the file names itself) |
| Spreadsheets | a zip with `xl/` or an ODS mimetype; a zip or OLE file named `.xlsx` or `.xls`; text named `.csv`, `.tsv` or `.tab` (`gridcraft.rs`, `Kind::of`) | format content; container and name; name |
| Ebooks | a zip with an `epub` mimetype stored first; a zip named `.epub` (`epub.rs`, `opens`) | format content; container and name |
| PDF | `%PDF-` at byte 0; past it (`pdfcraft.rs`, `opens_loosely`) | format content; mark |
| Images | a signature; `.tga` by its name (`image.rs`, `NAMED`) | format content; name |
| zip | `PK` (`zip.rs`, `opens`) | container alone |

What the ladder does with it:

- A Word template `.dot` (container and name) beats Graphviz's `.dot` (name), as today.
- A pptx with `ppt/`, named `.docx`, is a presentation (format content over container and name),
  as today.
- A zip whose first file is a stored PDF stays a zip (container alone over mark), as ADR-0039 wants.
- A preset that claims `.1.gz` by name would beat the tar backend's bare gzip. Today it yields. No
  shipped preset has such an extension.
- A zip that holds both `ppt/` and `word/` is a tie of format content: the name, then the order,
  settles it, as the order does today.

**Patterns to follow:**

- ADR-0039's evidence section: prior art from WHATWG MIME Sniffing, shared MIME-info and Apache
  Tika, which all let content at a fixed place outweigh a name.
- `source::tests::a_backend_sure_of_a_file_wins_over_one_that_finds_a_mark_in_it`, which picks
  among fake backends: the ranking's unit tests grow from it.
- `--help`'s external tools table (`Backend::tabled`, `view::laid_out`) for a table that the core
  lays out from what backends give.

**Decided:**

- Options 3 and 5 of the brainstorm of 2026-12-09: the owner chose them.
- The six-level ladder, with "container" as its own idea (owner, 2026-12-10).
- A reader's own table outranks format content (owner, 2026-12-10).
- A `.md` with an Org mode line stays Markdown: a file that names itself claims at the name level
  (owner, 2026-12-10, keeping the choice of 2026-11-18).
- The pager says the reason only when more than one backend claims the file (owner, 2026-12-10).
- "The file is text" is part of a name claim, not format content.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🟡 **Graphviz's `starts-with`.** `digraph`, `graph` and `strict` would make Graphviz claim by format
  content, but a comment before them breaks it. Leave it out unless a file shows a need.
- 🟡 **The status line's words.** "Word 97-2003, by its container and name, over Graphviz" is a first
  try. Keep the winner's name first, so a narrow status line keeps it.

## Tasks

- [ ] **Claims with a basis** — the contract's claim type, `opener` ranking it, each backend's claim
  saying its basis, the preset rule removed, the ranking's unit tests with fake backends, and the
  ADR that supersedes ADR-0039. Every existing test passes unchanged. *Files:* `src/source.rs`,
  `src/source/*.rs`, `docs/adr/`. *Verify:* `cargo test -j 2`, the `.dot` tests of spec 0022 and
  `org.rs`'s `a_mode_line_says_org_whatever_the_name_and_through_a_pipe` among them.
- [ ] **`--which`** — the option, its output, and its tests: a Word `.dot`, a Graphviz `.dot`, a
  docx, a zip holding a stored PDF, a file in an archive, and a name that needs `printable`.
  *Files:* `src/view/mod.rs`, `src/args.rs`, `tests/it/view.rs`. *Verify:*
  `cargo test -j 2 --test it which`.
- [ ] **The pager's reason** — the status line for a file that more than one backend claims, and
  nothing for one that a single backend claims. *Files:* `src/view/pager.rs`,
  `tests/it/view_pager.rs`. *Verify:* `cargo test -j 2 --test it claimed`.
- [ ] **The docs** — usage (how clv picks a backend, `--which`, and the status line), architecture's
  Backends, CHANGELOG. *Files:* `docs/`. *Verify:* `cargo test -j 2 --test docs`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Every file in the samples goes where it went before, or the ADR lists why not.
- [ ] Manual: in kitty, `clv --which` on a Word `.dot`, a Graphviz `.dot`, a docx and a zip
  says what this spec says. Opening the Word `.dot` in the pager says it won over Graphviz;
  opening a PNG says nothing more than today.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-09 — Draft (from the lead's brainstorm with the owner, for review).
- 2026-12-10 — Ready: the inventory made, the ladder given a container level, the config, the Org
  mode line and the pager's reason decided with the owner (spec-update).
