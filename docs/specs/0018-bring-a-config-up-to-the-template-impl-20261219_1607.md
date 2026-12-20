# Spec-0018: implementation notes (2026-12-19)

Notes made while implementing [Spec-0018](0018-bring-a-config-up-to-the-template.md): decisions,
changes from its plan, surprises, and what a later reader would want.

## Task 1: the template's examples beside the config's tables

- **As planned**, in `config::written`: the config's table first, as it has it, then the
  template's examples that it has no table of, commented out, under a blank line.
  `config::examples` compares the names with `eq_ignore_ascii_case`. That is the converters' rule
  for a table that takes a preset's place, but the core doesn't name them: for any other backend's
  table, the comparison only hides an example whose name differs in case, which is harmless.
- **Tests, each seen failing.** The old `match` put back in `written` (the copy aside, the test
  run, the copy back, `cmp` the same):
  - `view::config::tests::a_configs_table_is_written_with_the_examples_that_it_has_none_of`
    failed at its first assertion (`src/view/config.rs:1487`): no `# [tool.Graphviz]` after the
    config's tables.
  - `convert::convert_print_config_writes_the_converters` failed at `tests/it/convert.rs:414`: no
    `# [tool.Graphviz]` after `[tool.plantuml]`. The test now also has a table named `plantuml`,
    in lowercase, whose preset's example is left out, and reads its output back to the same
    `--print-config`.
- **Docs.** Usage's "The config in effect" says what is printed of the tables. Its long paragraph
  is split in two, by the Writing rules. Architecture's `# [convert.Graphviz]` became
  `# [tool.Graphviz]`, with `config::examples`. The changelog says it under Fixed.
- **Gates:** `cargo fmt --check` and `cargo clippy --all-targets -j 2 -- -D warnings` are clean.
  `cargo test -j 2 -- --test-threads=4`: 816 unit tests passed (1 ignored), 13 docs and 500
  integration tests passed.

## Task 2: the merge beside the config

- **Where `view` handles it: a change from the plan.** The Approach moved `--generate-config` to
  where `--print-config` is handled, after the run's config is read. But the run reads the config
  that `which` says, and `--no-config` reads none. `--generate-config` reads the config at its
  place (`config::place`) whatever `--no-config` says. So `view::generate` stays where it was, and
  reads and checks the config itself, with the checks that `view` and `print_config` make:
  `Config::read_from`, `configured`, `configure`, `asked`, `given` and `Keymaps::bound`. What a run
  refuses, it refuses with the same message. The test compares its stderr with `--print-config`'s,
  config by config.
- **`config::generate` returns whether it wrote** (`Ok(false)` where something is there), so
  `create_new` alone says whether a config is there. A directory or a link that leads nowhere then
  goes to the merge, which refuses it when it reads it: `not a regular file`, or `no such file` for
  the link. Before, the refusal was `is there already: clv never writes over a config`, a message
  that no longer has a place.
- **The default `import` line.** `Config::read_at` fills in the line that a config leaves out, with
  `line: 0`. `Config::own` leaves out such a line, so the merged config writes it commented out, as
  the config has it. Without that, the template merged over itself gave `import = [...]` set, and
  was never "the template already". `Import`'s comment says what the 0 means.
- **The new file's permissions: a change from the spec.** The spec said "the config's permissions".
  The file gets the config's mode with `0o600` added, through `OpenOptionsExt::mode`, so the umask
  can narrow it, never widen it. A config in the Nix store is `0444`. A new file at `0444` would be
  one that its owner can't edit while merging. A config at `0600` still gives `0600`. Usage says
  "you can always write it".
- **Messages.** On stderr, `clv: ` and a line, as `view`'s other notes of information (`--help`'s
  `{NAME}: {info}`). Written: two lines, the second with the `diff` command. The template already,
  or the file there already: one line. The paths are named from the home (`config::named`, `~`).
  On stdout, the path to look at, whole, as before.
