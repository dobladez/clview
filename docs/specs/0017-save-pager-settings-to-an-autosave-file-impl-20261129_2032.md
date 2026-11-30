# Spec-0017: implementation notes (2026-11-29)

Notes made while implementing [Spec-0017](0017-save-pager-settings-to-an-autosave-file.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## `tile-width`

- A list's width is `fit::Zoom::Tiles(u16)`, a variant of the zoom that a file's pages have too, not a
  type of the list's own: `fit::grid` takes it as the same count (`fit::tiles_per_row`), so every
  match stays total, and `Nav`'s `zoom` keeps one field.
- A zoom key in a list still sets a count (`Zoom::PerRow`), and marks it (`Nav::retile`, set in
  `Nav::zoom_to`). `Pager::grid` hands the width it drew to `Nav::keep_tiles`, which turns the count
  into `Zoom::tiles(cols)`. So the width kept is the one drawn after the key, as the spec says, and
  `--per-row` from the command line or the config stays a count: it pins a count.
- `Parsed::configure` now puts a config's option before the config's options set until then, so that
  of a config's, the one set last wins. Task 2 needs this for `import`; task 1 needs it already for
  `per-row` against `tile-width` from one config (`Parsed::first_of`). Within one file no key is set
  twice, so `Parsed::value` gives what it gave.
- The warning for both typed is said only when the top level is a list, in the words of the one for
  `--width` and `--per-row`.
- The ADR's alternatives leave out "the count rounded down": within 8 to a row and 8 columns at the
  least, `(cols + 2) / (w + 2)` floored gives the same count, so it is no real alternative, only
  another formula to keep in step with `per_row_cols`.
- `--print-config` writes the options in the order of the catalog, `tile-width` after `per-row`. A
  config with `per-row` below `tile-width` prints them the other way round, so read back the tile
  width wins. Task 2 orders the pair, with the rest of `--print-config`'s placement.
- Seen failing: `a_tile_width_gives_back_the_count_it_was_drawn_at`, with `fit::tiles_per_row` a
  rounding of the window by the width (`81 columns, 7 to a row: 9 columns each give back 8`);
  `tile_width_holds_a_lists_tiles_through_a_resize`, with `Pager::grid` no longer calling
  `Nav::keep_tiles` (`six of the same width never happened`); and
  `a_list_printed_goes_by_tile_width_which_wins_over_per_row`, with `tiles_given` always giving
  `--per-row`'s zoom.
- `commands.rs`'s line for `,` and `.` in a list ("3. sets 3, 0. auto") still says what they do, so
  it is unchanged.
- The gates: the toolchain here is Homebrew's rustc 1.100.1, whose lints refuse code on `main` that
  this spec doesn't touch (`fetch_update` deprecated in `worker.rs` and `svg/html.rs`,
  `clippy::chunks_exact_to_as_chunks` in `mermaid.rs` and `search.rs`). Clippy ran with `-A deprecated
  -A clippy::chunks_exact_to_as_chunks` besides `-D warnings`, and found nothing else. Raised with the
  team lead.
- Manual check pending, for the user at the end: in kitty, `clv --tile-width 30` on a directory of
  pictures, widen the window: more tiles to a row, each as wide as before. The task's box stays open
  until then.

## `import`

- `Config::parse` reads the `import` line and marks each `Set` with `config::From` (above, an
  imported file by its place in the array, below). `Config::read` then reads the files
  (`Config::read_imports`) and splices their `Set`s in at the place of the line. `Config::part`,
  with `imported`, refuses `import`, `keys` and any table, an inline table as an option's value too
  ("an imported file holds options only"). `autosave-to` is no option yet: task 3 adds it, and its
  refusal in an imported file.
- `Parsed` keeps each entry on or off (`args::Given`). `has` gives the first entry's state,
  `stated` whether there is one, and `names` only the entries that are on. `OwnedOptions` carries
  the state to the threads that open files. `Parsed::type_in` puts a value in as if typed last, for
  `--print-config`'s `width = "window"` below `import`.
