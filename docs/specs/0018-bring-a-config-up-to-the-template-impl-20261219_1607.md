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
