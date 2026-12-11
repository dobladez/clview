# Spec-0023: Choose a file's backend by what its claim rests on, and say why

- **Status:** Done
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

- Each backend's claim on a file says its basis, one of six rungs. From the strongest to the
  weakest:
  1. **Config**: a reader's own `[tool.<Name>]` table.
  2. **Content**: bytes or a structure that only this format has. Examples are `%PDF-` at byte 0,
     a PNG's signature, a zip with a file in `word/`, a zip whose `mimetype` says epub, a root
     element `svg`, and a tar header whose checksum adds up.
  3. **Container and name**: the signature of a container that many formats share (a zip, a
     compound file, gzip), and a name of the format. An example is Word's `.dot`: a compound file
     named `.dot`.
  4. **Container**: such a signature alone. Examples are a zip, and a file that gzip, bzip2 or
     xz compressed.
  5. **Name**: an extension, with or without what the text says: that the file is text, a
     diagram's first word, or an Emacs mode line. An example is a preset's `.dot` or `.typ`.
  6. **Mark**: bytes that other formats' files can hold too. Examples are a PDF header past
     byte 0, and a picture's signature in letters (`BM`, `P1` to `P7`, `GIF89a`) at the start of a
     file that may be text: one with no NUL in its first bytes.
- The strongest claim wins. The order of `source::BACKENDS` settles only a tie at one rung, and
  the order stays as it is. At the mark rung, a backend whose formats go by the file's name comes
  first, as ADR-0039 has it.
- A preset external tool is an ordinary backend that claims by name. Its `starts-with` narrows
  the claim, and does not lift it. The rule "a preset yields to a backend sure of the file" goes
  away.
- A reader's own table claims at the config rung. A reader who wants it narrower gives it
  `starts-with`.
- A file compressed alone (`paper.pdf.gz`) goes to the backend that the same ranking picks for
  what it unpacks to.

### The reader sees why

- `clv --which FILE…` prints, for each file, every backend that claims it, with the basis of each
  claim, and marks the one chosen. It reads each file's first bytes, lays nothing out and runs no
  external tool. For example:

  ```
  template.dot
    Word       container and name (a compound file, .dot)   chosen
    Graphviz   name (.dot)
  ```

- A compressed file is no archive, so `--which` goes one step further: it says the compression,
  then the claims on what the file unpacks to. That is a tar archive, or one file.
- An archive is said as an archive. `--which` does not list the files in it. A directory is said
  as a directory.
- A file that no backend claims is said so.
- In the pager, when a claim on the file's extension lost, the status line says once, when the
  file opens, which backend won, why, and over which formats. An example is
  `template.dot: Word, by its container and name, over Graphviz`. A file that goes where its name
  says, or whose name no backend that lost took up, says nothing more than today. A docx is one:
  the zip backend claims it too, by its container and no name. A file in an archive is said by
  its path in the archive, as clv's other messages say it.
- Everything that `--which` and the status line print goes through `printable`.

### What changes, and what does not

- Every file in `tests/` and in the samples (`clview-samples`) goes to the same backend as
  before, apart from the changes below. The ADR lists each change, with a file that shows it.
- These files go to another backend, each of them misnamed or contrived:
  - A zip that holds another format's files and has a name of Word's goes to that format: an
    xlsx or an epub named `.docx`, an ods named `.odt`. Word took them and could not read them.
  - A text file with a preset's extension that starts with a picture's signature in letters
    (`BM`, `P1`) goes to the preset's tool. The pictures' backend took it and could not read it.
  - A zip named `.tga` is an archive. The pictures' backend took it.
  - A file with a preset's extension and an Emacs mode line that names Org goes to the preset's
    tool, since the tools are asked first. Org took it, by the rule that goes away.
  - A gzipped PDF with bytes before its header opens. clv refused it.
  - HTML named `.mermaid` is HTML: how it starts is content. Mermaid took it by its name.
  - Text that starts with `BM` and holds `%PDF-` further in goes to the PDF backend, unless its
    name is a picture's. Both claims are marks, and the PDF backend is asked first.

## Out of scope

- **A per-run override (`--as NAME`) and a config section that maps extensions to backends.**
  Both are option 4 of the brainstorm. They can come later as the escape hatch, ranked at the
  config rung.
- **Fenced blocks.** A block goes to the first backend that lists its language
  ([ADR-0032](../adr/0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)). The same ladder
  could rank two backends that list one language, but this spec leaves blocks as they are. So the
  external tools stay first in `BACKENDS`: a reader's tool that lists `mermaid` still draws those
  blocks.