- **Tests, each seen failing.** For each, the file copied aside, changed, the test run, copied back,
  `cmp` the same:
  - `the_file_beside_a_config_has_new_before_its_extension`: `beside` as `.new` after the whole
    name (pacman's). Failed: `left: "config.toml.new"`, `right: "config.new.toml"`.
  - `a_configs_own_lines_leave_out_its_imports_and_the_import_line_that_it_leaves_out`:
    `Config::own` as `self.clone()`. Failed: the imported `--width` and the default `import` kept.
  - The five `generate_config` tests in `tests/it/view.rs`, with `view::generate` refusing as
    before, where something is there: all five failed (`view.rs:486`, `546`, `595`, `659`, `713`).
  - `generate_config_writes_beside_the_config_a_link_too_with_its_permissions`, with the mode fixed
    at `0o644`: failed at `view.rs:716`, the new file at `644` beside a config at `0600`.
  - `generate_config_writes_nothing_where_nothing_would_change_nor_over_a_file_beside_it`, without
    the arm for a file there with the same text: failed at `view.rs:613`.
  - With `Config::own` as `self.clone()`, three `generate_config` tests failed too: the template
    merged over itself was no longer the same text (`view.rs:486`, `558`, `595`).
- **The test of an unwritable directory** sets the directory to `0500`. Where the tests run as root,
  the directory takes a file all the same. The test checks by writing a probe first, and skips the
  case where the probe is written.
- **Docs.** Usage: "A config brought up to this release", after "A config to start from", and the
  row of `--generate-config` in the table of options. Architecture: the merge, after the config as
  text. ADR-0054, in the index, linked from both. The changelog, under Added. `--generate-config`'s
  line in `--help`, and its test in `src/view/mod.rs`, which is not in the task's *Files:*.
- **Gates:** `cargo fmt --check` and `cargo clippy --all-targets -j 2 -- -D warnings` are clean.
  `cargo test -j 2 -- --test-threads=4`: 818 unit and 13 docs tests passed. Four of the 504
  integration tests failed: `view_pager`'s tests of the desktop's opener
  (`links_to_the_web_go_to_the_desktops_opener_…`, `open_a_files_pages_…`,
  `open_a_document_laid_out_again`, `open_in_a_list_…`), each waiting at `view_pager.rs:230` past
  its patience on a machine shared by four builds. Each passed alone (5 to 10 s), and the whole
  `--test it` run again passed, 504 of 504.

## The Done checklist

- **The gates** passed at each task's commit (above).
- **The tests**, each seen failing without its fix (above).
- **The manual check**, done by the agent in a shell, with a scratch `XDG_CONFIG_HOME` and the
  debug build of the second task's commit. It is a check of text, with nothing to see in a
  terminal. The template from `--generate-config`, then `per-row = 3`, `recurse = true`,
  `x = "quit"` under `[keys]`, a `[tool.man]` table, the two help lines of `per-row` deleted, and
  the `# [tool.D2]` example deleted. `clv --generate-config`: the config the same bytes (`cmp`),
  `config.new.toml` with the two options, the key and the table set, the help lines back, and
  `# [tool.D2]` back. `clv --print-config` and `clv --config …/config.new.toml --print-config`
  printed the same (`diff`). A second run wrote nothing, and printed the path of
  `config.new.toml`. With `HOME` set, the messages name the files from `~`, and the `diff` that
  they give shows the help lines and the example back, and `x = "quit"` moved under its command.
- **The docs.** `git diff main --stat` against "When a spec is Done": the changelog (Added, Fixed),
  usage, architecture, ADR-0054 in its index. It delivers no bullet of README's Plans.
  CONTRIBUTING's Tests line for `generate_config_…` says what the new tests cover.
- **Discoveries.** The notice when clv runs, that a config is older than this release's options, is
  in the backlog's "A config file", linking ADR-0054. A release that renames an option of the
  config could have the merge write the new name: ADR-0054's follow-ups say so. Nothing else
  turned up.

## Codex review, round 1

Codex reviewed `main...spec-0018` after Done, and reproduced six findings on the built binary.
The lead read them and kept all six. Each fix has a test, seen failing with the fix reverted in a
copy of `src/view/config.rs` (each restore checked with `cmp`).

1. **A file beside the config that the config imports** (`import = ["config.new.toml"]`, not
   there): clv wrote it, and the next run refused it, since an import holds options only.
   `config::merge` now takes the `Config` as read, and refuses a new file that `Config::imported`
   or `Config::autosave` names, through `config::same_file`. The file that the pager saves to is
   refused too, though Codex did not name it: the pager would write over the config there.
   `generate_config_writes_no_config_that_a_run_would_not_read` checks the name, a whole path, the
   default import of an `autosave-to` file, and `autosave-to` with `import = []`. Reverted: it
   failed at `view.rs:731`.
2. **A merged config past the size that clv reads**: refused before anything is made. The same
   test makes a config of 1,040,956 bytes, 255 arguments of 4,078 bytes in a tool's `run`, since an
   argument is at most 4,096 bytes and `run` at most 256 strings. Reverted: it failed at
   `view.rs:731`, on that config.
3. **The group.** `config::given_access` gives the file the config's group through `fchown`, and
   where that fails, the config's mode with the group's and others' bits taken away. The file is
   made at `0o600` and opens wider only after `fchown`, so the group of its directory never reads
   it. The umask plays no part now: the config's mode, with `0o600` added, is what the file gets.
   The group's lines of `generate_config_writes_beside_the_config_a_link_too_with_its_permissions`
   take a group of the reader's that neither the directory nor the reader's own is; they say so
   and skip where there is none. Reverted to no `fchown`: `left: (20, 384)`, `right: (12, 416)`.
   The unit test
   `the_new_file_is_staged_never_written_over_and_opens_to_no_one_that_the_config_does_not` gives a
   group that the reader is not in; reverted to keep the mode all the same, it failed
   (`left: (420, 20)`, `right: (384, 20)`).
4. **A file cut short.** `config::published` writes to `config::staged`, a hidden file beside the
   new one (`.config.new.toml.<pid>`, then `.1` and on where one is left), syncs it, and links it
   to the new name with `std::fs::hard_link`, which fails where something is there. The staging
   file is removed in every case. A rename would write over a file there, and one that doesn't
   needs `libc` and `unsafe`. `generate_config_cut_short_leaves_nothing_at_the_new_files_name` runs
   clv under `ulimit -f 1`: killed by `SIGXFSZ`, it leaves nothing at `config.new.toml`, and the
   next run writes it. Reverted to the write in place: it failed at `view.rs:753`, the part of the
   file there. The unit test above checks the next name after a file left, the link that refuses a
   file there, and no staging file after; with one name only, it failed at `config.rs:1906`.
5. **The `diff` command's paths**, now each one word to a shell (`config::for_a_shell`, through
   `config::word`): as it is, or in single quotes after `~/`, and `./` before a path that starts
   with `-`. `generate_config_says_a_diff_that_a_shell_runs` runs the command that clv says
   through `sh`, for `~/'My Config/it'\''s.toml'` and `./-mine.toml`, and wants diff's 1.
   `a_path_in_a_command_is_one_word_to_a_shell` checks the words. Reverted, both failed.
