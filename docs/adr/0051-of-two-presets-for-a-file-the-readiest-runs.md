# ADR-0051: Of two presets for a file, the readiest runs, and Weavon's comes before pandoc's

- **Status:** Accepted
- **Date:** 2026-12-10

## Context

clv ships presets that show a format through an external program
([External tools](../usage.md#external-tools),
[ADR-0049](0049-converters-run-the-readers-programs-and-presets-ask-first.md)). Until
[Spec-0024](../specs/0024-ship-more-external-tools-pandoc-and-d2.md), one preset showed one
format, so the first preset that matched a file was the only one.

Two programs now read the same eight formats: pandoc, and Weavon, a pandoc written in Rust. Weavon
takes pandoc's arguments, and `--compat=pandoc` makes it behave as pandoc does. A reader may have
either program, or both. The owner wants a preset for each, so that a reader keeps the real
`pandoc` command and still uses Weavon. Weavon can also install itself as `pandoc`
(`weavon setup --as-pandoc`), which hides the real one. The owner does not want clv to need that.

So two presets match one file equally, and clv must choose. A preset that is chosen and can't run
shows a card. The card of a program that the reader doesn't have, for a file that the reader's
other program shows, is the wrong answer.

## Decision

Each of the eight formats has two presets with the format's name: Weavon's, then pandoc's. Weavon's
command is pandoc's after `weavon --compat=pandoc`. The presets of one program are approved
together, by the program's name: `weavon`, `pandoc`.

`chosen` (`src/source/convert.rs`) takes the converter whose extension matches more of the file's
name, as before. Where the first of those that match as much is a preset, and other presets match
as much, clv takes the readiest of them (`readiest`):

1. a preset whose program is installed and approved;
2. else a preset whose program is installed;
3. else a preset that the reader approved;
4. else the first.

Of two presets as ready, the first wins. So with both programs installed and both approved, Weavon
shows the file. A table of the reader's comes before every preset, and wins as it did.

"Installed" counts more than "approved". An installed program that is not approved can ask, and
one answer makes it run. A program that is approved and missing can't run.

clv looks for the programs on disk only where two presets match as much. A file with one preset,
such as a Graphviz file, costs no lookup.

The config template writes one table for each format, pandoc's. A config can't hold two tables of
one name, and the template, with its comments taken off, must be a config
(`the_template_uncommented_is_no_config`). A table of the reader's with a format's name takes the
place of both presets of that name.

A converter's id is its name with its program (`Converter::id`), since two presets share a name.

## Evidence

- `the_readiest_of_two_presets_is_the_first_of_those_as_ready` (`src/source/convert.rs`) checks
  the order of the four cases.
- `approve_tool_weavon_comes_before_pandoc_and_the_readiest_of_the_two_shows_a_file`
  (`tests/it/convert.rs`) runs clv with fake `weavon` and `pandoc` programs. It checks each of the
  11 extensions with both installed, and each program installed alone, approved or not, and
  neither installed. Each fake fails on any command but its preset's.
- Weavon's command comes from the README of Weavon v0.3.0, released on 2026-12-07
  (<https://github.com/weavon/weavon>). It says that Weavon takes pandoc's arguments, that
  `--compat=pandoc` makes it behave as pandoc 3.14, and that `--sandbox` restricts files and the
  network as pandoc's does.
- On 2026-12-11, the release's `weavon-v0.3.0-x86_64-unknown-linux-gnu` ran the presets' command
  over the 24 samples of the eight formats in `clview-samples/pandoc/`. It wrote HTML to its
  stdout for 20, and pandoc 3.14 for 21. Weavon failed `latex/lshort-math.tex` (exit status 64, a
  parse error), which pandoc reads. Both failed the same three others, with the same messages.
  So each format keeps its Weavon preset.
- `--sandbox` left out an `.. include::` and an `\input` with a warning, and failed an
  AsciiDoc `include::` (exit status 99), as pandoc's does. Weavon made no request to a listener on
  this machine, with `--sandbox` or without: this build says that it has no network access.
  `--embed-resources` wrote a notebook's 14 plots as `data:` PNG pictures.
- clv, built from `d87d8b6`, showed the 20 through the presets with `weavon` alone on `PATH`.
  With both programs installed and approved, `lshort-math.tex` failed with Weavon's message. With
  `pandoc` alone approved, pandoc showed it.

## Alternatives considered

- **The first preset always.** With Weavon's first, a reader who has pandoc alone gets a card
  that says that `weavon` is not installed, for each file. With pandoc's first, Weavon never
  runs.
- **The order of `approve-tools`.** The reader would rank the programs by the order of the
  names. The option is a set of names: `A` adds to it, and the autosave file writes it. An order
  that changes what runs would be a second meaning for it.
- **One preset for each format, with two commands.** A preset would try `weavon`, then `pandoc`.
  A converter has one program now: its card names it, and its approval is its name. Two programs
  in one converter would change each of those.
- **A hint on the card.** Another version of Spec-0024 gave a preset a sentence that names the
  other program, on the "not installed" card and under `--help`'s table. It helps a reader who
  has neither program. It was left out here: the owner asked for the preset and the order.
- **Weavon installed as `pandoc`.** It needs no code. It hides the real pandoc, which the owner
  does not want.
- **Two tables of one name in the template.** The template would not be a config.

## Consequences

- **Positive:** a reader who has one of the two programs is asked for that one, and never told
  to install the other. A reader who has both chooses with `approve-tools`.
- **Accepted:** `--help`'s table has two rows for each of the eight formats. The template shows
  pandoc's command alone. A reader who has neither program and approved neither is told to
  install `weavon`, and not that pandoc shows the file too. For each file of these formats, clv
  looks for two programs on disk, and a list of thousands of such files does it for each. Where
  both programs are installed and approved, a file that Weavon fails and pandoc reads fails: the
  reader writes a table that runs `pandoc` for that format.
- **Revisit when:** a third program reads these formats, or readers who have neither program ask
  which to install.

## Update 2026-12-19: a third program for LaTeX, Tectonic's, first

"Revisit when" names a third program. [Spec-0025](../specs/0025-external-tools-without-a-shell.md)
adds one for LaTeX alone: Tectonic, which writes TeX's own PDF. The rule stays, and chooses among
three presets.

- **Tectonic's preset comes first, before Weavon's and pandoc's.** TeX's PDF is the document as its
  author set it, and a reader installs Tectonic for that. A reader who wants HTML approves `pandoc`
  or `weavon` alone, and the rule shows it: installed and approved wins over installed.
- **So a reader who has neither of the three and approved none is told to install `tectonic`** for
  a LaTeX file, and `weavon` for the seven other formats. The Accepted line above, on `weavon`,
  holds for those seven.
- **A reader who approved `pandoc` before sees no change.** With `tectonic` installed and not
  approved, pandoc's preset is installed and approved, so it shows the file without a question. To
  get the PDF, the reader adds `tectonic` to `approve-tools`.
- `approve_tool_tectonic_comes_before_weavon_and_pandoc_for_latex` (`tests/it/convert.rs`) checks
  the three with fake programs.
