# ADR-0050: The strongest claim on a file wins, by what it rests on

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

A file goes to a backend by its first 1024 bytes and its name ([Backends](../architecture.md#backends)).
[ADR-0039](0039-a-backend-sure-of-a-file-wins-over-one-that-finds-a-mark-in-it.md) gave a claim two
levels: sure, or a loose mark. The first backend in `source::BACKENDS` that was sure of a file
opened it, so the order judged every pair of sure claims. ADR-0039 said when to decide again: "a
second backend opens loosely, or a format's claims as sure overlap where the order can't settle
them".

[Spec-0022](../specs/0022-show-a-format-through-a-command-from-the-config.md) brought that
overlap. The external tools are asked first, so that a reader's tool wins over a backend. The tools
that clv ships claim by a name alone, and Graphviz's `.dot` is also the name of a Word 97-2003
template. No place in the order is right for them: first, they take Word's template, and last, a
reader's tool loses. So Spec-0022 added a rule beside the order: a tool that clv ships yields a
file that any other backend is sure of. The reader could not see that rule, and it made the
converters ask every other backend about each file.

The rule also failed. The pictures' backend is sure of a file that starts with `BM` or `P1`, as
the `image` crate tells a BMP and a PNM. A Typst file that starts with "BMW builds cars" went to
the pictures' backend, which refused it.

## Decision

A backend makes one claim on a file, `Backend::claim`, and the claim says what it rests on: its
`Basis`. `source::opener` takes the strongest claim. The order of `BACKENDS` settles only two
claims on one rung. The rungs, from the strongest to the weakest:

1. **Config.** A table of the reader's config names the format.
2. **Content.** Bytes or a structure that only this format has: `%PDF-` at byte 0, a PNG's
   signature, a zip with a file in `word/`, a zip whose `mimetype` says epub, a root element
   `svg`, a tar header whose checksum adds up.
3. **Container and name.** The signature of a container that many formats share (a zip, a
   compound file, gzip), and a name of the format: a compound file named `.dot`.
4. **Container.** Such a signature alone: a zip, or a file that gzip, bzip2 or xz compressed.
5. **Name.** An extension, or a line of the text that names the format (an Emacs mode line),
   with or without what else the text says: that it is text, a diagram's first word.
6. **Mark.** Bytes that other formats' files can hold too: a PDF's header past byte 0, and a
   picture's signature in letters at the start of a file that may be text.

Three details follow from the files that the tree's tests pin:

- **A picture's signature in letters is a mark where the file has no NUL in its first 1024
  bytes.** `BM`, `P1` to `P7`, `GIF89a` and `DDS ` can start a note. Every backend that claims
  text by its name asks for no NUL, so the same test separates the two. A picture's signature in
  a file that has a NUL is content.
- **A tar header is content, not a container.** No backend claims a file by what a tar holds, so
  a tar needs no weaker rung. A tar starts with its first file's name, which may start as a
  picture's signature does (`P1/`). The two claims are then on one rung, and tar is asked first.
- **An Emacs mode line that names Org is on the name rung.** A Markdown file that has one stays
  Markdown, since the documents' backend is asked before Org's.

A tool that clv ships claims by the name, whatever `starts-with` it has: a prefix that a table
gives may be as weak as `BM`. The rule that it yields is gone. A reader's own table claims by the
config. At the mark rung, the backend whose formats go by the file's name comes first, as
ADR-0039 had it. A file compressed alone goes to the backend that the same ranking picks for what
it unpacks to.

## Evidence

The inventory of every backend's claim, made before the code, is in
[Spec-0023's notes](../specs/0023-choose-a-files-backend-by-what-its-claim-rests-on-impl-20261210_1650.md#the-inventory).
It gave the rungs. Spec-0023's first draft had five: config, content and name, content, name, mark.
The inventory showed two faults in them:

- Each "content and name" claim in the tree is a shared container and a name. A pptx named
  `.docx` holds `ppt/`, which is content, against Word's zip and name. The draft gave it to Word,
  and `tests/it/deckcraft.rs` (`misnamed.docx`) pins the opposite. So content ranks above
  container and name.
- With a picture's two letters as content, a Markdown file that starts with "BM" and a CSV that
  starts with `P1,P2,P3` go to the pictures' backend. Before this, only the order kept them
  right.

The prior art that ADR-0039 lists holds here too: WHATWG's MIME Sniffing, shared MIME-info and
Apache Tika all let content at a fixed place outweigh a name. Shared MIME-info keeps a name's type
only where it is the magic's type or a subclass of it, as a `.doc` over OLE storage. That is the
container-and-name rung.

To see what changed, a test listed the backend that `source::opener` picks for each file, at
`d1b882b` and after this change, with the tools that clv ships configured. It ran over 402 files:
339 written for it, which sit between two backends' claims, the 29 files under `tests/`, and the
34 files of the samples on this machine (`clview-samples`, its books). The test and its files
were made for this comparison and are not kept. No file under `tests/` or in the samples changed
backend. Of the 339, 35 did:

| Files | Before | Now | Why |
|---|---|---|---|
| An epub named `.doc`, `.docx`, `.dot`, `.odt`, `.ods` or `.xlsx` (6) | Word, spreadsheets | epub | Its `mimetype` is content. The name with a zip is less |
| An xlsx or an ods named `.doc`, `.docx`, `.dot` or `.odt` (8) | Word | spreadsheets | `xl/` and an ods's `mimetype` are content |
| Text that starts with `BM` or `P1`, named `.dot`, `.puml` or `.typ` (8) | pictures | the external tool | The signature is a mark in text. The name is more |
| A zip named `.tga` (2) | pictures | zip | A TGA goes by its name alone. A container is more |
| HTML named `.mermaid` (2) | Mermaid | documents | A doctype or an `html` element is content |
| Text that starts with `BM` and holds `%PDF-` further in, not named as a picture (3) | pictures | PDF | Two marks, and the PDF backend is asked first |
| A file with an Emacs mode line that names Org, named `.dot`, `.puml` or `.typ` (6) | Org | the external tool | Two claims by the name, and the tools are asked first |

The first six rows are files that their old backend refused. The last row is the cost that
Consequences names. Two more changes don't show in which backend takes the file:

- Within the documents' backend and the spreadsheets', what a zip holds is asked before its
  name. A docx named `.odt` is read as a docx, and an xlsx named `.ods` as an xlsx.
- The tar backend picks the backend for what a file compressed alone unpacks to through
  `opener`. Before, it took the first backend that was sure, and never one that found a mark: a
  gzipped PDF with bytes before its header was refused.

To see the ranking again: `cargo test -j 2 --bin clv the_strongest_claim` (fake backends, one on
each rung), and `--bin clv a_file_goes_to_the_backend` (this build's backends, on a file of each
kind above and on those that the order still settles).

## Alternatives considered

- **Keep ADR-0039's two levels and the yield rule.** The rule stays hidden, the converters keep
  asking every backend, and the Typst file that starts with "BM" stays broken.
- **The draft's five rungs**, with "content and name" above "content": it moves the pptx named
  `.docx` to Word, as the evidence says.
- **Content and containers on one rung, tied by the order.** It keeps what clv does, and leaves
  the order to judge a docx against a zip. A zip that holds another format's files and has a name
  of Word's still goes to Word.
- **A name above a bare container.** Another revision of Spec-0023 ranked them so, for a tool
  whose extension ends in `.gz`. A zip named `.tga` then goes to the pictures' backend, which
  refuses it. A name's claim on a compressed file is not lost with the container above: the tar
  backend asks the other backends about what the file unpacks to, under the same name.
- **Only `BM` and `P1` to `P7` as marks.** `DDS ` and `GIF89a` can start a note too. The test
  for a NUL covers them all, and keeps a real picture's signature as content.
- **A tar header on the container rung.** A tar whose first file is in `P1/` or `BMP/` has NULs,
  so the pictures' claim on it is content, and would win.
- **The external tools last in `BACKENDS`**, so that a tool that clv ships loses each tie on the
  name rung, as it yielded before. A fenced block goes to the first backend that lists its
  language ([ADR-0032](0032-a-fenced-block-is-drawn-by-the-backend-that-lists-its-language.md)),
  so a reader's tool for `mermaid` blocks would lose to Mermaid's backend.
- **Weights, or "X overrides Y" between two backends.** ADR-0039 rejected the weights: a number
  means nothing without the others beside it. A pair rule makes a backend name another, against
  the [rule](../../CONTRIBUTING.md#rules) that a backend knows only its own.

## Consequences

- **Positive:** one rule decides, and `clv --which FILE…` shows it at work: each claim on a
  file, and the one chosen
  ([Which backend shows a file](../usage.md#which-backend-shows-a-file)). The converters ask no
  other backend. A new backend says its rung and needs a place in the order only against claims on that
  rung. Misnamed zips go to the backend that reads them.
- **Accepted:** six rungs where there were two. A file with an extension of a tool that clv ships
  and an Emacs mode line that names Org goes to the tool: both claims are on the name rung, and
  the tools are asked first. Before, the tool yielded it to Org.
- **Follow-ups:** the pager's status line is to say which claim won where more than one was made
  (Spec-0023's open task). Fenced blocks still go by the order alone. An override for one run (`--as`),
  and a table of the config that maps an extension to a backend, would both claim by the config.
- **Revisit when:** two claims on one rung need the other order for two kinds of file, or a
  format's own content turns out as weak as a picture's two letters.
