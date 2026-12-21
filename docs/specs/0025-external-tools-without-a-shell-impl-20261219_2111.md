# Spec-0025: implementation notes (2026-12-19)

Notes made while implementing [Spec-0025](0025-external-tools-without-a-shell.md): decisions,
changes from its plan, surprises, and what a later reader would want.

## Before the tasks

- The manual's paragraph on Tectonic's `--untrusted` was wrong in 0.8.0: it said that Tectonic
  turns off what it knows to be insecure, while a document still writes any file. It was fixed in
  a commit of its own, `ceaad6a`, before the spec was lifted to `Ready`.
- The owner chose the presets with a warning on their cards (2026-12-19), and asked whether such a
  format should be approved once, for one document. The spec's answer, the approval of one file,
  touches the two presets with a warning alone: one field of `Consent`, one branch of the pager's
  `allow`, and a place for an `Input`. So it went on, and was not reported as large first.

## Task 1: `output`, `{outdir}` and `{stem}`

- `Job::out` is an `Out` now, a path and the name that messages give it, so that `read_out` says
  `it wrote nothing to {out}.pdf` as the table writes it. The tests' jobs with no output kept
  `out: None`.
- `stem` is a function of its own, `Path::file_stem` of `{in}`'s path, so that its unit test reads
  the names that `output` can't name a file by (`...`, `..x`).
- `stemless` refuses `{stem}` in `run` and in `env`, after `pieces` has read it: `pieces` stays one
  reader of placeholders for every key.
- An `output` of `{out}` alone is accepted: it reads `{out}`, as a table without `output` does.
- The manual's two example tables now run `lilypond` and `tectonic` through `output`, so that this
  commit leaves the manual true. Tasks 2 and 3 turn them into presets.
- Seen failing, each by a revert copied aside and back (`cmp`):
  - `ran` ignoring `output`: `output_is_read_from_the_private_directory_by_the_stem` and the three
    `convert_output_…` tests failed.
  - `OUTPUT` unread: `a_converters_table_is_read_and_its_mistakes_said_with_their_lines` (the key
    refused) and `convert_output_print_config_writes_it` (the config refused).
  - `output` unchecked: the table test, at the first mistake, and
    `convert_output_unwritten_or_elsewhere_is_said`, which saw `/tmp/a.svg` read.
  - `stem` as the whole name: `stem_is_the_name_without_its_last_extension`.
  - `read_out` saying `{out}` whatever the name: `out_is_read_only_as_a_regular_file` and
    `convert_output_unwritten_or_elsewhere_is_said`.
  - `stemless` accepting `{stem}`, and the check that the command is told a place: the table test,
    at each.
- Gates: `cargo fmt --check`, clippy with `-D warnings` (one `iter().cloned().collect()` in a test
  became `to_vec()`), and `cargo test -j 2 -- --test-threads=4`: 817 unit tests passed (one
  ignored), 13 of the docs, 503 integration tests.

## Task 2: the LilyPond preset, its warning and the approval of one file

- The warning is the effect alone (`run any program`), by program in `WARNINGS`; the card puts
  the format's name and the program around it. `presets` gives it, as it gives the approval.
- `Input::place` is the file's real path, or its path in its holder, and none for a pipe or a
  fenced block. `converted` asks it before `reopener` and `made` take the input. `chosen` takes it
  for `ready`, and `claim` gives none: the presets of one format make one claim.
- `Consent::once` is the one field that the viewer reads: `allow` keeps nothing for the autosave
  file, and `Nav::allows` and `allow` say `for this file`. The field names no format.
- A picture of a preset with a warning goes to `WARNED`, and `not_run` says the option. In print
  mode, `view` printed the same line for `REFUSED` before, so only the pager tells the two apart.
- The list is made again after `A`, and the new level drops what `A` said: `relist` says
  `reloading…`, then what was left out. That holds for every preset in a list, so the test checks
  `approved for this file` in a file gone into, and ADR-0058 says it. A change to `asked_again`,
  to keep the tiles that still ask, was tried and undone: the other tile shows its card either
  way, and the spec doesn't need it.
- `\bookOutputName` and `\bookOutputSuffix`, measured with LilyPond 2.26.0 on 2026-12-19: a
  book named `elsewhere` wrote `elsewhere.pdf` in `-o`'s directory, a suffix `part` wrote
  `out-part.pdf`, and a name `../escaped` wrote `escaped.pdf` in the directory above. clv says
  that `lilypond` wrote nothing to `{out}.pdf`. The manual says so.
