# ADR-0058: A preset that a file can turn against the reader warns, and is approved a file at a time

- **Status:** Accepted
- **Date:** 2026-12-19

## Context

An external tool that clv ships, a preset, runs only once the reader approves it
([ADR-0049](0049-converters-run-the-readers-programs-and-presets-ask-first.md)). `A` on the card
approves the preset's program for every file of its format, and the autosave file keeps the
approval. Then each later file runs without a question: a list's tiles, a document's pictures, a
file in an archive. Every preset before LilyPond's at most reads files: PlantUML's `!include`,
D2's imports, Typst's root, pandoc's input.

LilyPond does what a score tells it. Its Scheme runs any program, and it has no safe mode
(Evidence). Tectonic, with `--untrusted`, runs no program for a document, but TeX's `\openout`
writes at any path that the reader can write (Evidence). So one `A` on one file would run every
later file that the reader opens, from any source.
[Spec-0025](../specs/0025-external-tools-without-a-shell.md) ships LilyPond, and LaTeX through
Tectonic, as presets.
The owner chose the preset with a warning on its card, and asked whether such a format should be
approved once, for one document (2026-12-19).

## Decision

- **A preset may carry a warning**: what a file can make its program do. LilyPond's says `run any
  program`, and Tectonic's `write over any file that you can write`. No other preset has one, and
  nothing changes for them. `presets` gives the warning by program (`WARNINGS`).
- **Its card says the warning**, after the line on what the file is: `A LilyPond file can make
  "lilypond" run any program. Approve it only for a file that you trust.`
- **`A` approves it for the file at hand alone, until clv quits.** The file is its real path on
  disk, or its path in an archive (`Input::place`). The consent says so (`Consent::once`), and the
  viewer keeps nothing of it for the autosave file. The status line says `approved for this file`.
  A link given a new target leads to another real path: a new file, which asks again.
- **`A` approves it only on the file's own card, never on a list's tile**, which shows the band
  alone, not the warning. On a tile, the status line says to open the file and read its card.
  On a file, `A` approves it only once the last draw placed the card: a key typed ahead, as `L`
  and `A` at once, approves nothing. Nor does the tile that a file gone into shows until its card
  is laid out: those are the tile's pages, not the card's.
- **A document's picture never runs under an approval of one file**: `converted` gives a picture no
  place, so only `approve-tools` runs it, and no output made for the file is reused for it.
- **A file in an archive given through a pipe has a place**: its path in the archive. clv holds the
  archive's bytes for the run, so the file reads the same each time, and `A` shows it. The rule
  for a pipe is about a file that can't be opened again, not about where it came from.
- **A file with no place asks for nothing.** A pipe can't be opened again, so `A` would show nothing
  and the next run would ask again. Its card names `--approve-tools` instead.
- **A document's picture of such a format never runs through `A`.** The reader never saw the
  picture's file. The status line names the option, once.
- **`approve-tools` still approves the program for every file**, in the config or on the command
  line. The reader writes the program's name to do it.

## Evidence

Measured on 2026-12-18, on macOS (arm64), with Homebrew's LilyPond 2.26.0:

- `lilypond -dhelp` says of `safe`: "Safe mode has been removed; using this option results in an
  error."
- A score with `#(system "echo ran > <file>")` and `#(with-output-to-file …)` wrote both files, and
  `lilypond --pdf -o <dir>/out score.ly` exited with 0.
- On 2026-12-19, `\bookOutputName "../escaped"` in a `\book` wrote `escaped.pdf` in the directory
  above `-o`'s.
- With Tectonic 0.17.0 and `--untrusted`, `\immediate\openout` to an absolute path wrote that file,
  outside `-o`'s directory, and `tectonic -Zhelp` lists no option that limits where a document
  writes. The spec's Evidence has the commands.

## Alternatives considered

- **Approve the program for this run, for every file, without the autosave file.** `A` on one tile
  of a list would run every tile that asked: the case that harms.
- **Keep the approval of a file in the autosave file.** It would be a list of paths, kept for ever,
  for files that can change. A score approved today runs tomorrow, whatever it then says.
- **Offer a choice on the card: this file, or every file.** clv has one key to approve, and a
  second key or a question would be new to the pager. The config already says "every file".
- **No preset, only the manual's tables.** The reader who writes a table has chosen the program, as
  ADR-0049 says. The owner chose the presets, with a warning.
- **A sandbox for the command** (Seatbelt on macOS, Landlock on Linux). It could hold LilyPond to
  its files. It needs a design of its own, for both systems, and maybe a dependency.

- **Bind the approval to the file's identity (its inode), not its path.** A file replaced after its
  card showed would then ask again. Dismissed in review (2026-12-19): the reader's main use is
  editing their own score with `r` or auto-reload, and editors save by rename, a new inode, so it
  would ask on every save. A file replaced in the reader's directory comes from the reader's own
  tools, and someone else who can write there can already do worse.

- **Key the approval by the archive's boundary too.** A zip that holds a nested `x.zip` and a
  folder `x.zip/` gives a score in each the same place, so an approval of one approves the other.
  Dismissed in review (2026-12-19): a held file knows its whole path alone, and some 30 places in
  10 files make held files, so the boundary would change each. The two files show the same name,
  so the reader can't tell them apart either: the consent is to a name that the reader saw. A
  crafted archive comes from the same source as the file approved.

## Consequences

- **Positive:** one `A` runs one file that the reader saw, and nothing that the reader didn't. The
  other presets ask as before.
- **Accepted:** a reader with many scores or LaTeX files presses `A` on each, in each run, or sets
  `approve-tools`. A file approved stays approved when it changes on disk: `r` and auto-reload ask
  nothing. In a list, the status line doesn't say what `A` approved, since the list is made again
  (as for any preset).
- **Revisit when:** a sandbox for an external tool's command exists; or a preset is added whose
  program a file can turn against the reader.