6. **A tool's example, its `# ` taken away**, wrote a file with one more blank line, and its tables
   in another order where the example was not the first. `config::tables_written` now writes the
   config's tables that take no example's place first, then each example in the template's order,
   the config's table of its name in its place, with no line between them. The `--print-config`
   test in `tests/it/convert.rs` changed with it: `[tool.plantuml]` comes after
   `# [tool.Graphviz]` now, where PlantUML's example is. The unit test of the tables takes the
   `# ` from the example in the middle, and
   `generate_config_writes_nothing_where_nothing_would_change_nor_over_a_file_beside_it` from
   Graphviz's and D2's. Reverted to the tables first: all three failed.

**Not changed, a limit:** a key line of the template with its `# ` taken away binds the key as it
is by default. The merge writes it commented out, as the spec says, since such a binding changes
nothing. So that config still gets a new file, whose only change is that `# ` (seen with
`d = "screen-down"`). To keep such a key set would change what `--print-config` writes for every
config, so it is left to the owner.

**Gates:** `cargo fmt --check` and `cargo clippy --all-targets -j 2 -- -D warnings` are clean.
`cargo test -j 2 -- --test-threads=4` passed in one run: 820 unit (1 ignored), 13 docs and 507
integration tests.

## Codex review, round 2

Codex found nine. The lead kept five and dismissed four. Each fix has a test, seen failing with the
fix reverted in a copy of `src/view/config.rs` (each restore checked with `cmp`).

**Kept and fixed:**

1. **Round 1's sixth fix changed which tool runs.** `convert::chosen` runs the first of two tools
   that claim a file alike, and the tables went in the template's order. With `[tool.Graphviz]`
   then `[tool.Mine]`, both of `sketch`, the merged file ran Mine. `config::tables_written` now
   keeps the config's order. A table with an example's name goes in the example's place where that
   order allows it, and each other example goes before the config's tables that come after it in
   the template. Both hold: the order always, and the fixed point where the config's tables come in
   the template's order, as an example uncommented leaves them. No case needed one over the other.
   The unit test is renamed
   `a_configs_tables_are_written_in_their_order_among_the_examples_that_it_has_none_of`, with three
   orders more. `convert_print_config_keeps_which_of_two_tools_runs` shows a file through the config,
   through what `--print-config` writes, and through what `--generate-config` writes, for
   Graphviz then Mine, Mine then Graphviz, and PlantUML then Graphviz. Reverted to round 1's
   tables: the unit test failed at `config.rs:1712`, and the convert test drew blue for red. Where
   the config's tables follow an example, no blank line comes between them now, and two tests'
   strings changed with it.