- Verify with Homebrew's LilyPond 2.26.0 through `clv --protocol kitty --approve-tools lilypond`:
  a score of 1,600 notes printed 5 pages in 1.5 s, a score of two books printed one page, and a
  zip of two scores printed both tiles. Without the option, the file was refused with the warning.
- Seen failing, each by a revert copied aside and back (`cmp`):
  - `consent` approving the program, not the file: `a_preset_with_a_warning_is_approved_for_one_file`
    (`once` false), and `approve_tool_a_lilypond_file_is_approved_for_this_file_alone` (the second
    score drawn blue after `A` on the first).
  - `asked` noting a picture in `REFUSED`:
    `approve_tool_a_lilypond_picture_is_said_with_the_option_and_a_approves_nothing` (the status
    line offered `A`). `approve_tool_a_lilypond_file_warns_and_shows_with_the_option` still passed,
    since print mode says the same line both ways.
  - `WARNINGS` empty: `approve_tool_a_lilypond_file_warns_and_shows_with_the_option` (the line
    without the warning).
  - The pager keeping a consent of one file: the pager test, at the autosave file.
- Files beyond the task's: none. `src/source.rs` holds `Input::place` and `Consent::once`, as the
  Approach says.
- Gates: `cargo fmt --check`, clippy with `-D warnings` (an `assert_eq!` of a bool became
  `assert!`), and `cargo test -j 2 -- --test-threads=4`: 818 unit tests passed (one ignored), 13
  of the docs, 506 integration tests.

## Task 3: the LaTeX to PDF preset

- `tectonic()` makes the table in code, as `read_by` makes Weavon's, and `presets` splices it with
  Weavon's at `len - READ.len()`. `presets_written` doesn't hold it, so the template writes one
  `[tool.LaTeX]`, pandoc's, and `the_template_uncommented_is_no_config` still holds.
- The approval by program for a shared format's name is one more condition in `presets`, beside
  the program that runs several presets. Only Tectonic's preset changes: pandoc's and Weavon's had
  their programs' names already.
- `WARNINGS` gains Tectonic's line. Everything else of Task 2 holds for it unchanged: the card, the
  approval of one file, the pager's `once`.
- `--help`'s first listing ("External tools: …") now reads `LilyPond, LaTeX, reStructuredText`:
  a format is listed where its first preset is. Two tests changed for it.
- The manual: Tectonic's row in the presets' table; the rule among three for LaTeX, with what a
  reader who approved `pandoc` does to get the PDF; the warning section for both programs; the
  approval by `tectonic`; a former table that still wins; Tectonic's known differences (it writes
  any file, it reads beside the file, a first run needs the network). The example table came out.
- The backlog's entry keeps `needs` alone, under its heading, now among the ideas not yet planned,
  since README's Plans bullet came out.
