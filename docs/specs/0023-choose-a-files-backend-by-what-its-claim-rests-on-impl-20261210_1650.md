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

## Claims with a basis

- **The contract.** `Backend::opens` and `opens_loosely` are gone. `Backend::claim` returns a
  `Claim`: its `Basis`, the format's name, what the backend found, and the extension where the
  claim rests on one. `source::claims` asks every backend, and `source::chosen` picks. `opener`
  is the two together, so every caller of `opener` is unchanged.
- **The name preference stays, on the mark rung alone.** Spec-0022's rule "a preset yields to a
  backend that is sure" is gone: the rungs give the same answer for the Word `.dot`. ADR-0039's
  rule, that of two marks the one whose backend's format goes by the file's name wins, is kept
  for marks. Without it, a text file named `.bmp` that holds `%PDF-` further in would go to the
  PDF backend.
- **A backend asks about the content before the name.** Within the documents', the
  spreadsheets' and the presentations' backends, what a zip holds is asked first. The old code
  asked for either at once, so a docx named `.odt` was read as an odt and failed.
- **The tar backend picks through `opener`.** For a file compressed alone, it took the first
  backend that was sure of what the file unpacks to. It now ranks the claims as for any file, so
  a mark counts there too.
- **The before and after record.** A temporary test wrote the backend that `opener` picks for
  each of 402 files, at `d1b882b` and after the change. The ADR's Evidence has the result: 35 of
  the 339 files written for it moved, and none under `tests/` or in the samples. The test and
  its files are not kept: the unit test `a_file_goes_to_the_backend_whose_claim_says_the_most`
  holds one file of each kind.
- **Tests, each seen failing.** The fix was reverted in the tree, the test run, and the file put
  back and compared with its copy.
  - `the_strongest_claim_on_a_file_wins_wherever_its_backend_is_asked` (`src/source.rs`, fake
    backends, one on each rung, in every order): with `chosen` returning the first claim, it
    fails with `Some("mark")` where it expects `Some("name")`.
  - `a_file_goes_to_the_backend_whose_claim_says_the_most` (`src/source.rs`, this build's
    backends): with the first claim winning, an xlsx named `.docx` is `("Word",
    ContainerAndName)`, not `("Excel", Content)`. With a picture's letters as content, a `.md`
    that starts with "BMW" is `("BMP", Content)`, not `("Markdown", Name)`.
  - `a_backend_sure_of_a_file_wins_over_one_that_finds_a_mark_in_it` (kept from ADR-0039) fails
    with the first claim winning too.
  - `approve_tool_a_preset_takes_text_that_starts_as_a_picture_does` (`tests/it/convert.rs`):
    with a picture's letters as content, `notes.typ` fails as a bitmap, `failed to fill whole
    buffer`.
  - `a_file_compressed_alone_is_shown_as_what_it_unpacks_to` (`tests/it/tar.rs`, its new
    `late.pdf.gz`): with the tar backend taking the first claim that is not a mark, it fails
    with `it unpacks to a file that clv doesn't show`.
- **Other feature sets.** `Basis` and `impl Claim` allow dead code where the build lacks one of
  `convert`, `pdf`, `zip` and `word`: which rungs are claimed on depends on the backends built.
  Those builds are CI's, nightly, and were not built here.
- **Five tests fail on this machine without the change.** Each was run on an export of
  `e6f57fc`, which has the code of `main`, and failed there the same way:
  - `links_of_a_word_document_are_its_hyperlinks_and_cross_references`
    (`src/source/wordcraft.rs`): two links that the test expects on one line wrap with the
    fonts of this machine.
  - `deckcraft::past_the_workers_heap_or_its_cpu_time_a_presentation_or_a_slide_fails`,
    `deckcraft::a_slide_past_the_workers_caps_costs_the_search_that_slide`,
    `mermaid::the_costliest_diagrams_merman_accepts_are_drawn_under_the_caps` and
    `wordcraft::a_paragraph_over_a_mebibyte_is_left_unread_and_the_rest_searched`
    (`tests/it/`): the workers pass their CPU time here (`took too long`,
    `deadline_exceeded`). The machine has 2 cores and 4 GB, and another build ran beside the
    tests.

  None is this spec's to fix. Every other test passes: 807 of the unit tests, the 13 of
  `tests/docs.rs`, and 478 of `tests/it/`.