- `pager` and `no-pager`: the spec says "of the two, the value read later wins". Taken as: each
  flag ends at its own last value, and when both end on, the one read later wins and the other is
  left out. A single file then means what it meant before: `no-pager = true` with `pager = false`
  is still `no-pager`, where "the last of the two lines wins" would have made it neither.
- `--print-config` writes a flag that a config set to `false` as set (`recurse = false`), not
  commented out, since a config below may need it to win over an import. With no `import` line,
  everything is in one group, as before: task 4 brings the default import and its commented lines.
- The comment's "what the config gives without it" is the value read before the imported one, or
  the default. The imported value is the last read, so nothing read after it could give it.
- `config::written` takes the `Config`, to place the lines; the template passes
  `Config::default()`. It names `view::PER_ROW` and `view::TILE_WIDTH`, now `pub(super)`.
- The `pager` across files test is a unit test in `config.rs` that calls `view::configured`, so that
  `cargo test --bin clv config::` runs it as the Verify says.
- The width that yields to a typed count with an import is in `tests/it/wordcraft.rs`
  (`config_import_a_width_…`), since `width` needs the `word` feature.
- Seen failing, each with its fix reverted: the import's `Set`s put after the config's (always
  winning), `an_import_is_read_at_its_place…`; a flag's `false` read as `true`,
  `a_flag_set_to_false_in_an_import…`; the later of `pager` and `no-pager` never left out,
  `pager_and_no_pager_read_later_wins…`; the imported file's refusals taken away,
  `what_is_wrong_with_an_imported_file…`; nothing placed below `import`, both `config_import` tests;
  the swap of `per-row` and `tile-width` taken away,
  `config_import_print_config_reads_back…`; `Parsed::type_in` not called,
  `config_import_a_width_that_yields…`.

## `autosave-to`

- `config.rs` reads `autosave-to` as a path or `false` (`AutosaveTo`), refuses `true`, and refuses it
  in an imported file with `import` and the tables (`config::holds_no_option`). `Config::autosave`
  is the file, and which import is it (`Autosave::imported`). Until task 4, clv saves only where the
  config sets `autosave-to`.
- "A file that the config imports other than the autosave file": an import that is the same file as
  `autosave-to` (`config::same_file`) is the autosave file, read leniently. So the only target to
  refuse is the config itself. An import that names the autosave file under another path is the
  autosave file too, not a second file.