2. **A name in another case.** `config::names` takes an import or an autosave file that is not
   there as the new file when the two paths are the same in any case. APFS opens them as one; a
   file system that tells case refuses another file, which costs nothing. No probe of the file
   system. Two configs more in `generate_config_writes_no_config_that_a_run_would_not_read`:
   `import = ["CONFIG.NEW.TOML"]`, and `autosave-to = "Config.New.Toml"` with `import = []`.
   Reverted to `same_file` alone: it failed at `view.rs:734`.
3. **The loser of two runs at once.** Where the link fails because a file is there, `config::held`
   reads it again, as before the write: the same text is `Merged::There`. The check before the write
   is that function too. `generate_config_runs_at_once_all_end_with_the_file_beside_the_config` runs
   12 at once, five times. All must succeed, one must write, and no staging file may be left.
   Reverted, it failed in its first round in each of three runs.
4. **A short staging name**: `.clv-<pid>`, and `.clv-<pid>.1` and on, whatever the config's name.
   The permissions test now writes beside a config named by 245 letters and `.toml`, and checks that
   no staging file is left. Reverted to the long name: it failed at `view.rs:876`, and the unit test
   wanted `.clv-<pid>.1`.
5. **The `diff` command from the paths.** `config::for_a_shell` now goes through `config::typed`,
   which builds the word from the path and the home: `~/` only where the path is under `HOME`, a
   `~` of the path's own quoted. It gives none for a path that is not UTF-8 or holds a control
   character. `view::generate` then says "compare the two, then move the new file over the config"
   with no command. The diff test adds `--config '~/literal.toml'`, under a directory named `~`,
   run through `sh`, and a name with a tab, which gets no command. Reverted to the word from the
   message's spelling: the unit test failed on `'~/clv.toml'`, and the diff test on
   `diff ~/literal.toml ~/literal.new.toml`.

**Dismissed by the lead, no code** (ADR-0054 records each where it states the premise):

- **An inherited ACL on macOS** reaches a new file at `0600`. It is the directory owner's own
  policy, and every program that writes there gets it. To take it away would override the reader's
  choice, and would need a new dependency or calls to the platform.
- **Another writer that swaps the staging file or the directory's links** while clv writes. A
  writer who can rename entries in the reader's config directory can already rewrite the config:
  outside clv's threat model.
- **The mode read from the config's path, not its handle.** The race needs the reader's own editor
  to replace the config within milliseconds, and its effect is the mode that the reader just chose.
- **A Linux FAT volume, where hard links fail.** Rare, and it fails with a message. The message was
  not clear: a refused link said only "can't write it (permission denied)". `config::Unpublished`
  now tells a link that failed from a write that failed, and the message says "clv writes it
  through a hard link, which the file system refused (…)". No test: a volume without hard links
  can't be made in a test. ADR-0054 had said that a rename that refuses a file there needs
  `unsafe`. Through `libc` it does, but `rustix` offers one without it, as a new direct
  dependency: the ADR says so now, with the dependency as a follow-up for the owner.

**Gates:** `cargo fmt --check` and `cargo clippy --all-targets -j 2 -- -D warnings` are clean.
`cargo test -j 2 -- --test-threads=4` passed in one run: 820 unit (1 ignored), 13 docs and 509
integration tests.

## Codex review, round 3

Codex's last round checked the order of the tables, the examples commented out, `--print-config`
read back the same, and two runs at once: all passed. It found one more, which the lead dismissed,
so no code changed.

- **A Unicode spelling of the new file's name, on APFS.** With `café.toml` as the config,
  `import = ["cafe\u0301.new.toml"]` (an `é` written as `e` and an accent), and no such file, the
  refusal of `config::names` does not hold: lowercase letters don't make the two spellings, NFC and
  NFD, the same. Dismissed: only a config that imports a file that it does not have, under another
  spelling of the new file's own name, meets it. The check would need Unicode normalization, a new
  dependency, for a refusal that was a cheap extra already. ADR-0054 has it among its Accepted
  limits.

**Gates:** docs only: `cargo fmt --check`, and `cargo test -j 2 --test docs`.