- **Weights or priority numbers.** ADR-0039 rejected them: a number means nothing without the
  others beside it. Pairwise "X overrides Y" rules are rejected too: a backend would name another,
  against [CONTRIBUTING's rule](../../CONTRIBUTING.md#rules).
- **New presets** (pandoc, D2). Those are a spec of their own.
- **The steps after the first** for a file that a backend turns into another (a workbook into a
  PDF, a diagram into an SVG, a tool's output). `--which` says who takes the file, and goes
  further only through a compression.

## Approach

**Files:**

- `src/source.rs`: `Backend::opens` and `Backend::opens_loosely` become one method, `claim`,
  which returns a `Claim` or none: its `Basis` (the rung), the format's name, and what the
  backend found, as words. `source::opener` ranks the claims. `source::claims` gives them all,
  for `--which`. `Backend::unwrapped` gives the file that a compressed file wraps, and the
  backends that it is opened among.
- `src/source/*.rs`: each backend's `claim` says its basis. This is the bulk of the work.
- `src/source/image.rs`: a signature in letters claims as a mark where the file may be text.
- `src/source/convert.rs`: `Converter::converts` loses the `yields` rule.
- `src/source/tar.rs`: `alone` picks through `opener`, and `unwrapped` shares its code.
- `src/view/mod.rs`: the `--which` option. The core prints what the contract gives, and names no
  backend.

**Patterns to follow:**

- ADR-0039's evidence section: prior art from WHATWG MIME Sniffing, shared MIME-info and Apache
  Tika, which all let content at a fixed place outweigh a name.
- `--help`'s external tools table (`Backend::tabled`, `view::laid_out`) for a table that the core
  lays out from what backends give.
- `--print-config` (`view::print_config`) for an option that is the whole of a run.

**Decided:**

- Options 3 and 5 of the brainstorm of 2026-12-09: the owner chose them.
- Six rungs, not the draft's five (the owner, 2026-12-10). The draft put "content and name"
  above "content". The inventory showed that each such claim is a shared container and a name,
  and that a format's own content must win over it: a pptx named `.docx` is a presentation
  (`tests/it/deckcraft.rs`). The container rung settles the ties among containers with no second
  rule.
- A picture's signature in letters is a mark where the file has no NUL in its first bytes, since
  it may be text. As content, `BM` and `P1` would take a Markdown file that starts with "BM" and
  a CSV that starts with `P1,P2,P3`. The order alone keeps those right today. Every backend that
  claims text asks for no NUL, so the same test tells the two apart.
- A tar header is content, not a container. No backend claims a file by what a tar holds, so a
  tar needs no weaker rung. A tar's first bytes are its first file's name, which may start as a
  picture's signature does (`P1/`), and the order settles that tie as it does today.
- The reader's config outranks content. That is what clv does today.
- An Emacs mode line that names Org claims at the name rung, so a `.md` with one stays Markdown.
- "The file is text" is part of a name claim. It lifts nothing.
- A preset's `starts-with` lifts nothing either: a prefix that a table gives may be as weak as
  `BM`.
- This spec was revised twice on 2026-12-10, apart: on `main` (`5b3d4df`) and on this branch
  (`f57d9a2`). The owner settled the differences on 2026-12-10, when the two met:
  - A container ranks above a name, as built. The revision on `main` had the name above. A zip
    named `.tga` is then an archive, not a picture that fails, and no file was found that the
    other order serves better.
  - A diagram's first word and a preset's `starts-with` stay part of a name claim. The revision
    on `main` had them as content.
  - Two claims by content are settled by the order. The revision on `main` asked first which
    name agrees. No pair of backends in the tree needs it.
  - The pager says the reason when more than one backend claims the file, as the revision on
    `main` decided. It is the task that stays open.
- The pager says the reason only where a claim on the file's extension lost (the owner,
  2026-12-10). The zip backend claims every docx, xlsx, pptx, odt and epub as a container, so
  "more than one backend" would say `Word, by its content, over zip` for each of them.

## Open questions

🔴 blocks it · 🟡 to keep in mind.

None blocks it. The inventory of every backend's claim is in the implementation notes.

- 🟡 **The samples on this machine** are the books alone (`clview-samples/epub`). The check that
  nothing else changes runs over them, over `tests/`, and over files made for it.

## Tasks

- [x] **The inventory** — a table of every backend's claim and its rung, and the ties that the
  order settles today, in this spec's notes. *Files:* the notes.
  *Verify:* the owner read it, and settled the rungs (2026-12-10).
- [x] **Claims with a basis** — the contract's `Claim`, `opener` ranking it, each backend's
  `claim` saying its basis, the picture marks, the preset rule removed, a compressed file picked
  by the ranking, and the ADR that replaces ADR-0039. Its docs: architecture's Backends, usage's
  account of how clv picks a backend, CHANGELOG. *Files:* `src/source.rs`, `src/source/*.rs`,
  `docs/`. *Verify:* `cargo test -j 2`, with the `.dot` tests of spec 0022 still green, and
  `--bin clv the_strongest_claim` for the ranking.
- [x] **`--which`** — the option, its output, one step through a compression, and its tests. Its
  docs: usage, CHANGELOG, CONTRIBUTING's Tests. *Files:* `src/view/mod.rs`, `src/source.rs`,
  `src/source/tar.rs`, `tests/it/view.rs`, `docs/`. *Verify:* `cargo test -j 2 --test it which`.

- [x] **The pager's reason** — the status line for a file where a claim on its extension lost,
  and nothing for one that a single backend claims, or that goes where its name says. Its docs: usage, CHANGELOG, CONTRIBUTING's Tests.
  *Files:* `src/view/pager.rs`, `src/source.rs`, `tests/it/view_pager.rs`, `docs/`.
  *Verify:* `cargo test -j 2 --test it claimed`.
- [x] **The reason as a warning** — the owner asked for it after the manual check: the reason
  black on yellow, as the warning that a file changed on disk, and on the status line for 3
  seconds, not 1. Its docs: usage, architecture, CHANGELOG, CONTRIBUTING's Tests. *Files:*
  `src/view/pager.rs`, `tests/it/view_pager.rs`, `docs/`. *Verify:* `cargo test -j 2 --test it
  claimed`, and `--bin clv a_files_reason_is_a_warning`.

## Done

- [x] The quality gates in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#quality-gates) pass.
  On the machine it was implemented on, `fmt` and clippy pass, and 5 tests fail with and without
  the change (the notes name them). On a 14-core machine, on 2026-12-10, with the pager's reason,
  every test passes: 810 unit tests, 13 of `tests/docs.rs` and 488 of `tests/it/`.
- [x] Tests added, each seen failing without the change: name them.
  `the_strongest_claim_on_a_file_wins_wherever_its_backend_is_asked` and
  `a_file_goes_to_the_backend_whose_claim_says_the_most` (`src/source.rs`);
  `approve_tool_a_preset_takes_text_that_starts_as_a_picture_does` (`tests/it/convert.rs`); the
  late header in `a_file_compressed_alone_is_shown_as_what_it_unpacks_to` (`tests/it/tar.rs`);
  and the four `which_…` tests (`tests/it/view.rs`).
- [x] Every file in the samples goes where it went before, or the ADR lists why not.
  All 34 files of the samples and the 29 under `tests/` do
  ([ADR-0050](../adr/0050-the-strongest-claim-on-a-file-wins-by-what-it-rests-on.md)'s Evidence).
- [x] Manual: in kitty, `clv --which` on a Word `.dot`, a Graphviz `.dot`, a docx, a zip and a
  `.pdf.gz` says what this spec says. Opening the Word `.dot` in the pager says that it won over
  Graphviz, and opening a PNG or a docx says nothing more than today.
- [x] The docs say what shipped ([When a spec is Done](README.md#when-a-spec-is-done)).

## Changelog

- 2026-12-09 — Draft (from the lead's brainstorm with the owner, for review).
- 2026-12-10 — Ready. The inventory showed that the draft's five rungs would move files that go
  to the right backend today, so the ladder has six: content, then container and name, then
  container. A picture's signature in letters is a mark where the file may be text. `--which` goes one step through a
  compression. The docs task joined the two that it describes. The owner settled these.
- 2026-12-10 — Implementing ([notes](0023-choose-a-files-backend-by-what-its-claim-rests-on-impl-20261210_1650.md)).
- 2026-12-10 — Merged with the revision on `main` (`5b3d4df`), which another session lifted to
  `Ready` the same day. The rungs stay as built. The pager's reason, from that revision, is a
  task again, and it is open. The owner settled both.
- 2026-12-10 — The pager says the reason only where a claim on the file's extension lost, not
  wherever two backends claim the file (the owner).
- 2026-12-10 — The manual check passed in kitty (the owner). A task added at the owner's request:
  the reason as a warning, black on yellow and for 3 seconds.
- 2026-12-10 — Done.