- The record of what the reader set (`pager.rs`'s `Record`): `asked` and `held`, by setting.
  `Settings::laid` runs at the top of `Pager::relayout`, on every pass, with what the document on
  screen is laid out at: a value asked holds once it is laid out at it. So `72]` then `q` in one read
  never reaches it, and `q` while the layout runs leaves the old layout's values. A tile's layout
  (a document still opening for a list) is not counted.
- The list's zoom saved is `Settings::tiles`, set by `Nav::keep_tiles` and by `0.`, whichever list
  it was in. For it, `read_after_autosave` counts `per-row` too, since a `per-row` below the line pins
  a count that a saved `tile-width` could not win over.
- `view::changes` computes the bases through `view::configured`, `view::asked` and `view::starting`,
  on the config without the autosave file (`Config::without_autosave`) and no command line, with
  this run's background. So the theme's `auto` is what it gave in this run.
- `autosave::merged` keeps a line it leaves as the whole lines it spans in the old file, from the
  line of the key to the line where the value ends, a trailing comment too. It drops arrays of
  tables as well as tables. A line of an option that a config may not set (`password`) is kept with
  the unknown names, at the end: some build may take it, and the lenient read warns of it.
- The messages at quit (a file that is the reader's, a write that failed, a text too large) go out
  through `note` as warnings, after the pager's own. `ctrl-c` and Esc quit as `q` does, so they save
  with no code of their own; a terminal that closes kills clv by its hang-up, or ends the pager on
  an error, and neither saves. The test of `--no-config` has no fix to revert either: `Which::None`
  reads no config, so there is no autosave file.
- Seen failing, each with its fix reverted: the unknown names not kept and the `import` lines not
  dropped (`autosave::` unit and property tests), the size check (`the_file_is_written…`), a value
  at its base written rather than removed (`autosave_d_then_q…`), a width held at once
  (`autosave_a_width…`), the save taken out (`autosave_ctrl_c…`), `read_after_autosave` always
  false (`autosave_an_option_pinned…`), the check of the first line (`autosave_keeps…`), the list's
  zoom not recorded (`autosave_a_lists_dot…`), `R` not recorded (`autosave_r_saves…`), and the
  config itself and the lenient read (`autosave_to_naming…`). A failing property test wrote
  `proptest-regressions/view/autosave.txt` during a revert, which was removed: it records only
  the reverted code's failure.

## The defaults, and the template

- `Config::read` reads an own config that is not there as an empty text, so no config at all takes
  the same path as a config of no lines: `Config::saved_as` gives `config-autosave.toml` where
  `autosave-to` is left out, and the default `import` (line 0) is put in after the last option,
  so every option of such a config is above it. `Config::file` now names the place of a config that
  is not there too, for the autosave file's messages.
- `config::written` always writes the two lines, last of the options, each under its help:
  `autosave-to` as the config has it or commented out with its default, and `import` set where
  anything is imported (the config's line, `import = []` too, or the default), commented out with
  the default otherwise. `view::wrong_template` checks that the two lines, uncommented, give their
  defaults, and that they are the last lines of the options, `autosave-to` first.
- The tests' shared config home (`tests/it/bin.rs`, now `shared_config_home`) holds a config of
  `autosave-to = false`; `autosave_never_reaches_the_tests_shared_config_home` checks it. Three tests
  of task 2 that set an `import` line of their own now set `autosave-to = false` too, since the
  default autosave file would be saved to and not read, which `--print-config` says on stderr. A
  count typed now prints below the default `import` line, so
  `print_config_writes_a_number_as_it_was_read_not_as_it_was_typed` compares the typed cases with
  each other and the config's with each other.
- `CONTRIBUTING.md`'s line on the tests' config home, which said "an empty directory", says what it
  holds now. That file was not in the task's *Files*.
- The backlog: the bullet "Settings saved from the pager" is gone, "includes" is gone from the last
  bullet (the `import` line is one), the bullet on an opposite for each flag says the config can
  set one to `false` now, and the spec's first Out of scope item and first open question (a file's
  pages that keep their size, a file's zoom saved) went in as a bullet, since nothing kept them.
- Seen failing, each with its fix reverted: no default `autosave-to`
  (`autosave_by_default_…` in both files, and `a_config_that_leaves_out_the_two_lines…`); no
  default `import` (both `autosave_by_default_…`); the template without `# autosave-to`
  (`generate_config_…`, `the_template_uncommented_is_no_config`); no warning for a file saved to and
  not read (`autosave_by_default_print_config_…`); the shared home without its config
  (`autosave_never_reaches_the_tests_shared_config_home`).

## The Done checklist

- The changelog's line says "a config that leaves out the two lines saves too", not "a config
  written before this release": the config itself is new under `## Unreleased`, so no release has
  a config to be written before this one.
- Ticked: the tests seen failing (each task's notes say how), and the docs (usage, architecture, the
  changelog, ADR-0045 and ADR-0046 in the index, the backlog's bullet gone; README's Plans had
  none to take out).
- Open: the quality gates, whose clippy fails on this machine's toolchain (rustc 1.100.1) for lints
  in code this spec doesn't touch; with those two lints allowed, it is clean. And the three manual
  checks in kitty, with task 1's, for the user.

## Codex review, round 1

1. `autosave::write` opened the temporary file inside the chain that removed it on any error, so
   a `create_new` that failed on a name already there removed a file clv did not make. The open is
   apart now: its error returns at once. Seen failing with the chain put back
   (`a_temporary_name_taken_is_left_as_it_was`, which makes the next 64 names first).
2. and 3. A symbolic link at the autosave path: `autosave::target` follows the last part of the path,
   link by link, at most 40, and `save` reads, checks and writes the file it leads to, so the link
   stays, one that leads nowhere too. This settles the spec's open question "A link at the autosave
   path" (its Changelog says so). A loop of links is said and not written. Seen failing with
   `save` back on the path itself (`a_link_is_kept_and_the_file_it_leads_to_written`). Hard links
   are left as they are: the rename gives the path a file of its own, and the other names keep the
   old text. That is accepted, since clv cannot tell a hard link from the file.
4. A layout's values held only at the next `Pager::relayout`: `Pager::relayout` now marks them as
   soon as it puts the new layout on screen (`Settings::laid` after `Pager::replace`). The pty case
   added to `autosave_a_width_is_saved_once_it_is_laid_out` (`72]`, laid out, `q`) passes with the
   fix reverted too. The loop's next pass runs `Pager::relayout` before the test's `q` arrives, and
   the window is the few milliseconds between that pass's read of the keys and its end, which no
   test can aim a key at from outside. The case stays, as a check of the behaviour.
5. `pager` and `no-pager` both on in the autosave file: `config::leniently` leaves out the later,
   with a warning, so `view::configured` never sees both. Seen failing with that taken out, in
   `the_autosave_file_is_left_out_of_the_base…` and in `autosave_to_naming…` through the binary.
6. The autosave file imported twice: `Autosave::places` holds every place, and
   `Config::without_autosave` leaves all of them out; `Autosave::imported` stays the last, for what
   wins. Seen failing with only the last left out.
7. Skipped. A list's `ZoomIn` is caught before the page zoom (`Command::ZoomIn if self.list`, which
   goes to `Nav::step_per_row`), and at one tile to a row that says "fully zoomed in" and leaves the
   zoom alone. A probe, `Zoom::Tiles(500)` at one to a row with `+`, `=` and `.`, kept
   `Zoom::Tiles(500)` each time. The probe was not kept.
8. `config::line` read the text from its start for each key: 139,808 short unknown keys (1 MiB)
   took 21 s. `config::Lines` holds the line breaks once, and says a place's line by a binary
   search. The strict reader and the keys' reader use it too, since they called `line` for each key
   in the same way. `an_autosave_file_of_many_lines_is_read_in_time` takes 0.1 s, and failed in
   20.8 s before the fix.
9. The test of the lenient read now checks that `per-row = 2` takes effect, through
   `--print-config`'s comment. Seen failing with the lenient read dropping `per-row` silently.
10. The test of a terminal that closes waits until `clv` itself is gone (`descendants_running`, then
    `ps -p`), not script(1). It is a change to the test alone, with nothing in clv to revert.

## Codex review, round 2

1. A link where the autosave file goes, that leads to a config not made yet, passed the check at
   startup: `config::same_file` compared the paths as written when a file was missing. It now
   follows each path through its links (`config::target`, moved here from `autosave.rs`) and
   compares a missing file by its place, its directory resolved by the system (`config::located`).
   So an import of a link's target is the autosave file too. `autosave::save` checks again at quit
   that the file it would write is not the config (`Autosave::config`), for a link come since.
   `Config::read_at` is `Config::read` past the choice of the file, for a test to give a config's
   path that is not there. Seen failing with the links not followed
   (`a_link_to_the_config_is_the_config…`) and with the check at quit taken out
   (`a_link_is_kept_and_the_file_it_leads_to_written`).
2. `.` and `q` in one read: the count changed, and the quit came before the draw that keeps the
   width. `Nav::zoom_to` now records the width at once, as the last draw's window gives it
   (`Nav::window_cols`), and `Nav::keep_tiles` records it again as drawn. `.q` written at once to the
   pseudo-terminal saves `tile-width = 100`; seen failing (the file kept 49) with the record taken out.
3. The `--no-config` test also checks that the default `config-autosave.toml` is not written. It is a
   change to the test alone.
4. The property test compares each generated line whose name this build does not know, its value
   and comment too, with a line of the new text. Seen failing with the merge taking the space out
   before a kept line's comment, which the old check, by the names alone, let through.

## Codex review, round 3

1. The autosave file's warnings were one for each line clv left out, each with the path, and one
   set of them for each place the file is imported. `config::leniently` now says the first
   `MAX_WARNINGS` (10), then one line with how many more, and `Config::read_imports` keeps the
   warnings of the file's first place only. Tested in `an_autosave_file_of_many_lines_is_read_in_time`:
   139,808 lines give 11 warnings, and imported at 16 places by a path of 200 characters, 11 warnings
   of less than 8 KiB. Seen failing with each of the two taken out.
2. A file that starts with clv's first line and has bytes after it that are no UTF-8 made every
   save fail: `config::load` refused it before `save` looked at the line. `save` reads the bytes
   (`config::load_bytes`, which `load` now uses, with the same size bound), checks the line on them
   (`autosave::clvs`), and takes a file of clv's that is no text as broken: written again from this
   run's changes alone, as one that is no TOML is. Seen failing with `save` back on `load`.
3. Checked: the round 2 fix made the save right, since `Nav::zoom_to` records the width at once. But
   the list made again took the count without `Nav::retile`, so in that run it stayed a count, and a
   wider window showed the same count bigger. `Nav::zoomed_as` carries the pending change, with the
   last draw's window, into a list made again and into one gone into. A file's relayout
   (`Pager::replace_with`) keeps its own handling, since `Level::new` turns a reflowed document's
   width into one to a row. `tile_width_holds_through_a_list_made_again_in_the_same_read` (`.r` in one
   write after a file is added, then 100 to 200 columns: two of 49, then three) failed without it.
4. `--print-config`'s "config.toml gives" for a file imported twice came from the file's own other
   place. `config::option_written` now skips every place of the same file (`same_file` on the paths
   imported). Seen failing in `what_the_config_gives_in_place_of_a_file_imported_twice_is_read_elsewhere`.
5. The auto-reload test's second run now adds a page to the PDF while it is shown, and waits for
   `page 1/3` before `R`: it reloads by itself, as the spec's Verify says. A change to the test alone.
6. The rename test holds the old file open across a save: the handle still reads the old text, and
   the path the new. Seen failing with `autosave::write` writing the path in place.

Dismissed by the team lead: keeping `clv` alive through the hang-up to see its error. The test of
a terminal that closes can't tell a `SIGHUP` that kills `clv` from the pager's error path: both end
the run without a save, and the test checks only that.

## A width that gives way, saved as given way

- A manual check in a real terminal found `width = 20` saved after the reader had seen the width go:
  a count made it give way (`Nav::width_gives_way`), which recorded nothing, so the file kept the
  width. The spec said so ("clv still saves the width that the reader set last"); the owner decided
  on 2026-11-30 that the last key wins for the save too, and the spec says so now.
- How 20 got in first: a number under 20 before `[` or `]` clamps to the least, "width 20, the
  least" (`7]` for `7}`, reproduced on a pseudo-terminal), or digits left from keys that take no
  count, which the next commit fixes. No key reaches 20 by itself: margin and font don't change the
  width's value, a list's typed count doesn't reach a file, and a document opened from a list has
  its own bounds, so `]` steps from where `window` sits.
- `Nav::width_gives_way` now asks the default of each width it sets back (`Settings::asked`), which
  holds once the count's layout lands, as any relayout value: a `q` during that layout keeps the
  width held before. At quit, the default against the base is a line removed where the config gives
  `window`, and `width = "window"` over a config's number.
- Tests: `a_width_that_gives_way_is_asked_at_its_default_and_held_once_laid_out` (unit);
  `autosave_a_width_that_gives_way_to_a_count_leaves_the_file` (the user's case, `1.` then `2.`, and a
  config's `width = 72` giving `width = "window"`); `autosave_a_width_is_saved_once_it_is_laid_out`'s
  `72]` then `3.` now removes the width. All three failed with the record taken out.

## The last boxes

- The user ran the manual checks in kitty on 2026-11-30, and confirmed them: task 1's
  (`--tile-width 30`, the window widened: more tiles to a row, each as wide), and the three of
  Done. The optional one of the width that gives way was not reported on. They had no further
  discoveries to record.
- The gates: the two lints of rustc 1.100 that refused code outside this spec are fixed in their own
  commit, `368a17c` (`fetch_update` to `try_update`, stable since 1.95, the `rust-version`;
  `chunks_exact` to `as_chunks`, stable since 1.88). `cargo clippy --all-targets -j 2 -- -D warnings`
  now passes with no `-A`, with `cargo fmt --check` and `cargo test -j 2` (718 unit, 13 docs,
  377 integration).
- Every box of Tasks and Done is ticked. The status stays `Implementing` until the owner confirms
  `Done`.
