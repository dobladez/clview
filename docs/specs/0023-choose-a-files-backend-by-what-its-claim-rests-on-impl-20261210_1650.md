# Spec-0023: implementation notes (2026-12-10)

Notes made while implementing [Spec-0023](0023-choose-a-files-backend-by-what-its-claim-rests-on.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## Before the tasks

- The spec was a `Draft` when the owner asked for it to be implemented. The inventory that its
  first 🔴 question asked for was made first, read-only. The owner settled the three 🔴 questions
  from it on 2026-12-10, and the spec was revised and lifted to `Ready` in `f57d9a2`.
- The Tasks were rewritten in that revision: the docs task joined the two tasks that it
  describes, since each task's docs go in its own commit.

## The inventory

Made on 2026-12-10, before any code, from every `opens` and `opens_loosely` in `src/source/`.
The owner read it and settled the rungs from it. "Draft" is the rung that the draft's five-rung
ladder gave a claim. "Rung" is the one it has now.

| Backend, in `BACKENDS` order | Claim | Draft | Rung |
|---|---|---|---|
| External tools | a reader's table: an extension, and `starts-with` where it has one | 1 | config |
| | a preset: an extension alone (`dot`, `gv`, `puml`, `plantuml`, `pu`, `typ`) | 4 | name |
| SVG | a root element `svg`, gzipped too | 3 | content |
| | a prolog that the head cuts, an empty file, or UTF-16, named `.svg` or `.svgz` | 4 | name |
| | the same, gzipped | 4 | container and name |
| Mermaid | `.mermaid` and no NUL; `.mmd`, no NUL and a diagram's first word | 4 | name |
| tar | gzip's, bzip2's or xz's magic number | 3 | container |
| | `ustar` and a checksum that adds up | 3 | content |
| Presentations | a zip with a file in `ppt/` | 3 | content |
| | a zip, an empty zip or a compound file, and a name of theirs | 2 | container and name |
| Documents | `{\rtf`; an odt's `mimetype`; a zip with `word/`; how HTML starts | 3 | content |
| | a zip or a compound file, and a name of Word's or `.odt` | 2 | container and name |
| | text, and a name of Markdown's or HTML's | 4 | name |
| Org | text and `.org`; text and an Emacs mode line, whatever the name | 4, or unclear | name |
| Spreadsheets | an ods's `mimetype`; a zip with `xl/` | 3 | content |
| | a zip or a compound file, and a name of theirs | 2 | container and name |
| | text, and `csv`, `tsv` or `tab` | 4 | name |
| epub | a zip whose stored `mimetype` says epub | 3 | content |
| | a zip with no `mimetype` to read, named `.epub` | 2 | container and name |
| PDF | `%PDF-` at byte 0 | 3 | content |
| | `%PDF-` in the first 1024 bytes | 5 | mark |
| Images | a signature | 3 | content; in letters and with no NUL after it, a mark |
| | TGA by its name alone, the bytes unread | 4 | name |
| zip | `PK\x03\x04` or `PK\x05\x06` | 3 | container |

What the inventory showed against the draft:

- **"Content and name" above "content" is backwards.** Each such claim in the tree is a shared
  container (a zip, a compound file) and a name. A pptx named `.docx` has `ppt/` against Word's
  zip and name, so the draft's ladder gave it to Word. `tests/it/deckcraft.rs` (`misnamed.docx`)
  pins the opposite. Hence content, then container and name, then container.
- **The two-byte picture signatures are not content.** The `image` crate (0.25.10,
  `guess_format`) takes `BM` and `P1` to `P7` at byte 0. Run through the release binary of
  `d1b882b`: `notes.typ` that starts with "BMW builds cars" fails with a BMP decoder's error (the
  preset yields to the pictures' backend). A `.md` that starts with "BM", a CSV that starts with
  `P1,P2,P3` and a tar whose first file is in `P1/` open as they should, and only the order keeps
  them so: each of their backends comes before the pictures'.
- **The Org mode line.** A `.md` with `-*- mode: org -*-` is Markdown (`tests/it/org.rs`), and a
  `.dot` with it was Org, because the preset yielded. No order of `BACKENDS` gives both together
  with a reader's `mermaid` tool that wins over Mermaid's backend: the tools would have to be
  first for the blocks and last for the tie. Blocks are out of scope, so the tools stay first,
  and the `.dot` with a mode line goes to Graphviz. The owner had agreed to the tools going last
  to keep both; the blocks were found after that, so this one is to tell the owner.

Ties at one rung that the order settles, after the change:

- Content: a zip that holds both `ppt/` and `word/` (presentations first, as before); a tar whose
  first file's name starts as a picture's signature does, such as `P1/` (tar first, as before).
- Container and name: a compound file named `.pptx` and nothing else; none seen between two
  backends, since their names differ.
- Container: none, since their signatures differ.
- Name: a preset's extension and an Org mode line (the tools first); Markdown's or HTML's name
  and an Org mode line (documents first); `.mermaid` and an Org mode line (Mermaid first).
- Mark: `BM` or `P1` to `P7` at byte 0 and `%PDF-` after it. The backend whose formats go by the
  file's name comes first, else the PDF backend.
