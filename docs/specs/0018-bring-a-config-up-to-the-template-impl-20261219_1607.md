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