- **One test failed once under load.**
  `view_pager::not_installed_a_block_stays_code_and_the_status_line_says_so_once` passed in the
  first full run and failed in the run before this task's commit, with the load at 4.7 on 2
  cores. It passed 4 times of 4 alone, right after. It reads the screen's length as soon as the
  line is said, so a slow redraw can put the line past that length.
- **The tests' temporary files.** `/tmp` on this machine is a 2 GB tmpfs with a quota for each
  user, and a run of `tests/it/` filled it: the run stopped with its log cut. The runs here set
  `TMPDIR` to a directory under `target/`.

## `--which`

- **Where it is handled.** `view::say_which` runs after the config is read and the backends are
  configured, since the external tools' claims come from the config. It runs before
  `file_args`' callers lay anything out, and it takes the files as a run does.
- **One step through a compression.** The contract gained `Backend::unwrapped`: the file that
  a backend's file wraps, as far as its first bytes, and the backends that it is opened among.
  Only the tar backend implements it. `source::which` follows it once. A file compressed twice
  says `no backend claims it` for what it unpacks to, as `clv` refuses to show it.
- **What it does not do.** It lists no archive's files, and it does not follow a file to what
  its backend makes of it (a workbook's PDF, a tool's output). The manual says both.
- **A gzipped drawing.** The SVG backend claims an `.svgz` by its content, which it reads
  through the gzip. So `--which` shows that claim as chosen, and gzip's below it, with no
  `unpacked:` step: the backend chosen is not the one that unwraps.
- **Seen with `--which`, and left alone.** `notes.md.gz` unpacks to a file that no backend
  claims: what a file unpacks to keeps the whole name, so no extension of Markdown matches. It
  was so before this spec. A candidate for the backlog: drop the compression's extension from
  the name that the other backends are asked with.
- **Tests, each seen failing.** All in `tests/it/view.rs`, the change reverted in the tree and
  the files put back and compared with their copies.
  - With the option not handled in `view`, all four fail:
    `which_says_each_claim_on_a_file_and_marks_the_one_chosen`,
    `which_goes_one_step_through_a_compression`,
    `which_says_a_directory_and_a_file_no_backend_claims_and_stops_at_one_it_cannot_read` and
    `which_says_a_tool_of_the_config_and_runs_none`.
  - With the tar backend's `unwrapped` answering `None`, `which_goes_one_step_…` fails: no
    `unpacked:` lines.
  - With the paths written as given, not through `printable`, `which_says_a_directory_…`
    fails: the ESC of a file's name reaches stdout.
- **The gates before this commit.** `cargo fmt --check` and `cargo clippy --all-targets -j 2 --
  -D warnings` pass. `cargo test -j 2 --no-fail-fast`: 807 unit tests pass and 1 fails, 13 of
  `tests/docs.rs` pass, 482 of `tests/it/` pass and 4 fail. The 5 that fail are the 5 that fail
  on this machine without the change (above).

## The pager's reason

Taken up again on 2026-12-10, after the branch was merged into `main`, on a new `spec-0023` from
`main`. This machine has 14 cores and 36 GB.

- **When it is said.** The task said "when more than one backend claims a file". The zip backend
  claims every docx, xlsx, pptx, odt and epub as a container, so each would open with `Word, by
  its content, over zip`. The owner chose to say it only where a claim on the file's extension
  lost: the name said one format, and the file went to another. The spec's requirement and its
  Done item say so now.
