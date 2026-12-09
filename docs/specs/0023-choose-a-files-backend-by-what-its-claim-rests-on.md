# Spec-0023: Choose a file's backend by what its claim rests on, and say why

- **Status:** Draft
- **Date:** 2026-12-09
- **Related:** [ADR-0039](../adr/0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md)
  (a sure claim wins over a loose one, which this would replace);
  [ADR-0049](../adr/0049-converters-run-the-readers-programs-and-presets-ask-first.md) and
  [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md), whose rule that a
  preset yields to a backend sure of the file this would remove;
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
  1. **The reader's config**: a reader's own `[tool.<Name>]` table, or another explicit choice
     of the reader's.
  2. **Content and name**: bytes at a fixed place or a structure, and a name that agrees. An
     example is Word's `.dot`: an OLE compound file and the name `.dot`.
  3. **Content**: bytes at a fixed place or a structure alone. Examples are `%PDF-` at byte 0,
     `PK` with `word/` in it, or a PNG's signature.
  4. **Name**: an extension, with or without "the file is text". An example is a preset's
     `.dot` or `.typ`.
  5. **Mark**: bytes that other formats can hold too, such as a PDF header past byte 0.
- The strongest claim wins. The order of `source::BACKENDS` settles only a tie at one level.
- A preset external tool is an ordinary backend that claims by name, or by content where it has
  `starts-with`. The rule "a preset yields to a backend sure of the file" goes away, because the
  ladder gives the same result.
- A reader's own table claims at level 1. A reader who wants it narrower gives it `starts-with`.

### The reader sees why

- `clv --which FILE…` prints, for each file, every backend that claims it, with the basis of each
  claim, and marks the one chosen. It opens nothing and runs no external tool. For example:

  ```
  template.dot
    Word 97-2003   content and name (OLE compound file, .dot)   chosen
    Graphviz       name (.dot)
  ```

- A file in an archive is said by its path in the archive, as clv's other messages say it.
- Everything that `--which` prints goes through `printable`.

### Nothing else changes

- Every file in `tests/` and in the samples (`clview-samples`, `samples.toml`) goes to the same
  backend as before, unless the spec's evidence shows that the old choice was wrong. Each change
  is listed in the ADR.

## Out of scope

- **A per-run override (`--as NAME`) and a config section that maps extensions to backends.**
  Both are option 4 of the brainstorm. They can come later as the escape hatch, ranked at level 1.
- **Fenced blocks.** A block goes to the first backend that lists its language
  ([ADR-0032](../adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)). The same ladder
  could rank two backends that list one language, but this spec leaves blocks as they are.
- **Weights or priority numbers.** ADR-0039 rejected them: a number means nothing without the
  others beside it. Pairwise "X overrides Y" rules are rejected too: a backend would name another,
  against [CONTRIBUTING's rule](../../CONTRIBUTING.md#rules).
- **New presets** (pandoc, D2). Those are a spec of their own.

## Approach

**Files:**

- `src/source.rs`: `Backend::opens` and `Backend::opens_loosely` become one method that returns a
  claim with its basis, or none. `source::opener` ranks the claims. `--which` needs the basis and
  a short reason as text.
- `src/source/*.rs`: each backend's `opens` says its basis. This is the bulk of the work.
- `src/source/convert.rs`: `Converter::converts` loses the `yields` rule.
- `src/view/mod.rs` and `src/args.rs`: the `--which` option. The core prints what the contract
  gives, and names no backend.

**Patterns to follow:**

- ADR-0039's evidence section: prior art from WHATWG MIME Sniffing, shared MIME-info and Apache
  Tika, which all let content at a fixed place outweigh a name.
- `--help`'s external tools table (`Backend::tabled`, `view::laid_out`) for a table that the core
  lays out from what backends give.

**Decided:**

- Options 3 and 5 of the brainstorm of 2026-12-09: the owner chose them.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

- 🔴 **Do the backends' claims fit the ladder?** Make an inventory first: every `opens` and
  `opens_loosely` in `src/source/`, what each checks, and its level. Ties that the order settles
  today must be listed.
- 🔴 **Ties among containers.** zip and docx, epub or pptx are all content claims on `PK`; tar
  and `.tar.gz` likewise. Choose one rule for them:
  - keep the order for a tie, which leaves the judgement in the order;
  - or "a generic container's claim (zip, tar, gzip) is weaker than a format's claim inside it",
    a second rule but a plain one. The lead's recommendation is this one.
- 🔴 **Does the reader's config outrank content?** The recommendation is yes: a reader who writes
  `[tool.antiword] extensions = ["doc"]` means it, `starts-with` narrows it, and `--which` shows
  it.
- 🟡 **Where else does the reason show?** Perhaps in the pager, beside the file's name or in a key's
  output ("Word 97-2003, by its bytes and its name"), so the reader needs no option to see it.
- 🟡 **A name claim that says "and it is text".** Is "the file is text" content, or part of the
  name? The ladder above counts it as part of the name.
- 🟡 **Graphviz's `starts-with`.** `digraph`, `graph` and `strict` would make Graphviz claim at level 2,
  but a comment before them breaks it. Leave it out unless the inventory shows a need.

## Tasks

- [ ] **The inventory** — a table of every backend's claim, its level, and the ties, written in
  this spec's notes. It settles the 🔴 questions with the owner. *Files:* none.
  *Verify:* the owner reads it.
- [ ] **Claims with a basis** — the contract's claim type, `opener` ranking it, each backend's
  `opens` saying its basis, the preset rule removed, and the ADR that replaces ADR-0039.
  *Files:* `src/source.rs`, `src/source/*.rs`, `docs/adr/`. *Verify:* `cargo test -j 2`, with the
  `.dot` tests of spec 0022 still green.
- [ ] **`--which`** — the option, its output, and its tests. *Files:* `src/view/mod.rs`,
  `src/args.rs`, `tests/it/view.rs`. *Verify:* `cargo test -j 2 --test it which`.
- [ ] **The docs** — usage (how clv picks a backend, and `--which`), architecture's Backends,
  CHANGELOG. *Files:* `docs/`. *Verify:* `cargo test -j 2 --test docs`.

## Done

- [ ] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
- [ ] Tests added, each seen failing without the change: name them.
- [ ] Every file in the samples goes where it went before, or the ADR lists why not.
- [ ] Manual: in kitty, `clv --which` on a Word `.dot`, a Graphviz `.dot`, a docx and a zip
  says what this spec says.
- [ ] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-09 — Draft (from the lead's brainstorm with the owner, for review).
