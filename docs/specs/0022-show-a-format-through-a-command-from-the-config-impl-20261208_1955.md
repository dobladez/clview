# Spec-0022: implementation notes (2026-12-08)

Notes made while implementing [Spec-0022](0022-show-a-format-through-a-command-from-the-config.md): decisions, changes from its plan,
surprises, and what a later reader would want.

## The capped runner

- As planned, in `src/source/convert.rs`: `run` takes a `Job` (the arguments filled, the
  directory, stdin, `{out}`, the time and the cap), and `run_capped` is the trampoline that
  `main.rs` dispatches as `--run-capped`.
- **Files beyond the task's list:** `Cargo.toml` (the `convert` feature has to exist for the
  module's `cfg`, so it came with this task rather than the next) and `CONTRIBUTING.md` (its count
  of features, now thirteen).
- **The tests' trampoline.** The unit tests run in the test harness's binary, which can't be run
  again as `clv --run-capped`. Under `cfg(test)`, `started` spawns the program with
  `process_group(0)` instead, which gives the group that the trampoline's `setsid` gives. The
  session and the missing terminal are checked by hand here (below) and by an integration test in
  the next task, which runs the real binary.
- **A command's leftover child.** A child that holds the command's stdout after the command has
  exited (`sh -c 'sleep 100 & echo early'`) holds the run until its time, which then kills the
  group. The run ends when the command has exited *and* its stdout is closed.
- **The kill.** `Group::kill` sends `SIGKILL` to the group, then to the process: before the
  trampoline's `setsid` the group doesn't exist, and the process alone is killed. Both come before
  the command is reaped, so its id can't be another process's yet.
- **The stderr said** is its first 1 KiB, each line trimmed, empty lines left out, joined by `; `,
  control characters made U+FFFD, and the result cut at 1 KiB again (the joins can lengthen it; the
  test caught that).
- **A program not found** is checked before the spawn: a name on `PATH`'s absolute directories, or a
  path. The trampoline's own `exec` failure is said too, on stderr, if the check passes and the exec
  fails.