- Verify with Homebrew's Tectonic 0.17.0, a warm cache, through `clv --protocol kitty
  --approve-tools tectonic`: a document of 15 sections printed 5 pages in 0.4 s; a `.tex` that
  `\input`s `part.tex` beside it printed 1 page in 0.2 s; a zip with a `.tex` printed its page.
  A zip of `main.tex` and `part.tex` failed `main.tex`'s tile with `tectonic failed (exit status
  1): error: in.tex:5: ! LaTeX Error: File 'part.tex' not found.`, as the manual says. Nothing was
  left beside the inputs. Without the option, the file was refused with the warning. `sample2e.tex`
  isn't on this machine outside Tectonic's bundle, so the long document stood in for it. A link to
  a `.tex` (`f`) is left for the manual check in kitty.
- Seen failing, each by a revert copied aside and back (`cmp`):
  - No Tectonic preset: `the_presets_of_one_program_are_allowed_by_its_name`,
    `the_presets_read_and_a_commands_env_is_its_own`,
    `convert_help_tables_the_external_tools_in_80_columns`,
    `approve_tool_tectonic_comes_before_weavon_and_pandoc_for_latex`,
    `approve_tool_help_and_the_template_say_the_presets`, and
    `approve_tool_a_tex_file_asks_for_tectonic_for_this_file_alone`.
  - Tectonic's after Weavon's: the same four integration tests, and
    `the_presets_read_and_a_commands_env_is_its_own`.
  - The approval by the format's name (`latex`):
    `the_presets_of_one_program_are_allowed_by_its_name`, the readiness test, the help test, and
    the pager test.
  - No warning for Tectonic: the two unit tests, the readiness test (its line), and the pager test
    (the card asked for every LaTeX file, and the autosave file kept `tectonic`).
- Tectonic's first run, the 🟡: with `TECTONIC_CACHE_DIR` set to an empty directory, the document
  of 5 pages took 106 s through `clv --protocol kitty --approve-tools tectonic`, and 106.6 s by
  hand (`tectonic --untrusted -o <dir> long.tex`, another empty cache). Each run downloaded 255
  files, 41 MB. So clv adds nothing, and the network sets the time: 120 s is close to it here, and a
  slower network passes it. The manual says to run `tectonic` once by hand then. The next run took
  0.33 s. Spec-0024's 9 s by hand had a cache that held most of the bundle already.
- With `lilypond` off `PATH` (`PATH=/bin:/usr/bin`), `--help` lists `LilyPond  lilypond  no`, and
  through a pipe a `.ly` is refused with `"lilypond" is not installed`. The card in the pager is
  left for the manual check, with the two in kitty.
- Gates: `cargo fmt --check`, clippy with `-D warnings`, and `cargo test -j 2 --
  --test-threads=4`: 818 unit tests passed (one ignored), 13 of the docs, 508 integration tests.

## Review: Codex, round 1

- [P1] `A` on a list's tile approved a warned preset before its warning showed. Fixed: `Pager::allow`
  refuses a tile's consent that is `once`, and says `read its card before you approve "lilypond":
  press "enter"`. `approve_tool_a_lilypond_file_is_approved_for_this_file_alone` now checks it,
  and failed with the fix reverted (`said never happened`).
- [P2] An approval of one file reached a document's picture of that file. Fixed: `converted` gives
  `Open::Whole` no place, so the approval check fails before `made`, and no output is reused.
  `approve_tool_a_lilypond_file_approved_for_itself_is_no_documents_picture` failed with the fix
  reverted (the score drawn red in the document).
- [P2] A zip from a pipe: its member's place is `/dev/stdin/<path>`, and its card asks. Kept. The
  spec refuses a pipe because such a file can't be opened again, so `A` would show nothing. A
  member of a piped zip is read again from the zip's bytes, which clv holds for the run, so it
  reads the same, and `A` shows it.
  `approve_tool_a_lilypond_file_in_a_zip_through_a_pipe_is_approved_on_its_card` pins that.
- [P1] The approval bound to the path, not the file's identity: dismissed. ADR-0058's Alternatives
  say why (editors save by rename; the reader's own directory).

## Review: Codex, round 2

The lead rebased the branch onto `main` (Spec-0018 in) and ran the gates: 830 unit tests (1
ignored), 13 of the docs, 519 integration tests.

- [P1] `L` and `A` typed at once approved the next file before its card was drawn: `go_into_file`
  makes the next level with no draw between. Fixed: the draw records the level whose pages it
  placed whole, none failed (`Pager::seen`), and `allow` gives a `once` consent only there. Before
  that, the status line says `read its card before you approve "lilypond"`. `H`, `f` to a file
  and Backspace each make or restore a level, so each is unseen until a draw places it.
  `approve_tool_a_typed_ahead_of_the_next_card_approves_nothing` failed with the check reverted
  (the next score drawn blue).
  The status line offers `A` as the level is made, a draw before its card is placed. So the card
  tests now wait for the card (`corners`), not for the offer alone: the link test, written first
  to wait for the offer, was refused, as the fix means it to be.
- [P2] A link named `.ly` to `take-3.txt` lost its preset when opened again: `reload` chose a
  backend by the real path. Fixed: `on_disk_now` gives `OnDisk::opened`, the path that the file
  was opened by. The stamp is still the real path's, and `{in}` and the approval are still the real
  path. `approve_tool_a_link_named_as_a_score_is_shown_once_approved` failed with the real path
  (no score drawn). The fake `lilypond` takes a `.txt` file too, for it.
- [P2] An input with no path was written to `{outdir}`, where `output = "{outdir}/{stem}.svg"`
  found it. Fixed: `ran` writes it to `{outdir}/in/`, and `{dir}` is that directory. `output`
  can't name a file below `{outdir}`. `convert_output_is_never_the_input_written_for_the_command`
  failed with the input in `{outdir}` (the zip's drawing shown blue). Task 1's
  `output_is_read_from_the_private_directory_by_the_stem` read a held input as its own output,
  the very bug: it now checks the stem `in.1` by a copy, and that nothing written is refused. It
  failed with the fix reverted too.
- [P2] A nested archive and a folder of one name give the same place: dismissed. ADR-0058 says
  why: some 30 places in 10 files make held files, and the reader sees one name for both.
- Gates: `cargo fmt --check`, clippy with `-D warnings`, and `cargo test -j 2 --
  --test-threads=4`: 830 unit tests passed (one ignored), 13 of the docs, 522 integration tests.

## Review: Codex, round 3

- [P1] The tile of a file gone into counted as its card: a file's level shows the tile until its
  `relayout` gives the card, and a draw then marked the level `seen`. Fixed: `seen`, a function
  of what a draw shows (`Shows`), never takes a tile's pages (`Source::tile`).
  `approve_tool_a_on_a_files_tile_gone_into_approves_nothing` holds the four openers with slow
  drawings, so the card waits: a list opens two tiles at a time, so the test moves to the last
  two tiles and back, which leaves the first two opening. With the check reverted, `A` on the tile
  said `LilyPond approved for this file`. The unit test
  `a_card_counts_as_seen_only_whole_and_on_screen` failed too.
- [P2] A link given a new target: `r` and auto-reload watched the old target. Fixed: the pager
  resolves the path that the file was opened by again at each look (`OnDisk::now`, `standing`),
  and a new target is `Changed`. The reload job puts where it found the file in `Placed`
  (`OnDisk::of`), and `reload_on` takes that `OnDisk` whole: the real path, the stamp and `named`.
  A list's tiles on screen are watched the same way, and `r` already opens a moved link anew
  there (`kept` resolves the path again). The approval needed no key of its own: `converted` asks
  `Input::place` at each open, so a new target asks again.
  - `r_reloads_a_link_given_a_new_target_and_watches_that_target`,
    `auto_reload_follows_a_link_given_a_new_target_whose_old_one_is_gone`,
    `approve_tool_a_link_given_a_new_target_asks_again` and
    `r_reloads_a_lists_tile_whose_link_is_given_a_new_target` all failed with `OnDisk::now`
    giving the old real path.
  - With `reload_on` taking only the new stamp, the first failed: the warning stayed after `r`.
  - With the path and the stamp taken but not `named`,
    `open_refuses_a_link_given_a_new_target_whose_name_doesnt_say_its_format` failed: `o` handed
    `report.command` to the desktop.
- [P2] `{outdir}/in` was the staging directory. Fixed: `{outdir}` is the directory `out` of the
  private one, which holds `{out}`, and the input with no path is in `in` beside it. `{dir}`
  still names the input's directory. `convert_output_may_name_any_file_in_outdir` failed with
  `{outdir}` back at the private directory (`cp` found the input and `{outdir}/in` the same file),
  and so did the new `{outdir}/{stem}` case of `output_is_read_from_the_private_directory_by_the_stem`.
- Gates: `cargo fmt --check`, clippy with `-D warnings`, and `cargo test -j 2 --
  --test-threads=4`: 831 unit tests passed (one ignored), 13 of the docs, 529 integration tests.

## The owner's check in kitty (2026-12-21)

- The owner checked the manual items with two scores and an article written for it: the scores in a
  list, the article through Tectonic and through pandoc, the card without `lilypond`, and `f` from
  a Markdown file to both. The config was the owner's own, which approves neither preset, not a
  fresh one. Its autosave file named neither after the checks.
- In a list of two LaTeX files, the owner approved the first on its card, went to the next with
  `→`, and back with `←`. The first showed its card again, and `A` said that nothing asked to be
  approved. The list's item kept the page that asked: only `Esc` makes the list again
  (`asked_again`), and `L`, `H` and the keys that turn pages pass over the list. Fixed:
  `Opener::again` opens such an item anew. 0.8.0 did the same with every preset: once Graphviz was
  approved on one graph, `L` showed the next one's card.
- The status line did not offer `A` on a card reached that way, since `go_into_file` cleared what
  the file says as it opens. Fixed.
- `approve_tool_a_score_approved_is_drawn_when_gone_back_to_from_the_next_file` (files on disk, and
  a zip through a pipe) and `approve_tool_the_next_file_of_a_tool_approved_is_drawn` failed before
  the fixes.