- **Where it is made.** `source::why` ranks the claims again from the `Input`, as `opener` does.
  `Opener::file` asks it before the `Input` is consumed. The claims are made on the first 1024
  bytes, already read, so asking twice costs little. Changing `choose` and `shown_by` to return
  the claims would have touched each of their callers.
- **Where it goes.** `Pages::why`, and `Item::Later`'s `why` for a tile opened later, through
  `GoingInto` and `ToFile`. `Level::new` puts it, after the file's name, in `Nav::notice`, and
  joins the offer of contents after it with ` · ` where a file has both. The notice of a layout
  is kept as `Pager` already keeps it, so a layout says nothing again.
- **The file's name.** The spec's example had no name, but said that a file in an archive is
  said by its path there. The notice takes the whole status line, the name with it, so the
  notice starts with the name the status line gives: `docs/page.mermaid` in a zip.
- **Not said.** An archive shown as a list: `Item::Container` carries no `why`, and a zip named
  `.tga` opens as its list, with nothing said. A reload (`r`) says nothing either: it is the file
  opened again, not a file opened. An external tool's claim needs the config, so the unit test
  has no Graphviz: Word's `.dot` over Graphviz is left to the manual check.
- **Tests, each seen failing.** The file copied aside, changed, the tests run, copied back and
  compared with `cmp`.
  - With `Level::new` dropping the reason,
    `claimed_by_two_a_file_says_which_backend_won_and_why_once_when_it_opens` fails: the whole
    status line never says `page.mermaid: HTML, by its content, over Mermaid`.
  - With `why` counting every claim that lost, not those on the extension alone,
    `claimed_by_one_or_by_its_name_a_file_says_nothing_more_when_it_opens` fails on `notes.md`
    (`said why`), and `why_says_the_claim_that_won_over_those_on_the_files_name` fails with
    `Excel, by its content, over Word and zip`.
- **The gates before this commit.** `cargo fmt --check` and `cargo clippy --all-targets -j 4 --
  -D warnings` pass. `cargo test -j 4 --no-fail-fast`, with `TMPDIR` under `target/`: 810 unit
  tests pass (1 ignored), 13 of `tests/docs.rs` and 488 of `tests/it/`. The 5 that failed on the
  2-core machine pass here, so the Done item for the gates is checked.

## The reason as a warning

- **The manual check.** The owner ran it in kitty on 2026-12-10, with the release binary of
  `68c5fd0`: `--which` on a Word 97 document named `template.dot`, a Graphviz `graph.dot`, a docx,
  a zip and a `.pdf.gz`, and the pager on the `.dot`, the docx and a PNG. All as the spec says.
- **What the owner asked then.** The reason went too fast, at `NOTICE`'s 1 second, and could have
  a color of its own. It is a warning now: black on yellow, the colors of the warning that a file
  changed on disk, and 3 seconds (`WARNING`). Only the reason is painted. An offer of contents
  after it stays in reverse video.
- **How the notice knows.** `Nav::reason` holds the reason, and a notice that starts with it is a
  warning (`Nav::warned`). Another notice can't start with it, since it starts with the file's
  name and a format. So no flag has to follow the notice through every place that sets or clears
  it. A layout carries the reason over with the notice.
- **`Moment::over`** takes how long the notice shown lasts, not whether one is shown.
- **Tests, each seen failing.**
  - With the span left out (no yellow), `claimed_by_two_…` fails (`said, black on yellow never
    happened`), and so does the unit test `a_files_reason_is_a_warning_on_the_whole_line_for_longer`.
  - With a warning lasting `NOTICE`, `claimed_by_two_…` fails (`the status line came back after
    1.0s`), and so does the unit test.
- **The gates before this commit.** `fmt` and clippy pass. Every test passes: 811 unit tests (1
  ignored), 13 of `tests/docs.rs` and 488 of `tests/it/`.
