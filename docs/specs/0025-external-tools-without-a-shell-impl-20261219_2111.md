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