- Checked by hand under script(1): `clv --run-capped sh -c 'ps -o pid=,pgid=,tty= -p $$; : < /dev/tty'`
  printed the shell's own pid as its group, `??` as its terminal, and `/dev/tty: Device not
  configured`.
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - the group kill (only the process killed, and no `process_group(0)`):
    `a_command_past_its_time_is_killed_with_its_group` (a `sleep 4712` left) and
    `a_command_past_its_output_is_killed`;
  - the cap on stdout and `{out}`: `a_command_past_its_output_is_killed` (stopped at its time instead);
    the cap on `{out}` alone, the same test at the `{out}` case;
  - control characters kept: `a_failure_is_said_with_its_stderr_made_printable`;
  - no wait for a free place: `at_most_four_commands_run_at_once`;
  - `{{` not read: `a_placeholder_stands_anywhere_in_an_argument_and_two_braces_are_one`;
  - mode 0755: `a_private_directory_is_its_own_and_goes_with_what_is_in_it`.

## Converters from the config

- **The contract.** `Backend` gained `table()` (the table of the config it reads: `convert`),
  `configure(&Table)` (asked once, before any file opens; an error is a line and a reason) and
  `notes(&Parsed)` (lines for `--help`). The viewer hands the table over as `source::Table`, a list
  of `Item { key, line, value: Data }` in the file's order, never the TOML crate's types, which only
  `view/config.rs` names.
- **The viewer.** `Catalog` keeps the declared tables (`declare_table`). `Config::read` keeps each
  declared table it finds, after the check that refuses a table in an imported file, so that check
  covers it as it covers `[keys]`. Values more than 8 tables deep are handed on as written
  (`Data::Other`). `view()` configures the backends after it reads the config; a mistake is the
  config's error, with its file and line. `--print-config` writes the tables after the options.
- **`--help` reads the config** (the reader's own, `Which::Own`): a wrong config is a warning on
  stderr and `--help` still prints. The converters' formats are listed with the others, and a
  "Converted formats" section lists each converter's program, or says that it isn't found.
- **The output's name.** The output is opened under the input's path plus ` (converted)`, by its
  first bytes alone, among the backends other than the converters. This is a loop guard, not only
  a name. Gridcraft, Org, epub and Mermaid hand their output on under the input's own path, and
  `opener` asks the converters first. Without the rename, a `.csv` converter that writes HTML
  without a doctype went to gridcraft by name, whose PDF, under `t.csv`, went to the converter
  again, until the stack overflowed (seen). No converter claims a path that ends in ` (converted)`,
  since its extension is then no word.
- **The cache** keys a conversion on the converter and the input: `(real path, Stamp)` for a file
  on disk, `(hash, bytes)` otherwise. The viewer already opens each file once, and keeps a list's
  unchanged items by path and stamp: with the cache taken out, the integration tests still pass, a
  list's tile and the file opened from it included. The cache pays for the documents' blocks and
  pictures of the next task, handed to the backend again for each layout. Its own unit test
  (`a_conversion_is_kept_and_never_run_twice_at_once`) is what fails without it. A guard lets go of
  a conversion under way however its work ends, a panic too.
- **`r`** reruns the command only once the file changed on disk, since the pager reopens only a
  changed file (`convert_r_…` in `view_pager.rs`, which the spec's Files list doesn't name).
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - the converters last in `BACKENDS`: the integration tests of a failure, a list, the output's name,
    a converter winning over SVG, and `r` (the SVG backend took the drawings);
  - no keeping in the cache: `a_conversion_is_kept_and_never_run_twice_at_once`; the drop guard
    forgotten: the same test hangs on the key left running after the panic;
  - a table read from an imported file: `convert_a_table_in_an_imported_file_is_refused_with_its_line`;
  - `--help` not configuring the backends: `convert_help_lists_the_converters_of_the_config`;
  - `--print-config` without the tables: `convert_print_config_writes_the_converters`;
  - the output under the input's name: `convert_what_a_converter_writes_is_never_opened_by_the_inputs_name`
    (the stack overflow above);
  - the command spawned directly, not through `--run-capped`: `convert_the_command_has_no_terminal`;
  - extensions kept as written: `a_converters_table_is_read_and_its_mistakes_said_with_their_lines`.
- **A refusal's list.** The existing test `a_file_no_backend_opens_is_refused_and_a_pdf_is_known_by_its_header`
  caught "converted formats" in the list of what clv shows, with no converter in the config.
  `pick` now leaves out a backend that reads a table and lists no format.

## Fences and pictures

- **No code change.** A converter's `fences` are its format's fences, and the backend draws
  pictures, so `picture.rs` hands it a block (as held bytes) and a picture by path (on disk, or held
  in an archive) as it does Mermaid's. `picture.rs` is unchanged.
- **The tests** are in `tests/it/convert.rs` (`convert_fence_…`: a block and a picture by stdin and
  by `{in}`, through a pipe, in a zip, a failed block) and in `tests/it/view_pager.rs` (the document
  laid out again, with a counter file). The `rendered` helper there now serves converters too.
- **`{in}` for a block** is `in.<first extension>` in the private directory, and the test checks
  that it is gone after the run. A picture on disk is given by its own path.
- **The cache's proof.** Here the cache is what the integration tests need: without it, page 1 alone
  runs the block's command more than once.
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - `draws_pictures` false: all four `convert_fence_…` tests;
  - no cache: `convert_fence_a_document_laid_out_again_runs_no_command`, at page 1;
  - the private directory never removed (`ManuallyDrop`):
    `convert_fence_a_block_and_a_picture_by_path_are_drawn_by_the_converter`;
  - held bytes refused: `convert_fence_a_block_is_drawn_through_a_pipe_and_in_a_zip`.
  - The failed block's test checks the documents' existing behaviour, which this change doesn't
    touch: it failed only with `draws_pictures` false, where the block is code for another reason.

## Presets with consent

- **`Source::consent`, not `Opened::Consent`.** The spec's Approach named a new `Opened` variant.
  A page that asks is a source like any other instead: the converters' backend draws its lines as
  an SVG, opens it through the SVG backend, and wraps the source (`Asking`) so that it answers
  `consent()`. So the pager, a list's tile and the printer need no new case. They ask the source
  whether it wants consent, and `A` calls the closure that the consent carries. Without the SVG
  backend, the page can't be drawn, and the file fails with the same words.
- **The allowed set is the backend's** (`ALLOWED`), global, not the options': a picture is opened
  with the default options, so it would never see a `--allow-converters` from the command line.
  `Backend::configure` takes the parsed options for that.
- **A block can't show a page.** The backend refuses it with an error, as a failed block, and
  records its converter (`REFUSED`). `Backend::refused` hands those to the pager, which says once
  `Graphviz shown as code: A allows it`, and `A` allows the first of them where nothing else asks.
- **`?` lists `A` only where something asks** (`Nav::asks`), as `T` is listed faint without
  contents. Listed always, the `?` test at 80 columns ran over its rows. Faint would say a key
  that does nothing almost everywhere.
- **The `env` key** was added for PlantUML. Homebrew's `plantuml` passes `-D` to PlantUML as a
  preprocessor variable, so the security profile has to come from the environment:
  `PLANTUML_SECURITY_PROFILE = "ALLOWLIST"`. With it, a local `!include` fails too; the JVM's
  `-Dplantuml.include.path` through `JAVA_TOOL_OPTIONS` would allow the file's directory, but a
  path with a space breaks that variable. ADR-0049 has the table of what each profile reads.
- **The task's manual Verify is left for the owner**: in kitty, a `.dot` file's page that names
  `A`, then the graph, then the graph at once on the next run. The same check is among Done's
  manual items. `--protocol ascii` with the real `dot` drew the graph once allowed.
- **Typst is unchecked**: typst isn't installed here, so `typst compile --root {dir} --format pdf
  {in} {out}` hasn't run. The manual says so.
- **The manual's examples.** The `sh` example (`gunzip -c "$1" | dot -Tsvg`) ran, on a file named
  `it's; x.gzdot`. pandoc isn't installed, so the reStructuredText table is unchecked. The DjVu
  table gave way to mandoc's (below).
- **The tests' `PATH`.** A Homebrew `dot` made the presets active in every test, which changed
  `--help` and a refusal's list. `bin::own_config` now gives `clv` `PATH=/bin:/usr/bin`, as the
  pager's sessions have, and a test that needs `dot` puts a fake one first (`fake_dot`, which runs
  `cat`). `bin::presets_found` tells a machine whose `/usr/bin` has one.
- **The template's options end at the first table.** `wrong_template`'s check that `autosave-to`
  and `import` come last read past them into `# [convert.Graphviz]`'s keys (`fences`), and the
  `--generate-config` test cut the options at the keys' banner. Both now stop at the first line
  that starts with `[` or `# [`.
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - presets run without consent: all five `allow_converter_…` tests;
  - `A` not keeping the value in the autosave file:
    `allow_converter_a_page_asks_a_allows_it_and_the_autosave_file_keeps_it`;
  - `A` not opening the file again: the same test;
  - a list made again with the tiles that asked kept: `allow_converter_on_a_tile_shows_each_tile_that_asked`;
  - `refused_on` not asked: `allow_converter_a_block_stays_code_until_a`;
  - the printer not refusing a page that asks:
    `allow_converter_through_a_pipe_a_preset_is_refused_until_it_is_allowed`;
  - an empty template: `allow_converter_help_and_the_template_say_the_presets`;
  - `env` not given to the command: `the_presets_read_and_a_commands_env_is_its_own`;
  - an array of names refused in a config: `names_are_an_array_in_a_config`;
  - names not lowercased and kept twice: `names_are_words_read_in_lowercase_each_once`.
  - The `?` and `--help` tests that changed (`the_keys_at_80_columns_…`, `help_and_version`,
    `generate_config_…`) failed before their fixes, as the run that found them showed.

## The Done checklist

- The gates passed after the last task: `cargo fmt --check`, clippy with `-D warnings`, and
  `cargo test -j 2` (771 unit tests, 432 in `tests/it`, 13 in `tests/docs.rs`).
- The tests are named in each task's "Seen failing" above.
- The docs: the manual's Converted formats, its option, `A`, the template, the autosave file and
  Limits; the architecture's Files, Backends, the contract, the config and Converters; ADR-0049 in
  the index; `CONTRIBUTING.md`'s Tests; the changelog; README's table and Plans, and the backlog's
  diagram languages, which a backend in Rust still would draw.
- **Open:** the two manual checks, in kitty and with real programs. The spec stays
  `Implementing` until the owner has seen them.

## The amendment: starts-with as a list, extensions with dots

The owner amended the spec after task 4 (commit `Spec-0022: starts-with as a list, extensions with
dots`). It is task 5, built in a commit of its own after the Done checklist; its tests were first
written to task 2's Verify, then moved to task 5's.

- **The match.** `Converter::converts` gives the extension that matched, not a bool: the longest
  of the converter's own. `chosen` keeps the longest over all converters, the first table on a tie.
  `opens` and `converted` both go through it, and a fenced block's name alone (`block.<first>`)
  through `Converter::named`, the same rule.
- **Where an extension starts.** A name matches when it ends with a dot and the extension, with
  at least a character before the dot: `.1.gz` is no `1.gz` file, as `Path::extension` gives
  none for `.sk`. Case is ASCII's, as before.
- **The desktop's names.** `Format::names` may hold no dot (`named_every_backends_formats_say_what_their_files_are_named`),
  so a converter's keep the last part of each extension, once.
- **The cache's key** holds the extension, since one converter's `2.gz` and `1.gz` give `{in}`
  different names.
- **`starts-with` as a string is refused**, with "expected an array": no reader's config has it
  yet.
- **mandoc, run here:** `ls.1` and a gzipped copy showed 19 pages each through the two tables.
  `mandoc -T html` wrote 42,420 bytes by name and 6,750 through stdin, as the owner measured. A
  page that is only `.so man1/test.1` (`[.1`) showed an empty page through stdin. The owner took
  `.so` out of the example's `starts-with`, so such a page goes to the other backends.
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - one prefix only (the first): `convert_starts_with_is_a_list_of_which_one_must_match`;
  - a string taken: the same test;
  - the first converter winning, not the longest:
    `convert_the_longest_extension_wins_over_tar_and_a_shorter_one` and the unit test
    `the_longest_extension_matched_wins`;
  - extensions without dots: `convert_the_longest_extension_wins_over_tar_and_a_shorter_one`;
  - `{in}` named by the first extension: `convert_the_file_for_in_keeps_the_extension_that_matched`;
  - a converter's first matching extension, not its longest: the same test, and the unit test;
  - a dot at a name's start taken: `the_longest_extension_matched_wins`;
  - dotted names given to the desktop: `the_longest_extension_matched_wins`.

## Codex review, round 1

Twelve findings, fixed in one commit. Codex's thirteenth, the fallback of `execvp` to `/bin/sh` on
`ENOEXEC`, was dismissed by the owner.

- **1. The program found.** `resolved` gives the file that `found` checked, and `started` runs
  that file. Before, the trampoline ran the program by name, and `exec` looked for it again from
  `{dir}`, where a `PATH` with `.` found a program beside the file.
- **2. At exit.** `Backend::stop` is new in the contract, a no-op by default. `view::run` calls
  it on each backend, whether the viewer ended well or not. `ACTIVE` lists the groups not yet
  reaped and the private directories not yet removed. A group leaves the list before its reap,
  under the lock, so `stop_all` never signals a reused id. A command started after `stop_all` is
  killed at once.
- **3. The group at exit.** `Group::ended` uses `waitid` with `NOWAIT`, so the leader stays
  unreaped while `waited` kills its group. rustix has it safely, so no `unsafe` was needed.
- **4. `{out}`.** `read_out` opens it with `O_NOFOLLOW`, `O_NONBLOCK` and `O_CLOEXEC`, and reads
  it only as a regular file. rustix's `fs` feature was already built for another crate.
- **5. `RLIMIT_FSIZE`.** `capped_files` sets it in the trampoline after `setsid`, to the lower of
  the inherited limit and `MAX_OUTPUT` and a byte, through rustix.
- **6. `--help`.** The formats' heading and its items go through `printable`.
- **7. No chains.** `Input` carries `made`, set by `shown` and passed on by the Org and epub
  backends to the HTML they write. The Word backend keeps it in `At`, and its `Pictures` leave out
  the backends whose `runs_programs` is true. A document's pictures by path were already
  unreachable, since the output is held with nothing beside it. A zip or tar that a converter
  writes still lists its files, and a converter opens one when the reader opens it. The owner
  decided that this is enough: nothing runs by itself, so there is no loop. The spec's "Chains"
  line and the manual say so.
- **8. `A` and the prompt.** `REFUSED` stays global. The pager keeps the refusal it said, with
  its words (`prompt`). `A` allows it only while those words were on the status line when `A`
  came (`Nav::was`). Otherwise `A` says the first refusal not yet allowed, for the next `A`.
- **9. `A` in an archive.** `Consent::again` (a `Reopener`) opens a held file again from its
  holder through `Reopen`, as a list's tile is. The pager runs it as a reload job
  (`Opener::reopen`).
- **10. The cache.** `made` keeps the output and takes the key out of `running` under one lock.
- **11. A block's converter.** `Input::fenced_in` carries the block's language, and `converted`
  takes the first converter whose `fences` list it.
- **12. The core names no feature.** `main.rs` calls `source::run_capped`, which is under
  `cfg(unix)` alone. `the_viewer_names_no_backend` now fails on a `feature = "` in the core.
- **Covered by task 5, checked:** `{in}` keeps the longest extension that matched, `starts-with` is
  a list, and the pandoc example has `--sandbox`.
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - 1: `convert_a_program_beside_the_input_is_never_run`;
  - 2: `convert_quit_while_converting_leaves_no_command_and_no_directory`, two `sleep`s left;
  - 3: `a_command_that_ends_takes_its_group_with_it`, held to its 10 s, and a `sleep` left;
  - 4: `out_is_read_only_as_a_regular_file`;
  - 5: `convert_the_files_a_command_writes_are_capped`;
  - 6: `convert_help_lists_the_converters_of_the_config`;
  - 7: `convert_fence_what_a_converter_wrote_runs_no_converter`, a stack overflow for HTML, and
    with the Org backend's mark reverted, for Org;
  - 8: `allow_converter_a_allows_what_the_status_line_names`, allowed before it was named;
  - 9: `allow_converter_a_shows_a_file_held_in_a_zip`, allowed and no graph;
  - 10: `those_waiting_on_a_conversion_find_it_kept`, 219 to 230 runs for 200, three times;
  - 11: `convert_fence_a_block_goes_to_the_converter_of_its_language`, red for blue;
  - 12: `the_viewer_names_no_backend`.

## Codex review, round 2

Nine findings on `206c2ea`, which the lead checked. Eight are fixed in one commit. Item 3 waits on
the lead: it needs a choice of design.

- **1. Pictures by path in made output.** `Origin::Path` and `Origin::Near` carry `programs`, and
  `drawn_by` leaves out the backends that run programs where it is false. An epub that a
  converter wrote keeps a `Near`, so its pictures were opened through every backend.
- **2. `A` and what was drawn.** `Nav::painted` records the message it draws, and a key takes the
  record. `A` goes by that, so two `A`s in one read allow nothing. The prompt is now
  `Graphviz not run: A allows it` (29 characters), and an allow without the autosave file says
  `Graphviz allowed, not saved` (27). Both keep the name first and fit 80 columns, and the tests
  run at 80 again.
- **3. Ctrl-C before raw mode.** Open: asked of the lead, with two designs that need no crate and
  no `unsafe`.
- **4. Registered as made.** `Group::spawned` starts a command and `Private::listed_in` makes a
  directory under `ACTIVE`'s lock, and both are refused once `stopped` is set.
- **5. The kill's order.** `kill` signals the process by its id first, then its group.
- **6. The cache's guard.** `Running` is disarmed once `made` publishes the result, so its drop only
  wakes the waiters.
- **7. A held document's block.** `Later::again` opens a tile's file again from its `Reopen`. The
  level keeps the `Later` it was opened from (`Level::later`), through a relayout too, and
  `Pager::reopen` uses it.
- **8. `--run-capped`'s errors.** `main` makes every error printable, whatever path it came by.
- **9. Unicode extensions.** Extensions and fences are ASCII alone, as every backend's names are
  matched. That was simpler than to fold Unicode's case on both sides.
- **Seen failing**, each fix reverted and copied back (`cmp`):
  - 1: `convert_an_epub_a_converter_wrote_runs_no_converter_for_its_pictures`, the Sketch
    converter run once for the picture; with the epub's mark reverted, twice;
  - 2: `allow_converter_a_allows_what_the_status_line_names`, `AA` allowed before a prompt was
    drawn;
  - 4: `once_stopped_nothing_is_started_or_made`, a directory made and a command started after
    `stop_all`, each check reverted alone;
  - 6: `a_conversion_too_large_to_keep_still_runs_once_at_a_time`, two runs at once, in three tries
    out of three;
  - 7: `allow_converter_a_draws_a_block_of_a_document_held_in_a_zip`, the block left as code;
  - 8: `convert_run_capped_names_a_program_it_cant_run_printable`, ESC and BEL on stderr;
  - 9: `a_converters_table_is_read_and_its_mistakes_said_with_their_lines`, `é.gz` taken.
- **No test for 5.** The race is between a cancel and the trampoline's `setsid`, which no test can
  hold still without a hook in the trampoline.

## External tools, approved

The owner chose the words that a reader sees: "external tool" and "approve", never "converter",
"allow" or "external command". The sections above keep the old words, as they were written.

- **Renamed.** `--allow-converters` is now `--approve-tools`, and the config's key
  `approve-tools`. The table `[convert.<Name>]` is now `[tool.<Name>]`, and the command
  `allow-converter` is now `approve-tool`, still on `A`. The status line says
  `Graphviz not run: A approves it`, `Graphviz approved` and `Graphviz approved, not saved`. clv
  reads no old name, since no reader's config has one yet. The code keeps its own names:
  `convert.rs`, the feature `convert`, `Converter`.
- **Tests renamed.** `allow_converter_…` is now `approve_tool_…`, in `tests/it/convert.rs` and
  `tests/it/view_pager.rs`.
- **`--help`'s table.** `Backend::notes` (lines) became `Backend::tabled`, which gives a `Tabled`:
  a heading, the columns' titles and the rows. The core lays it out (`view::laid_out`). Each
  column but the last is as wide as its widest cell. The last wraps at its spaces within 80
  columns, and at least 20. Every cell goes through `printable`. In the list of formats, a group
  with a table names its formats and says `(see below)`.
- **Seen failing**, each change reverted and copied back (`cmp`):
  - `convert_help_tables_the_external_tools_in_80_columns`, with the last column not wrapped;
  - `convert_help_lists_the_external_tools_of_the_config`, with the cells not made printable.

## A supervisor outlives clv

Round 2's item 3, a Ctrl-C before raw mode, which killed clv before `Backend::stop`. The owner
chose the supervisor, with a pipe for a lifeline.

- **The supervisor.** `clv --run-capped <dir> <stdin> <program> <args…>` no longer `exec`s the
  program. It calls `setsid`, caps the files, and starts the program with `process_group(0)`, its
  stdin the file `<stdin>` or `/dev/null`. It waits for the program with `waitid` and `NOWAIT`,
  kills its group before the reap, and exits with the program's code, or raises its signal.
- **The lifeline.** The supervisor's stdin is a pipe from `std::io::pipe`. clv keeps the writer in
  `ACTIVE`, close-on-exec. The program never gets the reader, since its stdin is its own. At the
  pipe's end, the supervisor kills the program's group, and removes `<dir>`, the command's
  `Private` directory. clv stops a command by closing its lifeline, and kills the supervisor only
  if it hasn't ended 1 s later (`GRACE`).
- **No feed through a pipe.** The supervisor's stdin is the lifeline, so a file with no path is
  now written to `in.<extension>` in the `Private` directory for stdin too, and the supervisor
  opens it. `Feed` is a path or nothing.
- **The unit tests** run the program with no supervisor (`SUPERVISED` is false), and clv kills the
  group itself, as before.
- **A flaky test, fixed.** `convert_r_runs_a_converters_command_again_once_its_file_changed`
  counted the runs as soon as anything was sent after `r`, which can come before the command runs
  again. It failed two times in three with the supervisor. It now waits for the third run.
- **Seen failing**, each change reverted and copied back (`cmp`):
  - `convert_clv_killed_leaves_no_command_and_no_directory`: on the commit before, and with the
    supervisor deaf to its lifeline, both `sleep`s stayed; with the directory left, it stayed;
  - `convert_a_failure_is_said_with_its_stderr`, a command killed by SIGTERM: without the signal
    raised, `exit status 143`.

## A tool yields to a file's own bytes

A Word 97-2003 template named `.dot`, a compound file, went to the Graphviz preset. The owner's
first rule, that every tool yields to bytes a backend is sure of unless its `starts-with` names
them, would have broken the spec's "the reader's table wins" (`[tool.Inverted]` for `svg`), and a
compound file's bytes can't be written in a TOML string. So, with the owner: the presets alone
yield, in the general form.

- **The rule.** `Converter::converts` gives no extension for a preset when another backend (one
  whose `runs_programs` is false) `opens` the file by its name and its bytes. Fences aren't claims
  by extension, so a block is unaffected.
- **The tests' Graphviz files.** They were SVG drawings named `.dot`, which the SVG backend is sure
  of, so the preset yielded them. The fake `dot` now leaves out a line `digraph`, and the files
  start with one (`view_pager::dot_text`).
- **A word missed in the rename.** Through a pipe, a refused file said "runs a program that you
  haven't allowed". It now says "Graphviz is not yet approved: give --approve-tools graphviz, or
  set approve-tools in the config". The core names no external tool there.
- **Seen failing**, each change reverted and copied back (`cmp`):
  - `approve_tool_a_preset_yields_a_compound_file_to_word`: on the commit before, `t.dot` went to
    `dot`; with the rule applied to every table, the reader's own `[tool.Graphviz]` yielded;
  - `convert_a_readers_converter_wins_over_a_backend_built_in`, unchanged: with the rule applied to
    every table, it failed.

## `--help` reads the config given

`clv --help --config FILE` read the reader's own config, not `FILE`. `print_help` now parses the
options after `--help` as a run does, and reads the config that `which` names: `--config`'s, none
with `--no-config`, or the reader's own. Options given there count too (`--approve-tools`). An
option that a run would refuse is refused. `--help` still works only as the first argument, as on
`main`: not this spec's.

- **Seen failing**: `convert_help_reads_the_config_given`, on the commit before, listed the
  reader's own `Sketch` and not `--config`'s `Given`.

## Codex review, round 3

Six findings on `2d7212d`, all fixed in one commit.

- **1. clv killed after its tool ended.** The supervisor exited once the program ended, and clv
  held the directory until it had read `{out}`. Killed in between, clv left the directory and the
  output. Now the supervisor, before it exits with the program's status, starts a cleaner,
  `clv --run-capped <dir>`, which gets the lifeline alone and removes the directory at its end.
  `Group::reap` moves the lifeline's writer to the `Private` directory's entry in `ACTIVE`, so it
  closes once clv has removed the directory, or when clv dies. When the command ends, clv no
  longer closes the lifeline (`Group::ended_by_itself`).
- **2. A FIFO for stdin.** The supervisor watches its lifeline first, then opens the file for the
  program's stdin with `O_NOFOLLOW` and `O_NONBLOCK`, and only if `fstat` says it is a regular
  file (`regular`).
- **3. A tool's gzip.** The tar backend keeps `Input::made` on a file compressed alone. Without it,
  a gzip of HTML whose block was in the tool's language ran the tool until the stack overflowed.
- **4. A prompt cut off.** `Nav::drawn` records what the line showed of the message (`Said`), as
  `cut` cut it (`shown_of`, with `cut_at`, which `cut` shares). `A` takes the prompt only if the
  consent's name is in what was shown.
- **5. A long program.** `laid_out` narrows the widest of the leading columns, one at a time, to 6
  at least, until the last has its 20 columns, and cuts a longer cell to its end after a `…`.
- **6. "converted formats".** `tests/it/view.rs` expected the old words where a preset's program
  is in `/usr/bin`. I can't make that true here, so I didn't see it fail. A grep of the tests and
  the reader's docs found no other "converter" or "allow". Two thread names said "converter's"
  and now say "a tool's".
- **Seen failing**, each change reverted and copied back (`cmp`), or on the commit before:
  - 1: `convert_clv_killed_after_its_tool_ended_leaves_no_directory`, on the commit before, and
    without the cleaner;
  - 2: `convert_run_capped_feeds_a_regular_file_alone`, the supervisor waiting on the FIFO;
  - 3: `convert_fence_a_document_a_tool_wrote_gzipped_runs_no_tool`, a stack overflow;
  - 4: `approve_tool_a_approves_nothing_whose_name_was_cut`, at 16 columns, the block drawn;
    with `A` going by the message alone, too. `a_messages_part_shown_is_what_cut_keeps_of_it`
    is new, a unit test of `shown_of`;
  - 5: `convert_help_cuts_a_long_program_within_80_columns`, the table 125 columns wide.

## Approving tools for documents

Two bugs that the lead found by hand on `f718efe`.

- **`--approve-tools` refused for a document.** `takes_all` refused an option that no backend
  of the files takes, and only the external tools take `--approve-tools`. So `clv --approve-tools
  graphviz plain.md` exited with "doesn't apply to plain.md, which wordcraft opens", and so did a
  `--config` file that approves a tool. The reader's own config hit it too. The contract now has
  `Backend::options_apply_to_all`, true for the external tools, and `takes_all` takes such a
  backend's options for any file, as it takes a setting's.
- **An approved ` ```dot ` block not drawn.** It did not happen once the config was where clv reads
  it: the repro's config was in `xdg/clview/`, and clv reads `$XDG_CONFIG_HOME/clv/config.toml`.
  Graphviz was not approved, and the block stayed code. With the config in `xdg/clv/`, the block
  hit the first bug. With that fixed, Graphviz draws it.
- **Seen failing**, with `options_apply_to_all` false for the external tools:
  - `convert_approve_tools_is_taken_for_any_file`: a document with no blocks, given the option and
    a `--config` file with it, a list of a document and a drawing, and `--print-config`;
  - `convert_fence_an_approved_dot_block_is_drawn`: ` ```dot ` and ` ```dot process ` blocks,
    approved in the reader's config, in a `--config` file and by the option. It runs the real `dot`
    where it is installed, and a fake one otherwise. Both ways pass.
  - `an_option_that_applies_to_all_is_taken_for_any_file` is new, a unit test of `takes_all`.

## A block not run says which tool

The owner's decision, after the bug above: without the pager, an unapproved block's warning named
neither the tool nor the option, which hid a config that clv did not read. Now `view` warns once
for each consent that `Opener::refused` gives, after the pages: `Graphviz not run: give
--approve-tools graphviz, or set approve-tools in the config`. The page's own warning stays, since
it says which page, and the viewer does not know that. A list of two such documents warns once.

- **Seen failing**, with the warnings left out:
  `convert_fence_a_block_not_run_through_a_pipe_names_its_tool`, a ` ```dot ` block and a
  ` ```plantuml ` block, each tool named once, and neither named once both are approved.

## Owner change after review round 3: notice cards

The owner saw two problems. The page that asked for a tool was three lines of black text on white,
which read like the file, and its words "A approves Graphviz," confused. With Typst not installed,
a `.typ` file said "not a file clv shows", because `configure` dropped a preset whose program it
didn't find. The owner settled the design: an amber title band. These two commits make it.

### The card for a tool not approved

- `convert/card.rs` draws a card as SVG: an amber band (`#f2a900`) with a warning sign drawn as a
  path and a bold title, over a gray card (`#ededed`) of wrapped paragraphs. A list's tile shows
  the band alone, its sign over its title, the title's size fitted to the tile.
- `Converter::unapproved` gives the words (`Notice`): `dot is not approved yet`, then the format
  and the program, `Press A to approve Graphviz as an external tool.`, and what the config keeps.
  The tile says `dot not approved`. `carded` opens the card as `Carded`, which holds the consent
  and one line for where no page is drawn.
- **The key, decided here.** The card says `A`, the default key. A backend sees no keymap, and the
  card is drawn before the pager has one to give. Passing the key through the contract would need
  a new argument to every open. The status line names the key bound, as before.
- The contract has `Source::stands_in`: the one line of a page shown in place of the file. `view`
  refuses such a file without the pager with that line, so the core says nothing of approvals:
  `g.dot: dot is not approved yet. It shows Graphviz files: give --approve-tools graphviz, or
  press A in the pager.` `r` on such a page opens the file again, changed on disk or not.
- The wording: the status line says `Graphviz not run: press A to approve it`. At 80 columns, in a
  file opened from a list, the line cuts it to `Graphviz not ru…A to approve it`: the name stays,
  so `A` approves it. The option's help says `press A in the pager to approve one`. The `--help`
  heading is the owner's, 84 characters: `laid_out` now wraps a heading wider than the table into
  lines of like length, so the table still fits 80 columns.
- **Seen failing**, on the code before (the source stashed):
  - `approve_tool_the_page_that_asks_is_a_card`: the page white, no amber band;
  - `approve_tool_a_tile_that_asks_is_an_amber_card`: no amber in the tile.
  - `a_paragraph_wraps_within_its_columns` and `a_cards_text_is_escaped_and_its_title_cut` are new
    unit tests of the card.

### The card for a tool not installed

- `configure` keeps each preset, its program found or not, so it claims its files. It still
  yields a file that another backend is sure of (Word's `.dot`).
- `converted` asks whether the program is there as each file opens (`Converter::installed`), from
  the file's directory, as the command would run. Where it isn't, `missing` shows the card of
  `Converter::uninstalled`: `typst is not installed`, then the format and the program, `clv can't
  find typst on your PATH.` (or `clv can't find /the/path.`), and `Install it, then press r to open
  the file again.` The tile says `typst not installed`. The card has no consent, so `A` says
  "nothing here asks to be approved". `r` opens the file again, changed on disk or not
  (`Source::stands_in`, from the first commit).
- Without the pager: `a.typ: typst is not installed. clv shows Typst files by running typst, and
  can't find it on your PATH.` This replaces "its program, X, isn't found" for a reader's own table
  too. `Failure::NotFound` stays, for a program gone between the look and the run.
- A block or a picture: `MISSING` records the key, and `Backend::not_run` (new in the contract)
  gives `Graphviz not run: dot is not installed`. The pager says it once (`refused_on`, after the
  consents), and `view` warns of it after the pages, as for a refusal.
- `--help` credits only the programs found. Its list of formats has the presets always, and the
  table says `no` under Installed, as before.
- **Seen failing**, on the code before (the source stashed):
  - `convert_missing_a_tools_file_says_its_program_is_not_installed`: "not a file clv shows";
  - `convert_missing_a_block_stays_code_and_names_its_program`: no warning naming `dot`;
  - `not_installed_a_card_then_r_once_the_program_is_there`: "not a file clv shows". With only the
    reopen of a card on `r` taken out, the graph never came;
  - `not_installed_a_block_stays_code_and_the_status_line_says_so_once`: nothing said.

### Notice cards, calm and with code names

Two more owner changes, in one commit. The amber band and its triangle looked too alarming: to
approve a tool that you installed is normally safe.

- **The style.** The band is blue-gray (`#dde6f0`), its text dark (`#1f2a36`). The sign is a blue
  circle (`#3b6ea5`) with a white `!`, drawn as shapes. The gray body stays (`#ededed`). Both cards
  and the tiles have it. The code, the tests and the docs say "notice", never "amber" or
  "warning": `approve_tool_a_tile_that_asks_is_a_notice_card`,
  `approve_tool_the_page_that_asks_is_a_notice_card`, `NOTICE` for the band's color.
- **Code in a monospace font.** A card's text is runs of words and code (`card::Run`, `words`,
  `code`). A program's name, a path from the reader's table, and `approve-tools = ["graphviz"]` are
  code: a `tspan` in `Menlo, DejaVu Sans Mono, monospace`, with no backticks. `wrapped` and `cut`
  measure each character at its font's width: 0.5 of the size for words, 0.65 for the bold title,
  0.6 for code. Rendered through the SVG backend, Menlo draws the code well, in the band, the body
  and the tile, so the cards need no backticks.
- **The one-line messages** put the program's name in backticks: ``g.dot: `dot` is not approved
  yet. …``, ``a.typ: `typst` is not installed. clv shows Typst files by running `typst`, …``, and
  ``Graphviz not run: `dot` is not installed``. A backtick is printable, so `printable` keeps it.
  The pager's test of that status line, at 80 columns, finds it whole.
- **Seen failing**, on the code before (the source stashed): the two notice-card tests (no
  blue-gray), the two pager tests of a missing tool, and the four tests of the one-line messages
  (no backticks). `code_is_a_monospace_span`, a new unit test, failed with code written in
  backticks instead of a `tspan`.

### Notice cards, quoted names

Two more owner changes, in one commit.

- **Quoted names.** A program's name is in straight double quotes (`Converter::quoted`): on the
  card, inside the monospace `tspan` and escaped as `&quot;`; in the one-line messages instead of
  the backticks: `"dot" is not approved yet`, `Graphviz not run: "dot" is not installed`. A path
  from the reader's table is quoted the same way. The tile stays as it was, `dot not approved`, as
  the owner asked.
- **What `A` does.** The card says: `This is a Graphviz file. clv can show it by running the "dot"
  command, an external program.`, `Press "A" to allow clv to use the "dot" command to show it.`,
  and what the config keeps. The not-installed card says `Install it, then press "r" to open the
  file again.`
- **The status line.** When such a card was first shown, the status line said nothing of `A`: only
  the name and the key reminder. `Consent::subject` now carries `"dot"`, and the pager says `Press
  "A" to allow clv to use "dot"` with the key bound to `approve-tool` (`Nav::allows`), when the file
  opens alone or from a list's tile. The pager's start overwrote a level's message with what
  opening said: it now keeps the level's where opening said nothing. Cut in a narrow line, the end
  of the words, the program, stays. A fence's refusal says `Graphviz not run: press "A" to allow
  "dot"`, its name first.
- **Seen failing**, on the code before (the source stashed): 10 tests of the one-line messages,
  the status line and the cards, among them the new `approve_tool_the_status_line_names_the_key_bound`
  (the key `z` bound, and a cut at 64 columns). The new unit test
  `the_cards_quote_the_program_and_the_key` failed with the name in backticks.

### A lone card opens the pager

The owner found it in kitty: `clv tools/graphviz/cluster.gv`, without `--pager`, printed nothing
but the one-line refusal. The card is one page, so `Paging::Auto` printed it, and `view` then
refused it, as it refuses any file whose source stands in for it. Only a list's tiles showed a
card, since a list opens the pager. The card tests all gave `--pager`, so none saw it.

- **The fix.** `Paging::pages` takes whether the file stands in for itself
  (`Source::stands_in`, the contract's method, so the core names no tool). In the automatic mode,
  on a terminal, such a file opens the pager even with one page. `--no-pager`, `pager = false` in
  the config, and a stdout that isn't a terminal still print, and so still refuse in one line.
- **Seen failing**, with `src/view/mod.rs` as it was: `approve_tool_a_lone_card_opens_the_pager`
  (no `--pager`) never saw the card; it got the one-line refusal.

### A card's file entered from its tile shows the full card

The owner's second finding: in a list, Enter on a Graphviz tile showed the tile's card again, the
band alone and large, not the full card. The pager keeps the source that a tile opened with
when the reader goes into it, unless that source says it is a tile alone (`Source::tile`). The
card's did not.

- **The fix**, through the contract as it is: `carded` keeps what makes the card's page (`Card`:
  the SVG, the backend that draws it, the options, the consent and the line) in a tile's
  `Carded`. That `Carded` says `tile()`, and its `relayout` opens the page for the window's room,
  as a PDF's tile is opened whole. The core is unchanged, and names no tool.
- **`A` still approves**, on the entered card (the new test) and on a tile
  (`approve_tool_on_a_tile_shows_each_tile_that_asked`), and the graph shows.
- **Seen failing**, with `src/source/convert.rs` as it was: `approve_tool_a_tiles_file_shows_the_full_card`
  never saw a page with the card's gray body after Enter.

### Codex review, round 4

Five findings on `5aa2f53..HEAD`, fixed in one commit:

1. **`r` on a card for a file in an archive did nothing.** `Pager::reload` returned when the file
   had no path on disk, before the branch that opens a card's file again. A page that stands in
   for its file now goes to `Pager::reopen` there too, which opens it again from the list's tile it
   came from. Test: `not_installed_r_reads_a_file_held_in_a_zip_again`.
2. **A name with a character that XML forbids broke the card.** `card::escaped` kept `U+FFFE` and
   `U+FFFF`, and the SVG backend refused the drawing. They are left out now, with the controls.
   Tests: `a_card_opens_whatever_its_program_is_named` (a page, a tile and a whole card, through
   the SVG backend) and an assertion in `a_cards_text_is_escaped_and_its_title_cut`.
3. **The pager's tests of a missing program put `/bin:/usr/bin` on `PATH`**, where a Linux
   machine's own `dot` may be: there they never reached the missing branch. They now give clv only
   the test's directory (`nothing_installed`), and the fake `dot` runs `sed` by its absolute path
   (`fake_dot_script`). The tests in `tests/it/convert.rs` gave the directory alone already. On
   this Mac, `dot` is in `/opt/homebrew/bin`, so the mistake can't be seen failing here; the tests
   pass with the fixture's directory alone.
4. **`r` from the not-installed card to the card that asks lost the key's hint.**
   `Pager::replace_with` gave the new level the old level's message, `None` too. Where the new source
   asks for a consent and the old one didn't, the new level keeps what `Nav::allows` says. Test:
   `not_installed_then_r_says_the_key_that_approves`, with `approve-tool` bound to `z`.
5. **`card::wrapped` measured each prefix of a long word again**: quadratic, and worse. It and
   `card::cut` now add each character's width once, in one pass. Test:
   `a_long_name_is_wrapped_and_cut_in_one_pass` (10,000 characters, under 1 s).

Seen failing, each fix reverted alone: item 1 (the graph never came after `r`), item 2 (both tests;
the SVG backend refused the card), item 4 (the hint for `z` never came), item 5 (3.48 s).

## The checks in kitty

- **A new session, 2026-12-12, on macOS (arm64)**, with the release build of `main` at `1719f08`.
  kitty 0.51.1 ran in a window of its own (`--config NONE`, remote control on a socket). `kitty @
  send-text` sent the keys, and `screencapture -l` captured the window. Graphviz 16.1.2, Typst
  0.15.1 and PlantUML 1.2026.10 came from Homebrew. The checks started with an empty
  `XDG_CONFIG_HOME`.
- **Each preset asked first.** A `.dot`, a `.typ` and a `.puml` file each showed the card that
  names its program. `A` showed the graph, the document and the diagram, and the status line said
  `Graphviz approved`, `Typst approved` and `PlantUML approved`. The autosave file then held
  `approve-tools = ["graphviz", "typst", "plantuml"]`. The `.dot` file opened again showed its
  graph at once.
- **The Typst document searched.** `/walrus` went to page 2 of 3 and tinted the word, with `1/2` in
  the status line. `n` went to the match on page 3.
- **The ` ```dot ` block.** With Graphviz approved, the block was drawn at once. With an empty
  config again, it showed as code, and the status line said `Graphviz not run: press "A" to allow
  "dot"`. `A` drew it.
- **An external tool that hangs.** A table ran `sleep 100` with `time = 4`. At 2 s, `ps` showed
  `sleep` and its supervisor (`clv --run-capped`). At 6 s, `ps` showed neither, and clv had said
  `sleep took more than 4 s, and was stopped`. `q` in a list, while the tool ran for a tile, left
  neither of them a second later.
- **No temporary directory was left by these runs.** Eight empty `clv-convert-*` directories in the
  system's temporary directory were made on 2026-12-08, before the supervisor (`bef859a`).
